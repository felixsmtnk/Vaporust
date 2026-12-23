//! What stands between a script and the program: what the script may see, what it asked for, what
//! happened and what it saved.

use crate::api::{Map, Res, object, storage::Storage, timers::Timers};
use crate::{Achievement, DownloadInfo, GameInfo, InventoryItem, Manifest, Permission, StoreApp, StoreHit};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

/// The host of one plugin, shared by the functions given to its script.
pub(crate) type Shared = Rc<RefCell<Host>>;

/// What a script may do in one hook, and what may wait for the program at once.
pub(crate) const MAX_ASKED: usize = 32;
/// Names or numbers in one request that collects them.
const MAX_BATCH: usize = 500;
const MAX_LOG_LINES: usize = 200;
const MAX_LOG_LINE: usize = 500;

/// Everything scripts may look at, by permission. Lists that change rarely are shared.
#[derive(Debug, Clone, Default)]
pub struct Snapshot {
    /// SteamID, name, status.
    pub me: Option<(u64, String, String)>,
    /// SteamID, name, status, game.
    pub friends: Vec<(u64, String, String, Option<String>)>,
    pub library: Arc<Vec<GameInfo>>,
    /// The running download, then the queue in order.
    pub downloads: Vec<DownloadInfo>,
    /// In your order: the game and when it was added (Unix seconds).
    pub wishlist: Vec<(u32, u64)>,
    pub app_names: Arc<HashMap<u32, String>>,
    /// Store pages loaded for plugins.
    pub store: Arc<HashMap<u32, Result<StoreApp, String>>>,
    /// Store searches loaded for plugins, by [`crate::api::store::search_key`].
    pub searches: Arc<HashMap<String, Result<Vec<StoreHit>, String>>>,
    /// Loaded inventories, by game and section.
    pub inventory: Arc<HashMap<(u32, u64), Vec<InventoryItem>>>,
    /// Market prices in cents of the wallet's currency, by game and market name.
    pub prices: Arc<HashMap<(u32, String), u64>>,
    /// "USD", "UAH"...
    pub currency: String,
    /// Unlocked and all achievements of a game.
    pub achievement_progress: Arc<HashMap<u32, (u32, u32)>>,
    pub achievements: Arc<HashMap<u32, Result<Vec<Achievement>, String>>>,
    /// The language of the program: "en", "ru"...
    pub language: String,
}

/// An online status a plugin can set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Online,
    Away,
    Busy,
    Invisible,
}

/// What a script asked for.
#[derive(Debug, Clone, PartialEq)]
pub enum Request {
    Notify(String),
    SetStatus(Status),
    SendMessage(u64, String),
    /// A web request; the answer goes to `Plugin::http_done`.
    Http { id: u64, method: String, url: url::Url, body: String, headers: Vec<(String, String)>, timeout: u64 },
    Launch(u32),
    /// A page of the program, and which game or person on it.
    Navigate(String, Option<String>),
    Copy(String),
    /// An inventory: the game and its section.
    LoadInventory(u32, u64),
    /// Market prices of a game's items, by market name.
    Prices(u32, Vec<String>),
    LoadAchievements(u32),
    LoadAchievementProgress(Vec<u32>),
    PauseDownload(u32),
    ResumeDownload(u32),
    /// Stop a download or take it out of the queue.
    CancelDownload(u32),
    /// Move a queued download to this place, 0 is next.
    MoveDownload(u32, usize),
    /// Start a queued download now; the running one waits.
    DownloadNow(u32),
    StoreDetails(u32),
    StoreSearch(String),
}

impl Request {
    /// Take in a request for the same thing, or for more of the same kind.
    fn absorb(&mut self, more: &Request) -> bool {
        fn join<T: Clone + PartialEq>(all: &mut Vec<T>, more: &[T]) -> bool {
            for x in more {
                if all.len() < MAX_BATCH && !all.contains(x) {
                    all.push(x.clone());
                }
            }
            true
        }
        match (&mut *self, more) {
            (Request::Prices(app, names), Request::Prices(other, more)) if app == other => join(names, more),
            (Request::LoadAchievementProgress(apps), Request::LoadAchievementProgress(more)) => join(apps, more),
            (a, b) => *a == *b,
        }
    }
}

/// Something that happened, for `on_event(name, data)`.
#[derive(Debug, Clone)]
pub enum HostEvent {
    LoggedIn,
    FriendOnline { steam_id: u64, name: String },
    FriendOffline { steam_id: u64, name: String },
    FriendGame { steam_id: u64, name: String, game: Option<String> },
    Message { steam_id: u64, name: String, text: String },
    GameStarted { app_id: u32 },
    GameStopped { app_id: u32 },
    GameInstalled { app_id: u32, name: String },
    GameUninstalled { app_id: u32, name: String },
    /// A download left the queue.
    DownloadStarted { app_id: u32 },
    DownloadPaused { app_id: u32 },
    DownloadResumed { app_id: u32 },
    DownloadFinished { app_id: u32, ok: bool, error: Option<String> },
    AchievementUnlocked { app_id: u32, name: String, description: String, unlock_time: u64 },
    WishlistChanged { added: Vec<u32>, removed: Vec<u32> },
    /// A store page a script asked for is there.
    AppDetailsLoaded { app_id: u32 },
    StoreSearchLoaded { term: String },
}

