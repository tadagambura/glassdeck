//! WAN monitoring (brief 3.7): is the internet working, and if not, where
//! does it break? Every number is measured; the verdict comes only from the
//! probes, and the evidence lines say which ones.
//!
//! Probes, all at once:
//! - gateway: the default route's next hop (`ip -j route show default`)
//! - first_hop: the ISP's side, the router that answers a TTL-2 ping
//! - dns: the upstream DNS server systemd-resolved is using
//! - internet: two well-known anycast addresses, so one failing alone reads
//!   as "external" and not as the line being down
//!
//! Plus a timed lookup of a name and the public IP, both over DNS.
//! Fixed binaries and fixed arguments; hosts are only addresses the PC
//! itself reported or the constants below, never deck input.

use std::net::IpAddr;
use std::time::Instant;

use serde_json::{Value, json};

pub const INTERNET: [&str; 2] = ["1.1.1.1", "8.8.8.8"];
const LOOKUP: &str = "example.com";

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Ping {
    pub sent: u32,
    pub received: u32,
    pub avg_ms: Option<f64>,
    /// With a short TTL: the router that said "time to live exceeded".
    pub hop: Option<IpAddr>,
}

impl Ping {
    pub fn loss_pct(&self) -> f64 {
        if self.sent == 0 {
            100.0
        } else {
            100.0 * f64::from(self.sent - self.received.min(self.sent)) / f64::from(self.sent)
        }
    }
    pub fn ok(&self) -> bool {
        self.received > 0
    }
}

/// Reads `ping`'s summary (iputils).
pub fn parse_ping(out: &str) -> Ping {
    let mut p = Ping::default();
    for line in out.lines() {
        if let Some(rest) = line.strip_prefix("From ")
            && line.contains("Time to live exceeded")
        {
            p.hop = rest.split_whitespace().next().and_then(|h| h.trim_end_matches(':').parse().ok());
        }
        if line.contains("packets transmitted") {
            let n: Vec<u32> = line.split(',').filter_map(|f| f.split_whitespace().next()?.parse().ok()).collect();
            if n.len() >= 2 {
                (p.sent, p.received) = (n[0], n[1]);
            }
        }
        if let Some(v) =
            line.strip_prefix("rtt min/avg/max/mdev = ").or_else(|| line.strip_prefix("round-trip min/avg/max = "))
        {
            p.avg_ms = v.split('/').nth(1).and_then(|x| x.parse().ok());
        }
    }
    p
}

/// What WAN monitoring needs from the PC. The real one runs commands; tests fake it.
#[gd_core::async_trait]
pub trait Prober: Send + Sync {
    async fn gateway(&self) -> Option<IpAddr>;
    async fn dns_server(&self) -> Option<IpAddr>;
    async fn ping(&self, host: IpAddr, ttl: Option<u8>) -> Ping;
    /// Milliseconds to resolve a name, or why it failed.
    async fn resolve(&self) -> Result<f64, String>;
    async fn public_ip(&self) -> Option<IpAddr>;
}

pub struct System;

async fn run(argv: Vec<String>) -> Option<String> {
    let out = tokio::process::Command::new(&argv[0]).args(&argv[1..]).kill_on_drop(true).output().await.ok()?;
    Some(String::from_utf8_lossy(&out.stdout).into_owned())
}

fn args(a: &[&str]) -> Vec<String> {
    a.iter().map(|s| (*s).to_string()).collect()
}

#[gd_core::async_trait]
impl Prober for System {
    async fn gateway(&self) -> Option<IpAddr> {
        let v: Value = serde_json::from_str(&run(args(&["ip", "-j", "-4", "route", "show", "default"])).await?).ok()?;
        v.as_array()?.iter().find_map(|r| r["gateway"].as_str()?.parse().ok())
    }

    async fn dns_server(&self) -> Option<IpAddr> {
        let out = run(args(&["resolvectl", "status"])).await.unwrap_or_default();
        let from_resolved = out
            .lines()
            .filter_map(|l| l.trim().strip_prefix("Current DNS Server:"))
            .filter_map(|v| v.trim().parse::<IpAddr>().ok())
            // Tailscale's MagicDNS sits on its own link; the LAN's is the internet's
            .find(|ip| ip.to_string() != "100.100.100.100");
        from_resolved.or_else(|| {
            std::fs::read_to_string("/etc/resolv.conf").ok()?.lines().find_map(|l| {
                let ip: IpAddr = l.strip_prefix("nameserver")?.trim().parse().ok()?;
                (!ip.is_loopback()).then_some(ip)
            })
        })
    }

    async fn ping(&self, host: IpAddr, ttl: Option<u8>) -> Ping {
        let mut a = args(&["ping", "-n", "-q", "-W", "1"]);
        match ttl {
            // one probe is enough to learn who answers
            Some(t) => a.extend(["-c".into(), "1".into(), "-t".into(), t.to_string()]),
            None => a.extend(args(&["-c", "4", "-i", "0.25"])),
        }
        a.push(host.to_string());
        // -q hides "Time to live exceeded"; ask again without it for the hop
        if ttl.is_some() {
            a.retain(|x| x != "-q");
        }
        run(a).await.map(|o| parse_ping(&o)).unwrap_or_default()
    }

