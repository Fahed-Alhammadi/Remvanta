//! The computer's TPM as the home of this PC's device key, on Windows.
//!
//! The key is made inside the TPM (Windows' "Microsoft Platform Crypto Provider") and cannot
//! be taken out, by this app or anything else. What the core keeps is only the key's name,
//! the same name the app before 0.4.0 kept, so a PC that was added stays the same computer.
//! The key belongs to this Windows user account and may be used without asking the person:
//! sessions also start while nobody is here.
//!
//! A PC without a TPM, or whose TPM cannot make a P-256 signing key, gives no key here, and
//! the core then keeps the key in a file.

/// What every key name of this app starts with. A development copy has its own, so it
/// never opens or removes the installed app's key.
#[cfg_attr(not(windows), allow(dead_code))]
pub const PREFIX: &str = if crate::paths::DEV { "Remvanta Dev device key " } else { "Remvanta device key " };

/// A new key's name: every key gets its own, so nothing is shared with another installation.
#[cfg_attr(not(windows), allow(dead_code))]
fn name_from(prefix: &str, random: &[u8; 16]) -> String {
    let hex = |bytes: &[u8]| bytes.iter().map(|b| format!("{b:02x}")).collect::<String>();
    let r = random;
    format!("{prefix}{}-{}-{}-{}-{}", hex(&r[..4]), hex(&r[4..6]), hex(&r[6..8]), hex(&r[8..10]), hex(&r[10..]))
}

/// The key name inside a handle, when it is one of this app's.
#[cfg_attr(not(windows), allow(dead_code))]
fn own_name<'a>(handle: &'a [u8], prefix: &str) -> Option<&'a str> {
    let name = std::str::from_utf8(handle).ok()?;
    (name.starts_with(prefix) && !name.contains('\0')).then_some(name)
}

/// The 65-byte point out of Windows' form of a public P-256 key: a mark, the length of one
/// number, then X and Y.
#[cfg_attr(not(windows), allow(dead_code))]
fn point(blob: &[u8]) -> Option<Vec<u8>> {
    const ECDSA_P256_PUBLIC: [u8; 4] = [0x45, 0x43, 0x53, 0x31];
    if blob.len() != 72 || blob[..4] != ECDSA_P256_PUBLIC || blob[4..8] != [32, 0, 0, 0] {
        return None;
    }
    let mut point = Vec::with_capacity(65);
    point.push(4);
    point.extend_from_slice(&blob[8..]);
    Some(point)
}

#[cfg(all(windows, test))]
use system::Tpm;
#[cfg(windows)]
pub use system::key_store;

#[cfg(windows)]
mod system {
    use std::ptr::{null, null_mut};
    use std::sync::Arc;

    use remvanta_engine::{Hardware, KeyStore};
    use sha2::{Digest, Sha256};
    use windows_sys::Win32::Foundation::NTE_BAD_KEYSET;
    use windows_sys::Win32::Security::Cryptography::{
        BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom, NCryptCreatePersistedKey, NCryptDeleteKey, NCryptExportKey, NCryptFinalizeKey,
        NCryptFreeObject, NCryptOpenKey, NCryptOpenStorageProvider, NCryptSetProperty, NCryptSignHash,
    };

    use super::{name_from, own_name, point};

    /// The TPM of this computer, for keys whose names start with `prefix`.
    pub struct Tpm {
        pub prefix: &'static str,
    }

    /// The key store for the core. A computer without a usable TPM makes no key with it,
    /// and the core then keeps the key in a file.
    pub fn key_store() -> Option<Hardware> {
        Some(Hardware(Arc::new(Tpm { prefix: super::PREFIX })))
    }

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// Something of Windows' key storage that is given back when it goes out of scope.
    struct Held(usize);

    impl Drop for Held {
        fn drop(&mut self) {
            if self.0 != 0 {
                // SAFETY: the value came from NCrypt and is given back once.
                unsafe { NCryptFreeObject(self.0) };
            }
        }
    }

    fn provider() -> Option<Held> {
        let mut provider = 0usize;
        // SAFETY: the name is a string that ends in zero and `provider` is valid to write.
        let status = unsafe { NCryptOpenStorageProvider(&mut provider, wide("Microsoft Platform Crypto Provider").as_ptr(), 0) };
        (status == 0 && provider != 0).then_some(Held(provider))
    }

