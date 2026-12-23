//! plugin.toml: what a plugin is called, what it wants to do and where its script is.

use crate::Plugin;
use serde::Deserialize;
use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};

/// Neither file of a plugin needs more.
const MAX_FILE: u64 = 1 << 20;

macro_rules! permissions {
    ($($name:ident = $key:literal,)*) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub enum Permission {
            $($name,)*
        }

        impl Permission {
            /// As written in plugin.toml.
            pub fn key(self) -> &'static str {
                match self {
                    $(Self::$name => $key,)*
                }
            }

            fn parse(key: &str) -> Result<Self, String> {
                match key {
                    $($key => Ok(Self::$name),)*
                    "trades.read" | "trades.write" => Err(format!("wants '{key}', and Vaporust gives plugins no trades")),
                    _ => Err(format!("unknown permission '{key}'")),
                }
            }
        }
    };
}

permissions! {
    AccountRead = "account.read",
    FriendsRead = "friends.read",
    LibraryRead = "library.read",
    ChatRead = "chat.read",
    ChatWrite = "chat.write",
    StatusWrite = "status.write",
    Notifications = "notifications",
    Storage = "storage",
    Network = "network",
    GamesLaunch = "games.launch",
    DownloadsRead = "downloads.read",
    StoreRead = "store.read",
    Clipboard = "clipboard",
    InventoryRead = "inventory.read",
    AchievementsRead = "achievements.read",
    DownloadsWrite = "downloads.write",
}

impl Permission {
    /// Acts in your name or lets something out: worth a second look before turning the plugin on.
    pub fn sensitive(self) -> bool {
        matches!(self, Self::ChatRead | Self::ChatWrite | Self::StatusWrite | Self::Network | Self::DownloadsWrite)
    }
}

/// The page of a plugin.
#[derive(Debug, Clone, Deserialize)]
pub struct Page {
    pub title: String,
    /// The page works with a controller, so it is shown in Big Picture too.
    #[serde(default)]
    pub bigpicture: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Manifest {
    pub id: String,
    pub name: String,
    #[serde(default = "default_version")]
    pub version: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub description: String,
    /// The keys of the permissions, as written; `permissions` is made from them.
    #[serde(default, rename = "permissions")]
    keys: Vec<String>,
    #[serde(skip)]
    pub permissions: Vec<Permission>,
    #[serde(default = "default_main")]
    main: String,
    pub page: Option<Page>,
    /// Sites it may connect to with `network`: "api.example.com", "*.example.com".
    #[serde(default)]
    pub hosts: Vec<String>,
    /// Seconds between calls of `on_tick()`, at least 10.
    pub tick: Option<u64>,
}

fn default_version() -> String {
    "0.1.0".into()
}

fn default_main() -> String {
    "main.rhai".into()
}

impl Manifest {
    pub(crate) fn read(dir: &Path) -> Result<Self, String> {
        let text = read_text(&dir.join("plugin.toml"))?;
        let bad = |e: String| format!("plugin.toml: {e}");
        let mut m: Manifest = toml::from_str(&text).map_err(|e| bad(e.to_string()))?;
        if m.id.is_empty() || !m.id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
            return Err(bad("id must be letters, digits, '-' or '_'".into()));
        }
        m.permissions = m.keys.iter().map(|k| Permission::parse(k)).collect::<Result<_, _>>().map_err(bad)?;
        m.permissions.sort_unstable();
        m.permissions.dedup();
        for h in &mut m.hosts {
            *h = h.trim().to_ascii_lowercase();
        }
        m.hosts.retain(|h| !h.is_empty());
        m.tick = m.tick.map(|t| t.max(10));
        m.script_path(dir)?;
        Ok(m)
    }

    /// The script, inside the plugin's folder and nowhere else, whatever links lead there.
    fn script_path(&self, dir: &Path) -> Result<PathBuf, String> {
        let main = Path::new(&self.main);
        // ':' is another stream of a file on NTFS.
        if self.main.contains(':') || main.components().next().is_none() || !main.components().all(|c| matches!(c, Component::Normal(_))) {
            return Err("plugin.toml: main must be a file in the plugin's folder".into());
        }
        let real = |p: &Path| p.canonicalize().map_err(|e| format!("{}: {e}", p.display()));
        let (dir, file) = (real(dir)?, real(&dir.join(main))?);
        if file.starts_with(dir) && file.is_file() { Ok(file) } else { Err("plugin.toml: main must be a file in the plugin's folder".into()) }
    }

    /// The path is checked again: the folder may have changed since the plugin was found.
    pub(crate) fn read_script(&self, dir: &Path) -> Result<String, String> {
        read_text(&self.script_path(dir)?)
    }
}

fn read_text(path: &Path) -> Result<String, String> {
    let size = std::fs::metadata(path).map(|m| m.len());
    match size {
        Ok(n) if n > MAX_FILE => Err(format!("{}: too big", path.display())),
        _ => std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display())),
    }
}

/// All plugins in `dir` by name, then the folders that did not load and why.
pub fn discover(dir: &Path) -> (Vec<Plugin>, Vec<(PathBuf, String)>) {
    let mut found = Vec::new();
    let mut broken = Vec::new();
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let folder = e.path();
        if folder.join("plugin.toml").is_file() {
            match Plugin::load(&folder) {
                Ok(p) => found.push(p),
                Err(why) => broken.push((folder, why)),
            }
        }
    }
    // The approval belongs to the id: with two plugins of one id the user could not tell which gets it.
    let mut ids: HashMap<String, usize> = HashMap::new();
    for p in &found {
        *ids.entry(p.manifest.id.clone()).or_default() += 1;
    }
    let (mut good, twice): (Vec<_>, Vec<_>) = found.into_iter().partition(|p| ids[&p.manifest.id] == 1);
    broken.extend(twice.into_iter().map(|p| (p.dir, format!("another plugin has the same id '{}'", p.manifest.id))));
    good.sort_by_key(|p| p.manifest.name.to_lowercase());
    broken.sort_unstable();
    (good, broken)
}
