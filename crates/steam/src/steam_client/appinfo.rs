//! What Steam's servers know about a game: its name, folder, depots, versions, DLCs and ways to start.

use super::rpc::Numbered;
use super::*;
use crate::core::kv::parse;
use crate::core::error::{ErrorKind, TypedError};
use crate::core::paths::is_safe_dir_name;
use super::cloud_paths::{CloudRules, MovedRoot, SaveRule};
use steam_vdf_parser::{Obj, Value, Vdf};
use steam_vent_proto::steammessages_clientserver_appinfo::{
    CMsgClientPICSAccessTokenRequest, CMsgClientPICSAccessTokenResponse, CMsgClientPICSProductInfoRequest,
    CMsgClientPICSProductInfoResponse, cmsg_client_picsproduct_info_request as asked,
    cmsg_client_picsproduct_info_response as answered,
};
use steam_vent_proto::steammessages_storebrowse_steamclient::{CStoreBrowse_GetItems_Request, StoreBrowseContext, StoreItemID};
use steam_vent_proto_common::JobMultiple;
use tokio_stream::StreamExt;

/// The information about one app.
pub struct AppInfo {
    app_id: u32,
    vdf: Vdf<'static>,
    /// The closed branches this account opened with a code: each is a section "depots" of its own.
    opened: Vec<Vdf<'static>>,
}

/// A version of a game that can be chosen.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Branch {
    pub name: String,
    pub description: String,
    /// Opens only with a password.
    pub private: bool,
}

/// One way to start a game.
#[derive(Debug, Clone, Default)]
pub struct LaunchOptionInfo {
    /// "0" is the usual one.
    pub id: String,
    pub description: String,
    pub executable: String,
    pub arguments: String,
    pub working_dir: String,
    /// Empty - any.
    pub oslist: String,
    /// "32", "64" or empty.
    pub osarch: String,
    /// "default", "option1", "vr"...
    pub launch_type: String,
}

/// A number, which Steam sends as one or as a text.
fn number(value: &Value) -> Option<u64> {
    match value.as_str() {
        Some(text) => text.trim().parse().ok(),
        None => value.as_u64().or_else(|| value.as_i32().and_then(|n| n.try_into().ok())),
    }
}

fn number_at(value: &Value, path: &[&str]) -> Option<u64> {
    number(value.get_path(path)?)
}

fn text_at(value: &Value, path: &[&str]) -> String {
    value.get_str(path).map(str::trim).unwrap_or_default().to_string()
}

fn children<'a>(value: &'a Value<'static>, path: &[&str]) -> impl Iterator<Item = (&'a str, &'a Value<'static>)> {
    value.get_obj(path).into_iter().flat_map(Obj::iter).map(|(key, value)| (&**key, value))
}

/// A licence agreement of a game. A new version has to be accepted again.
#[derive(Clone, Debug, PartialEq)]
pub struct Eula {
    pub id: String,
    pub name: String,
    pub url: String,
    pub version: u64,
}

impl AppInfo {
    pub(super) fn new(app_id: u32, buffer: &[u8]) -> Result<Self> {
        Ok(Self { app_id, vdf: parse(buffer)?, opened: Vec::new() })
    }

    /// Add a closed branch.
    pub(super) fn open(&mut self, section: Vdf<'static>) {
        self.opened.push(section);
    }

