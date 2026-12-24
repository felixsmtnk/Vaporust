//! What is kept between runs: settings of the downloads and the login.
//!
//! All of it lies in one folder ([`config_dir`]). Keys of `config.json` that are not known here stay as
//! they are: other versions may use them.

use crate::core::atomic::{write_atomic, write_atomic_async};
use crate::core::models::SessionState;
use crate::core::session_crypto::{self, EncryptedSession};
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

type Unknown = serde_json::Map<String, serde_json::Value>;

/// The proxy for all requests; empty is a direct connection.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct ProxyConfig {
    /// `http://host:8080`, `http://user:pass@host:8080` or `socks5://host:1080`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// Sites asked without the proxy, with commas between them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub no_proxy: Option<String>,
    #[serde(flatten)]
    unknown: Unknown,
}

/// `config.json`.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct LauncherConfig {
    /// The one library to work with. Unset: Steam's own, as it lists them. Live tests set it, so that
    /// they never touch real games.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub only_library: Option<PathBuf>,
    /// Steam's name of the language, when neither the game nor Steam tells one.
    pub language: Option<String>,
    pub proxy: ProxyConfig,
    /// Limit of the downloads in kbit/s; 0 is none.
    pub download_limit_kbit: u64,
    /// Steam's number of the download region; 0: as Steam picks.
    pub download_region: u32,
    #[serde(flatten)]
    unknown: Unknown,
}

impl LauncherConfig {
    /// The region to download from, given the one Steam picked.
    pub fn download_cell(&self, automatic: u32) -> u32 {
        if self.download_region == 0 { automatic } else { self.download_region }
    }

