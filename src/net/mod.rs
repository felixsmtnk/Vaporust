//! Working with the Steam network.
//! A separate thread with tokio: the UI sends commands, the thread updates the shared state.

use crate::util::Locked as _;
use steam::core::models::{OwnedGame, QrEvent, SessionState};
use steam::core::secret::Secret;
use steam::steam_client::{CloudRules, Depot, GameAchievement, InstallOptions, Job, OnConflict, Roster, SavePaths, SteamClient, SyncDirection, SyncReport};
use eframe::egui;
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex, RwLock,
    },
    thread,
    time::{Duration, Instant},
};
use tokio::sync::mpsc::{unbounded_channel, UnboundedSender};

mod chat;
mod files;
mod library;
#[cfg(test)]
pub(crate) mod livetests;
mod netactions;
pub(crate) use chat::*;
pub(crate) use files::*;
pub(crate) use library::*;
use netactions::*;

pub enum Cmd {
    Restore,
    Login {
        user: String,
        pass: String,
        code: Option<String>,
    },
    LoginQr,
    /// Stop waiting for the QR code ("Cancel" button).
    CancelQr,
    RefreshLibrary,
    Achievements(u32),
    /// A friend's achievements in a game (appid, SteamID64) - for comparison.
    FriendAchievements(u32, u64),
    /// Install a game into the given Steam library.
    Install {
        appid: u32,
        name: String,
        library: PathBuf,
        /// The game language chosen before the install (a Steam language name), None - the one Steam uses.
        language: Option<String>,
    },
    /// Languages a game offers for an install (and the default one) - for the "Install game" window.
    InstallPreview(u32),
    /// The text of a licence agreement (lang - as Steam names it).
    EulaText { url: String, lang: String },
    /// Load the conversation history with a friend.
    OpenChat(u64),
    /// Send a message to a friend.
    SendChat { to: u64, text: String },
    /// Tell the friend that we are typing.
    Typing(u64),
    /// Look up game names by appid (for games friends are playing).
    ResolveApps(Vec<u32>),
    /// Game DLC for its library page: which are owned, and their names.
    PageDlc(u32),
    /// Load own emoticons and stickers (for the picker panel).
    LoadEmoticons,
    /// Update a game without Steam. acf - its appmanifest.
    /// Change a game's language without Steam (lang - as in UserConfig: "russian"...).
    SetLanguage { appid: u32, name: String, acf: PathBuf, lang: String },
    /// beta - Some(branch) if this is a beta change: after the download mark it installed (MountedConfig).
    UpdateDirect { appid: u32, name: String, acf: PathBuf, beta: Option<String> },
    /// Own room effects (from the Steam inventory) - reread when the "Effects" tab is opened.
    LoadChatEffects,
    /// Own screenshots in the Steam cloud: game (0 - all), page (from 1).
    /// Screenshots in the Steam cloud: whose (0 - own), game (0 - all), page.
    CloudShots { appid: u32, page: u32 },
    /// Delete an own uploaded screenshot from Steam (experimental).
    DeleteShot { id: u64, appid: u32 },
    /// A new caption for an own uploaded screenshot.
    ShotCaption { id: u64, appid: u32, caption: String },
    SupportTickets,
    /// A request from a game using the own steamclient (steamdll.rs).
    DllCall(Box<crate::steamdll::Call>),
    /// That game closed: stop "playing".
    DllGameClosed(Vec<u32>),
    SupportMessages(String),
    /// A page of Steam Support by its address, or "search:words".
    SupportPage(String),
    /// What does this account play now (for invitations).
    OwnGame,
    /// Invite a friend into the game this account plays: friend, game, lobby, words for joining.
    InviteToGame(u64, u32, u64, String),
    /// Check a code of a closed beta: the game, the code.
    BetaCode(u32, String),
    /// Follow a live broadcast: the turn of its page, whose it is.
    BroadcastWatch(u64, u64),
    /// Write into the chat of a broadcast.
    BroadcastSay(String, String),
    /// Someone's games (public profile): appid, name, minutes played.
    UserGames(u64),
    /// Account info (country by IP, SteamID).
    AccountInfo,
    /// Steam notifications (the bell) and "mark all read".
    SteamNotifs,
    SteamNotifsRead,
    /// Item images from notifications: load inventories (inventory, context).
    NotifIcons(Vec<(u32, u32)>),
    /// Level, badges, cards; craft a badge from a set.
    Badges,
    /// Cards of a game in the badges of a person: whose, game, foil.
    GameCards(u64, u32, bool),
    /// "Rate up" for an event of the friends feed.
    EventVote(crate::comments::Key),
    CraftBadge { appid: u32, foil: bool },
    /// Steam Points: balance, catalog page, purchase.
    PointsBalance,
    PointsQuery { class: u32, search: String, cursor: Option<String>, games: Vec<u32> },
    /// The storefront of the points shop: a few items of every kind (and from these own games).
    PointsHome(Vec<u32>),
    PointsRedeem(crate::points::RewardItem),
    PointsOwned,
    /// Steam Family: members and games.
    Family,
    /// Friends' recent games.
    Activity(Vec<(u64, String)>),
    /// Own games over two weeks (for "Statistics").
    MyRecent,
    /// Whole profile (level, frame, games, groups, comments) and a comment on a profile.
    ProfileExtra(u64),
    /// Equipped items of these people (animated avatars, frames, mini profile backgrounds).
    Looks(Vec<u64>),
    /// The level and the favorite badge for the mini profile.
    MiniProfile(u64),
    /// Community group page by URL.
    GroupInfo(String),
    /// Join or leave a group.
    GroupMembership { url: String, info: Box<crate::grouppage::GroupInfo>, join: bool },
    /// A comment thread (profile, group, shared file): its page, a new comment, delete one.
    Thread { key: crate::comments::Key, start: u32 },
    ThreadPost { key: crate::comments::Key, text: String },
    ThreadDelete { key: crate::comments::Key, gid: String },
    /// A page of a group: topics (false) or members (true), from 1.
    GroupList { url: String, page: u32, members: bool },
    /// Events of a group or a page of its tools (`clan` - its short number).
    GroupData { url: String, clan: u32, what: crate::groupadmin::What },
    /// An action in a group: an announcement, an event, members, invitations.
    GroupDo { url: String, id64: u64, act: Box<crate::groupadmin::Do> },
    ShotVote { id: u64, up: bool },
    /// Game community: discussion topics (page), topic, reply, guides.
    /// A page of a forum or of a search in it.
    Forum(crate::forum::Key),
    /// The home of the discussions.
    Forums,
    CommTopic { url: String, page: u32 },
    /// `delete`: `text` is the number of the own reply to delete. `news`: the comments of a news item.
    CommReply { topic: Box<crate::community::TopicView>, post: crate::community::Post, news: bool },
    /// Follow the replies of a topic, or stop.
    CommSubscribe(Box<crate::community::TopicView>, bool),
    /// The comments of a news item, a page of them.
    NewsTalk { url: String, page: u32 },
    /// More news of one game (the reader goes from one to the next).
    NewsOf { appid: u32, name: String },
    /// Own vote on a news item: ask for it, or put it.
    NewsVote { gid: u64, clan: u32, up: Option<bool> },
    CommGuides { appid: u32, query: crate::guides::Query },
    /// A page of a person (person.rs): badges, reviews, friends...
    Person { id: u64, tab: crate::person::Tab, page: u32, opt: crate::person::Opt },
    PersonItems { id: u64, app: u32, contexts: Vec<u32> },
    /// The community feed (hub.rs): its beginning or the next part.
    Hub { key: crate::hub::Key, more: bool },
    /// Popular hubs; hubs by a part of the name.
    HubPopular,
    HubFind(String),
    /// Open a guide in the program.
    CommGuide(u64),
    /// Back to the list (handled by the window itself).
    CommGuideClose,
    /// Find out what a "sharedfiles" address is and open its page (answer: UiReq::Shared).
    OpenShared(u64),
    /// Show one review with its comments (its address).
    ReviewPage(String),
    /// A status for the friends' feeds: the text, the game (0 - none).
    PostStatus(String, u32),
    /// Settings that Steam keeps for the account.
    Prefs(crate::steamprefs::PrefCmd),
    /// Groups by a part of the name: the text, the page.
    GroupSearch(String, u32),
    /// Open a page of a person known by the short name of the address.
    OpenVanity(String, Option<crate::person::Tab>),
    /// Group chats: list, channel messages, sending.
    /// Friends activity feed: from what time (0 - from scratch).
    Feed { start: u64 },
    /// Account licenses (purchase dates) - for the refund hint.
    Licenses,
    /// Wallet and purchase history (view only).
    WalletHistory,
    /// Own profile: load data for editing, save, privacy, avatar; friend nickname.
    ProfileEditLoad,
    ProfileEditSave(crate::profileedit::ProfileEdit),
    PrivacySave(crate::profileedit::Privacy),
    AvatarUpload(std::path::PathBuf),
    SetNickname(u64, String),
    /// Reaction to a chat message (add/remove).
    ChatReaction { friend: u64, time: u32, ordinal: u32, kind: i32, name: String, add: bool },
    /// Create a group chat with friends; invite a friend into the group.
    CreateChatGroup { name: String, invitees: Vec<u64> },

    /// Own game review: load, save.
    ReviewLoad(u32),
    ReviewSave { appid: u32, review: crate::actions::MyReview },
    /// New topic in the game's discussions.
    CreateTopic { forum: String, title: String, text: String },
    /// Points awards: list, give an award (target type, target, award).
    AwardConfig,
    Award { target_type: u32, target: String, reaction: u32 },
    /// New wishlist order: (appid, position).
    WishlistReorder(Vec<(u32, u32)>),
    /// Cart: load, add a game (package), remove a line.
    CartLoad,
    /// A package (or with `bundle` - a bundle) into the cart; `gift_to` - a gift for this friend.
    CartAdd { pkg: u32, gift_to: Option<u64>, bundle: bool },
    /// Several packages at once ("Add all DLC to Cart").
    CartAddAll(Vec<u32>),
    CartRemove(Vec<u64>),
    /// Who the game in this line is for.
    CartFor { line: u64, private: bool, gift: bool },
    /// Purchase options of a game (packages) - for "Add to cart".
    AppPackages(u32),
    /// Curators who reviewed the game.
    Curators(u32),
    /// Steam Family: members, restrictions of children, answers to requests.
    FamilyDo(crate::family::Do),
    /// Add a free game to the account: (game, name, install it right away).
    AddFree(u32, String, bool),
    /// The look of the own profile: what is owned and worn; a change.
    LookLoad,
    LookSet(Vec<crate::profilelook::Set>),
    /// Showcases of the own profile: load, save.
    ShowcasesLoad,
    ShowcasesSave(Box<crate::showcases::Form>),
    /// Workshop: game collections, collection contents, mod vote and favorite.
    /// Lists of the Workshop.
    Ws(crate::workshop::WsCmd),
    WsVote { id: u64, up: bool },
    WsFavorite { id: u64, appid: u32, add: bool },
    /// "Recent players" (who you played with).
    Coplay,
    /// Where the account is logged in.
    Sessions,
    /// Steam Guard, authenticator, phone, credential change dates.
    Security,
    /// Load an earlier part of the conversation with a friend.
    OlderChat(u64),
    ChatGroups,
    GroupMessages { group: u64, chat: u64 },
    GroupSend { group: u64, chat: u64, text: String },
    /// A group chat invite link; leaving a group (experimental).
    GroupInviteLink(u64),
    GroupLeave(u64),
    /// News feed of these games (appid, name).
    NewsFeed(Vec<(u32, String)>),
    /// Activate a Steam product key.
    ActivateKey(String),
    /// A code from a Steam gift card: the money goes to the wallet.
    RedeemWallet(String),
    /// Drop the connection and stay without it until "Go online".
    GoOffline,
    /// Copy the files of an installed game to a folder / put such a copy back into a library.
    CopyGame { appid: u32, name: String, library: PathBuf, dest: PathBuf },
    RestoreGame { copy: crate::gamecopy::Copy, library: PathBuf },
    /// Game servers by a filter of Valve's master server.
    Servers(String),
    /// Send an image from a file.
    SendImage { to: u64, path: PathBuf },
    /// Profiles, friend requests, game invite, Workshop.
    Social(crate::social::SocialCmd),
    /// Steam collections: load, add/remove a game, create.
    Coll(crate::colls::CollCmd),
    /// Steam store command (search, game page, wishlist...).
    Store(crate::store::StoreCmd),
    Inv(crate::invent::InvCmd),
    /// Market and trades (selling, removing a listing, cancelling an order, trades).
    Market(crate::trade::MarketCmd),
    /// Friends status (EPersonaState: 1 online, 2 busy, 3 away, 7 invisible).
    SetPersona(u32),
    /// Check which installed games (appid, folder) need an update.
    /// By their appmanifests.
    CheckUpdates(Vec<PathBuf>),
    /// Load data for the "Properties" window.
    LoadProps(u32),
    /// Enable/disable a DLC (base - the game, to reload the list).
    SetDlc { base: u32, acf: PathBuf, dlc: u32, enabled: bool },
    /// Verify the integrity of game files.
    Verify { appid: u32, name: String, acf: PathBuf },
    /// Move a game to another Steam library.
    Move { appid: u32, name: String, acf: PathBuf, dest: PathBuf },
    /// Uninstall a game from disk.
    Uninstall { game: crate::local::Game },
    /// Remove a game from a folder shared with other games (others): only its own files.
    UninstallShared { appid: u32, name: String, dir: PathBuf, others: Vec<u32> },
    /// Pinned version: write the branch's latest depot versions into appmanifest so that
    /// the real Steam considers the game up to date. launch - launch the game afterwards.
    PinRefresh { appid: u32, path: PathBuf, branch: String, launch: bool },
    /// Rollback: download the given (old) depot versions (depot -> manifest ID).
    Downgrade { appid: u32, name: String, library: PathBuf, overrides: HashMap<u32, u64> },
    /// Manual sync of cloud saves. remote - userdata/<account>/<appid>/remote,
    /// dir - the game folder; direction: 0 download, 1 upload, 2 both ways; take: on
    /// conflict take the cloud (Some(true)) or the local (Some(false)) copy, None - only show.
    CloudSync { appid: u32, remote: PathBuf, dir: PathBuf, direction: u8, take: Option<bool> },
    /// Game launch table for launching without Steam.
    DirectSpec(u32),
    /// How many achievements of these games are unlocked (statistics, plugins).
    AchProgress(Vec<u32>),
    LibraryDates,
    Metacritic(Vec<u32>),
    /// The same table only for the choice in "Properties".
    LaunchChoices(u32),
    /// Settings of the Steam library: download speed limit (kbit/s, 0 - none) and proxy.
    NetConfig { limit_kbit: u64, proxy: Option<String>, region: u32 },
    /// Add an already downloaded game (files in library/steamapps/common/<folder>) and verify the files.
    Import { appid: u32, name: String, library: PathBuf },
    Logout,
}