    /// The object with the sections. They lie at the root or one level down, under the number of the app.
    fn root(&self) -> &Value<'static> {
        let has_sections = |v: &Value| ["common", "extended", "config", "depots"].iter().any(|k| v.get(k).is_some());
        let root = self.vdf.value();
        if has_sections(root) {
            return root;
        }
        root.as_obj().and_then(|o| o.values().find(|v| has_sections(v))).unwrap_or(root)
    }

    pub fn name(&self) -> Option<String> {
        Some(text_at(self.root(), &["common", "name"])).filter(|n| !n.is_empty())
    }

    /// The Metacritic score, from 1 to 100.
    pub fn metacritic(&self) -> Option<u8> {
        text_at(self.root(), &["common", "metacritic_score"]).parse().ok().filter(|n| (1..=100).contains(n))
    }

    /// The folder in `steamapps\common`.
    pub(super) fn install_dir(&self) -> Option<String> {
        [["config", "installdir"], ["common", "installdir"]]
            .iter()
            .map(|path| text_at(self.root(), path))
            .find(|dir| is_safe_dir_name(dir))
    }

    /// The languages the game has, in Steam's words ("russian").
    pub fn languages(&self) -> Vec<String> {
        let list = |key| children(self.root(), &["common", key]).map(|(name, _)| name.to_string()).collect::<Vec<_>>();
        let mut names = list("supported_languages");
        if names.is_empty() {
            names = list("languages");
        }
        names.sort();
        names.dedup();
        names
    }

    /// The licence agreements to accept before an install.
    pub fn eulas(&self) -> Vec<Eula> {
        children(self.root(), &["common", "eulas"])
            .map(|(_, e)| Eula { id: text_at(e, &["id"]), name: text_at(e, &["name"]), url: text_at(e, &["url"]), version: number_at(e, &["version"]).unwrap_or(0) })
            .filter(|e| !e.id.is_empty() && !e.url.is_empty())
            .collect()
    }

    pub fn branches(&self) -> Vec<Branch> {
        let opened = self.opened.iter().flat_map(|v| children(v.value(), &["branches"]));
        let mut out: Vec<Branch> = opened
            .chain(children(self.root(), &["depots", "branches"]))
            .map(|(name, b)| Branch {
                name: name.to_string(),
                description: text_at(b, &["description"]),
                private: number_at(b, &["pwdrequired"]).is_some_and(|n| n != 0),
            })
            .collect();
        out.sort_by(|a, b| a.name.cmp(&b.name));
        out.dedup_by(|a, b| a.name == b.name);
        out
    }

    /// The number of the current build of a branch; of the public one if there is no such branch.
    pub fn build_id(&self, branch: &str) -> Option<String> {
        let of = |name: &str| {
            let own = self.opened.iter().find_map(|v| number_at(v.value(), &["branches", name, "buildid"]));
            own.or_else(|| number_at(self.root(), &["depots", "branches", name, "buildid"]))
        };
        of(branch).or_else(|| of("public")).map(|id| id.to_string())
    }

    /// The DLCs of the game.
    pub fn dlc_ids(&self) -> Vec<u32> {
        let mut ids = appmanifest::ids(&text_at(self.root(), &["extended", "listofdlc"]));
        let mut seen = HashSet::new();
        ids.retain(|&id| seen.insert(id));
        ids
    }

    pub(super) fn is_dlc(&self) -> bool {
        text_at(self.root(), &["common", "type"]).eq_ignore_ascii_case("dlc")
    }

    /// The game a DLC belongs to, if it is written here.
    fn dlc_parent(&self) -> Option<u32> {
        let id = |path: &[&str]| number_at(self.root(), path).and_then(|n| u32::try_from(n).ok());
        id(&["extended", "dependantonapp"])
            .or_else(|| id(&["common", "parent"]))
            .filter(|&base| base != 0 && base != self.app_id)
    }

    /// The depots, in Steam's order.
    pub fn depots(&self) -> Vec<Depot> {
        let read = |v| children(v, &["depots"]).filter_map(|(key, row)| Some(Depot::read(key.parse().ok()?, row)));
        let mut out: Vec<Depot> = read(self.root()).collect();
        // A closed branch tells its versions apart from the rest.
        for (key, row) in self.opened.iter().filter_map(|v| v.value().as_obj()).flat_map(Obj::iter) {
            let Ok(id) = key.parse() else { continue };
            let more = Depot::read(id, row);
            match out.iter_mut().find(|d| d.id == id) {
                Some(known) => known.versions.extend(more.versions),
                None => out.push(more),
            }
        }
        out
    }

    pub fn launch_options(&self) -> Vec<LaunchOptionInfo> {
        let mut out: Vec<LaunchOptionInfo> = children(self.root(), &["config", "launch"])
            .map(|(id, o)| LaunchOptionInfo {
                id: id.to_string(),
                description: text_at(o, &["description"]),
                executable: text_at(o, &["executable"]),
                arguments: text_at(o, &["arguments"]),
                working_dir: text_at(o, &["workingdir"]),
                oslist: text_at(o, &["config", "oslist"]),
                osarch: text_at(o, &["config", "osarch"]),
                launch_type: text_at(o, &["type"]),
            })
            .collect();
        out.sort_by_key(|o| o.id.parse().unwrap_or(u32::MAX));
        out
    }

    /// Which files of the game go to the cloud, and from where.
    pub fn cloud_rules(&self) -> CloudRules {
        let flag = |v: &Value, key| number_at(v, &[key]).is_some_and(|n| n != 0);
        let savefiles = children(self.root(), &["ufs", "savefiles"]).map(|(_, s)| SaveRule {
            root: text_at(s, &["root"]),
            path: text_at(s, &["path"]),
            pattern: Some(text_at(s, &["pattern"])).filter(|p| !p.is_empty()).unwrap_or_else(|| "*".into()),
            recursive: flag(s, "recursive"),
        });
        let overrides = children(self.root(), &["ufs", "rootoverrides"]).map(|(_, o)| MovedRoot {
            root: text_at(o, &["root"]),
            os: text_at(o, &["os"]),
            os_compare: text_at(o, &["oscompare"]),
            use_instead: text_at(o, &["useinstead"]),
            add_path: text_at(o, &["addpath"]),
            path_transforms: children(o, &["pathtransforms"])
                .map(|(_, t)| (text_at(t, &["find"]), text_at(t, &["replace"])))
                .filter(|(find, _)| !find.is_empty())
                .collect(),
        });
        CloudRules {
            saves: savefiles.filter(|s| !s.root.is_empty()).collect(),
            moves: overrides.filter(|o| !o.root.is_empty()).collect(),
        }
    }
}

