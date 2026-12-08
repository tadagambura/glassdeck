//! Displays › Monitors: the PC's real monitors, read and arranged through
//! Mutter's `org.gnome.Mutter.DisplayConfig` (what GNOME Settings uses).
//!
//! Reading is `GetCurrentState`. Changing is `ApplyMonitorsConfig` with
//! method 1 (temporary) first; the deck then has `REVERT_AFTER` to confirm
//! with `keep` (applied again with method 2, persistent, so GNOME remembers
//! it), or the old layout comes back by itself, like GNOME's own "Keep
//! changes?" dialog. Mutter's virtual monitors (Extra Display, `Meta-*`) are
//! listed but never arranged here.

use std::collections::HashMap;
use std::time::Duration;

use serde::Deserialize;
use serde_json::{Value as Json, json};
use zbus::{Connection, Proxy};
use zbus::{OwnedVariant as OwnedValue, Variant as Value};

pub const REVERT_AFTER: Duration = Duration::from_secs(15);
const DC: &str = "org.gnome.Mutter.DisplayConfig";
const DC_PATH: &str = "/org/gnome/Mutter/DisplayConfig";

type Props = HashMap<String, OwnedValue>;
type MonitorId = (String, String, String, String); // connector, vendor, product, serial
type Mode = (String, i32, i32, f64, f64, Vec<f64>, Props);
type Monitor = (MonitorId, Vec<Mode>, Props);
type Logical = (i32, i32, f64, u32, bool, Vec<MonitorId>, Props);
pub type State = (u32, Vec<Monitor>, Vec<Logical>, Props);

/// One logical monitor as `ApplyMonitorsConfig` takes it:
/// x, y, scale, transform, primary, [(connector, mode id)].
pub type ApplyLogical = (i32, i32, f64, u32, bool, Vec<(String, String)>);
/// The same on the wire: each monitor also takes a (here empty) property map.
type WireMonitor<'a> = (String, String, HashMap<String, Value<'a>>);
type WireLogical<'a> = (i32, i32, f64, u32, bool, Vec<WireMonitor<'a>>);

fn flag(p: &Props, key: &str) -> bool {
    p.get(key).and_then(|v| bool::try_from(v).ok()).unwrap_or(false)
}

fn text(p: &Props, key: &str) -> Option<String> {
    p.get(key).and_then(|v| <&str>::try_from(v).ok()).map(str::to_string)
}

fn is_virtual(connector: &str) -> bool {
    connector.starts_with("Meta-")
}

/// What GNOME Settings calls a monitor, such as `Lenovo Group Limited 24"`.
pub(crate) fn monitor_name(((_, vendor, product, _), _, p): &Monitor) -> String {
    text(p, "display-name").unwrap_or_else(|| format!("{vendor} {product}").trim().to_string())
}

/// The current mode id of a connector, if it is on.
fn current_mode(state: &State, connector: &str) -> Option<String> {
    let (_, modes, _) = state.1.iter().find(|m| m.0.0 == connector)?;
    modes.iter().find(|m| flag(&m.6, "is-current")).map(|m| m.0.clone())
}

/// What `display.monitors` returns (protocol/v1/display.schema.json MonitorsResult).
pub fn describe(state: &State, can_change: bool) -> Json {
    let (_, monitors, logical, props) = state;
    let monitors: Vec<Json> = monitors
        .iter()
        .map(|m| {
            let ((conn, vendor, product, serial), modes, p) = m;
            let modes: Vec<Json> = modes
                .iter()
                .map(|(id, w, h, hz, pref_scale, scales, mp)| {
                    json!({
                        "id": id, "width": w, "height": h,
                        "refresh": (hz * 1000.0).round() / 1000.0,
                        "preferred_scale": pref_scale,
                        "scales": scales.iter().map(|s| (s * 10000.0).round() / 10000.0).collect::<Vec<_>>(),
                        "current": flag(mp, "is-current"),
                        "preferred": flag(mp, "is-preferred"),
                    })
                })
                .collect();
            json!({
                "connector": conn,
                "name": monitor_name(m),
                "vendor": vendor, "product": product, "serial": serial,
                "builtin": flag(p, "is-builtin"),
                "virtual": is_virtual(conn),
                "modes": modes,
            })
        })
        .collect();
    let logical: Vec<Json> = logical
        .iter()
        .map(|(x, y, scale, transform, primary, mons, _)| {
            json!({
                "x": x, "y": y, "scale": (scale * 10000.0).round() / 10000.0, "transform": transform, "primary": primary,
                "monitors": mons.iter().map(|m| json!({ "connector": m.0, "mode": current_mode(state, &m.0) })).collect::<Vec<_>>(),
            })
        })
        .collect();
    let layout_mode = props.get("layout-mode").and_then(|v| u32::try_from(v).ok());
    json!({
        "monitors": monitors,
        "logical": logical,
        // 1: logical pixels (positions are in scaled units), 2: physical
        "layout_mode": layout_mode,
        "can_change": can_change,
        "revert_after_s": REVERT_AFTER.as_secs(),
    })
}

