//! Where the saves of a game lie on this PC. The cloud keeps a name such as
//! "%WinAppDataLocalLow%Studio/Game/save.json": a place in Windows and a path inside it. Names without a
//! place belong to the folder `remote`, which Steam has for every game.

use super::*;
use walkdir::WalkDir;

/// Steam puts this file into folders it watches. It is not a save.
const MARKER: &str = "steam_autocloud.vdf";

/// Which files of a game are saves: the developer writes these rules.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CloudRules {
    pub saves: Vec<SaveRule>,
    pub moves: Vec<MovedRoot>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct SaveRule {
    /// The place: "WinMyDocuments", "gameinstall"...
    pub root: String,
    pub path: String,
    /// Names of the files, with * and ?.
    pub pattern: String,
    pub recursive: bool,
}

/// On some systems a place is another one.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MovedRoot {
    pub root: String,
    pub os: String,
    /// "!=": on every system but this one.
    pub os_compare: String,
    pub use_instead: String,
    pub add_path: String,
    /// What to replace in the path, and with what.
    pub path_transforms: Vec<(String, String)>,
}

impl MovedRoot {
    fn for_windows(&self) -> bool {
        let named = self.os.is_empty() || self.os.eq_ignore_ascii_case("windows");
        named != (self.os_compare.trim() == "!=")
    }
}

/// The places of one game for one account.
#[derive(Debug, Clone)]
pub struct SavePaths {
    remote: PathBuf,
    game: PathBuf,
    rules: CloudRules,
    steam_id: u64,
}

impl SavePaths {
    /// `remote` is `userdata\\<account>\\<app>\\remote` of Steam, `game` the folder of the game.
    pub fn new(remote: PathBuf, game: PathBuf, mut rules: CloudRules, steam_id: u64) -> Self {
        rules.moves.retain(MovedRoot::for_windows);
        Self { remote, game, rules, steam_id }
    }

    /// The file on this PC. An error: a place that Windows does not have, or a name that leads out of it.
    pub fn resolve(&self, name: &str) -> Result<PathBuf> {
        let (base, path) = match split_root(name) {
            Some((root, path)) => {
                let base = self.root(root).with_context(|| format!("the place %{root}% is not known on this PC"))?;
                (base, self.transformed(root, path))
            }
            None => (self.remote.clone(), name.to_string()),
        };
        inside(&base, &path).filter(|p| *p != base).with_context(|| format!("not a path of a save: {name}"))
    }

    /// Saves on this PC by the rules of the game, with their names in the cloud.
    pub fn local_saves(&self) -> Vec<(String, PathBuf)> {
        let mut out: Vec<(String, PathBuf)> = Vec::new();
        for rule in &self.rules.saves {
            // Rules write "gameinstall" too, the cloud always the official name.
            let root = official_name(&rule.root);
            let path = self.with_ids(&rule.path).split(['/', '\\']).filter(|p| !matches!(*p, "" | ".")).collect::<Vec<_>>().join("/");
            let Some(folder) = self.root(root).and_then(|base| inside(&base, &self.transformed(root, &path))) else { continue };
            let depth = if rule.recursive { usize::MAX } else { 1 };
            for file in WalkDir::new(&folder).max_depth(depth).into_iter().filter_map(Result::ok).filter(|e| e.file_type().is_file()) {
                let title = file.file_name().to_string_lossy();
                // Not ours: the marker of a sync and what an interrupted write left behind.
                let leftover = title.contains(".vaporust-tmp-") || (title.starts_with('.') && title.ends_with(".tmp"));
                if title == MARKER || leftover || !fits(&rule.pattern, &title) {
                    continue;
                }
                // A name Windows cannot tell exactly would come back as another file.
                let Some(rest) = file.path().strip_prefix(&folder).ok().and_then(Path::to_str) else { continue };
                let slash = if path.is_empty() { "" } else { "/" };
                let name = format!("%{root}%{path}{slash}{}", rest.replace('\\', "/"));
                if out.iter().all(|(known, _)| *known != name) {
                    out.push((name, file.into_path()));
                }
            }
        }
        out
    }

    fn moved(&self, root: &str) -> Option<&MovedRoot> {
        self.rules.moves.iter().find(|m| m.root.eq_ignore_ascii_case(root))
    }

    fn transformed(&self, root: &str, path: &str) -> String {
        let transforms = self.moved(root).map_or(&[][..], |m| &m.path_transforms);
        transforms.iter().fold(path.to_string(), |path, (find, replace)| path.replacen(find, replace, 1))
    }