/// The current state of a depot in one branch.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(super) struct Version {
    pub manifest: u64,
    /// Bytes on the disk, if known.
    pub size: Option<u64>,
}

/// A depot: a set of files with a version of its own.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Depot {
    pub id: u32,
    pub name: String,
    /// "windows,linux"; empty - any.
    pub oslist: String,
    /// Empty - for every language.
    pub language: String,
    /// The DLC it belongs to, 0 - none. Sometimes the game itself is named here.
    pub dlc: u32,
    /// The app that owns it, if it is shared.
    pub from_app: Option<u32>,
    pub(super) osarch: String,
    pub(super) deck_only: bool,
    /// Installed apart from the game (runtime libraries).
    pub(super) apart: bool,
    pub(super) max_size: Option<u64>,
    pub(super) versions: HashMap<String, Version>,
}

impl Depot {
    fn read(id: u32, row: &Value<'static>) -> Self {
        let app = |key| number_at(row, &[key]).and_then(|n| u32::try_from(n).ok());
        let version = |v: &Value| match number(v) {
            // An older form: the number of the manifest alone.
            Some(manifest) => Some(Version { manifest, size: None }),
            None => Some(Version { manifest: number_at(v, &["gid"])?, size: number_at(v, &["size"]) }),
        };
        Self {
            id,
            name: text_at(row, &["name"]),
            oslist: text_at(row, &["config", "oslist"]).to_lowercase(),
            language: text_at(row, &["config", "language"]).to_lowercase(),
            dlc: app("dlcappid").unwrap_or(0),
            from_app: app("depotfromapp"),
            osarch: text_at(row, &["config", "osarch"]),
            deck_only: number_at(row, &["config", "steamdeck"]) == Some(1),
            apart: number_at(row, &["sharedinstall"]) == Some(1),
            max_size: number_at(row, &["maxsize"]),
            versions: children(row, &["manifests"]).filter_map(|(b, v)| Some((b.to_string(), version(v)?))).collect(),
        }
    }

