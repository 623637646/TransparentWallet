/// Fills `dest` from the operating system's CSPRNG.
///
/// Every random byte in the crate comes from here (or, for X25519 keys, from
/// the same OS source through `x25519-dalek`), so there is a single RNG to
/// reason about. Panics only if the OS cannot supply randomness, in which case
/// no key or nonce could be generated safely anyway.
pub(crate) fn fill_random(dest: &mut [u8]) {
    getrandom::fill(dest).expect("the OS random number generator is unavailable");
}

/// Returns an `N`-byte array from the OS CSPRNG.
///
/// Used for AES-GCM nonces (12 bytes) and Argon2 salts (16 bytes); the length
/// is inferred from the call site.
pub(crate) fn generate_nonce<const N: usize>() -> [u8; N] {
    let mut nonce = [0u8; N];
    fill_random(&mut nonce);
    nonce
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_generate_nonce_length() {
        let nonce: [u8; 12] = generate_nonce();
        assert_eq!(nonce.len(), 12);

        let nonce_32: [u8; 32] = generate_nonce();
        assert_eq!(nonce_32.len(), 32);
    }

    #[test]
    fn test_generate_nonce_uniqueness() {
        let nonce1: [u8; 16] = generate_nonce();
        let nonce2: [u8; 16] = generate_nonce();
        assert_ne!(nonce1, nonce2);
    }
}
