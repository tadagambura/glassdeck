//! Announces `_glassdeck._tcp` on the LAN through Avahi (system D-Bus), so a
//! deck can list this PC without typing an address. The TXT record carries the
//! host id; decks still verify it by pinning, so a spoofed record gains nothing.
//!
//! Avahi fixes the host name into a service when it's added. If it then
//! renames the host ("pc" → "pc-2", after a conflict), the service keeps
//! pointing at the old name, which has no addresses, and decks can't use it. A
//! restarted Avahi has forgotten the service altogether. So a task of its own
//! keeps the announcement right. Signals only tell it to look; what it does
//! depends on what Avahi says then, so a missed or repeated signal is harmless.

use std::sync::Arc;
use std::time::Duration;

use futures::StreamExt;
use tokio::sync::Notify;
use tokio::task::JoinSet;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;
use zbus::{MatchRule, MessageStream, OwnedObjectPath};

pub const SERVICE_TYPE: &str = "_glassdeck._tcp";
const AVAHI: &str = "org.freedesktop.Avahi";
const SERVER: &str = "org.freedesktop.Avahi.Server";
const GROUP: &str = "org.freedesktop.Avahi.EntryGroup";

// avahi-common/defs.h: AvahiServerState and AvahiEntryGroupState
const SERVER_RUNNING: i32 = 2;
const GROUP_REGISTERING: i32 = 1;
const GROUP_ESTABLISHED: i32 = 2;
const GROUP_COLLISION: i32 = 3;

/// What to announce.
#[derive(Debug, Clone)]
pub struct Service {
    pub name: String,
    pub port: u16,
    pub host_id: String,
}

#[derive(Debug, Clone, Copy)]
struct Timing {
    /// Look once signals have been quiet this long…
    settle: Duration,
    /// …or this long after the first one, if they never are.
    settle_max: Duration,
    /// Look again anyway: after trouble, and while all is well.
    retry: Duration,
    recheck: Duration,
    /// Least time between two registrations. It doubles up to `gap_max` while
    /// they keep being needed, and starts over once one has lasted `steady`.
    gap: Duration,
    gap_max: Duration,
    steady: Duration,
    /// Avahi gets this long to answer one look.
    answer: Duration,
}

const TIMING: Timing = Timing {
    settle: Duration::from_secs(2),
    settle_max: Duration::from_secs(10),
    retry: Duration::from_secs(30),
    recheck: Duration::from_secs(600),
    gap: Duration::from_secs(5),
    gap_max: Duration::from_secs(300),
    steady: Duration::from_secs(900),
    answer: Duration::from_secs(10),
};

/// Keeps the service announced until `stop`, from its own task: it returns at
/// once, and nothing that happens to Avahi reaches the rest of the agent. The
/// announcement goes when the agent's bus connection does.
pub fn start(bus: zbus::Connection, service: Service, stop: CancellationToken) {
    tokio::spawn(run(bus, service, TIMING, stop));
}

async fn run(bus: zbus::Connection, service: Service, t: Timing, stop: CancellationToken) {
    let nudge = Arc::new(Notify::new());
    // before the first look, so nothing that happens after it is missed
    let mut watch = match watch(&bus, nudge.clone()).await {
        Ok(w) => w,
        Err(e) => {
            tracing::warn!(error = %e, "can't follow Avahi on the system bus, so not announcing on the LAN");
            return;
        }
    };
    let mut advert = Advert { bus, service, group: None, pace: Pace::new(t), absent: false };
    let mut due = Instant::now();
    let mut first_nudge = None;
    loop {
        tokio::select! {
            () = stop.cancelled() => return,
            _ = watch.join_next() => {
                tracing::warn!("the system bus went away, so no longer announcing on the LAN");
                return;
            }
            () = nudge.notified() => {
                let now = Instant::now();
                due = (now + t.settle).min(*first_nudge.get_or_insert(now) + t.settle_max);
            }
            () = tokio::time::sleep_until(due) => {
                first_nudge = None;
                let next = tokio::select! {
                    () = stop.cancelled() => return,
                    r = tokio::time::timeout(t.answer, advert.look()) => r,
                };
                due = Instant::now() + match next {
                    Ok(Ok(Next::Settled)) => t.recheck,
                    Ok(Ok(Next::Waiting)) => t.retry,
                    Ok(Ok(Next::Paced(wait))) => wait,
                    Ok(Err(e)) => {
                        tracing::warn!(error = %e, "couldn't announce on the LAN; trying again later");
                        t.retry
                    }
                    Err(_) => {
                        tracing::warn!("Avahi isn't answering, so can't announce on the LAN; trying again later");
                        t.retry
                    }
                };
            }
        }
    }
}