/// The layout now, in the form `ApplyMonitorsConfig` takes, without
/// virtual monitors: what `revert` puts back.
pub fn current_layout(state: &State) -> Vec<ApplyLogical> {
    state
        .2
        .iter()
        .filter_map(|(x, y, scale, transform, primary, mons, _)| {
            let mons: Vec<(String, String)> = mons
                .iter()
                .filter(|m| !is_virtual(&m.0))
                .filter_map(|m| Some((m.0.clone(), current_mode(state, &m.0)?)))
                .collect();
            (!mons.is_empty()).then_some((*x, *y, *scale, *transform, *primary, mons))
        })
        .collect()
}

/// Moved so the top-left is 0,0: GNOME refuses any other layout ("Logical
/// monitors positions are offset"). Leaving out an Extra Display on the left
/// of the real screens makes one.
pub fn from_origin(mut l: Vec<ApplyLogical>) -> Vec<ApplyLogical> {
    let dx = l.iter().map(|s| s.0).min().unwrap_or(0);
    let dy = l.iter().map(|s| s.1).min().unwrap_or(0);
    for s in &mut l {
        s.0 -= dx;
        s.1 -= dy;
    }
    l
}

/// The virtual monitors in use, by connector.
pub fn virtual_connectors(st: &State) -> Vec<String> {
    st.2.iter().flat_map(|l| &l.5).map(|m| m.0.clone()).filter(|c| is_virtual(c)).collect()
}

