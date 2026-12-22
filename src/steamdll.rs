//! Experimental: Vaporust's own steamclient for games started without Steam.
//!
//! A game's steam_api64.dll does not talk to Steam: it loads the steamclient DLL named in
//! HKCU\Software\Valve\Steam\ActiveProcess (SteamClientDll64), checks that the process in `pid` is
//! alive and asks it for the signed-in user, stats, achievements... For a "launch without Steam" with
//! this switch on, Vaporust points that value at vaporust_steamclient64.dll (vendor/steamclient,
//! adapted from SteamInRust, MIT), sets `pid` to itself, starts the game with VAPORUST_IPC=<pipe>|<token>
//! and answers the DLL here over a named pipe, from its own connection to Steam. The DLL path goes
//! back 20 seconds after the game connected (a launcher starts the game itself later; 5 minutes if
//! nothing connected), the rest when the game or Vaporust closes; a crash is repaired at the next
//! start (repair_registry). Games with anti-cheat never use it.
//!
//! Answered: the account, owned apps and DLC, language, friends (with their game, lobby and rich
//! presence, also when they change during the game), stats and achievements (read and
//! store), current players, avatars, global achievement percentages, ISteamHTTP. Playtime: while the
//! game runs, Vaporust tells Steam "playing <game>" (only when the real Steam is closed, so the two
//! sessions never both play). Not answered yet: auth tickets, lobbies, P2P, Workshop, leaderboards,
//! inventory - games that need them get an error, as without Steam.
//! The app side follows SteamInRust's crates/client/src/ipc.rs (MIT).

#[path = "../vendor/steamclient/src/protocol.rs"]
#[allow(dead_code)]
pub mod protocol;

use aurelia::steam_client::SteamClient;
use protocol::{Achievement, Reply, Request, Stat, Stats};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

/// A game's request, answered by the network thread (net::Cmd::DllCall).
pub struct Call {
    pub appid: u32,
    pub install_dir: PathBuf,
    pub req: Request,
    pub reply: tokio::sync::oneshot::Sender<Reply>,
}

struct Slot {
    appid: u32,
    install_dir: PathBuf,
    connected: bool,
    /// Processes of this launch that loaded our DLL (a launcher and the game it starts).
    procs: HashMap<u32, Proc>,
    /// When the last new process connected.
    last_new: Instant,
}

/// One process of a launch: friends in the same game it was already told about.
#[derive(Default)]
struct Proc {
    told: HashMap<u64, protocol::Friend>,
}

/// How long the DLL path stays in the registry after the last process of a launch connected: a game's
/// launcher connects first, the game itself some seconds later. With two processes the game is there.
const LOADED_GRACE: Duration = Duration::from_secs(20);
const NEXT_GRACE: Duration = Duration::from_secs(8);

/// Nothing else of this launch will load the DLL any more.
fn settled(procs: usize, since_last: Duration) -> bool {
    since_last >= if procs >= 2 { NEXT_GRACE } else { LOADED_GRACE }
}

/// The friends list of the signed-in account (for games that wait for changes).
static ROSTER: Mutex<Option<Arc<RwLock<aurelia::steam_client::Roster>>>> = Mutex::new(None);

struct Server {
    pipe: String,
    tokens: Arc<Mutex<HashMap<String, Slot>>>,
}

static SERVER: Mutex<Option<Server>> = Mutex::new(None);
static TX: Mutex<Option<tokio::sync::mpsc::UnboundedSender<crate::net::Cmd>>> = Mutex::new(None);
/// The DLL file next to vaporust.exe.
pub const DLL_NAME: &str = "vaporust_steamclient64.dll";

pub fn init(tx: tokio::sync::mpsc::UnboundedSender<crate::net::Cmd>) {
    *TX.lock().unwrap() = Some(tx);
}

pub fn dll_path() -> Option<PathBuf> {
    let p = std::env::current_exe().ok()?.parent()?.join(DLL_NAME);
    p.is_file().then_some(p)
}

/// Some games (Monster Hunter Wilds) load `steamclient64.dll` by its bare name instead of the registry
/// path. For them a copy under that name lies in a folder of its own, first on the game's PATH.
pub fn bare_name_dir() -> Option<PathBuf> {
    let dll = std::fs::read(dll_path()?).ok()?;
    let dir = crate::local::state_dir()?.join("steamclient");
    let copy = dir.join("steamclient64.dll");
    if std::fs::read(&copy).ok().as_deref() != Some(&dll[..]) {
        std::fs::create_dir_all(&dir).ok()?;
        // A game that runs right now holds the old copy: then this launch goes without.
        crate::util::write_atomic(&copy, &dll).ok()?;
    }
    Some(dir)
}

/// PATH with `dir` in front of the entries of `old`.
pub fn path_with(dir: &Path, old: Option<&std::ffi::OsStr>) -> Option<std::ffi::OsString> {
    let rest = old.map(|o| std::env::split_paths(o).collect::<Vec<_>>()).unwrap_or_default();
    std::env::join_paths(std::iter::once(dir.to_path_buf()).chain(rest)).ok()
}

fn runtime() -> &'static tokio::runtime::Runtime {
    static RT: std::sync::OnceLock<tokio::runtime::Runtime> = std::sync::OnceLock::new();
    RT.get_or_init(|| tokio::runtime::Builder::new_multi_thread().worker_threads(1).thread_name("steamclient-pipe").enable_all().build().expect("pipe runtime"))
}