    /// Take what is not said here from the same depot of the app that owns it.
    pub(super) fn inherit(&mut self, owner: &Depot) {
        for (mine, theirs) in [
            (&mut self.name, &owner.name),
            (&mut self.oslist, &owner.oslist),
            (&mut self.language, &owner.language),
            (&mut self.osarch, &owner.osarch),
        ] {
            if mine.is_empty() {
                mine.clone_from(theirs);
            }
        }
        if self.dlc == 0 {
            self.dlc = owner.dlc;
        }
        self.deck_only |= owner.deck_only;
        self.max_size = self.max_size.or(owner.max_size);
        if self.versions.is_empty() {
            self.versions.clone_from(&owner.versions);
        }
    }

    /// The current version in a branch; in the public one if the branch has none.
    pub fn manifest(&self, branch: &str) -> Option<u64> {
        self.version(branch).map(|v| v.manifest)
    }

    pub(super) fn version(&self, branch: &str) -> Option<Version> {
        self.versions.get(branch).or_else(|| self.versions.get("public")).copied()
    }

    /// Whether Windows can use it: said so, or no system is named.
    pub fn for_windows(&self) -> bool {
        self.oslist.contains("windows") || !["linux", "macos"].iter().any(|os| self.oslist.contains(os))
    }
}

/// One part of a reply that may come in several.
type ReplyPart = Numbered<CMsgClientPICSProductInfoResponse, 8904>;

impl JobMultiple for ReplyPart {
    fn completed(&self) -> bool {
        !self.0.response_pending()
    }
}

/// Ask for packages, each with its access token; `each` gets the number and the data.
pub(super) async fn packages(connection: &Connection, ids: &HashMap<u32, u64>, mut each: impl FnMut(u32, &[u8])) -> Result<()> {
    let mut request = CMsgClientPICSProductInfoRequest::new();
    request.packages = ids
        .iter()
        .map(|(&id, &token)| asked::PackageInfo { packageid: Some(id), access_token: Some(token), ..Default::default() })
        .collect();
    let mut parts = std::pin::pin!(connection.job_multi::<_, ReplyPart>(request));
    while let Some(part) = parts.next().await {
        for package in &part.context("Steam did not tell what the packages contain")?.0.packages {
            each(package.packageid(), package.buffer());
        }
    }
    Ok(())
}

async fn ask(connection: &Connection, apps: impl IntoIterator<Item = (u32, Option<u64>)>) -> Result<Vec<answered::AppInfo>> {
    let mut request = CMsgClientPICSProductInfoRequest::new();
    request.apps = apps
        .into_iter()
        .map(|(id, token)| asked::AppInfo { appid: Some(id), access_token: token, ..Default::default() })
        .collect();
    let mut out = Vec::new();
    let mut parts = std::pin::pin!(connection.job_multi::<_, ReplyPart>(request));
    while let Some(part) = parts.next().await {
        out.extend(part.context("Steam did not answer about the app")?.0.apps);
    }
    Ok(out)
}

/// Some apps tell everything only to those who own them.
pub(super) async fn access_token(connection: &Connection, app: u32) -> Result<u64> {
    let mut request = CMsgClientPICSAccessTokenRequest::new();
    request.appids.push(app);
    let reply: CMsgClientPICSAccessTokenResponse = connection.job(request).await.context("Steam gave no access to the app info")?;
    reply.app_access_tokens.iter().find(|t| t.appid() == app).map(|t| t.access_token()).ok_or_else(|| {
        TypedError::new(ErrorKind::AccessDenied, format!("Steam gives no access to app {app}: the account has no licence")).into()
    })
}

impl SteamClient {
    pub async fn app_info(&self, app: u32) -> Result<AppInfo> {
        let mut info = self.public_info(app).await?;
        for beta in super::private_beta::opened(app) {
            // The code may have been withdrawn: the other branches stay.
            match self.private_depots(app, &beta).await {
                Ok(section) => info.open(section),
                Err(e) => tracing::warn!("beta {} of app {app}: {e:#}", beta.branch),
            }
        }
        Ok(info)
    }