    /// An error is Windows' own number for it. `NTE_BAD_KEYSET`: there is no such key.
    fn open(provider: &Held, name: &str) -> Result<Held, i32> {
        let mut key = 0usize;
        // SAFETY: as above; the key is opened for this user account.
        let status = unsafe { NCryptOpenKey(provider.0, &mut key, wide(name).as_ptr(), 0, 0) };
        if status == 0 && key != 0 { Ok(Held(key)) } else { Err(status) }
    }

    fn set(key: &Held, property: &str, value: u32) -> bool {
        let bytes = value.to_le_bytes();
        // SAFETY: four bytes are read from `bytes`.
        unsafe { NCryptSetProperty(key.0, wide(property).as_ptr(), bytes.as_ptr(), 4, 0) == 0 }
    }

    impl KeyStore for Tpm {
        fn create(&self) -> Option<Vec<u8>> {
            let mut random = [0u8; 16];
            // SAFETY: sixteen bytes are written to `random`.
            if unsafe { BCryptGenRandom(null_mut(), random.as_mut_ptr(), 16, BCRYPT_USE_SYSTEM_PREFERRED_RNG) } != 0 {
                return None;
            }
            let name = name_from(self.prefix, &random);
            let provider = provider()?;
            let mut key = 0usize;
            // SAFETY: the strings end in zero and `key` is valid to write.
            let status = unsafe { NCryptCreatePersistedKey(provider.0, &mut key, wide("ECDSA_P256").as_ptr(), wide(&name).as_ptr(), 0, 0) };
            if status != 0 || key == 0 {
                return None;
            }
            let key = Held(key);
            // Never to be taken out, and for signing only (2).
            let made = set(&key, "Export Policy", 0) && set(&key, "Key Usage", 2)
                // SAFETY: the key was made above and is not finished yet.
                && unsafe { NCryptFinalizeKey(key.0, 0) } == 0;
            made.then(|| name.into_bytes())
        }

        fn public_key(&self, handle: &[u8]) -> Option<Vec<u8>> {
            let key = open(&provider()?, own_name(handle, self.prefix)?).ok()?;
            let mut blob = [0u8; 72];
            let mut written = 0u32;
            // SAFETY: at most 72 bytes are written to `blob`.
            let status =
                unsafe { NCryptExportKey(key.0, 0, wide("ECCPUBLICBLOB").as_ptr(), null(), blob.as_mut_ptr(), 72, &mut written, 0) };
            (status == 0).then(|| point(&blob[..written as usize])).flatten()
        }

        fn sign(&self, handle: &[u8], message: &[u8]) -> Option<Vec<u8>> {
            let key = open(&provider()?, own_name(handle, self.prefix)?).ok()?;
            let hash = Sha256::digest(message);
            let mut signature = [0u8; 64];
            let mut written = 0u32;
            // SAFETY: 32 bytes are read from `hash` and at most 64 written to `signature`.
            let status = unsafe { NCryptSignHash(key.0, null(), hash.as_ptr(), 32, signature.as_mut_ptr(), 64, &mut written, 0) };
            // r then s, 32 bytes each.
            (status == 0 && written == 64).then(|| signature.to_vec())
        }

        fn delete(&self, handle: &[u8]) -> bool {
            let (Some(name), Some(provider)) = (own_name(handle, self.prefix), provider()) else { return false };
            let mut key = match open(&provider, name) {
                Ok(key) => key,
                Err(status) => return status == NTE_BAD_KEYSET,
            };
            // SAFETY: the key is open. When it is removed, Windows gives the value back itself.
            let gone = unsafe { NCryptDeleteKey(key.0, 0) } == 0;
            if gone {
                key.0 = 0;
            }
            gone
        }
    }
}

#[cfg(test)]
mod tests {
    #[cfg(windows)]
    use remvanta_engine::KeyStore;

    use super::*;

    #[test]
    fn a_new_key_is_named_like_the_app_before_named_it() {
        let name = name_from("Remvanta device key ", &[0x01, 0x23, 0x45, 0x67, 0x89, 0xab, 0xcd, 0xef, 0, 1, 2, 3, 4, 5, 6, 0xff]);
        assert_eq!(name, "Remvanta device key 01234567-89ab-cdef-0001-0203040506ff");
    }