fn random_hex() -> String {
    let b: [u8; 16] = rand::random();
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// Why this game cannot use the own steamclient (None - it can).
pub fn unsuitable(dir: &Path, exe: &Path) -> Option<String> {
    if dll_path().is_none() {
        return Some(trf!("рядом с vaporust.exe нет файла {DLL_NAME}", "there is no {DLL_NAME} next to vaporust.exe"));
    }
    if crate::local::steam_running() {
        return Some(tr!("открыт настоящий Steam", "the real Steam is open").into());
    }
    if !crate::updater::exe_is_x64(exe) {
        return Some(tr!("игра 32-битная (пока поддерживаются только 64-битные)", "the game is 32-bit (only 64-bit games are supported yet)").into());
    }
    let ac = aurelia::compat::anticheat::detect(dir);
    if !ac.is_empty() {
        return Some(tr!("у игры есть античит", "the game has an anti-cheat").into());
    }
    None
}

/// Register a launch: the pipe and token for the game's environment (VAPORUST_IPC).
pub fn register(appid: u32, install_dir: &Path) -> (String, String) {
    let mut g = SERVER.lock().unwrap();
    let s = g.get_or_insert_with(|| {
        let pipe = format!(r"\\.\pipe\vaporust-{}-{}", std::process::id(), random_hex());
        let tokens: Arc<Mutex<HashMap<String, Slot>>> = Default::default();
        runtime().spawn(accept(pipe.clone(), tokens.clone()));
        Server { pipe, tokens }
    });
    let token = random_hex();
    s.tokens.lock().unwrap().insert(token.clone(), Slot { appid, install_dir: install_dir.to_path_buf(), connected: false, procs: HashMap::new(), last_new: Instant::now() });
    (format!("{}|{}", s.pipe, token), token)
}

/// The game closed: forget its token, put the registry back, stop "playing" it.
fn finished(token: &str) {
    if let Some(s) = SERVER.lock().unwrap().as_ref() {
        s.tokens.lock().unwrap().remove(token);
    }
    swap_exited(token);
    if let Some(tx) = TX.lock().unwrap().as_ref() {
        let _ = tx.send(crate::net::Cmd::DllGameClosed(playing()));
    }
}

/// The running games that connected to us.
fn playing() -> Vec<u32> {
    let server = SERVER.lock().unwrap();
    let Some(s) = server.as_ref() else { return Vec::new() };
    let mut ids: Vec<u32> = s.tokens.lock().unwrap().values().filter(|s| s.connected).map(|s| s.appid).collect();
    ids.sort_unstable();
    ids.dedup();
    ids
}

async fn accept(name: String, tokens: Arc<Mutex<HashMap<String, Slot>>>) {
    use tokio::net::windows::named_pipe::ServerOptions;
    let mut first = true;
    loop {
        let server = match ServerOptions::new().first_pipe_instance(first).reject_remote_clients(true).create(&name) {
            Ok(s) => s,
            Err(e) => {
                crate::errlog::write("steamclient", &format!("pipe: {e}"));
                tokio::time::sleep(std::time::Duration::from_secs(1)).await;
                continue;
            }
        };
        first = false;
        if server.connect().await.is_err() {
            continue;
        }
        tokio::spawn(serve_one(server, tokens.clone()));
    }
}

async fn serve_one(pipe: tokio::net::windows::named_pipe::NamedPipeServer, tokens: Arc<Mutex<HashMap<String, Slot>>>) {
    use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
    let (r, mut w) = tokio::io::split(pipe);
    let mut line = String::new();
    // Room for a file a game uploads over ISteamHTTP.
    let mut reader = BufReader::new(r).take(32 << 20);
    let read = tokio::time::timeout(Duration::from_secs(10), reader.read_line(&mut line)).await;
    let reply = match (read, serde_json::from_str::<protocol::Envelope>(line.trim())) {
        (Ok(Ok(_)), Ok(env)) => {
            let slot = {
                let mut t = tokens.lock().unwrap();
                t.get_mut(&env.token).map(|s| {
                    s.connected = true;
                    // Children come and go: a sane limit for what is remembered.
                    let new = !s.procs.contains_key(&env.pid) && s.procs.len() < 64;
                    if new {
                        s.procs.insert(env.pid, Proc::default());
                        s.last_new = Instant::now();
                    }
                    (s.appid, s.install_dir.clone(), new)
                })
            };
            match slot {
                None => Reply::Err { message: "unknown launch".into() },
                Some((appid, dir, new)) => {
                    if new {
                        // A process loaded our DLL: Valve's path goes back once no other one follows.
                        tokio::spawn(settle_later(env.token.clone(), tokens.clone()));
                    }
                    if matches!(env.req, Request::Poll) {
                        poll(&env.token, env.pid, &tokens).await
                    } else {
                        let (rtx, rrx) = tokio::sync::oneshot::channel();
                        let sent = TX.lock().unwrap().as_ref().is_some_and(|tx| tx.send(crate::net::Cmd::DllCall(Box::new(Call { appid, install_dir: dir, req: env.req, reply: rtx }))).is_ok());
                        if !sent {
                            Reply::Err { message: "Vaporust is closing".into() }
                        } else {
                            match tokio::time::timeout(Duration::from_secs(40), rrx).await {
                                Ok(Ok(r)) => r,
                                _ => Reply::Err { message: "Vaporust did not answer".into() },
                            }
                        }
                    }
                }
            }
        }
        _ => Reply::Err { message: "bad request".into() },
    };
    if let Ok(mut out) = serde_json::to_string(&reply) {
        out.push('\n');
        let _ = w.write_all(out.as_bytes()).await;
        let _ = w.flush().await;
    }
}

async fn settle_later(token: String, tokens: Arc<Mutex<HashMap<String, Slot>>>) {
    for wait in [NEXT_GRACE, LOADED_GRACE - NEXT_GRACE] {
        tokio::time::sleep(wait).await;
        let done = tokens.lock().unwrap().get(&token).is_some_and(|s| settled(s.procs.len(), s.last_new.elapsed()));
        if done {
            swap_loaded(&token);
            return;
        }
    }
}

/// A game waits for news: friends who play the same game and changed (lobby, server, rich presence, left
/// the game). Answered at once when there are some, otherwise after 20 seconds, as an idle Steam would.
async fn poll(token: &str, pid: u32, tokens: &Mutex<HashMap<String, Slot>>) -> Reply {
    for _ in 0..10 {
        {
            let mut t = tokens.lock().unwrap();
            let Some(slot) = t.get_mut(token) else { break };
            let appid = slot.appid;
            let roster = ROSTER.lock().unwrap().clone();
            if let (Some(p), Some(roster)) = (slot.procs.get_mut(&pid), roster) {
                let changed = roster.read().map(|r| news(&mut p.told, appid, &r)).unwrap_or_default();
                if !changed.is_empty() {
                    return Reply::Events { events: changed.into_iter().map(protocol::GameEvent::FriendChanged).collect() };
                }
            }
        }
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
    Reply::Events { events: Vec::new() }
}

/// Friends in this game that changed since the last call, and those who left it.
fn news(told: &mut HashMap<u64, protocol::Friend>, appid: u32, roster: &aurelia::steam_client::Roster) -> Vec<protocol::Friend> {
    let mut out = Vec::new();
    for f in roster.values().filter(|f| is_person(f)) {
        if f.game_app_id != Some(appid) && !told.contains_key(&f.steam_id) {
            continue;
        }
        let now = friend_info(f);
        if told.get(&f.steam_id) == Some(&now) {
            continue;
        }
        if now.game == appid {
            told.insert(now.steam_id, now.clone());
        } else {
            told.remove(&now.steam_id);
        }
        out.push(now);
    }
    out
}

/// Not a Steam group.
fn is_person(f: &aurelia::steam_client::Friend) -> bool {
    (f.steam_id >> 52) & 0xF == 1
}

fn friend_info(f: &aurelia::steam_client::Friend) -> protocol::Friend {
    let join = f.join.as_ref();
    protocol::Friend {
        steam_id: f.steam_id,
        name: f.persona_name.clone().unwrap_or_default(),
        state: f.persona_state.unwrap_or(0),
        relationship: f.relationship,
        game: f.game_app_id.unwrap_or(0),
        lobby: f.game_lobby_id.unwrap_or(0),
        server_ip: join.map_or(0, |j| j.server_ip),
        server_port: join.map_or(0, |j| j.server_port),
        rich: join.map(|j| j.rich.clone()).unwrap_or_default(),
    }
}

// ---------- Answers (network thread) ----------

fn unsupported(what: &str) -> Reply {
    Reply::Err { message: format!("{what}: not supported by Vaporust yet") }
}

pub async fn answer(c: &SteamClient, st: &crate::net::SharedNet, call: Call) {
    let appid = call.appid;
    let reply = match call.req {
        Request::Hello => hello(c, st, appid, &call.install_dir).await,
        Request::UserStats { steam_id } => Reply::Stats { result: user_stats(c, appid, steam_id).await },
        Request::StoreStats { stats, crc, reset } => {
            let (eresult, crc) = store_stats(c, appid, &stats, crc, reset).await;
            Reply::Stored { eresult, crc }
        }
        Request::RichPresence { pairs } => {
            rich_presence(c, &pairs).await;
            Reply::Ok
        }
        Request::CurrentPlayers => Reply::Players { count: c.current_players(appid).await.ok().map(|n| n as i32) },
        Request::GlobalPercentages => Reply::Percentages { list: global_percentages(c, appid).await },
        Request::Avatar { steam_id, size } => {
            let hash = {
                let n = st.lock().unwrap();
                let friend = n.roster.read().ok().and_then(|r| r.get(&steam_id).and_then(|f| f.avatar_hash.clone()));
                // The player is not in the friends list: from the profile.
                friend.or_else(|| match n.profiles.get(&steam_id) {
                    Some(Ok(p)) => p.avatar_url.as_deref().and_then(avatar_hash),
                    _ => None,
                })
            };
            match hash {
                Some(h) => match tokio::task::spawn_blocking(move || avatar(&h, size)).await.ok().flatten() {
                    Some((width, height, rgba)) => Reply::Image { width, height, rgba },
                    None => Reply::Err { message: "no avatar".into() },
                },
                None => Reply::Err { message: "no avatar".into() },
            }
        }
        Request::Http { method, url, headers, params, body, timeout_ms } => {
            tokio::task::spawn_blocking(move || http_request(method, &url, &headers, &params, body, timeout_ms)).await.unwrap_or(Reply::HttpDone { status: 0, headers: Vec::new(), body: Vec::new(), timed_out: false })
        }
        Request::Overlay { .. } | Request::GameInvite { .. } => Reply::Ok,
        Request::AuthTicket { .. } | Request::AuthTicketWait { .. } | Request::EncryptedTicket { .. } | Request::BeginAuth { .. } => unsupported("auth tickets"),
        Request::LobbyCreate { .. } | Request::LobbyJoin { .. } | Request::LobbyList { .. } => unsupported("lobbies"),
        _ => unsupported("this Steam feature"),
    };
    let _ = call.reply.send(reply);
}

async fn hello(c: &SteamClient, st: &crate::net::SharedNet, appid: u32, dir: &Path) -> Reply {
    let Some(me) = c.steam_id() else { return Reply::Err { message: "not signed in".into() } };
    let (account, persona, level, owned, friends) = {
        let n = st.lock().unwrap();
        let persona = match n.profiles.get(&me) {
            Some(Ok(p)) => p.persona_name.clone().unwrap_or_default(),
            _ => String::new(),
        };
        let level = match n.profile_extra.get(&me) {
            Some(Ok(x)) => x.level.unwrap_or(0),
            _ => 0,
        };
        let owned: Vec<u32> = n.owned.iter().map(|g| g.app_id).collect();
        *ROSTER.lock().unwrap() = Some(n.roster.clone());
        let friends = n.roster.read().map(|r| r.values().filter(|f| is_person(f)).map(friend_info).collect()).unwrap_or_default();
        (n.account.clone().unwrap_or_default(), persona, level, owned, friends)
    };
    // DLC of this game the account owns (the game asks BIsDlcInstalled / BIsSubscribedApp).
    let dlc = match c.get_extended_app_info(appid).await {
        Ok(ext) => c.dlc_states(appid, &ext.dlcs).await.unwrap_or_default().into_iter().filter(|d| d.owned && !d.disabled).map(|d| (d.app_id, String::new())).collect::<Vec<_>>(),
        Err(_) => Vec::new(),
    };
    let mut all = owned;
    all.extend(dlc.iter().map(|d| d.0));
    if !all.contains(&appid) {
        all.push(appid);
    }
    let (language, beta, build_id) = manifest_info(appid, dir);
    let stats = user_stats(c, appid, me).await.ok();
    // Playtime and "playing" for friends - only while the real Steam is closed (two sessions must
    // never both play: Steam would count the game on two devices).
    if !crate::local::steam_running() {
        games_played(c, &playing()).await;
    }
    let steam_root = crate::local::find_steam().map(|s| s.dir.to_string_lossy().into_owned()).unwrap_or_default();
    Reply::Hello(Box::new(protocol::Session {
        app_id: appid,
        steam_id: me,
        account,
        persona_name: persona,
        country: c.store_country(),
        ui_language: crate::lang::steam().to_string(),
        game_language: language.unwrap_or_else(|| "english".into()),
        level: level as _,
        owned: all,
        dlc,
        friends,
        install_dir: dir.to_string_lossy().into_owned(),
        steam_root,
        build_id,
        beta,
        stats,
        offline: false,
    }))
}

/// "Playing <games>" (an empty list - nothing) from Vaporust's session.
pub async fn games_played(c: &SteamClient, appids: &[u32]) {
    use steam_vent::ConnectionTrait;
    use steam_vent_proto::steammessages_clientserver::{cmsg_client_games_played::GamePlayed, CMsgClientGamesPlayed};
    let Some(conn) = c.connection() else { return };
    let mut msg = CMsgClientGamesPlayed::new();
    for a in appids {
        let mut g = GamePlayed::new();
        g.set_game_id(*a as u64);
        g.set_process_id(std::process::id());
        msg.games_played.push(g);
    }
    msg.set_client_os_type(20);
    let _ = conn.send(msg).await;
}

async fn rich_presence(c: &SteamClient, pairs: &[(String, String)]) {
    use steam_vent::ConnectionTrait;
    use steam_vent_proto::steammessages_clientserver_2::CMsgClientRichPresenceUpload;
    let Some(conn) = c.connection() else { return };
    // Binary KeyValues "RP" { key value ... }.
    let mut kv = vec![0x00];
    kv.extend_from_slice(b"RP\0");
    for (k, v) in pairs.iter().take(30) {
        kv.push(0x01);
        kv.extend_from_slice(k.replace('\0', "").as_bytes());
        kv.push(0);
        kv.extend_from_slice(v.replace('\0', "").as_bytes());
        kv.push(0);
    }
    kv.extend_from_slice(&[0x08, 0x08]);
    let mut msg = CMsgClientRichPresenceUpload::new();
    msg.set_rich_presence_kv(kv);
    let _ = conn.send(msg).await;
}

async fn user_stats(c: &SteamClient, appid: u32, steam_id: u64) -> Result<Stats, String> {
    use steam_vent::ConnectionTrait;
    use steam_vent_proto::steammessages_clientserver_userstats::{CMsgClientGetUserStats, CMsgClientGetUserStatsResponse};
    let conn = c.connection().ok_or("not connected")?;
    let mut req = CMsgClientGetUserStats::new();
    req.set_game_id(appid as u64);
    req.set_crc_stats(0);
    req.set_schema_local_version(-1);
    req.set_steam_id_for_user(steam_id);
    let r: CMsgClientGetUserStatsResponse = conn.job(req).await.map_err(|e| e.to_string())?;
    if r.eresult() != 1 {
        return Err(format!("EResult {}", r.eresult()));
    }
    let values: HashMap<u32, u32> = r.stats.iter().map(|s| (s.stat_id(), s.stat_value())).collect();
    let times: HashMap<u32, Vec<u32>> = r.achievement_blocks.iter().map(|b| (b.achievement_id(), b.unlock_time.clone())).collect();
    let schema = vdf::binary::parse(r.schema()).unwrap_or_default();
    let mut stats = parse_schema(&schema, appid, crate::lang::steam());
    stats.crc = r.crc_stats();
    for s in &mut stats.stats {
        s.value = values.get(&s.id).copied().unwrap_or(s.default);
    }
    for a in &mut stats.achievements {
        let bits = values.get(&a.block).copied().unwrap_or(0);
        let time = times.get(&a.block).and_then(|t| t.get(a.bit as usize)).copied().unwrap_or(0);
        a.unlocked = bits.checked_shr(a.bit).unwrap_or(0) & 1 == 1 || time != 0;
        a.unlock_time = if a.unlocked { time } else { 0 };
    }
    Ok(stats)
}

/// Stat and achievement definitions from the schema that comes with user stats
/// (binary KeyValues `<appid> { stats { <id> { type name ... bits { <bit> { name display {...} } } } } }`).
pub fn parse_schema(schema: &vdf::Obj, appid: u32, language: &str) -> Stats {
    let mut out = Stats::default();
    let root = schema.obj(&appid.to_string()).or_else(|| schema.iter().find_map(|(_, v)| v.as_obj()));
    let Some(stats) = root.and_then(|r| r.obj("stats")) else { return out };
    for (key, v) in stats.iter() {
        let Some(o) = v.as_obj() else { continue };
        let Ok(id) = key.parse::<u32>() else { continue };
        let kind = match o.str("type_int").or(o.str("type")).unwrap_or("") {
            "1" | "INT" => 1,
            "2" | "FLOAT" => 2,
            "3" | "AVGRATE" => 3,
            "4" | "ACHIEVEMENTS" => 4,
            "5" | "GROUPACHIEVEMENTS" => 5,
            other => other.parse().unwrap_or(0),
        };
        match kind {
            1..=3 => {
                let num = |k: &str| o.str(k).and_then(|s| s.parse::<f64>().ok());
                let default = match kind {
                    1 => num("default").map(|d| d as i32 as u32).unwrap_or(0),
                    _ => num("default").map(|d| (d as f32).to_bits()).unwrap_or(0),
                };
                out.stats.push(Stat {
                    id,
                    name: o.str("name").unwrap_or_default().to_string(),
                    kind,
                    value: default,
                    default,
                    min: num("min"),
                    max: num("max"),
                    increment_only: o.str("incrementonly") == Some("1"),
                });
            }
            4 | 5 => {
                out.stats.push(Stat { id, name: String::new(), kind: 4, ..Default::default() });
                for (bit_key, bit) in o.obj("bits").map(|b| b.iter().collect::<Vec<_>>()).unwrap_or_default() {
                    let Some(b) = bit.as_obj() else { continue };
                    let bit_no = b.str("bit").or(Some(bit_key)).and_then(|s| s.parse().ok()).unwrap_or(0);
                    let display = b.obj("display");
                    let text = |k: &str| display.and_then(|d| d.get(k)).map(|v| localized(v, language)).unwrap_or_default();
                    out.achievements.push(Achievement {
                        name: b.str("name").unwrap_or_default().to_string(),
                        block: id,
                        bit: bit_no,
                        display_name: text("name"),
                        description: text("desc"),
                        hidden: display.and_then(|d| d.str("hidden")) == Some("1"),
                        icon: display.and_then(|d| d.str("icon")).unwrap_or_default().to_string(),
                        icon_gray: display.and_then(|d| d.str("icon_gray")).unwrap_or_default().to_string(),
                        unlocked: false,
                        unlock_time: 0,
                    });
                }
            }
            _ => {}
        }
    }
    out
}

fn localized(v: &vdf::Value, language: &str) -> String {
    match v {
        vdf::Value::Str(s) => s.clone(),
        vdf::Value::Obj(o) => o
            .str(language)
            .or(o.str("english"))
            .or_else(|| o.iter().find_map(|(k, v)| (k != "token").then(|| v.as_str()).flatten()))
            .unwrap_or_default()
            .to_string(),
    }
}

/// Save changed stats (achievement blocks too). Returns (EResult, new CRC).
async fn store_stats(c: &SteamClient, appid: u32, stats: &[(u32, u32)], crc: u32, reset: bool) -> (i32, u32) {
    use steam_vent::ConnectionTrait;
    use steam_vent_proto::steammessages_clientserver_userstats::{cmsg_client_store_user_stats2::Stats as S, CMsgClientStoreUserStats2, CMsgClientStoreUserStatsResponse};
    let (Some(conn), Some(me)) = (c.connection(), c.steam_id()) else { return (3, crc) };
    let mut req = CMsgClientStoreUserStats2::new();
    req.set_game_id(appid as u64);
    req.set_settor_steam_id(me);
    req.set_settee_steam_id(me);
    req.set_crc_stats(crc);
    req.set_explicit_reset(reset);
    for &(id, v) in stats.iter().take(2000) {
        let mut s = S::new();
        s.set_stat_id(id);
        s.set_stat_value(v);
        req.stats.push(s);
    }
    match conn.job::<_, CMsgClientStoreUserStatsResponse>(req).await {
        Ok(r) => (r.eresult(), if r.has_crc_stats() { r.crc_stats() } else { crc }),
        Err(e) => {
            crate::errlog::write("steamclient", &format!("storing stats for {appid}: {e}"));
            (3, crc)
        }
    }
}

async fn global_percentages(c: &SteamClient, appid: u32) -> Vec<(String, f32)> {
    use steam_vent::ConnectionTrait;
    use steam_vent_proto::steammessages_player_steamclient::{CPlayer_GetGameAchievements_Request, CPlayer_GetGameAchievements_Response};
    let Some(conn) = c.connection() else { return Vec::new() };
    let mut req = CPlayer_GetGameAchievements_Request::new();
    req.set_appid(appid);
    req.set_language("english".into());
    match conn.service_method::<_>(req).await {
        Ok(r) => {
            let r: CPlayer_GetGameAchievements_Response = r;
            r.achievements.iter().map(|a| (a.internal_name().to_string(), a.player_percent_unlocked().parse().unwrap_or(0.0))).collect()
        }
        Err(_) => Vec::new(),
    }
}

/// The hash in an avatar's address (".../<hash>_full.jpg").
fn avatar_hash(url: &str) -> Option<String> {
    let name = url.rsplit('/').next()?.split(['_', '.']).next()?;
    (name.len() == 40 && name.chars().all(|c| c.is_ascii_hexdigit())).then(|| name.to_string())
}

fn avatar(hash: &str, size: u8) -> Option<(u32, u32, Vec<u8>)> {
    let suffix = match size {
        0 => "",
        1 => "_medium",
        _ => "_full",
    };
    if !hash.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let (bytes, _) = crate::http::get(&format!("https://avatars.fastly.steamstatic.com/{hash}{suffix}.jpg"), 2 << 20, &|| true).ok()?;
    let img = crate::imgload::decode_limited(&bytes).ok()?.to_rgba8();
    Some((img.width(), img.height(), img.into_raw()))
}

/// ISteamHTTP for the game (EHTTPMethod: 1 GET, 2 HEAD, 3 POST, 4 PUT, 5 DELETE).
fn http_request(method: i32, url: &str, headers: &[(String, String)], params: &[(String, String)], body: Option<(String, Vec<u8>)>, timeout_ms: u32) -> Reply {
    let failed = |timed_out: bool| Reply::HttpDone { status: 0, headers: Vec::new(), body: Vec::new(), timed_out };
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return failed(false);
    }
    let m = match method {
        2 => "HEAD",
        3 => "POST",
        4 => "PUT",
        5 => "DELETE",
        6 => "OPTIONS",
        7 => "PATCH",
        _ => "GET",
    };
    let Ok(mut url) = url::Url::parse(url) else { return failed(false) };
    let mut headers: Vec<(String, String)> = headers.iter().take(50).cloned().collect();
    let form = body.is_none() && !params.is_empty() && !matches!(m, "GET" | "HEAD" | "DELETE");
    if !form && !params.is_empty() {
        url.query_pairs_mut().extend_pairs(params);
    }
    let body = if form {
        headers.push(("Content-Type".into(), "application/x-www-form-urlencoded".into()));
        Some(url::form_urlencoded::Serializer::new(String::new()).extend_pairs(params).finish().into_bytes())
    } else {
        body.map(|(ct, data)| {
            headers.push(("Content-Type".into(), ct));
            data
        })
    };
    let timeout = std::time::Duration::from_millis(if timeout_ms == 0 { 60_000 } else { timeout_ms.clamp(1_000, 120_000) as u64 });
    let ask = crate::http::Ask { method: m, url, headers: &headers, body, agent: "Valve/Steam HTTP Client 1.0", timeout, max: 64 << 20 };
    match crate::http::ask_for_game(ask) {
        Ok(a) => Reply::HttpDone { status: a.status as i32, headers: a.headers, body: a.body, timed_out: false },
        Err(e) => failed(matches!(e, crate::http::Fail::TimedOut)),
    }
}

/// Game language, branch and build from the appmanifest next to the install folder.
fn manifest_info(appid: u32, install_dir: &Path) -> (Option<String>, String, u32) {
    let manifest = install_dir.parent().and_then(|common| common.parent()).map(|steamapps| steamapps.join(format!("appmanifest_{appid}.acf")));
    let Some(text) = manifest.and_then(|m| std::fs::read_to_string(m).ok()) else { return (None, String::new(), 0) };
    let Ok(kv) = vdf::parse(&text) else { return (None, String::new(), 0) };
    let Some(state) = kv.obj("AppState") else { return (None, String::new(), 0) };
    let user = state.obj("UserConfig");
    let language = user.and_then(|u| u.str("language")).or(state.obj("MountedConfig").and_then(|m| m.str("language"))).filter(|l| !l.is_empty()).map(String::from);
    let beta = user.and_then(|u| u.str("BetaKey")).unwrap_or_default().to_string();
    let beta = if beta == "public" { String::new() } else { beta };
    (language, beta, state.u64("buildid").unwrap_or(0) as u32)
}

// ---------- Registry (HKCU\Software\Valve\Steam\ActiveProcess) ----------

const ACTIVE: &str = r"Software\Valve\Steam\ActiveProcess";

#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
struct Saved {
    pid: Option<u32>,
    user: Option<u32>,
    dll64: Option<String>,
}

/// What to put back after a crash, kept in a file while the registry is changed.
#[derive(serde::Serialize, serde::Deserialize)]
struct Note {
    /// The Vaporust that changed it, with its start time: process numbers are reused.
    pid: u32,
    started: u64,
    saved: Saved,
    ours: Saved,
}

fn note_path() -> Option<PathBuf> {
    crate::local::state_dir().map(|d| d.join("steamclient_swap.json"))
}

struct Swap {
    saved: Saved,
    ours: Saved,
    pending: std::collections::HashSet<String>,
    running: std::collections::HashSet<String>,
}

static SWAP: Mutex<Option<Swap>> = Mutex::new(None);

fn key() -> std::io::Result<winreg::RegKey> {
    winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER).create_subkey(ACTIVE).map(|(k, _)| k)
}

