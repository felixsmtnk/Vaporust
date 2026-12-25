//! Settings kept between runs (eframe persistence: %APPDATA%\Vaporust\data\app.ron).
//! eframe remembers the window size and position by itself.

use serde::{Deserialize, Serialize};

/// Order of games in the library.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Default, Debug)]
pub enum Sort {
    /// Installed on top, then by name.
    #[default]
    Name,
    /// By playtime (more - higher).
    Playtime,
    /// Recently played on top.
    LastPlayed,
    /// By size on disk (larger - higher).
    Size,
    /// Newest first.
    Release,
    /// Best reviews first.
    Score,
    Metacritic,
    /// Most of the achievements unlocked first.
    Achievements,
    /// Friends in the game now, then those who played it lately.
    Friends,
    /// The latest purchase first.
    Added,
}

impl Sort {
    pub const ALL: [Sort; 10] =
        [Sort::Name, Sort::LastPlayed, Sort::Playtime, Sort::Friends, Sort::Achievements, Sort::Added, Sort::Release, Sort::Size, Sort::Score, Sort::Metacritic];

    pub fn label(self) -> &'static str {
        match self {
            Sort::Name => tr!("по имени", "by name"),
            Sort::Playtime => tr!("по времени в игре", "by playtime"),
            Sort::LastPlayed => tr!("недавно запущенные", "recently played"),
            Sort::Size => tr!("по размеру на диске", "by size on disk"),
            Sort::Release => tr!("по дате выхода", "by release date"),
            Sort::Score => tr!("по обзорам Steam", "by Steam review score"),
            Sort::Metacritic => tr!("по оценке Metacritic", "by Metacritic score"),
            Sort::Achievements => tr!("по достижениям", "by achievements"),
            Sort::Friends => tr!("играют друзья", "friends playing"),
            Sort::Added => tr!("по дате добавления", "by date added"),
        }
    }
}

/// Library view.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Default, Debug)]
pub enum View {
    /// Compact list (as in the first versions).
    #[default]
    List,
    /// Grid of covers.
    Grid,
}

