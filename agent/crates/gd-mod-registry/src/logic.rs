//! Pure rules (no I/O): derived status, intended-vs-observed discrepancies,
//! and the DHCP reservation plan (docs/REGISTRY.md §3, §4, §7).

use std::net::Ipv4Addr;

use serde_json::{Value, json};

/// A check-in is due every minute (docs/REGISTRY.md §3).
pub const INTERVAL_MS: i64 = 60_000;
pub const ONLINE_MS: i64 = 3 * INTERVAL_MS;
pub const STALE_MS: i64 = 15 * 60_000;
/// After the controller starts, devices that haven't checked in yet are
/// "waiting", not "missing", for this long (§5, the recovery window).
pub const RECOVERY_WINDOW_MS: i64 = 10 * 60_000;

/// online / stale / offline / waiting / never, from the last check-in time.
/// Derived on every read, never stored.
pub fn status(trust: &str, last: Option<i64>, now: i64, started: i64) -> &'static str {
    if trust == "discovered" {
        return "discovered";
    }
    let in_window = now - started < RECOVERY_WINDOW_MS;
    match last {
        Some(t) if now - t <= ONLINE_MS => "online",
        Some(t) if now - t <= STALE_MS => "stale",
        // seen before the controller restarted, not yet since: still coming back
        Some(t) if in_window && t < started => "waiting",
        Some(_) => "offline",
        None if in_window => "waiting",
        None => "never",
    }
}

/// The IPv4 addresses (without prefix) a check-in reports, per interface MAC.
pub fn reported_v4(checkin: &Value) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for i in checkin.get("interfaces").and_then(Value::as_array).into_iter().flatten() {
        let mac = i.get("mac").and_then(Value::as_str).unwrap_or("").to_ascii_lowercase();
        for a in i.get("addrs").and_then(Value::as_array).into_iter().flatten() {
            if let Some(ip) = a.as_str().and_then(|s| s.split('/').next())
                && ip.parse::<Ipv4Addr>().is_ok()
            {
                out.push((mac.clone(), ip.to_string()));
            }
        }
    }
    out
}

/// What a registered device's last check-in says against what Tada intends.
/// `intended` is the device row with `interfaces` and `expectations`.
pub fn discrepancies(intended: &Value, checkin: Option<&Value>, status: &str) -> Vec<Value> {
    let mut out = Vec::new();
    if matches!(status, "offline" | "never") {
        out.push(json!({ "kind": "missing", "detail": "No check-in within the offline threshold." }));
    }
    let Some(c) = checkin else { return out };
    let got = reported_v4(c);
    let macs: Vec<String> = c
        .get("interfaces")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|i| i.get("mac").and_then(Value::as_str))
        .map(str::to_ascii_lowercase)
        .collect();
    for i in intended.get("interfaces").and_then(Value::as_array).into_iter().flatten() {
        let mac = i.get("mac").and_then(Value::as_str).unwrap_or("").to_ascii_lowercase();
        if !macs.contains(&mac) {
            out.push(json!({ "kind": "changed-interface", "detail": format!("Expected interface {mac} wasn't in the last check-in.") }));
            continue;
        }
        let want = i.get("reserved_ip").or_else(|| i.get("static_ip")).and_then(Value::as_str);
        if let Some(want) = want {
            let has: Vec<&str> = got.iter().filter(|(m, _)| *m == mac).map(|(_, ip)| ip.as_str()).collect();
            if !has.contains(&want) {
                out.push(json!({ "kind": "ip-mismatch",
                    "detail": format!("{mac} should be {want}, reported {}.", if has.is_empty() { "no IPv4 address".into() } else { has.join(", ") }) }));
            }
        }
    }
    let running: Vec<(&str, bool)> = c
        .get("services")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|s| Some((s.get("name")?.as_str()?, s.get("running")?.as_bool()?)))
        .collect();
    for e in intended.get("expectations").and_then(Value::as_array).into_iter().flatten() {
        let Some(name) = e.get("service").and_then(Value::as_str) else { continue };
        match running.iter().find(|(n, _)| *n == name) {
            Some((_, true)) => {}
            Some((_, false)) => out.push(json!({ "kind": "service-down", "detail": format!("{name} isn't running.") })),
            None => out.push(json!({ "kind": "service-down", "detail": format!("{name} wasn't reported.") })),
        }
    }
    out
}

fn v4(s: &str) -> Option<u32> {
    s.parse::<Ipv4Addr>().ok().map(u32::from)
}

