//! Low-level cryptographic primitives for Janus Wallet.
//!
//! The only public entry point is [`secret_context::SecretContext`], which
//! wraps an X25519 key pair whose private key is encrypted under a key derived
//! from the user's PIN and a device-bound secret.
//!
//! Layering (bottom → top):
//! - [`nonce`] — CSPRNG helpers.
//! - [`pin_key`] — Argon2id PIN → key derivation.
//! - [`symmetric`] — AES-256-GCM.
//! - [`asymmetric`] — X25519 ECDH + HKDF + AES-256-GCM (ECIES-style).
//! - [`secret_context`] — the persisted, PIN-protected key container.
//!
//! ```
//! use rust_secret::secret_context::SecretContext;
//!
//! let ctx = SecretContext::new(b"123456", b"device-secret");
//! let ciphertext = ctx.encrypt(b"device-secret", b"hello").unwrap();
//! assert_eq!(ctx.decrypt(b"123456", b"device-secret", &ciphertext).unwrap(), b"hello");
//! ```

pub(crate) mod asymmetric;
pub(crate) mod nonce;
pub(crate) mod pin_key;
pub mod secret_context;
pub(crate) mod symmetric;

/// Byte length of salts (Argon2 / HKDF).
pub(crate) const KEY_LENGTH_16: usize = 16;
/// Byte length of X25519 keys and AES-256 keys.
pub(crate) const KEY_LENGTH_32: usize = 32;
