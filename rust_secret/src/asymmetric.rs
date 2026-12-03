use crate::symmetric::{self, AesKey};
use hkdf::Hkdf;
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use x25519_dalek::{EphemeralSecret, PublicKey, StaticSecret};
use zeroize::Zeroizing;

/// HKDF `info` string binding the derived key to this scheme: product, construction and version,
/// so a key derived here can never collide with one derived for another purpose. Changing it makes
/// every existing ciphertext undecryptable, so a new scheme gets a new version, not an edit.
const HKDF_INFO: &[u8] = b"janus-wallet/x25519-hkdf-sha256-aes256gcm/v1";

/// X25519 public or private key.
pub(crate) type X25519Key = [u8; 32];

/// ECIES-style envelope: ephemeral X25519 public key and the AES-256-GCM
/// payload.
///
/// There is no HKDF salt: every message has its own ephemeral key pair, so the
/// shared secret, and with it the derived AES key, is already unique.
///
/// The field order is part of the stored format; see
/// `secret_context::StoredCiphertext`.
#[derive(Serialize, Deserialize, Debug, Clone)]
pub(crate) struct EncryptedData {
    public_key: X25519Key,
    encrypted_data: symmetric::EncryptedData,
}

/// Encrypts to `other_public_key` using a fresh ephemeral key pair:
/// X25519 ECDH → HKDF-SHA256 → AES-256-GCM. Only the holder of the matching
/// private key can decrypt.
///
/// `None` if `other_public_key` is a low-order point: the shared secret would
/// then be all zeros whatever the ephemeral key, and anyone could derive the
/// AES key.
pub(crate) fn encrypt(other_public_key: &X25519Key, plaintext: &[u8]) -> Option<EncryptedData> {
    let other_public_key = PublicKey::from(*other_public_key);
    // generate public and private key
    let private_key = EphemeralSecret::random();
    let public_key = PublicKey::from(&private_key);

    // generate shared secret (SharedSecret zeroizes itself on drop)
    let shared_secret = private_key.diffie_hellman(&other_public_key);
    if !shared_secret.was_contributory() {
        return None;
    }

    // generate symmetric key
    let public_key = public_key.to_bytes();
    let key_bytes = derive_symmetric_key(
        shared_secret.as_bytes(),
        &public_key,
        other_public_key.as_bytes(),
    );

    // encrypt symmetric (no AAD: the key itself is already bound to both public keys)
    let encrypted_data = symmetric::encrypt(&key_bytes, plaintext, b"");

    Some(EncryptedData {
        public_key,
        encrypted_data,
    })
}

/// Reverses [`encrypt`] with the recipient's private key; `None` on failure,
/// including an ephemeral public key that is a low-order point. The plaintext
/// is zeroized on drop.
pub(crate) fn decrypt(
    other_private_key: &X25519Key,
    encrypted_data: &EncryptedData,
) -> Option<Zeroizing<Vec<u8>>> {
    let public_key = PublicKey::from(encrypted_data.public_key);

    // generate shared secret (StaticSecret / SharedSecret zeroize themselves on drop)
    let private_key = StaticSecret::from(*other_private_key);
    let shared_secret = private_key.diffie_hellman(&public_key);
    if !shared_secret.was_contributory() {
        return None;
    }

    // generate symmetric key
    let key_bytes = derive_symmetric_key(
        shared_secret.as_bytes(),
        &encrypted_data.public_key,
        PublicKey::from(&private_key).as_bytes(),
    );

    // decrypt
    symmetric::decrypt(&key_bytes, &encrypted_data.encrypted_data, b"")
}

