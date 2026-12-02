use crate::{
    asymmetric::{self, X25519Key},
    pin_key::{Salt, derive_pin_key},
    random::random_bytes,
    symmetric,
};
use hmac::{Hmac, KeyInit, Mac};
use rkyv::{Archive, Deserialize, Serialize, util::AlignedVec};
use sha2::Sha256;
use x25519_dalek::{PublicKey, StaticSecret};
use zeroize::Zeroizing;

/// Label the public-key HMAC starts with, so a tag made here can never pass for one the device
/// secret keys for another purpose. Changing it invalidates every stored context, so a new scheme
/// gets a new version, not an edit.
const PUBLIC_KEY_MAC_LABEL: &[u8] = b"janus-wallet/x25519-public-key-hmac-sha256/v1";

/// Label the private key's AES-GCM associated data starts with; see [`private_key_aad`].
/// Changing it locks out every stored context, so a new scheme gets a new version, not an edit.
const PRIVATE_KEY_AAD_LABEL: &[u8] = b"janus-wallet/x25519-private-key-aes256gcm/v1";

/// HMAC-SHA256 tag over the public key.
type PublicKeyMac = [u8; 32];

/// Device secret from [`SecretContext::generate_device_secret`].
type DeviceSecret = [u8; 32];

/// A PIN-protected X25519 key pair that can be persisted as bytes.
///
/// The public key is stored in the clear so data can be encrypted without the
/// PIN; the private key is encrypted under `Argon2id(pin, secret = device_secret)`
/// and is only unlocked for `verify_pin`, `update_pin` and `decrypt`.
///
/// The public key is authenticated with an HMAC keyed from the device secret,
/// and [`encrypt`](Self::encrypt) checks it first. Someone who can rewrite the
/// stored bytes but cannot read the device secret therefore cannot redirect
/// new ciphertexts to a key of their own.
///
/// ```
/// use rust_secret::secret_context::SecretContext;
///
/// let device_secret = b"32-random-bytes-from-secure-storage";
/// let mut ctx = SecretContext::new(b"123456", device_secret);
///
/// // Persist and restore.
/// let restored = SecretContext::from_bytes(&ctx.to_bytes()).unwrap();
/// assert!(restored.verify_pin(b"123456", device_secret));
///
/// // Change the PIN; ciphertexts stay valid.
/// let secret = ctx.encrypt(device_secret, b"seed phrase").unwrap();
/// assert!(ctx.update_pin(b"123456", b"654321", device_secret));
/// assert_eq!(ctx.decrypt(b"654321", device_secret, &secret).unwrap().as_slice(), b"seed phrase");
/// ```
#[derive(Archive, Deserialize, Serialize, Debug, Clone)]
#[rkyv(derive(Debug))]
pub struct SecretContext {
    salt: Salt,
    public_key: X25519Key,
    /// `HMAC-SHA256(device_secret, label || public_key)`; see [`public_key_mac`].
    public_key_mac: PublicKeyMac,
    encrypted_private_key: symmetric::EncryptedData,
}

/// HMAC-SHA256 over [`PUBLIC_KEY_MAC_LABEL`] `||` `public_key`, keyed directly
/// by `device_secret`: it is uniformly random, so it needs no derivation step.
///
/// Returned unfinalized so the caller either takes the tag or verifies one in
/// constant time. The HMAC state is zeroized on drop.
fn public_key_mac(device_secret: &[u8], public_key: &X25519Key) -> Hmac<Sha256> {
    let mut mac =
        Hmac::<Sha256>::new_from_slice(device_secret).expect("HMAC accepts keys of any length");
    mac.update(PUBLIC_KEY_MAC_LABEL);
    mac.update(public_key);
    mac
}

/// AES-GCM associated data for the encrypted private key: [`PRIVATE_KEY_AAD_LABEL`] `||`
/// `public_key`. It ties the wrapped private key to the public key stored beside it, so a
/// wrapped key grafted in from another context (an older copy on this device, say) fails to
/// unlock instead of unlocking a private key that does not match `public_key`.
fn private_key_aad(public_key: &X25519Key) -> Vec<u8> {
    [PRIVATE_KEY_AAD_LABEL, public_key.as_slice()].concat()
}

