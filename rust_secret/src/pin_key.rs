use crate::symmetric::AesKey;
use argon2::{Algorithm, Argon2, Params, Version};
use zeroize::Zeroizing;

// Argon2 parameters are pinned explicitly so that a future change of the
// `argon2` crate defaults can never silently make existing PINs unverifiable.
// These values equal the argon2 0.5 defaults (OWASP recommendation).
const ARGON2_M_COST_KIB: u32 = 19 * 1024;
const ARGON2_T_COST: u32 = 2;
const ARGON2_P_COST: u32 = 1;

/// Argon2 salt.
pub(crate) type Salt = [u8; 16];

/// Argon2id with the pinned parameters, keyed by `device_secret`.
fn argon2(device_secret: &[u8]) -> Argon2<'_> {
    let params = Params::new(
        ARGON2_M_COST_KIB,
        ARGON2_T_COST,
        ARGON2_P_COST,
        Some(size_of::<AesKey>()),
    )
    .expect("argon2 params are valid");
    Argon2::new_with_secret(device_secret, Algorithm::Argon2id, Version::V0x13, params)
        .expect("a device secret is far shorter than Argon2's 4 GiB secret limit")
}

/// Derives a 32-byte key from `pin` with Argon2id, keyed by `device_secret`.
///
/// The device secret goes in as Argon2's secret value `K` (RFC 9106 §3.1), the
/// input made for a key kept apart from the password, instead of being
/// concatenated onto the PIN: the two inputs stay separate, so no split of
/// one byte string into PIN and device secret can stand for another.
///
/// The result is deterministic for the same inputs and salt, and is zeroized
/// on drop. Both `pin` and `device_secret` are required to reproduce the key,
/// so a stolen database alone cannot be brute-forced offline.
pub(crate) fn derive_pin_key(pin: &[u8], device_secret: &[u8], salt: &Salt) -> Zeroizing<AesKey> {
    let mut output = Zeroizing::new(AesKey::default());

    argon2(device_secret)
        .hash_password_into(pin, salt, output.as_mut())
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
        let salt: Salt = [1u8; _];

        let key1 = derive_pin_key(pin, device_secret, &salt);
        let key2 = derive_pin_key(pin, device_secret, &salt);

        assert_eq!(key1, key2);
    }

    #[test]
    fn test_derive_pin_key_known_answer() {
        // Fixed inputs → fixed output. Any change to the pinned parameters,
        // the way the device secret is fed in, or the `argon2` crate's output
        // would lock users out of stored PINs, and fails this test first.
        let pin = b"123456";
        let device_secret = [0x5au8; 32];
        let salt: Salt = [7u8; _];

        let key = derive_pin_key(pin, &device_secret, &salt);

        assert_eq!(
            hex(key.as_ref()),
            "617a1c2f947e89a0b6f9962462be93d1cd6dd6e9c40c73f95b2ef14949641e03"
        );
    }

    #[test]
    fn test_argon2_secret_input_matches_rfc_9106() {
        // RFC 9106 §5.3, the Argon2id vector, which exercises the secret value
        // `K` that `derive_pin_key` feeds the device secret through.
        let secret = [0x03u8; 8];
        let params = argon2::ParamsBuilder::new()
            .m_cost(32)
            .t_cost(3)
            .p_cost(4)
            .data(argon2::AssociatedData::new(&[0x04u8; 12]).unwrap())
            .output_len(32)
            .build()
            .unwrap();
        let argon2 =
            Argon2::new_with_secret(&secret, Algorithm::Argon2id, Version::V0x13, params).unwrap();

        let mut tag = [0u8; 32];
        argon2
            .hash_password_into(&[0x01u8; 32], &[0x02u8; 16], &mut tag)
            .unwrap();

        assert_eq!(
            hex(&tag),
            "0d640df58d78766c08c037a34a8b53c9d01ef0452d75b65eb52520e96b01e659"
        );
    }

    #[test]
    fn test_derive_pin_key_does_not_concatenate() {
        // With `pin || device_secret` as the password these two would collide.
        let salt: Salt = [1u8; _];
        let key1 = derive_pin_key(b"1234", b"56secret", &salt);
        let key2 = derive_pin_key(b"123456", b"secret", &salt);
        assert_ne!(key1, key2);
    }

    #[test]
    fn test_derive_pin_key_variation() {
        let pin1 = b"123456";
        let pin2 = b"654321";
        let device_secret1 = b"secret1";
        let device_secret2 = b"secret2";
        let salt1: Salt = [1u8; _];
        let salt2: Salt = [2u8; _];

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

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|byte| format!("{byte:02x}")).collect()
    }
}
