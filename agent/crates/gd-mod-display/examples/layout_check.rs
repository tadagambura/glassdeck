//! Live check of Extra Display placement on this PC, with the same code the
//! agent uses. Temporary configs only (GNOME's saved layouts are untouched).
//!   layout_check snapshot FILE        save the real screens' layout
//!   layout_check place FILE SIDE      lay out again: saved screens + the Extra Display on SIDE
//!   layout_check check FILE           are the real screens exactly as saved?
//!   layout_check show                 print the layout now
#![allow(clippy::unwrap_used, clippy::print_stdout)]

use gd_mod_display::layout::{self, Side};

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let a: Vec<String> = std::env::args().collect();
    let bus = zbus::Connection::session().await.unwrap();
    let dc = layout::DisplayConfig::new(&bus).await.unwrap();
    let st = dc.state().await.unwrap();
    match a.get(1).map(String::as_str) {
        Some("snapshot") => {
            std::fs::write(&a[2], serde_json::to_string(&layout::current_layout(&st)).unwrap()).unwrap()
        }
        Some("place") => {
            let prev: Vec<layout::ApplyLogical> =
                serde_json::from_str(&std::fs::read_to_string(&a[2]).unwrap()).unwrap();
            let side: Side = serde_json::from_value(serde_json::json!(a[3])).unwrap();
            let want = layout::with_virtual(&prev, &st, side).unwrap();
            println!("applying {want:?}");
            dc.apply(&want, false).await.unwrap();
        }
        Some("check") => {
            let prev: Vec<layout::ApplyLogical> =
                serde_json::from_str(&std::fs::read_to_string(&a[2]).unwrap()).unwrap();
            println!("same as saved: {}", layout::same_layout(&st, &prev));
        }
        _ => {
            for l in &st.2 {
                println!("{} at {},{} scale {} transform {} main {}", l.5[0].0, l.0, l.1, l.2, l.3, l.4);
            }
        }
    }
}