    fn root(&self, root: &str) -> Option<PathBuf> {
        match self.moved(root) {
            Some(m) => {
                let place = if m.use_instead.is_empty() { root } else { &m.use_instead };
                inside(&self.place(place)?, &self.with_ids(&m.add_path))
            }
            None => self.place(root),
        }
    }

    fn with_ids(&self, path: &str) -> String {
        let path = replace_no_case(path, "{64BitSteamID}", &self.steam_id.to_string());
        replace_no_case(&path, "{Steam3AccountID}", &(self.steam_id as u32).to_string())
    }

    /// A place Steam names, on this PC.
    fn place(&self, root: &str) -> Option<PathBuf> {
        use windows_sys::Win32::UI::Shell as shell;
        Some(match official_name(root) {
            "GameInstall" => self.game.clone(),
            // Asked from Windows: the user may have moved them to another disk or to OneDrive.
            "WinMyDocuments" => known_folder(&shell::FOLDERID_Documents)?,
            "WinAppDataLocal" => known_folder(&shell::FOLDERID_LocalAppData)?,
            "WinAppDataLocalLow" => known_folder(&shell::FOLDERID_LocalAppDataLow)?,
            "WinAppDataRoaming" => known_folder(&shell::FOLDERID_RoamingAppData)?,
            "WinSavedGames" => known_folder(&shell::FOLDERID_SavedGames)?,
            "WinProgramData" => known_folder(&shell::FOLDERID_ProgramData)?,
            "WindowsHome" => known_folder(&shell::FOLDERID_Profile)?,
            _ => return None,
        })
    }
}

/// Rules write the names of places in any case.
fn official_name(root: &str) -> &str {
    const NAMES: [&str; 8] = [
        "GameInstall", "WinMyDocuments", "WinAppDataLocal", "WinAppDataLocalLow", "WinAppDataRoaming", "WinSavedGames",
        "WinProgramData", "WindowsHome",
    ];
    NAMES.into_iter().find(|n| n.eq_ignore_ascii_case(root)).unwrap_or(root)
}

/// "%Place%path" to the place and the path.
fn split_root(name: &str) -> Option<(&str, &str)> {
    name.strip_prefix('%')?.split_once('%')
}

/// The path under `base`; None if it leads out or Windows would open something else by it.
fn inside(base: &Path, path: &str) -> Option<PathBuf> {
    let path = path.trim_start_matches(['/', '\\']);
    if path.split(['/', '\\']).all(|p| matches!(p, "" | ".")) {
        return Some(base.to_path_buf());
    }
    crate::core::paths::confined(base, path)
}

fn replace_no_case(text: &str, find: &str, with: &str) -> String {
    let (low, find) = (text.to_ascii_lowercase(), find.to_ascii_lowercase());
    let mut out = String::new();
    let mut from = 0;
    while let Some(at) = low[from..].find(&find) {
        out += &text[from..from + at];
        out += with;
        from += at + find.len();
    }
    out + &text[from..]
}

/// Whether a file name fits a pattern with * and ?, in any case as Windows sees names.
fn fits(pattern: &str, name: &str) -> bool {
    let chars = |s: &str| s.chars().flat_map(char::to_lowercase).collect::<Vec<_>>();
    let (pattern, name) = (chars(pattern), chars(name));
    // Where the last star is, and how much of the name it has taken.
    let mut star: Option<(usize, usize)> = None;
    let (mut p, mut n) = (0, 0);
    while n < name.len() {
        match pattern.get(p) {
            Some('*') => {
                star = Some((p, n));
                p += 1;
            }
            Some(&c) if c == '?' || c == name[n] => (p, n) = (p + 1, n + 1),
            _ => match star {
                Some((at, taken)) => {
                    star = Some((at, taken + 1));
                    (p, n) = (at + 1, taken + 1);
                }
                None => return false,
            },
        }
    }
    pattern[p..].iter().all(|&c| c == '*')
}

