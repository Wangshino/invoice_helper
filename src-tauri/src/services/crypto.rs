//! Local secret storage (email account passwords).
//!
//! The key derivation, cipher parameters and wire format intentionally replicate
//! the Electron build (`src/main/services/crypto.ts`) so that a database written
//! by either version can be opened by the other on the same machine:
//!
//! * key  = `scrypt(machine_id, "invoice-helper-encryption-salt-v1", 32)`
//!   using Node's defaults `N = 16384`, `r = 8`, `p = 1`
//! * data = `base64(iv[16] || tag[16] || ciphertext)` with AES-256-GCM
//!   and a 16-byte IV (Node's `randomBytes(16)`, not the usual 12-byte nonce)

use aes_gcm::aead::consts::U16;
use aes_gcm::aead::Aead;
use aes_gcm::aes::Aes256;
use aes_gcm::{AesGcm, KeyInit, Nonce};
use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine;

/// AES-256-GCM with a 16-byte IV, as produced by Node's `createCipheriv` above.
type Aes256GcmIv16 = AesGcm<Aes256, U16, U16>;

const SALT: &[u8] = b"invoice-helper-encryption-salt-v1";
const KEY_LEN: usize = 32;
const IV_LEN: usize = 16;
const TAG_LEN: usize = 16;

/// Shortest ciphertext that could have been produced by [`encrypt_with_key`]
/// (IV + tag + at least one byte of encrypted data).
const MIN_CIPHERTEXT_LEN: usize = IV_LEN + TAG_LEN + 1;

/// Derive the 256-bit key from the machine ID with scrypt.
///
/// `log_n = 14` corresponds to `N = 16384`, the default cost of Node's
/// `scryptSync(password, salt, keylen)`.
fn derive_key(machine_id: &str) -> Result<[u8; KEY_LEN], String> {
    let params = scrypt::Params::new(14, 8, 1, KEY_LEN)
        .map_err(|e| format!("Invalid scrypt parameters: {e}"))?;
    let mut key = [0u8; KEY_LEN];
    scrypt::scrypt(machine_id.as_bytes(), SALT, &params, &mut key)
        .map_err(|e| format!("scrypt failed: {e}"))?;
    Ok(key)
}

fn get_encryption_key() -> Result<[u8; KEY_LEN], String> {
    let machine_id = crate::services::machine_id::get_machine_id()?;
    derive_key(&machine_id)
}

fn encrypt_with_key(key: &[u8; KEY_LEN], plaintext: &str) -> Result<String, String> {
    let cipher = Aes256GcmIv16::new_from_slice(key)
        .map_err(|e| format!("Failed to create cipher: {e}"))?;

    let iv: [u8; IV_LEN] = rand::random();
    let sealed = cipher
        .encrypt(Nonce::from_slice(&iv), plaintext.as_bytes())
        .map_err(|e| format!("Encryption failed: {e}"))?;
    let (ciphertext, tag) = sealed.split_at(sealed.len() - TAG_LEN);

    let mut out = Vec::with_capacity(IV_LEN + TAG_LEN + ciphertext.len());
    out.extend_from_slice(&iv);
    out.extend_from_slice(tag);
    out.extend_from_slice(ciphertext);
    Ok(BASE64.encode(out))
}

fn decrypt_with_key(key: &[u8; KEY_LEN], data: &[u8]) -> Result<String, String> {
    if data.len() < MIN_CIPHERTEXT_LEN {
        return Err("Ciphertext too short".into());
    }
    let (iv, rest) = data.split_at(IV_LEN);
    let (tag, ciphertext) = rest.split_at(TAG_LEN);

    let cipher = Aes256GcmIv16::new_from_slice(key)
        .map_err(|e| format!("Failed to create cipher: {e}"))?;
    let mut sealed = Vec::with_capacity(ciphertext.len() + TAG_LEN);
    sealed.extend_from_slice(ciphertext);
    sealed.extend_from_slice(tag);

    let plaintext = cipher
        .decrypt(Nonce::from_slice(iv), sealed.as_ref())
        .map_err(|_| "Decryption failed (wrong key or corrupted data)".to_string())?;
    String::from_utf8(plaintext).map_err(|e| format!("Decrypted bytes are not valid UTF-8: {e}"))
}

/// AES-256-GCM encrypt with a key derived from this machine's ID.
pub fn encrypt(plaintext: &str) -> Result<String, String> {
    let key = get_encryption_key()?;
    encrypt_with_key(&key, plaintext)
}

/// AES-256-GCM decrypt of a value produced by [`encrypt`] or by the Electron build.
pub fn decrypt(ciphertext: &str) -> Result<String, String> {
    let data = BASE64
        .decode(ciphertext)
        .map_err(|e| format!("Failed to decode base64: {e}"))?;
    let key = get_encryption_key()?;
    decrypt_with_key(&key, &data)
}

/// Decrypt a stored secret, tolerating values an earlier Tauri build saved in plain text.
///
/// Early builds wrote the password column without encrypting it. Such values are
/// returned as they are; anything that has the shape of a ciphertext must decrypt
/// successfully, otherwise an error is reported.
pub fn decrypt_secret(stored: &str) -> Result<String, String> {
    match decrypt(stored) {
        Ok(plaintext) => Ok(plaintext),
        Err(err) if looks_encrypted(stored) => Err(err),
        Err(_) => {
            log::warn!("A stored secret is not encrypted (saved by an earlier build); treating it as plain text");
            Ok(stored.to_string())
        }
    }
}