/// Result of Cmd::PinRefresh for the main window.
#[derive(Clone)]
pub struct PinDone {
    pub appid: u32,
    pub launch: bool,
    pub result: Result<(), String>,
}

/// One message in a conversation.
#[derive(Clone, Default)]
pub struct ChatLine {
    pub from_self: bool,
    pub text: String,
    /// Unix time, seconds.
    pub time: u64,
    /// Message number within the second (for reactions and for telling messages apart).
    pub ordinal: u32,
    /// time and ordinal come from the Steam server, so (time, ordinal) identifies the message.
    /// false - a local fallback time; such a line is matched by text and time only.
    pub exact: bool,
    /// Reactions: (type 1 emoticon / 2 sticker, name, who reacted - account numbers).
    pub reactions: Vec<(i32, String, Vec<u32>)>,
}

/// Conversation with one friend.
#[derive(Clone, Default)]
pub struct Conversation {
    pub lines: Vec<ChatLine>,
    /// Unread incoming messages.
    pub unread: u32,
    pub history_loaded: bool,
    /// Load/send error, if any.
    pub error: Option<String>,
    /// When the friend last typed (for "typing...").
    pub typing_at: Option<Instant>,
    /// What is happening now (for example "Отправляю картинку...").
    pub status: Option<String>,
    /// Success message (for example "Приглашение отправлено").
    pub status_note: Option<String>,
    /// The oldest loaded message (time, ordinal) and whether there are older ones.
    pub oldest: Option<(u32, u32)>,
    pub more_history: bool,
    pub loading_older: bool,
    /// A message that was not sent: the chat window puts it back into the field.
    pub unsent: Option<String>,
}

/// "Properties" window data of one game; None - still loading.
#[derive(Clone, Default)]
pub struct PropsData {
    pub languages: Option<Result<Vec<String>, String>>,
    /// Public branches and those opened with a code: (name, developer description).
    pub branches: Option<Result<Vec<(String, Option<String>)>, String>>,
    /// What a code of a closed beta opened (nothing - the code is wrong).
    pub beta_code: Option<Result<Vec<steam::steam_client::OpenedBeta>, String>>,
    pub dlc: Option<Result<Vec<DlcRow>, String>>,
    pub cloud: Option<Result<Vec<CloudFile>, String>>,
    /// Cloud space of the game: files, bytes, most files, most bytes.
    pub cloud_quota: Option<(u32, u64, u32, u64)>,
    /// Where the game keeps what lies in the cloud.
    pub cloud_rules: Option<CloudRules>,
    pub depots: Option<Result<HashMap<u32, Depot>, String>>,
    /// Result of the last manual cloud sync; cloud_busy - a sync is running.
    pub cloud_sync: Option<Result<SyncReport, String>>,
    pub cloud_busy: bool,
    /// Error of the last action (for example a DLC toggle).
    pub error: Option<String>,
}

#[derive(Clone)]
pub struct DlcRow {
    pub app_id: u32,
    pub owned: bool,
    pub installed: bool,
    pub disabled: bool,
}

#[derive(Clone)]
pub struct CloudFile {
    pub name: String,
    pub size: u64,
    pub time: u64,
}

/// Install progress of one game.
#[derive(Clone)]
pub struct Install {
    pub appid: u32,
    pub name: String,
    pub stage: String,
    pub done: u64,
    pub total: u64,
    /// Speed, bytes/s (smoothed).
    pub speed: f64,
    /// None while running; Some(Ok) - done; Some(Err) - error or cancel.
    pub result: Option<Result<(), String>>,
    pub abort: Arc<AtomicBool>,
    /// What to show on success ("установлена.", "файлы в порядке."...).
    pub done_text: String,
    /// A game download (install or resume), not another file operation: the schedule,
    /// the queue and notifications rely on it. Not derived from the text - it is translated.
    pub download: bool,
}

impl Install {
    pub fn active(&self) -> bool {
        self.result.is_none()
    }
}

#[derive(Default, Clone)]
pub struct NetState {
    /// Logged-in account name; None if not logged in.
    pub account: Option<String>,
    /// Show the login form.
    pub need_login: bool,
    /// No connection to Steam (login saved): offline mode, library from the cache.
    pub offline: bool,
    /// Text of the error that turned on offline mode (for the hint).
    pub offline_reason: String,
    /// How the saved login is stored: Some(true) - encrypted with a Windows key, Some(false) -
    /// the key store is unavailable and the file stayed open, None - not checked yet.
    pub session_saved: Option<bool>,
    pub busy: bool,
    pub message: String,
    pub qr_url: Option<String>,
    pub qr_scanned: bool,
    /// Heavy fields are behind Arc: the UI copies NetState on every change, and copying such
    /// fields is just a reference count. They change via Arc::make_mut (copying only that field).
    pub owned: Arc<Vec<OwnedGame>>,
    /// Games of the Steam family group (others', not owned by this account).
    pub family: Arc<Vec<steam::steam_client::SharedApp>>,
    /// Owners of the shared games and who of the family plays what right now.
    pub family_owners: Arc<steam::steam_client::FamilyApps>,
    pub family_running: Arc<steam::steam_client::FamilyApps>,
    pub achievements: Arc<HashMap<u32, Result<Vec<GameAchievement>, String>>>,
    /// Friends' achievements: (appid, SteamID64).
    pub friend_achievements: Arc<HashMap<(u32, u64), Result<Vec<GameAchievement>, String>>>,
    /// Current or last install.
    pub install: Option<Install>,
    /// Grows when something changed on disk and the library needs a rescan.
    pub disk_changed: u64,
    /// Friends (updated by a background task).
    pub roster: Arc<RwLock<Roster>>,
    /// Conversations by friend SteamID64.
    pub chats: Arc<HashMap<u64, Conversation>>,
    /// Game names resolved by appid.
    pub app_names: Arc<HashMap<u32, String>>,
    /// Own emoticons and stickers; None - not loaded yet.
    pub emoticons: Option<(Vec<String>, Vec<String>)>,
    /// Own room effects (names for /roomeffect), from the Steam inventory.
    pub chat_effects: Option<Vec<String>>,
    /// Screenshots in the Steam cloud: (game filter, total, loaded pages); None - not loaded.
    pub cloud_shots: Option<Result<(u32, u32, Vec<steam::steam_client::CloudScreenshot>), String>>,
    pub cloud_shots_busy: bool,
    /// The last loaded page of cloud screenshots ("Show more" asks the next one; a page can hold fewer than 50).
    pub cloud_shots_page: u32,
    /// Languages offered for an install: appid -> (languages, default).
    pub install_langs: HashMap<u32, Result<(Vec<String>, String), String>>,
    /// Licence agreements of a game, and their texts by the address and the language.
    pub install_eulas: HashMap<u32, Result<Vec<steam::steam_client::Eula>, String>>,
    pub eula_texts: HashMap<(String, String), Result<crate::installask::EulaText, String>>,
    /// Bytes on the disk a new game needs (its usual language).
    pub install_sizes: HashMap<u32, u64>,
    /// The country Steam sees the connection from.
    pub ip_country: Option<String>,
    /// Key activation: in progress / result.
    pub key_busy: bool,
    /// Steam notifications.
    pub steam_notifs: Option<Result<crate::steamnotif::Notifs, String>>,
    /// Item images for notifications: item id -> image URL.
    pub notif_icons: HashMap<String, String>,
    pub badges: Option<Result<crate::badges::Badges, String>>,
    /// A free game was added: refresh the library and, if asked, download it.
    pub free_added: Option<(u32, String, bool)>,
    pub profile_look: Option<Result<crate::profilelook::Look, String>>,
    pub showcases: Option<Result<crate::showcases::Form, String>>,
    pub badges_msg: Option<String>,
    /// None inside - being loaded.
    pub game_cards: HashMap<(u64, u32, bool), Option<Result<crate::badges::GameCards, String>>>,
    pub points_balance: Option<u64>,
    pub points_page: Option<Result<crate::points::Page, String>>,
    pub points_busy: bool,
    /// Shelves of the points shop: (kind, how many in all, the first items).
    pub points_home: Vec<(u32, u64, Vec<crate::points::RewardItem>)>,
    pub points_msg: Option<String>,
    pub points_owned: Option<crate::points::Owned>,
    /// Chat effects bought in this session (the Steam inventory returns them with a delay).
    pub bought_effects: Vec<String>,
    pub family_group: Option<Result<Arc<crate::family::Family>, String>>,
    /// Family restrictions are on for this account: games go only through Steam, which counts the time.
    pub restricted: bool,
    pub activity: Option<Result<Vec<crate::activity::FriendRecent>, String>>,
    pub activity_busy: bool,
    pub my_recent: Option<Result<Vec<crate::activity::Recent>, String>>,
    pub profile_extra: HashMap<u64, Result<crate::profile_extra::ProfileExtra, String>>,
    pub groups_info: HashMap<String, Result<crate::grouppage::GroupInfo, String>>,
    pub group_msg: Option<String>,
    /// An announcement or an event Steam did not take: the group, the text.
    pub group_unsent: Option<(String, crate::groupadmin::Do)>,
    pub group_data: HashMap<(String, crate::groupadmin::What), Result<Arc<crate::groupadmin::Data>, String>>,
    /// Grows with every finished action in a group: its pages are read again.
    pub group_acts: u32,
    pub group_topics: Option<(String, u32, Result<Vec<crate::community::Topic>, String>)>,
    pub group_members: Option<(String, u32, Result<Vec<crate::grouppage::Member>, String>)>,
    pub threads: crate::comments::Threads,
    /// The result of the last action in a comment thread.
    pub thread_msg: Option<(crate::comments::Key, Result<String, String>)>,
    /// What became of the vote for a file.
    pub shot_msg: Option<(u64, String)>,
    pub forum: Option<(crate::forum::Key, Result<Arc<crate::forum::Forum>, String>)>,
    pub forum_asked: Option<crate::forum::Key>,
    pub forums: Option<Result<Arc<crate::forum::Home>, String>>,
    pub forums_busy: bool,
    pub comm_topic: Option<Result<crate::community::TopicView, String>>,
    pub comm_guides: Option<(u32, crate::guides::Query, Result<Arc<crate::guides::GuideList>, String>)>,
    /// Pages of people (None - being loaded) and items of their inventories by game.
    pub person: HashMap<(u64, crate::person::Tab, u32, crate::person::Opt), Option<Result<Arc<crate::person::Loaded>, String>>>,
    pub person_items: HashMap<(u64, u32), Option<crate::person::Items>>,
    pub hub: Arc<crate::hub::Feed>,
    pub hub_popular: Vec<crate::hub::Shortcut>,
    /// Found hubs and the text they were searched by.
    pub hub_found: Option<(String, Vec<crate::hub::Shortcut>)>,
    pub comm_msg: Option<String>,
    /// A post of a topic Steam did not take: the topic, the post with its text.
    pub comm_unsent: Option<(String, crate::community::Post)>,
    pub comm_guide: Option<Result<Arc<crate::guides::GuideView>, String>>,
    pub chat_groups: Option<Result<Vec<steam::steam_client::ChatGroup>, String>>,
    /// The last invite link made: (group, link).
    pub group_link: Option<(u64, Result<String, String>)>,
    pub group_messages: HashMap<(u64, u64), Result<Vec<steam::steam_client::GroupMessage>, String>>,
    pub group_error: Option<String>,
    pub feed: Option<Result<crate::feed::FeedPage, String>>,
    pub feed_busy: bool,
    pub licenses: Option<Vec<crate::refund::License>>,
    pub wallet_history: Option<Result<Vec<crate::wallet::WalletRow>, String>>,
    pub coplay: Option<Result<Vec<crate::coplay::CoplayGame>, String>>,
    pub profile_edit: Option<Result<crate::profileedit::ProfileEdit, String>>,
    pub profile_edit_msg: Option<String>,
    /// The last save was accepted by Steam.
    pub profile_edit_ok: bool,
    /// Own reviews per game (None inside - not written yet).
    pub my_reviews: HashMap<u32, Result<Option<crate::actions::MyReview>, String>>,
    /// Result of the last community/store action (review, topic, award, cart, order...).
    pub action_msg: Option<String>,
    pub award_config: Option<Result<Vec<(u32, u32)>, String>>,
    pub cart: Option<Result<crate::actions::Cart, String>>,
    /// The line just put into the cart: the "Added to your cart!" window is shown for it.
    pub cart_added: Option<u64>,
    pub review_page: crate::reviewpage::Open,
    /// How the last status was taken.
    pub status_posted: Option<Result<(), String>>,
    pub groups_found: crate::person::GroupsFound,
    pub app_packages: HashMap<u32, Result<Vec<(u32, String, String)>, String>>,
    pub ws: crate::workshop::Shared,
    pub sessions: Option<Result<Vec<crate::sessions::Session>, String>>,
    pub security: Option<Result<crate::sessions::Security, String>>,
    /// News feed of own games.
    pub news_feed: Option<Result<Vec<crate::newsfeed::FeedItem>, String>>,
    /// The comments of the open news item: its address and the page.
    pub news_talk: Option<(String, Result<Arc<crate::community::TopicView>, String>)>,
    pub news_msg: Option<String>,
    /// News of single games, and own votes by the event number (0 - none, 1 - up, 2 - down).
    pub news_of: HashMap<u32, Arc<Vec<crate::newsfeed::FeedItem>>>,
    pub news_votes: HashMap<u64, u8>,
    pub news_busy: bool,
    pub key_result: Option<crate::keys::KeyResult>,
    /// The last wallet code: the new balance or the refusal.
    pub wallet_result: Option<Result<String, String>>,
    pub prefs: crate::steamprefs::State,
    /// "Go offline" was chosen by the user.
    pub stay_offline: bool,
    /// Found game servers and the filter they were asked by.
    pub servers: Option<(String, Result<Arc<Vec<crate::servers::Server>>, String>)>,
    /// "Properties" window data by appid.
    pub props: HashMap<u32, PropsData>,
    /// Version pinning: results of Cmd::PinRefresh (taken by the main window).
    pub pin_done: Vec<PinDone>,
    /// A rollback finished successfully - the main window pins this game.
    pub pin_after: Option<u32>,
    /// Launch table for launching without Steam: (appid, Ok(Some) - found, Ok(None) - no Windows entry).
    pub direct_spec: Option<(u32, Result<Vec<crate::direct::Choice>, String>)>,
    /// Achievements by game for plugins: (unlocked, total).
    pub ach_progress: HashMap<u32, (u32, u32)>,
    /// When the own games came to the account; their Metacritic scores. Asked when the library is sorted by them.
    pub added: Arc<HashMap<u32, u32>>,
    pub metacritic: Arc<HashMap<u32, u8>>,
    /// Launch options of games for the choice in "Properties".
    pub launch_choices: HashMap<u32, Result<Vec<crate::direct::Choice>, String>>,
    /// Games that need an update (None - not checked yet).
    pub updates: Option<std::collections::HashSet<u32>>,
    /// SteamID64 of the logged-in account.
    pub my_id: Option<u64>,
    /// User profiles by SteamID64.
    pub profiles: HashMap<u64, Result<steam::steam_client::UserProfile, String>>,
    /// /id/<name> links -> SteamID64 ("Add friend" window).
    pub vanity: HashMap<String, Result<u64, String>>,
    /// Result of the last friend action (request, removal).
    pub friend_msg: Option<String>,
    /// Own Quick Invite link: (link, expires).
    pub invite_link: Option<Result<(String, u64), String>>,
    /// Someone's games: SteamID -> (appid, name, minutes), most played first.
    pub user_games: HashMap<u64, Result<Vec<(u32, String, u32)>, String>>,
    /// Steam Support requests and their messages (by request address).
    pub support_tickets: Option<Result<Vec<crate::support::Ticket>, String>>,
    pub support_messages: HashMap<String, Result<Vec<crate::support::Message>, String>>,
    /// Its pages by address, and those already asked for.
    pub support_pages: Arc<HashMap<String, Result<crate::support::Page, String>>>,
    pub support_asked: std::collections::HashSet<String>,
    /// Profiles found by name: (text, page, (results, total)).
    pub user_search: Option<(String, u32, Result<(Vec<crate::friendinvite::FoundUser>, u32), String>)>,
    /// Who was blocked in this session (Steam reports a block with a delay).
    pub blocked: std::collections::HashSet<u64>,
    /// Workshop (separate: lists can be large).
    pub workshop: crate::social::SharedWorkshop,
    /// Steam collections (None - not loaded yet).
    pub collections: Option<Vec<crate::colls::Coll>>,
    pub collections_error: Option<String>,
    /// Store data (separate: there is a lot of it, and NetState is copied every frame).
    pub store: crate::store::SharedStore,
    /// Inventory, wallet, Community Market (separate, like the store).
    pub inv: crate::invent::SharedInv,
}

