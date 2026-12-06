//! The hub's history, in SQLite (`<state>/hub/hub.db`; ARCHITECTURE §7,
//! docs/CYBER.md §2).
//!
//! - **Change events**, append-only: `(ts, host, kind, key, data)`. An event is
//!   stored only when `data` differs from that item's last event, and `data`
//!   null means the item went away. The inventory at time T is the last event
//!   per `(host, kind, key)` at or before T, without the ones that went away.
//! - **Samples**: raw numbers kept 48 h, plus 1-minute rollups (n, sum, min,
//!   max) kept 30 days. A minute with no samples has no rollup, so history
//!   has a gap there instead of a made-up value.
//!
//! Times are Unix milliseconds. Every write is one short transaction behind a
//! mutex; the agent calls these from blocking tasks.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Mutex;

use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};

pub const RAW_KEEP_MS: i64 = 48 * 3600 * 1000;
pub const ROLLUP_KEEP_MS: i64 = 30 * 24 * 3600 * 1000;
const MINUTE: i64 = 60_000;

pub struct Store {
    db: Mutex<Connection>,
}

pub type Result<T> = std::result::Result<T, String>;

fn e(err: rusqlite::Error) -> String {
    err.to_string()
}

impl Store {
    /// Opens (creating it if needed) the database at `path`.
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|x| x.to_string())?;
        }
        Self::init(Connection::open(path).map_err(e)?)
    }

    /// An in-memory store, for tests.
    pub fn memory() -> Result<Self> {
        Self::init(Connection::open_in_memory().map_err(e)?)
    }

    fn init(db: Connection) -> Result<Self> {
        db.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             CREATE TABLE IF NOT EXISTS events (
               id INTEGER PRIMARY KEY, ts INTEGER NOT NULL, host TEXT NOT NULL,
               kind TEXT NOT NULL, key TEXT NOT NULL, data TEXT);
             CREATE INDEX IF NOT EXISTS events_item ON events (host, kind, key, ts);
             CREATE INDEX IF NOT EXISTS events_ts ON events (ts);
             CREATE TABLE IF NOT EXISTS samples (
               host TEXT NOT NULL, metric TEXT NOT NULL, ts INTEGER NOT NULL, v REAL NOT NULL);
             CREATE INDEX IF NOT EXISTS samples_q ON samples (host, metric, ts);
             CREATE TABLE IF NOT EXISTS reports (
               host TEXT NOT NULL, kind TEXT NOT NULL, ts INTEGER NOT NULL,
               PRIMARY KEY (host, kind, ts));
             CREATE TABLE IF NOT EXISTS rollups (
               host TEXT NOT NULL, metric TEXT NOT NULL, minute INTEGER NOT NULL,
               n INTEGER NOT NULL, sum REAL NOT NULL, min REAL NOT NULL, max REAL NOT NULL,
               PRIMARY KEY (host, metric, minute));",
        )
        .map_err(e)?;
        Ok(Self { db: Mutex::new(db) })
    }

    fn lock(&self) -> Result<std::sync::MutexGuard<'_, Connection>> {
        self.db.lock().map_err(|_| "the hub database lock is poisoned".to_string())
    }

    /// Records `data` for one item if it changed. Returns whether it stored an event.
    pub fn record(&self, ts: i64, host: &str, kind: &str, key: &str, data: Option<&Value>) -> Result<bool> {
        let db = self.lock()?;
        let last: Option<Option<String>> = db
            .query_row(
                "SELECT data FROM events WHERE host = ?1 AND kind = ?2 AND key = ?3 ORDER BY ts DESC, id DESC LIMIT 1",
                params![host, kind, key],
                |r| r.get(0),
            )
            .optional()
            .map_err(e)?;
        let new = data.map(Value::to_string);
        match (&last, &new) {
            (None, None) => return Ok(false),           // never seen, and still gone
            (Some(a), b) if a == b => return Ok(false), // unchanged
            _ => {}
        }
        db.execute(
            "INSERT INTO events (ts, host, kind, key, data) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![ts, host, kind, key, new],
        )
        .map_err(e)?;
        Ok(true)
    }

    /// Records a whole set of items of one kind for a host: each present item
    /// is recorded, and items seen before but missing now are marked gone.
    /// Returns how many events it stored.
    pub fn record_set(&self, ts: i64, host: &str, kind: &str, items: &BTreeMap<String, Value>) -> Result<usize> {
        let mut n = 0;
        for (k, v) in items {
            n += usize::from(self.record(ts, host, kind, k, Some(v))?);
        }
        let present: Vec<String> =
            self.at(i64::MAX, Some(host))?.into_iter().filter(|i| i.kind == kind).map(|i| i.key).collect();
        for k in present {
            if !items.contains_key(&k) {
                n += usize::from(self.record(ts, host, kind, &k, None)?);
            }
        }
        Ok(n)
    }

    /// The inventory at time `t`: every item whose last event at or before t
    /// still has data, with when it last changed.
    pub fn at(&self, t: i64, host: Option<&str>) -> Result<Vec<Item>> {
        let db = self.lock()?;
        let mut q = db
            .prepare(
                "SELECT e.host, e.kind, e.key, e.data, e.ts FROM events e
                 JOIN (SELECT host, kind, key, MAX(id) AS id FROM events
                       WHERE ts <= ?1 AND (?2 IS NULL OR host = ?2) GROUP BY host, kind, key) last
                   ON e.id = last.id
                 WHERE e.data IS NOT NULL ORDER BY e.host, e.kind, e.key",
            )
            .map_err(e)?;
        let rows = q
            .query_map(params![t, host], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get(4)?,
                ))
            })
            .map_err(e)?;
        let mut out = Vec::new();
        for row in rows {
            let (host, kind, key, data, since) = row.map_err(e)?;
            let data = serde_json::from_str(&data).map_err(|x| x.to_string())?;
            out.push(Item { host, kind, key, data, since });
        }
        Ok(out)
    }

    /// Events between `from` and `to` (inclusive), oldest first, at most `limit`.
    pub fn events(&self, from: i64, to: i64, host: Option<&str>, limit: usize) -> Result<Vec<Value>> {
        let db = self.lock()?;
        let mut q = db
            .prepare(
                "SELECT ts, host, kind, key, data FROM events
                 WHERE ts >= ?1 AND ts <= ?2 AND (?3 IS NULL OR host = ?3) ORDER BY ts, id LIMIT ?4",
            )
            .map_err(e)?;
        let rows = q
            .query_map(params![from, to, host, limit as i64], |r| {
                let data: Option<String> = r.get(4)?;
                Ok(json!({
                    "ts": r.get::<_, i64>(0)?, "host": r.get::<_, String>(1)?, "kind": r.get::<_, String>(2)?,
                    "key": r.get::<_, String>(3)?,
                    "data": data.and_then(|d| serde_json::from_str::<Value>(&d).ok()),
                }))
            })
            .map_err(e)?;
        rows.collect::<std::result::Result<_, _>>().map_err(e)
    }

    /// One numeric sample, into the raw table and its minute's rollup.
    pub fn sample(&self, ts: i64, host: &str, metric: &str, v: f64) -> Result<()> {
        if !v.is_finite() {
            return Err(format!("{metric}: not a number"));
        }
        let mut db = self.lock()?;
        let tx = db.transaction().map_err(e)?;
        tx.execute("INSERT INTO samples (host, metric, ts, v) VALUES (?1, ?2, ?3, ?4)", params![host, metric, ts, v])
            .map_err(e)?;
        tx.execute(
            "INSERT INTO rollups (host, metric, minute, n, sum, min, max) VALUES (?1, ?2, ?3, 1, ?4, ?4, ?4)
             ON CONFLICT (host, metric, minute) DO UPDATE SET
               n = n + 1, sum = sum + excluded.sum, min = MIN(min, excluded.min), max = MAX(max, excluded.max)",
            params![host, metric, ts - ts.rem_euclid(MINUTE), v],
        )
        .map_err(e)?;
        tx.commit().map_err(e)
    }

    /// History of one metric. Ranges within the raw window come back raw;
    /// longer ones as minute averages with min and max. Missing minutes are
    /// simply absent: the caller draws a gap.
    pub fn history(&self, host: &str, metric: &str, from: i64, to: i64, now: i64) -> Result<Value> {
        let db = self.lock()?;
        let raw = from >= now - RAW_KEEP_MS && to - from <= 6 * 3600 * 1000;
        let points: Vec<Value> = if raw {
            let mut q = db
                .prepare(
                    "SELECT ts, v FROM samples WHERE host = ?1 AND metric = ?2 AND ts >= ?3 AND ts <= ?4 ORDER BY ts",
                )
                .map_err(e)?;
            q.query_map(params![host, metric, from, to], |r| {
                Ok(json!({ "ts": r.get::<_, i64>(0)?, "v": r.get::<_, f64>(1)? }))
            })
            .map_err(e)?
            .collect::<std::result::Result<_, _>>()
            .map_err(e)?
        } else {
            let mut q = db
                .prepare(
                    "SELECT minute, sum / n, min, max FROM rollups
                     WHERE host = ?1 AND metric = ?2 AND minute >= ?3 AND minute <= ?4 ORDER BY minute",
                )
                .map_err(e)?;
            q.query_map(params![host, metric, from - from.rem_euclid(MINUTE), to], |r| {
                Ok(json!({ "ts": r.get::<_, i64>(0)?, "v": r.get::<_, f64>(1)?, "min": r.get::<_, f64>(2)?, "max": r.get::<_, f64>(3)? }))
            })
            .map_err(e)?
            .collect::<std::result::Result<_, _>>()
            .map_err(e)?
        };
        Ok(
            json!({ "host": host, "metric": metric, "resolution": if raw { "raw" } else { "minute" }, "points": points }),
        )
    }

    /// Marks one reported entry as taken. False if it was already taken, so a
    /// batch sent again after a lost answer isn't counted twice.
    pub fn first_report(&self, host: &str, kind: &str, ts: i64) -> Result<bool> {
        let db = self.lock()?;
        let n = db
            .execute("INSERT OR IGNORE INTO reports (host, kind, ts) VALUES (?1, ?2, ?3)", params![host, kind, ts])
            .map_err(e)?;
        Ok(n == 1)
    }

    /// Drops raw samples older than 48 h and rollups older than 30 days.
    /// Change events are kept: they're small, and the map's past depends on them.
    pub fn prune(&self, now: i64) -> Result<(usize, usize)> {
        let db = self.lock()?;
        let a = db.execute("DELETE FROM samples WHERE ts < ?1", params![now - RAW_KEEP_MS]).map_err(e)?;
        let b = db.execute("DELETE FROM rollups WHERE minute < ?1", params![now - ROLLUP_KEEP_MS]).map_err(e)?;
        // a report older than the raw window can't come back as a duplicate that matters
        db.execute("DELETE FROM reports WHERE ts < ?1", params![now - RAW_KEEP_MS]).map_err(e)?;
        Ok((a, b))
    }
}

