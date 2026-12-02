use crate::{KEY_LENGTH_16, KEY_LENGTH_32, nonce::generate_nonce, symmetric};
use hkdf::Hkdf;
use rkyv::{Archive, Deserialize, Serialize};
use sha2::Sha256;
use x25519_dalek::{EphemeralSecret, PublicKey, StaticSecret};
use zeroize::Zeroizing;

/// HKDF `info` string binding the derived key to this scheme: product, construction and version,
/// so a key derived here can never collide with one derived for another purpose. Changing it makes
/// every existing ciphertext undecryptable, so a new scheme gets a new version, not an edit.
const DERIVATION_KEY: &[u8] = b"janus-wallet/x25519-hkdf-sha256-aes256gcm/v1";

/// ECIES-style envelope: ephemeral X25519 public key, HKDF salt and the
/// AES-256-GCM payload.
#[derive(Archive, Deserialize, Serialize, Debug, PartialEq, Clone)]
#[rkyv(compare(PartialEq), derive(Debug))]
pub(crate) struct EncryptedData {
    salt: [u8; KEY_LENGTH_16],
    public_key: [u8; KEY_LENGTH_32],
    encrypted_data: symmetric::EncryptedData,
}

/// Encrypts to `other_public_key` using a fresh ephemeral key pair:
/// X25519 ECDH → HKDF-SHA256 → AES-256-GCM. Only the holder of the matching
/// private key can decrypt.
///
/// `None` if `other_public_key` is a low-order point: the shared secret would
/// then be all zeros whatever the ephemeral key, and anyone could derive the
/// AES key.
pub(crate) fn encrypt(
    other_public_key: &[u8; KEY_LENGTH_32],
    plaintext: &[u8],
) -> Option<EncryptedData> {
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
    let salt = generate_nonce();
    let key_bytes = derive_symmetric_key(&salt, shared_secret.as_bytes());

    // encrypt symmetric
    let encrypted_data = symmetric::encrypt(&key_bytes, plaintext);

    Some(EncryptedData {
        salt,
        public_key: public_key.to_bytes(),
        encrypted_data,
    })
}

/// Reverses [`encrypt`] with the recipient's private key; `None` on failure,
/// including an ephemeral public key that is a low-order point.
pub(crate) fn decrypt(
    other_private_key: &[u8; KEY_LENGTH_32],
    encrypted_data: &EncryptedData,
) -> Option<Vec<u8>> {
    let public_key = PublicKey::from(encrypted_data.public_key);

    // generate shared secret (StaticSecret / SharedSecret zeroize themselves on drop)
    let private_key = StaticSecret::from(*other_private_key);
    let shared_secret = private_key.diffie_hellman(&public_key);
    if !shared_secret.was_contributory() {
        return None;
    }

    // generate symmetric key
    let key_bytes = derive_symmetric_key(&encrypted_data.salt, shared_secret.as_bytes());

    // decrypt
    symmetric::decrypt(&key_bytes, &encrypted_data.encrypted_data)
}

/// HKDF-SHA256(salt, shared_secret) → 32-byte AES key, zeroized on drop.
fn derive_symmetric_key(
    salt: &[u8; KEY_LENGTH_16],
    shared_secret: &[u8],
) -> Zeroizing<[u8; KEY_LENGTH_32]> {
    let hk = Hkdf::<Sha256>::new(Some(salt), shared_secret);
    let mut key_bytes = Zeroizing::new([0u8; KEY_LENGTH_32]);
    hk.expand(DERIVATION_KEY, key_bytes.as_mut())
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
        assert_eq!(decrypted, plaintext);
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

        // It should use different ephemeral keys and nonces/salts each time.
        assert_ne!(encrypted1.salt, encrypted2.salt);
        assert_ne!(encrypted1.public_key, encrypted2.public_key);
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
            let salt = [9u8; KEY_LENGTH_16];
            let key_bytes = derive_symmetric_key(&salt, &[0u8; 32]);
            let forged = EncryptedData {
                salt,
                public_key: point,
                encrypted_data: symmetric::encrypt(&key_bytes, b"forged"),
            };
            assert!(decrypt(&private_key_bytes, &forged).is_none());
        }

        // A genuine envelope still decrypts.
        let encrypted = encrypt(public_key.as_bytes(), b"secure payload").unwrap();
        assert!(decrypt(&private_key_bytes, &encrypted).is_some());
    }
}