    async fn resolve(&self) -> Result<f64, String> {
        let t = Instant::now();
        let r = tokio::time::timeout(std::time::Duration::from_secs(3), tokio::net::lookup_host((LOOKUP, 443))).await;
        match r {
            Ok(Ok(a)) => {
                let ms = t.elapsed().as_secs_f64() * 1000.0;
                if a.count() > 0 { Ok(ms) } else { Err(format!("{LOOKUP} has no address")) }
            }
            Ok(Err(e)) => Err(e.to_string()),
            Err(_) => Err("timed out after 3 s".into()),
        }
    }

    async fn public_ip(&self) -> Option<IpAddr> {
        let out =
            run(args(&["dig", "+short", "+time=2", "+tries=1", "-4", "myip.opendns.com", "A", "@208.67.222.222"]))
                .await?;
        out.lines().find_map(|l| l.trim().parse().ok())
    }
}

/// Where it breaks, from the probes only. Returns (verdict, evidence).
pub fn classify(
    gateway: Option<(&IpAddr, &Ping)>,
    first_hop: Option<&Ping>,
    dns: Option<&Ping>,
    resolve: &Result<f64, String>,
    internet: &[(&str, Ping)],
) -> (&'static str, Vec<String>) {
    let mut ev = Vec::new();
    let Some((gw, g)) = gateway else {
        ev.push("This PC has no default route: it isn't connected to a network.".into());
        return ("local", ev);
    };
    if !g.ok() {
        ev.push(format!("The router ({gw}) doesn't answer."));
        return ("router", ev);
    }
    let up = internet.iter().filter(|(_, p)| p.ok()).count();
    if up == 0 {
        ev.push(match first_hop {
            Some(h) if h.ok() => "The ISP's first router answers, but nothing beyond it does.".into(),
            _ => "The router answers, but the ISP's first router doesn't.".into(),
        });
        return ("isp", ev);
    }
    if let Err(e) = resolve {
        ev.push(format!("The internet answers, but names don't resolve ({e})."));
        if dns.is_some_and(|d| !d.ok()) {
            ev.push("The DNS server doesn't answer pings either.".into());
        }
        return ("isp", ev);
    }
    if up < internet.len() {
        for (h, _) in internet.iter().filter(|(_, p)| !p.ok()) {
            ev.push(format!("{h} doesn't answer while others do."));
        }
        return ("external", ev);
    }
    let lossy: Vec<String> = std::iter::once(("router", g))
        .chain(internet.iter().map(|(h, p)| (*h, p)))
        .filter(|(_, p)| p.loss_pct() > 0.0)
        .map(|(h, p)| format!("{h}: {:.0}% loss", p.loss_pct()))
        .collect();
    if lossy.is_empty() {
        ev.push("Router, ISP and internet all answer.".into());
    } else {
        ev.push(format!("Working, with some loss ({}).", lossy.join(", ")));
    }
    ("ok", ev)
}

fn probe(target: &str, host: Option<String>, p: Option<&Ping>) -> Value {
    json!({
        "target": target,
        "host": host,
        "latency_ms": p.and_then(|p| p.avg_ms),
        "loss_pct": p.map_or(100.0, Ping::loss_pct),
        "ok": p.is_some_and(Ping::ok),
    })
}

/// One full reading: `net.wan`'s result and topic event.
pub async fn reading(pr: &dyn Prober, now_ms: i64) -> Value {
    let (gw, dns_srv) = tokio::join!(pr.gateway(), pr.dns_server());
    let inet: Vec<IpAddr> = INTERNET.iter().filter_map(|h| h.parse().ok()).collect();
    let none = || async { None::<Ping> };
    let (g, hop, d, i0, i1, resolve, public_ip) = tokio::join!(
        async {
            match gw {
                Some(ip) => Some(pr.ping(ip, None).await),
                None => none().await,
            }
        },
        async { if gw.is_some() { pr.ping(inet[0], Some(2)).await.hop } else { None } },
        async {
            match dns_srv {
                Some(ip) => Some(pr.ping(ip, None).await),
                None => none().await,
            }
        },
        pr.ping(inet[0], None),
        pr.ping(inet[1], None),
        pr.resolve(),
        pr.public_ip(),
    );
    // the first hop beyond the router: only if it's not the router itself
    let hop = hop.filter(|h| Some(*h) != gw);
    // many ISP routers answer the TTL probe but ignore direct pings: the TTL
    // reply alone proves it's there; only a direct answer gives a latency
    let fh = match hop {
        Some(h) => Some(Some(pr.ping(h, None).await).filter(Ping::ok).unwrap_or(Ping {
            sent: 1,
            received: 1,
            avg_ms: None,
            hop: None,
        })),
        None => None,
    };
    let internet = [(INTERNET[0], i0), (INTERNET[1], i1)];
    let (verdict, evidence) = classify(gw.as_ref().zip(g.as_ref()), fh.as_ref(), d.as_ref(), &resolve, &internet);
    let mut probes = vec![probe("gateway", gw.map(|x| x.to_string()), g.as_ref())];
    if hop.is_some() || gw.is_some() {
        probes.push(probe("first_hop", hop.map(|x| x.to_string()), fh.as_ref()));
    }
    if dns_srv.is_some() {
        probes.push(probe("dns", dns_srv.map(|x| x.to_string()), d.as_ref()));
    }
    for (h, p) in &internet {
        probes.push(probe("internet", Some((*h).to_string()), Some(p)));
    }
    json!({
        "taken_at": now_ms,
        "probes": probes,
        "dns_ms": resolve.as_ref().ok(),
        "public_ip": public_ip.map(|x| x.to_string()),
        "verdict": verdict,
        "evidence": evidence,
    })
}
