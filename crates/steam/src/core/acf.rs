//! Reading `appmanifest_<appid>.acf`, the file in which Steam keeps what is installed.

use super::vdf_text::{Tok, unescape, vdf_tokens};
use std::collections::HashMap;

/// The fields of an appmanifest this library needs.
#[derive(Debug, Default)]
pub struct AppManifest {
    pub app_id: Option<u32>,
    pub install_dir: Option<String>,
    name: Option<String>,
    /// The account that installed the game; None - not written down.
    pub last_owner: Option<u64>,
    pub state_flags: Option<u32>,
    pub last_updated: u64,
    pub build_id: u64,
    /// The chosen branch, "public" by default.
    pub active_branch: String,
    /// The chosen language.
    pub language: Option<String>,
    pub size_on_disk: u64,
}

impl AppManifest {
    fn has(&self, bits: u32) -> bool {
        self.state_flags.is_some_and(|flags| flags & bits != 0)
    }

    pub fn fully_installed(&self) -> bool {
        self.has(4)
    }

    pub fn update_pending(&self) -> bool {
        self.has(2)
    }

    /// Steam downloads the game: running (1024) or started (256), and not taken out of the queue (512).
    pub fn steam_downloading(&self) -> bool {
        self.has(256 | 1024) && !self.has(512)
    }

    pub fn display_name(&self) -> Option<String> {
        let name = self.name.as_deref()?.trim();
        (!name.is_empty()).then(|| name.to_string())
    }
}

/// Every "key" "value" pair with the names of the blocks around it, in the order of the file.
fn pairs<'a>(raw: &'a str, mut each: impl FnMut(&[&'a str], &'a str, &'a str)) {
    let mut blocks: Vec<&str> = Vec::new();
    let mut key: Option<&str> = None;
    for token in vdf_tokens(raw) {
        match token {
            Tok::Str(_, text) => match key.take() {
                Some(k) => each(&blocks, k, text),
                None => key = Some(text),
            },
            Tok::Open(_) => blocks.push(key.take().unwrap_or("")),
            Tok::Close(_) => {
                key = None;
                blocks.pop();
            }
        }
    }
}

/// Where a pair lies: right in "AppState" (or in no block at all), or in the named block of it.
fn section<'a>(blocks: &[&'a str]) -> Option<&'a str> {
    match blocks {
        [] => Some(""),
        [root] if root.eq_ignore_ascii_case("AppState") => Some(""),
        [root, block] if root.eq_ignore_ascii_case("AppState") => Some(block),
        [block] => Some(block),
        _ => None,
    }
}

pub fn parse_app_manifest(raw: &str) -> AppManifest {
    let mut m = AppManifest { active_branch: "public".to_string(), ..Default::default() };
    pairs(raw, |blocks, key, value| {
        let key = key.to_ascii_lowercase();
        match section(blocks) {
            Some("") => match key.as_str() {
                "appid" => m.app_id = value.parse().ok(),
                "installdir" => {
                    let dir = unescape(value);
                    // A name that leads out of steamapps\common is no name.
                    if super::paths::is_safe_dir_name(&dir) {
                        m.install_dir = Some(dir);
                    } else {
                        tracing::warn!("an appmanifest has an unsafe installdir {dir:?}");
                    }
                }
                "name" => m.name = Some(unescape(value)),
                "lastowner" => m.last_owner = value.parse().ok().filter(|&id| id != 0),
                "stateflags" => m.state_flags = value.parse().ok(),
                "lastupdated" => m.last_updated = value.parse().unwrap_or(0),
                "buildid" => m.build_id = value.parse().unwrap_or(0),
                "sizeondisk" => m.size_on_disk = value.parse().unwrap_or(0),
                _ => {}
            },
            Some(block) if block.eq_ignore_ascii_case("UserConfig") => {
                let value = value.trim();
                match key.as_str() {
                    "betakey" if !value.is_empty() => m.active_branch = value.to_string(),
                    "language" if !value.is_empty() => m.language = Some(value.to_string()),
                    _ => {}
                }
            }
            _ => {}
        }
    });
    m
}

/// The installed depots with the numbers of their manifests.
pub fn installed_depots(raw: &str) -> HashMap<u64, u64> {
    let mut depots = HashMap::new();
    pairs(raw, |blocks, key, value| {
        if let [.., list, depot] = blocks
            && list.eq_ignore_ascii_case("InstalledDepots")
            && key.eq_ignore_ascii_case("manifest")
            && let (Ok(depot), Ok(manifest)) = (depot.parse(), value.parse())
        {
            depots.insert(depot, manifest);
        }
    });
    depots
}

#[cfg(test)]
mod tests {
    use super::*;

    const RAW: &str = r#"
"AppState"
{
	"appid"		"70"
	"name"		"Half-Life \"1\""
	"StateFlags"		"1030"
	"installdir"		"Half-Life"
	"LastOwner"		"0"
	"buildid"		"15"
	"SizeOnDisk"		"600"
	"InstalledDepots"
	{
		"1"
		{
			"manifest"		"111"
			"size"		"5"
		}
		"3" { "manifest" "333" "size" "7" }
	}
	"UserConfig"
	{
		"language"		"russian"
		"BetaKey"		"steam_legacy"
	}
	"MountedConfig"
	{
		"language"		"english"
	}
}
"#;

    #[test]
    fn reads_the_fields() {
        let m = parse_app_manifest(RAW);
        assert_eq!(m.app_id, Some(70));
        assert_eq!(m.display_name().as_deref(), Some("Half-Life \"1\""));
        assert_eq!(m.install_dir.as_deref(), Some("Half-Life"));
        assert_eq!((m.last_owner, m.build_id, m.size_on_disk), (None, 15, 600));
        assert_eq!((m.active_branch.as_str(), m.language.as_deref()), ("steam_legacy", Some("russian")));
        assert!(m.fully_installed() && m.update_pending() && m.steam_downloading());
        assert_eq!(installed_depots(RAW), HashMap::from([(1, 111), (3, 333)]));
    }

    #[test]
    fn a_folder_name_cannot_lead_out() {
        for bad in ["..", "..\\\\..\\\\Windows", "a/b", "C:\\\\x"] {
            let raw = format!("\"AppState\" {{ \"installdir\" \"{bad}\" }}");
            assert_eq!(parse_app_manifest(&raw).install_dir, None, "{bad}");
        }
    }

    #[test]
    fn a_broken_file_gives_defaults() {
        for raw in ["", "}}}}", "\"AppState\" {", "\"appid\"", "\u{0}\u{0}"] {
            assert_eq!(parse_app_manifest(raw).active_branch, "public");
            assert!(installed_depots(raw).is_empty());
        }
    }
}
