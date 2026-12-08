//! The deck's input messages (docs/DISPLAY.md §2) → Mutter RemoteDesktop.

use std::collections::HashMap;

use serde::Deserialize;

use crate::mutter::VirtualMonitor;

/// evdev button codes for the web's `buttons` bits: left, right, middle, back, forward.
const BUTTONS: [(u32, i32); 5] = [(1, 0x110), (2, 0x111), (4, 0x112), (8, 0x113), (16, 0x114)];
const MAX_TOUCHES: usize = 10;

#[derive(Debug, Deserialize, PartialEq)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum Event {
    Pointer {
        x: f64,
        y: f64,
        #[serde(default)]
        buttons: u32,
    },
    /// Trackpad mode: relative motion in fractions of the display's size.
    /// Moves the real pointer, so it carries on past the display's edge onto
    /// the PC's other screens (`pointer` is pinned to the virtual monitor).
    Move {
        #[serde(default)]
        dx: f64,
        #[serde(default)]
        dy: f64,
        #[serde(default)]
        buttons: u32,
    },
    Wheel {
        #[serde(default)]
        dx: f64,
        #[serde(default)]
        dy: f64,
    },
    Touch {
        id: i64,
        phase: Phase,
        x: f64,
        y: f64,
    },
    Key {
        code: u32,
        down: bool,
    },
    Keyframe,
    /// Every 2 s from the deck; older decks send only decoded/dropped. Some send
    /// jitter_ms: how unevenly frames arrived. That is mostly how unevenly the
    /// screen changed, so it isn't read.
    Stats {
        #[serde(default)]
        decoded: u64,
        #[serde(default)]
        dropped: u64,
        #[serde(default)]
        backlog: u32,
        #[serde(default)]
        travel_ms: Option<f64>,
    },
}

#[derive(Debug, Deserialize, PartialEq, Clone, Copy)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    Down,
    Move,
    Up,
    Cancel,
}

pub struct Input {
    width: f64,
    height: f64,
    buttons: u32,
    touches: HashMap<i64, u32>,
    keys: std::collections::BTreeSet<u32>,
}

fn unit(v: f64) -> f64 {
    if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 }
}

impl Input {
    pub fn new(width: u32, height: u32) -> Self {
        Self {
            width: f64::from(width),
            height: f64::from(height),
            buttons: 0,
            touches: HashMap::new(),
            keys: Default::default(),
        }
    }

    fn px(&self, x: f64, y: f64) -> (f64, f64) {
        (unit(x) * (self.width - 1.0), unit(y) * (self.height - 1.0))
    }

    /// A relative move in fractions of the display → logical pixels; `None`
    /// for no motion. One message moves at most a display's width or height.
    fn delta(&self, dx: f64, dy: f64) -> Option<(f64, f64)> {
        let f = |v: f64| if v.is_finite() { v.clamp(-1.0, 1.0) } else { 0.0 };
        let (mx, my) = (f(dx) * self.width, f(dy) * self.height);
        (mx != 0.0 || my != 0.0).then_some((mx, my))
    }

    /// Presses and releases whatever changed since the last message.
    async fn set_buttons(&mut self, vm: &VirtualMonitor, buttons: u32) {
        let changed = buttons ^ self.buttons;
        for (bit, code) in BUTTONS {
            if changed & bit != 0 {
                vm.button(code, buttons & bit != 0).await;
            }
        }
        self.buttons = buttons;
    }

    /// A free touch slot for `id`, or the one it already has.
    fn slot(&mut self, id: i64) -> Option<u32> {
        if let Some(&s) = self.touches.get(&id) {
            return Some(s);
        }
        if self.touches.len() >= MAX_TOUCHES {
            return None;
        }
        let s = (0..MAX_TOUCHES as u32).find(|s| !self.touches.values().any(|v| v == s))?;
        self.touches.insert(id, s);
        Some(s)
    }

    /// Acts on one message from the deck; a stats report is handed back.
    pub async fn handle(&mut self, vm: &VirtualMonitor, text: &str) -> Option<crate::abr::Report> {
        let Ok(ev) = serde_json::from_str::<Event>(text) else { return None };
        match ev {
            Event::Stats { decoded, dropped, backlog, travel_ms } => {
                return Some(crate::abr::Report {
                    decoded,
                    dropped,
                    backlog,
                    travel_ms: travel_ms.filter(|t| t.is_finite()).unwrap_or(0.0),
                    held: 0, // the stream knows
                });
            }
            Event::Pointer { x, y, buttons } => {
                let (px, py) = self.px(x, y);
                vm.pointer(px, py).await;
                self.set_buttons(vm, buttons).await;
            }
            Event::Move { dx, dy, buttons } => {
                if let Some((mx, my)) = self.delta(dx, dy) {
                    vm.pointer_relative(mx, my).await;
                }
                self.set_buttons(vm, buttons).await;
            }
            Event::Wheel { dx, dy } if dx.is_finite() && dy.is_finite() => {
                vm.axis(dx.clamp(-2000.0, 2000.0), dy.clamp(-2000.0, 2000.0)).await;
            }
            Event::Touch { id, phase, x, y } => {
                let (px, py) = self.px(x, y);
                match phase {
                    Phase::Down => {
                        if let Some(s) = self.slot(id) {
                            vm.touch_down(s, px, py).await;
                        }
                    }
                    Phase::Move => {
                        if let Some(&s) = self.touches.get(&id) {
                            vm.touch_motion(s, px, py).await;
                        }
                    }
                    Phase::Up | Phase::Cancel => {
                        if let Some(s) = self.touches.remove(&id) {
                            vm.touch_up(s).await;
                        }
                    }
                }
            }
            Event::Key { code, down } if code < 768 => {
                if down {
                    self.keys.insert(code);
                } else {
                    self.keys.remove(&code);
                }
                vm.key(code, down).await;
            }
            // key frames come every 2 s and after any drop
            _ => {}
        }
        None
    }