/// A folder of the user, as Windows has it now.
fn known_folder(id: &windows_sys::core::GUID) -> Option<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::{System::Com::CoTaskMemFree, UI::Shell::SHGetKnownFolderPath};
    let mut path = std::ptr::null_mut();
    // SAFETY: `path` is a valid place for the answer: null, or a string with a zero at the end, ours to free.
    unsafe {
        let ok = SHGetKnownFolderPath(id, 0, std::ptr::null_mut(), &mut path) == 0;
        let found = (ok && !path.is_null()).then(|| {
            let len = (0..).take_while(|&i| *path.add(i) != 0).count();
            std::ffi::OsString::from_wide(std::slice::from_raw_parts(path, len)).into()
        });
        CoTaskMemFree(path.cast());
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: u64 = 76561198000000000;

    fn paths(game: &Path, rules: CloudRules) -> SavePaths {
        SavePaths::new(PathBuf::from("C:\\remote"), game.to_path_buf(), rules, ID)
    }

    fn rule(root: &str, path: &str, pattern: &str, recursive: bool) -> SaveRule {
        SaveRule { root: root.into(), path: path.into(), pattern: pattern.into(), recursive }
    }

    #[test]
    fn names_to_files() {
        let paths = paths(Path::new("C:\\game"), CloudRules::default());
        let at = |name: &str| paths.resolve(name).ok();
        assert_eq!(at("sub/save.dat"), Some("C:\\remote\\sub\\save.dat".into()));
        assert_eq!(at("%GameInstall%/saves//1.sav"), Some("C:\\game\\saves\\1.sav".into()));
        assert_eq!(at("%gameinstall%x"), Some("C:\\game\\x".into()));
        let low = at("%WinAppDataLocalLow%Studio/save.json").unwrap();
        assert!(low.ends_with("AppData\\LocalLow\\Studio\\save.json"), "{low:?}");
        for bad in ["", "%GameInstall%", "../x", "%GameInstall%a/../../x", "%GameInstall%C:\\x", "a.txt:b", "nul", "%LinuxHome%x", "%x"] {
            assert!(paths.resolve(bad).is_err() || bad == "%x", "{bad}");
        }
    }

    #[test]
    fn places_moved_by_the_developer() {
        let moved = |os: &str, compare: &str| MovedRoot {
            root: "WinMyDocuments".into(),
            os: os.into(),
            os_compare: compare.into(),
            use_instead: "gameinstall".into(),
            add_path: "data/{64bitsteamid}".into(),
            path_transforms: vec![("Old".into(), "New".into())],
        };
        for (moved, here) in [(moved("Windows", "="), true), (moved("Linux", "!="), true), (moved("Linux", "="), false), (moved("windows", "!="), false)] {
            let paths = paths(Path::new("C:\\game"), CloudRules { moves: vec![moved], ..Default::default() });
            let file = paths.resolve("%WinMyDocuments%Old/Old.sav").unwrap();
            assert_eq!(file == Path::new("C:\\game").join("data").join(ID.to_string()).join("New").join("Old.sav"), here, "{file:?}");
        }
        assert_eq!(paths(Path::new("C:\\"), CloudRules::default()).with_ids("ы{steam3accountID}/{X}"), format!("ы{}/{{X}}", ID as u32));
    }

    #[test]
    fn saves_by_the_rules() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("saves").join("slot1")).unwrap();
        for file in ["saves/a.SAV", "saves/slot1/b.sav", "saves/slot1/note.txt", "saves/steam_autocloud.vdf"] {
            std::fs::write(dir.path().join(file), "x").unwrap();
        }
        let found = |rules: Vec<SaveRule>| {
            let paths = paths(dir.path(), CloudRules { saves: rules, ..Default::default() });
            let mut found = paths.local_saves();
            found.sort();
            for (name, file) in &found {
                assert_eq!(paths.resolve(name).unwrap(), *file);
            }
            found.into_iter().map(|(name, _)| name).collect::<Vec<_>>()
        };
        let deep = rule("gameinstall", "saves", "*.sav", true);
        assert_eq!(found(vec![deep.clone(), deep]), ["%GameInstall%saves/a.SAV", "%GameInstall%saves/slot1/b.sav"]);
        assert_eq!(found(vec![rule("GameInstall", "./saves/", "*", false)]), ["%GameInstall%saves/a.SAV"]);
        assert!(found(vec![rule("GameInstall", "none", "*", true), rule("LinuxHome", "", "*", true), rule("GameInstall", "..", "*", true)]).is_empty());
    }

    #[test]
    fn patterns() {
        for (pattern, name) in [("*", "x"), ("*.sav", "A.b.SAV"), ("save?.dat", "save7.dat"), ("a*b*c", "aXbXbc"), ("Сейв*", "сейв1"), ("*", "")] {
            assert!(fits(pattern, name), "{pattern} {name}");
        }
        for (pattern, name) in [("*.sav", "a.txt"), ("save?.dat", "save.dat"), ("a", "ab"), ("a*b", "abc"), ("?", "")] {
            assert!(!fits(pattern, name), "{pattern} {name}");
        }
    }
}