    /// Defaults when there is no file. An error is a file that cannot be read: do not save over it.
    pub fn load_blocking() -> Result<Self> {
        let path = config_file()?;
        match std::fs::read(&path) {
            Ok(raw) => serde_json::from_slice(&raw).with_context(|| format!("failed reading {}", path.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e).with_context(|| format!("failed reading {}", path.display())),
        }
    }

    pub async fn load() -> Result<Self> {
        tokio::task::spawn_blocking(Self::load_blocking).await?
    }

    pub async fn save(&self) -> Result<()> {
        write_atomic_async(config_file()?, serde_json::to_vec_pretty(self)?).await
    }
}

/// The folder of all files here: `AURELIA_CONFIG_DIR`, else `.config\Aurelia` of the user. The names are
/// from the first versions: with others the saved login would be lost.
pub fn config_dir() -> Result<PathBuf> {
    let set = |name| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    if let Some(dir) = set("AURELIA_CONFIG_DIR") {
        return Ok(dir);
    }
    if cfg!(test) {
        // A test that forgot its own folder must not touch the real one.
        return Ok(std::env::temp_dir().join(format!("vaporust-tests-{}", std::process::id())));
    }
    let home = set("HOME").or_else(|| set("USERPROFILE")).context("the folder of the user is not known")?;
    Ok(home.join(".config").join("Aurelia"))
}

fn config_file() -> Result<PathBuf> {
    Ok(config_dir()?.join("config.json"))
}

fn session_file() -> Result<PathBuf> {
    Ok(config_dir()?.join("session.json"))
}

/// The saved login; an empty one when there is none.
pub async fn load_session() -> Result<SessionState> {
    let path = session_file()?;
    tokio::task::spawn_blocking(move || {
        let session = read_session(&path, || session_crypto::key(false))?;
        renew_format(&path, &session);
        Ok(session)
    })
    .await?
}

/// A login saved by 0.13 or older is written anew in the present form, so that Argon2 runs once and not at
/// every start. A failure changes nothing: the old file still opens. Not from tests and section tours: they
/// look at the login of a program that may be an older one.
fn renew_format(path: &Path, session: &SessionState) {
    if cfg!(test) || std::env::var_os("VAPORUST_NOSAVE").is_some() || std::env::var_os("VAPORUST_TOUR").is_some() || running_tests() {
        return;
    }
    let old = std::fs::read_to_string(path).ok().and_then(|raw| EncryptedSession::from_json(&raw)).is_some_and(|f| f.is_old());
    if !old {
        return;
    }
    if let Err(e) = write_present_form(path, session) {
        tracing::warn!("the saved login keeps its old form: {e:#}");
    }
}

fn write_present_form(path: &Path, session: &SessionState) -> Result<()> {
    let data = zeroize::Zeroizing::new(serde_json::to_vec(session)?);
    let file = session_crypto::encrypt(&data, &session_crypto::key(false)?)?;
    write_atomic(path, &serde_json::to_vec_pretty(&file)?)
}

/// The tests of the program itself are built as "vaporust-<hash>.exe" by cargo.
fn running_tests() -> bool {
    std::env::current_exe().ok().and_then(|e| e.file_stem().map(|n| n.to_string_lossy().into_owned())).is_some_and(|n| n.len() > 24 && n.starts_with("vaporust-") && n[9..].chars().all(|c| c.is_ascii_hexdigit()))
}

fn read_session(path: &Path, key: impl FnOnce() -> Result<zeroize::Zeroizing<String>>) -> Result<SessionState> {
    let raw = match std::fs::read_to_string(path) {
        Ok(raw) => zeroize::Zeroizing::new(raw),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(SessionState::default()),
        Err(e) => return Err(e).context("the saved login cannot be read"),
    };
    match EncryptedSession::from_json(&raw) {
        Some(file) => serde_json::from_slice(&session_crypto::decrypt(&file, &key()?)?),
        // The first versions could write it openly; the next save encrypts it.
        None => serde_json::from_str(&raw),
    }
    .context("the saved login is damaged")
}

/// Whether there is a saved login, and it is encrypted.
pub fn session_is_saved() -> bool {
    saved_encrypted() == Some(true)
}

/// Whether the login on the disk is open for anyone who can read the file.
pub fn session_is_open() -> bool {
    saved_encrypted() == Some(false)
}

/// None - no login is saved.
fn saved_encrypted() -> Option<bool> {
    let raw = std::fs::read_to_string(session_file().ok()?).ok()?;
    Some(EncryptedSession::from_json(&raw).is_some())
}

/// Save the login, always encrypted. Without the key store of Windows nothing is written.
pub async fn save_session(session: &SessionState) -> Result<()> {
    let (path, data) = (session_file()?, zeroize::Zeroizing::new(serde_json::to_vec(session)?));
    tokio::task::spawn_blocking(move || {
        let file = session_crypto::encrypt(&data, &session_crypto::key(true)?)?;
        write_atomic(&path, &serde_json::to_vec_pretty(&file)?)
    })
    .await?
    .context("the login was not saved")
}

pub async fn delete_session() -> Result<()> {
    match tokio::fs::remove_file(session_file()?).await {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
        _ => Ok(()),
    }
}

/// What Steam Guard remembers this computer by. The first versions kept it in a folder of caches: taken
/// from there once.
pub fn guard_data_path() -> Result<PathBuf> {
    let path = config_dir()?.join("machine_tokens.json");
    if !path.exists() {
        let old = std::env::var_os("LOCALAPPDATA")
            .map(|dir| Path::new(&dir).join(r"steam-vent\steam-vent\cache\machine_tokens.json"))
            .and_then(|old| std::fs::read(old).ok());
        write_atomic(&path, old.as_deref().unwrap_or(b"{}")).context("Steam Guard's file cannot be made")?;
    }
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::secret::Secret;

    /// The login of this PC on a copy: read in the old form, written in the present one, the same when read again.
    /// Nothing of it is printed: `cargo test real_login_renews -- --ignored`.
    #[test]
    #[ignore = "reads the saved login of this PC"]
    fn real_login_renews() {
        let copy = std::env::temp_dir().join(format!("vaporust_login_copy_{}.json", std::process::id()));
        std::fs::copy(session_file().unwrap(), &copy).unwrap();
        let read = || {
            let raw = std::fs::read_to_string(&copy).unwrap();
            let old = EncryptedSession::from_json(&raw).map(|f| f.is_old());
            (old, serde_json::to_value(read_session(&copy, || session_crypto::key(false)).unwrap()).unwrap())
        };
        let before = read();
        let session: SessionState = serde_json::from_value(before.1.clone()).unwrap();
        write_present_form(&copy, &session).unwrap();
        let after = read();
        std::fs::remove_file(&copy).unwrap();
        println!("old form before: {:?}, after: {:?}, keys: {}", before.0, after.0, before.1.as_object().map_or(0, |o| o.len()));
        assert!(before.1 == after.1, "the login changed");
        assert_eq!(after.0, Some(false));
    }

    #[test]
    fn unknown_settings_stay() {
        let raw = r#"{"encrypt_session":true,"steam_library_path":"D:\\x","proxy":{"url":"socks5://h:1","mode":"x"},"language":null,"download_region":5}"#;
        let config: LauncherConfig = serde_json::from_str(raw).unwrap();
        assert_eq!((config.proxy.url.as_deref(), config.language.as_deref()), (Some("socks5://h:1"), None));
        assert_eq!((config.download_cell(9), LauncherConfig::default().download_cell(9)), (5, 9));
        let again = serde_json::to_value(&config).unwrap();
        assert_eq!((&again["encrypt_session"], &again["steam_library_path"], &again["proxy"]["mode"]), (&true.into(), &"D:\\x".into(), &"x".into()));
    }

    #[test]
    fn a_login_is_read_in_both_forms() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("session.json");
        let key = || Ok(zeroize::Zeroizing::new("key".to_string()));
        assert_eq!(read_session(&path, key).unwrap(), SessionState::default());

        let login = SessionState { account_name: Some("me".into()), refresh_token: Some(Secret::new("token")), ..Default::default() };
        let open = serde_json::to_vec(&login).unwrap();
        std::fs::write(&path, &open).unwrap();
        assert_eq!(read_session(&path, || anyhow::bail!("not needed")).unwrap(), login);

        std::fs::write(&path, serde_json::to_vec(&session_crypto::encrypt(&open, "key").unwrap()).unwrap()).unwrap();
        assert_eq!(read_session(&path, key).unwrap(), login);
        assert!(read_session(&path, || anyhow::bail!("no key")).is_err());
        std::fs::write(&path, "{").unwrap();
        assert!(read_session(&path, key).is_err());
    }
}
