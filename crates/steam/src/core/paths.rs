//! Names and paths that come from Steam or from a file are checked here before they touch the disk.

use std::path::{Component, Path, PathBuf};

/// Windows opens a device instead of a file for these names, whatever the extension.
fn is_device_name(part: &str) -> bool {
    let stem = part.split('.').next().unwrap_or("").trim_end();
    let numbered = |prefix: &str| {
        stem.len() == 4
            && stem.get(..3).is_some_and(|p| p.eq_ignore_ascii_case(prefix))
            && stem.as_bytes()[3].is_ascii_digit()
    };
    ["con", "prn", "aux", "nul"].iter().any(|d| stem.eq_ignore_ascii_case(d)) || numbered("com") || numbered("lpt")
}

/// One part of a path that Windows takes as written: a ':' would open a hidden stream of another file,
/// and a dot or a space at the end is silently dropped.
fn is_plain_part(part: &str) -> bool {
    !part.is_empty()
        && !part.contains(|c: char| c.is_control() || matches!(c, ':' | '*' | '?' | '"' | '<' | '>' | '|'))
        && !part.ends_with(['.', ' '])
        && !is_device_name(part)
}

/// Whether `name` is the name of one folder and nothing more.
pub fn is_safe_dir_name(name: &str) -> bool {
    !name.contains(['/', '\\']) && !name.starts_with(' ') && is_plain_part(name)
}

/// `path` as a relative one that cannot lead out of the folder it is joined to.
pub fn safe_relative_path(path: &str) -> Option<PathBuf> {
    let mut out = PathBuf::new();
    for part in Path::new(path).components() {
        match part {
            Component::Normal(part) if part.to_str().is_some_and(is_plain_part) => out.push(part),
            Component::CurDir => {}
            _ => return None,
        }
    }
    (!out.as_os_str().is_empty()).then_some(out)
}

/// Whether `path` really lies in `root` (a canonical path) once the links on the way are followed.
/// The part that does not exist yet does not matter.
pub fn resolves_within(root: &Path, path: &Path) -> bool {
    path.ancestors()
        .find(|p| std::fs::symlink_metadata(p).is_ok())
        .and_then(|p| p.canonicalize().ok())
        .is_some_and(|p| p.starts_with(root))
}

/// Where `path` of a downloaded file lies in `root`, if it stays in it.
pub fn confined(root: &Path, path: &str) -> Option<PathBuf> {
    safe_relative_path(path).map(|path| root.join(path))
}

/// Call `remove` for each of `files` that is in `root`, then delete the folders this left empty.
/// Paths that a link leads out of `root` are skipped. Returns the deleted folders, deepest first.
pub fn remove_files(root: &Path, files: &[String], mut remove: impl FnMut(&Path)) -> Vec<PathBuf> {
    let Ok(real) = root.canonicalize() else { return Vec::new() };
    let mut folders = std::collections::BTreeSet::new();
    for path in files.iter().filter_map(|f| confined(root, f)) {
        let Some(folder) = path.parent().filter(|p| resolves_within(&real, p)) else { continue };
        if std::fs::symlink_metadata(&path).is_ok_and(|m| !m.is_dir()) {
            remove(&path);
        }
        folders.extend(folder.ancestors().take_while(|p| *p != root).map(Path::to_path_buf));
    }
    // Sorted, a folder comes before what is in it.
    folders.into_iter().rev().filter(|p| std::fs::remove_dir(p).is_ok()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folder_names() {
        for good in ["Half-Life", "Fear & Hunger", ".hidden", "Conan", "COM", "Игра 2", "a.b"] {
            assert!(is_safe_dir_name(good), "{good}");
        }
        for bad in ["", " ", "..", ".", "a/b", "a\\b", "C:", "a:b", "nul", "CON.txt", "com1", "x.", "x ", " x", "a\0b", "a?"] {
            assert!(!is_safe_dir_name(bad), "{bad:?}");
        }
    }

    #[test]
    fn relative_paths() {
        assert_eq!(safe_relative_path("a/./b\\c.txt"), Some(PathBuf::from("a\\b\\c.txt")));
        for bad in ["", ".", "../a", "a/../../b", "/a", "\\\\srv\\x\\y", "C:\\a", "C:a", "a/file.txt:evil", "a/nul", "a/b. /c", "a\0"] {
            assert_eq!(safe_relative_path(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn removing_files_and_the_folders_left_empty() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("game");
        std::fs::create_dir_all(root.join("a").join("b")).unwrap();
        std::fs::create_dir_all(root.join("keep")).unwrap();
        for file in ["a/b/1", "a/2", "keep/3", "keep/4"] {
            std::fs::write(root.join(file), "x").unwrap();
        }
        std::fs::write(dir.path().join("outside"), "x").unwrap();
        let files = ["a/b/1", "a/2", "keep/3", "keep/none", "../outside", "keep"].map(String::from);
        let gone = remove_files(&root, &files, |p| std::fs::remove_file(p).unwrap());
        assert_eq!(gone, [root.join("a").join("b"), root.join("a")]);
        assert!(root.join("keep").join("4").exists() && !root.join("keep").join("3").exists());
        assert!(dir.path().join("outside").exists());
    }

    #[test]
    fn a_link_that_leads_out_is_seen() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("root");
        std::fs::create_dir_all(root.join("in")).unwrap();
        let real = root.canonicalize().unwrap();
        assert!(resolves_within(&real, &root.join("in").join("new").join("file")));
        assert!(!resolves_within(&real, dir.path()));
        // Making a link needs a right the user may not have.
        if std::os::windows::fs::symlink_dir(dir.path(), root.join("out")).is_ok() {
            assert!(!resolves_within(&real, &root.join("out").join("file")));
        }
    }
}
