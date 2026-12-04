//! The registry on disk: `<state>/registry/registry.db` (docs/REGISTRY.md §2).
//! WAL with `synchronous = FULL`, one transaction per change, so a power cut
//! loses at most the change in flight. Intended (what Tada set) and observed
//! (the last check-in) are kept in separate tables. Times are Unix ms.

use std::path::Path;
use std::sync::Mutex;

use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};

pub type Result<T> = std::result::Result<T, String>;

fn e(err: rusqlite::Error) -> String {
    err.to_string()
}

pub const ROLES: &[&str] = &["root", "admin", "associate"];
pub const TRUST: &[&str] = &["discovered", "pending", "registered", "revoked"];

pub struct Store {
    db: Mutex<Connection>,
}

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|x| x.to_string())?;
        }
        Self::init(Connection::open(path).map_err(e)?)
    }

    pub fn memory() -> Result<Self> {
        Self::init(Connection::open_in_memory().map_err(e)?)
    }

    fn init(db: Connection) -> Result<Self> {
        db.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = FULL;
             PRAGMA foreign_keys = ON;
             CREATE TABLE IF NOT EXISTS devices (
               id TEXT PRIMARY KEY, name TEXT NOT NULL, role TEXT NOT NULL DEFAULT 'associate',
               parent TEXT, trust TEXT NOT NULL, location TEXT, notes TEXT,
               always_on INTEGER NOT NULL DEFAULT 0, claimed TEXT, created_at INTEGER NOT NULL);
             CREATE TABLE IF NOT EXISTS interfaces (
               device TEXT NOT NULL REFERENCES devices(id) ON DELETE CASCADE, mac TEXT NOT NULL,
               name TEXT, reserved_ip TEXT, static_ip TEXT, PRIMARY KEY (device, mac));
             CREATE TABLE IF NOT EXISTS expectations (
               device TEXT NOT NULL REFERENCES devices(id) ON DELETE CASCADE, service TEXT NOT NULL,
               may_restart INTEGER NOT NULL DEFAULT 0, PRIMARY KEY (device, service));
             CREATE TABLE IF NOT EXISTS checkins (
               device TEXT PRIMARY KEY REFERENCES devices(id) ON DELETE CASCADE, ts INTEGER NOT NULL, data TEXT NOT NULL);
             CREATE TABLE IF NOT EXISTS events (
               id INTEGER PRIMARY KEY, ts INTEGER NOT NULL, device TEXT, kind TEXT NOT NULL, data TEXT);
             CREATE INDEX IF NOT EXISTS events_ts ON events (ts);
             CREATE TABLE IF NOT EXISTS settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);",
        )
        .map_err(e)?;
        Ok(Self { db: Mutex::new(db) })
    }

    fn lock(&self) -> Result<std::sync::MutexGuard<'_, Connection>> {
        self.db.lock().map_err(|_| "The registry's lock is poisoned.".to_string())
    }

    /// Records an agent's check-in. An unknown key becomes `pending`, with
    /// what it says about itself kept as `claimed`. Returns (trust, events).
    pub fn checkin(&self, id: &str, ts: i64, data: &Value) -> Result<(String, Vec<String>)> {
        let mut db = self.lock()?;
        let tx = db.transaction().map_err(e)?;
        let mut evs = Vec::new();
        let host = data.get("hostname").and_then(Value::as_str).unwrap_or("unknown").to_string();
        let trust: Option<String> =
            tx.query_row("SELECT trust FROM devices WHERE id = ?1", [id], |r| r.get(0)).optional().map_err(e)?;
        let trust = match trust {
            Some(t) => t,
            None => {
                tx.execute(
                    "INSERT INTO devices (id, name, trust, claimed, created_at) VALUES (?1, ?2, 'pending', ?3, ?4)",
                    params![id, host, data.to_string(), ts],
                )
                .map_err(e)?;
                evs.push("pending".to_string());
                // a new key claiming a registered device's name is worth a warning
                let clash: Option<String> = tx
                    .query_row(
                        "SELECT id FROM devices WHERE id != ?1 AND trust = 'registered' AND lower(name) = lower(?2)",
                        params![id, host],
                        |r| r.get(0),
                    )
                    .optional()
                    .map_err(e)?;
                if clash.is_some() {
                    evs.push("unknown-key-claims-name".to_string());
                }
                "pending".to_string()
            }
        };
        if trust == "revoked" {
            tx.commit().map_err(e)?;
            return Ok((trust, evs));
        }
        let prev: Option<String> =
            tx.query_row("SELECT data FROM checkins WHERE device = ?1", [id], |r| r.get(0)).optional().map_err(e)?;
        if let Some(prev) = prev.and_then(|p| serde_json::from_str::<Value>(&p).ok()) {
            let (a, b) = (crate::logic::reported_v4(&prev), crate::logic::reported_v4(data));
            if a != b {
                evs.push("addresses-changed".to_string());
            }
        }
        if trust == "pending" {
            tx.execute("UPDATE devices SET claimed = ?2 WHERE id = ?1", params![id, data.to_string()]).map_err(e)?;
        }
        tx.execute(
            "INSERT INTO checkins (device, ts, data) VALUES (?1, ?2, ?3)
             ON CONFLICT(device) DO UPDATE SET ts = excluded.ts, data = excluded.data",
            params![id, ts, data.to_string()],
        )
        .map_err(e)?;
        for k in &evs {
            tx.execute("INSERT INTO events (ts, device, kind, data) VALUES (?1, ?2, ?3, NULL)", params![ts, id, k])
                .map_err(e)?;
        }
        tx.commit().map_err(e)?;
        Ok((trust, evs))
    }

    pub fn event(&self, ts: i64, device: Option<&str>, kind: &str, data: Option<&Value>) -> Result<()> {
        self.lock()?
            .execute(
                "INSERT INTO events (ts, device, kind, data) VALUES (?1, ?2, ?3, ?4)",
                params![ts, device, kind, data.map(Value::to_string)],
            )
            .map(|_| ())
            .map_err(e)
    }

    pub fn set_trust(&self, id: &str, trust: &str, ts: i64, by: &str) -> Result<bool> {
        if !TRUST.contains(&trust) {
            return Err(format!("Unknown trust state {trust}."));
        }
        let mut db = self.lock()?;
        let tx = db.transaction().map_err(e)?;
        let n = tx.execute("UPDATE devices SET trust = ?2 WHERE id = ?1", params![id, trust]).map_err(e)?;
        if n > 0 {
            tx.execute(
                "INSERT INTO events (ts, device, kind, data) VALUES (?1, ?2, ?3, ?4)",
                params![ts, id, trust, json!({ "by": by }).to_string()],
            )
            .map_err(e)?;
        }
        tx.commit().map_err(e)?;
        Ok(n > 0)
    }

    /// Adds a device Tada registers by hand (e.g. before its agent exists),
    /// or applies changes to one. Only the fields present are changed.
    pub fn update(&self, id: &str, p: &Value, ts: i64) -> Result<bool> {
        let mut db = self.lock()?;
        let tx = db.transaction().map_err(e)?;
        let exists: bool =
            tx.query_row("SELECT 1 FROM devices WHERE id = ?1", [id], |_| Ok(true)).optional().map_err(e)?.is_some();
        if !exists {
            let Some(name) = p.get("name").and_then(Value::as_str) else {
                return Err("A new device needs a name.".into());
            };
            tx.execute(
                "INSERT INTO devices (id, name, trust, created_at) VALUES (?1, ?2, 'registered', ?3)",
                params![id, name, ts],
            )
            .map_err(e)?;
        }
        for (col, key) in
            [("name", "name"), ("role", "role"), ("parent", "parent"), ("location", "location"), ("notes", "notes")]
        {
            if let Some(v) = p.get(key) {
                if key == "role" && !v.as_str().is_some_and(|r| ROLES.contains(&r)) {
                    return Err("role is root, admin or associate.".into());
                }
                if key == "parent" && v.as_str() == Some(id) {
                    return Err("A device can't be its own parent.".into());
                }
                tx.execute(&format!("UPDATE devices SET {col} = ?2 WHERE id = ?1"), params![id, v.as_str()])
                    .map_err(e)?;
            }
        }
        if let Some(v) = p.get("always_on").and_then(Value::as_bool) {
            tx.execute("UPDATE devices SET always_on = ?2 WHERE id = ?1", params![id, v]).map_err(e)?;
        }
        if let Some(list) = p.get("interfaces").and_then(Value::as_array) {
            tx.execute("DELETE FROM interfaces WHERE device = ?1", [id]).map_err(e)?;
            for i in list {
                let mac =
                    i.get("mac").and_then(Value::as_str).ok_or("Every interface needs a MAC.")?.to_ascii_lowercase();
                let (r, s) = (i.get("reserved_ip").and_then(Value::as_str), i.get("static_ip").and_then(Value::as_str));
                if r.is_some() && s.is_some() {
                    return Err(format!("{mac}: a reservation or a static IP, not both."));
                }
                tx.execute(
                    "INSERT INTO interfaces (device, mac, name, reserved_ip, static_ip) VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![id, mac, i.get("name").and_then(Value::as_str), r, s],
                )
                .map_err(e)?;
            }
        }
        if let Some(list) = p.get("expectations").and_then(Value::as_array) {
            tx.execute("DELETE FROM expectations WHERE device = ?1", [id]).map_err(e)?;
            for x in list {
                let svc = x.get("service").and_then(Value::as_str).ok_or("Every expectation needs a service.")?;
                let may = x.get("may_restart").and_then(Value::as_bool).unwrap_or(false);
                tx.execute(
                    "INSERT INTO expectations (device, service, may_restart) VALUES (?1, ?2, ?3)",
                    params![id, svc, may],
                )
                .map_err(e)?;
            }
        }
        tx.execute(
            "INSERT INTO events (ts, device, kind, data) VALUES (?1, ?2, ?3, ?4)",
            params![ts, id, if exists { "updated" } else { "added" }, p.to_string()],
        )
        .map_err(e)?;
        tx.commit().map_err(e)?;
        Ok(!exists)
    }

    /// Forgets a device; its events stay.
    pub fn remove(&self, id: &str, ts: i64) -> Result<bool> {
        let db = self.lock()?;
        db.execute("UPDATE devices SET parent = NULL WHERE parent = ?1", [id]).map_err(e)?;
        let n = db.execute("DELETE FROM devices WHERE id = ?1", [id]).map_err(e)?;
        if n > 0 {
            db.execute("INSERT INTO events (ts, device, kind, data) VALUES (?1, ?2, 'removed', NULL)", params![ts, id])
                .map_err(e)?;
        }
        Ok(n > 0)
    }

    /// Every device with its intended config and last check-in (raw rows;
    /// lib.rs adds the derived status and discrepancies).
    pub fn devices(&self) -> Result<Vec<Value>> {
        let db = self.lock()?;
        let mut q = db
            .prepare(
                "SELECT d.id, d.name, d.role, d.parent, d.trust, d.location, d.notes, d.always_on, d.claimed, d.created_at,
                        c.ts, c.data
                 FROM devices d LEFT JOIN checkins c ON c.device = d.id ORDER BY d.created_at, d.id",
            )
            .map_err(e)?;
        let rows = q
            .query_map([], |r| {
                Ok(json!({
                    "id": r.get::<_, String>(0)?, "name": r.get::<_, String>(1)?, "role": r.get::<_, String>(2)?,
                    "parent": r.get::<_, Option<String>>(3)?, "trust": r.get::<_, String>(4)?,
                    "location": r.get::<_, Option<String>>(5)?, "notes": r.get::<_, Option<String>>(6)?,
                    "always_on": r.get::<_, bool>(7)?,
                    "claimed": r.get::<_, Option<String>>(8)?.and_then(|s| serde_json::from_str::<Value>(&s).ok()),
                    "created_at": r.get::<_, i64>(9)?,
                    "last_checkin": r.get::<_, Option<i64>>(10)?,
                    "observed": r.get::<_, Option<String>>(11)?.and_then(|s| serde_json::from_str::<Value>(&s).ok()),
                }))
            })
            .map_err(e)?
            .collect::<std::result::Result<Vec<_>, _>>()
            .map_err(e)?;
        let mut out = Vec::with_capacity(rows.len());
        for mut d in rows {
            let id = d["id"].as_str().unwrap_or("").to_string();
            let mut qi = db
                .prepare("SELECT mac, name, reserved_ip, static_ip FROM interfaces WHERE device = ?1 ORDER BY mac")
                .map_err(e)?;
            let ifs = qi
                .query_map([&id], |r| {
                    Ok(json!({ "mac": r.get::<_, String>(0)?, "name": r.get::<_, Option<String>>(1)?,
                               "reserved_ip": r.get::<_, Option<String>>(2)?, "static_ip": r.get::<_, Option<String>>(3)? }))
                })
                .map_err(e)?
                .collect::<std::result::Result<Vec<_>, _>>()
                .map_err(e)?;
            let mut qe = db
                .prepare("SELECT service, may_restart FROM expectations WHERE device = ?1 ORDER BY service")
                .map_err(e)?;
            let exs = qe
                .query_map([&id], |r| {
                    Ok(json!({ "service": r.get::<_, String>(0)?, "may_restart": r.get::<_, bool>(1)? }))
                })
                .map_err(e)?
                .collect::<std::result::Result<Vec<_>, _>>()
                .map_err(e)?;
            d["interfaces"] = json!(ifs);
            d["expectations"] = json!(exs);
            out.push(d);
        }
        Ok(out)
    }

    pub fn events(&self, device: Option<&str>, limit: i64) -> Result<Vec<Value>> {
        let db = self.lock()?;
        let mut q = db
            .prepare(
                "SELECT ts, device, kind, data FROM events WHERE (?1 IS NULL OR device = ?1) ORDER BY id DESC LIMIT ?2",
            )
            .map_err(e)?;
        q.query_map(params![device, limit], |r| {
            Ok(json!({ "ts": r.get::<_, i64>(0)?, "device": r.get::<_, Option<String>>(1)?, "kind": r.get::<_, String>(2)?,
                       "data": r.get::<_, Option<String>>(3)?.and_then(|s| serde_json::from_str::<Value>(&s).ok()) }))
        })
        .map_err(e)?
        .collect::<std::result::Result<Vec<_>, _>>()
        .map_err(e)
    }

    pub fn setting(&self, key: &str) -> Result<Option<Value>> {
        let db = self.lock()?;
        let v: Option<String> =
            db.query_row("SELECT value FROM settings WHERE key = ?1", [key], |r| r.get(0)).optional().map_err(e)?;
        Ok(v.and_then(|s| serde_json::from_str(&s).ok()))
    }

    pub fn set_setting(&self, key: &str, v: &Value) -> Result<()> {
        self.lock()?
            .execute(
                "INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                params![key, v.to_string()],
            )
            .map(|_| ())
            .map_err(e)
    }
}