impl NetState {
    /// The name of the game a friend is in, if it is known: Steam sends it only for games added by hand.
    pub fn friend_game_name(&self, f: &steam::steam_client::Friend) -> Option<String> {
        f.game_name.clone().filter(|g| !g.is_empty()).or_else(|| {
            let app = f.game_app_id.filter(|a| *a != 0)?;
            self.app_name(app)
        })
    }

    /// The name of a game, if it was already met: own games, those of the family, resolved ones.
    pub fn app_name(&self, app: u32) -> Option<String> {
        let mine = || self.owned.iter().find(|g| g.app_id == app).map(|g| g.name.clone());
        let family = || self.family.iter().find(|g| g.app_id == app).map(|g| g.name.clone());
        self.app_names.get(&app).cloned().or_else(mine).or_else(family)
    }

    /// The same with the number instead of an unknown name; None - not in a game. Every place that shows a friend asks here.
    pub fn friend_game(&self, f: &steam::steam_client::Friend) -> Option<String> {
        self.friend_game_name(f).or_else(|| f.game_app_id.filter(|a| *a != 0).map(|a| trf!("игра {a}", "game {a}")))
    }
}

pub type Shared = Arc<SharedNet>;

/// Network state under a lock with a change counter: every write (DerefMut) increments
/// the counter, and the UI copies the state only when it changed, not every frame
/// (it holds conversations, news, achievements - copying them every frame is expensive).
#[derive(Default)]
pub struct SharedNet {
    inner: Mutex<NetState>,
    gen: std::sync::atomic::AtomicU64,
}

pub struct NetGuard<'a> {
    g: std::sync::MutexGuard<'a, NetState>,
    gen: &'a std::sync::atomic::AtomicU64,
}

impl std::ops::Deref for NetGuard<'_> {
    type Target = NetState;
    fn deref(&self) -> &NetState {
        &self.g
    }
}

impl std::ops::DerefMut for NetGuard<'_> {
    fn deref_mut(&mut self) -> &mut NetState {
        self.gen.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        &mut self.g
    }
}

impl SharedNet {
    /// Like a Mutex: `.locked()` (it never fails - a poisoned lock is simply taken).
    pub fn locked(&self) -> NetGuard<'_> {
        NetGuard { g: self.inner.locked(), gen: &self.gen }
    }

    /// Change number: changes on every write.
    pub fn gen(&self) -> u64 {
        self.gen.load(std::sync::atomic::Ordering::Relaxed)
    }
}

fn upd(st: &Shared, ctx: &egui::Context, f: impl FnOnce(&mut NetState)) {
    // A response of a task from a previous login (logged out or logged into another account) - not written. The check
    // is under the same lock as the write: otherwise the login could change between the check and the write.
    let Some(mut g) = lock_current(st) else { return };
    f(&mut g);
    drop(g);
    ctx.request_repaint();
    // The chat window is a separate viewport: we wake it too (new messages, statuses), but only
    // if it is open - otherwise eframe briefly creates an empty "egui window".
    if crate::notify::chat_window_open() {
        ctx.request_repaint_of(crate::chatwin::viewport_id());
    }
}

pub fn spawn_worker(st: Shared, ctx: egui::Context) -> UnboundedSender<Cmd> {
    let (tx, mut rx) = unbounded_channel::<Cmd>();
    thread::spawn(move || {
        let rt = match tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
        {
            Ok(rt) => rt,
            Err(e) => {
                upd(&st, &ctx, |s| s.message = trf!("Не удалось запустить сеть: {e}", "Could not start the network: {e}"));
                return;
            }
        };
        rt.block_on(async move {
            let mut client = SteamClient::new();
            // Commands run in order. The exception is QR login: it waits up to 5 minutes, and all that time
            // other commands are accepted. A password login, a new QR or "Cancel" interrupt
            // the wait right away, other commands run afterwards.
            let mut later: std::collections::VecDeque<Cmd> = Default::default();
            loop {
                let cmd = match later.pop_front() {
                    Some(c) => c,
                    None => match rx.recv().await {
                        Some(c) => c,
                        None => break,
                    },
                };
                if !matches!(cmd, Cmd::LoginQr) {
                    handle(&mut client, cmd, &st, &ctx).await;
                    continue;
                }
                let mut interrupted = false;
                {
                    let fut = handle(&mut client, cmd, &st, &ctx);
                    tokio::pin!(fut);
                    loop {
                        tokio::select! {
                            _ = &mut fut => break,
                            c = rx.recv() => match c {
                                Some(c @ (Cmd::Login { .. } | Cmd::LoginQr | Cmd::CancelQr)) => {
                                    later.push_front(c);
                                    interrupted = true;
                                    break;
                                }
                                Some(c) => later.push_back(c),
                                None => return,
                            },
                        }
                    }
                }
                if interrupted {
                    upd(&st, &ctx, |s| {
                        s.qr_url = None;
                        s.qr_scanned = false;
                        s.busy = false;
                        s.message.clear();
                    });
                }
            }
        });
    });
    tx
}