/// Proposes one address per interface that has none intended yet: inside the
/// subnet, outside the DHCP pool, not the gateway, and not any address seen in
/// use. Fails with a plain reason instead of guessing (e.g. the pool unknown).
pub fn dhcp_plan(
    cidr: &str,
    gateway: &str,
    pool: Option<(&str, &str)>,
    used: &[String],
    wanted: &[(String, String, String)], // (device name, interface, mac)
) -> Result<Vec<Value>, String> {
    let (net, prefix) = cidr.split_once('/').ok_or("The subnet isn't known.")?;
    let prefix: u32 = prefix.parse().map_err(|_| "The subnet isn't valid.")?;
    if !(16..=30).contains(&prefix) {
        return Err("Only IPv4 subnets from /16 to /30 are planned.".into());
    }
    let mask = u32::MAX << (32 - prefix);
    let base = v4(net).ok_or("The subnet isn't valid.")? & mask;
    let last = base | !mask;
    let (ps, pe) = match pool {
        Some((a, b)) => (v4(a).ok_or("The pool start isn't valid.")?, v4(b).ok_or("The pool end isn't valid.")?),
        None => {
            return Err(
                "The router's DHCP pool isn't known. Enter its start and end (on the router's LAN page).".into()
            );
        }
    };
    if ps > pe || ps & mask != base || pe & mask != base {
        return Err("The DHCP pool isn't inside the subnet.".into());
    }
    let gw = v4(gateway).ok_or("The gateway isn't known.")?;
    let taken: Vec<u32> = used.iter().filter_map(|s| v4(s)).collect();
    let mut next = base + 1;
    let mut out = Vec::new();
    for (dev, ifname, mac) in wanted {
        while next < last && ((ps..=pe).contains(&next) || next == gw || taken.contains(&next) || next & 0xff >= 250) {
            next += 1;
        }
        if next >= last {
            return Err("No free addresses outside the DHCP pool.".into());
        }
        out.push(json!({ "device": dev, "interface": ifname, "mac": mac, "ip": Ipv4Addr::from(next).to_string(),
            "why": "In the subnet, outside the router's DHCP pool, not the gateway, and not seen in use." }));
        next += 1;
    }
    Ok(out)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn status_windows() {
        let s = 1_000_000_000;
        assert_eq!(status("registered", None, s + 1000, s), "waiting");
        assert_eq!(status("registered", None, s + RECOVERY_WINDOW_MS + 1, s), "never");
        assert_eq!(status("registered", Some(s + 1000), s + 2000, s), "online");
        assert_eq!(status("registered", Some(s), s + ONLINE_MS + 1, s - 1), "stale");
        assert_eq!(status("registered", Some(s - 5), s + 1000, s), "online");
        assert_eq!(status("registered", Some(s - STALE_MS - 1), s + 10, s), "waiting");
        assert_eq!(status("registered", Some(s - STALE_MS - 1), s + RECOVERY_WINDOW_MS + 1, s), "offline");
        assert_eq!(status("discovered", None, s, s), "discovered");
    }

    #[test]
    fn ip_mismatch_service_down_and_missing_interface() {
        let intended = json!({
            "interfaces": [{ "mac": "AA:00:00:00:00:01", "reserved_ip": "192.168.1.20" }, { "mac": "aa:00:00:00:00:02" }],
            "expectations": [{ "service": "glassdeckd" }, { "service": "tailscaled" }],
        });
        let c = json!({
            "interfaces": [{ "mac": "aa:00:00:00:00:01", "addrs": ["192.168.1.77/24", "fe80::1/64"] }],
            "services": [{ "name": "glassdeckd", "running": true }, { "name": "tailscaled", "running": false }],
        });
        let d = discrepancies(&intended, Some(&c), "online");
        let kinds: Vec<&str> = d.iter().map(|x| x["kind"].as_str().unwrap()).collect();
        assert_eq!(kinds, ["ip-mismatch", "changed-interface", "service-down"]);
        assert!(d[0]["detail"].as_str().unwrap().contains("192.168.1.77"));
        assert_eq!(discrepancies(&intended, None, "offline")[0]["kind"], "missing");
        assert!(discrepancies(&intended, None, "waiting").is_empty(), "no alarm inside the recovery window");
    }

    #[test]
    fn dhcp_plan_avoids_pool_gateway_and_used() {
        let used = vec!["192.168.1.2".to_string(), "192.168.1.4".to_string()];
        let want = vec![
            ("Archie".into(), "eno1".into(), "m1".into()),
            ("N95".into(), "enp1s0".into(), "m2".into()),
            ("Inspiron".into(), "wlp2s0".into(), "m3".into()),
        ];
        let p =
            dhcp_plan("192.168.1.0/24", "192.168.1.1", Some(("192.168.1.64", "192.168.1.253")), &used, &want).unwrap();
        let ips: Vec<&str> = p.iter().map(|x| x["ip"].as_str().unwrap()).collect();
        assert_eq!(ips, ["192.168.1.3", "192.168.1.5", "192.168.1.6"]);
        assert!(dhcp_plan("192.168.1.0/24", "192.168.1.1", None, &used, &want).unwrap_err().contains("pool"));
        assert!(
            dhcp_plan("192.168.1.0/24", "192.168.1.1", Some(("192.168.1.1", "192.168.1.253")), &used, &want).is_err()
        );
    }
}