    async fn public_info(&self, app: u32) -> Result<AppInfo> {
        let connection = self.require_connection()?;
        let one = async |token| {
            let list = ask(connection, [(app, token)]).await?;
            list.into_iter().find(|a| a.appid() == app).with_context(|| format!("Steam knows nothing about app {app}"))
        };
        let reply = one(None).await?;
        let read = AppInfo::new(app, reply.buffer());
        // Without the token the answer may be empty, or lack the parts an installation needs.
        let whole = |info: &AppInfo| info.is_dlc() || info.root().get("config").is_some();
        if !reply.missing_token() && read.as_ref().is_ok_and(whole) {
            return read;
        }
        let full = async { AppInfo::new(app, one(Some(access_token(connection, app).await?)).await?.buffer()) };
        full.await.or_else(|e| read.map_err(|_| e))
    }

    /// About several apps at once. Those Steam says nothing about are left out.
    pub async fn app_infos(&self, apps: &[u32]) -> Result<HashMap<u32, AppInfo>> {
        let mut out = HashMap::new();
        for some in apps.chunks(50) {
            for reply in ask(self.require_connection()?, some.iter().map(|&id| (id, None))).await? {
                let app = reply.appid();
                let info = match AppInfo::new(app, reply.buffer()) {
                    Ok(info) if !reply.missing_token() && super::private_beta::opened(app).is_empty() => Ok(info),
                    _ => self.app_info(app).await,
                };
                match info {
                    Ok(info) => drop(out.insert(app, info)),
                    Err(e) => tracing::debug!("app {app}: {e:#}"),
                }
            }
        }
        Ok(out)
    }

