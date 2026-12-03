//! A command-line deck, for trying an agent without the deck app.
//!
//!   deck <dir> pair <ip:port> <code> <name>    pair; the identity and host are kept in <dir>
//!   deck <dir> call <method> [json-params]     call a method on the paired host
//!   deck <dir> watch <topic> [count]           print events from a topic
//!   deck <dir> display <WxH> <seconds> <out.h264>
//!                                              start Extra Display, save the video, sweep the pointer
//!
//! <dir> holds secrets (deck.pem); keep it private.

use std::path::Path;

use gd_client::{Client, Options, PairedHost, pair};
use gd_net::Identity;
use serde_json::{Value, json};

fn host(dir: &Path) -> Result<PairedHost, String> {
    let t =
        std::fs::read_to_string(dir.join("host.json")).map_err(|_| "Not paired yet: run `pair` first.".to_string())?;
    serde_json::from_str(&t).map_err(|e| e.to_string())
}

#[tokio::main]
async fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (Some(dir), Some(cmd)) = (args.first(), args.get(1)) else {
        return Err("usage: deck <dir> pair|call|watch ...".into());
    };
    let dir = Path::new(dir);
    let id = Identity::load_or_create(&dir.join("deck.pem"), "deck").map_err(|e| e.to_string())?;
    let arg = |i: usize| args.get(i).cloned().ok_or_else(|| "missing argument".to_string());
    match cmd.as_str() {
        "pair" => {
            let h = pair(&arg(2)?, &arg(3)?, &arg(4)?, &id, async |w| {
                println!("Words: {}  (check they match the PC)", w.join(" ").to_uppercase());
                true
            })
            .await
            .map_err(|e| e.to_string())?;
            let text = serde_json::to_vec_pretty(&h).map_err(|e| e.to_string())?;
            gd_net::fsutil::write_private(&dir.join("host.json"), &text).map_err(|e| e.to_string())?;
            println!("Paired with {} ({}…)", h.name, &h.id[..12]);
        }
        "call" => {
            let c = Client::connect(&host(dir)?, &id, Options::default()).await.map_err(|e| e.to_string())?;
            let params: Value = match args.get(3) {
                Some(p) => serde_json::from_str(p).map_err(|e| e.to_string())?,
                None => json!({}),
            };
            let r = c.call(&arg(2)?, params).await.map_err(|e| e.to_string())?;
            println!("{}", serde_json::to_string_pretty(&r).unwrap_or_default());
        }
        "watch" => {
            let c = Client::connect(&host(dir)?, &id, Options::default()).await.map_err(|e| e.to_string())?;
            let n: usize = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(5);
            let mut s = c.subscribe(&arg(2)?, json!({})).await.map_err(|e| e.to_string())?;
            for _ in 0..n {
                match s.events.recv().await {
                    Some(v) => println!("{v}"),
                    None => break,
                }
            }
        }
        "display" => {
            let c = Client::connect(&host(dir)?, &id, Options::default()).await.map_err(|e| e.to_string())?;
            let size = arg(2)?;
            let (w, h) = size.split_once('x').ok_or("size is WxH")?;
            let (w, h): (u32, u32) = (w.parse().map_err(|_| "bad width")?, h.parse().map_err(|_| "bad height")?);
            let secs: u64 = arg(3)?.parse().map_err(|_| "bad seconds")?;
            let r = c.call("display.start", json!({ "width": w, "height": h })).await.map_err(|e| e.to_string())?;
            println!("started: {r}");
            let path = r["stream"]["path"].as_str().ok_or("no stream path")?;
            let mut s = c.open_stream(path).await.map_err(|e| e.to_string())?;
            let mut file = Vec::new();
            let (mut keys, mut deltas) = (0, 0);
            let start = std::time::Instant::now();
            let mut step = 0u32;
            while start.elapsed().as_secs() < secs {
                // sweep the pointer across the display: input, and fresh frames (the cursor is in the video)
                step += 1;
                let x = f64::from(step % 100) / 100.0;
                let _ = s.input.send(json!({ "t": "pointer", "x": x, "y": 0.5, "buttons": 0 }).to_string()).await;
                match tokio::time::timeout(std::time::Duration::from_millis(30), s.messages.recv()).await {
                    Ok(Some(m)) => match m.first() {
                        Some(1) => println!("config: {}", String::from_utf8_lossy(&m[1..])),
                        Some(2) | Some(3) if m.len() > 9 => {
                            if m[0] == 2 {
                                keys += 1
                            } else {
                                deltas += 1
                            }
                            file.extend_from_slice(&m[9..]);
                        }
                        Some(5) => println!("bye: {}", String::from_utf8_lossy(&m[1..])),
                        _ => {}
                    },
                    Ok(None) => break,
                    Err(_) => {}
                }
            }
            s.close();
            std::fs::write(arg(4)?, &file).map_err(|e| e.to_string())?;
            println!(
                "{keys} key + {deltas} delta frames, {} bytes in {:.1}s",
                file.len(),
                start.elapsed().as_secs_f64()
            );
        }
        _ => return Err(format!("unknown command {cmd}")),
    }
    Ok(())
}
