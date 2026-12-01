//! Core business logic of Janus Wallet, independent of Flutter.
//!
//! [`app::WalletApp`] wires together the SQLite repository, the Dart-backed
//! secure storage and the feature managers under [`managers`]. State is
//! exposed as rx-rust observables so the UI can render reactively.
//!
//! See [`app::WalletApp`] for a construction example.

pub mod app;
pub mod error;
pub mod logger;
pub mod managers;
