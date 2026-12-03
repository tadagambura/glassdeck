//! Announces `_glassdeck._tcp` on the LAN through Avahi (system D-Bus), so a
//! deck can list this PC without typing an address. The TXT record carries the
//! host id; decks still verify it by pinning, so a spoofed record gains nothing.

use zbus::OwnedObjectPath;

pub const SERVICE_TYPE: &str = "_glassdeck._tcp";

/// Keeps the announcement alive; dropping it (or the agent exiting) withdraws it.
pub struct Advert {
    _group: zbus::Proxy<'static>,
}

pub async fn start(bus: &zbus::Connection, name: &str, port: u16, host_id: &str) -> zbus::Result<Advert> {
    let server = zbus::Proxy::new(bus, "org.freedesktop.Avahi", "/", "org.freedesktop.Avahi.Server").await?;
    let path: OwnedObjectPath = server.call("EntryGroupNew", &()).await?;
    let group =
        zbus::Proxy::new_owned(bus.clone(), "org.freedesktop.Avahi", path, "org.freedesktop.Avahi.EntryGroup").await?;
    let txt: Vec<Vec<u8>> = vec![b"v=1".to_vec(), format!("id={host_id}").into_bytes()];
    // interface -1 and protocol -1 = all; flags 0; empty domain and host = defaults
    let _: () = group.call("AddService", &(-1i32, -1i32, 0u32, name, SERVICE_TYPE, "", "", port, txt)).await?;
    let _: () = group.call("Commit", &()).await?;
    Ok(Advert { _group: group })
}
