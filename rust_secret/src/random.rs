use zeroize::Zeroizing;

/// Returns `N` bytes from the operating system's CSPRNG, zeroized on drop.
///
/// Every random byte in the crate comes from here (or, for X25519 keys, from
/// the same OS source through `x25519-dalek`), so there is a single RNG to
/// reason about. The bytes are written straight into the `Zeroizing` buffer, so
/// secrets such as the device secret never sit in an unwiped copy; public
/// values (AES-GCM nonces, Argon2 salts) are copied out with `*`.
///
/// Panics only if the OS cannot supply randomness, in which case no key or
/// nonce could be generated safely anyway.
pub(crate) fn random_bytes<const N: usize>() -> Zeroizing<[u8; N]> {
    let mut bytes = Zeroizing::new([0u8; N]);
    getrandom::fill(bytes.as_mut()).expect("the OS random number generator is unavailable");
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_random_bytes_uniqueness() {
        let bytes1 = random_bytes::<16>();
        let bytes2 = random_bytes::<16>();
        assert_ne!(bytes1, bytes2);
    }
}