fn reg_string(name: &str) -> Option<String> {
    key().ok()?.get_value::<String, _>(name).ok()
}

fn reg_dword(name: &str) -> Option<u32> {
    key().ok()?.get_value::<u32, _>(name).ok()
}

fn put_string(name: &str, v: &Option<String>) {
    if let Ok(k) = key() {
        let _ = match v {
            Some(v) => k.set_value(name, v),
            None => k.delete_value(name),
        };
    }
}

fn put_dword(name: &str, v: Option<u32>) {
    if let Ok(k) = key() {
        let _ = match v {
            Some(v) => k.set_value(name, &v),
            None => k.delete_value(name),
        };
    }
}

/// Point steam_api at our DLL for one launch.
pub fn swap_begin(token: &str, dll: &Path, account_id: u32) -> Result<(), String> {
    let mut swap = SWAP.lock().unwrap();
    let pid = std::process::id();
    let ours = Saved { pid: Some(pid), user: Some(account_id), dll64: Some(dll.to_string_lossy().into_owned()) };
    let fresh = swap.is_none();
    let state = swap.get_or_insert_with(|| Swap {
        saved: Saved { pid: reg_dword("pid"), user: reg_dword("ActiveUser"), dll64: reg_string("SteamClientDll64") },
        ours: Saved::default(),
        pending: Default::default(),
        running: Default::default(),
    });
    state.ours = ours.clone();
    if let Some(p) = note_path() {
        let note = Note { pid, started: crate::local::process_started(pid), saved: state.saved.clone(), ours: ours.clone() };
        let _ = crate::util::write_atomic(&p, &serde_json::to_vec(&note).unwrap_or_default());
    }
    let write = || -> std::io::Result<()> {
        let k = key()?;
        k.set_value("SteamClientDll64", ours.dll64.as_ref().unwrap())?;
        k.set_value("pid", &pid)?;
        k.set_value("ActiveUser", &account_id)
    };
    if let Err(e) = write() {
        // Nothing of ours stays half-written.
        if fresh {
            restore(state);
            *swap = None;
        }
        return Err(e.to_string());
    }
    state.pending.insert(token.to_string());
    state.running.insert(token.to_string());
    Ok(())
}

