use crate::random::random_bytes;
use aes_gcm::{
    Aes256Gcm, Key, Nonce,
    aead::{Aead, KeyInit},
};
use rkyv::{Archive, Deserialize, Serialize};
use zeroize::Zeroizing;

/// AES-256 key.
pub(crate) type AesKey = [u8; 32];
/// AES-GCM nonce (the standard 12 bytes).
type AesNonce = [u8; 12];

/// AES-256-GCM output: random nonce + ciphertext (auth tag appended).
#[derive(Archive, Deserialize, Serialize, Debug, Clone)]
#[cfg_attr(test, derive(PartialEq))]
#[rkyv(derive(Debug))]
pub(crate) struct EncryptedData {
    nonce: AesNonce,
    ciphertext: Vec<u8>,
}

/// Encrypts `plaintext` with a fresh random nonce.
pub(crate) fn encrypt(data_key: &AesKey, plaintext: &[u8]) -> EncryptedData {
    let key: &Key<Aes256Gcm> = data_key.into();
    let cipher = Aes256Gcm::new(key);
    let nonce_bytes: AesNonce = *random_bytes();
    let nonce = Nonce::from(nonce_bytes);
    let ciphertext = cipher
        .encrypt(&nonce, plaintext)
        .expect("AES-GCM only rejects plaintexts beyond 64 GiB");
    EncryptedData {
        nonce: nonce_bytes,
        ciphertext,
    }
}

/// Decrypts and authenticates; returns `None` on a wrong key or tampered data.
///
/// The plaintext is a secret wherever this is called (a private key, a seed
/// phrase), so it comes back zeroized on drop. AES-GCM checks the tag before
/// decrypting, so a failed call leaves no plaintext behind either.
pub(crate) fn decrypt(
    data_key: &AesKey,
    encrypted_data: &EncryptedData,
) -> Option<Zeroizing<Vec<u8>>> {
    let key: &Key<Aes256Gcm> = data_key.into();
    let cipher = Aes256Gcm::new(key);
    let nonce = Nonce::from(encrypted_data.nonce);
    cipher
        .decrypt(&nonce, encrypted_data.ciphertext.as_slice())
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

        let encrypted = encrypt(&key, plaintext);
        assert_ne!(encrypted.ciphertext, plaintext); // Basic check it's encrypted

        let decrypted = decrypt(&key, &encrypted).unwrap();
        assert_eq!(decrypted.as_slice(), plaintext);
    }

    #[test]
    fn test_symmetric_decrypt_wrong_key() {
        let key = [42u8; 32];
        let wrong_key = [43u8; 32];
        let plaintext = b"hello secret world";

        let encrypted = encrypt(&key, plaintext);

        let result = decrypt(&wrong_key, &encrypted);
        assert!(result.is_none());
    }

    #[test]
    fn test_symmetric_tampered_ciphertext() {
        let key = [42u8; 32];
        let plaintext = b"hello secret world";

        let mut encrypted = encrypt(&key, plaintext);

        // Tamper with the ciphertext
        if let Some(last_byte) = encrypted.ciphertext.last_mut() {
            *last_byte ^= 1;
        }

        let result = decrypt(&key, &encrypted);
        assert!(result.is_none()); // Auth tag validation should fail
    }

    #[test]
    fn test_symmetric_different_nonces() {
        let key = [42u8; 32];
        let plaintext = b"hello secret world";

        let encrypted1 = encrypt(&key, plaintext);
        let encrypted2 = encrypt(&key, plaintext);

        assert_ne!(encrypted1.nonce, encrypted2.nonce);
        assert_ne!(encrypted1.ciphertext, encrypted2.ciphertext);
    }
}
