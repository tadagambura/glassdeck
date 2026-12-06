//! Wake-on-LAN: the "magic packet" (6 × 0xFF, then the MAC 16 times) sent by
//! UDP broadcast. The PC tells the deck its MACs in `session.hello` as
//! `host.macs` (wired first), and the deck remembers them for when it's off.

use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket};

/// "aa:bb:cc:dd:ee:ff" (or with '-') as bytes.
pub fn parse_mac(s: &str) -> Option<[u8; 6]> {
    let parts: Vec<&str> = s.split([':', '-']).collect();
    if parts.len() != 6 {
        return None;
    }
    let mut mac = [0u8; 6];
    for (b, p) in mac.iter_mut().zip(parts) {
        if p.len() != 2 {
            return None;
        }
        *b = u8::from_str_radix(p, 16).ok()?;
    }
    (mac != [0; 6] && mac != [0xff; 6]).then_some(mac)
}

pub fn magic_packet(mac: [u8; 6]) -> [u8; 102] {
    let mut p = [0xffu8; 102];
    for i in 1..17 {
        p[i * 6..(i + 1) * 6].copy_from_slice(&mac);
    }
    p
}

/// Where to send: the limited broadcast, and the /24 broadcast of each private
/// IPv4 known for the PC (a router may only pass that one). Port 9 ("discard"), the usual one.
pub fn targets(addrs: &[String]) -> Vec<SocketAddr> {
    let mut t = vec![SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::BROADCAST, 9))];
    for a in addrs {
        if let Ok(SocketAddr::V4(a)) = a.parse::<SocketAddr>()
            && a.ip().is_private()
        {
            let [x, y, z, _] = a.ip().octets();
            let to = SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::new(x, y, z, 255), 9));
            if !t.contains(&to) {
                t.push(to);
            }
        }
    }
    t
}

/// Sends one packet per MAC to every target, three times (UDP may drop one).
/// Returns how many were sent; an error only if none could be.
pub fn send(macs: &[[u8; 6]], addrs: &[String]) -> std::io::Result<usize> {
    let sock = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))?;
    sock.set_broadcast(true)?;
    let mut sent = 0;
    let mut last_err = None;
    let targets = targets(addrs);
    for _ in 0..3 {
        for mac in macs {
            let p = magic_packet(*mac);
            for to in &targets {
                match sock.send_to(&p, to) {
                    Ok(_) => sent += 1,
                    Err(e) => last_err = Some(e),
                }
            }
        }
    }
    match (sent, last_err) {
        (0, Some(e)) => Err(e),
        _ => Ok(sent),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn macs_and_packets() {
        let mac = parse_mac("AA:bb:cc:00:11:22").unwrap();
        assert_eq!(mac, [0xaa, 0xbb, 0xcc, 0x00, 0x11, 0x22]);
        assert_eq!(parse_mac("aa-bb-cc-00-11-22"), Some(mac));
        for bad in
            ["", "aa:bb:cc:00:11", "aa:bb:cc:00:11:2g", "00:00:00:00:00:00", "ff:ff:ff:ff:ff:ff", "aaa:b:cc:00:11:22"]
        {
            assert_eq!(parse_mac(bad), None, "{bad}");
        }
        let p = magic_packet(mac);
        assert_eq!(&p[..6], &[0xff; 6]);
        assert!(p[6..].chunks(6).all(|c| c == mac));
    }

    #[test]
    fn where_it_goes() {
        let many = |a: &[&str]| {
            let a: Vec<String> = a.iter().map(|s| s.to_string()).collect();
            targets(&a).iter().map(|t| t.to_string()).collect::<Vec<_>>()
        };
        let all = |a: &str| many(&[a]);
        assert_eq!(all("192.168.1.50:8788"), ["255.255.255.255:9", "192.168.1.255:9"]);
        assert_eq!(all("pc.lan:8788"), ["255.255.255.255:9"]);
        assert_eq!(all("[fd00::5]:8788"), ["255.255.255.255:9"]);
        assert_eq!(all("8.8.8.8:8788"), ["255.255.255.255:9"], "never a public subnet");
        assert_eq!(
            many(&["pc.tail.ts.net:8788", "192.168.1.50:8788", "192.168.1.51:8788"]),
            ["255.255.255.255:9", "192.168.1.255:9"],
            "a PC paired by name is woken through its LAN addresses, once per subnet"
        );
    }

    #[test]
    fn sends_a_packet_a_listener_can_read() {
        // to loopback instead of a broadcast, so it works anywhere
        let rx = UdpSocket::bind("127.0.0.1:0").unwrap();
        let tx = UdpSocket::bind("127.0.0.1:0").unwrap();
        let mac = parse_mac("02:00:00:00:00:01").unwrap();
        tx.send_to(&magic_packet(mac), rx.local_addr().unwrap()).unwrap();
        let mut buf = [0u8; 200];
        let n = rx.recv(&mut buf).unwrap();
        assert_eq!(n, 102);
        assert_eq!(&buf[6..12], &mac);
    }
}