/// Whether `value` has the shape of a base64 `iv || tag || ciphertext` blob.
fn looks_encrypted(value: &str) -> bool {
    BASE64
        .decode(value)
        .map(|data| data.len() >= MIN_CIPHERTEXT_LEN)
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLAINTEXT: &str = "你好, Invoice Helper! mail@例え.テスト";

    /// Reference values produced by Node.js (`crypto.scryptSync`, `createCipheriv`).
    const NODE_SCRYPT_HEX: &str = "949cf05dd56b4897563bddabfaf7d512200177efc14987d36b824f2828a08a97";
    const NODE_KEY_HEX: &str = "000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f";
    const NODE_CIPHERTEXT_B64: &str =
        "cHFyc3R1dnd4eXp7fH1+f46jdhq1ATmTDW+pU28NP7QlyvXvkFSM6xXyIUvjvT/NBQnPqrUc0Hy9mXqO1qB7kHLed+V7s0M4ImPXM0E=";

    fn key_from_hex(hex_str: &str) -> [u8; KEY_LEN] {
        let bytes = hex::decode(hex_str).expect("valid hex");
        let mut key = [0u8; KEY_LEN];
        key.copy_from_slice(&bytes);
        key
    }

    #[test]
    fn key_derivation_matches_node_scrypt() {
        let key = derive_key("test-machine-id").expect("scrypt should succeed");
        assert_eq!(hex::encode(key), NODE_SCRYPT_HEX);
    }

    #[test]
    fn decrypts_a_ciphertext_produced_by_node() {
        let key = key_from_hex(NODE_KEY_HEX);
        let plaintext = decrypt_with_key(&key, &BASE64.decode(NODE_CIPHERTEXT_B64).unwrap())
            .expect("Node ciphertext should decrypt");
        assert_eq!(plaintext, PLAINTEXT);
    }

    #[test]
    fn encrypt_then_decrypt_roundtrip() {
        let key = key_from_hex(NODE_KEY_HEX);
        let encrypted = encrypt_with_key(&key, PLAINTEXT).expect("encryption should succeed");
        assert_eq!(decrypt_with_key(&key, &BASE64.decode(&encrypted).unwrap()).unwrap(), PLAINTEXT);
    }

    #[test]
    fn layout_is_iv_then_tag_then_ciphertext() {
        let key = key_from_hex(NODE_KEY_HEX);
        let data = BASE64
            .decode(encrypt_with_key(&key, "abc").unwrap())
            .unwrap();
        // 16 IV + 16 tag + 3 encrypted bytes
        assert_eq!(data.len(), IV_LEN + TAG_LEN + 3);
    }

    #[test]
    fn each_encryption_uses_a_fresh_iv() {
        let key = key_from_hex(NODE_KEY_HEX);
        let first = encrypt_with_key(&key, "same input").unwrap();
        let second = encrypt_with_key(&key, "same input").unwrap();
        assert_ne!(first, second);
    }

    #[test]
    fn tampered_ciphertext_is_rejected() {
        let key = key_from_hex(NODE_KEY_HEX);
        let mut data = BASE64.decode(NODE_CIPHERTEXT_B64).unwrap();
        let last = data.len() - 1;
        data[last] ^= 0xff;
        assert!(decrypt_with_key(&key, &data).is_err());
    }

    #[test]
    fn rejects_wrong_key_and_malformed_input() {
        let key = key_from_hex(NODE_KEY_HEX);
        let other = key_from_hex(&"ff".repeat(KEY_LEN));
        let data = BASE64.decode(NODE_CIPHERTEXT_B64).unwrap();
        assert!(decrypt_with_key(&other, &data).is_err());
        assert!(decrypt_with_key(&key, &[0u8; 8]).is_err());
        assert!(decrypt("not base64!").is_err());
    }

    #[test]
    fn detects_whether_a_value_is_encrypted() {
        assert!(looks_encrypted(NODE_CIPHERTEXT_B64));
        assert!(!looks_encrypted("my-email-password"));
        assert!(!looks_encrypted(""));
        assert!(!looks_encrypted("short-but-valid-base64=="));
    }

    /// Runs against the real machine ID. `IH_INTEROP_IN` is a ciphertext produced by
    /// the Electron implementation for the text in `IH_INTEROP_PLAINTEXT` and must
    /// decrypt here; the Rust ciphertext printed on the last line must decrypt in Node.
    #[test]
    #[ignore = "needs values generated by the Electron crypto implementation; see docs/dev-log.md"]
    fn electron_interop_on_this_machine() {
        let plaintext = std::env::var("IH_INTEROP_PLAINTEXT").expect("IH_INTEROP_PLAINTEXT");
        let node_ciphertext = std::env::var("IH_INTEROP_IN").expect("IH_INTEROP_IN");

        assert_eq!(
            decrypt(&node_ciphertext).expect("Electron ciphertext must decrypt"),
            plaintext
        );
        println!(
            "IH_RUST_CIPHERTEXT={}",
            encrypt(&plaintext).expect("encryption should succeed")
        );
    }
}
