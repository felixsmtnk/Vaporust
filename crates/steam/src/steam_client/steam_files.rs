//! Changing files that belong to Steam.
//!
//! A running Steam keeps its own copy of them and writes it back, undoing whatever was changed
//! meanwhile. So a change needs a [`Lease`], and there is none while Steam runs.

use super::*;
use crate::core::error::{ErrorKind, TypedError};
use std::sync::{Mutex, PoisonError};

/// Two changes of one file at once would lose one of them.
static WRITING: Mutex<()> = Mutex::new(());

/// The right to change some of Steam's files.
#[derive(Debug)]
pub struct Lease {
    files: Vec<PathBuf>,
}

impl Lease {
    /// Refused when Steam runs and has read any of the files; one it has never seen may be made.
    fn new(files: Vec<PathBuf>, running: impl Fn() -> bool) -> Result<Self> {
        if files.iter().any(|f| f.exists()) && running() {
            return Err(steam_running("Steam is running and would undo this change"));
        }
        Ok(Self { files })
    }

    /// A lease with no question asked, for tests.
    #[cfg(test)]
    pub(crate) fn test(files: &[&Path]) -> Self {
        Self { files: files.iter().map(|f| f.to_path_buf()).collect() }
    }

    /// Replace the text of a file by what `edit` makes of it; `edit` gets None if there is no file yet.
    pub(crate) fn rewrite(&self, file: &Path, edit: impl FnOnce(Option<&str>) -> Result<String>) -> Result<()> {
        if !self.files.iter().any(|f| f == file) {
            bail!("{} was not asked for", file.display());
        }
        let _writing = WRITING.lock().unwrap_or_else(PoisonError::into_inner);
        let old = match std::fs::read_to_string(file) {
            Ok(text) => Some(text),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(e).with_context(|| format!("failed reading {}", file.display())),
        };
        let new = edit(old.as_deref()).with_context(|| format!("failed updating {}", file.display()))?;
        if old.as_deref() == Some(new.as_str()) {
            return Ok(());
        }
        crate::core::atomic::write_atomic(file, new.as_bytes())
    }

    /// The same for a file that must be there.
    pub(crate) fn edit(&self, file: &Path, edit: impl FnOnce(&str) -> Result<String>) -> Result<()> {
        self.rewrite(file, |old| edit(old.context("the file is missing")?))
    }
}

/// The refusal of a change because Steam runs.
pub fn steam_running(why: impl std::fmt::Display) -> anyhow::Error {
    TypedError::new(ErrorKind::SteamRunning, format!("{why}. Close Steam and try again")).into()
}

impl SteamClient {
    /// Ask for the right to change `files`.
    pub async fn lease_steam_files(&self, files: &[&Path]) -> Result<Lease> {
        Lease::new(files.iter().map(|f| f.to_path_buf()).collect(), crate::core::steam::is_running)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_running_steam_refuses_known_files_only() {
        let dir = tempfile::tempdir().unwrap();
        let (known, new) = (dir.path().join("known"), dir.path().join("new"));
        std::fs::write(&known, "a").unwrap();
        let err = Lease::new(vec![known.clone()], || true).unwrap_err();
        assert_eq!(crate::core::error::classify(&err).kind, ErrorKind::SteamRunning);
        assert!(Lease::new(vec![new], || true).is_ok());
        assert!(Lease::new(vec![known], || false).is_ok());
    }

    #[test]
    fn changes_only_what_was_asked_for() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (dir.path().join("a"), dir.path().join("b"));
        let lease = Lease::test(&[&a]);
        assert!(lease.edit(&a, |_| Ok("x".into())).is_err(), "there is no file yet");
        lease.rewrite(&a, |old| Ok(format!("{old:?}"))).unwrap();
        assert_eq!(std::fs::read_to_string(&a).unwrap(), "None");
        assert!(lease.rewrite(&b, |_| Ok("x".into())).is_err());
        assert!(!b.exists());
        // An error of the edit leaves the file as it was.
        assert!(lease.edit(&a, |_| bail!("no")).is_err());
        assert_eq!(std::fs::read_to_string(&a).unwrap(), "None");
    }
}