    /// The game a DLC belongs to; None - `info` is no DLC.
    pub(super) async fn dlc_parent(&self, info: &AppInfo) -> Result<Option<u32>> {
        if !info.is_dlc() {
            return Ok(None);
        }
        if let Some(base) = info.dlc_parent() {
            return Ok(Some(base));
        }
        // Not written there: the store knows.
        let mut context = StoreBrowseContext::new();
        context.set_language("english".into());
        context.set_country_code("US".into());
        let mut id = StoreItemID::new();
        id.set_appid(info.app_id);
        let request = CStoreBrowse_GetItems_Request { context: protobuf::MessageField::some(context), ids: vec![id], ..Default::default() };
        let reply = self.require_connection()?.service_method(request).await?;
        let item = reply.store_items.iter().find(|i| i.appid() == info.app_id);
        item.and_then(|i| i.related_items.as_ref())
            .map(|r| r.parent_appid())
            .filter(|&base| base != 0 && base != info.app_id)
            .map(Some)
            .with_context(|| format!("Steam does not say which game DLC {} belongs to", info.app_id))
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    pub(crate) fn info(app_id: u32, text: &str) -> AppInfo {
        AppInfo::new(app_id, format!("\"appinfo\" {{ {text} }}").as_bytes()).unwrap()
    }

    #[test]
    fn sections_one_level_down() {
        let raw = r#""1794680" { "1794680" { "common" { "name" " Vampire Survivors " "type" "Game" } "extended" { "listofdlc" "5,6, 7,5" } } }"#;
        let info = AppInfo::new(1794680, raw.as_bytes()).unwrap();
        assert_eq!(info.name().as_deref(), Some("Vampire Survivors"));
        assert_eq!(info.dlc_ids(), [5, 6, 7]);
        assert!(!info.is_dlc());
        assert!(AppInfo::new(1, b"").is_err() && AppInfo::new(1, b"\"a\" {").is_err() && AppInfo::new(1, &[7; 300]).is_err());
    }

    #[test]
    fn branches_languages_and_builds() {
        let info = info(
            1,
            r#""common" { "languages" { "english" "1" "czech" "1" } }
            "depots" { "branches" { "public" { "buildid" "10" } "old" { "buildid" "9" "description" "Old" } "qa" { "pwdrequired" "1" } } }"#,
        );
        assert_eq!(info.languages(), ["czech", "english"]);
        assert_eq!((info.build_id("old").as_deref(), info.build_id("gone").as_deref()), (Some("9"), Some("10")));
        let branches: Vec<_> = info.branches().into_iter().map(|b| (b.name, b.description, b.private)).collect();
        let of = |name: &str, text: &str, private| (name.to_string(), text.to_string(), private);
        assert_eq!(branches, [of("old", "Old", false), of("public", "", false), of("qa", "", true)]);
    }

    #[test]
    fn a_folder_name_is_checked() {
        let dir = |text: &str| info(1, text).install_dir();
        assert_eq!(dir(r#""config" { "installdir" "Half-Life" }"#).as_deref(), Some("Half-Life"));
        assert_eq!(dir(r#""config" { "installdir" "..\\x" } "common" { "installdir" "Good" }"#).as_deref(), Some("Good"));
        assert_eq!(dir(r#""config" { "installdir" "C:" }"#), None);
    }

    #[test]
    fn the_game_of_a_dlc() {
        let parent = |text: &str| info(378649, text).dlc_parent();
        assert_eq!(parent(r#""common" { "parent" "1" } "extended" { "dependantonapp" "292030" }"#), Some(292030));
        assert_eq!(parent(r#""common" { "parent" " 292030 " }"#), Some(292030));
        for none in [r#""common" { "parent" "0" }"#, r#""common" { "parent" "378649" }"#, r#""common" { "type" "DLC" }"#] {
            assert_eq!(parent(none), None);
        }
    }

    #[test]
    fn depot_rows() {
        let info = info(
            1,
            r#""depots" { "baselanguages" "english"
            "5" { "name" "Voices" "config" { "oslist" "Windows,macos" "language" "German" "osarch" "64" } "dlcappid" "50" "maxsize" "9"
                  "manifests" { "public" { "gid" "77" "size" "100" } "old" "66" } }
            "6" { "depotfromapp" "228980" "sharedinstall" "1" }
            "7" { "config" { "oslist" "linux" } }
            "8" { "config" { "oslist" "steamos" } } }"#,
        );
        let depots = info.depots();
        assert_eq!(depots.iter().map(|d| d.id).collect::<Vec<_>>(), [5, 6, 7, 8]);
        let voices = &depots[0];
        assert_eq!((voices.name.as_str(), voices.language.as_str(), voices.dlc, voices.osarch.as_str()), ("Voices", "german", 50, "64"));
        assert_eq!(voices.version("public"), Some(Version { manifest: 77, size: Some(100) }));
        assert_eq!((voices.manifest("old"), voices.manifest("none")), (Some(66), Some(77)));
        assert_eq!((depots[1].from_app, depots[1].apart), (Some(228980), true));
        assert_eq!(depots.iter().map(Depot::for_windows).collect::<Vec<_>>(), [true, true, false, true]);
    }

    #[test]
    fn ways_to_start_in_order() {
        let info = info(1, r#""config" { "launch" { "10" { "executable" "c.exe" } "2" { "executable" "b.exe" "config" { "oslist" "windows" "osarch" "64" } } "0" { "executable" "a.exe" "type" "default" } } }"#);
        let list = info.launch_options();
        assert_eq!(list.iter().map(|o| o.executable.as_str()).collect::<Vec<_>>(), ["a.exe", "b.exe", "c.exe"]);
        assert_eq!((list[0].launch_type.as_str(), list[1].osarch.as_str()), ("default", "64"));
    }

    #[test]
    fn cloud_rules() {
        let info = info(
            1,
            r#""ufs" { "savefiles" { "0" { "root" "WinMyDocuments" "path" "Game" "recursive" "1" } "1" { "path" "no root" } }
            "rootoverrides" { "0" { "root" "WinMyDocuments" "os" "Linux" "useinstead" "LinuxHome" "pathtransforms" { "0" { "find" "Game" "replace" "g" } } } } }"#,
        );
        let rules = info.cloud_rules();
        assert_eq!(rules.saves.len(), 1);
        assert_eq!((rules.saves[0].pattern.as_str(), rules.saves[0].recursive), ("*", true));
        assert_eq!(rules.moves[0].path_transforms, [("Game".to_string(), "g".to_string())]);
    }
}
