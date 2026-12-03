//! A command-line deck, for trying an agent without the deck app.
//!
//!   deck <dir> pair <ip:port> <code> <name>    pair; the identity and host are kept in <dir>
//!   deck <dir> call <method> [json-params]     call a method on the paired host
//!   deck <dir> watch <topic> [count]           print events from a topic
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
        _ => return Err(format!("unknown command {cmd}")),
    }
    Ok(())
}
