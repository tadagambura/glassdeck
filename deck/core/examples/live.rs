//! Tries gd-deck against a real agent, the way the deck app uses it:
//!
//!   live <dir> pair <code> [ip:port]   find the PC on the LAN (or use ip:port) and pair
//!   live <dir> try                     hello, a call, three telemetry readings
//!   live <dir> find                    look on the LAN; fixes a paired PC's stale IP
//!   live <dir> forget                  forget every paired PC here
//!
//! <dir> holds the deck's key, which is NOT sealed off Windows: use a throwaway
//! folder. Confirms the words by itself, so only use it with a PC you control.

use std::sync::{Arc, OnceLock};
use std::time::Duration;

use gd_deck::{Deck, Emit, Options, Store};
use serde_json::{Value, json};
use tokio::sync::mpsc;

/// Prints what the deck sends the web view; answers the words with yes.
struct Print(OnceLock<Arc<Deck>>, mpsc::UnboundedSender<Value>);

impl Emit for Print {
    fn emit(&self, event: &str, payload: Value) {
        match event {
            gd_deck::deck::PAIR_WORDS => {
                println!("words: {}  (confirming)", payload["words"]);
                if let Some(d) = self.0.get() {
                    d.confirm_pair(true);
                }
            }
            gd_deck::deck::EVENT => {
                let _ = self.1.send(payload);
            }
            _ => println!("{event}: {payload}"),
        }
    }
}

#[tokio::main]
async fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (Some(dir), Some(cmd)) = (args.first(), args.get(1)) else {
        return Err("usage: live <dir> pair <code> [ip:port] | try | find | forget".into());
    };
    let (tx, mut rx) = mpsc::unbounded_channel();
    let emit = Arc::new(Print(OnceLock::new(), tx));
    let deck = Deck::open(Store::new(dir), "live-test", emit.clone(), Options::default()).map_err(|e| e.message)?;
    let _ = emit.0.set(deck.clone());
    let err = |e: gd_deck::DeckError| {
        format!("{} ({}): {}", e.kind, e.code.map(|c| c.to_string()).unwrap_or_default(), e.message)
    };
    match cmd.as_str() {
        "pair" => {
            let code = args.get(2).ok_or("missing code")?;
            let addr = match args.get(3) {
                Some(a) => a.clone(),
                None => {
                    let found = deck.discover(Duration::from_millis(2500)).await.map_err(err)?;
                    println!("found: {}", serde_json::to_string(&found).map_err(|e| e.to_string())?);
                    found
                        .iter()
                        .find(|f| !f.paired)
                        .and_then(|f| f.addrs.first().cloned())
                        .ok_or("no unpaired PC found")?
                }
            };
            println!("pairing with {addr}");
            let h = deck.pair(&addr, code, "live-test").await.map_err(err)?;
            println!("paired: {}", serde_json::to_string(&h).map_err(|e| e.to_string())?);
        }
        "try" => {
            let h = deck.hosts().into_iter().next().ok_or("not paired")?;
            let hello = deck.hello(&h.id).await.map_err(err)?;
            println!("hello: protocol {} host {}", hello["protocol"], hello["host"]["facts"]);
            println!("capabilities: {}", hello["capabilities"]);
            println!("system.info: {}", deck.call(&h.id, "system.info", json!({})).await.map_err(err)?);
            match deck.call(&h.id, "no.such_method", json!({})).await {
                Ok(v) => println!("unexpected: {v}"),
                Err(e) => println!("unknown method -> {}", err(e)),
            }
            let sub = deck.subscribe(&h.id, "system.telemetry", json!({})).await.map_err(err)?;
            for _ in 0..3 {
                let ev = tokio::time::timeout(Duration::from_secs(10), rx.recv())
                    .await
                    .map_err(|_| "no telemetry in 10 s")?;
                println!("event: {}", ev.unwrap_or_default());
            }
            deck.unsubscribe(&sub);
            println!("hosts: {}", serde_json::to_string(&deck.hosts()).map_err(|e| e.to_string())?);
        }
        "find" => {
            let found = deck.discover(Duration::from_millis(2500)).await.map_err(err)?;
            for f in found {
                println!(
                    "found {} paired={} at {}",
                    f.name,
                    f.paired,
                    f.addrs.first().map(String::as_str).unwrap_or("?")
                );
            }
            println!("hosts: {}", serde_json::to_string(&deck.hosts()).map_err(|e| e.to_string())?);
        }
        "forget" => {
            for h in deck.hosts() {
                deck.forget(&h.id).map_err(err)?;
                println!("forgot {}", h.name);
            }
        }
        _ => return Err("unknown command".into()),
    }
    Ok(())
}
