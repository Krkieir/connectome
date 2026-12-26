use std::fs::File;
use std::io::Read;
use std::path::Path;

use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use argon2::{Algorithm, Argon2, Params, Version};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64_STD;
use hmac::Hmac;
use pbkdf2::pbkdf2;
use rand::Rng;
use sha1::Sha1;
use sha2::{Digest, Sha512};
use uuid::Uuid;

use crate::CoreError;

const RANDOM_CHARS: &[u8] = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DerivedAuth {
    pub master_key: String,
    pub password: String,
}

/// Port of Sponka's `FilenCrypto.deriveAuth` (matching `filen-sdk-ts`).
pub fn derive_auth(
    raw_password: &str,
    salt: &str,
    auth_version: i32,
) -> Result<DerivedAuth, CoreError> {
    match auth_version {
        2 => {
            // PBKDF2-SHA512, salt as raw UTF-8 bytes of the hex string, 512-bit output split in half.
            let derived = pbkdf2_sha512(raw_password.as_bytes(), salt.as_bytes(), 200_000, 64)?;
            let hex_str = hex::encode(derived);
            let mid = hex_str.len() / 2;
            let master_key = hex_str[..mid].to_string();
            let password_half = &hex_str[mid..];
            // The password half is hashed once more with SHA-512 before it is sent.
            let password = sha512_hex(password_half.as_bytes());
            Ok(DerivedAuth {
                master_key,
                password,
            })
        }
        3 => {
            // Argon2id (v1.3, t=3, m=65536 KiB, p=4, hash_len=64), hex-decoded salt, no extra hashing.
            let salt_bytes = hex::decode(salt)
                .map_err(|e| CoreError::Sync(format!("Некорректная соль Filen (v3): {e}")))?;
            let params = Params::new(65_536, 3, 4, Some(64))
                .map_err(|e| CoreError::Sync(format!("Ошибка параметров Argon2id: {e}")))?;
            let argon2 = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
            let mut out = [0u8; 64];
            argon2
                .hash_password_into(raw_password.as_bytes(), &salt_bytes, &mut out)
                .map_err(|e| CoreError::Sync(format!("Ошибка Argon2id при входе в Filen: {e}")))?;
            let hex_str = hex::encode(out);
            let mid = hex_str.len() / 2;
            Ok(DerivedAuth {
                master_key: hex_str[..mid].to_string(),
                password: hex_str[mid..].to_string(),
            })
        }
        other => Err(CoreError::Sync(format!(
            "Неподдерживаемая версия авторизации Filen: {other}"
        ))),
    }
}

/// Metadata encryption v2: `"002" + 12-char ASCII IV + base64(ciphertext || tag)`.
pub fn encrypt_metadata(plaintext: &str, master_key: &str) -> Result<String, CoreError> {
    let key = derive_metadata_key(master_key)?;
    let iv = random_string(12);
    let cipher = Aes256Gcm::new_from_slice(&key)
        .map_err(|e| CoreError::Sync(format!("Ошибка инициализации AES-256-GCM: {e}")))?;
    let nonce = Nonce::from_slice(iv.as_bytes());
    let out = cipher
        .encrypt(nonce, plaintext.as_bytes())
        .map_err(|e| CoreError::Sync(format!("Ошибка шифрования метаданных Filen: {e}")))?;
    Ok(format!("002{iv}{}", BASE64_STD.encode(out)))
}

/// Metadata decryption v2. Tries each master key until one succeeds.
pub fn decrypt_metadata(metadata: &str, master_keys: &[String]) -> Option<String> {
    if metadata.len() < 15 || !metadata.starts_with("002") {
        return None;
    }
    let iv_str = metadata.get(3..15)?;
    let iv_bytes = iv_str.as_bytes();
    if iv_bytes.len() != 12 {
        return None;
    }
    let body = BASE64_STD.decode(metadata.get(15..)?).ok()?;
    let nonce = Nonce::from_slice(iv_bytes);
    for mk in master_keys {
        let Ok(key) = derive_metadata_key(mk) else {
            continue;
        };
        let Ok(cipher) = Aes256Gcm::new_from_slice(&key) else {
            continue;
        };
        if let Ok(plain) = cipher.decrypt(nonce, body.as_ref())
            && let Ok(text) = String::from_utf8(plain)
        {
            return Some(text);
        }
    }
    None
}