async fn handle(client: &mut SteamClient, cmd: Cmd, st: &Shared, ctx: &egui::Context) {
    // Safety net: experimental actions are not run without the switch.
    if crate::exp::guarded(&cmd) && !crate::exp::on() {
        upd(st, ctx, |s| s.message = tr!("Это экспериментальная функция: включите ее в «Настройки -> Аккаунт».", "This is an experimental feature: turn it on in \"Settings -> Account\".").into());
        return;
    }
    match cmd {
        Cmd::Restore => {
            upd(st, ctx, |s| {
                s.busy = true;
                s.message = tr!("Вход в Steam...", "Logging in to Steam...").into();
            });
            match client.restore_session().await {
                Ok(session) => logged_in(client, session, st, ctx).await,
                // No connection to Steam, but the login is saved: offline mode - library from the cache
                // (game list and playtime as of the last login); the UI tries to reconnect by itself.
                Err(e) if client.is_offline() || network_failure(&e).await => {
                    // This account's own cache (by SteamID from the saved login).
                    let me = steam::core::config::load_session().await.ok().and_then(|s| s.steam_id);
                    let cached = load_library_cache(me);
                    let why = format!("{e:#}");
                crate::errlog::write(tr!("сеть", "network"), &trf!("нет связи со Steam: {why}", "no connection to Steam: {why}"));
                    upd(st, ctx, |s| {
                        s.busy = false;
                        s.offline = true;
                        s.offline_reason = why;
                        s.need_login = false;
                        s.message.clear();
                        if s.owned.is_empty() {
                            s.owned = Arc::new(cached);
                        }
                    });
                }
                Err(_) => upd(st, ctx, |s| {
                    s.busy = false;
                    s.offline = false;
                    s.need_login = true;
                    s.message.clear();
                }),
            }
        }
        Cmd::Login { user, pass, code } => {
            upd(st, ctx, |s| {
                s.busy = true;
                s.message = tr!("Вход... Если включен мобильный аутентификатор, подтвердите вход в приложении Steam.", "Logging in... If the mobile authenticator is on, confirm the login in the Steam app.").into();
            });
            match client.login(user, Secret::new(pass), code).await {
                Ok(session) => logged_in(client, session, st, ctx).await,
                Err(e) => {
                    let needs_code = !client.pending_confirmations().is_empty();
                    upd(st, ctx, |s| {
                        s.busy = false;
                        s.message = if needs_code {
                            tr!("Steam просит код подтверждения. Введите код из письма или приложения \
                             и снова нажмите «Войти» (пароль тоже нужно ввести заново).", "Steam asks for a confirmation code. Enter the code from the email or the app and press \"Log in\" again (the password has to be entered again too).")
                                .into()
                        } else {
                            trf!("Не удалось войти: {e:#}", "Could not log in: {e:#}")
                        };
                    });
                }
            }
        }
        Cmd::LoginQr => {
            upd(st, ctx, |s| {
                s.busy = true;
                s.message = tr!("Получаю QR-код...", "Getting a QR code...").into();
            });
            let (st2, ctx2) = (st.clone(), ctx.clone());
            let result = client
                .login_qr(Duration::from_secs(300), move |ev| match ev {
                    QrEvent::Challenge(url) => upd(&st2, &ctx2, |s| {
                        s.qr_url = Some(url.to_string());
                        s.qr_scanned = false;
                        s.message.clear();
                    }),
                    QrEvent::Scanned => upd(&st2, &ctx2, |s| s.qr_scanned = true),
                })
                .await;
            upd(st, ctx, |s| {
                s.qr_url = None;
                s.qr_scanned = false;
            });
            match result {
                Ok(session) => logged_in(client, session, st, ctx).await,
                Err(e) => upd(st, ctx, |s| {
                    s.busy = false;
                    s.message = trf!("Вход по QR не удался: {e:#}", "QR login failed: {e:#}");
                }),
            }
        }
        Cmd::CancelQr => {} // the QR wait was already interrupted in the command loop
        Cmd::RefreshLibrary => {
            upd(st, ctx, |s| s.busy = true);
            let (mut client, st, ctx) = (client.clone(), st.clone(), ctx.clone());
            spawn_session(async move { load_owned(&mut client, &st, &ctx).await });
        }
        Cmd::FriendAchievements(appid, who) => {
            let (client, st, ctx) = (client.clone(), st.clone(), ctx.clone());
            spawn_session(async move {
                let g = crate::store::gen();
                let res = client.fetch_achievements(appid, crate::lang::steam(), who).await.map_err(es);
                if crate::store::gen() != g {
                    return; // names are in the old language; the page asks again
                }
                upd(&st, &ctx, |s| {
                    Arc::make_mut(&mut s.friend_achievements).insert((appid, who), res);
                });
            });
        }
        Cmd::Achievements(appid) => {
            // In the background: a slow response does not hold up other commands.
            let (client, st, ctx) = (client.clone(), st.clone(), ctx.clone());
            spawn_session(async move {
                let g = crate::store::gen();
                let res = client
                    .fetch_achievements(appid, crate::lang::steam(), client.steam_id().unwrap_or(0))
                    .await
                .or_else(|e| {
                    let msg = format!("{e:#}");
                    // The game has no achievements: Steam answers with a NoMatch error, not an empty list.
                    if msg.contains("NoMatch") { Ok(Vec::new()) } else { Err(msg) }
                });
                if crate::store::gen() != g {
                    return;
                }
                upd(&st, &ctx, |s| {
                    Arc::make_mut(&mut s.achievements).insert(appid, res);
                });
            });
        }
        Cmd::Install {
            appid,
            name,
            library,
            language,
        } => {
            if st.locked().install.as_ref().is_some_and(|i| i.active()) {
                return;
            }
            let abort = Arc::new(AtomicBool::new(false));
            upd(st, ctx, |s| {
                s.install = Some(Install {
                    appid,
                    name,
                    stage: tr!("Подготовка...", "Preparing...").into(),
                    done: 0,
                    total: 0,
                    speed: 0.0,
                    result: None,
                    abort: abort.clone(),
                    done_text: tr!("установлена.", "installed.").into(),
                    download: true,
                });
            });
            // The install runs in a separate task so other commands do not wait.
            let (client, st, ctx) = (client.clone(), st.clone(), ctx.clone());
            let mine = abort.clone();
            tokio::spawn(async move {
                let res = run_install(client, appid, library, language, abort, &st, &ctx).await;
                upd(&st, &ctx, |s| {
                    // Only into its own download: after a logout another one may have started meanwhile.
                    if let Some(i) = s.install.as_mut().filter(|i| Arc::ptr_eq(&i.abort, &mine)) {
                        i.result = Some(res);
                        i.speed = 0.0;
                    }
                    s.disk_changed += 1;
                });
            });
        }
        Cmd::InstallPreview(appid) => {
            let (client, st, ctx) = (client.clone(), st.clone(), ctx.clone());
            spawn_session(async move {
                let eulas = client.eulas(appid).await.map_err(es);
                let r = client.install_languages(appid).await.map_err(es);
                upd(&st, &ctx, |s| {
                    s.install_langs.insert(appid, r);
                    s.install_eulas.insert(appid, eulas);
                });
                // Only a hint for the window: without it the place is checked when the download starts.
                if let Ok(size) = client.estimate_install_size(appid, None).await {
                    upd(&st, &ctx, |s| {
                        s.install_sizes.insert(appid, size);
                    });
                }
            });
        }
        Cmd::EulaText { url, lang } => {
            let (st, ctx) = (st.clone(), ctx.clone());
            spawn_session(async move {
                let address = crate::installask::eula_address(&url, &lang);
                let res = tokio::task::spawn_blocking(move || {
                    let (body, _) = crate::http::get(&address.ok_or("not a page of the store")?, 4 << 20, &|| true)?;
                    crate::installask::parse_eula(&String::from_utf8_lossy(&body)).ok_or_else(|| "empty answer".to_string())
                })
                .await
                .unwrap_or_else(|e| Err(e.to_string()));
                upd(&st, &ctx, |s| {
                    s.eula_texts.insert((url, lang), res);
                });
            });
        }
        Cmd::OpenChat(friend) => {
            // In the background: while one chat's history loads, other commands do not wait.
            let (client, st, ctx) = (client.clone(), st.clone(), ctx.clone());
            spawn_session(async move {
            let res = client.chat_history(friend, 50, None).await;
            upd(&st, &ctx, |s| {
                let conv = Arc::make_mut(&mut s.chats).entry(friend).or_default();
                conv.unread = 0;
                match res {
                    Ok((msgs, more)) => {
                        conv.oldest = msgs.iter().map(|m| (m.timestamp, m.ordinal)).min();
                        conv.more_history = more;
                        // Steam returns newest to oldest. Messages received or sent while
                        // the history was loading may be newer than its snapshot - we keep them (merge_history).
                        let history: Vec<ChatLine> = msgs
                            .into_iter()
                            .rev()
                            .map(|m| ChatLine {
                                from_self: m.from_self,
                                text: m.message,
                                time: m.timestamp as u64,
                                ordinal: m.ordinal,
                                exact: true,
                                reactions: m.reactions,
                            })
                            .collect();
                        conv.lines = merge_history(history, std::mem::take(&mut conv.lines));
                        conv.history_loaded = true;
                        conv.error = None;
                    }
                    Err(e) => conv.error = Some(trf!("Не удалось загрузить историю: {e:#}", "Could not load the history: {e:#}")),
                }
            });
            });
        }
        Cmd::PageDlc(appid) => {
            let (client, st, ctx) = (client.clone(), st.clone(), ctx.clone());
            spawn_session(async move {
                let list = load_dlc(&client, appid).await;
                let ids: Vec<u32> = list.as_ref().map(|l| l.iter().map(|d| d.app_id).collect()).unwrap_or_default();
                upd(&st, &ctx, |s| s.props.entry(appid).or_default().dlc = Some(list));
                // DLC names: at most 40 on the page.
                let known: Vec<u32> = st.locked().app_names.keys().copied().collect();
                add_names(&client, ids.into_iter().filter(|i| !known.contains(i)).take(40).collect(), &st, &ctx).await;
            });
        }
        Cmd::ResolveApps(ids) => {
            let (client, st, ctx) = (client.clone(), st.clone(), ctx.clone());
            spawn_session(async move {
                add_names(&client, ids, &st, &ctx).await;
            });
        }
        Cmd::Typing(to) => {
            let client = client.clone();
            // No answer is needed: at worst the friend does not see "typing...".
            spawn_session(async move {
                let _ = client.send_typing(to).await;
            });
        }
        Cmd::SendChat { to, mut text } => {
            // "/store <game>" (as SteamInRust's chat): the game's store link instead of the command.
            if let Some(name) = text.trim().strip_prefix("/store ").map(str::trim).filter(|n| !n.is_empty()) {
                let cc = client.ip_country().unwrap_or("US").to_string();
                if let Some(first) = crate::storeextra::suggest(name, &cc).await.ok().and_then(|l| l.into_iter().next()) {
                    text = format!("https://store.steampowered.com/app/{}/", first.appid);
                }
            }
            let orig = text.clone();
            let res = client.send_chat_message(to, text.clone()).await;
            let back = orig.replace('ː', ":");
            upd(st, ctx, |s| {
                let conv = Arc::make_mut(&mut s.chats).entry(to).or_default();
                match res {
                    Ok(sent) => {
                        let time = if sent.server_timestamp > 0 {
                            sent.server_timestamp
                        } else {
                            crate::util::unix_now()
                        };
                        // The server rewrites commands (/sticker) and emoticons; show them right away,
                        // the exact look comes from the history below.
                        let special = text.starts_with('/') || text.contains('ː');
                        conv.lines.push(ChatLine {
                            from_self: true,
                            text: sent.modified_message.unwrap_or(text),
                            time,
                            ordinal: sent.ordinal,
                            exact: sent.server_timestamp > 0,
                            ..Default::default()
                        });
                        conv.error = None;
                        if special {
                            conv.status = Some(tr!("Отправлено, обновляю...", "Sent, refreshing...").into());
                        }
                    }
                    Err(e) => {
                        conv.error = Some(trf!("Не отправлено: {e:#}", "Not sent: {e:#}"));
                        // Commands (a sticker, an effect) are one click away; a text would be lost.
                        conv.unsent = Some(back).filter(|t| !t.starts_with('/'));
                    }
                }
            });
            let refresh = st.locked().chats.get(&to).is_some_and(|c| c.status.is_some());
            if refresh {
                reload_history(client, to, st, ctx).await;
                upd(st, ctx, |s| {
                    let conv = Arc::make_mut(&mut s.chats).entry(to).or_default();
                    conv.status = None;
                    // The account does not have the effect (or sticker) - the server turns the command into an empty message.
                    let empty = conv.lines.iter().rev().find(|l| l.from_self).is_some_and(|l| l.text.trim().is_empty());
                    if empty && orig.starts_with("/roomeffect ") {
                        conv.error = Some(tr!("Эффект не отправлен: его нет в вашем аккаунте Steam (у друга могло появиться пустое сообщение).", "The effect was not sent: your Steam account does not have it (your friend may see an empty message).").into());
                    } else if empty && orig.starts_with("/sticker ") {
                        conv.error = Some(tr!("Стикер не отправлен: его нет в вашем аккаунте Steam.", "The sticker was not sent: your Steam account does not have it.").into());
                    }
                });
            }
        }
        Cmd::Coll(cmd) => crate::colls::handle(client, cmd, st, ctx),
        Cmd::Ws(cmd) => {
            spawn_session(crate::workshop::handle(client.clone(), cmd, st.clone(), ctx.clone()));
        }
        Cmd::Social(cmd) => crate::social::handle(client, cmd, st, ctx),
        Cmd::Store(cmd) => {
            let store = st.locked().store.clone();
            crate::store::handle(client, cmd, &store, ctx);
        }
        Cmd::Inv(cmd) => {
            let inv = st.locked().inv.clone();
            crate::invent::handle(client, cmd, &inv, ctx);
        }
        Cmd::Market(cmd) => {
            let inv = st.locked().inv.clone();
            crate::trade::handle(client, cmd, &inv, ctx);
        }
        Cmd::SetPersona(state) => {
            let c = client.clone();
            spawn_session(async move {
                // The friends watcher first asks for the data of all friends; ours goes on top of that.
                tokio::time::sleep(Duration::from_secs(3)).await;
                let _ = c.announce_persona(state).await;
            });
        }
        Cmd::CheckUpdates(games) => {
            let (c, st, ctx) = (client.clone(), st.clone(), ctx.clone());
            spawn_session(async move {
                if let Ok(ids) = c.games_needing_update(&games).await {
                    upd(&st, &ctx, |s| s.updates = Some(ids.into_iter().collect()));
                }
            });
        }
        Cmd::LoadProps(appid) => load_props(client, appid, st, ctx),
        Cmd::SetDlc { base, acf, dlc, enabled } => {
            let (c, st, ctx) = (client.clone(), st.clone(), ctx.clone());
            spawn_session(async move {
                let res = c.set_dlc_enabled(&acf, dlc, enabled).await.map_err(|e| explain(&e));
                let list = load_dlc(&c, base).await;
                upd(&st, &ctx, |s| {
                    let p = s.props.entry(base).or_default();
                    p.dlc = Some(list);
                    p.error = res.err().map(|e| trf!("DLC не переключено: {e}", "DLC not switched: {e}"));
                });
            });
        }
        Cmd::SetLanguage { appid, name, acf, lang } => {
            let c = client.clone();
            let (st2, ctx2) = (st.clone(), ctx.clone());
            start_op(appid, trf!("Смена языка: {name}", "Language change: {name}"), tr!("язык изменен.", "language changed."), st, ctx, move |abort| async move {
                switch_language(&c, appid, &acf, &lang, &abort, &st2, &ctx2).await?;
                // Files are in place - remove the yellow "Update" from the card.
                upd(&st2, &ctx2, |s| {
                    if let Some(u) = s.updates.as_mut() {
                        u.retain(|a| *a != appid);
                    }
                });
                Ok(())
            });
        }
        Cmd::UpdateDirect { appid, name, acf, beta } => {
            // Update without Steam: new versions of the depots the game has.
            let c = client.clone();
            let (st2, ctx2) = (st.clone(), ctx.clone());
            start_op(appid, trf!("Обновление: {name}", "Update: {name}"), tr!("обновлена.", "updated."), st, ctx, move |abort| async move {
                if let Some(lib) = acf.parent().and_then(|p| p.parent()).filter(|l| !crate::local::can_write_library(l)) {
                    return Err(crate::local::read_only_library(lib));
                }
                let job = Arc::new(Job::new(abort));
                watch(c.update_game(&acf, &job), &job, tr!("Обновление отменено.", "Update cancelled."), &st2, &ctx2).await?;
                if let Some(b) = &beta {
                    crate::local::set_mounted_config(&acf, "BetaKey", b)?;
                }
                upd(&st2, &ctx2, |s| {
                    if let Some(u) = s.updates.as_mut() {
                        u.retain(|a| *a != appid);
                    }
                });
                Ok(())
            });
        }
        Cmd::Verify { appid, name, acf } => {
            let c = client.clone();
            let (st2, ctx2) = (st.clone(), ctx.clone());
            start_op(appid, trf!("Проверка файлов: {name}", "Verifying files: {name}"), tr!("файлы в порядке.", "the files are fine."), st, ctx, move |abort| async move {
                let job = Arc::new(Job::new(abort));
                watch(c.verify_game(&acf, &job), &job, tr!("Проверка отменена.", "Verification cancelled."), &st2, &ctx2).await
            });
        }
        Cmd::Move { appid, name, acf, dest } => {
            let c = client.clone();
            let (st2, ctx2) = (st.clone(), ctx.clone());
            start_op(appid, trf!("Перенос: {name}", "Moving: {name}"), tr!("перенесена.", "moved."), st, ctx, move |abort| async move {
                if !crate::local::can_write_library(&dest) {
                    return Err(crate::local::read_only_library(&dest));
                }
                let job = Arc::new(Job::new(abort));
                let work = async { c.move_install(c.plan_move(appid, &acf, &dest).await?, &job).await };
                watch(work, &job, tr!("Перенос отменен (исходные файлы на месте).", "Moving cancelled (the original files are in place)."), &st2, &ctx2).await
            });
        }
        Cmd::PinRefresh { appid, path, branch, launch } => {
            let (c, st, ctx) = (client.clone(), st.clone(), ctx.clone());
            // Bound to the login: after a logout its result (possibly "launch") is dropped.
            spawn_session(async move {
                let result = async {
                    let (latest, buildid) = c
                        .latest_depot_versions(appid, &branch)
                        .await
                        .map_err(|e| trf!("Не удалось узнать последнюю версию игры: {e:#}", "Could not get the latest game version: {e:#}"))?;
                    // Only depots the game actually has installed.
                    let installed = crate::local::installed_depots(&path);
                    let target: std::collections::BTreeMap<u32, u64> = installed
                        .keys()
                        .filter_map(|d| latest.get(d).map(|m| (*d, *m)))
                        .collect();
                    if target.is_empty() {
                        return Err(tr!("Steam не сообщил версии хранилищ этой игры.", "Steam did not report the depot versions of this game.").to_string());
                    }
                    if crate::local::steam_running() {
                        return Err(tr!("Steam открыт: он перезапишет файл игры.", "Steam is open: it would overwrite the game file.").to_string());
                    }
                    crate::local::write_depot_versions(&path, &target, buildid.as_deref(), 4)
                }
                .await;
                upd(&st, &ctx, |s| s.pin_done.push(PinDone { appid, launch, result }));
            });
        }
        Cmd::Import { appid, name, library } => {
            let c = client.clone();
            let (st2, ctx2) = (st.clone(), ctx.clone());
            start_op(appid, trf!("Добавление: {name}", "Adding: {name}"), tr!("добавлена и проверена.", "added and verified."), st, ctx, move |abort| async move {
                if !crate::local::can_write_library(&library) {
                    return Err(crate::local::read_only_library(&library));
                }
                let acf = c
                    .import_game(appid, &library)
                    .await
                    .map_err(|e| trf!("Не удалось добавить игру: {}", "Could not add the game: {}", explain(&e)))?;
                // Files may be of an old version - verification downloads the differences.
                let job = Arc::new(Job::new(abort));
                watch(c.verify_game(&acf, &job), &job, tr!("Проверка отменена (игра добавлена).", "Verification cancelled (the game is added)."), &st2, &ctx2).await
            });
        }
        Cmd::NetConfig { limit_kbit, proxy, region } => {
            // Right away for running downloads; config.json - for the next start.
            steam::steam_client::set_download_limit_now(limit_kbit);
            tokio::spawn(async move {
                if let Ok(mut cfg) = steam::core::config::LauncherConfig::load().await {
                    if cfg.download_limit_kbit != limit_kbit || cfg.proxy.url != proxy || cfg.download_region != region {
                        cfg.download_limit_kbit = limit_kbit;
                        cfg.download_region = region;
                        cfg.proxy.url = proxy;
                        let _ = cfg.save().await;
                    }
                }
                steam::steam_client::set_download_limit_now(limit_kbit);
            });
        }
        Cmd::DirectSpec(appid) => {
            let (c, st, ctx) = (client.clone(), st.clone(), ctx.clone());
            tokio::spawn(async move {
                let r = c.app_info(appid).await.map(|i| crate::direct::choices(&i.launch_options())).map_err(es);
                upd(&st, &ctx, |s| s.direct_spec = Some((appid, r)));
            });
        }
        Cmd::AchProgress(apps) => {
            let (c, st, ctx) = (client.clone(), st.clone(), ctx.clone());
            spawn_session(async move {
                let Some(me) = c.steam_id() else { return };
                let mut ask = vec![("steamid".to_string(), me.to_string())];
                ask.extend(apps.iter().enumerate().map(|(i, a)| (format!("appids[{i}]"), a.to_string())));
                let ask: Vec<(&str, String)> = ask.iter().map(|(k, v)| (k.as_str(), v.clone())).collect();
                // A failure is in the log (webapi); the plugin just sees no numbers.
                let Ok(v) = crate::webapi::post(&c, "IPlayerService/GetAchievementsProgress/v1", &ask).await else { return };
                let num = |x: &serde_json::Value| x.as_u64().unwrap_or(0) as u32;
                let found: Vec<(u32, (u32, u32))> =
                    v["achievement_progress"].as_array().into_iter().flatten().map(|p| (num(&p["appid"]), (num(&p["unlocked"]), num(&p["total"])))).collect();
                upd(&st, &ctx, |s| s.ach_progress.extend(found));
            });
        }
        Cmd::LibraryDates => {
            let (c, st, ctx) = (client.clone(), st.clone(), ctx.clone());
            spawn_session(async move {
                match c.owned_since().await {
                    Ok(v) => upd(&st, &ctx, |s| s.added = Arc::new(v)),
                    Err(e) => crate::errlog::write("library", &es(e)),
                }
            });
        }
        Cmd::Metacritic(ids) => {
            let (c, st, ctx) = (client.clone(), st.clone(), ctx.clone());
            spawn_session(async move {
                // In parts: the list is sorted again as the answers come.
                for part in ids.chunks(50) {
                    let Ok(infos) = c.app_infos(part).await else { return };
                    let found: Vec<(u32, u8)> = infos.iter().filter_map(|(id, i)| Some((*id, i.metacritic()?))).collect();
                    upd(&st, &ctx, |s| Arc::make_mut(&mut s.metacritic).extend(found));
                }
            });
        }
        Cmd::LaunchChoices(appid) => {
            let (c, st, ctx) = (client.clone(), st.clone(), ctx.clone());
            spawn_session(async move {
                let r = c.app_info(appid).await.map(|i| crate::direct::choices(&i.launch_options())).map_err(es);
                upd(&st, &ctx, |s| {
                    s.launch_choices.insert(appid, r);
                });
            });
        }
        Cmd::CloudSync { appid, remote, dir, direction, take } => {
            let (c, st, ctx) = (client.clone(), st.clone(), ctx.clone());
            upd(&st, &ctx, |s| {
                let p = s.props.entry(appid).or_default();
                p.cloud_busy = true;
                p.cloud_sync = None;
            });
            tokio::spawn(async move {
                let res = async {
                    let info = c.app_info(appid).await.map_err(es)?;
                    let paths = SavePaths::new(remote, dir, info.cloud_rules(), c.steam_id().unwrap_or(0));
                    let direction = match direction {
                        0 => SyncDirection::Down,
                        1 => SyncDirection::Up,
                        _ => SyncDirection::Both,
                    };
                    let on_conflict = match take {
                        Some(true) => OnConflict::TakeCloud,
                        Some(false) => OnConflict::TakeLocal,
                        None => OnConflict::Ask,
                    };
                    c.sync_saves(appid, &paths, direction, on_conflict).await.map_err(es)
                }
                .await;
                // Refresh the cloud file list after uploading.
                let files = cloud_files(&c, appid).await;
                upd(&st, &ctx, |s| {
                    let p = s.props.entry(appid).or_default();
                    p.cloud_busy = false;
                    p.cloud_sync = Some(res);
                    if files.is_ok() {
                        p.cloud = Some(files);
                    }
                });
            });
        }
        Cmd::Downgrade { appid, name, library, overrides } => {
            let c = client.clone();
            let (st2, ctx2) = (st.clone(), ctx.clone());
            start_op(appid, trf!("Откат версии: {name}", "Version rollback: {name}"), tr!("откачена и закреплена.", "rolled back and pinned."), st, ctx, move |abort| async move {
                // The rollback keeps the language the game has.
                let acf = library.join("steamapps").join(format!("appmanifest_{appid}.acf"));
                let options = InstallOptions {
                    library,
                    language: Some(crate::local::read_acf(&acf).files_language().to_string()),
                    versions: overrides,
                    ..Default::default()
                };
                let job = Arc::new(Job::new(abort));
                watch(c.install_game(appid, options, &job), &job, tr!("Откат отменен.", "Rollback cancelled."), &st2, &ctx2).await?;
                upd(&st2, &ctx2, |s| s.pin_after = Some(appid));
                Ok(())
            });
        }
        Cmd::Uninstall { game } => {
            start_op(game.appid, trf!("Удаление: {}", "Uninstalling: {}", game.name), tr!("удалена.", "uninstalled."), st, ctx, move |_| async move {
                tokio::task::spawn_blocking(move || crate::local::uninstall_files(&game))
                    .await
                    .unwrap_or_else(|e| Err(e.to_string()))
                    .map_err(|e| trf!("Не удалось удалить: {e}", "Could not uninstall: {e}"))
            });
        }
        Cmd::UninstallShared { appid, name, dir, others } => {
            let c = client.clone();
            start_op(
                appid,
                trf!("Удаление: {name}", "Uninstalling: {name}"),
                tr!("удалена (файлы других игр из общей папки не тронуты).", "uninstalled (files of other games in the shared folder are untouched)."),
                st,
                ctx,
                move |_| async move {
                    uninstall_shared(&c, appid, &dir, &others)
                        .await
                        .map(|_| ())
                        .map_err(|e| trf!("Не удалось удалить (ничего не удалено): {e}", "Could not uninstall (nothing deleted): {e}"))
                },
            );
        }
        Cmd::LoadEmoticons => {
            let (client, st, ctx) = (client.clone(), st.clone(), ctx.clone());
            spawn_session(async move {
                let items = client.chat_items().await;
                upd(&st, &ctx, |s| {
                    let items = items.map(|i| {
                        s.chat_effects = Some(i.effects);
                        (i.emoticons, i.stickers)
                    });
                    s.emoticons = Some(items.unwrap_or_default());
                });
            });
        }
        Cmd::GoOffline => {
            PROBE_GEN.fetch_add(1, Ordering::Relaxed);
            SESSION_GEN.fetch_add(1, Ordering::Relaxed); // the chat listener and the tasks of this login stop writing
            crate::webapi::clear_token();
            // A new client has no connection; the saved login stays on the disk.
            *client = SteamClient::new();
            upd(st, ctx, |s| {
                if let Some(i) = s.install.as_ref().filter(|i| i.download) {
                    i.abort.store(true, Ordering::Relaxed);
                }
                s.account = None;
                s.offline = true;
                s.stay_offline = true;
                s.offline_reason.clear();
                s.message.clear();
                s.roster = Default::default();
            });
        }
        Cmd::CopyGame { appid, name, library, dest } => {
            let (st2, ctx2) = (st.clone(), ctx.clone());
            start_op(appid, trf!("Копия: {name}", "Backup: {name}"), tr!("скопирована.", "copied."), st, ctx, move |abort| {
                blocking_copy(st2, ctx2, move |tick| crate::gamecopy::save(&library, appid, &dest, &abort, tick).map(|_| ()))
            });
        }
        Cmd::RestoreGame { copy, library } => {
            let (st2, ctx2) = (st.clone(), ctx.clone());
            start_op(copy.appid, trf!("Восстановление: {}", "Restoring: {}", copy.name), tr!("восстановлена.", "restored."), st, ctx, move |abort| {
                blocking_copy(st2, ctx2, move |tick| crate::gamecopy::restore(&copy, &library, &abort, tick))
            });
        }
        Cmd::Servers(filter) => {
            let (client, st, ctx) = (client.clone(), st.clone(), ctx.clone());
            spawn_session(async move {
                let r = crate::webapi::get(&client, "IGameServersService/GetServerList/v1", &[("filter", filter.clone()), ("limit", "500".into())]).await;
                let r = r.map(|v| Arc::new(crate::servers::parse(&v)));
                upd(&st, &ctx, |s| s.servers = Some((filter, r)));
            });
        }
        Cmd::RedeemWallet(code) => {
            let (client, st, ctx) = (client.clone(), st.clone(), ctx.clone());
            upd(&st, &ctx, |s| {
                s.key_busy = true;
                s.wallet_result = None;
            });
            spawn_session(async move {
                let r = crate::keys::redeem_wallet(&client, &code).await;
                upd(&st, &ctx, |s| {
                    s.key_busy = false;
                    s.wallet_result = Some(r);
                });
            });
        }
        Cmd::ActivateKey(key) => {
            let (client, st, ctx) = (client.clone(), st.clone(), ctx.clone());
            upd(&st, &ctx, |s| {
                s.key_busy = true;
                s.key_result = None;
            });
            spawn_session(async move {
                let r = crate::keys::activate(&client, &key).await;
                upd(&st, &ctx, |s| {
                    s.key_busy = false;
                    s.key_result = Some(r);
                });
            });
        }
        Cmd::NewsFeed(games) => {
            let (st, ctx) = (st.clone(), ctx.clone());
            upd(&st, &ctx, |s| s.news_busy = true);
            spawn_session(async move {
                let r = crate::newsfeed::load(games).await;
                upd(&st, &ctx, |s| {
                    s.news_busy = false;
                    s.news_feed = Some(r);
                });
            });
        }
        Cmd::NotifIcons(invs) => {
            let (client, st, ctx) = (client.clone(), st.clone(), ctx.clone());
            spawn_session(async move {
                let Ok(web) = crate::webapi::web_session(&client).await else { return };
                let mut icons = HashMap::new();
                for (app, cx) in invs {
                    if let Ok(items) = steam::steam_client::inventory_via_lang(&web, app, cx, "english").await {
                        for i in items {
                            if let Some(u) = i.icon_url.filter(|u| !u.is_empty()) {
                                let url = if u.starts_with("http") { u } else { format!("{}{u}", steam::web::ECON_IMAGE_BASE) };
                                icons.insert(i.asset_id, format!("{url}/96fx96f"));
                            }
                        }
                    }
                }
                upd(&st, &ctx, |s| s.notif_icons.extend(icons));
            });
        }
        Cmd::SteamNotifs | Cmd::SteamNotifsRead => {
            let mark = matches!(cmd, Cmd::SteamNotifsRead);
            let (client, st, ctx) = (client.clone(), st.clone(), ctx.clone());
            spawn_session(async move {
                if mark {
                    if let Err(e) = crate::steamnotif::mark_all_read(&client).await {
                        upd(&st, &ctx, |s| s.steam_notifs = Some(Err(trf!("Не отмечены: {e}", "Not marked: {e}"))));
                    }
                }
                let r = crate::steamnotif::load(&client).await;
                // A network error is not shown over an already loaded list.
                upd(&st, &ctx, |s| {
                    if r.is_ok() || !matches!(s.steam_notifs, Some(Ok(_))) {
                        s.steam_notifs = Some(r);
                    }
                });
            });
        }
        Cmd::Badges => {
            let (client, st, ctx) = (client.clone(), st.clone(), ctx.clone());
            spawn_session(async move {
                let Some(me) = client.steam_id() else { return };
                let r = crate::badges::load(&client, me).await;
                upd(&st, &ctx, |s| s.badges = Some(r));
            });
        }
        Cmd::GameCards(id, app, foil) => {
            let (client, st, ctx) = (client.clone(), st.clone(), ctx.clone());
            spawn_session(async move {
                let r = crate::badges::load_cards(&client, id, app, foil).await;
                upd(&st, &ctx, |s| {
                    s.game_cards.insert((id, app, foil), Some(r));
                });
            });
        }
        Cmd::CraftBadge { appid, foil } => {
            let (client, st, ctx) = (client.clone(), st.clone(), ctx.clone());
            spawn_session(async move {
                let Some(me) = client.steam_id() else { return };
                let r = crate::badges::craft(&client, me, appid, foil).await;
                let msg = match r {
                    Ok(()) => tr!("Значок создан.", "Badge crafted.").to_string(),
                    Err(e) => e,
                };
                let fresh = crate::badges::load(&client, me).await;
                upd(&st, &ctx, |s| {
                    s.badges_msg = Some(msg);
                    s.game_cards.clear();
                    s.badges = Some(fresh);
                });
            });
        }
        Cmd::PointsBalance => {
            let (client, st, ctx) = (client.clone(), st.clone(), ctx.clone());
            spawn_session(async move {
                let Some(me) = client.steam_id() else { return };
                if let Ok(b) = crate::points::balance(&client, me).await {
                    upd(&st, &ctx, |s| s.points_balance = Some(b));
                }
            });
        }
        Cmd::PointsHome(games) => {
            let (client, st, ctx) = (client.clone(), st.clone(), ctx.clone());
            spawn_session(async move {
                upd(&st, &ctx, |s| s.points_home.clear());
                for class in [crate::points::MY_GAMES, 12, 14, 15, 11, 3, 13, 8, 4] {
                    let own = class == crate::points::MY_GAMES;
                    if own && games.is_empty() {
                        continue;
                    }
                    if let Ok(p) = crate::points::query(&client, class, "", None, if own { &games } else { &[] }, 12).await {
                        upd(&st, &ctx, |s| s.points_home.push((class, p.total, p.items)));
                    }
                }
            });
        }
        Cmd::PointsQuery { class, search, cursor, games } => {
            let (client, st, ctx) = (client.clone(), st.clone(), ctx.clone());
            upd(&st, &ctx, |s| s.points_busy = true);
            // Only the answer to the last question counts: a slow one for another category is dropped.
            static LAST: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
            let n = LAST.fetch_add(1, Ordering::Relaxed) + 1;
            spawn_session(async move {
                let more = cursor.is_some();
                let r = crate::points::query(&client, class, &search, cursor.as_deref(), &games, 60).await;
                upd(&st, &ctx, |s| {
                    if LAST.load(Ordering::Relaxed) != n {
                        return;
                    }
                    s.points_busy = false;
                    match (r, s.points_page.take()) {
                        // "Show more" - append to the same page.
                        (Ok(mut p), Some(Ok(mut old))) if more && old.class == p.class && old.search == p.search => {
                            old.items.append(&mut p.items);
                            old.cursor = p.cursor;
                            s.points_page = Some(Ok(old));
                        }
                        (r, _) => s.points_page = Some(r),
                    }
                });
            });
        }
        Cmd::PointsOwned => {
            let (client, st, ctx) = (client.clone(), st.clone(), ctx.clone());
            spawn_session(async move {
                if let Ok(mut o) = crate::points::owned(&client).await {
                    upd(&st, &ctx, |s| {
                        // Steam may not return items bought in this session yet - do not lose them.
                        if let Some(prev) = &s.points_owned {
                            o.profile.extend(prev.profile.iter().copied());
                            o.names.extend(prev.names.iter().cloned());
                        }
                        s.points_owned = Some(o);
                    });
                }
            });
        }
        Cmd::PointsRedeem(item) => {
            let (client, st, ctx) = (client.clone(), st.clone(), ctx.clone());
            spawn_session(async move {
                let r = crate::points::redeem(&client, item.defid).await;
                let bal = match client.steam_id() {
                    Some(me) => crate::points::balance(&client, me).await.ok(),
                    None => None,
                };
                let ok = r.is_ok();
                upd(&st, &ctx, |s| {
                    s.points_msg = Some(match r {
                        Ok(()) => trf!("Куплено: {}.", "Purchased: {}.", item.title),
                        Err(e) => e,
                    });
                    if bal.is_some() {
                        s.points_balance = bal;
                    }
                    if ok {
                        s.points_owned.get_or_insert_with(Default::default).add(&item);
                        // Straight into the chat panel: the Steam inventory updates with a delay.
                        match item.class {
                            12 => {
                                let e = crate::effects::from_item_name(&item.name);
                                s.bought_effects.push(e.clone());
                                let list = s.chat_effects.get_or_insert_with(Vec::new);
                                if !list.contains(&e) {
                                    list.push(e);
                                    list.sort();
                                }
                            }
                            11 | 4 => {
                                let (emo, stick) = s.emoticons.get_or_insert_with(Default::default);
                                let (list, name) = if item.class == 11 {
                                    (stick, item.name.clone())
                                } else {
                                    (emo, item.name.trim_matches(':').to_string())
                                };
                                if !list.contains(&name) {
                                    list.insert(0, name);
                                }
                            }
                            _ => {}
                        }
                    }
                });
            });
        }
        Cmd::Family => {
            let (client, st, ctx) = (client.clone(), st.clone(), ctx.clone());
            spawn_session(async move {
                let Some(me) = client.steam_id() else { return };
                let r = crate::family::load(&client, me).await;
                upd(&st, &ctx, |s| s.family_group = Some(r.map(Arc::new)));
            });
        }
        Cmd::Activity(friends) => {
            let (client, st, ctx) = (client.clone(), st.clone(), ctx.clone());
            upd(&st, &ctx, |s| s.activity_busy = true);
            spawn_session(async move {
                let r = crate::activity::load(&client, friends).await;
                upd(&st, &ctx, |s| {
                    s.activity_busy = false;
                    s.activity = Some(r);
                });
            });
        }
        Cmd::MyRecent => {
            let (client, st, ctx) = (client.clone(), st.clone(), ctx.clone());
            spawn_session(async move {
                let Some(me) = client.steam_id() else { return };
                let r = crate::webapi::get(&client, "IPlayerService/GetRecentlyPlayedGames/v1", &[("steamid", me.to_string())])
                    .await
                    .map(|v| crate::activity::parse_recent(&v));
                upd(&st, &ctx, |s| s.my_recent = Some(r));
            });
        }
        Cmd::GroupInfo(url) => {
            let (client, st, ctx) = (client.clone(), st.clone(), ctx.clone());
            spawn_session(async move {
                let r = crate::grouppage::load(&client, &url).await;
                upd(&st, &ctx, |s| {
                    s.group_msg = None;
                    s.groups_info.insert(url, r);
                });
            });
        }
        Cmd::GroupMembership { url, info, join } => {
            let (client, st, ctx) = (client.clone(), st.clone(), ctx.clone());
            spawn_session(async move {
                let r = crate::grouppage::membership(&client, &info, join).await;
                // Reread own profile (group list) and the group itself.
                let me = client.steam_id();
                let fresh = match me {
                    Some(me) => Some((me, crate::profile_extra::load(&client, me).await)),
                    None => None,
                };
                let g = crate::grouppage::load(&client, &url).await;
                upd(&st, &ctx, |s| {
                    s.group_msg = Some(match r {
                        Ok(()) if join => tr!("Запрос отправлен. Если группа закрытая, нужно дождаться одобрения.", "Request sent. If the group is private, wait for approval.").into(),
                        Ok(()) => tr!("Вы вышли из группы.", "You left the group.").into(),
                        Err(e) => trf!("Не удалось: {e}", "Failed: {e}"),
                    });
                    if let Some((me, x)) = fresh {
                        s.profile_extra.insert(me, x);
                    }
                    s.groups_info.insert(url, g);
                });
            });
        }
        Cmd::Looks(ids) => {
            let (client, ctx) = (client.clone(), ctx.clone());
            spawn_session(async move {
                for (n, id) in ids.into_iter().enumerate() {
                    // One at a time: a list of friends is not a reason to hurry Steam.
                    match client.profile_items_equipped(id).await {
                        Ok(_) if stale_task() => return,
                        Ok(i) => crate::looks::put(id, crate::looks::from_items(&i)),
                        Err(_) => crate::looks::put(id, Default::default()),
                    }
                    if n % 4 == 0 {
                        ctx.request_repaint();
                    }
                    tokio::time::sleep(Duration::from_millis(60)).await;
                }
                ctx.request_repaint();
            });
        }
        Cmd::MiniProfile(id) => {
            let ctx = ctx.clone();
            tokio::task::spawn_blocking(move || {
                let url = format!("https://steamcommunity.com/miniprofile/{}/json/?l={}", id & 0xFFFF_FFFF, crate::lang::steam());
                let m = crate::http::get(&url, 64 * 1024, &|| true).map(|(b, _)| crate::looks::parse_mini(&String::from_utf8_lossy(&b))).unwrap_or_default();
                crate::looks::put_mini(id, m);
                ctx.request_repaint();
            });
        }
        Cmd::ProfileExtra(id) => {
            let (client, st, ctx) = (client.clone(), st.clone(), ctx.clone());
            spawn_session(async move {
                let r = crate::profile_extra::load(&client, id).await;
                upd(&st, &ctx, |s| {
                    s.profile_extra.insert(id, r);
                });
            });
        }
        Cmd::GroupList { url, page, members } => {
            let (client, st, ctx) = (client.clone(), st.clone(), ctx.clone());
            spawn_session(async move {
                if members {
                    let r = crate::grouppage::load_members(&client, &url, page).await;
                    upd(&st, &ctx, |s| s.group_members = Some((url, page, r)));
                } else {
                    let r = crate::grouppage::load_topics(&client, &url, page).await;
                    upd(&st, &ctx, |s| s.group_topics = Some((url, page, r)));
                }
            });
        }
        Cmd::GroupData { url, clan, what } => {
            let (client, st, ctx) = (client.clone(), st.clone(), ctx.clone());
            spawn_session(async move {
                let r = crate::groupadmin::load(&client, &url, clan, &what).await.map(Arc::new);
                upd(&st, &ctx, |s| {
                    s.group_data.insert((url, what), r);
                });
            });
        }
        Cmd::GroupDo { url, id64, act } => {
            let (client, st, ctx) = (client.clone(), st.clone(), ctx.clone());
            upd(&st, &ctx, |s| s.group_msg = Some(tr!("Отправляю...", "Sending...").into()));
            spawn_session(async move {
                let r = crate::groupadmin::act(&client, &url, id64, (*act).clone()).await;
                let fresh = crate::grouppage::load(&client, &url).await;
                upd(&st, &ctx, |s| {
                    s.group_unsent = r.is_err().then(|| (url.clone(), *act));
                    s.group_msg = Some(r.unwrap_or_else(|e| trf!("Не удалось: {e}", "Failed: {e}")));
                    s.group_data.clear();
                    s.group_acts += 1;
                    if fresh.is_ok() {
                        s.groups_info.insert(url, fresh);
                    }
                });
            });
        }
        Cmd::Thread { key, start } => {
            let (client, st, ctx) = (client.clone(), st.clone(), ctx.clone());
            spawn_session(async move {
                let r = crate::comments::load(&client, key, start).await.map(Arc::new);
                upd(&st, &ctx, |s| {
                    s.thread_msg = None;
                    s.threads.insert(key, r);
                });
            });
        }
        Cmd::ThreadPost { key, text } => {
            let (client, st, ctx) = (client.clone(), st.clone(), ctx.clone());
            upd(&st, &ctx, |s| s.thread_msg = Some((key, Ok(tr!("Отправляю...", "Sending...").into()))));
            spawn_session(async move {
                let r = crate::comments::post(&client, key, &text).await;
                thread_done(&client, &st, &ctx, key, r, tr!("Комментарий опубликован.", "Comment posted.")).await;
            });
        }
        Cmd::ThreadDelete { key, gid } => {
            let (client, st, ctx) = (client.clone(), st.clone(), ctx.clone());
            upd(&st, &ctx, |s| s.thread_msg = Some((key, Ok(tr!("Удаляю...", "Deleting...").into()))));
            spawn_session(async move {
                let r = crate::comments::delete(&client, key, &gid).await;
                thread_done(&client, &st, &ctx, key, r, tr!("Комментарий удален.", "Comment deleted.")).await;
            });
        }
        Cmd::ShotVote { id, up } => {
            let (client, st, ctx) = (client.clone(), st.clone(), ctx.clone());
            spawn_session(async move {
                let r = crate::comments::vote_file(&client, id, up).await;
                upd(&st, &ctx, |s| {
                    let text = match r {
                        Ok(()) => tr!("Оценка поставлена.", "Vote sent.").into(),
                        Err(e) => e,
                    };
                    s.shot_msg = Some((id, text));
                });
            });
        }
        Cmd::Forum(key) => {
            let (client, st, ctx) = (client.clone(), st.clone(), ctx.clone());
            upd(&st, &ctx, |s| {
                s.forum_asked = Some(key.clone());
                s.forum = None;
            });
            spawn_session(async move {
                let r = crate::forum::load(&client, &key).await.map(Arc::new);
                upd(&st, &ctx, |s| {
                    // Another forum was opened meanwhile: this answer is not needed.
                    if s.forum_asked.as_ref() == Some(&key) {
                        s.forum = Some((key, r));
                    }
                });
            });
        }
        Cmd::Forums => {
            let (client, st, ctx) = (client.clone(), st.clone(), ctx.clone());
            spawn_session(async move {
                let r = crate::forum::load_home(&client).await.map(Arc::new);
                upd(&st, &ctx, |s| {
                    s.forums_busy = false;
                    s.forums = Some(r);
                });
            });
        }
        Cmd::CommTopic { url, page } => {
            let (client, st, ctx) = (client.clone(), st.clone(), ctx.clone());
            upd(&st, &ctx, |s| s.comm_msg = Some(tr!("Открываю тему...", "Opening the topic...").into()));
            spawn_session(async move {
                let r = crate::community::load_topic(&client, &url, page).await;
                upd(&st, &ctx, |s| {
                    s.comm_msg = None;
                    s.comm_topic = Some(r);
                });
            });
        }
        Cmd::CommReply { topic, post, news } => {
            use crate::community::Post;
            let (client, st, ctx) = (client.clone(), st.clone(), ctx.clone());
            let say = move |s: &mut NetState, m: String| *(if news { &mut s.news_msg } else { &mut s.comm_msg }) = Some(m);
            upd(&st, &ctx, |s| say(s, if matches!(post, Post::Delete(_) | Post::DropTopic) { tr!("Удаляю...", "Deleting...") } else { tr!("Отправляю...", "Sending...") }.into()));
            spawn_session(async move {
                let r = crate::community::change(&client, &topic, &post).await;
                if matches!(post, Post::DropTopic) && r.is_ok() {
                    // There is nothing to show any more: back to the list, read again.
                    upd(&st, &ctx, |s| {
                        say(s, tr!("Удалено.", "Deleted.").into());
                        s.comm_topic = None;
                        s.forum = None;
                        s.forum_asked = None;
                        s.group_topics = None;
                    });
                    return;
                }
                // The new reply is the last one: show the page it is on.
                let last = if !matches!(post, Post::New(_)) { topic.page } else { (topic.total + r.is_ok() as u32).div_ceil(crate::community::REPLIES).max(1) - 1 };
                let fresh = crate::community::load_topic(&client, &topic.url, last).await;
                upd(&st, &ctx, |s| {
                    if r.is_err() {
                        s.comm_unsent = Some((topic.topic.clone(), post.clone()));
                    }
                    say(s, match r {
                        Ok(()) if matches!(post, Post::Delete(_)) => tr!("Удалено.", "Deleted.").into(),
                        Ok(()) if !matches!(post, Post::New(_)) => tr!("Изменено.", "Changed.").into(),
                        Ok(()) => tr!("Опубликовано.", "Posted.").into(),
                        Err(e) => e,
                    });
                    if news {
                        s.news_talk = Some((topic.url.clone(), fresh.map(Arc::new)));
                    } else {
                        s.comm_topic = Some(fresh);
                    }
                });
            });
        }
        Cmd::CommSubscribe(topic, on) => {
            let (client, st, ctx) = (client.clone(), st.clone(), ctx.clone());
            spawn_session(async move {
                let r = crate::community::subscribe(&client, &topic, on).await;
                upd(&st, &ctx, |s| {
                    match (r, &mut s.comm_topic) {
                        (Ok(()), Some(Ok(t))) if t.url == topic.url => {
                            t.subscribed = on;
                            s.comm_msg = None;
                        }
                        (Ok(()), _) => {}
                        (Err(e), _) => s.comm_msg = Some(e),
                    }
                });
            });
        }
        Cmd::NewsTalk { url, page } => {
            let (client, st, ctx) = (client.clone(), st.clone(), ctx.clone());
            spawn_session(async move {
                let r = crate::community::load_topic(&client, &url, page).await.map(Arc::new);
                upd(&st, &ctx, |s| {
                    s.news_msg = None;
                    s.news_talk = Some((url, r));
                });
            });
        }
        Cmd::NewsOf { appid, name } => {
            let (st, ctx) = (st.clone(), ctx.clone());
            spawn_session(async move {
                let list = crate::newsfeed::of_game(appid, &name, 30).await.unwrap_or_default();
                upd(&st, &ctx, |s| {
                    s.news_of.insert(appid, Arc::new(list));
                });
            });
        }
        Cmd::NewsVote { gid, clan, up } => {
            let (client, st, ctx) = (client.clone(), st.clone(), ctx.clone());
            spawn_session(async move {
                let r = match up {
                    None => crate::newsfeed::my_vote(&client, gid).await,
                    Some(up) => crate::newsfeed::vote(&client, gid, clan, up).await,
                };
                upd(&st, &ctx, |s| match r {
                    Ok(v) => drop(s.news_votes.insert(gid, v)),
                    Err(e) if up.is_some() => s.news_msg = Some(e),
                    Err(_) => {}
                });
            });
        }
        Cmd::CommGuide(id) => {
            let (client, st, ctx) = (client.clone(), st.clone(), ctx.clone());
            upd(&st, &ctx, |s| s.comm_msg = Some(tr!("Открываю руководство...", "Opening the guide...").into()));
            spawn_session(async move {
                let r = crate::guides::load_guide(&client, id).await.map(Arc::new);
                upd(&st, &ctx, |s| {
                    s.comm_msg = None;
                    s.comm_guide = Some(r);
                });
            });
        }
        Cmd::Prefs(cmd) => {
            let (client, st, ctx) = (client.clone(), st.clone(), ctx.clone());
            spawn_session(async move {
                let put = crate::steamprefs::run(&client, cmd).await;
                upd(&st, &ctx, |s| {
                    if let Some(e) = put(&mut s.prefs) {
                        s.action_msg = Some(trf!("Не получилось: {e}", "It did not work: {e}"));
                    }
                });
            });
        }
        Cmd::PostStatus(text, app) => {
            let (client, st, ctx, tx) = (client.clone(), st.clone(), ctx.clone(), crate::storewin::ask);
            spawn_session(async move {
                let Some(me) = client.steam_id() else { return };
                let r = crate::feed::post_status(&client, me, &text, app).await;
                if r.is_ok() {
                    tx(crate::storewin::UiReq::Net(Cmd::Feed { start: 0 }));
                }
                upd(&st, &ctx, |s| s.status_posted = Some(r));
            });
        }
        Cmd::ReviewPage(url) => {
            let (client, st, ctx) = (client.clone(), st.clone(), ctx.clone());
            upd(&st, &ctx, |s| s.review_page = Some((url.clone(), None)));
            spawn_session(async move {
                let r = crate::reviewpage::load(&client, &url).await.map(Arc::new);
                // The window may be closed already, or show another review.
                upd(&st, &ctx, |s| {
                    if let Some(p) = s.review_page.as_mut().filter(|p| p.0 == url) {
                        p.1 = Some(r);
                    }
                });
            });
        }
        Cmd::GroupSearch(text, page) => {
            let (client, st, ctx) = (client.clone(), st.clone(), ctx.clone());
            upd(&st, &ctx, |s| s.groups_found = Some((text.clone(), page, None)));
            spawn_session(async move {
                let r = crate::person::find_groups(&client, &text, page).await;
                upd(&st, &ctx, |s| {
                    if let Some(p) = s.groups_found.as_mut().filter(|p| p.0 == text && p.1 == page) {
                        p.2 = Some(r);
                    }
                });
            });
        }
        Cmd::OpenShared(id) => {
            let (client, ctx) = (client.clone(), ctx.clone());
            spawn_session(async move {
                let html = match crate::webapi::web_session(&client).await {
                    Ok(web) => web.get_text(&format!("https://steamcommunity.com/sharedfiles/filedetails/?id={id}&l=english")).await.unwrap_or_default(),
                    Err(_) => String::new(),
                };
                crate::storewin::ask(crate::storewin::UiReq::Shared(id, crate::route::parse_shared(&html)));
                ctx.request_repaint();
            });
        }
        Cmd::OpenVanity(name, tab) => {
            let ctx = ctx.clone();
            spawn_session(async move {
                match crate::social::resolve_vanity(&name).await {
                    Ok(id) => crate::storewin::ask(crate::storewin::UiReq::PersonPage(id, tab)),
                    Err(e) => crate::popup::push(crate::popup::Kind::Info, tr!("Профиль", "Profile"), e),
                }
                ctx.request_repaint();
            });
        }
        Cmd::Hub { key, more } => {
            let (client, st, ctx) = (client.clone(), st.clone(), ctx.clone());
            spawn_session(async move {
                let next = if more { st.locked().hub.next.clone() } else { Vec::new() };
                let r = crate::hub::load(&client, &key, &next).await;
                upd(&st, &ctx, |s| {
                    // Another section was opened meanwhile.
                    if s.hub.key != key {
                        return;
                    }
                    let f = Arc::make_mut(&mut s.hub);
                    f.busy = false;
                    match r {
                        Ok((cards, next)) => {
                            for c in cards {
                                if !f.cards.iter().any(|x| x.url == c.url) {
                                    f.cards.push(c);
                                }
                            }
                            f.next = next;
                        }
                        Err(e) => f.error = Some(e),
                    }
                });
            });
        }
        Cmd::Person { id, tab, page, opt } => {
            let (client, st, ctx) = (client.clone(), st.clone(), ctx.clone());
            spawn_session(async move {
                let r = crate::person::load(&client, id, tab, page, opt).await.map(Arc::new);
                upd(&st, &ctx, |s| {
                    // A few people at a time: the pages are large.
                    if s.person.len() > 24 {
                        s.person.retain(|k, v| k.0 == id || v.is_none());
                        s.person_items.retain(|k, _| k.0 == id);
                    }
                    s.person.insert((id, tab, page, opt), Some(r));
                });
            });
        }
        Cmd::PersonItems { id, app, contexts } => {
            let (client, st, ctx) = (client.clone(), st.clone(), ctx.clone());
            spawn_session(async move {
                let r = crate::person::items(&client, id, app, &contexts).await.map(Arc::new);
                upd(&st, &ctx, |s| {
                    s.person_items.insert((id, app), Some(r));
                });
            });
        }
        Cmd::HubPopular => {
            let (client, st, ctx) = (client.clone(), st.clone(), ctx.clone());
            spawn_session(async move {
                if let Ok(l) = crate::hub::popular(&client).await {
                    upd(&st, &ctx, |s| s.hub_popular = l);
                }
            });
        }
        Cmd::HubFind(q) => {
            let (client, st, ctx) = (client.clone(), st.clone(), ctx.clone());
            spawn_session(async move {
                let l = crate::hub::find(&client, &q).await.unwrap_or_default();
                upd(&st, &ctx, |s| s.hub_found = Some((q, l)));
            });
        }
        Cmd::CommGuideClose => {}
        Cmd::CommGuides { appid, query } => {
            let (client, st, ctx) = (client.clone(), st.clone(), ctx.clone());
            spawn_session(async move {
                let r = crate::guides::load_list(&client, appid, &query).await.map(Arc::new);
                upd(&st, &ctx, |s| s.comm_guides = Some((appid, query, r)));
            });
        }
        Cmd::EventVote(key) => {
            let (client, st, ctx) = (client.clone(), st.clone(), ctx.clone());
            spawn_session(async move {
                if let Err(e) = crate::comments::vote_up(&client, key).await {
                    upd(&st, &ctx, |s| s.action_msg = Some(trf!("Оценка не отправлена: {e}", "Vote not sent: {e}")));
                }
            });
        }
        Cmd::Feed { start } => {
            let (client, st, ctx) = (client.clone(), st.clone(), ctx.clone());
            upd(&st, &ctx, |s| s.feed_busy = true);
            spawn_session(async move {
                let Some(me) = client.steam_id() else { return };
                let r = crate::feed::load_days(&client, me, start, 20).await;
                upd(&st, &ctx, |s| {
                    s.feed_busy = false;
                    match (r, s.feed.take()) {
                        // "Show earlier" - append.
                        (Ok(mut p), Some(Ok(mut old))) if start > 0 => {
                            old.entries.append(&mut p.entries);
                            old.next = p.next;
                            s.feed = Some(Ok(old));
                        }
                        (r, _) => s.feed = Some(r),
                    }
                });
            });
        }
        Cmd::OlderChat(friend) => {
            let before = st.locked().chats.get(&friend).and_then(|c| c.oldest);
            let Some(before) = before else { return };
            let (client, st, ctx) = (client.clone(), st.clone(), ctx.clone());
            upd(&st, &ctx, |s| Arc::make_mut(&mut s.chats).entry(friend).or_default().loading_older = true);
            spawn_session(async move {
                let r = client.chat_history(friend, 50, Some(before)).await;
                upd(&st, &ctx, |s| {
                    let conv = Arc::make_mut(&mut s.chats).entry(friend).or_default();
                    conv.loading_older = false;
                    match r {
                        Ok((msgs, more)) => {
                            if let Some(o) = msgs.iter().map(|m| (m.timestamp, m.ordinal)).min() {
                                conv.oldest = Some(o);
                            }
                            conv.more_history = more && !msgs.is_empty();
                            // They come newest to oldest - prepend to the conversation, in order.
                            let older: Vec<ChatLine> = msgs
                                .into_iter()
                                .rev()
                                .map(|m| ChatLine { from_self: m.from_self, text: m.message, time: m.timestamp as u64, ordinal: m.ordinal, exact: true, reactions: m.reactions })
                                .collect();
                            conv.lines.splice(0..0, older);
                        }
                        Err(e) => conv.error = Some(trf!("Не удалось загрузить: {e:#}", "Could not load: {e:#}")),
                    }
                });
            });
        }
        Cmd::Security => {
            let (client, st, ctx) = (client.clone(), st.clone(), ctx.clone());
            spawn_session(async move {
                let r = crate::sessions::security(&client).await;
                upd(&st, &ctx, |s| s.security = Some(r));
            });
        }
        Cmd::Sessions => {
            let (client, st, ctx) = (client.clone(), st.clone(), ctx.clone());
            spawn_session(async move {
                let r = crate::sessions::load(&client).await;
                upd(&st, &ctx, |s| s.sessions = Some(r));
            });
        }
        Cmd::Licenses => {
            let (client, st, ctx) = (client.clone(), st.clone(), ctx.clone());
            spawn_session(async move {
                if let Ok(v) = crate::refund::load(&client).await {
                    upd(&st, &ctx, |s| s.licenses = Some(v));
                }
            });
        }
        cmd @ (Cmd::ProfileEditLoad
        | Cmd::ProfileEditSave(_)
        | Cmd::PrivacySave(_)
        | Cmd::AvatarUpload(_)
        | Cmd::SetNickname(..)
        | Cmd::ChatReaction { .. }
        | Cmd::CreateChatGroup { .. }

        | Cmd::ReviewLoad(_)
        | Cmd::ReviewSave { .. }
        | Cmd::CreateTopic { .. }
        | Cmd::AwardConfig
        | Cmd::Award { .. }
        | Cmd::WishlistReorder(_)
        | Cmd::CartLoad
        | Cmd::CartAdd { .. }
        | Cmd::CartAddAll(_)
        | Cmd::CartRemove(_)
        | Cmd::CartFor { .. }
        | Cmd::AppPackages(_)
        | Cmd::Curators(_)
        | Cmd::FamilyDo(_)
        | Cmd::AddFree(..)
        | Cmd::LookLoad
        | Cmd::LookSet(_)
        | Cmd::ShowcasesLoad
        | Cmd::ShowcasesSave(_)
        | Cmd::WsVote { .. }
        | Cmd::WsFavorite { .. }) => {
            let (client, st, ctx) = (client.clone(), st.clone(), ctx.clone());
            spawn_session(async move { second_plan(&client, cmd, &st, &ctx).await });
        }

        Cmd::Coplay => {
            let (client, st, ctx) = (client.clone(), st.clone(), ctx.clone());
            spawn_session(async move {
                let r = match client.steam_id() {
                    Some(me) => crate::coplay::load(&client, me).await,
                    None => Err(tr!("нет входа", "not logged in").into()),
                };
                upd(&st, &ctx, |s| s.coplay = Some(r));
            });
        }
        Cmd::WalletHistory => {
            let (client, st, ctx) = (client.clone(), st.clone(), ctx.clone());
            spawn_session(async move {
                let r = crate::wallet::load(&client).await;
                upd(&st, &ctx, |s| s.wallet_history = Some(r));
            });
        }
        Cmd::ChatGroups => {
            let (client, st, ctx) = (client.clone(), st.clone(), ctx.clone());
            spawn_session(async move {
                let r = client.my_chat_groups().await.map_err(|e| format!("{e:#}"));
                // Like an open chat window in Steam: otherwise channel history may not be returned.
                if let Ok(g) = &r {
                    let _ = client.activate_chat_groups(&g.iter().map(|x| x.group_id).collect::<Vec<_>>()).await;
                }
                upd(&st, &ctx, |s| s.chat_groups = Some(r));
            });
        }
        Cmd::GroupMessages { group, chat } => {
            let (client, st, ctx) = (client.clone(), st.clone(), ctx.clone());
            spawn_session(async move {
                let r = client.group_messages(group, chat, 60).await.map_err(|e| format!("{e:#}"));
                upd(&st, &ctx, |s| {
                    // A failed refresh does not wipe already shown messages.
                    if r.is_ok() || !matches!(s.group_messages.get(&(group, chat)), Some(Ok(_))) {
                        s.group_messages.insert((group, chat), r);
                    }
                });
            });
        }
        Cmd::GroupInviteLink(group) => {
            let (client, st, ctx) = (client.clone(), st.clone(), ctx.clone());
            spawn_session(async move {
                // A link valid for a week, as Steam offers by default.
                let r = crate::webapi::post(&client, "IChatRoomService/CreateInviteLink/v1", &[("chat_group_id", group.to_string()), ("seconds_valid", (7 * 24 * 3600).to_string())])
                    .await
                    .and_then(|v| v["invite_code"].as_str().filter(|c| !c.is_empty()).map(|c| format!("https://s.team/chat/{c}")).ok_or_else(|| tr!("Steam не создал ссылку", "Steam did not make a link").to_string()));
                upd(&st, &ctx, |s| s.group_link = Some((group, r)));
            });
        }
        Cmd::GroupLeave(group) => {
            let (client, st, ctx) = (client.clone(), st.clone(), ctx.clone());
            spawn_session(async move {
                let r = crate::webapi::post(&client, "IChatRoomService/LeaveChatRoomGroup/v1", &[("chat_group_id", group.to_string())]).await;
                upd(&st, &ctx, |s| {
                    match &r {
                        Ok(_) => {
                            if let Some(Ok(list)) = s.chat_groups.as_mut() {
                                list.retain(|g| g.group_id != group);
                            }
                            s.action_msg = Some(tr!("Вы покинули группу.", "You left the group.").into());
                        }
                        Err(e) => s.action_msg = Some(trf!("Не получилось: {e}", "It did not work: {e}")),
                    }
                });
            });
        }
        Cmd::GroupSend { group, chat, text } => {
            let (client, st, ctx) = (client.clone(), st.clone(), ctx.clone());
            spawn_session(async move {
                let r = client.send_group_message(group, chat, &text).await;
                let fresh = client.group_messages(group, chat, 60).await.map_err(|e| format!("{e:#}"));
                upd(&st, &ctx, |s| {
                    s.group_error = r.err().map(|e| trf!("Не отправлено: {e:#}", "Not sent: {e:#}"));
                    if fresh.is_ok() {
                        s.group_messages.insert((group, chat), fresh);
                    }
                });
            });
        }
        Cmd::AccountInfo => {
            let country = client.ip_country().map(str::to_string);
            upd(st, ctx, |s| s.ip_country = country);
        }
        Cmd::UserGames(uid) => {
            let (client, st, ctx) = (client.clone(), st.clone(), ctx.clone());
            spawn_session(async move {
                let r = crate::webapi::get(
                    &client,
                    "IPlayerService/GetOwnedGames/v1",
                    &[("steamid", uid.to_string()), ("include_appinfo", "1".into()), ("include_played_free_games", "1".into())],
                )
                .await
                .and_then(|v| {
                    let games = v["games"].as_array().cloned();
                    match games {
                        None => Err(tr!("Список игр скрыт настройками приватности", "The games list is hidden by privacy settings").to_string()),
                        Some(g) => {
                            let mut list: Vec<(u32, String, u32)> = g
                                .iter()
                                .filter_map(|x| Some((x["appid"].as_u64()? as u32, x["name"].as_str().unwrap_or("").to_string(), x["playtime_forever"].as_u64().unwrap_or(0) as u32)))
                                .collect();
                            list.sort_by(|a, b| b.2.cmp(&a.2));
                            Ok(list)
                        }
                    }
                });
                upd(&st, &ctx, |s| {
                    s.user_games.insert(uid, r);
                });
            });
        }
        Cmd::DeleteShot { id, appid } => {
            let (client, st, ctx) = (client.clone(), st.clone(), ctx.clone());
            spawn_session(async move {
                let r = crate::webapi::post(&client, "IPublishedFileService/Delete/v1", &[("publishedfileid", id.to_string()), ("appid", appid.to_string())]).await;
                upd(&st, &ctx, |s| {
                    match &r {
                        Ok(_) => {
                            // Out of the shown list right away (Steam's list is asked again on the next visit).
                            if let Some(Ok((_, total, list))) = s.cloud_shots.as_mut() {
                                list.retain(|x| x.id != id);
                                *total = total.saturating_sub(1);
                            }
                            s.action_msg = Some(tr!("Скриншот удален из Steam.", "The screenshot was deleted from Steam.").into());
                        }
                        Err(e) => s.action_msg = Some(trf!("Скриншот не удален: {e}", "The screenshot was not deleted: {e}")),
                    }
                });
            });
        }
        Cmd::DllCall(call) => {
            let (client, st) = (client.clone(), st.clone());
            tokio::spawn(async move {
                crate::steamdll::answer(&client, &st, *call).await;
            });
        }
        Cmd::DllGameClosed(left) => {
            let client = client.clone();
            tokio::spawn(async move {
                crate::steamdll::games_played(&client, &left).await;
            });
        }
        Cmd::SupportTickets => {
            let (client, st, ctx) = (client.clone(), st.clone(), ctx.clone());
            spawn_session(async move {
                let r = crate::support::load_tickets(&client).await;
                upd(&st, &ctx, |s| s.support_tickets = Some(r));
            });
        }
        Cmd::OwnGame => {
            let client = client.clone();
            spawn_session(async move {
                let _ = client.ask_own_game().await;
            });
        }
        Cmd::InviteToGame(friend, app, lobby, connect) => {
            let (client, st, ctx) = (client.clone(), st.clone(), ctx.clone());
            spawn_session(async move {
                let r = client.invite_to_game(friend, app, lobby, &connect).await;
                upd(&st, &ctx, |s| {
                    s.action_msg = Some(match r {
                        Ok(()) => tr!("Приглашение отправлено.", "Invitation sent.").into(),
                        Err(e) => trf!("Не получилось: {}", "It did not work: {}", es(e)),
                    })
                });
            });
        }
        Cmd::BetaCode(appid, code) => {
            let (client, st, ctx) = (client.clone(), st.clone(), ctx.clone());
            spawn_session(async move {
                let r = client.check_beta_code(appid, &code).await.map_err(es);
                upd(&st, &ctx, |s| s.props.entry(appid).or_default().beta_code = Some(r));
            });
        }
        Cmd::BroadcastWatch(turn, id) => {
            spawn_session(crate::broadcast::watch(client.clone(), ctx.clone(), turn, id));
        }
        Cmd::BroadcastSay(chat, message) => {
            let (client, st, ctx) = (client.clone(), st.clone(), ctx.clone());
            spawn_session(async move {
                let instance = SESSION_GEN.load(Ordering::Relaxed) as u32 ^ std::process::id();
                if let Err(e) = crate::broadcast::say(&client, chat, message, instance).await {
                    upd(&st, &ctx, |s| s.action_msg = Some(e));
                }
            });
        }
        Cmd::SupportPage(url) => {
            let (client, st, ctx) = (client.clone(), st.clone(), ctx.clone());
            spawn_session(async move {
                let r = crate::support::load_page(&client, &url).await;
                upd(&st, &ctx, |s| {
                    Arc::make_mut(&mut s.support_pages).insert(url, r);
                });
            });
        }
        Cmd::SupportMessages(url) => {
            let (client, st, ctx) = (client.clone(), st.clone(), ctx.clone());
            spawn_session(async move {
                let r = crate::support::load_messages(&client, &url).await;
                upd(&st, &ctx, |s| {
                    s.support_messages.insert(url, r);
                });
            });
        }
        Cmd::ShotCaption { id, appid, caption } => {
            let (client, st, ctx) = (client.clone(), st.clone(), ctx.clone());
            spawn_session(async move {
                let r = crate::webapi::post(&client, "IPublishedFileService/Update/v1", &[("publishedfileid", id.to_string()), ("appid", appid.to_string()), ("title", caption.clone())]).await;
                upd(&st, &ctx, |s| match &r {
                    Ok(_) => {
                        if let Some(Ok((_, _, list))) = s.cloud_shots.as_mut() {
                            if let Some(x) = list.iter_mut().find(|x| x.id == id) {
                                x.caption = caption.clone();
                            }
                        }
                        s.action_msg = Some(tr!("Подпись сохранена.", "The caption was saved.").into());
                    }
                    Err(e) => s.action_msg = Some(trf!("Подпись не сохранена: {e}", "The caption was not saved: {e}")),
                });
            });
        }
        Cmd::CloudShots { appid, page } => {
            let (client, st, ctx) = (client.clone(), st.clone(), ctx.clone());
            upd(&st, &ctx, |s| s.cloud_shots_busy = true);
            spawn_session(async move {
                let r = client.user_screenshots(client.steam_id().unwrap_or(0), appid, page, 50).await.map_err(es);
                upd(&st, &ctx, |s| {
                    s.cloud_shots_busy = false;
                    s.cloud_shots = Some(match r {
                        // Next page of the same filter - append.
                        Ok((total, v)) => match s.cloud_shots.take() {
                            Some(Ok((a, _, mut old))) if a == appid && page > 1 => {
                                // An empty page: there is nothing more, whatever the total says.
                                let total = if v.is_empty() { old.len() as u32 } else { total };
                                old.extend(v);
                                s.cloud_shots_page = page;
                                Ok((appid, total, old))
                            }
                            _ => {
                                s.cloud_shots_page = page;
                                Ok((appid, total, v))
                            }
                        },
                        Err(e) => Err(e),
                    });
                });
            });
        }
        Cmd::LoadChatEffects => {
            // Room effects: the client's own list knows them; the inventory (753/6) is only the spare way:
            // type "Winter Sale Event 2019 Chat Effect", name "Confetti".
            let (client, st, ctx) = (client.clone(), st.clone(), ctx.clone());
            spawn_session(async move {
                if let Ok(items) = client.chat_items().await {
                    upd(&st, &ctx, |s| {
                        s.chat_effects = Some(items.effects);
                        s.emoticons = Some((items.emoticons, items.stickers));
                    });
                    return;
                }
                let Ok(web) = crate::webapi::web_session(&client).await else { return };
                let Ok(items) = steam::steam_client::inventory_via_lang(&web, 753, 6, "english").await else {
                    return;
                };
                let mut v: Vec<String> = items
                    .into_iter()
                    .filter(|i| i.item_type.to_lowercase().contains("chat effect"))
                    .map(|i| crate::effects::from_item_name(&i.name))
                    .collect();
                v.sort();
                v.dedup();
                upd(&st, &ctx, |s| {
                    for e in &s.bought_effects {
                        if !v.contains(e) {
                            v.push(e.clone());
                        }
                    }
                    v.sort();
                    s.chat_effects = Some(v);
                });
            });
        }
        Cmd::SendImage { to, path } => {
            let (client, st, ctx) = (client.clone(), st.clone(), ctx.clone());
            spawn_session(async move {
                let set_status = |v: Option<String>, err: Option<String>| {
                    upd(&st, &ctx, |s| {
                        let c = Arc::make_mut(&mut s.chats).entry(to).or_default();
                        c.status = v;
                        if err.is_some() {
                            c.error = err;
                        }
                    })
                };
                set_status(Some(tr!("Отправляю картинку...", "Sending the image...").into()), None);
                let prepared = tokio::task::spawn_blocking(move || prepare_image(&path))
                    .await
                    .unwrap_or_else(|e| Err(e.to_string()));
                let (bytes, ext, w, h) = match prepared {
                    Ok(p) => p,
                    Err(e) => return set_status(None, Some(e)),
                };
                let url = match client.upload_chat_image(to, bytes, ext, (w, h)).await {
                    Ok(u) => u,
                    Err(e) => return set_status(None, Some(trf!("Картинка не отправлена: {e:#}", "Image not sent: {e:#}"))),
                };
                // It seems that on upload confirmation Steam posts the image to the chat itself.
                // Check: if it is not in the history, send the message ourselves.
                tokio::time::sleep(Duration::from_millis(1500)).await;
                let posted = client
                    .chat_history(to, 5, None)
                    .await
                    .map(|(m, _)| m.iter().any(|m| m.message.contains(&url)))
                    .unwrap_or(false);
                if !posted {
                    let bb = format!("[img src={url} width={w} height={h}][url={url}]{url}[/url][/img]");
                    if let Err(e) = client.send_chat_message(to, bb).await {
                        return set_status(None, Some(trf!("Картинка загружена, но не отправлена: {e:#}", "Image uploaded but not sent: {e:#}")));
                    }
                }
                reload_history(&client, to, &st, &ctx).await;
                set_status(None, None);
            });
        }
        Cmd::Logout => {
            PROBE_GEN.fetch_add(1, Ordering::Relaxed); // the previous login's connection check is no longer needed
            SESSION_GEN.fetch_add(1, Ordering::Relaxed); // tasks of the previous login no longer write anything
            crate::launchopts::set_account(0);
            crate::webapi::clear_token();
            let _ = client.logout().await;
            upd(st, ctx, |s| {
                // A running download or file check stops: it belonged to this login.
                if let Some(i) = s.install.as_ref() {
                    i.abort.store(true, Ordering::Relaxed);
                }
                *s = NetState {
                    need_login: true,
                    message: tr!("Вы вышли из аккаунта.", "You logged out.").into(),
                    ..Default::default()
                };
            });
        }
    }
}