impl HostEvent {
    /// The name, the permission it needs and the data.
    pub(crate) fn describe(&self) -> (&'static str, Option<Permission>, Map) {
        use Permission::*;
        match self {
            Self::LoggedIn => ("logged_in", None, Map::new()),
            Self::GameStarted { app_id } => ("game_started", None, object! {"app_id": app_id}),
            Self::GameStopped { app_id } => ("game_stopped", None, object! {"app_id": app_id}),
            // A SteamID is text: such numbers do not fit everywhere.
            Self::FriendOnline { steam_id, name } => ("friend_online", Some(FriendsRead), object! {"steam_id": steam_id.to_string(), "name": name}),
            Self::FriendOffline { steam_id, name } => ("friend_offline", Some(FriendsRead), object! {"steam_id": steam_id.to_string(), "name": name}),
            Self::FriendGame { steam_id, name, game } => ("friend_game", Some(FriendsRead), object! {"steam_id": steam_id.to_string(), "name": name, "game": game}),
            Self::Message { steam_id, name, text } => ("message", Some(ChatRead), object! {"steam_id": steam_id.to_string(), "name": name, "text": text}),
            Self::GameInstalled { app_id, name } => ("game_installed", Some(LibraryRead), object! {"app_id": app_id, "name": name}),
            Self::GameUninstalled { app_id, name } => ("game_uninstalled", Some(LibraryRead), object! {"app_id": app_id, "name": name}),
            Self::DownloadStarted { app_id } => ("download_started", Some(DownloadsRead), object! {"app_id": app_id}),
            Self::DownloadPaused { app_id } => ("download_paused", Some(DownloadsRead), object! {"app_id": app_id}),
            Self::DownloadResumed { app_id } => ("download_resumed", Some(DownloadsRead), object! {"app_id": app_id}),
            Self::DownloadFinished { app_id, ok, error } => ("download_finished", Some(DownloadsRead), object! {"app_id": app_id, "ok": *ok, "error": error}),
            Self::AchievementUnlocked { app_id, name, description, unlock_time } => {
                ("achievement_unlocked", Some(AchievementsRead), object! {"app_id": app_id, "name": name, "description": description, "unlock_time": *unlock_time})
            }
            Self::WishlistChanged { added, removed } => ("wishlist_changed", Some(StoreRead), object! {"added": added, "removed": removed}),
            Self::AppDetailsLoaded { app_id } => ("app_details_loaded", Some(StoreRead), object! {"app_id": app_id}),
            Self::StoreSearchLoaded { term } => ("store_search_loaded", Some(StoreRead), object! {"term": term}),
        }
    }
}

/// Where a plugin's page is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum View {
    #[default]
    Window,
    BigPicture,
}

#[derive(Default)]
pub(crate) struct Host {
    /// The permissions, while the script runs.
    granted: Vec<Permission>,
    pub snapshot: Rc<Snapshot>,
    pub asked: Vec<Request>,
    /// Actions of the hook running now.
    actions: usize,
    pub storage: Storage,
    pub timers: Timers,
    pub logs: VecDeque<String>,
    /// About the plugin, for `plugin_info()`.
    pub info: Map,
    pub view: View,
    /// Sites it may connect to.
    pub sites: Vec<String>,
    pub last_request: u64,
    /// Web requests of the last minute.
    pub request_times: VecDeque<Instant>,
    /// Web requests waiting for an answer.
    pub in_flight: HashSet<u64>,
    /// Store lookups of the last minute, and whether the log says there were too many.
    pub lookups: HashMap<String, Instant>,
    pub lookups_logged: bool,
}

impl Host {
    /// The script starts.
    pub fn open(&mut self, m: &Manifest, saved: BTreeMap<String, String>) {
        self.granted = m.permissions.clone();
        self.sites = m.hosts.clone();
        self.view = View::Window;
        self.asked.clear();
        self.begin_hook();
        self.storage = Storage::new(saved);
        self.info = object! {
            "id": &m.id,
            "name": &m.name,
            "version": &m.version,
            "author": &m.author,
            "permissions": m.permissions.iter().map(|p| p.key()).collect::<Vec<_>>(),
            "hosts": &m.hosts,
            "bigpicture": m.page.as_ref().is_some_and(|p| p.bigpicture),
        };
    }

    /// The script ended. What it saved and asked for last stays until it is taken.
    pub fn shut(&mut self) {
        self.granted.clear();
        self.timers = Timers::default();
        self.in_flight.clear();
    }

    pub fn begin_hook(&mut self) {
        self.actions = 0;
    }

    pub fn need(&self, p: Permission) -> Res<()> {
        if self.granted.contains(&p) { Ok(()) } else { Err(format!("permission denied: this plugin didn't request '{}'", p.key()).into()) }
    }

    /// Ask the program to do something.
    pub fn act(&mut self, r: Request) -> Res<()> {
        if self.actions >= MAX_ASKED || self.asked.len() >= MAX_ASKED {
            return Err(format!("rate limit exceeded: max {MAX_ASKED} actions per hook").into());
        }
        self.actions += 1;
        self.asked.push(r);
        Ok(())
    }

    /// Ask the program to load something. The same is not asked twice; with too much waiting it is not
    /// asked at all, and the script asks again the next time it looks. Tells whether it was asked.
    pub fn load(&mut self, r: Request) -> bool {
        if self.asked.iter_mut().any(|q| q.absorb(&r)) {
            return true;
        }
        let room = self.asked.len() < MAX_ASKED;
        if room {
            self.asked.push(r);
        }
        room
    }

    pub fn log(&mut self, line: &str) {
        self.logs.push_back(line.chars().take(MAX_LOG_LINE).collect());
        if self.logs.len() > MAX_LOG_LINES {
            self.logs.pop_front();
        }
    }
}