/// File chunk encryption v2: `12-byte ASCII IV || ciphertext || tag`.
pub fn encrypt_chunk(data: &[u8], file_key: &str) -> Result<Vec<u8>, CoreError> {
    let iv = random_string(12);
    let cipher = Aes256Gcm::new_from_slice(file_key.as_bytes())
        .map_err(|e| CoreError::Sync(format!("Ошибка ключа чанка Filen: {e}")))?;
    let nonce = Nonce::from_slice(iv.as_bytes());
    let ct = cipher
        .encrypt(nonce, data)
        .map_err(|e| CoreError::Sync(format!("Ошибка шифрования чанка Filen: {e}")))?;
    let mut out = Vec::with_capacity(12 + ct.len());
    out.extend_from_slice(iv.as_bytes());
    out.extend_from_slice(&ct);
    Ok(out)
}

/// File chunk decryption v2.
pub fn decrypt_chunk(data: &[u8], file_key: &str) -> Result<Vec<u8>, CoreError> {
    if data.len() < 12 {
        return Err(CoreError::Sync("Повреждённый чанк Filen (короче 12 байт)".to_string()));
    }
    let (iv, body) = data.split_at(12);
    let cipher = Aes256Gcm::new_from_slice(file_key.as_bytes())
        .map_err(|e| CoreError::Sync(format!("Ошибка ключа чанка Filen: {e}")))?;
    let nonce = Nonce::from_slice(iv);
    cipher
        .decrypt(nonce, body)
        .map_err(|e| CoreError::Sync(format!("Ошибка расшифровки чанка Filen: {e}")))
}

/// `nameHashed` for dir/create and upload/done (v2): `sha1(hex(sha512(lowercased name)))`.
pub fn hash_file_name_v2(name: &str) -> String {
    let lower = name.to_lowercase();
    let sha512_str = sha512_hex(lower.as_bytes());
    let digest = Sha1::digest(sha512_str.as_bytes());
    hex::encode(digest)
}

pub fn generate_file_key() -> String {
    random_string(32)
}

pub fn random_string(length: usize) -> String {
    let mut rng = rand::thread_rng();
    let mut out = String::with_capacity(length);
    for _ in 0..length {
        let idx = rng.gen_range(0..RANDOM_CHARS.len());
        out.push(RANDOM_CHARS[idx] as char);
    }
    out
}

pub fn uuid_v4() -> String {
    Uuid::new_v4().to_string()
}

pub fn sha512_hex(data: &[u8]) -> String {
    hex::encode(Sha512::digest(data))
}

pub fn sha512_hex_file(path: &Path) -> Result<String, CoreError> {
    let mut file = File::open(path)?;
    let mut hasher = Sha512::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex::encode(hasher.finalize()))
}

fn derive_metadata_key(master_key: &str) -> Result<[u8; 32], CoreError> {
    let bytes = master_key.as_bytes();
    let out = pbkdf2_sha512(bytes, bytes, 1, 32)?;
    let mut arr = [0u8; 32];
    arr.copy_from_slice(&out);
    Ok(arr)
}

fn pbkdf2_sha512(
    password: &[u8],
    salt: &[u8],
    iterations: u32,
    dk_len: usize,
) -> Result<Vec<u8>, CoreError> {
    let mut out = vec![0u8; dk_len];
    pbkdf2::<Hmac<Sha512>>(password, salt, iterations, &mut out)
        .map_err(|e| CoreError::Sync(format!("Ошибка PBKDF2-SHA512: {e}")))?;
    Ok(out)
}
