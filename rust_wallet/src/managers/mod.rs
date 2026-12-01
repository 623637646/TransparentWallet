//! Feature managers. Each one owns a slice of persisted state, exposes it as
//! an observable and persists mutations through [`db::Repository`].

pub mod app_mode;
pub(crate) mod db;
pub mod localization;
pub mod pin;
pub mod secure_storage;
