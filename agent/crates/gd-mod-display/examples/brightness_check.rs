//! Live check of DDC/CI brightness with the agent's own code. Reads every
//! monitor, then writes back the value it already has (nothing changes on
//! screen) to prove the write path.
#![allow(clippy::unwrap_used, clippy::print_stdout)]

use gd_mod_display::brightness;

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let m = brightness::detect().await.unwrap();
    println!("DDC monitors: {m:?}");
    for (conn, bus) in m {
        let (cur, max) = brightness::get(bus).await.unwrap();
        brightness::set(bus, cur).await.unwrap();
        println!("{conn}: {cur}/{max}; wrote {cur} back; now {:?}", brightness::get(bus).await);
    }
}
