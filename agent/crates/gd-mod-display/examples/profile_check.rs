//! Live check: the layout as it is now, saved as a profile, passes the same
//! validation apply_profile uses and gives back exactly the same layout.
//! Read-only: nothing is applied.
#![allow(clippy::unwrap_used, clippy::print_stdout)]

use gd_mod_display::{layout, profiles};

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let bus = zbus::Connection::session().await.unwrap();
    let dc = layout::DisplayConfig::new(&bus).await.unwrap();
    let st = dc.state().await.unwrap();
    let now = layout::current_layout(&st);
    let prof = profiles::Profile { name: "Desk".into(), logical: profiles::from_layout(&now) };
    let json = serde_json::to_string(&prof).unwrap();
    let back: profiles::Profile = serde_json::from_str(&json).unwrap();
    let again = layout::validate(&st, &back.logical).unwrap();
    println!("saved: {json}");
    println!("validates to the same layout: {}", again == now);
}