/// One item of the inventory.
#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    pub host: String,
    pub kind: String,
    pub key: String,
    pub data: Value,
    /// When it last changed (Unix ms).
    pub since: i64,
}

impl Item {
    pub fn to_json(&self) -> Value {
        json!({ "host": self.host, "kind": self.kind, "key": self.key, "data": self.data, "since": self.since })
    }
}

/// A `net.snapshot` result → the items the hub tracks, by kind and key:
/// interfaces by name, neighbours by IP, Tailscale peers by host name,
/// containers by name. Volatile fields (counters, timestamps) are left out
/// so that only real changes become events.
pub fn snapshot_items(snap: &Value) -> BTreeMap<&'static str, BTreeMap<String, Value>> {
    let mut out: BTreeMap<&'static str, BTreeMap<String, Value>> = BTreeMap::new();
    let arr = |v: &Value, k: &str| v.get(k).and_then(Value::as_array).cloned().unwrap_or_default();
    for i in arr(snap, "interfaces") {
        if i["kind"] == "veth" || i["kind"] == "loopback" {
            continue;
        }
        if let Some(n) = i["name"].as_str() {
            out.entry("interface")
                .or_default()
                .insert(n.into(), json!({ "kind": i["kind"], "up": i["up"], "mac": i["mac"], "addrs": i["addrs"] }));
        }
    }
    for n in arr(snap, "neighbours") {
        if let Some(ip) = n["ip"].as_str() {
            out.entry("neighbour").or_default().insert(ip.into(), json!({ "mac": n["mac"], "dev": n["dev"] }));
        }
    }
    if let Some(ts) = snap.get("tailscale").filter(|t| !t.is_null()) {
        for p in arr(ts, "peers") {
            if let Some(h) = p["host"].as_str() {
                out.entry("peer")
                    .or_default()
                    .insert(h.into(), json!({ "ips": p["ips"], "os": p["os"], "online": p["online"] }));
            }
        }
    }
    if let Some(d) = snap.get("docker").filter(|d| !d.is_null()) {
        for c in arr(d, "containers") {
            if let Some(n) = c["name"].as_str() {
                out.entry("container")
                    .or_default()
                    .insert(n.into(), json!({ "image": c["image"], "state": c["state"], "networks": c["networks"] }));
            }
        }
    }
    out
}

/// The kinds `snapshot_items` can return, so a kind that vanished entirely
/// (Docker stopped) still has its items marked gone.
pub const SNAPSHOT_KINDS: [&str; 4] = ["interface", "neighbour", "peer", "container"];