async fn logged_in(client: &mut SteamClient, session: SessionState, st: &Shared, ctx: &egui::Context) {
    // The login (AccountName), not the display name: accounts.rs finds the account in Steam's
    // loginusers.vdf by it. The display name is only a fallback when the login is unknown.
    let name = session
        .account_name
        .clone()
        .or(session.persona_name.clone())
        .unwrap_or_else(|| "?".into());
    let roster = Arc::new(RwLock::new(Roster::new()));
    let my_id = client.steam_id();
    // Launch options and shortcuts go to this account's Steam folder (several accounts on one PC).
    crate::launchopts::set_account(my_id.unwrap_or(0));
    crate::webapi::clear_token();
    // New login: tasks of the previous login no longer write anything (spawn_session, chat listener).
    SESSION_GEN.fetch_add(1, Ordering::Relaxed);
    upd(st, ctx, |s| {
        // Another account than before (for example "Sign in again" after a lost connection): nothing
        // of the previous one may stay - purchase history, profile settings, inventory, store state.
        // Only what does not belong to an account is kept: a running download and game names.
        if s.my_id.is_some() && s.my_id != my_id {
            let fresh = NetState {
                install: s.install.take(),
                app_names: s.app_names.clone(),
                ..Default::default()
            };
            *s = fresh;
        }
        s.account = Some(name);
        s.need_login = false;
        s.offline = false;
        s.stay_offline = false;
        s.roster = roster.clone();
        s.my_id = my_id;
        Arc::make_mut(&mut s.chats).clear();
    });
    let saved = steam::core::config::session_is_saved();
    upd(st, ctx, |s| s.session_saved = Some(saved));
    if !saved {
        crate::popup::push(
            crate::popup::Kind::Info,
            tr!("Вход не сохранен", "Login not saved"),
            tr!("Хранилище ключей Windows недоступно, а без него вход не зашифровать. При следующем запуске войти придется заново.", "The Windows key storage is unavailable, and without it the login cannot be encrypted. You will have to log in again at the next start."),
        );
    }
    start_social(client, roster, st, ctx);
    start_link_probe(st, ctx);
    {
        let (client, st, ctx) = (client.clone(), st.clone(), ctx.clone());
        spawn_session(async move {
            let put = crate::steamprefs::run(&client, crate::steamprefs::PrefCmd::Load).await;
            upd(&st, &ctx, |s| {
                put(&mut s.prefs);
            });
        });
    }
    load_owned(client, st, ctx).await;
}