/// Subscribes to Avahi's state changes and to it starting or stopping. The
/// task it returns turns them into nudges, even while a look is waiting for
/// Avahi (an unread queue could hold up the bus connection, which modules
/// share). It ends if the bus goes away.
async fn watch(bus: &zbus::Connection, nudge: Arc<Notify>) -> zbus::Result<JoinSet<()>> {
    let signal = || MatchRule::builder().msg_type(zbus::message::Type::Signal);
    // from the server ("the host was renamed") and from our entry group ("collision")
    let state = signal().sender(AVAHI).member("StateChanged").build()?;
    let owner = signal()
        .sender("org.freedesktop.DBus")
        .interface("org.freedesktop.DBus")
        .member("NameOwnerChanged")
        .add_arg(AVAHI)
        .build()?;
    let mut state = MessageStream::for_match_rule(state, bus, None).await?;
    let mut owner = MessageStream::for_match_rule(owner, bus, None).await?;
    let mut task = JoinSet::new();
    task.spawn(async move {
        loop {
            let m = tokio::select! { m = state.next() => m, m = owner.next() => m };
            match m {
                Some(Ok(_)) => nudge.notify_one(),
                Some(Err(_)) | None => return,
            }
        }
    });
    Ok(task)
}

/// When to look again, if no signal comes first.
#[derive(Debug, PartialEq)]
enum Next {
    /// Announced, and right.
    Settled,
    /// Avahi isn't there, or is busy choosing a host name.
    Waiting,
    /// It needs registering again, but the last time was too recent.
    Paced(Duration),
}

/// Our entry group in one run of Avahi. There is never a second: it's emptied
/// and filled again, so two announcements can't be up at once.
struct Group {
    /// Avahi's unique bus name. A restarted Avahi has another, and no group of ours.
    owner: String,
    path: OwnedObjectPath,
    /// The service name and host name in it, once committed.
    holds: Option<(String, String)>,
}

struct Advert {
    bus: zbus::Connection,
    service: Service,
    group: Option<Group>,
    pace: Pace,
    absent: bool,
}