/// Whether a virtual monitor (Extra Display, remote desktop) is in use.
pub fn has_virtual(st: &State) -> bool {
    st.2.iter().any(|l| l.5.iter().any(|m| is_virtual(&m.0)))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReqMonitor {
    pub connector: String,
    pub mode: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReqLogical {
    pub x: i32,
    pub y: i32,
    pub scale: f64,
    #[serde(default)]
    pub transform: u32,
    #[serde(default)]
    pub primary: bool,
    pub monitors: Vec<ReqMonitor>,
}

/// Checks a requested layout against what the PC has, in words for the deck.
/// Mutter checks the geometry itself (overlaps, gaps) and says no if needed.
pub fn validate(state: &State, req: &[ReqLogical]) -> Result<Vec<ApplyLogical>, String> {
    if req.is_empty() {
        return Err("A layout needs at least one monitor turned on.".into());
    }
    if req.iter().filter(|l| l.primary).count() != 1 {
        return Err("Exactly one monitor must be the main one.".into());
    }
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for l in req {
        if l.monitors.is_empty() {
            return Err("Each screen in the layout needs a monitor.".into());
        }
        if l.transform > 7 {
            return Err("That rotation isn't one GNOME knows.".into());
        }
        if !(l.scale.is_finite() && l.scale > 0.0) {
            return Err("That scale isn't valid.".into());
        }
        let mut mons = Vec::new();
        for m in &l.monitors {
            if is_virtual(&m.connector) {
                return Err("Extra Display monitors are arranged by GNOME, not here.".into());
            }
            if !seen.insert(m.connector.clone()) {
                return Err(format!("{} is in the layout twice.", m.connector));
            }
            let Some((_, modes, _)) = state.1.iter().find(|x| x.0.0 == m.connector) else {
                return Err(format!("This PC has no monitor on {}.", m.connector));
            };
            let Some(mode) = modes.iter().find(|x| x.0 == m.mode) else {
                return Err(format!("{} can't show {}.", m.connector, m.mode));
            };
            if !mode.5.iter().any(|s| (s - l.scale).abs() < 0.001) {
                return Err(format!("{} can't use a scale of {} at {}.", m.connector, l.scale, m.mode));
            }
            mons.push((m.connector.clone(), m.mode.clone()));
        }
        // use Mutter's exact scale value (they are floats like 1.3333333730697632)
        let scale = state
            .1
            .iter()
            .find(|x| x.0.0 == mons[0].0)
            .and_then(|x| x.1.iter().find(|md| md.0 == mons[0].1))
            .and_then(|md| md.5.iter().copied().find(|s| (s - l.scale).abs() < 0.001))
            .unwrap_or(l.scale);
        out.push((l.x, l.y, scale, l.transform, l.primary, mons));
    }
    Ok(out)
}

/// Where an Extra Display goes, next to the main screen. Left by default,
/// so the pointer runs across all screens in the order they sit on the desk.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    #[default]
    Left,
    Right,
    Above,
    Below,
}

/// Size of a screen in layout units (logical mode: divided by scale; turned
/// 90°/270°: width and height swapped).
fn screen_size(st: &State, connector: &str, mode_id: &str, scale: f64, transform: u32) -> Option<(i32, i32)> {
    let (_, modes, _) = st.1.iter().find(|m| m.0.0 == connector)?;
    let m = modes.iter().find(|m| m.0 == mode_id)?;
    let logical = st.3.get("layout-mode").and_then(|v| u32::try_from(v).ok()).unwrap_or(1) == 1;
    let div = if logical && scale > 0.0 { scale } else { 1.0 };
    let (w, h) = ((f64::from(m.1) / div).round() as i32, (f64::from(m.2) / div).round() as i32);
    Some(if transform % 2 == 1 { (h, w) } else { (w, h) })
}

fn rect(st: &State, l: &ApplyLogical) -> Option<(i32, i32, i32, i32)> {
    let (w, h) = screen_size(st, &l.5.first()?.0, &l.5.first()?.1, l.2, l.3)?;
    Some((l.0, l.1, w, h))
}

fn overlap(a: (i32, i32, i32, i32), b: (i32, i32, i32, i32)) -> bool {
    a.0 < b.0 + b.2 && b.0 < a.0 + a.2 && a.1 < b.1 + b.3 && b.1 < a.1 + a.3
}

/// The layout to apply once an Extra Display monitor (`Meta-*`) shows up:
/// every real screen exactly as it was in `prev` (position, scale, rotation,
/// main), plus the virtual one touching the main screen on `side`. If that
/// spot is taken, it goes on the same side of the whole desk instead.
/// Everything is shifted so the top-left is 0,0, as GNOME wants.
pub fn with_virtual(prev: &[ApplyLogical], st: &State, side: Side) -> Result<Vec<ApplyLogical>, String> {
    let (vconn, vmode, vscale) =
        st.2.iter()
            .find_map(|l| {
                let m = l.5.iter().find(|m| is_virtual(&m.0))?;
                Some((m.0.clone(), current_mode(st, &m.0)?, l.2))
            })
            .or_else(|| {
                let m = st.1.iter().find(|m| is_virtual(&m.0.0))?;
                Some((m.0.0.clone(), current_mode(st, &m.0.0)?, 1.0))
            })
            .ok_or("GNOME hasn't shown the extra display yet.")?;
    let (vw, vh) = screen_size(st, &vconn, &vmode, vscale, 0).ok_or("The extra display has no size yet.")?;
    let rects: Vec<(i32, i32, i32, i32)> =
        prev.iter().map(|l| rect(st, l)).collect::<Option<_>>().ok_or("A monitor in the layout has gone.")?;
    let main = prev.iter().position(|l| l.4).unwrap_or(0);
    let m = *rects.get(main).ok_or("There is no screen to place it next to.")?;
    let at = |r: (i32, i32, i32, i32)| match side {
        Side::Left => (r.0 - vw, r.1),
        Side::Right => (r.0 + r.2, r.1),
        Side::Above => (r.0, r.1 - vh),
        Side::Below => (r.0, r.1 + r.3),
    };
    let (mut x, mut y) = at(m);
    if rects.iter().any(|r| overlap((x, y, vw, vh), *r)) {
        // beside the whole desk instead, lined up with the main screen
        let (minx, miny) = (rects.iter().map(|r| r.0).min().unwrap_or(0), rects.iter().map(|r| r.1).min().unwrap_or(0));
        let (maxx, maxy) =
            (rects.iter().map(|r| r.0 + r.2).max().unwrap_or(0), rects.iter().map(|r| r.1 + r.3).max().unwrap_or(0));
        (x, y) = match side {
            Side::Left => (minx - vw, m.1),
            Side::Right => (maxx, m.1),
            Side::Above => (m.0, miny - vh),
            Side::Below => (m.0, maxy),
        };
    }
    let mut out = prev.to_vec();
    out.push((x, y, vscale, 0, false, vec![(vconn, vmode)]));
    Ok(from_origin(out))
}

/// Whether the real screens are laid out as in `want` (order doesn't matter).
pub fn same_layout(st: &State, want: &[ApplyLogical]) -> bool {
    same(current_layout(st), want.to_vec())
}

/// Whether two layouts are the same (order doesn't matter).
pub fn same(mut a: Vec<ApplyLogical>, mut b: Vec<ApplyLogical>) -> bool {
    let key = |l: &ApplyLogical| l.5.first().map(|m| m.0.clone()).unwrap_or_default();
    a.sort_by_key(key);
    b.sort_by_key(key);
    a.len() == b.len()
        && a.iter().zip(&b).all(|(x, y)| {
            x.0 == y.0 && x.1 == y.1 && (x.2 - y.2).abs() < 0.001 && x.3 == y.3 && x.4 == y.4 && x.5 == y.5
        })
}

pub struct DisplayConfig {
    proxy: Proxy<'static>,
}

impl DisplayConfig {
    pub async fn new(bus: &Connection) -> zbus::Result<Self> {
        Ok(Self { proxy: Proxy::new_owned(bus.clone(), DC, DC_PATH, DC).await? })
    }

    pub async fn state(&self) -> zbus::Result<State> {
        self.proxy.call("GetCurrentState", &()).await
    }

    /// GNOME's signal after every change to the screens, whoever made it.
    pub async fn changes(&self) -> zbus::Result<zbus::proxy::SignalStream<'static>> {
        self.proxy.receive_signal("MonitorsChanged").await
    }

    /// Whether GNOME lets a client change the layout (false on some locked-down setups).
    pub async fn can_change(&self) -> bool {
        self.proxy.get_property::<bool>("ApplyMonitorsConfigAllowed").await.unwrap_or(true)
    }

    /// method 1: temporary; 2: persistent (written to monitors.xml).
    pub async fn apply(&self, layout: &[ApplyLogical], persistent: bool) -> Result<(), String> {
        let (serial, _, _, props) = self.state().await.map_err(|e| e.to_string())?;
        let logical: Vec<WireLogical<'_>> = layout
            .iter()
            .map(|(x, y, s, t, p, m)| {
                (*x, *y, *s, *t, *p, m.iter().map(|(c, md)| (c.clone(), md.clone(), HashMap::new())).collect())
            })
            .collect();
        let mut out: HashMap<&str, Value<'_>> = HashMap::new();
        if let Some(lm) = props.get("layout-mode").and_then(|v| u32::try_from(v).ok()) {
            out.insert("layout-mode", Value::from(lm));
        }
        let method: u32 = if persistent { 2 } else { 1 };
        self.proxy.call::<_, _, ()>("ApplyMonitorsConfig", &(serial, method, logical, out)).await.map_err(|e| match e {
            zbus::Error::MethodError(_, Some(msg), _) => format!("GNOME refused that layout: {msg}"),
            e => format!("GNOME refused that layout: {e}"),
        })
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn props(kv: &[(&str, bool)]) -> Props {
        kv.iter().map(|(k, v)| (k.to_string(), OwnedValue::from(*v))).collect()
    }

    fn mode(id: &str, w: i32, h: i32, hz: f64, scales: &[f64], current: bool) -> Mode {
        (id.into(), w, h, hz, 1.0, scales.to_vec(), props(&[("is-current", current), ("is-preferred", current)]))
    }

    fn id(c: &str) -> MonitorId {
        (c.into(), "LEN".into(), "L24i-4A".into(), "X".into())
    }

    /// The i7 as captured on 2026-12-04, trimmed: DP-1 left of HDMI-1, plus an Extra Display.
    fn i7() -> State {
        let dp = (
            id("DP-1"),
            vec![
                mode("1920x1080@99.930", 1920, 1080, 99.930412, &[1.0, 1.25, 1.3333333730697632], false),
                mode("1920x1080@60.000", 1920, 1080, 60.0, &[1.0, 1.25, 1.3333333730697632], true),
            ],
            props(&[("is-builtin", false)]),
        );
        let hdmi = (id("HDMI-1"), vec![mode("1920x1080@60.000", 1920, 1080, 60.0, &[1.0, 1.25], true)], props(&[]));
        let meta = (id("Meta-0"), vec![mode("1920x1080@60.000", 1920, 1080, 60.0, &[1.0], true)], props(&[]));
        (
            7,
            vec![dp, hdmi, meta],
            vec![
                (0, 0, 1.0, 0, true, vec![id("DP-1")], Props::new()),
                (1920, 0, 1.0, 0, false, vec![id("HDMI-1")], Props::new()),
                (3840, 0, 1.0, 0, false, vec![id("Meta-0")], Props::new()),
            ],
            [("layout-mode".to_string(), OwnedValue::from(1u32))].into_iter().collect(),
        )
    }

    /// What GNOME shows right after the Extra Display appears: its own default
    /// layout, with the RTK turned back to landscape (the bug Tada saw).
    fn scrambled() -> State {
        let mut st = i7();
        st.2 = vec![
            (0, 0, 1.0, 0, true, vec![id("DP-1")], Props::new()),
            (1920, 0, 1.0, 0, false, vec![id("HDMI-1")], Props::new()),
            (3840, 0, 1.0, 0, false, vec![id("Meta-0")], Props::new()),
        ];
        st
    }

    /// Tada's real desk: DP-1 main at 0,394; HDMI-1 portrait (transform 1) to its right.
    fn desk() -> Vec<ApplyLogical> {
        vec![
            (1920, 0, 1.0, 1, false, vec![("HDMI-1".into(), "1920x1080@60.000".into())]),
            (0, 394, 1.0, 0, true, vec![("DP-1".into(), "1920x1080@60.000".into())]),
        ]
    }

    #[test]
    fn extra_display_keeps_every_screen_exactly_and_goes_left_of_main() {
        let out = with_virtual(&desk(), &scrambled(), Side::Left).unwrap();
        // shifted right by 1920 so the new screen starts at x 0
        assert_eq!(
            out[0],
            (3840, 0, 1.0, 1, false, vec![("HDMI-1".into(), "1920x1080@60.000".into())]),
            "portrait kept"
        );
        assert_eq!(out[1], (1920, 394, 1.0, 0, true, vec![("DP-1".into(), "1920x1080@60.000".into())]), "main kept");
        assert_eq!(out[2], (0, 394, 1.0, 0, false, vec![("Meta-0".into(), "1920x1080@60.000".into())]));
        // touching the main screen, overlapping nothing
        let st = scrambled();
        let r: Vec<_> = out.iter().map(|l| rect(&st, l).unwrap()).collect();
        assert_eq!(r[2].0 + r[2].2, r[1].0);
        assert!(!overlap(r[2], r[0]) && !overlap(r[2], r[1]) && !overlap(r[0], r[1]));
    }

    #[test]
    fn other_sides_never_overlap() {
        let st = scrambled();
        for side in [Side::Right, Side::Above, Side::Below] {
            let out = with_virtual(&desk(), &st, side).unwrap();
            let r: Vec<_> = out.iter().map(|l| rect(&st, l).unwrap()).collect();
            for i in 0..r.len() {
                for j in i + 1..r.len() {
                    assert!(!overlap(r[i], r[j]), "{side:?}: {:?} {:?}", r[i], r[j]);
                }
            }
            assert_eq!(out.iter().map(|l| l.0).min(), Some(0));
            assert_eq!(out.iter().map(|l| l.1).min(), Some(0));
            assert_eq!(out[0].3, 1, "{side:?}: portrait kept");
        }
        // right of DP-1 is where the RTK is: it goes right of the whole desk
        let out = with_virtual(&desk(), &st, Side::Right).unwrap();
        assert_eq!(out[2].0, 1920 + 1080);
    }

    #[test]
    fn restoring_is_checked_exactly() {
        assert!(!same_layout(&scrambled(), &desk()), "landscape RTK is not Tada's layout");
        let mut back = i7();
        back.2 = vec![
            (0, 394, 1.0, 0, true, vec![id("DP-1")], Props::new()),
            (1920, 0, 1.0, 1, false, vec![id("HDMI-1")], Props::new()),
        ];
        assert!(same_layout(&back, &desk()));
    }

    #[test]
    fn describes_real_monitors_and_marks_virtual_ones() {
        let d = describe(&i7(), true);
        assert_eq!(d["monitors"].as_array().unwrap().len(), 3);
        assert_eq!(d["monitors"][0]["modes"][0]["refresh"], 99.93);
        assert_eq!(d["monitors"][0]["modes"][1]["current"], true);
        assert_eq!(d["monitors"][2]["virtual"], true);
        assert_eq!(virtual_connectors(&scrambled()), ["Meta-0"]);
        assert_eq!(d["logical"][1]["monitors"][0], json!({ "connector": "HDMI-1", "mode": "1920x1080@60.000" }));
        assert_eq!(d["layout_mode"], 1);
        assert_eq!(d["revert_after_s"], 15);
    }

    #[test]
    fn the_layout_to_revert_to_leaves_out_extra_display() {
        let l = current_layout(&i7());
        assert_eq!(l.len(), 2);
        assert_eq!(l[0], (0, 0, 1.0, 0, true, vec![("DP-1".into(), "1920x1080@60.000".into())]));
    }

    fn req(v: Json) -> Vec<ReqLogical> {
        serde_json::from_value(v).unwrap()
    }

    #[test]
    fn a_valid_change_uses_mutters_exact_scale() {
        let out = validate(
            &i7(),
            &req(json!([
                { "x": 0, "y": 0, "scale": 1.3333, "primary": true, "monitors": [{ "connector": "DP-1", "mode": "1920x1080@99.930" }] },
                { "x": 1440, "y": 0, "scale": 1.0, "monitors": [{ "connector": "HDMI-1", "mode": "1920x1080@60.000" }] },
            ])),
        )
        .unwrap();
        assert_eq!(out[0].2, 1.3333333730697632);
        assert_eq!(out[0].5[0].1, "1920x1080@99.930");
    }

    #[test]
    fn bad_layouts_are_refused_in_plain_words() {
        let s = i7();
        let one = |l: Json| validate(&s, &req(json!([l]))).unwrap_err();
        let dp = |mode: &str| json!([{ "connector": "DP-1", "mode": mode }]);
        assert!(one(json!({ "x": 0, "y": 0, "scale": 1.0, "monitors": dp("1920x1080@60.000") })).contains("main one"));
        assert!(
            one(json!({ "x": 0, "y": 0, "scale": 1.0, "primary": true, "monitors": dp("4096x2160@60") }))
                .contains("can't show")
        );
        assert!(
            one(json!({ "x": 0, "y": 0, "scale": 2.0, "primary": true, "monitors": dp("1920x1080@60.000") }))
                .contains("scale")
        );
        assert!(one(json!({ "x": 0, "y": 0, "scale": 1.0, "primary": true, "transform": 9, "monitors": dp("1920x1080@60.000") })).contains("rotation"));
        assert!(
            one(json!({ "x": 0, "y": 0, "scale": 1.0, "primary": true, "monitors": [{ "connector": "Meta-0", "mode": "1920x1080@60.000" }] }))
                .contains("Extra Display")
        );
        assert!(
            one(json!({ "x": 0, "y": 0, "scale": 1.0, "primary": true, "monitors": [{ "connector": "DP-9", "mode": "x" }] }))
                .contains("no monitor")
        );
        assert!(validate(&s, &[]).unwrap_err().contains("at least one"));
        assert!(
            serde_json::from_value::<Vec<ReqLogical>>(
                json!([{ "x": 0, "y": 0, "scale": 1, "monitors": [], "evil": 1 }])
            )
            .is_err()
        );
    }
}
