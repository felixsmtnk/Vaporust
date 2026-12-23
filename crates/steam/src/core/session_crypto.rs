//! The saved login is kept encrypted: whoever has it signs in without a password. Its key is random
//! and lies in the Windows Credential Manager, open only to this user of Windows.

use anyhow::{Context, Result, anyhow, bail};
use argon2::Argon2;
use chacha20poly1305::aead::{Aead, KeyInit};
use chacha20poly1305::{ChaCha20Poly1305, Key, Nonce};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

/// Tells the encrypted form from an open one. The names here are from the first versions and must not
/// change, or logins saved by them are lost.
const FORMAT: &str = "aurelia-session-v1";
const KEY_NAME: (&str, &str) = ("aurelia", "session-key");

/// The file. Everything but the format is in hex.
#[derive(Debug, Serialize, Deserialize)]
pub struct EncryptedSession {
    format: String,
    /// Always true; older programs look at it.
    #[serde(default)]
    keyring: bool,
    salt: String,
    nonce: String,
    ciphertext: String,
}

impl EncryptedSession {
    /// None: the text is something else.
    pub fn from_json(raw: &str) -> Option<Self> {
        serde_json::from_str(raw).ok().filter(|e: &Self| e.format == FORMAT)
    }
}

fn cipher(key: &str, salt: &[u8]) -> Result<ChaCha20Poly1305> {
    let mut out = Zeroizing::new([0; 32]);
    Argon2::default().hash_password_into(key.as_bytes(), salt, &mut *out).map_err(|e| anyhow!("no key for the saved login: {e}"))?;
    Ok(ChaCha20Poly1305::new(&Key::from(*out)))
}

pub fn encrypt(data: &[u8], key: &str) -> Result<EncryptedSession> {
    let (salt, nonce): ([u8; 16], [u8; 12]) = (rand::random(), rand::random());
    let hidden = cipher(key, &salt)?.encrypt(&Nonce::from(nonce), data).map_err(|_| anyhow!("the login could not be encrypted"))?;
    Ok(EncryptedSession {
        format: FORMAT.into(),
        keyring: true,
        salt: hex::encode(salt),
        nonce: hex::encode(nonce),
        ciphertext: hex::encode(hidden),
    })
}

pub fn decrypt(file: &EncryptedSession, key: &str) -> Result<Zeroizing<Vec<u8>>> {
    let bytes = |field: &str| hex::decode(field).context("the saved login is damaged");
    let nonce = Nonce::try_from(bytes(&file.nonce)?.as_slice()).map_err(|_| anyhow!("the saved login is damaged"))?;
    let open = cipher(key, &bytes(&file.salt)?)?.decrypt(&nonce, bytes(&file.ciphertext)?.as_slice());
    open.map(Zeroizing::new).map_err(|_| anyhow!("the saved login does not fit the key in Windows - sign in again"))
}

/// The key; with `create` a new one is made if there is none. Waits for Windows: not for async code.
pub fn key(create: bool) -> Result<Zeroizing<String>> {
    static KNOWN: std::sync::Mutex<Option<Zeroizing<String>>> = std::sync::Mutex::new(None);
    let mut known = KNOWN.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(key) = &*known {
        return Ok(key.clone());
    }
    let entry = keyring::Entry::new(KEY_NAME.0, KEY_NAME.1).context("the key store of Windows is not available")?;
    let key = match entry.get_password() {
        Ok(key) => key,
        // Only when there is surely none: a key replaced by mistake makes the saved login unreadable.
        Err(keyring::Error::NoEntry) if create => {
            let key = hex::encode(rand::random::<[u8; 32]>());
            entry.set_password(&key).context("the key store of Windows does not take the key")?;
            key
        }
        Err(keyring::Error::NoEntry) => bail!("the key of the saved login is not in Windows - sign in again"),
        Err(e) => return Err(e).context("the key store of Windows is not available"),
    };
    Ok(known.insert(Zeroizing::new(key)).clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hidden_and_open_again() {
        let file = encrypt(b"secret", "key").unwrap();
        assert_eq!(decrypt(&file, "key").unwrap().as_slice(), b"secret");
        assert!(decrypt(&file, "other").is_err());
        assert_ne!(encrypt(b"secret", "key").unwrap().ciphertext, file.ciphertext);
        let raw = serde_json::to_string(&file).unwrap();
        assert!(!raw.contains("secret") && EncryptedSession::from_json(&raw).is_some());
        assert!(EncryptedSession::from_json(r#"{"account_name":"x"}"#).is_none());
        for damaged in ["", "00", "zz"] {
            let file = EncryptedSession { nonce: damaged.into(), ..EncryptedSession::from_json(&raw).unwrap() };
            assert!(decrypt(&file, "key").is_err());
        }
    }

    /// Written by the first versions.
    #[test]
    fn old_files_open() {
        let raw = r#"{"format":"aurelia-session-v1","display_name":"x","salt":"63daf2b3a8d1e0f16272a0d017c3c76e","nonce":"46e05c6237d29e48971f8b28",
            "ciphertext":"dfa916e84a7eac822ea6eee8388f947662282f052dabee3f3c106d8843e0ce63c742bf7b0bde8962ba9974f532f797b85d91"}"#;
        let file = EncryptedSession::from_json(raw).unwrap();
        assert_eq!(decrypt(&file, "fixture-pass").unwrap().as_slice(), b"{\"refresh_token\":\"fixture-secret\"}");
    }
}
