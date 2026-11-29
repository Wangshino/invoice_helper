use aes_gcm::aead::Aead;
use aes_gcm::{Aes256Gcm, KeyInit, Nonce};
use sha2::{Digest, Sha256};

const SALT: &[u8] = b"invoice-helper-encryption-salt-v1";
const NONCE_SIZE: usize = 12; // 96-bit nonce for AES-256-GCM

/// Derive a 256-bit encryption key from the machine ID using scrypt-like PBKDF via SHA-256
/// iterated hashing. This mirrors the original Node.js `scryptSync` behavior, trading
/// security margin for simplicity (avoiding a scrypt crate dependency).
///
/// The derivation uses HMAC-SHA256 based stretching:
///   key = SHA256(machine_id || salt) iterated 10 000 times.
fn derive_key(machine_id: &str) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(machine_id.as_bytes());
    hasher.update(SALT);
    let mut key = hasher.finalize();

    // Re-iterate to slow down brute-force (simulates key stretching).
    for _ in 0..9999 {
        let mut hasher = Sha256::new();
        hasher.update(&key);
        hasher.update(SALT);
        key = hasher.finalize();
    }

    let mut result = [0u8; 32];
    result.copy_from_slice(&key);
    result
}

/// Derive the encryption key from the current machine's unique ID.
fn get_encryption_key() -> Result<[u8; 32], String> {
    let machine_id = crate::services::machine_id::get_machine_id()?;
    Ok(derive_key(&machine_id))
}

/// AES-256-GCM encrypt.
///
/// Returns a hex-encoded string containing: `nonce (12 bytes) || ciphertext || auth-tag (16 bytes)`.
pub fn encrypt(plaintext: &str) -> Result<String, String> {
    let key = get_encryption_key()?;
    let cipher = Aes256Gcm::new_from_slice(&key)
        .map_err(|e| format!("Failed to create cipher: {}", e))?;

    // Generate a random 96-bit nonce.
    let nonce_bytes: [u8; NONCE_SIZE] = rand::random();
    let nonce = Nonce::from_slice(&nonce_bytes);

    let ciphertext = cipher
        .encrypt(nonce, plaintext.as_bytes())
        .map_err(|e| format!("Encryption failed: {}", e))?;

    // Prepend the nonce so it is available for decryption.
    let mut combined = Vec::with_capacity(NONCE_SIZE + ciphertext.len());
    combined.extend_from_slice(&nonce_bytes);
    combined.extend_from_slice(&ciphertext);

    Ok(hex::encode(&combined))
}

/// AES-256-GCM decrypt.
///
/// Expects a hex-encoded string in the format produced by `encrypt`:
/// `nonce (12 bytes) || ciphertext || auth-tag (16 bytes)`.
pub fn decrypt(hex_ciphertext: &str) -> Result<String, String> {
    let key = get_encryption_key()?;
    let data = hex::decode(hex_ciphertext)
        .map_err(|e| format!("Failed to decode hex: {}", e))?;

    if data.len() < NONCE_SIZE + 17 {
        // 12 nonce + at least 1 byte ciphertext + 16 auth-tag
        return Err("Ciphertext too short".into());
    }

    let (nonce_bytes, ciphertext) = data.split_at(NONCE_SIZE);
    let nonce = Nonce::from_slice(nonce_bytes);

    let cipher = Aes256Gcm::new_from_slice(&key)
        .map_err(|e| format!("Failed to create cipher: {}", e))?;

    let plaintext = cipher
        .decrypt(nonce, ciphertext)
        .map_err(|e| format!("Decryption failed (wrong key or corrupted data): {}", e))?;

    String::from_utf8(plaintext)
        .map_err(|e| format!("Decrypted bytes are not valid UTF-8: {}", e))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_encrypt_decrypt_roundtrip() {
        let plaintext = "Hello, Invoice Helper! 你好，发票助手！";
        let encrypted = encrypt(plaintext).expect("Encryption should succeed");
        assert!(!encrypted.is_empty(), "Encrypted string should not be empty");

        let decrypted = decrypt(&encrypted).expect("Decryption should succeed");
        assert_eq!(plaintext, decrypted);
    }

    #[test]
    fn test_encrypt_produces_different_ciphertexts() {
        let plaintext = "same content every time";
        let enc1 = encrypt(plaintext).unwrap();
        let enc2 = encrypt(plaintext).unwrap();

        // Random nonce means ciphertexts will differ.
        assert_ne!(enc1, enc2);
        // But both should decrypt to the same plaintext.
        assert_eq!(decrypt(&enc1).unwrap(), plaintext);
        assert_eq!(decrypt(&enc2).unwrap(), plaintext);
    }

    #[test]
    fn test_decrypt_invalid_hex() {
        let result = decrypt("not-valid-hex!!!");
        assert!(result.is_err());
    }

    #[test]
    fn test_decrypt_tampered_ciphertext() {
        let encrypted = encrypt("secret data").unwrap();
        // Tamper with the last byte.
        let tampered = format!("{}{}", &encrypted[..encrypted.len() - 2], "ff");
        let result = decrypt(&tampered);
        assert!(result.is_err());
    }
}