/// Copies `bytes` into a buffer aligned for any archive in this crate.
///
/// rkyv validates an archive in place and rejects one that is not aligned for its
/// types, which a slice taken at an arbitrary offset (out of a QR payload, say)
/// need not be. Copying first makes parsing independent of where the bytes sit;
/// they are a stored context or a ciphertext, never plaintext secrets.
fn aligned(bytes: &[u8]) -> AlignedVec {
    let mut aligned = AlignedVec::with_capacity(bytes.len());
    aligned.extend_from_slice(bytes);
    aligned
}

impl SecretContext {
    /// Generates a fresh 32-byte device secret from the OS CSPRNG, zeroized on
    /// drop. The caller keeps it in secure storage and passes it to every other
    /// method; it is generated here so all key material comes from one place.
    ///
    /// # Panics
    ///
    /// If the OS cannot supply randomness.
    #[must_use]
    pub fn generate_device_secret() -> Zeroizing<DeviceSecret> {
        random_bytes()
    }

    /// Generates a new key pair and locks it with `pin` + `device_secret`.
    ///
    /// # Panics
    ///
    /// If the OS cannot supply randomness.
    #[must_use]
    pub fn new(pin: &[u8], device_secret: &[u8]) -> Self {
        // generate pin key
        let salt: Salt = *random_bytes();
        let derived_pin_key = derive_pin_key(pin, device_secret, &salt);

        // generate public and private key (StaticSecret zeroizes itself on drop)
        let private_key = StaticSecret::random();
        let public_key = PublicKey::from(&private_key);

        // encrypt private key
        let encrypted_private_key = symmetric::encrypt(
            &derived_pin_key,
            private_key.as_bytes(),
            &private_key_aad(&public_key.to_bytes()),
        );

        // authenticate public key
        let public_key = public_key.to_bytes();
        let public_key_mac = public_key_mac(device_secret, &public_key)
            .finalize()
            .into_bytes()
            .into();

        SecretContext {
            salt,
            public_key,
            public_key_mac,
            encrypted_private_key,
        }
    }

    /// Decrypts the private key with the given PIN. Returns `None` when the PIN
    /// (or device secret) is wrong. The returned buffer is zeroized on drop.
    fn unlock_private_key(&self, pin: &[u8], device_secret: &[u8]) -> Option<Zeroizing<Vec<u8>>> {
        let derived_pin_key = derive_pin_key(pin, device_secret, &self.salt);
        symmetric::decrypt(
            &derived_pin_key,
            &self.encrypted_private_key,
            &private_key_aad(&self.public_key),
        )
    }

    /// Re-locks the private key under `new_pin` with a fresh salt.
    /// Returns `false` (and leaves `self` untouched) if `old_pin` is wrong.
    ///
    /// # Panics
    ///
    /// If the OS cannot supply randomness.
    #[must_use]
    pub fn update_pin(&mut self, old_pin: &[u8], new_pin: &[u8], device_secret: &[u8]) -> bool {
        let Some(private_key) = self.unlock_private_key(old_pin, device_secret) else {
            return false;
        };

        // generate new pin key and salt
        let new_salt: Salt = *random_bytes();
        let new_derived_pin_key = derive_pin_key(new_pin, device_secret, &new_salt);

        // encrypt private key
        let new_encrypted_private_key = symmetric::encrypt(
            &new_derived_pin_key,
            private_key.as_slice(),
            &private_key_aad(&self.public_key),
        );

        // update
        self.salt = new_salt;
        self.encrypted_private_key = new_encrypted_private_key;

        true
    }

    /// `true` if `pin` + `device_secret` unlock the private key.
    #[must_use]
    pub fn verify_pin(&self, pin: &[u8], device_secret: &[u8]) -> bool {
        self.unlock_private_key(pin, device_secret).is_some()
    }