impl Advert {
    /// Compares the announcement with what Avahi says now and mends it if
    /// needed. Safe to drop at any await: the next look starts from the facts.
    async fn look(&mut self) -> zbus::Result<Next> {
        let Some(owner) = owner(&self.bus).await? else {
            self.group = None;
            if !std::mem::replace(&mut self.absent, true) {
                tracing::warn!("avahi-daemon isn't running; this PC is announced on the LAN once it is");
            }
            return Ok(Next::Waiting);
        };
        self.absent = false;
        if self.group.as_ref().is_some_and(|g| g.owner != owner) {
            self.group = None;
        }
        // Calls go to the unique name, so they never make D-Bus start an Avahi someone stopped.
        let avahi = Avahi { bus: &self.bus, owner: &owner };
        if avahi.get::<i32>("/", SERVER, "GetState").await? != SERVER_RUNNING {
            return Ok(Next::Waiting);
        }
        let host: String = avahi.get("/", SERVER, "GetHostNameFqdn").await?;
        let mut name = self.service.name.clone();
        if let Some(g) = &self.group
            && let Some((held_name, held_host)) = &g.holds
            && *held_host == host
        {
            match avahi.get::<i32>(g.path.as_str(), GROUP, "GetState").await {
                Ok(GROUP_REGISTERING | GROUP_ESTABLISHED) => return Ok(Next::Settled),
                // another machine has this service name: take the next one, "pc #2"
                Ok(GROUP_COLLISION) => name = avahi.other_name(held_name).await?,
                Ok(_) => {}
                Err(e) if gone(&e) => self.group = None,
                Err(e) => return Err(e),
            }
        }

        let now = Instant::now();
        if let Some(wait) = self.pace.wait(now) {
            return Ok(Next::Paced(wait));
        }
        self.pace.registering(now);

        // empty the old group first; if that fails, nothing new is added
        if let Some(g) = &mut self.group {
            match avahi.call(g.path.as_str(), GROUP, "Reset", &()).await {
                Ok(_) => g.holds = None,
                Err(e) if gone(&e) => self.group = None,
                Err(e) => return Err(e),
            }
        }
        let group = match &mut self.group {
            Some(g) => g,
            none => {
                let path = avahi.get("/", SERVER, "EntryGroupNew").await?;
                none.insert(Group { owner: owner.clone(), path, holds: None })
            }
        };
        let txt: Vec<Vec<u8>> = vec![b"v=1".to_vec(), format!("id={}", self.service.host_id).into_bytes()];
        loop {
            // interface -1 and protocol -1 = all; flags 0; empty domain and host = defaults
            let add = (-1i32, -1i32, 0u32, name.as_str(), SERVICE_TYPE, "", "", self.service.port, &txt);
            match avahi.call(group.path.as_str(), GROUP, "AddService", &add).await {
                Ok(_) => break,
                // another program on this PC announces the name
                Err(e) if is(&e, "org.freedesktop.Avahi.CollisionError") => {
                    let other = avahi.other_name(&name).await?;
                    if other == name {
                        return Err(e);
                    }
                    name = other;
                }
                Err(e) => return Err(e),
            }
        }
        avahi.call(group.path.as_str(), GROUP, "Commit", &()).await?;
        tracing::info!(%name, %host, "announced on the LAN");
        group.holds = Some((name, host));
        Ok(Next::Settled)
    }
}

/// Avahi's unique bus name, or `None` if it isn't running.
async fn owner(bus: &zbus::Connection) -> zbus::Result<Option<String>> {
    let dbus = "org.freedesktop.DBus";
    match bus.call_method(Some(dbus), "/org/freedesktop/DBus", Some(dbus), "GetNameOwner", &AVAHI).await {
        Ok(m) => Ok(Some(m.body().deserialize()?)),
        Err(e) if is(&e, "org.freedesktop.DBus.Error.NameHasNoOwner") => Ok(None),
        Err(e) => Err(e),
    }
}

struct Avahi<'a> {
    bus: &'a zbus::Connection,
    owner: &'a str,
}

impl Avahi<'_> {
    async fn call<B>(&self, path: &str, iface: &str, method: &str, body: &B) -> zbus::Result<zbus::Message>
    where
        B: serde::Serialize + zbus::DynamicType,
    {
        self.bus.call_method(Some(self.owner), path, Some(iface), method, body).await
    }

    async fn get<T>(&self, path: &str, iface: &str, method: &str) -> zbus::Result<T>
    where
        T: serde::de::DeserializeOwned + zbus::Type,
    {
        self.call(path, iface, method, &()).await?.body().deserialize()
    }

    /// "pc" → "pc #2" → "pc #3"
    async fn other_name(&self, name: &str) -> zbus::Result<String> {
        self.call("/", SERVER, "GetAlternativeServiceName", &name).await?.body().deserialize()
    }
}

