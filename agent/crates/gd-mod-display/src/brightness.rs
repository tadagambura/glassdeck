//! Monitor brightness over DDC/CI, with `ddcutil`.
//!
//! Desktop monitors take brightness over their video cable (VCP feature
//! 0x10). Not every monitor or cable passes it, and ddcutil needs the i2c
//! devices to be readable, so a monitor that doesn't answer is reported as
//! such instead of guessed at. ddcutil is slow (~0.2–1 s a call), so the
//! buses are learnt once and reads are on request.

use std::collections::BTreeMap;
use std::time::Duration;

use tokio::process::Command;

/// Mutter connector (e.g. "HDMI-1") → i2c bus number, from `ddcutil detect --brief`.
pub fn parse_detect(out: &str) -> BTreeMap<String, u32> {
    let mut map = BTreeMap::new();
    let mut bus = None;
    let mut valid = false;
    for line in out.lines().map(str::trim) {
        if line.starts_with("Display ") || line.starts_with("Invalid display") || line.starts_with("Phantom display") {
            bus = None;
            valid = line.starts_with("Display ");
        } else if let Some(b) = line.strip_prefix("I2C bus:").filter(|_| valid) {
            bus = b.trim().strip_prefix("/dev/i2c-").and_then(|n| n.parse().ok());
        } else if let Some(c) = line.strip_prefix("DRM connector:")
            && let Some(b) = bus
        {
            map.insert(mutter_name(c.trim()), b);
        }
    }
    map
}

/// The kernel's DRM name ("card1-HDMI-A-1") as GNOME names it ("HDMI-1").
pub fn mutter_name(drm: &str) -> String {
    let n = drm.split_once('-').map_or(drm, |(card, rest)| if card.starts_with("card") { rest } else { drm });
    n.replacen("HDMI-A-", "HDMI-", 1).replacen("DVI-D-", "DVI-", 1)
}

/// (current, max) from `ddcutil getvcp 10 --brief` ("VCP 10 C 90 100").
pub fn parse_getvcp(out: &str) -> Option<(u32, u32)> {
    let line = out.lines().find(|l| l.trim_start().starts_with("VCP 10 "))?;
    let f: Vec<&str> = line.split_whitespace().collect();
    match f.as_slice() {
        ["VCP", "10", "C", cur, max, ..] => Some((cur.parse().ok()?, max.parse().ok()?)),
        _ => None,
    }
}

async fn ddcutil(args: &[String]) -> Result<String, String> {
    let out =
        tokio::time::timeout(Duration::from_secs(15), Command::new("ddcutil").args(args).kill_on_drop(true).output())
            .await
            .map_err(|_| "The monitor didn't answer in time.".to_string())?
            .map_err(|e| format!("ddcutil isn't usable: {e}"))?;
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    if out.status.success() {
        Ok(text)
    } else {
        let err = String::from_utf8_lossy(&out.stderr);
        Err(format!(
            "The monitor refused: {}",
            err.lines().chain(text.lines()).find(|l| !l.trim().is_empty()).unwrap_or("no reason")
        ))
    }
}

/// Connectors whose monitors answer DDC/CI, with their i2c bus.
pub async fn detect() -> Result<BTreeMap<String, u32>, String> {
    ddcutil(&["detect".into(), "--brief".into()]).await.map(|o| parse_detect(&o))
}

pub async fn get(bus: u32) -> Result<(u32, u32), String> {
    let o = ddcutil(&["--bus".into(), bus.to_string(), "getvcp".into(), "10".into(), "--brief".into()]).await?;
    parse_getvcp(&o).ok_or_else(|| "The monitor doesn't report its brightness.".to_string())
}

pub async fn set(bus: u32, value: u32) -> Result<(), String> {
    ddcutil(&["--bus".into(), bus.to_string(), "setvcp".into(), "10".into(), value.to_string()]).await.map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Tada's i7, as ddcutil saw it.
    const DETECT: &str = "Discarding cached sleep adjustment data for bus /dev/i2c-3. EDID has changed.
Display 1
   I2C bus:          /dev/i2c-3
   DRM connector:    card1-HDMI-A-1
   drm_connector_id: 0
   Monitor:          RTK:RTK FHD:J257M96B00FL

Display 2
   I2C bus:          /dev/i2c-4
   DRM connector:    card1-DP-1
   drm_connector_id: 0
   Monitor:          LEN:L24i-4A:URHR5F6C

Invalid display
   I2C bus:          /dev/i2c-7
   DRM connector:    card1-eDP-1
";

    #[test]
    fn detect_maps_gnome_connectors_to_buses() {
        let m = parse_detect(DETECT);
        assert_eq!(m.get("HDMI-1"), Some(&3));
        assert_eq!(m.get("DP-1"), Some(&4));
        assert_eq!(m.get("eDP-1"), None, "a monitor that doesn't answer DDC isn't offered");
        assert_eq!(m.len(), 2);
    }

    #[test]
    fn names_and_values_parse() {
        assert_eq!(mutter_name("card0-DP-2"), "DP-2");
        assert_eq!(mutter_name("card1-HDMI-A-2"), "HDMI-2");
        assert_eq!(parse_getvcp("VCP 10 C 90 100\n"), Some((90, 100)));
        assert_eq!(parse_getvcp("VCP 10 ERR\n"), None);
        assert_eq!(parse_getvcp(""), None);
    }
}
