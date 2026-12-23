//! Protection against cheats that comes with a game: such games do not start without the real Steam.

use std::path::Path;
use walkdir::WalkDir;

/// The folder and the file each one is known by.
const KNOWN: [(&str, &str, &str); 2] =
    [("Easy Anti-Cheat", "easyanticheat", "start_protected_game.exe"), ("BattlEye", "battleye", "beclient_x64.dll")];

/// The anti-cheats in the folder of a game. They lie near the top, so big games are not read whole.
pub fn detect(game: &Path) -> Vec<&'static str> {
    let mut found = Vec::new();
    for entry in WalkDir::new(game).min_depth(1).max_depth(4).into_iter().filter_map(Result::ok).take(20_000) {
        let name = entry.file_name().to_string_lossy();
        for (title, folder, file) in KNOWN {
            let mark = if entry.file_type().is_dir() { folder } else { file };
            if name.eq_ignore_ascii_case(mark) && !found.contains(&title) {
                found.push(title);
            }
        }
        if found.len() == KNOWN.len() {
            break;
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_by_a_folder_or_a_file() {
        let dir = tempfile::tempdir().unwrap();
        let game = dir.path();
        std::fs::create_dir_all(game.join("bin")).unwrap();
        // A file with the name of the folder means nothing.
        std::fs::write(game.join("bin").join("BattlEye"), "").unwrap();
        assert!(detect(game).is_empty());
        std::fs::write(game.join("bin").join("BEClient_x64.dll"), "").unwrap();
        assert_eq!(detect(game), ["BattlEye"]);
        std::fs::create_dir(game.join("EasyAntiCheat")).unwrap();
        assert_eq!(detect(game).len(), 2);
        assert!(detect(&game.join("none")).is_empty());
    }
}