/// The game loaded our DLL (or never will): Valve's DLL path goes back at once, so nothing else
/// picks up ours. The process id stays ours while our games run.
pub fn swap_loaded(token: &str) {
    let mut swap = SWAP.lock().unwrap();
    let Some(s) = swap.as_mut() else { return };
    if !s.pending.remove(token) || !s.pending.is_empty() {
        return;
    }
    restore_dll(s);
}

fn swap_exited(token: &str) {
    let mut swap = SWAP.lock().unwrap();
    let Some(s) = swap.as_mut() else { return };
    s.pending.remove(token);
    s.running.remove(token);
    if s.pending.is_empty() {
        restore_dll(s);
    }
    if s.running.is_empty() {
        restore(s);
        *swap = None;
    }
}

/// Vaporust closes: everything goes back, also while a game still runs (nobody answers it any more).
pub fn restore_all() {
    if let Some(s) = SWAP.lock().unwrap().take() {
        restore(&s);
    }
}

fn restore_dll(s: &Swap) {
    put_dll_back(&s.saved, &s.ours);
}

fn restore(s: &Swap) {
    put_dll_back(&s.saved, &s.ours);
    put_user_back(&s.saved, &s.ours);
    if let Some(p) = note_path() {
        let _ = std::fs::remove_file(p);
    }
}

