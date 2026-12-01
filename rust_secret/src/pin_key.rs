use crate::{KEY_LENGTH_16, KEY_LENGTH_32};
use argon2::{Algorithm, Argon2, Params, Version};
use zeroize::Zeroizing;

// Argon2 parameters are pinned explicitly so that a future change of the
// `argon2` crate defaults can never silently make existing PINs unverifiable.
// These values equal the argon2 0.5 defaults (OWASP recommendation).
const ARGON2_M_COST_KIB: u32 = 19 * 1024;
const ARGON2_T_COST: u32 = 2;
const ARGON2_P_COST: u32 = 1;

fn argon2() -> Argon2<'static> {
    let params = Params::new(
        ARGON2_M_COST_KIB,
        ARGON2_T_COST,
        ARGON2_P_COST,
        Some(KEY_LENGTH_32),
    )
    .expect("argon2 params are valid");
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
}

/// Derives a 32-byte key from `pin || device_secret` with Argon2id.
///
/// The result is deterministic for the same inputs and salt, and is zeroized
/// on drop. Both `pin` and `device_secret` are required to reproduce the key,
/// so a stolen database alone cannot be brute-forced offline.
pub(crate) fn derive_pin_key(
    pin: &[u8],
    device_secret: &[u8],
    salt: &[u8; KEY_LENGTH_16],
) -> Zeroizing<[u8; KEY_LENGTH_32]> {
    let mut input = Zeroizing::new(Vec::with_capacity(pin.len() + device_secret.len()));
    input.extend_from_slice(pin);
    input.extend_from_slice(device_secret);

    let mut output = Zeroizing::new([0u8; KEY_LENGTH_32]);

    argon2()
        .hash_password_into(&input, salt, output.as_mut())
        .expect("argon2 hashing with valid params never fails");

    output
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_derive_pin_key_consistency() {
        let pin = b"123456";
        let device_secret = b"my_secret_device_id";
        let salt = [1u8; KEY_LENGTH_16];

        let key1 = derive_pin_key(pin, device_secret, &salt);
        let key2 = derive_pin_key(pin, device_secret, &salt);

        assert_eq!(key1, key2);
    }

    #[test]
    fn test_derive_pin_key_matches_argon2_defaults() {
        // Guards against accidental drift of the pinned parameters: the output
        // must stay identical to what `Argon2::default()` produced when the
        // first PINs were persisted.
        let pin = b"123456";
        let device_secret = b"my_secret_device_id";
        let salt = [7u8; KEY_LENGTH_16];

        let pinned = derive_pin_key(pin, device_secret, &salt);

        let mut input = Vec::new();
        input.extend_from_slice(pin);
        input.extend_from_slice(device_secret);
        let mut expected = [0u8; KEY_LENGTH_32];
        Argon2::default()
            .hash_password_into(&input, &salt, &mut expected)
            .unwrap();

        assert_eq!(*pinned, expected);
    }

    #[test]
    fn test_derive_pin_key_variation() {
        let pin1 = b"123456";
        let pin2 = b"654321";
        let device_secret1 = b"secret1";
        let device_secret2 = b"secret2";
        let salt1 = [1u8; KEY_LENGTH_16];
        let salt2 = [2u8; KEY_LENGTH_16];

        let base_key = derive_pin_key(pin1, device_secret1, &salt1);

        // Change pin
        let diff_pin_key = derive_pin_key(pin2, device_secret1, &salt1);
        assert_ne!(base_key, diff_pin_key);

        // Change device_secret
        let diff_secret_key = derive_pin_key(pin1, device_secret2, &salt1);
        assert_ne!(base_key, diff_secret_key);

        // Change salt
        let diff_salt_key = derive_pin_key(pin1, device_secret1, &salt2);
        assert_ne!(base_key, diff_salt_key);
    }
}
