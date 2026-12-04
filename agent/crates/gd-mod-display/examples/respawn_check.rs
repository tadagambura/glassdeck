//! Live check: restarting the encoder on the same virtual monitor (what
//! adaptive bitrate does) gives a new stream that starts with a key frame.
#![allow(clippy::unwrap_used, clippy::print_stdout)]

use std::time::{Duration, Instant};

use gd_mod_display::{encoder, h264, mutter};
use tokio::io::AsyncReadExt;

async fn first_key(enc: &mut encoder::Encoder) -> Option<(Duration, usize)> {
    let t0 = Instant::now();
    let mut split = h264::AuSplitter::default();
    let mut buf = vec![0u8; 256 * 1024];
    while t0.elapsed() < Duration::from_secs(5) {
        if let Ok(Ok(n)) = tokio::time::timeout(Duration::from_millis(200), enc.out.read(&mut buf)).await {
            if n == 0 {
                return None;
            }
            let mut aus = split.push(&buf[..n]);
            aus.extend(split.flush());
            if let Some(au) = aus.iter().find(|a| h264::is_key(a)) {
                return Some((t0.elapsed(), au.len()));
            }
        }
    }
    None
}

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let bus = zbus::Connection::session().await.unwrap();
    let vm = mutter::VirtualMonitor::start(&bus).await.unwrap();
    let mut enc = encoder::Encoder::spawn(encoder::Kind::Nvenc, vm.node, 1920, 1080, 60, 8_000).unwrap();
    println!("first encoder key frame: {:?}", first_key(&mut enc).await);
    for kbps in [5_000, 12_000] {
        let mut next = encoder::Encoder::spawn(encoder::Kind::Nvenc, vm.node, 1920, 1080, 60, kbps).unwrap();
        enc = {
            drop(enc);
            println!("restart at {kbps}k: key frame {:?}", first_key(&mut next).await);
            next
        };
    }
    drop(enc);
    vm.stop().await;
}