/// HKDF-SHA256(no salt, shared_secret; info = [`HKDF_INFO`] || ephemeral
/// public key || recipient public key) → 32-byte AES key, zeroized on drop.
///
/// Binding both public keys, as ECIES and HPKE do, ties the key to the exact
/// bytes on the wire. X25519 ignores the top bit of a public key, so without
/// this a ciphertext whose ephemeral key had that bit flipped would still
/// decrypt: a second, different encoding of the same message.
fn derive_symmetric_key(
    shared_secret: &[u8],
    ephemeral_public_key: &X25519Key,
    recipient_public_key: &X25519Key,
) -> Zeroizing<AesKey> {
    let hk = Hkdf::<Sha256>::new(None, shared_secret);
    let mut key_bytes = Zeroizing::new(AesKey::default());
    hk.expand_multi_info(
        &[HKDF_INFO, ephemeral_public_key, recipient_public_key],
        key_bytes.as_mut(),
    )
    .expect("32-byte HKDF output length is valid");
    key_bytes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_asymmetric_roundtrip() {
        let plaintext = b"secure payload";

        let private_key_src = StaticSecret::random();
        let private_key_bytes: [u8; 32] = private_key_src.to_bytes();
        let public_key = PublicKey::from(&private_key_src);

        let encrypted = encrypt(public_key.as_bytes(), plaintext).unwrap();

        let decrypted = decrypt(&private_key_bytes, &encrypted).unwrap();
        assert_eq!(decrypted.as_slice(), plaintext);
    }

    #[test]
    fn test_asymmetric_wrong_private_key() {
        let plaintext = b"secure payload";

        let private_key_src = StaticSecret::random();
        let public_key = PublicKey::from(&private_key_src);

        let encrypted = encrypt(public_key.as_bytes(), plaintext).unwrap();

        // Try decrypting with a WRONG private key
        let wrong_private_key = StaticSecret::random();
        let wrong_private_key_bytes: [u8; 32] = wrong_private_key.to_bytes();

        let result = decrypt(&wrong_private_key_bytes, &encrypted);
        assert!(result.is_none());
    }

    #[test]
    fn test_asymmetric_randomness() {
        let plaintext = b"secure payload";

        let private_key_src = StaticSecret::random();
        let public_key = PublicKey::from(&private_key_src);

        let encrypted1 = encrypt(public_key.as_bytes(), plaintext).unwrap();
        let encrypted2 = encrypt(public_key.as_bytes(), plaintext).unwrap();

        // It should use a different ephemeral key, hence AES key, each time.
        assert_ne!(encrypted1.public_key, encrypted2.public_key);
        assert_ne!(encrypted1.encrypted_data, encrypted2.encrypted_data);
    }

    /// u = 0 and u = 1 are low-order points: X25519 with either yields an
    /// all-zero shared secret, whatever the private key.
    const LOW_ORDER_POINTS: [[u8; 32]; 2] = [[0u8; 32], {
        let mut point = [0u8; 32];
        point[0] = 1;
        point
    }];

    #[test]
    fn test_asymmetric_encrypt_rejects_low_order_public_key() {
        for point in LOW_ORDER_POINTS {
            assert!(encrypt(&point, b"secure payload").is_none());
        }
    }

    #[test]
    fn test_asymmetric_decrypt_rejects_low_order_ephemeral_key() {
        let private_key_src = StaticSecret::random();
        let private_key_bytes: [u8; 32] = private_key_src.to_bytes();
        let public_key = PublicKey::from(&private_key_src);

        for point in LOW_ORDER_POINTS {
            // Forge an envelope sealed with the all-zero shared secret anyone
            // can derive for a low-order ephemeral key.
            let key_bytes = derive_symmetric_key(&[0u8; 32], &point, public_key.as_bytes());
            let forged = EncryptedData {
                public_key: point,
                encrypted_data: symmetric::encrypt(&key_bytes, b"forged", b""),
            };
            assert!(decrypt(&private_key_bytes, &forged).is_none());
        }

        // A genuine envelope still decrypts.
        let encrypted = encrypt(public_key.as_bytes(), b"secure payload").unwrap();
        assert!(decrypt(&private_key_bytes, &encrypted).is_some());
    }

    #[test]
    fn test_asymmetric_rejects_reencoded_ephemeral_key() {
        let private_key_src = StaticSecret::random();
        let private_key_bytes: [u8; 32] = private_key_src.to_bytes();
        let public_key = PublicKey::from(&private_key_src);

        let mut encrypted = encrypt(public_key.as_bytes(), b"secure payload").unwrap();

        // X25519 ignores the top bit, so this is the same point, and the same
        // shared secret, under different bytes. The key is bound to the bytes,
        // so the altered envelope must not decrypt.
        encrypted.public_key[31] ^= 0x80;
        assert!(decrypt(&private_key_bytes, &encrypted).is_none());
    }

    #[test]
    fn test_asymmetric_rejects_other_recipient_key_in_kdf() {
        let private_key_src = StaticSecret::random();
        let private_key_bytes: [u8; 32] = private_key_src.to_bytes();
        let public_key = PublicKey::from(&private_key_src);
        let encrypted = encrypt(public_key.as_bytes(), b"secure payload").unwrap();

        // Re-encoding the recipient's key changes the derived AES key too.
        let mut reencoded = public_key.to_bytes();
        reencoded[31] ^= 0x80;
        let shared_secret = private_key_src.diffie_hellman(&PublicKey::from(encrypted.public_key));
        let key_bytes =
            derive_symmetric_key(shared_secret.as_bytes(), &encrypted.public_key, &reencoded);
        assert!(symmetric::decrypt(&key_bytes, &encrypted.encrypted_data, b"").is_none());
        assert!(decrypt(&private_key_bytes, &encrypted).is_some());
    }
}