/// Merge the loaded chat history with what is already on screen: the history is the base, and
/// lines missing from it that are not older than its last message (received or sent
/// while the history loaded) are appended.
/// A line with a server identity (exact) is a duplicate only of the history line with the same
/// direction, time and ordinal: two separate "yes" are two messages even within one second.
/// Only a line with a local fallback time (Steam sent no time) is matched by direction, text and
/// a time within SAME_MESSAGE_SECS. Each history line covers at most one on-screen line.
const SAME_MESSAGE_SECS: u64 = 2;

/// Connection check session number: a new login stops the check of the previous session.
static PROBE_GEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Login number: background tasks of the previous login (chat messages) no longer write anything
/// after a logout or a new login.
static SESSION_GEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

tokio::task_local! {
    /// Login number under which a background task was started (see spawn_session).
    static TASK_SESSION: u64;
}

/// Start a background task bound to the current login: if while it runs the user
/// logs out or into another account, its writes to NetState are discarded (upd). This way a response
/// for the previous account (family, recent games, profile...) does not reach the new one.
pub(crate) fn spawn_session<F>(fut: F) -> tokio::task::JoinHandle<F::Output>
where
    F: std::future::Future + Send + 'static,
    F::Output: Send + 'static,
{
    // A task started from another login task gets the PARENT's number (task-local is not
    // inherited by itself): otherwise a subtask started after the account switch would write its response.
    let gen = TASK_SESSION.try_with(|g| *g).unwrap_or_else(|_| SESSION_GEN.load(Ordering::Relaxed));
    tokio::spawn(TASK_SESSION.scope(gen, fut))
}