    /// What `release_all` must let go of: held buttons (evdev codes), touch
    /// slots and keys. Emptied as it is returned.
    fn take_held(&mut self) -> (Vec<i32>, Vec<u32>, Vec<u32>) {
        let b = std::mem::take(&mut self.buttons);
        let buttons = BUTTONS.iter().filter(|(bit, _)| b & bit != 0).map(|&(_, c)| c).collect();
        let touches = std::mem::take(&mut self.touches).into_values().collect();
        let keys = std::mem::take(&mut self.keys).into_iter().collect();
        (buttons, touches, keys)
    }

    /// Lets go of everything the deck still holds. Called when the stream ends
    /// for any reason (Wi-Fi gone mid-drag included), so nothing stays pressed
    /// on the PC, whatever Mutter does when the session closes.
    pub async fn release_all(&mut self, vm: &VirtualMonitor) {
        let (buttons, touches, keys) = self.take_held();
        for c in buttons {
            vm.button(c, false).await;
        }
        for s in touches {
            vm.touch_up(s).await;
        }
        for k in keys {
            vm.key(k, false).await;
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn parses_the_wire_format() {
        let p = |s: &str| serde_json::from_str::<Event>(s).unwrap();
        assert_eq!(
            p(r#"{"t":"pointer","x":0.5,"y":0.25,"buttons":1}"#),
            Event::Pointer { x: 0.5, y: 0.25, buttons: 1 }
        );
        assert_eq!(
            p(r#"{"t":"touch","id":3,"phase":"down","x":0,"y":1}"#),
            Event::Touch { id: 3, phase: Phase::Down, x: 0.0, y: 1.0 }
        );
        assert_eq!(p(r#"{"t":"move","dx":-0.01,"dy":0.02}"#), Event::Move { dx: -0.01, dy: 0.02, buttons: 0 });
        assert_eq!(p(r#"{"t":"move","buttons":2}"#), Event::Move { dx: 0.0, dy: 0.0, buttons: 2 });
        assert_eq!(p(r#"{"t":"key","code":30,"down":true}"#), Event::Key { code: 30, down: true });
        assert_eq!(p(r#"{"t":"keyframe"}"#), Event::Keyframe);
        assert_eq!(
            p(r#"{"t":"stats","decoded":5,"dropped":0,"rtt_ms":12,"jitter_ms":27.6}"#),
            Event::Stats { decoded: 5, dropped: 0, backlog: 0, travel_ms: None }
        );
        assert_eq!(
            p(r#"{"t":"stats","decoded":5,"dropped":1,"backlog":4,"travel_ms":7.5}"#),
            Event::Stats { decoded: 5, dropped: 1, backlog: 4, travel_ms: Some(7.5) }
        );
        assert!(serde_json::from_str::<Event>(r#"{"t":"exec","cmd":"rm"}"#).is_err());
    }

    #[test]
    fn coordinates_and_slots() {
        let mut i = Input::new(1920, 1080);
        assert_eq!(i.px(1.5, -1.0), (1919.0, 0.0));
        assert_eq!(i.px(f64::NAN, 0.5), (0.0, 539.5));
        assert_eq!(i.slot(100), Some(0));
        assert_eq!(i.slot(200), Some(1));
        assert_eq!(i.slot(100), Some(0));
        i.touches.remove(&100);
        assert_eq!(i.slot(300), Some(0));
        for n in 0..20 {
            i.slot(1000 + n);
        }
        assert_eq!(i.touches.len(), MAX_TOUCHES);
    }

    #[test]
    fn relative_moves_are_in_display_fractions_and_bounded() {
        let i = Input::new(1920, 1080);
        assert_eq!(i.delta(0.5, -0.25), Some((960.0, -270.0)));
        assert_eq!(i.delta(0.0, 0.0), None, "a click alone doesn't move");
        assert_eq!(i.delta(f64::NAN, f64::INFINITY), None);
        assert_eq!(i.delta(-40.0, 3.0), Some((-1920.0, 1080.0)));
    }

    #[test]
    fn held_input_is_handed_back_once() {
        let mut i = Input::new(100, 100);
        i.buttons = 1 | 4;
        i.slot(7);
        i.keys.insert(42);
        let (b, t, k) = i.take_held();
        assert_eq!(b, vec![0x110, 0x112]);
        assert_eq!(t, vec![0]);
        assert_eq!(k, vec![42]);
        assert_eq!(i.take_held(), (vec![], vec![], vec![]));
    }
}
