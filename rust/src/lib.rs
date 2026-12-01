//! flutter_rust_bridge (FRB) boundary between Dart and `rust_wallet`.
//!
//! - [`api`] — everything Dart can call; regenerate bindings with
//!   `flutter_rust_bridge_codegen generate` after changing it.
//! - [`utils`] — helpers for exposing rx-rust streams to Dart.

mod api;
mod frb_generated;
mod utils;