fn put_dll_back(saved: &Saved, ours: &Saved) {
    if ours.dll64.is_some() && reg_string("SteamClientDll64") == ours.dll64 {
        put_string("SteamClientDll64", &saved.dll64);
    }
}

/// The process and the user together: with another process there, the real Steam has started since and
/// both values are its own (the account may well be the same).
fn put_user_back(saved: &Saved, ours: &Saved) {
    if reg_dword("pid") != ours.pid {
        return;
    }
    put_dword("pid", saved.pid);
    if reg_dword("ActiveUser") == ours.user {
        put_dword("ActiveUser", saved.user);
    }
}

/// At start: after a crash the registry may still point at our DLL - put Valve's back.
pub fn repair_registry() {
    if SWAP.lock().unwrap().is_some() {
        return;
    }
    if let Some(p) = note_path().filter(|p| p.exists()) {
        let note = std::fs::read(&p).ok().and_then(|b| serde_json::from_slice::<Note>(&b).ok());
        if let Some(n) = note {
            // Another copy of Vaporust is running with a game right now.
            if n.started != 0 && n.pid != std::process::id() && crate::local::process_started(n.pid) == n.started {
                return;
            }
            put_dll_back(&n.saved, &n.ours);
            put_user_back(&n.saved, &n.ours);
            crate::errlog::write("steamclient", "the last run ended with a game on the own steamclient: the registry is put back");
        }
        let _ = std::fs::remove_file(&p);
    }
    let Some(dll) = reg_string("SteamClientDll64") else { return };
    if !dll.to_lowercase().ends_with(&DLL_NAME.to_lowercase()) {
        return;
    }
    let pid = reg_dword("pid").unwrap_or(0);
    if pid != 0 && pid != std::process::id() && crate::stats::memory_of(pid).is_some() {
        return;
    }
    if let Some(steam) = crate::local::find_steam() {
        put_string("SteamClientDll64", &Some(steam.dir.join("steamclient64.dll").to_string_lossy().into_owned()));
    }
    put_dword("pid", Some(0));
    put_dword("ActiveUser", Some(0));
    crate::errlog::write("steamclient", "registry pointed at vaporust_steamclient64.dll after a crash: put Valve's back");
}