    /// Serializes for persistence. Contains no plaintext secrets.
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        let bytes = rkyv::to_bytes::<rkyv::rancor::Error>(self)
            .expect("serializing fixed-size arrays and byte vectors cannot fail");
        bytes.into_vec()
    }

    /// Inverse of [`to_bytes`](Self::to_bytes); `None` if the bytes are not a
    /// valid archive.
    #[must_use]
    pub fn from_bytes(bytes: &[u8]) -> Option<Self> {
        rkyv::from_bytes::<Self, rkyv::rancor::Error>(&aligned(bytes)).ok()
    }

    /// Encrypts `plaintext` to this context's public key. No PIN needed, but
    /// the device secret is, to authenticate the public key first.
    ///
    /// `None` when the public key fails authentication: the stored context was
    /// tampered with, or `device_secret` is not the one it was created with.
    /// Nothing is encrypted in that case.
    ///
    /// # Panics
    ///
    /// If the OS cannot supply randomness.
    #[must_use]
    pub fn encrypt(&self, device_secret: &[u8], plaintext: &[u8]) -> Option<Vec<u8>> {
        public_key_mac(device_secret, &self.public_key)
            .verify_slice(&self.public_key_mac)
            .ok()?;
        let encrypted_data = asymmetric::encrypt(&self.public_key, plaintext)?;
        let bytes = rkyv::to_bytes::<rkyv::rancor::Error>(&encrypted_data)
            .expect("serializing fixed-size arrays and byte vectors cannot fail");
        Some(bytes.into_vec())
    }

    /// Decrypts output of [`encrypt`](Self::encrypt). `None` on wrong PIN,
    /// wrong device secret, or malformed/tampered ciphertext. The plaintext is
    /// zeroized on drop.
    #[must_use]
    pub fn decrypt(
        &self,
        pin: &[u8],
        device_secret: &[u8],
        ciphertext: &[u8],
    ) -> Option<Zeroizing<Vec<u8>>> {
        let encrypted_data = rkyv::from_bytes::<asymmetric::EncryptedData, rkyv::rancor::Error>(
            &aligned(ciphertext),
        )
        .ok()?;
        let private_key = self.unlock_private_key(pin, device_secret)?;
        let private_key: &X25519Key = private_key.as_slice().try_into().ok()?;
        asymmetric::decrypt(private_key, &encrypted_data)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_secret_context_new() {
        let pin = b"123456";
        let device_secret = b"my_device_secret";

        // Generate two contexts, should have different salt/keys due to randomness
        let ctx1 = SecretContext::new(pin, device_secret);
        let ctx2 = SecretContext::new(pin, device_secret);

        assert_ne!(ctx1.salt, ctx2.salt);
        assert_ne!(ctx1.public_key, ctx2.public_key);
        assert_ne!(ctx1.encrypted_private_key, ctx2.encrypted_private_key);
    }

    #[test]
    fn test_secret_context_serialization() {
        let pin = b"123456";
        let device_secret = b"my_device_secret";
        let ctx = SecretContext::new(pin, device_secret);

        let salt = ctx.salt;
        let public_key = ctx.public_key;

        let bytes = ctx.to_bytes();
        let restored_ctx =
            SecretContext::from_bytes(&bytes).expect("Failed to restore SecretContext");

        assert_eq!(salt, restored_ctx.salt);
        assert_eq!(public_key, restored_ctx.public_key);

        let plaintext = b"serialization test";
        let ciphertext = restored_ctx.encrypt(device_secret, plaintext).unwrap();
        let decrypted = restored_ctx
            .decrypt(pin, device_secret, &ciphertext)
            .expect("Decryption failed");
        assert_eq!(decrypted.as_slice(), plaintext);
    }

    #[test]
    fn test_secret_context_from_bytes_invalid() {
        let invalid_bytes = b"invalid_bytes";
        assert!(SecretContext::from_bytes(invalid_bytes).is_none());
    }

    #[test]
    fn test_secret_context_parses_unaligned_bytes() {
        let pin = b"123456";
        let device_secret = b"my_device_secret";
        let ctx = SecretContext::new(pin, device_secret);
        let ciphertext = ctx.encrypt(device_secret, b"seed phrase").unwrap();

        // The same bytes at every offset modulo the archive's alignment.
        for offset in 0..16 {
            let mut buffer = vec![0u8; offset];
            buffer.extend_from_slice(&ctx.to_bytes());
            let restored = SecretContext::from_bytes(&buffer[offset..])
                .unwrap_or_else(|| panic!("context at offset {offset} did not parse"));

            let mut buffer = vec![0u8; offset];
            buffer.extend_from_slice(&ciphertext);
            let decrypted = restored
                .decrypt(pin, device_secret, &buffer[offset..])
                .unwrap_or_else(|| panic!("ciphertext at offset {offset} did not decrypt"));
            assert_eq!(decrypted.as_slice(), b"seed phrase");
        }
    }

    #[test]
    fn test_secret_context_encrypt_decrypt() {
        let pin = b"123456";
        let device_secret = b"my_device_secret";
        let ctx = SecretContext::new(pin, device_secret);

        let plaintext = b"Hello, janus wallet!";

        // Encrypt
        let ciphertext = ctx.encrypt(device_secret, plaintext).unwrap();

        // Decrypt with correct credentials
        let decrypted = ctx
            .decrypt(pin, device_secret, &ciphertext)
            .expect("Decryption failed");
        assert_eq!(decrypted.as_slice(), plaintext);
    }

    #[test]
    fn test_secret_context_decrypt_wrong_pin() {
        let pin = b"123456";
        let device_secret = b"my_device_secret";
        let ctx = SecretContext::new(pin, device_secret);

        let plaintext = b"Hello, World!";
        let ciphertext = ctx.encrypt(device_secret, plaintext).unwrap();

        // Decrypt with wrong pin
        let wrong_pin = b"654321";
        assert!(ctx.decrypt(wrong_pin, device_secret, &ciphertext).is_none());
    }

    #[test]
    fn test_secret_context_decrypt_wrong_device_secret() {
        let pin = b"123456";
        let device_secret = b"my_device_secret";
        let ctx = SecretContext::new(pin, device_secret);

        let plaintext = b"Hello, World!";
        let ciphertext = ctx.encrypt(device_secret, plaintext).unwrap();

        // Decrypt with wrong device secret
        let wrong_device_secret = b"wrong_device_secret";
        assert!(ctx.decrypt(pin, wrong_device_secret, &ciphertext).is_none());
    }

    #[test]
    fn test_secret_context_decrypt_corrupted_ciphertext() {
        let pin = b"123456";
        let device_secret = b"my_device_secret";
        let ctx = SecretContext::new(pin, device_secret);

        let plaintext = b"Hello, World!";
        let mut ciphertext = ctx.encrypt(device_secret, plaintext).unwrap();

        // Corrupt ciphertext
        let last = ciphertext.len() - 1;
        ciphertext[last] ^= 0xff;

        // Decrypt should fail
        assert!(ctx.decrypt(pin, device_secret, &ciphertext).is_none());
    }

    #[test]
    fn test_secret_context_decrypt_invalid_format() {
        let pin = b"123456";
        let device_secret = b"my_device_secret";
        let ctx = SecretContext::new(pin, device_secret);

        let invalid_ciphertext = b"not_a_valid_encrypted_data";

        // Decrypt should fail
        assert!(
            ctx.decrypt(pin, device_secret, invalid_ciphertext)
                .is_none()
        );
    }

    #[test]
    fn test_secret_context_update_pin() {
        let old_pin = b"123456";
        let new_pin = b"654321";
        let device_secret = b"my_device_secret";

        let mut ctx = SecretContext::new(old_pin, device_secret);

        let plaintext = b"Hello, janus wallet!";
        let ciphertext = ctx.encrypt(device_secret, plaintext).unwrap();

        let old_salt = ctx.salt;

        // Update to new pin
        let success = ctx.update_pin(old_pin, new_pin, device_secret);
        assert!(success);

        // Salt should change
        assert_ne!(old_salt, ctx.salt);

        // Old pin should not work
        assert!(ctx.decrypt(old_pin, device_secret, &ciphertext).is_none());

        // New pin should work
        let decrypted = ctx
            .decrypt(new_pin, device_secret, &ciphertext)
            .expect("Decryption failed after update_pin");
        assert_eq!(decrypted.as_slice(), plaintext);
    }

    #[test]
    fn test_secret_context_update_pin_wrong_old_pin() {
        let old_pin = b"123456";
        let wrong_old_pin = b"111111";
        let new_pin = b"654321";
        let device_secret = b"my_device_secret";

        let mut ctx = SecretContext::new(old_pin, device_secret);

        // Update to new pin should fail
        let success = ctx.update_pin(wrong_old_pin, new_pin, device_secret);
        assert!(!success);
    }

    #[test]
    fn test_secret_context_verify_pin() {
        let pin = b"123456";
        let device_secret = b"my_device_secret";
        let ctx = SecretContext::new(pin, device_secret);

        // Correct PIN and device secret
        assert!(ctx.verify_pin(pin, device_secret));

        // Wrong PIN
        let wrong_pin = b"654321";
        assert!(!ctx.verify_pin(wrong_pin, device_secret));

        // Wrong device secret
        let wrong_device_secret = b"wrong_secret";
        assert!(!ctx.verify_pin(pin, wrong_device_secret));
    }

    #[test]
    fn test_secret_context_verify_pin_after_update() {
        let old_pin = b"123456";
        let new_pin = b"654321";
        let device_secret = b"my_device_secret";

        let mut ctx = SecretContext::new(old_pin, device_secret);

        assert!(ctx.verify_pin(old_pin, device_secret));

        // Update PIN
        assert!(ctx.update_pin(old_pin, new_pin, device_secret));

        // Old PIN should fail
        assert!(!ctx.verify_pin(old_pin, device_secret));

        // New PIN should succeed
        assert!(ctx.verify_pin(new_pin, device_secret));
    }

    #[test]
    fn test_secret_context_encrypt_rejects_swapped_public_key() {
        let device_secret = b"my_device_secret";
        let mut ctx = SecretContext::new(b"123456", device_secret);

        // An attacker who can rewrite the stored context swaps in their own key.
        let attacker_private_key = StaticSecret::random();
        ctx.public_key = PublicKey::from(&attacker_private_key).to_bytes();

        assert!(ctx.encrypt(device_secret, b"seed phrase").is_none());
    }

    #[test]
    fn test_secret_context_encrypt_rejects_swapped_public_key_and_mac() {
        let device_secret = b"my_device_secret";
        let mut ctx = SecretContext::new(b"123456", device_secret);

        // Copying a public key and tag from a context made under another
        // device secret does not help either.
        let other = SecretContext::new(b"123456", b"attacker_device_secret");
        ctx.public_key = other.public_key;
        ctx.public_key_mac = other.public_key_mac;

        assert!(ctx.encrypt(device_secret, b"seed phrase").is_none());
    }

    #[test]
    fn test_generate_device_secret_is_random_and_usable() {
        let device_secret1 = SecretContext::generate_device_secret();
        let device_secret2 = SecretContext::generate_device_secret();
        assert_ne!(device_secret1, device_secret2);

        let ctx = SecretContext::new(b"123456", device_secret1.as_ref());
        let ciphertext = ctx
            .encrypt(device_secret1.as_ref(), b"seed phrase")
            .unwrap();
        assert_eq!(
            ctx.decrypt(b"123456", device_secret1.as_ref(), &ciphertext)
                .unwrap()
                .as_slice(),
            b"seed phrase"
        );
    }

    #[test]
    fn test_secret_context_rejects_grafted_private_key() {
        let pin = b"123456";
        let device_secret = b"my_device_secret";
        let mut ctx = SecretContext::new(pin, device_secret);

        // Another context under the same PIN and device secret (an older copy
        // on this device, say) has a wrapped key the PIN would unlock, but it
        // belongs to a different public key.
        let other = SecretContext::new(pin, device_secret);
        ctx.salt = other.salt;
        ctx.encrypted_private_key = other.encrypted_private_key;

        assert!(!ctx.verify_pin(pin, device_secret));
        let ciphertext = ctx.encrypt(device_secret, b"seed phrase").unwrap();
        assert!(ctx.decrypt(pin, device_secret, &ciphertext).is_none());
    }

    #[test]
    fn test_secret_context_encrypt_rejects_tampered_mac() {
        let device_secret = b"my_device_secret";
        let mut ctx = SecretContext::new(b"123456", device_secret);
        ctx.public_key_mac[0] ^= 1;

        assert!(ctx.encrypt(device_secret, b"seed phrase").is_none());
    }

    #[test]
    fn test_secret_context_encrypt_rejects_wrong_device_secret() {
        let ctx = SecretContext::new(b"123456", b"my_device_secret");

        assert!(
            ctx.encrypt(b"wrong_device_secret", b"seed phrase")
                .is_none()
        );
    }

    #[test]
    fn test_secret_context_encrypt_after_update_pin_and_restore() {
        let new_pin = b"654321";
        let device_secret = b"my_device_secret";
        let mut ctx = SecretContext::new(b"123456", device_secret);
        assert!(ctx.update_pin(b"123456", new_pin, device_secret));

        // The tag covers only the public key, which a PIN change keeps, and it
        // survives persistence.
        let restored = SecretContext::from_bytes(&ctx.to_bytes()).unwrap();
        let ciphertext = restored.encrypt(device_secret, b"seed phrase").unwrap();
        assert_eq!(
            restored
                .decrypt(new_pin, device_secret, &ciphertext)
                .unwrap()
                .as_slice(),
            b"seed phrase"
        );
    }
}