/// Friends status (Steam EPersonaState).
#[allow(non_snake_case)]
pub fn PERSONAS() -> [(u32, &'static str); 4] {
    [(1, tr!("В сети", "Online")), (3, tr!("Отошел", "Away")), (7, tr!("Невидимка", "Invisible")), (0, tr!("Не в сети", "Offline"))]
}

pub fn persona_label(state: u32) -> &'static str {
    // "Busy" is no longer in the list of Steam, only a plugin can set it.
    PERSONAS().iter().find(|(s, _)| *s == state).map_or(if state == 2 { tr!("Занят", "Busy") } else { tr!("Невидимка", "Invisible") }, |(_, l)| l)
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct Settings {
    pub freeze_webhelper: bool,
    /// Freeze softly (low priority, efficiency mode) instead of suspending steamwebhelper.
    pub freeze_soft: bool,
    /// Experimental: once steamwebhelper is frozen in a game, close Vaporust and leave it frozen.
    pub freeze_exit: bool,
    /// Launch flags of the hidden Steam (local::DEFAULT_STEAM_ARGS by default).
    pub steam_args: String,
    pub only_installed: bool,
    pub show_friends: bool,
    /// Library folder for installing new games.
    pub library: Option<String>,
    pub sort: Sort,
    /// Friends status (1 online, 3 away, 2 busy, 7 invisible).
    pub persona: u32,
    /// The window close button minimizes to the tray instead of closing the program.
    pub close_to_tray: bool,
    /// Sound on a new message when the window is not active.
    pub notify_sound: bool,
    /// The set of notification sounds (popup::sound::names), 1 - "Spark".
    pub notify_voice: u8,
    /// Kinds without a sound (bits by popup kind: message, game, online, sale, download, Steam).
    pub notify_mute: u32,
    /// Notifications: the general checkbox and individual kinds.
    pub notify_on: bool,
    pub notify_msg: bool,
    /// "Do Not Disturb" of the friends list: no notifications of the chat.
    pub dnd: bool,
    pub notify_friend_game: bool,
    pub notify_friend_online: bool,
    pub notify_wishlist: bool,
    /// A paid game is given away; what was already reported: game -> end of the offer.
    pub notify_free: bool,
    pub notified_free: std::collections::BTreeMap<u32, u64>,
    /// Key that shows friends and chat over a game (0 - off, see overlay::KEYS).
    pub overlay_key: u8,
    pub notify_download: bool,
    /// New Steam notifications (gifts, items, trades, comments).
    pub notify_steam: bool,
    /// Wishlist discounts already reported: appid -> discount end (unix).
    pub notified_sales: std::collections::BTreeMap<u32, u64>,
    /// Own room effects (the last known list - so the panel opens right away).
    pub chat_effects: Vec<String>,
    /// Update games via the hidden Steam (by default - without Steam, with the Vaporust downloader).
    pub update_via_steam: bool,
    /// Vaporust put Steam into offline mode (loginusers.vdf) - clear it when Steam closes.
    pub steam_offline_set: bool,
    /// Install queue; kept between runs.
    pub downloads: Vec<QueueItem>,
    /// Old queue format (alpha.2 before the fix): only read and moved into `downloads`.
    #[serde(skip_serializing)]
    pub queue: Vec<(u32, String)>,
    /// The download that was running when Vaporust was closed (or crashed): on the next run
    /// it goes first in the queue.
    pub current_download: Option<QueueItem>,
    /// Interrupted downloads resume by themselves (otherwise they are queued paused).
    pub resume_downloads: bool,
    /// The whole queue is held by the "Pause queue" button.
    pub queue_paused: bool,
    /// Store price regions chosen by hand: SteamID64 -> country code. An account that is not here has the region of its wallet.
    pub store_countries: std::collections::HashMap<u64, String>,
    /// IsThereAnyDeal API key for price history (the user's own, free); empty - not set.
    pub itad_key: String,
    /// Store pages with adult content open without asking ("Do not ask again").
    pub mature_ok: bool,
    /// List or grid.
    pub view: View,
    /// Games Vaporust started downloading and has not finished: while the download is not running, their
    /// appmanifest is hidden from Steam, otherwise Steam would start downloading them itself.
    pub holding: Vec<u32>,
    /// Pinned game versions: appid -> real depot versions (depot -> manifest ID).
    /// In the appmanifest of such games Vaporust writes the latest versions so Steam does not update them.
    pub pinned: std::collections::BTreeMap<u32, std::collections::BTreeMap<u32, u64>>,
    /// Check for Vaporust updates on startup.
    pub check_updates: bool,
    /// Games launched without Steam (checkbox in "Properties").
    pub no_steam: std::collections::BTreeSet<u32>,
    /// Experimental: games started without Steam get Vaporust's own steamclient (steamdll.rs).
    pub own_steamclient: bool,
    /// Show family library games in "All games".
    pub show_family: bool,
    /// Download schedule: window hours [sched_from, sched_to).
    pub sched_from: u8,
    pub sched_to: u8,
    /// Download only during window hours.
    pub sched_only: bool,
    /// A separate speed limit during window hours (KB/s, 0 - unlimited).
    pub sched_limit_on: bool,
    pub sched_limit_kb: u64,
    /// Remembered launch tables for games without Steam (so they also start without internet).
    pub direct_specs: std::collections::BTreeMap<u32, crate::direct::LaunchSpec>,
    /// The launch option chosen for a game without Steam (its number in Steam's table; none - the main one).
    pub direct_choice: std::collections::BTreeMap<u32, String>,
    /// Game download speed limit, KB/s (0 - unlimited).
    pub download_limit_kb: u64,
    /// Proxy for requests (http://host:port or socks5://...), empty - no proxy.
    pub proxy: String,
    /// Commands before launch and after exit for each game (game properties -> "General").
    pub scripts: std::collections::BTreeMap<u32, crate::scripts::GameScripts>,
    /// Favorite friends (at the top of the list) and own notes about friends.
    /// The "What's new" shelf (news of own games) on the library home.
    pub whats_new: bool,
    /// Games whose news are not wanted on the home shelf.
    pub news_less: std::collections::BTreeSet<u32>,
    /// Cover size in the library grid: 0 small, 1 normal, 2 large.
    pub cover_size: u8,
    /// The list of games is split by collections, as in Steam.
    pub group_colls: bool,
    /// Friends list: one line per friend.
    pub friends_compact: bool,
    /// Room effects from friends start by themselves.
    pub room_effects: bool,
    /// Pictures in the chat are shown at once (false - after a click).
    pub chat_pictures: bool,
    /// Emoticons and stickers used last in the chat (chatwin::RECENT).
    pub chat_recent: Vec<String>,
    /// Library home shelves in their order (rows.rs SHELF_KINDS or "coll:<id>"), editable as in Steam.
    pub shelves: Vec<String>,
    /// Normal Windows window frame instead of our own.
    pub system_frame: bool,
    /// The GPU has already been checked for the window frame (Intel -> normal Windows frame).
    pub frame_checked: bool,
    /// Remember the main window size and position (and the size/position themselves).
    pub remember_window: bool,
    /// Quick sell: how much cheaper than the lowest listing (minimal currency units; 0 - by
    /// one currency price step).
    pub quick_undercut: i64,
    /// Accounts (SteamID) that answered "Not mine" to the old shared playtime history.
    pub legacy_declined: Vec<u64>,
    /// No-login mode: only installed games from Steam files and launching via Steam,
    /// no Steam password is entered in Vaporust and no Steam session is started.
    pub local_mode: bool,
    /// Experimental features (selling, trades, version rollback, public actions).
    pub experimental: bool,
    /// Interface language: "ru", "en" or "" (as in Windows).
    pub language: String,
    /// Light mode: less background work (see lite.rs).
    pub light_mode: bool,
    /// "Games only": the store, community, profile and friends are hidden; only the library and settings.
    pub games_only: bool,
    /// The friends list as a separate window (as in Steam) instead of the right side of the main window.
    pub friends_window: bool,
    /// In the separate friends window: the open chat beside the list, in one "Friends & Chat" window (as Steam).
    pub chat_docked: bool,
    /// Theme (theme::THEMES ids: steam, oled, classic) and accent color (theme::ACCENTS ids).
    pub theme: String,
    pub accent: String,
    /// Look of the window and taskbar icon (icons::set_style ids).
    pub app_icon: u8,
    /// Smart collections (rules, picked every time), like Steam dynamic collections.
    pub smart: Vec<crate::smartcoll::Smart>,
    pub window: Option<crate::winpos::WinPos>,
    /// Performance: animations (stickers, GIFs, chat effects, loading icons).
    /// Trailers play in the program (trailer.rs), otherwise in the browser; and their volume.
    pub trailer_in_app: bool,
    /// Turned-on plugins: id -> the permission keys approved when turning it on.
    pub plugins_on: std::collections::HashMap<String, Vec<String>>,
    pub trailer_volume: f32,
    /// "Autoplay videos" on store pages, and whether the sound is off.
    pub trailer_autoplay: bool,
    pub trailer_muted: bool,
    pub animations: bool,
    /// Performance: videos behind profiles and mini profiles.
    pub profile_videos: bool,
    /// Game covers and backgrounds in the library.
    pub covers: bool,
    /// Memory saving: smaller images, smaller image cache.
    pub economy: bool,
    /// Give memory back to the system when the window is in the tray or a game is running.
    pub trim_memory: bool,
    pub fav_friends: std::collections::BTreeSet<u64>,
    pub friend_notes: std::collections::BTreeMap<u64, String>,
    /// Own notes on games (appid -> text).
    pub game_notes: std::collections::BTreeMap<u32, String>,
    /// Own artwork for games: appid -> [cover, background, logo, icon] files (None - Steam's own).
    pub custom_art: std::collections::BTreeMap<u32, [Option<String>; 4]>,
    /// Startup section: 0 - Library, 1 - Store, 2 - Big Picture.
    pub start_view: u8,
    /// Collapsed friend groups: 0 in game, 1 online, 2 offline.
    pub friend_groups_closed: std::collections::BTreeSet<u8>,
    /// Wishlisted games that are not released yet (to report when they come out).
    pub wish_upcoming: std::collections::BTreeSet<u32>,
    /// Interface scale (1.0 - 100%).
    pub ui_scale: f32,
    /// The first-run wizard is completed (or skipped).
    pub wizard_done: bool,
    /// Download region (Steam server cell id), 0 - automatic.
    pub download_cell: u32,
    /// Download even while Steam is open (into a temporary folder Steam does not see).
    pub download_with_steam: bool,
    /// New non-Steam games - right away into the real Steam too; they wait for Steam to close.
    pub custom_to_steam: bool,
    pub pending_shortcuts: Vec<u32>,
    /// Games downloading into the temporary folder: appid -> real library.
    pub staged: std::collections::BTreeMap<u32, String>,
    /// The language chosen in the "Install game" window: appid -> Steam language name (kept for resumes).
    pub install_lang: std::collections::BTreeMap<u32, String>,
    /// The library chosen in that window: appid -> its folder (kept while the game waits in the queue).
    pub install_to: std::collections::BTreeMap<u32, String>,
    /// Shortcuts to make when the game is installed (gamemisc::DESKTOP_LINK, MENU_LINK).
    pub install_links: std::collections::BTreeMap<u32, u8>,
    /// Library folders made while Steam was open: added to its list when it has closed.
    pub pending_libraries: Vec<String>,
    /// Agreements accepted here and not yet written into Steam's settings: the account, the game, the id
    /// and the version of the agreement.
    pub eulas_accepted: Vec<(u64, u32, String, u64)>,
    /// Closed betas opened with a code: the account, the game, the branch and its key.
    pub opened_betas: Vec<(u64, u32, steam::steam_client::OpenedBeta)>,
    /// "Game Servers": favorites and the servers joined last.
    pub fav_servers: Vec<crate::servers::Server>,
    pub server_history: Vec<crate::servers::Server>,
    /// Non-Steam games added with the "Add a game" button.
    pub custom_games: Vec<crate::custom::CustomGame>,
}

/// A game in the install queue.
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct QueueItem {
    pub appid: u32,
    pub name: String,
    /// Paused: the queue skips it until ▶ is pressed.
    #[serde(default)]
    pub paused: bool,
    /// How much was downloaded when it stopped, and the whole size (0 - never started).
    #[serde(default)]
    pub done: u64,
    #[serde(default)]
    pub total: u64,
}

impl QueueItem {
    pub fn new(appid: u32, name: String, paused: bool) -> Self {
        QueueItem { appid, name, paused, done: 0, total: 0 }
    }
}

impl Settings {
    /// Migrate the old-format queue.
    pub fn migrate(&mut self) {
        // "Do not disturb" was one of the statuses, now it is a switch of its own, as in Steam.
        if self.persona == 2 {
            (self.persona, self.dnd) = (1, true);
        }
        // The previous run closed mid-download - resume it first.
        if let Some(mut c) = self.current_download.take() {
            if !self.downloads.iter().any(|q| q.appid == c.appid) {
                c.paused = !self.resume_downloads;
                self.downloads.insert(0, c);
            }
        }
        for (appid, name) in std::mem::take(&mut self.queue) {
            if !self.downloads.iter().any(|q| q.appid == appid) {
                self.downloads.push(QueueItem::new(appid, name, false));
            }
        }
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            freeze_webhelper: true,
            fav_servers: Vec::new(),
            server_history: Vec::new(),
            freeze_soft: false,
            freeze_exit: false,
            steam_args: crate::local::DEFAULT_STEAM_ARGS.to_string(),
            only_installed: false,
            show_friends: true,
            library: None,
            sort: Sort::Name,
            persona: 7,
            close_to_tray: true,
            notify_sound: true,
            notify_voice: 1,
            notify_mute: 0,
            notify_on: true,
            notify_msg: true,
            dnd: false,
            notify_friend_game: true,
            notify_friend_online: false,
            notify_wishlist: true,
            notify_free: true,
            notified_free: Default::default(),
            overlay_key: 0,
            notify_download: true,
            notify_steam: true,
            notified_sales: Default::default(),
            chat_effects: Vec::new(),
            update_via_steam: false,
            steam_offline_set: false,
            downloads: Vec::new(),
            queue: Vec::new(),
            queue_paused: false,
            current_download: None,
            resume_downloads: true,
            store_countries: Default::default(),
            itad_key: String::new(),
            mature_ok: false,
            view: View::Grid,
            holding: Vec::new(),
            pinned: Default::default(),
            check_updates: true,
            no_steam: Default::default(),
            own_steamclient: false,
            show_family: true,
            sched_from: 1,
            sched_to: 7,
            sched_only: false,
            sched_limit_on: false,
            sched_limit_kb: 0,
            direct_specs: Default::default(),
            direct_choice: Default::default(),
            download_limit_kb: 0,
            proxy: String::new(),
            scripts: Default::default(),
            whats_new: true,
            news_less: Default::default(),
            cover_size: 1,
            group_colls: true,
            friends_compact: false,
            room_effects: true,
            chat_pictures: true,
            chat_recent: Vec::new(),
            shelves: vec!["recent".into(), "next".into()],
            system_frame: false,
            frame_checked: false,
            remember_window: true,
            quick_undercut: 0,
            legacy_declined: Vec::new(),
            local_mode: false,
            experimental: false,
            light_mode: false,
            games_only: false,
            friends_window: false,
            chat_docked: false,
            theme: String::new(),
            accent: String::new(),
            app_icon: 0,
            smart: Vec::new(),
            language: String::new(),
            window: None,
            trailer_in_app: true,
            plugins_on: Default::default(),
            trailer_volume: 0.7,
            trailer_autoplay: true,
            trailer_muted: true,
            animations: true,
            profile_videos: true,
            covers: true,
            economy: false,
            trim_memory: true,
            fav_friends: Default::default(),
            friend_notes: Default::default(),
            game_notes: Default::default(),
            custom_art: Default::default(),
            start_view: 0,
            friend_groups_closed: Default::default(),
            wish_upcoming: Default::default(),
            ui_scale: 1.0,
            wizard_done: false,
            download_cell: 0,
            download_with_steam: true,
            custom_to_steam: true,
            pending_shortcuts: Vec::new(),
            staged: Default::default(),
            install_lang: Default::default(),
            install_to: Default::default(),
            install_links: Default::default(),
            pending_libraries: Vec::new(),
            eulas_accepted: Vec::new(),
            opened_betas: Vec::new(),
            custom_games: Vec::new(),
        }
    }
}

pub const KEY: &str = "vaporust_settings";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interrupted_download_resumes() {
        let mut s = Settings::default();
        s.downloads.push(QueueItem::new(2, "b".into(), false));
        s.current_download = Some(QueueItem::new(1, "a".into(), false));
        s.migrate();
        assert_eq!(s.downloads.iter().map(|q| q.appid).collect::<Vec<_>>(), vec![1, 2]);
        assert!(!s.downloads[0].paused && s.current_download.is_none());
        let mut s = Settings { resume_downloads: false, ..Default::default() };
        s.current_download = Some(QueueItem::new(1, "a".into(), false));
        s.migrate();
        assert!(s.downloads[0].paused, "unchecked - paused");
    }
}
