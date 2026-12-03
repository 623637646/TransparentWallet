use crate::random::random_bytes;
use aes_gcm::{
    Aes256Gcm, Key, Nonce,
    aead::{Aead, KeyInit, Payload},
};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

/// AES-256 key.
pub(crate) type AesKey = [u8; 32];
/// AES-GCM nonce (the standard 12 bytes).
type AesNonce = [u8; 12];

/// AES-256-GCM output: random nonce + ciphertext (auth tag appended).
///
/// The field order is part of the stored formats; see
/// `secret_context::StoredContext`.
#[derive(Serialize, Deserialize, Debug, Clone)]
#[cfg_attr(test, derive(PartialEq))]
pub(crate) struct EncryptedData {
    nonce: AesNonce,
    ciphertext: Vec<u8>,
}

/// Encrypts `plaintext` with a fresh random nonce, authenticating `aad` along
/// with it: [`decrypt`] succeeds only with the same `aad`, which is not stored.
pub(crate) fn encrypt(data_key: &AesKey, plaintext: &[u8], aad: &[u8]) -> EncryptedData {
    let key: &Key<Aes256Gcm> = data_key.into();
    let cipher = Aes256Gcm::new(key);
    let nonce_bytes: AesNonce = *random_bytes();
    let nonce = Nonce::from(nonce_bytes);
    let ciphertext = cipher
        .encrypt(
            &nonce,
            Payload {
                msg: plaintext,
                aad,
            },
        )
        .expect("AES-GCM only rejects plaintexts beyond 64 GiB");
    EncryptedData {
        nonce: nonce_bytes,
        ciphertext,
    }
}

/// Decrypts and authenticates; returns `None` on a wrong key, a different
/// `aad` than [`encrypt`] was given, or tampered data.
///
/// The plaintext is a secret wherever this is called (a private key, a seed
/// phrase), so it comes back zeroized on drop. AES-GCM checks the tag before
/// decrypting, so a failed call leaves no plaintext behind either.
pub(crate) fn decrypt(
    data_key: &AesKey,
    encrypted_data: &EncryptedData,
    aad: &[u8],
) -> Option<Zeroizing<Vec<u8>>> {
    let key: &Key<Aes256Gcm> = data_key.into();
    let cipher = Aes256Gcm::new(key);
    let nonce = Nonce::from(encrypted_data.nonce);
    cipher
        .decrypt(
            &nonce,
            Payload {
                msg: encrypted_data.ciphertext.as_slice(),
                aad,
            },
        )
        .ok()
        .map(Zeroizing::new)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_symmetric_encrypt_decrypt() {
        let key = [42u8; 32];
        let plaintext = b"hello secret world";

        let encrypted = encrypt(&key, plaintext, b"");
        assert_ne!(encrypted.ciphertext, plaintext); // Basic check it's encrypted

        let decrypted = decrypt(&key, &encrypted, b"").unwrap();
        assert_eq!(decrypted.as_slice(), plaintext);
    }

    #[test]
    fn test_symmetric_decrypt_wrong_key() {
        let key = [42u8; 32];
        let wrong_key = [43u8; 32];
        let plaintext = b"hello secret world";

        let encrypted = encrypt(&key, plaintext, b"");

        let result = decrypt(&wrong_key, &encrypted, b"");
        assert!(result.is_none());
    }

    #[test]
    fn test_symmetric_tampered_ciphertext() {
        let key = [42u8; 32];
        let plaintext = b"hello secret world";

        let mut encrypted = encrypt(&key, plaintext, b"");

        // Tamper with the ciphertext
        if let Some(last_byte) = encrypted.ciphertext.last_mut() {
            *last_byte ^= 1;
        }

        let result = decrypt(&key, &encrypted, b"");
        assert!(result.is_none()); // Auth tag validation should fail
    }

    #[test]
    fn test_symmetric_different_nonces() {
        let key = [42u8; 32];
        let plaintext = b"hello secret world";

        let encrypted1 = encrypt(&key, plaintext, b"");
        let encrypted2 = encrypt(&key, plaintext, b"");

        assert_ne!(encrypted1.nonce, encrypted2.nonce);
        assert_ne!(encrypted1.ciphertext, encrypted2.ciphertext);
    }

    #[test]
    fn test_symmetric_decrypt_wrong_aad() {
        let key = [42u8; 32];
        let encrypted = encrypt(&key, b"hello secret world", b"context a");

        assert!(decrypt(&key, &encrypted, b"context b").is_none());
        assert!(decrypt(&key, &encrypted, b"").is_none());
        assert!(decrypt(&key, &encrypted, b"context a").is_some());
    }
}