    #[test]
    fn only_a_name_of_this_app_is_opened() {
        assert_eq!(own_name(b"Remvanta device key abc", "Remvanta device key "), Some("Remvanta device key abc"));
        // A development copy never touches the installed app's key, and the other way round.
        assert_eq!(own_name(b"Remvanta device key abc", "Remvanta Dev device key "), None);
        assert_eq!(own_name(b"Remvanta Dev device key abc", "Remvanta device key "), None);
        assert_eq!(own_name(b"Some other key", "Remvanta device key "), None);
        assert_eq!(own_name(&[0xff, 0xfe], "Remvanta device key "), None);
        assert_eq!(own_name(b"Remvanta device key a\0b", "Remvanta device key "), None);
    }

    #[test]
    fn the_public_key_comes_out_of_windows_form_as_one_point() {
        let mut blob = vec![0x45, 0x43, 0x53, 0x31, 32, 0, 0, 0];
        blob.extend([7u8; 32]);
        blob.extend([9u8; 32]);
        let point = point(&blob).unwrap();
        assert_eq!(point.len(), 65);
        assert_eq!(point[0], 4);
        assert_eq!(&point[1..33], &[7u8; 32]);
        assert_eq!(&point[33..], &[9u8; 32]);
    }

    #[test]
    fn a_key_of_another_kind_or_a_cut_answer_is_refused() {
        let mut other = vec![0x45, 0x43, 0x53, 0x33, 48, 0, 0, 0];
        other.extend([1u8; 96]);
        assert_eq!(point(&other), None);
        let mut cut = vec![0x45, 0x43, 0x53, 0x31, 32, 0, 0, 0];
        cut.extend([1u8; 63]);
        assert_eq!(point(&cut), None);
        assert_eq!(point(&[]), None);
    }

    /// With the real TPM. A computer without one (a CI runner) has nothing to test here.
    #[cfg(windows)]
    #[test]
    fn the_tpm_makes_a_key_signs_with_it_and_removes_it() {
        let store = Tpm { prefix: "Remvanta Test device key " };
        let Some(handle) = store.create() else {
            eprintln!("skipped: this computer's TPM gives no P-256 signing key");
            return;
        };
        let name = String::from_utf8(handle.clone()).unwrap();
        assert!(name.starts_with("Remvanta Test device key "));
        let public = store.public_key(&handle).expect("the public key");
        let signature = store.sign(&handle, b"a message").expect("a signature");
        assert_eq!(signature.len(), 64);
        let checked = remvanta_protocol::verify_signature(&public, b"a message", &remvanta_protocol::encode(&signature));
        let other = remvanta_protocol::verify_signature(&public, b"another message", &remvanta_protocol::encode(&signature));
        // Opened again by its name alone, as after a restart of the app.
        let again = Tpm { prefix: "Remvanta Test device key " }.public_key(name.as_bytes());
        let gone = store.delete(&handle);
        assert!(checked.is_ok());
        assert!(other.is_err());
        assert_eq!(again, Some(public));
        assert!(gone);
        assert_eq!(store.public_key(&handle), None, "the key is gone after delete");
        assert!(store.delete(&handle), "there is no such key any more, which Windows says");
        assert!(!store.delete(b"Some other key"), "not this app's to remove");
    }

    /// A key that something else made the way the app before 0.4.0 did (the test on the
    /// Windows computer makes one with .NET): `REMVANTA_TEST_OLD_KEY` is its name. Prints
    /// the public key and a signature, which that test then checks with .NET.
    #[cfg(windows)]
    #[test]
    fn a_key_the_app_before_made_still_signs() {
        let Ok(name) = std::env::var("REMVANTA_TEST_OLD_KEY") else { return };
        let store = Tpm { prefix: "Remvanta Test device key " };
        let public = store.public_key(name.as_bytes()).expect("the old key's public key");
        let signature = store.sign(name.as_bytes(), b"signed by the new app").expect("a signature with the old key");
        assert!(remvanta_protocol::verify_signature(&public, b"signed by the new app", &remvanta_protocol::encode(&signature)).is_ok());
        let hex = |bytes: &[u8]| bytes.iter().map(|b| format!("{b:02x}")).collect::<String>();
        println!("OLDKEY public={} signature={}", hex(&public), hex(&signature));
    }
}