/// The 5-minute fallback: a game that never connected must not leave our DLL in the registry.
pub fn watchdog(token: String) {
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(300));
        swap_loaded(&token);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn schema_like_spacewar() {
        // Text form of the binary schema (the same parser layout): one int stat and one achievement block.
        let text = r#""480" { "stats" { "1" { "type" "1" "name" "NumGames" "default" "0" } "2" { "type" "4" "bits" { "0" { "name" "ACH_WIN_ONE_GAME" "bit" "0" "display" { "name" { "english" "Winner" "russian" "Победитель" } "desc" { "english" "Win one game" } "hidden" "0" "icon" "a.jpg" } } } } } }"#;
        let o = vdf::parse(text).unwrap();
        let s = super::parse_schema(&o, 480, "russian");
        assert_eq!(s.stats.len(), 2);
        assert_eq!(s.stats[0].name, "NumGames");
        assert_eq!(s.achievements.len(), 1);
        let a = &s.achievements[0];
        assert_eq!((a.name.as_str(), a.block, a.bit, a.display_name.as_str(), a.description.as_str()), ("ACH_WIN_ONE_GAME", 2, 0, "Победитель", "Win one game"));
    }

    #[test]
    fn dll_path_waits_for_the_game_of_a_launcher() {
        let s = Duration::from_secs;
        assert!(!settled(1, s(8)) && settled(1, s(20)));
        assert!(!settled(2, s(7)) && settled(2, s(8)));
        let old = std::env::join_paths([r"C:\Windows", r"C:\Windows\System32"]).unwrap();
        let path = path_with(Path::new(r"D:\V"), Some(&old)).unwrap();
        assert_eq!(std::env::split_paths(&path).collect::<Vec<_>>(), [r"D:\V", r"C:\Windows", r"C:\Windows\System32"].map(PathBuf::from));
    }

    #[test]
    fn friends_in_the_same_game_are_news() {
        let mut roster = aurelia::steam_client::Roster::new();
        let id = 76561198000000000u64;
        let mut f = aurelia::steam_client::Friend {
            steam_id: id,
            relationship: 3,
            persona_name: None,
            persona_state: None,
            game_app_id: None,
            game_name: None,
            avatar_hash: None,
            game_lobby_id: None,
            nickname: None,
            rich_status: None,
            join: None,
        };
        roster.insert(id, f.clone());
        let mut told = HashMap::new();
        assert!(news(&mut told, 10, &roster).is_empty());
        f.game_app_id = Some(10);
        f.game_lobby_id = Some(77);
        roster.insert(id, f.clone());
        let n = news(&mut told, 10, &roster);
        assert_eq!((n.len(), n[0].game, n[0].lobby), (1, 10, 77));
        assert!(news(&mut told, 10, &roster).is_empty(), "told once");
        f.game_app_id = None;
        f.game_lobby_id = None;
        roster.insert(id, f);
        assert_eq!(news(&mut told, 10, &roster)[0].game, 0, "left the game");
        assert!(told.is_empty() && news(&mut told, 10, &roster).is_empty());
    }

    #[test]
    fn avatar_from_address() {
        let h = "fef49e7fa7e1997310d705b2a6158ff8dc1cdfeb";
        assert_eq!(super::avatar_hash(&format!("https://avatars.fastly.steamstatic.com/{h}_full.jpg")).as_deref(), Some(h));
        assert_eq!(super::avatar_hash(&format!("https://avatars.fastly.steamstatic.com/{h}.jpg")).as_deref(), Some(h));
        assert_eq!(super::avatar_hash("https://example.com/me.jpg"), None);
    }

    #[test]
    fn bytes_are_compact() {
        use super::protocol::{Reply, Request};
        let body: Vec<u8> = (0..=255).cycle().take(3000).collect();
        let line = serde_json::to_string(&Reply::HttpDone { status: 200, headers: Vec::new(), body: body.clone(), timed_out: false }).unwrap();
        assert!(line.len() < 4200, "{}", line.len());
        assert!(matches!(serde_json::from_str(&line).unwrap(), Reply::HttpDone { body: b, .. } if b == body));
        for sent in [Some(("a/b".to_string(), body.clone())), None] {
            let line = serde_json::to_string(&Request::Http { method: 3, url: "u".into(), headers: Vec::new(), params: Vec::new(), body: sent.clone(), timeout_ms: 0 }).unwrap();
            assert!(matches!(serde_json::from_str(&line).unwrap(), Request::Http { body: b, .. } if b == sent));
        }
    }

    #[test]
    fn protocol_round_trip() {
        let env = super::protocol::Envelope { token: "t".into(), pid: 1, req: super::protocol::Request::StoreStats { stats: vec![(4, 1)], crc: 9, reset: false } };
        let line = serde_json::to_string(&env).unwrap();
        let back: super::protocol::Envelope = serde_json::from_str(&line).unwrap();
        assert!(matches!(back.req, super::protocol::Request::StoreStats { crc: 9, .. }));
    }
}

