//! Steam's library folders: where they are and what lies in them.

pub mod anticheat;
pub mod relocate;

use crate::core::config::LauncherConfig;
use crate::core::vdf_text::{Tok, unescape, vdf_tokens};
use std::path::{Path, PathBuf};

/// Every library folder, Steam's own first, each once. Only folders Steam itself knows about: a
/// forgotten one on some disk may hold an old record of the same game, and changing that instead of
/// the real one would be worse than not finding it.
pub async fn all_library_roots() -> Vec<PathBuf> {
    if let Some(only) = LauncherConfig::load().await.ok().and_then(|c| c.only_library) {
        return vec![only];
    }
    let Some(steam) = crate::core::steam::steam_dir() else {
        return Vec::new();
    };
    tokio::task::spawn_blocking(move || roots_of(&steam)).await.unwrap_or_default()
}

/// The two copies of the list of libraries: Steam reads the first and refreshes the second.
pub(crate) fn index_files(steam: &Path) -> [PathBuf; 2] {
    ["config", "steamapps"].map(|dir| steam.join(dir).join("libraryfolders.vdf"))
}

fn roots_of(steam: &Path) -> Vec<PathBuf> {
    let mut found = vec![steam.to_path_buf()];
    for file in index_files(steam) {
        if let Ok(raw) = std::fs::read_to_string(&file) {
            found.extend(library_folder_paths(&raw));
        }
    }
    let mut roots: Vec<PathBuf> = Vec::new();
    for dir in found {
        // Also drops what is not there now, such as an unplugged disk.
        let Ok(real) = std::fs::canonicalize(&dir) else { continue };
        let real = without_verbatim_prefix(real);
        if real.join("steamapps").is_dir() && !roots.contains(&real) {
            roots.push(real);
        }
    }
    roots
}

/// `\\?\C:\Games` as people and Steam write it. A disk without a letter has no such form.
fn without_verbatim_prefix(path: PathBuf) -> PathBuf {
    let plain = path.to_str().and_then(|s| {
        if let Some(share) = s.strip_prefix(r"\\?\UNC\") {
            return Some(format!(r"\\{share}"));
        }
        let rest = s.strip_prefix(r"\\?\")?;
        matches!(rest.as_bytes(), [letter, b':', b'\\', ..] if letter.is_ascii_alphabetic()).then(|| rest.to_string())
    });
    plain.map_or(path, PathBuf::from)
}

/// The folders listed in a `libraryfolders.vdf`: `"1" { "path" "D:\\Games" ... }`, or `"1" "D:\\Games"`
/// as Steam wrote it before 2021.
pub fn library_folder_paths(raw: &str) -> Vec<PathBuf> {
    let is_number = |key: &str| !key.is_empty() && key.bytes().all(|b| b.is_ascii_digit());
    let mut out = Vec::new();
    let mut blocks: Vec<&str> = Vec::new();
    let mut key: Option<&str> = None;
    for token in vdf_tokens(raw) {
        match token {
            Tok::Open(_) => blocks.push(key.take().unwrap_or("")),
            Tok::Close(_) => {
                key = None;
                blocks.pop();
            }
            Tok::Str(_, text) => {
                let Some(k) = key.take() else {
                    key = Some(text);
                    continue;
                };
                let listed = match blocks[..] {
                    [_] => is_number(k),
                    [_, library] => is_number(library) && k.eq_ignore_ascii_case("path"),
                    _ => false,
                };
                if listed && !text.is_empty() {
                    out.push(PathBuf::from(unescape(text)));
                }
            }
        }
    }
    out
}

/// The folder of an installed game, or of a soundtrack, which Steam keeps in `music`.
pub fn resolve_install_dir(steamapps: &Path, installdir: &str) -> PathBuf {
    let common = steamapps.join("common").join(installdir);
    let music = steamapps.join("music").join(installdir);
    if !common.is_dir() && music.is_dir() { music } else { common }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_forms_of_the_list() {
        let new = "\"libraryfolders\"\n{\n\t\"0\"\n\t{\n\t\t\"path\"\t\t\"C:\\\\Steam\"\n\t\t\"label\"\t\t\"\"\n\t\t\"apps\"\n\t\t{\n\t\t\t\"70\"\t\t\"5\"\n\t\t}\n\t}\n\t\"1\" { \"path\" \"D:\\\\Игры\" }\n}\n";
        assert_eq!(library_folder_paths(new), [PathBuf::from("C:\\Steam"), PathBuf::from("D:\\Игры")]);
        let old = "\"LibraryFolders\"\n{\n\t\"TimeNextStatsReport\"\t\"1\"\n\t\"1\"\t\"D:\\\\Games\"\n}";
        assert_eq!(library_folder_paths(old), [PathBuf::from("D:\\Games")]);
        for broken in ["", "{{{", "}}}", "\"1\"", "\"libraryfolders\" { \"1\" {"] {
            assert!(library_folder_paths(broken).is_empty());
        }
    }

    #[test]
    fn roots_once_and_only_existing() {
        let dir = tempfile::tempdir().unwrap();
        let (steam, second) = (dir.path().join("Steam"), dir.path().join("Second"));
        for lib in [&steam, &second] {
            std::fs::create_dir_all(lib.join("steamapps")).unwrap();
        }
        std::fs::create_dir_all(steam.join("config")).unwrap();
        let list = |paths: &[&Path]| {
            let rows: String = paths
                .iter()
                .enumerate()
                .map(|(i, p)| format!("\"{i}\" {{ \"path\" \"{}\" }}", crate::core::vdf_text::escape(&p.display().to_string())))
                .collect();
            format!("\"libraryfolders\" {{ {rows} }}")
        };
        let gone = dir.path().join("Gone");
        std::fs::write(&index_files(&steam)[0], list(&[&steam, &second, &gone])).unwrap();
        std::fs::write(&index_files(&steam)[1], list(&[&steam, &second.join(".")])).unwrap();
        let real = |p: &Path| without_verbatim_prefix(p.canonicalize().unwrap());
        assert_eq!(roots_of(&steam), [real(&steam), real(&second)]);
    }

    #[test]
    fn plain_paths() {
        for (long, plain) in [
            (r"\\?\C:\Games", r"C:\Games"),
            (r"\\?\UNC\server\share", r"\\server\share"),
            (r"\\?\Volume{1}\x", r"\\?\Volume{1}\x"),
            (r"D:\x", r"D:\x"),
        ] {
            assert_eq!(without_verbatim_prefix(long.into()), PathBuf::from(plain));
        }
    }
}
