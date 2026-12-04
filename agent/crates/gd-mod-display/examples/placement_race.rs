//! Live check of when the Extra Display may be re-placed, with the agent's own
//! virtual monitor, encoder and layout code (no daemon involved).
//!   placement_race early   apply the layout 0.27 s after the encoder starts (#80's bug)
//!   placement_race live    apply it once the first encoded bytes are out (the fix)
//! Prints how long the encoder kept producing video over 8 s, then restores
//! the real screens exactly.
#![allow(clippy::unwrap_used, clippy::print_stdout)]

use std::time::{Duration, Instant};

use gd_mod_display::{encoder, layout, mutter};
use tokio::io::AsyncReadExt;

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let early = std::env::args().nth(1).as_deref() == Some("early");
    let bus = zbus::Connection::session().await.unwrap();
    let dc = layout::DisplayConfig::new(&bus).await.unwrap();
    let prev = layout::current_layout(&dc.state().await.unwrap());
    let vm = mutter::VirtualMonitor::start(&bus).await.unwrap();
    let mut enc = encoder::Encoder::spawn(encoder::Kind::Nvenc, vm.node, 1920, 1080, 60).unwrap();
    let t0 = Instant::now();
    let (mut bytes, mut last, mut placed) = (0usize, Duration::ZERO, false);
    let mut buf = vec![0u8; 256 * 1024];
    while t0.elapsed() < Duration::from_secs(8) {
        let none = std::env::args().nth(1).as_deref() == Some("none");
        let due = !none && if early { t0.elapsed() >= Duration::from_millis(270) } else { bytes > 0 };
        if due && !placed {
            placed = true;
            let st = dc.state().await.unwrap();
            match layout::with_virtual(&prev, &st, layout::Side::Left) {
                Ok(want) => {
                    dc.apply(&want, false).await.unwrap();
                    println!("placed at {:?}", t0.elapsed());
                }
                Err(e) => {
                    println!("not placeable yet at {:?}: {e}", t0.elapsed());
                    placed = false;
                }
            }
        }
        match tokio::time::timeout(Duration::from_millis(100), enc.out.read(&mut buf)).await {
            Ok(Ok(0)) | Ok(Err(_)) => {
                println!("encoder ENDED at {:?}", t0.elapsed());
                break;
            }
            Ok(Ok(n)) => {
                bytes += n;
                last = t0.elapsed();
            }
            Err(_) => {}
        }
    }
    println!(
        "mode={} bytes={bytes} last_output_at={last:?} survived={}",
        if early { "early" } else { "live" },
        last > Duration::from_secs(7)
    );
    drop(enc);
    vm.stop().await;
    tokio::time::sleep(Duration::from_millis(800)).await;
    let st = dc.state().await.unwrap();
    if !layout::same_layout(&st, &prev) {
        dc.apply(&prev, false).await.unwrap();
    }
    tokio::time::sleep(Duration::from_millis(500)).await;
    println!("screens restored: {}", layout::same_layout(&dc.state().await.unwrap(), &prev));
}
