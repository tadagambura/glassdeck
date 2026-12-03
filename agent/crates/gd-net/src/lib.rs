//! GlassDeck transport (docs/PROTOCOL.md §2, §4): identities, pinned mutual
//! TLS, the device store, pairing, and the agent's WebSocket JSON-RPC server.

pub mod devices;
pub mod fsutil;
pub mod http;
pub mod identity;
pub mod pairing;
pub mod server;
pub mod tls;

pub use devices::{Device, DeviceStore};
pub use identity::Identity;
pub use pairing::Pairing;
pub use server::{Limits, Server};