fn is(e: &zbus::Error, name: &str) -> bool {
    matches!(e, zbus::Error::MethodError(n, _, _) if n.as_str() == name)
}

/// Avahi no longer has the group the call was for.
fn gone(e: &zbus::Error) -> bool {
    is(e, "org.freedesktop.DBus.Error.UnknownObject") || is(e, "org.freedesktop.DBus.Error.UnknownMethod")
}

/// Spaces registrations out, so a flapping link can't cause a stream of them.
struct Pace {
    t: Timing,
    last: Option<(Instant, Duration)>,
}

impl Pace {
    fn new(t: Timing) -> Self {
        Self { t, last: None }
    }

    /// How long until the next registration may start; `None` = now.
    fn wait(&self, now: Instant) -> Option<Duration> {
        let (at, gap) = self.last?;
        (at + gap).checked_duration_since(now).filter(|d| !d.is_zero())
    }

    fn registering(&mut self, now: Instant) {
        let gap = match self.last {
            Some((at, gap)) if now.duration_since(at) < self.t.steady => (gap * 2).min(self.t.gap_max),
            _ => self.t.gap,
        };
        self.last = Some((now, gap));
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    const S: fn(u64) -> Duration = Duration::from_secs;

    #[test]
    fn registrations_are_spaced_out_until_one_lasts() {
        let mut p = Pace::new(TIMING);
        let mut now = Instant::now();
        assert_eq!(p.wait(now), None, "the first is at once");
        // a link that flaps for hours: each registration is needed as soon as it's allowed
        let mut gaps = Vec::new();
        for _ in 0..9 {
            p.registering(now);
            let wait = p.wait(now).unwrap();
            gaps.push(wait.as_secs());
            now += wait;
            assert_eq!(p.wait(now), None);
        }
        assert_eq!(gaps, [5, 10, 20, 40, 80, 160, 300, 300, 300]);
        now += TIMING.steady;
        p.registering(now);
        assert_eq!(p.wait(now), Some(S(5)), "starts over after a quiet spell");
        assert_eq!(p.wait(now + S(2)), Some(S(3)));
    }

    #[cfg(unix)]
    mod fake {
        //! The real code against a stand-in for Avahi on a private dbus-daemon.
        use super::super::*;
        use std::sync::Mutex;

        #[derive(Default)]
        struct Entry {
            /// (service, host it points at), fixed when added, like Avahi does
            added: Option<(String, String)>,
            state: i32,
        }

        #[derive(Default)]
        struct World {
            host: String,
            state: i32,
            groups: Vec<Entry>,
            /// Service names another program on this PC has
            taken: Vec<String>,
            commits: usize,
            most_up: usize,
            hang: bool,
            refuse_reset: bool,
        }

        impl World {
            fn up(&self) -> Vec<(String, String)> {
                self.groups.iter().filter(|g| matches!(g.state, 1 | 2)).filter_map(|g| g.added.clone()).collect()
            }
        }

        type Shared = Arc<Mutex<World>>;

        #[derive(Debug, zbus::DBusError)]
        #[zbus(prefix = "org.freedesktop.Avahi")]
        enum AvahiError {
            #[zbus(error)]
            ZBus(zbus::Error),
            CollisionError(String),
            FailureError(String),
        }

        struct FakeServer(Shared);

        #[zbus::interface(name = "org.freedesktop.Avahi.Server")]
        impl FakeServer {
            async fn get_state(&self) -> i32 {
                if self.0.lock().unwrap().hang {
                    std::future::pending::<()>().await;
                }
                self.0.lock().unwrap().state
            }
            fn get_host_name_fqdn(&self) -> String {
                self.0.lock().unwrap().host.clone()
            }
            fn get_alternative_service_name(&self, name: String) -> String {
                match name.rsplit_once(" #").and_then(|(n, i)| Some((n, i.parse::<u32>().ok()?))) {
                    Some((n, i)) => format!("{n} #{}", i + 1),
                    None => format!("{name} #2"),
                }
            }
            async fn entry_group_new(&self, #[zbus(object_server)] objects: &zbus::ObjectServer) -> OwnedObjectPath {
                let n = {
                    let mut w = self.0.lock().unwrap();
                    w.groups.push(Entry::default());
                    w.groups.len() - 1
                };
                let path = format!("/Client0/EntryGroup{n}");
                objects.at(path.as_str(), FakeGroup(self.0.clone(), n)).await.unwrap();
                OwnedObjectPath::try_from(path).unwrap()
            }
        }

        struct FakeGroup(Shared, usize);

        #[zbus::interface(name = "org.freedesktop.Avahi.EntryGroup")]
        impl FakeGroup {
            fn get_state(&self) -> i32 {
                self.0.lock().unwrap().groups[self.1].state
            }
            #[allow(clippy::too_many_arguments)]
            fn add_service(
                &self,
                _interface: i32,
                _protocol: i32,
                _flags: u32,
                name: String,
                kind: String,
                _domain: String,
                _host: String,
                port: u16,
                txt: Vec<Vec<u8>>,
            ) -> Result<(), AvahiError> {
                assert_eq!((kind.as_str(), port), (SERVICE_TYPE, 8788));
                assert_eq!(txt, [b"v=1".to_vec(), b"id=abc".to_vec()]);
                let mut w = self.0.lock().unwrap();
                if w.taken.contains(&name) {
                    return Err(AvahiError::CollisionError("Local name collision".into()));
                }
                let host = w.host.clone();
                w.groups[self.1].added = Some((name, host));
                Ok(())
            }
            async fn commit(&self, #[zbus(connection)] bus: &zbus::Connection) {
                {
                    let mut w = self.0.lock().unwrap();
                    w.groups[self.1].state = GROUP_ESTABLISHED;
                    w.commits += 1;
                    w.most_up = w.most_up.max(w.up().len());
                }
                // Avahi reports our own changes back to us too
                say(bus, &format!("/Client0/EntryGroup{}", self.1), GROUP, GROUP_ESTABLISHED).await;
            }
            fn reset(&self) -> Result<(), AvahiError> {
                let mut w = self.0.lock().unwrap();
                if w.refuse_reset {
                    return Err(AvahiError::FailureError("no".into()));
                }
                w.groups[self.1] = Entry::default();
                Ok(())
            }
        }

        async fn say(bus: &zbus::Connection, path: &str, iface: &str, state: i32) {
            bus.emit_signal(None::<&str>, path, iface, "StateChanged", &(state, "")).await.unwrap();
        }

        struct Daemon(std::process::Child, String);
        impl Drop for Daemon {
            fn drop(&mut self) {
                let _ = self.0.kill();
                let _ = self.0.wait();
            }
        }

        fn daemon() -> Option<Daemon> {
            use std::io::BufRead;
            let mut child = std::process::Command::new("dbus-daemon")
                .args(["--session", "--nofork", "--print-address=1"])
                .stdout(std::process::Stdio::piped())
                .spawn()
                .ok()?;
            let mut line = String::new();
            std::io::BufReader::new(child.stdout.take()?).read_line(&mut line).ok()?;
            Some(Daemon(child, line.trim().to_string()))
        }

        /// One run of Avahi; dropping it is Avahi stopping.
        struct Running {
            bus: zbus::Connection,
            world: Shared,
        }

        impl Running {
            async fn rename(&self, host: &str) {
                // what Avahi 0.8 does on a conflict: collision, registering, running
                for (state, name) in [(3, None), (1, Some(host)), (SERVER_RUNNING, None)] {
                    {
                        let mut w = self.world.lock().unwrap();
                        w.state = state;
                        if let Some(n) = name {
                            w.host = n.to_string();
                        }
                    }
                    say(&self.bus, "/", SERVER, state).await;
                }
            }
            async fn group_state(&self, group: usize, state: i32) {
                self.world.lock().unwrap().groups[group].state = state;
                say(&self.bus, &format!("/Client0/EntryGroup{group}"), GROUP, state).await;
            }
            async fn until(&self, what: &str, want: &[(&str, &str)]) {
                let want: Vec<_> = want.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect();
                for _ in 0..500 {
                    if self.world.lock().unwrap().up() == want {
                        return;
                    }
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
                panic!("{what}: {:?} is up, not {want:?}", self.world.lock().unwrap().up());
            }
            fn commits(&self) -> usize {
                self.world.lock().unwrap().commits
            }
        }

        async fn avahi(d: &Daemon, host: &str) -> Running {
            let world = Shared::new(Mutex::new(World { host: host.into(), state: SERVER_RUNNING, ..World::default() }));
            let bus = zbus::connection::Builder::address(d.1.as_str())
                .serve_at("/", FakeServer(world.clone()))
                .name(AVAHI)
                .build()
                .await
                .unwrap();
            Running { bus, world }
        }

        const MS: fn(u64) -> Duration = Duration::from_millis;

        fn quick() -> Timing {
            Timing {
                settle: MS(40),
                settle_max: MS(200),
                retry: MS(100),
                recheck: Duration::from_secs(600),
                gap: MS(10),
                gap_max: MS(50),
                steady: MS(500),
                answer: MS(300),
            }
        }

        struct Agent {
            stop: CancellationToken,
            task: tokio::task::JoinHandle<()>,
        }

        async fn agent(d: &Daemon, t: Timing) -> Agent {
            let bus = zbus::connection::Builder::address(d.1.as_str()).build().await.unwrap();
            let service = Service { name: "pc".into(), port: 8788, host_id: "abc".into() };
            let stop = CancellationToken::new();
            Agent { stop: stop.clone(), task: tokio::spawn(run(bus, service, t, stop)) }
        }

        macro_rules! bus_or_skip {
            () => {
                match daemon() {
                    Some(d) => d,
                    None => {
                        eprintln!("dbus-daemon isn't installed; skipping");
                        return;
                    }
                }
            };
        }

        #[tokio::test]
        async fn follows_renames_restarts_and_a_late_avahi() {
            let d = bus_or_skip!();
            // no Avahi yet
            let agent = agent(&d, quick()).await;
            tokio::time::sleep(MS(150)).await;
            assert!(!agent.task.is_finished());

            let a = avahi(&d, "pc.local").await;
            a.until("Avahi appeared", &[("pc", "pc.local")]).await;

            // 2026-12-06: the host was renamed and decks couldn't resolve the old name
            a.rename("pc-2.local").await;
            a.until("renamed", &[("pc", "pc-2.local")]).await;
            tokio::time::sleep(MS(300)).await;
            assert_eq!(a.commits(), 2, "its own signals don't make it register again");

            // a group that failed, then one that Avahi emptied
            for state in [4, 0] {
                a.group_state(0, state).await;
                a.until("group lost", &[("pc", "pc-2.local")]).await;
            }
            {
                let w = a.world.lock().unwrap();
                assert_eq!((w.most_up, w.groups.len()), (1, 1), "one group, never two announcements");
            }

            // Avahi stops and starts again, remembering nothing
            a.bus.close().await.unwrap();
            let a = avahi(&d, "pc.local").await;
            a.until("Avahi restarted", &[("pc", "pc.local")]).await;
            assert_eq!(a.world.lock().unwrap().most_up, 1);

            agent.stop.cancel();
            tokio::time::timeout(Duration::from_secs(2), agent.task).await.unwrap().unwrap();
        }

        #[tokio::test]
        async fn takes_another_service_name_when_its_own_is_taken() {
            let d = bus_or_skip!();
            let a = avahi(&d, "pc.local").await;
            a.world.lock().unwrap().taken = vec!["pc".into()];
            let _agent = agent(&d, quick()).await;
            a.until("taken on this PC", &[("pc #2", "pc.local")]).await;
            // another machine on the LAN has that one
            a.group_state(0, GROUP_COLLISION).await;
            a.until("taken on the LAN", &[("pc #3", "pc.local")]).await;
            // a new host name is a fresh start
            a.world.lock().unwrap().taken.clear();
            a.rename("pc-2.local").await;
            a.until("its own name again", &[("pc", "pc-2.local")]).await;
            assert_eq!(a.world.lock().unwrap().most_up, 1);
        }

        #[tokio::test]
        async fn a_flapping_link_does_not_cause_a_register_loop() {
            let d = bus_or_skip!();
            let a = avahi(&d, "pc.local").await;
            // long gaps: whatever the link does, two registrations are 2 s apart
            let t = Timing { gap: Duration::from_secs(2), gap_max: Duration::from_secs(2), ..quick() };
            let began = Instant::now();
            let _agent = agent(&d, t).await;
            a.until("announced", &[("pc", "pc.local")]).await;
            // the link drops and returns, the name stays: nothing to do
            for _ in 0..20 {
                a.rename("pc.local").await;
                tokio::time::sleep(MS(10)).await;
            }
            tokio::time::sleep(MS(300)).await;
            assert_eq!(a.commits(), 1);
            // now each flap brings another name
            for n in 2..=60 {
                a.rename(&format!("pc-{n}.local")).await;
                tokio::time::sleep(MS(10)).await;
            }
            a.until("right in the end", &[("pc", "pc-60.local")]).await;
            let most = 1 + began.elapsed().as_secs() as usize / 2;
            assert!(a.commits() <= most, "{} registrations, at most {most} expected", a.commits());
            assert_eq!(a.world.lock().unwrap().most_up, 1);
        }

        #[tokio::test]
        async fn an_avahi_that_hangs_or_refuses_is_tried_again_later() {
            let d = bus_or_skip!();
            let a = avahi(&d, "pc.local").await;
            a.world.lock().unwrap().hang = true;
            let agent = agent(&d, quick()).await;
            tokio::time::sleep(MS(600)).await;
            assert!(!agent.task.is_finished());
            assert_eq!(a.commits(), 0);
            a.world.lock().unwrap().hang = false;
            a.until("answers again", &[("pc", "pc.local")]).await;

            // the old announcement can't be withdrawn: a second one must not go up beside it
            a.world.lock().unwrap().refuse_reset = true;
            a.rename("pc-2.local").await;
            tokio::time::sleep(MS(500)).await;
            a.until("the old one only", &[("pc", "pc.local")]).await;
            a.world.lock().unwrap().refuse_reset = false;
            a.until("replaced", &[("pc", "pc-2.local")]).await;
            assert_eq!(a.world.lock().unwrap().most_up, 1);
        }

        #[tokio::test]
        async fn stopping_does_not_wait_for_a_stuck_avahi() {
            let d = bus_or_skip!();
            let a = avahi(&d, "pc.local").await;
            a.world.lock().unwrap().hang = true;
            let agent = agent(&d, Timing { answer: Duration::from_secs(60), ..quick() }).await;
            tokio::time::sleep(MS(200)).await;
            agent.stop.cancel();
            tokio::time::timeout(Duration::from_secs(5), agent.task).await.unwrap().unwrap();
        }

        #[tokio::test]
        async fn losing_the_bus_ends_the_task_quietly() {
            let d = bus_or_skip!();
            let a = avahi(&d, "pc.local").await;
            let agent = agent(&d, quick()).await;
            a.until("announced", &[("pc", "pc.local")]).await;
            drop(d);
            tokio::time::timeout(Duration::from_secs(5), agent.task).await.unwrap().unwrap();
        }
    }
}