/// Ends a launch with the own steamclient when dropped (any way the watching thread ends).
pub struct Finish(pub String);

impl Drop for Finish {
    fn drop(&mut self) {
        finished(&self.0);
    }
}

#[cfg(test)]
mod live {
    /// Live, without a game and without touching the registry: the test talks to the pipe like the
    /// DLL does (Hello, then UserStats for Left 4 Dead 2), Vaporust answers from the saved login.
    #[test]
    #[ignore]
    fn pipe_hello_live() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<crate::net::Cmd>();
        super::init(tx);
        rt.spawn(async move {
            let mut c = aurelia::steam_client::SteamClient::new().unwrap();
            c.restore_session().await.unwrap();
            let st = std::sync::Arc::new(crate::net::SharedNet::default());
            while let Some(cmd) = rx.recv().await {
                if let crate::net::Cmd::DllCall(call) = cmd {
                    super::answer(&c, &st, *call).await;
                }
            }
        });
        let dir = std::env::temp_dir().join("vaporust_dll_test");
        let (env, _token) = super::register(550, &dir);
        let ask = |req: super::protocol::Request| -> super::protocol::Reply {
            use std::io::{BufRead, Write};
            let (pipe, token) = env.split_once('|').unwrap();
            let started = std::time::Instant::now();
            let f = loop {
                match std::fs::OpenOptions::new().read(true).write(true).open(pipe) {
                    Ok(f) => break f,
                    Err(_) if started.elapsed().as_secs() < 5 => std::thread::sleep(std::time::Duration::from_millis(50)),
                    Err(e) => panic!("pipe: {e}"),
                }
            };
            let mut line = serde_json::to_string(&super::protocol::Envelope { token: token.into(), pid: 1, req }).unwrap();
            line.push('\n');
            (&f).write_all(line.as_bytes()).unwrap();
            let mut reply = String::new();
            std::io::BufReader::new(&f).read_line(&mut reply).unwrap();
            serde_json::from_str(reply.trim()).unwrap()
        };
        match ask(super::protocol::Request::Hello) {
            super::protocol::Reply::Hello(s) => {
                let st = s.stats.as_ref().unwrap();
                println!(
                    "hello: app {}, owned {}, language {}, stats {}, achievements {} (unlocked {})",
                    s.app_id,
                    s.owned.len(),
                    s.game_language,
                    st.stats.len(),
                    st.achievements.len(),
                    st.achievements.iter().filter(|a| a.unlocked).count()
                );
                assert!(st.achievements.len() > 50, "L4D2 has 101 achievements");
            }
            other => panic!("{other:?}"),
        }
        match ask(super::protocol::Request::CurrentPlayers) {
            super::protocol::Reply::Players { count } => println!("players now: {count:?}"),
            other => panic!("{other:?}"),
        }
        match ask(super::protocol::Request::GlobalPercentages) {
            super::protocol::Reply::Percentages { list } => {
                println!("percentages: {}", list.len());
                assert!(!list.is_empty());
            }
            other => panic!("{other:?}"),
        }
        // Stop "playing" again (Hello announced it).
        rt.block_on(async {
            let mut c = aurelia::steam_client::SteamClient::new().unwrap();
            if c.restore_session().await.is_ok() {
                super::games_played(&c, &[]).await;
            }
        });
    }
}
