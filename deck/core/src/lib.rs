//! The EliteBook deck's state, without any UI (docs/DECK.md §3).
//!
//! The Tauri app in `deck/app` is a thin layer of commands over [`Deck`]. The
//! web view never sees the device key, an address it could dial, or a socket.

pub mod deck;
pub mod discover;
pub mod secret;
pub mod store;
pub mod wake;

pub use deck::{Deck, DeckError, EVENT, Emit, HostView, PAIR_STATUS, PAIR_WORDS};
pub use discover::Found;
pub use gd_client::Options;
pub use store::{SavedHost, Store};