/// State lock, if the code is not running in a previous-login task (otherwise None - the response is stale).
/// The check is under the lock: a new login changes the login number before writing its state, and the write
/// waits for the same lock, so a stale response cannot land on top of a new one.
pub(crate) fn lock_current(st: &Shared) -> Option<NetGuard<'_>> {
    let g = st.locked();
    (!stale_task()).then_some(g)
}

/// Whether the code runs in a previous-login task.
pub(crate) fn stale_task() -> bool {
    TASK_SESSION.try_with(|g| *g != SESSION_GEN.load(Ordering::Relaxed)).unwrap_or(false)
}

fn set_install(st: &Shared, ctx: &egui::Context, f: impl FnOnce(&mut Install)) {
    upd(st, ctx, |s| {
        if let Some(i) = s.install.as_mut() {
            f(i);
        }
    });
}

pub fn fmt_bytes(b: u64) -> String {
    let b = b as f64;
    const MB: f64 = 1024.0 * 1024.0;
    if b >= 1024.0 * MB {
        trf!("{:.2} ГБ", "{:.2} GB", b / 1024.0 / MB)
    } else if b >= MB {
        trf!("{:.1} МБ", "{:.1} MB", b / MB)
    } else {
        trf!("{:.0} КБ", "{:.0} KB", b / 1024.0)
    }
}

/// Is there enough space: the game needs `disk_size`, `already` is downloaded (resuming an install
/// needs no space for it), `free` is free (None - could not be determined, do not block).
pub(crate) fn space_error(disk_size: u64, already: u64, free: Option<u64>) -> Option<String> {
    let free = free?;
    let need = disk_size.saturating_sub(already);
    (need > free).then(|| trf!("Не хватает места на диске: нужно {}, свободно {}.", "Not enough disk space: {} needed, {} free.", fmt_bytes(need), fmt_bytes(free)))
}

/// An error (anyhow) into text with causes.
fn es<E: std::fmt::Display>(e: E) -> String {
    format!("{e:#}")
}


/// After writing or deleting: say how it went and show the first page of the thread again.
async fn thread_done(client: &SteamClient, st: &Shared, ctx: &egui::Context, key: crate::comments::Key, r: Result<(), String>, ok: &str) {
    let fresh = crate::comments::load(client, key, 0).await.map(Arc::new);
    upd(st, ctx, |s| {
        s.thread_msg = Some((key, r.map(|()| ok.to_string())));
        s.threads.insert(key, fresh);
    });
}
