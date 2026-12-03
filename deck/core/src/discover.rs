//! Finding PCs on the LAN: DNS-SD `_glassdeck._tcp`, which glassdeckd
//! announces with TXT `v=1` and `id=<host id>`.
//!
//! What this finds is a hint, never trust. It fills in an address for
//! pairing, where the code and SPAKE2 decide. For a paired PC it can give a
//! new address after a DHCP change, where the pinned key still decides.

use std::collections::BTreeMap;
use std::net::{IpAddr, SocketAddr};
use std::time::{Duration, Instant};

use mdns_sd::{ServiceDaemon, ServiceEvent};
use serde::Serialize;

use crate::deck::DeckError;

pub const SERVICE: &str = "_glassdeck._tcp.local.";

/// A PC that answered on the LAN.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Found {
    /// Its announced name, e.g. "i7".
    pub name: String,
    /// The host id from TXT `id=`, if it's a well-formed one.
    pub id: Option<String>,
    /// "ip:port", most likely to work first: home-LAN IPv4, other IPv4,
    /// IPv6, loopback last. Link-local IPv6 is left out (it needs a scope).
    pub addrs: Vec<String>,
    /// This deck is already paired with it (same id).
    pub paired: bool,
}

/// Shapes one DNS-SD answer. `None` for anything that isn't a usable GlassDeck PC.
pub fn shape(fullname: &str, port: u16, ips: &[IpAddr], txt: &dyn Fn(&str) -> Option<String>) -> Option<Found> {
    if port == 0 || txt("v").as_deref() != Some("1") {
        return None;
    }
    let name = fullname.strip_suffix(&format!(".{SERVICE}")).unwrap_or(fullname);
    let name: String = name.chars().filter(|c| !c.is_control()).take(64).collect();
    let id =
        txt("id").filter(|id| id.len() == 64 && id.bytes().all(|b| b.is_ascii_hexdigit())).map(|id| id.to_lowercase());
    let mut ips: Vec<IpAddr> = ips
        .iter()
        .copied()
        .filter(|ip| match ip {
            IpAddr::V4(v4) => !v4.is_unspecified() && !v4.is_link_local() && !v4.is_multicast(),
            IpAddr::V6(v6) => !v6.is_unspecified() && !v6.is_multicast() && (v6.segments()[0] & 0xffc0) != 0xfe80,
        })
        .collect();
    order(&mut ips);
    if ips.is_empty() {
        return None;
    }
    Some(Found {
        name,
        id,
        addrs: ips.iter().map(|ip| SocketAddr::new(*ip, port).to_string()).collect(),
        paired: false,
    })
}

/// Most likely to reach the PC first. 192.168/16 and 10/8 are home and office
/// LANs; 172.16/12 is often a container bridge (Docker's 172.17.0.1), so later.
fn rank(ip: &IpAddr) -> u8 {
    match ip {
        IpAddr::V4(v4) if v4.is_loopback() => 9,
        IpAddr::V4(v4) if v4.octets()[0] == 192 || v4.octets()[0] == 10 => 0,
        IpAddr::V4(v4) if v4.is_private() => 2,
        IpAddr::V4(_) => 1,
        IpAddr::V6(v6) if v6.is_loopback() => 9,
        IpAddr::V6(_) => 5,
    }
}

fn order(ips: &mut Vec<IpAddr>) {
    ips.sort_by_key(|ip| (rank(ip), *ip));
    ips.dedup();
}

/// Listens for `wait` and returns every PC that answered, by name. Blocking:
/// call it from a blocking thread.
pub fn browse(wait: Duration) -> Result<Vec<Found>, DeckError> {
    let fail = |e: mdns_sd::Error| DeckError::new("discover", format!("Couldn't look for PCs on this network: {e}"));
    let mdns = ServiceDaemon::new().map_err(fail)?;
    let rx = mdns.browse(SERVICE).map_err(fail)?;
    let end = Instant::now() + wait;
    // the same PC answers on each interface: gather every address, then order them
    let mut found: BTreeMap<String, (Found, u16, Vec<IpAddr>)> = BTreeMap::new();
    while let Some(left) = end.checked_duration_since(Instant::now()) {
        match rx.recv_timeout(left) {
            Ok(ServiceEvent::ServiceResolved(s)) => {
                let ips: Vec<IpAddr> = s.addresses.iter().map(|a| a.to_ip_addr()).collect();
                let txt = |k: &str| s.txt_properties.get_property_val_str(k).map(str::to_string);
                if let Some(f) = shape(&s.fullname, s.port, &ips, &txt) {
                    let usable = f.addrs.iter().filter_map(|a| a.parse::<SocketAddr>().ok()).map(|a| a.ip());
                    let e = found.entry(s.fullname.clone()).or_insert_with(|| (f.clone(), s.port, Vec::new()));
                    e.2.extend(usable);
                }
            }
            Ok(_) => {}
            Err(_) => break,
        }
    }
    let _ = mdns.stop_browse(SERVICE);
    let _ = mdns.shutdown();
    Ok(found
        .into_values()
        .map(|(mut f, port, mut ips)| {
            order(&mut ips);
            f.addrs = ips.iter().map(|ip| SocketAddr::new(*ip, port).to_string()).collect();
            f
        })
        .collect())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn ips(list: &[&str]) -> Vec<IpAddr> {
        list.iter().map(|s| s.parse().unwrap()).collect()
    }

    #[test]
    fn shapes_an_answer() {
        let id = "2D".repeat(32);
        let txt = |k: &str| match k {
            "v" => Some("1".to_string()),
            "id" => Some(id.clone()),
            _ => None,
        };
        let all =
            ips(&["127.0.0.1", "fe80::1", "fd00::5", "172.17.0.1", "192.168.1.21", "169.254.3.3", "192.168.1.20"]);
        let f = shape("i7._glassdeck._tcp.local.", 8788, &all, &txt).unwrap();
        assert_eq!(f.name, "i7");
        assert_eq!(f.id, Some("2d".repeat(32)));
        assert_eq!(
            f.addrs,
            ["192.168.1.20:8788", "192.168.1.21:8788", "172.17.0.1:8788", "[fd00::5]:8788", "127.0.0.1:8788"]
        );
        assert!(!f.paired);
    }

    #[test]
    fn ignores_what_it_cannot_use() {
        let v1 = |k: &str| (k == "v").then(|| "1".to_string());
        let v2 = |k: &str| (k == "v").then(|| "2".to_string());
        let bad_id = |k: &str| match k {
            "v" => Some("1".to_string()),
            "id" => Some("not-hex".to_string()),
            _ => None,
        };
        let one = ips(&["10.0.0.2"]);
        assert!(shape("x._glassdeck._tcp.local.", 8788, &one, &v2).is_none(), "another protocol version");
        assert!(shape("x._glassdeck._tcp.local.", 0, &one, &v1).is_none(), "no port");
        assert!(shape("x._glassdeck._tcp.local.", 8788, &ips(&["fe80::1"]), &v1).is_none(), "only link-local");
        let f = shape("x._glassdeck._tcp.local.", 8788, &one, &bad_id).unwrap();
        assert_eq!(f.id, None, "a bad id is dropped, the address is kept");
    }

    /// Run on the LAN with glassdeckd up: cargo test -p gd-deck -- --ignored --nocapture
    #[test]
    #[ignore]
    fn finds_the_pcs_on_this_lan() {
        let found = browse(Duration::from_secs(3)).unwrap();
        println!("{found:#?}");
        assert!(!found.is_empty());
    }
}
