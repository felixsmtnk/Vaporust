use crate::api::{store::LOOKUPS_PER_MINUTE, web::MAX_WAITING};
use crate::examples::EXAMPLES;
use crate::host::MAX_ASKED;
use crate::widgets::{MAX_DEPTH, MAX_WIDGETS};
use crate::*;
use Permission::*;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

/// A folder that goes away with the test.
struct Folder(PathBuf);

impl Folder {
    fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!("vaporust_plugin_{}_{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn plugin(&self, name: &str, manifest: &str, script: &str) -> PathBuf {
        let dir = self.0.join(name);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("plugin.toml"), manifest).unwrap();
        std::fs::write(dir.join("main.rhai"), script).unwrap();
        dir
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn start(manifest: &str, script: &str, seen: Snapshot, saved: &[(&str, &str)]) -> Plugin {
    let folder = Folder::new();
    let mut p = Plugin::load(&folder.plugin("p", manifest, script)).unwrap();
    p.set_snapshot(Rc::new(seen));
    let approved = p.manifest.permissions.iter().copied().collect();
    p.start(&approved, saved.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect());
    p
}

fn manifest(perms: &[Permission], more: &str) -> String {
    let keys: Vec<String> = perms.iter().map(|p| format!("\"{}\"", p.key())).collect();
    format!("id = \"t\"\nname = \"T\"\nversion = \"1.2.3\"\npermissions = [{}]\n{more}", keys.join(", "))
}

/// A running plugin with these permissions; `script` is the whole file.
fn run(perms: &[Permission], script: &str, seen: Snapshot) -> Plugin {
    start(&manifest(perms, "hosts = [\"api.example.com\", \"*.steampowered.com\"]\n"), script, seen, &[])
}

/// What `on_load` with this body saved. It must not fail.
fn saved(perms: &[Permission], body: &str, seen: Snapshot) -> (BTreeMap<String, String>, Plugin) {
    let p = run(&[perms, &[Storage]].concat(), &format!("fn on_load() {{ {body} }}"), seen);
    assert!(p.error.is_none(), "{:?}", p.error);
    (p.take_storage().unwrap_or_default(), p)
}

/// The error of `on_load` with this body.
fn error(perms: &[Permission], body: &str, seen: Snapshot) -> String {
    let p = run(perms, &format!("fn on_load() {{ {body} }}"), seen);
    p.error.clone().unwrap_or_else(|| panic!("no error: {body}"))
}

/// Every call needs its permission.
fn all_need(p: Permission, calls: &[&str]) {
    let others = [Storage, if p == Notifications { Clipboard } else { Notifications }];
    for call in calls {
        let e = error(&others, &format!("{call};"), Snapshot::default());
        assert!(e.contains(&format!("'{}'", p.key())), "{call}: {e}");
    }
}

// Starting and stopping.

#[test]
fn unapproved_permissions_do_not_start() {
    let folder = Folder::new();
    let mut p = Plugin::load(&folder.plugin("p", &manifest(&[Notifications, ChatWrite], ""), "fn on_load() { notify(\"hi\"); }")).unwrap();
    p.start(&BTreeSet::from([Notifications]), BTreeMap::new());
    assert!(!p.is_running() && p.drain().is_empty());
    assert!(p.error.as_deref().unwrap().contains("chat.write"));
    // Approving more than the plugin names gives it no more.
    let mut p = Plugin::load(&folder.plugin("q", &manifest(&[], ""), "fn on_load() { notify(\"hi\"); }")).unwrap();
    p.start(&BTreeSet::from([Notifications]), BTreeMap::new());
    assert!(p.drain().is_empty() && p.error.as_deref().unwrap().contains("permission denied"));
}

#[test]
fn runaway_scripts_are_cut_off() {
    let p = run(&[], "fn on_load() { loop { } }", Snapshot::default());
    assert!(p.error.is_some());

    // Few steps, but each makes a list of a big library: only the clock stops this.
    let many = Snapshot { library: Arc::new((0..3000).map(|app_id| GameInfo { app_id, name: "Game".into(), installed: true, ..Default::default() }).collect()), ..Default::default() };
    let begin = Instant::now();
    let mut p = run(&[LibraryRead], "fn on_click(id) { loop { installed_games(); } } fn on_input(id, text) { }", many);
    p.click("a");
    assert!(begin.elapsed() < MAX_TIME * 3, "{:?}", begin.elapsed());
    assert!(p.error.as_deref().unwrap().contains("ran longer"), "{:?}", p.error);
    // Once may be bad luck, three times in a row is not.
    p.click("a");
    p.input("a", "fine in between");
    p.click("a");
    p.click("a");
    assert!(p.is_running());
    p.click("a");
    assert!(!p.is_running() && p.error.as_deref().unwrap().contains("turned off"), "{:?}", p.error);
}

/// Limits on the size of a value are there for scripts, not for people with many games.
#[test]
fn big_accounts_fit() {
    let game = |app_id| GameInfo { app_id, name: "A name of usual length".into(), installed: true, last_played: Some(5), ..Default::default() };
    let item = |asset_id| InventoryItem { asset_id, name: "Card".into(), icon: "x".repeat(200), ..Default::default() };
    let seen = Snapshot { library: Arc::new((0..5000).map(game).collect()), inventory: Arc::new(HashMap::from([((753, 6), (0..3000).map(item).collect())])), ..Default::default() };
    let (s, _) = saved(&[LibraryRead, InventoryRead], "storage_set(\"n\", library().len() + installed_games().len() + recent_games(100).len() + inventory(753, 6).len());", seen);
    assert_eq!(s["n"], "13100");
}

#[test]
fn scripts_load_no_code() {
    let folder = Folder::new();
    let other = folder.0.join("other");
    std::fs::write(other.with_extension("rhai"), "fn pwn() { 42 }").unwrap();
    let other = other.display().to_string().replace('\\', "/");
    for script in [
        format!("import \"{other}\" as m;\nfn on_load() {{ log(\"\" + m::pwn()); }}"),
        format!("fn on_load() {{ let t = \"{other}\"; import t as m; log(\"\" + m::pwn()); }}"),
        "fn on_load() { eval(\"log(\\\"42\\\")\"); }".to_string(),
    ] {
        let p = run(&[], &script, Snapshot::default());
        assert!(p.error.is_some() && !p.logs().iter().any(|l| l == "42"), "{script}");
    }
}

#[test]
fn unload_runs_once_and_ends_everything() {
    let mut p = run(&[Storage], "fn on_load() { schedule_in(10); } fn on_unload() { storage_set(\"bye\", \"yes\"); } fn on_timer(id) { storage_set(\"late\", id); }", Snapshot::default());
    assert!(p.next_timer().is_some());
    p.stop();
    assert_eq!(p.take_storage().unwrap()["bye"], "yes", "it can still save");
    p.stop();
    assert!(!p.tick(u64::MAX / 4) && p.next_timer().is_none() && p.take_storage().is_none());
}

#[test]
fn what_a_plugin_knows_about_itself() {
    let (s, p) = saved(&[Network], r#"let i = plugin_info(); log_warn("careful"); log_error("broke"); storage_set("i", i.id + " " + i.version + " " + i.permissions + " " + api_version() + " " + language());"#, Snapshot { language: "ru".into(), ..Default::default() });
    assert_eq!(s["i"], "t 1.2.3 [\"storage\", \"network\"] 1 ru");
    assert_eq!(p.logs(), ["warning: careful", "error: broke"]);
    let p = run(&[], "fn on_load() { let s = \"x\"; for i in 0..14 { s += s; } for i in 0..300 { log(s); } }", Snapshot::default());
    assert!(p.logs().len() == 200 && p.logs()[0].len() == 500);
}

// plugin.toml.

#[test]
fn main_stays_in_the_folder() {
    let folder = Folder::new();
    std::fs::write(folder.0.join("secret.rhai"), "fn on_load() { log(\"escaped\"); }").unwrap();
    let absolute = folder.0.join("secret.rhai").display().to_string().replace('\\', "/");
    for main in ["../secret.rhai", "..\\\\secret.rhai", &absolute, "", ".", "main.rhai:x", "missing.rhai", "/main.rhai"] {
        let dir = folder.plugin("p", &format!("id = \"p\"\nname = \"P\"\nmain = \"{main}\"\n"), "");
        assert!(Plugin::load(&dir).is_err(), "{main}");
    }
    let dir = folder.plugin("p", "id = \"p\"\nname = \"P\"\nmain = \"sub/a.rhai\"\n", "");
    std::fs::create_dir_all(dir.join("sub")).unwrap();
    std::fs::write(dir.join("sub/a.rhai"), "").unwrap();
    assert!(Plugin::load(&dir).is_ok());
}

#[test]
fn bad_manifests_say_why() {
    let folder = Folder::new();
    for (text, why) in [
        ("name = \"P\"\n", "id"),
        ("id = \"a b\"\nname = \"P\"\n", "letters"),
        ("id = \"p\"\nname = \"P\"\npermissions = [\"files\"]\n", "unknown permission 'files'"),
        ("id = \"p\"\nname = \"P\"\npermissions = [\"trades.read\"]\n", "no trades"),
    ] {
        let e = Plugin::load(&folder.plugin("p", text, "")).err().unwrap();
        assert!(e.contains(why), "{e}");
    }
}

#[test]
fn one_id_belongs_to_one_plugin() {
    let folder = Folder::new();
    folder.plugin("a", "id = \"same\"\nname = \"A\"\n", "");
    folder.plugin("z", "id = \"same\"\nname = \"Z\"\n", "");
    folder.plugin("m", "id = \"other\"\nname = \"M\"\n", "");
    std::fs::create_dir_all(folder.0.join("no plugin")).unwrap();
    let (good, broken) = discover(&folder.0);
    assert_eq!(good.iter().map(|p| p.manifest.id.as_str()).collect::<Vec<_>>(), ["other"]);
    assert!(broken.len() == 2 && broken.iter().all(|b| b.1.contains("same id")), "{broken:?}");
}

// Hooks.

#[test]
fn hooks_ticks_and_menus() {
    let mut p = start(
        &manifest(&[Storage], "tick = 30\n"),
        r#"
        fn on_tick() { storage_set("ticks", "1"); }
        fn game_actions(app_id) { [#{id: "a", text: "Look up " + app_id}, #{id: "", text: "no id"}] }
        fn on_game_action(id, app_id) { storage_set("action", id + app_id); }
        fn friend_menu(steam_id) { [#{id: "f", text: "Hi"}] }
        fn on_friend_menu(id, steam_id) { storage_set("friend", id + steam_id); }
        fn on_toggle(id, on) { storage_set(id, on); }
        "#,
        Snapshot::default(),
        &[],
    );
    assert_eq!([1000, 1029, 1031, 1032, 900, 931].map(|t| p.tick(t)), [false, false, true, false, false, true], "a clock set back starts again");
    assert_eq!(p.game_actions(440), [MenuItem { id: "a".into(), text: "Look up 440".into() }]);
    p.game_action("a", 440);
    assert_eq!(p.friend_menu(76561198000000000).len(), 1);
    p.friend_menu_click("f", 5);
    p.toggle("t", true);
    let s = p.take_storage().unwrap();
    assert_eq!((s["ticks"].as_str(), s["action"].as_str(), s["friend"].as_str(), s["t"].as_str()), ("1", "a440", "f5", "true"));
}

#[test]
fn events_need_their_permission() {
    let script = "fn on_event(name, data) { storage_set(name, json_string(data)); }";
    let events = [
        (HostEvent::LoggedIn, None, "logged_in", "{}"),
        (HostEvent::GameStarted { app_id: 4 }, None, "game_started", r#"{"app_id":4}"#),
        (HostEvent::GameInstalled { app_id: 4, name: "TF".into() }, Some(LibraryRead), "game_installed", r#"{"app_id":4,"name":"TF"}"#),
        (HostEvent::FriendGame { steam_id: 7, name: "Pal".into(), game: None }, Some(FriendsRead), "friend_game", r#"{"game":null,"name":"Pal","steam_id":"7"}"#),
        (HostEvent::Message { steam_id: 7, name: "Pal".into(), text: "hi".into() }, Some(ChatRead), "message", r#"{"name":"Pal","steam_id":"7","text":"hi"}"#),
        (HostEvent::DownloadFinished { app_id: 4, ok: false, error: Some("full".into()) }, Some(DownloadsRead), "download_finished", r#"{"app_id":4,"error":"full","ok":false}"#),
        (HostEvent::WishlistChanged { added: vec![3], removed: vec![1] }, Some(StoreRead), "wishlist_changed", r#"{"added":[3],"removed":[1]}"#),
        (HostEvent::AchievementUnlocked { app_id: 4, name: "A".into(), description: "B".into(), unlock_time: 9 }, Some(AchievementsRead), "achievement_unlocked", r#"{"app_id":4,"description":"B","name":"A","unlock_time":9}"#),
    ];
    for (e, needs, name, data) in events {
        let mut without = run(&[Storage], script, Snapshot::default());
        without.event(&e);
        assert_eq!(without.take_storage().is_some(), needs.is_none(), "{name}");
        let mut with = run(&[&[Storage][..], needs.as_slice()].concat(), script, Snapshot::default());
        with.event(&e);
        assert_eq!(with.take_storage().unwrap()[name], data);
    }
}

#[test]
fn actions_are_limited() {
    let p = run(&[Notifications], "fn on_load() { for i in 0..100 { notify(\"n\" + i); } }", Snapshot::default());
    assert_eq!(p.drain().len(), MAX_ASKED);
    assert!(p.error.as_deref().unwrap().contains("rate limit"));
    all_need(Notifications, &["notify(\"x\")"]);
    all_need(Clipboard, &["copy(\"x\")"]);
    all_need(StatusWrite, &["set_status(\"busy\")"]);
    all_need(ChatWrite, &["send_message(\"7\", \"x\")"]);
    all_need(GamesLaunch, &["launch(4)"]);
    all_need(AccountRead, &["me()"]);
    all_need(FriendsRead, &["friends()"]);
}

#[test]
fn friends_status_and_pages() {
    let seen = || Snapshot { me: Some((5, "Me".into(), "Online".into())), friends: vec![(7, "Pal".into(), "Online".into(), Some("TF2".into()))], ..Default::default() };
    let (s, p) = saved(
        &[AccountRead, FriendsRead, StatusWrite, ChatWrite],
        r#"let f = friends()[0]; storage_set("f", me().name + " " + f.steam_id + " " + f.name + " " + f.game);
           set_status("invisible"); send_message(f.steam_id, "hi"); navigate("store", 440); navigate("plugin:x", ());"#,
        seen(),
    );
    assert_eq!(s["f"], "Me 7 Pal TF2");
    let want = [Request::SetStatus(Status::Invisible), Request::SendMessage(7, "hi".into()), Request::Navigate("store".into(), Some("440".into())), Request::Navigate("plugin:x".into(), None)];
    assert_eq!(p.drain(), want);
    assert!(error(&[ChatWrite], "send_message(\"8\", \"hi\");", seen()).contains("friends list"));
    assert!(error(&[], "navigate(\"files\", ());", seen()).contains("unknown page"));
}

// The library and achievements.

fn games() -> Snapshot {
    let game = |app_id, name: &str, installed, last_played| GameInfo { app_id, name: name.into(), installed, owned: true, last_played, ..Default::default() };
    let library = vec![GameInfo { size_on_disk: Some(5_000), playtime_minutes: 90, ..game(440, "TF2", true, Some(200)) }, game(620, "Portal 2", false, Some(500)), game(70, "Half-Life", true, None)];
    let achievement = |name: &str, unlocked| Achievement { name: name.into(), description: format!("Do {name}"), unlocked, unlock_time: if unlocked { 100 } else { 0 }, global_percent: 12.5, ..Default::default() };
    Snapshot {
        library: Arc::new(library),
        achievement_progress: Arc::new(HashMap::from([(440, (3, 4)), (80, (0, 0))])),
        achievements: Arc::new(HashMap::from([(440, Ok(vec![achievement("First", true), achievement("Second", false)])), (70, Err("no stats".into()))])),
        ..Default::default()
    }
}

#[test]
fn games_of_the_library() {
    let (s, p) = saved(
        &[LibraryRead, GamesLaunch],
        r#"
        let g = game_info(440);
        storage_set("g", g.name + " " + g.size_on_disk + " " + g.playtime_minutes + " " + g.store_url + " " + g.genres.len() + " " + g.art.header.contains("/440/"));
        storage_set("none", (game_info(1) == ()) + " " + (game_info(620).size_on_disk == ()));
        storage_set("installed", installed_games().map(|g| g.app_id).to_string());
        storage_set("recent", recent_games(5).map(|g| g.app_id).to_string() + recent_games(1).len() + library().len());
        launch(440);
        "#,
        games(),
    );
    assert_eq!(s["g"], "TF2 5000 90 https://store.steampowered.com/app/440/ 0 true");
    assert_eq!((s["none"].as_str(), s["installed"].as_str(), s["recent"].as_str()), ("true true", "[440, 70]", "[620, 440]13"));
    assert_eq!(p.drain(), [Request::Launch(440)]);
    assert!(error(&[GamesLaunch], "launch(620);", games()).contains("isn't installed"));
    // 4294967736 is 440 in 32 bits.
    assert!(error(&[GamesLaunch], "launch(4294967736);", games()).contains("not a game's number"));
    all_need(LibraryRead, &["library()", "game_info(440)", "installed_games()", "recent_games(3)"]);
}

#[test]
fn achievements_of_a_game() {
    let (s, p) = saved(
        &[AchievementsRead],
        r#"
        let pr = achievement_progress(440);
        storage_set("p", pr.unlocked + "/" + pr.total + " " + pr.percent + " " + achievement_progress(80).percent);
        let l = achievements(440);
        storage_set("l", l.len() + " " + l[0].name + " " + l[0].unlocked + " " + l[1].unlock_time + " " + l[0].global_percent);
        storage_set("i", achievement_info(440, "Second").description + (achievement_info(440, "Nope") == ()) + achievements(70).len());
        "#,
        games(),
    );
    assert_eq!((s["p"].as_str(), s["l"].as_str(), s["i"].as_str()), ("3/4 75.0 0.0", "2 First true 0 12.5", "Do Secondtrue0"));
    assert!(p.drain().is_empty(), "nothing to load");
    let (_, p) = saved(&[AchievementsRead], "for i in 0..50 { if achievements(10) != () { throw \"loaded?\"; } } achievement_info(20, \"x\"); achievement_progress(30); achievement_progress(40);", games());
    assert_eq!(p.drain(), [Request::LoadAchievements(10), Request::LoadAchievements(20), Request::LoadAchievementProgress(vec![30, 40])]);
    all_need(AchievementsRead, &["achievement_progress(440)", "achievements(440)", "achievement_info(440, \"First\")"]);
}

#[test]
fn only_new_unlocks_are_events() {
    let list = |second| vec![Achievement { name: "First".into(), unlocked: true, ..Default::default() }, Achievement { name: "Second".into(), unlocked: second, ..Default::default() }];
    let mut w = AchievementWatch::default();
    assert!(!w.knows(440) && w.update(440, &list(false)).is_empty() && w.knows(440), "the first list is the start");
    assert!(matches!(w.update(440, &list(true)).as_slice(), [HostEvent::AchievementUnlocked { app_id: 440, name, .. }] if name == "Second"));
    assert!(w.update(440, &list(true)).is_empty());
}

// Downloads.

fn downloads() -> Vec<DownloadInfo> {
    let d = |app_id, phase, queued, paused| DownloadInfo { app_id, phase, queued, paused, ..Default::default() };
    vec![DownloadInfo { bytes_done: 50, bytes_total: 100, ..d(440, "downloading", false, false) }, d(620, "queued", true, true), d(70, "queued", true, false), d(80, "verifying", false, false)]
}

#[test]
fn downloads_and_their_buttons() {
    let seen = || Snapshot { downloads: downloads(), ..Default::default() };
    let (s, p) = saved(
        &[DownloadsRead, DownloadsWrite],
        r#"let d = downloads(); storage_set("d", d[0].phase + " " + d[0].bytes_done + "/" + d[0].bytes_total + " " + (d[0].position == ()) + " " + d[2].position);
           pause_download(440); resume_download(620); move_download(70, 0); download_now(70); cancel_download(440);"#,
        seen(),
    );
    assert_eq!(s["d"], "downloading 50/100 true 1");
    assert_eq!(p.drain(), [Request::PauseDownload(440), Request::ResumeDownload(620), Request::MoveDownload(70, 0), Request::DownloadNow(70), Request::CancelDownload(440)]);
    for (call, why) in [
        ("pause_download(1)", "no download"),
        ("pause_download(70)", "running"),
        ("pause_download(80)", "running"),
        ("resume_download(440)", "isn't paused"),
        ("cancel_download(80)", "file check"),
        ("move_download(440, 1)", "queued"),
        ("download_now(440)", "isn't queued"),
    ] {
        let e = error(&[DownloadsWrite], &format!("{call};"), seen());
        assert!(e.contains(why), "{call}: {e}");
    }
    all_need(DownloadsRead, &["downloads()"]);
    all_need(DownloadsWrite, &["pause_download(440)", "resume_download(620)", "cancel_download(440)", "move_download(70, 0)", "download_now(70)"]);
}

#[test]
fn downloads_start_pause_and_resume() {
    let mut w = DownloadWatch::default();
    let mut look = |list: &[(bool, bool, &'static str)]| {
        let list: Vec<_> = list.iter().map(|(queued, paused, phase)| DownloadInfo { app_id: 440, queued: *queued, paused: *paused, phase, ..Default::default() }).collect();
        w.update(&list).iter().map(|e| e.describe().0).collect::<Vec<_>>()
    };
    assert!(look(&[(true, false, "queued")]).is_empty());
    assert_eq!(look(&[(false, false, "preparing")]), ["download_started"]);
    assert!(look(&[(false, false, "downloading")]).is_empty());
    assert_eq!(look(&[(true, true, "queued")]), ["download_paused"]);
    assert_eq!(look(&[(false, false, "downloading")]), ["download_resumed"]);
    assert!(look(&[]).is_empty() && look(&[(false, false, "verifying")]).is_empty());
    assert_eq!(look(&[(false, false, "downloading")]), ["download_started"], "a new one");
}

// The store.

fn store() -> Snapshot {
    let price = StorePrice { initial: Some(995), final_: Some(199), discount: 80, currency: "USD".into(), text: Some("$1.99".into()) };
    Snapshot {
        store: Arc::new(HashMap::from([
            (440, Ok(StoreApp { app_id: 440, name: "TF2".into(), is_free: true, developers: vec!["Valve".into()], platforms: vec!["windows", "linux"], ..Default::default() })),
            (620, Ok(StoreApp { app_id: 620, name: "Portal 2".into(), price: Some(price.clone()), genres: vec!["Action".into()], dlc: vec![1, 2], ..Default::default() })),
            (2, Ok(StoreApp::default())),
            (1, Err("not found".into())),
        ])),
        searches: Arc::new(HashMap::from([("portal".to_string(), Ok(vec![StoreHit { app_id: 620, name: "Portal 2".into(), price, ..Default::default() }]))])),
        wishlist: vec![(620, 1_600_000_000), (70, 1_700_000_000)],
        app_names: Arc::new(HashMap::from([(620, "Portal 2".to_string())])),
        ..Default::default()
    }
}

#[test]
fn store_pages_prices_and_search() {
    let (s, p) = saved(
        &[StoreRead],
        r#"
        let a = app_details(620);
        storage_set("a", a.name + " " + a.genres + " " + a.price.final + " " + a.price.discount + " " + a.price.currency + " " + a.dlc + " " + (a.website == ()));
        let t = app_details(440);
        storage_set("t", t.developers[0] + " " + t.platforms + " " + t.free);
        storage_set("p", store_price(440).final + " " + store_price(440).free + " " + store_price(620).text + " " + store_price(2).error + " " + app_details(1).error);
        let s = store_search("  Portal ");
        storage_set("s", s.len() + " " + s[0].name + " " + s[0].price.final + " " + store_search(" ").len());
        let w = wishlist_items();
        storage_set("w", w[0].name + " " + w[0].added + " " + w[0].rank + " " + w[1].app_id + " " + w[1].rank + " " + wishlist());
        "#,
        store(),
    );
    assert_eq!(s["a"], "Portal 2 [\"Action\"] 199 80 USD [1, 2] true");
    assert_eq!(s["t"], "Valve [\"windows\", \"linux\"] true");
    assert_eq!(s["p"], "0 true $1.99 not for sale not found");
    assert_eq!(s["s"], "1 Portal 2 199 0");
    assert_eq!(s["w"], "Portal 2 1600000000 1 70 2 [620, 70]");
    assert!(p.drain().is_empty());
    all_need(StoreRead, &["app_details(440)", "store_price(440)", "store_search(\"x\")", "wishlist()", "wishlist_items()"]);
}

#[test]
fn store_questions_are_limited() {
    let mut p = run(
        &[StoreRead],
        r#"fn on_load() { for i in 0..5 { app_details(10); store_price(10); store_search("Half Life"); } }
           fn on_click(id) { for i in 100..200 { app_details(i); } }"#,
        Snapshot::default(),
    );
    assert_eq!(p.drain(), [Request::StoreDetails(10), Request::StoreSearch("half life".into())]);
    for _ in 0..3 {
        p.click("more");
    }
    assert!(p.error.is_none(), "{:?}", p.error);
    assert_eq!(p.drain().len(), LOOKUPS_PER_MINUTE - 2);
    assert_eq!(p.logs().iter().filter(|l| l.contains("limited")).count(), 1);
}

#[test]
fn wishlist_changes_ignore_the_order() {
    assert!(wishlist_changes(&[1, 2], &[2, 1]).is_none());
    assert!(matches!(wishlist_changes(&[1, 2], &[2, 3]), Some(HostEvent::WishlistChanged { added, removed }) if added == [3] && removed == [1]));
}

// The inventory and the market.

fn inventory() -> Snapshot {
    let item = |asset_id, name: &str, tradable, marketable, amount| InventoryItem {
        asset_id,
        class_id: 9,
        context_id: 6,
        name: name.into(),
        market_hash_name: format!("753-{name}"),
        tradable,
        marketable,
        amount,
        description: vec!["Line one".into(), " ".into()],
        ..Default::default()
    };
    Snapshot {
        inventory: Arc::new(HashMap::from([((753, 6), vec![item(1, "Card", true, true, 2), item(2, "Gem", false, true, 1), item(3, "Badge", false, false, 1), item(4, "Bg", true, true, 1)])])),
        prices: Arc::new(HashMap::from([((753, "753-Card".to_string()), 10), ((753, "753-Gem".to_string()), 3)])),
        currency: "USD".into(),
        ..Default::default()
    }
}

#[test]
fn items_and_what_they_are_worth() {
    let (s, p) = saved(
        &[InventoryRead],
        r#"
        let m = market_prices(753, ["753-Card", "753-Bg", "753-Card"]);
        storage_set("m", m["753-Card"] + " " + (m["753-Bg"] == ()) + " " + m.len() + " " + market_price(753, "753-Gem") + " " + currency());
        let i = item_info(753, 6, "1");
        storage_set("i", i.name + " " + i.price + " " + i.class_id + " " + i.description + " " + (item_info(753, 6, "99") == ()));
        storage_set("t", inventory(753, 6).len() + " " + tradable_items(753, 6).map(|x| x.name) + " " + marketable_items(753, 6).map(|x| x.name));
        let v = inventory_value(753, 6);
        storage_set("v", v.total + " " + v.priced + " " + v.unpriced + " " + v.currency);
        "#,
        inventory(),
    );
    assert_eq!(s["m"], "10 true 2 3 USD");
    assert_eq!(s["i"], "Card 10 9 [\"Line one\"] true");
    assert_eq!(s["t"], "4 [\"Card\", \"Bg\"] [\"Card\", \"Gem\", \"Bg\"]");
    assert_eq!(s["v"], "23 2 1 USD");
    assert_eq!(p.drain(), [Request::Prices(753, vec!["753-Bg".into()])], "the missing price is asked for once");
    let (_, p) = saved(&[InventoryRead], "if tradable_items(730, 2) != () || inventory_value(730, 2) != () || item_info(730, 2, \"1\") != () || inventory(730, 2) != () { throw \"loaded?\"; }", inventory());
    assert_eq!(p.drain(), [Request::LoadInventory(730, 2)]);
    // A hundred questions for prices are one request.
    let (_, p) = saved(&[InventoryRead], "for i in 0..100 { market_price(753, \"card \" + i); } market_price(730, \"case\");", inventory());
    assert!(matches!(p.drain().as_slice(), [Request::Prices(753, names), Request::Prices(730, _)] if names.len() == 100));
    all_need(InventoryRead, &["inventory(753, 6)", "market_price(753, \"x\")", "market_prices(753, [])", "item_info(753, 6, \"1\")", "tradable_items(753, 6)", "marketable_items(753, 6)", "inventory_value(753, 6)"]);
}

// Storage and timers.

#[test]
fn storage_keeps_text_and_json() {
    let p = start(
        &manifest(&[Storage], ""),
        r#"fn on_load() {
            storage_set_json("cfg", #{games: [440, 620], on: true, name: "x", none: ()});
            let c = storage_get_json("cfg");
            storage_set("seen", c.games[1] + " " + c.on + " " + c.name + " " + (c.none == ()) + " " + storage_has("cfg") + " " + storage_has("nope") + " " + (storage_get("nope") == ()));
            storage_set("plain", "hello");
            storage_set("no_json", storage_get_json("plain") == ());
            storage_set("deleted", storage_delete("plain") + " " + storage_delete("plain"));
            storage_set("keys", storage_keys().to_string());
        }"#,
        Snapshot::default(),
        &[("old", "1")],
    );
    assert!(p.error.is_none(), "{:?}", p.error);
    let s = p.take_storage().unwrap();
    assert_eq!(s["seen"], "620 true x true true false true");
    assert_eq!((s["no_json"].as_str(), s["deleted"].as_str()), ("true", "true false"));
    assert_eq!(s["keys"], "[\"cfg\", \"deleted\", \"no_json\", \"old\", \"seen\"]");
    assert!(p.take_storage().is_none(), "nothing new");
    let same = start(&manifest(&[Storage], ""), "fn on_load() { storage_set(\"old\", 1); }", Snapshot::default(), &[("old", "1")]);
    assert!(same.take_storage().is_none(), "the same value is no change");
    let p = start(&manifest(&[Storage], ""), "fn on_load() { storage_clear(); }", Snapshot::default(), &[("old", "1")]);
    assert!(p.take_storage().unwrap().is_empty());
    all_need_storage();
}

fn all_need_storage() {
    for call in ["storage_get(\"a\")", "storage_set(\"a\", 1)", "storage_get_json(\"a\")", "storage_set_json(\"a\", 1)", "storage_has(\"a\")", "storage_delete(\"a\")", "storage_keys()", "storage_clear()", "storage_size()"] {
        assert!(error(&[], &format!("{call};"), Snapshot::default()).contains("'storage'"), "{call}");
    }
}

#[test]
fn storage_is_limited() {
    let e = |body: &str| error(&[Storage], body, Snapshot::default());
    assert!(e("let s = \"x\"; for i in 0..15 { s += s; } storage_set_json(\"big\", s);").contains("too big"));
    // 1 MB holds 69 values of 15 000 characters.
    assert!(e("let s = \"x\"; for i in 0..14 { s += s; } s.truncate(15000); for i in 0..80 { storage_set(\"k\" + i, s); }").contains("full"));
    assert!(e("for i in 0..201 { storage_set(\"k\" + i, i); }").contains("200 keys"));
}

#[test]
fn timers_fire_repeat_and_cancel() {
    let mut p = run(
        &[Storage],
        r#"
        fn on_load() {
            storage_set("once", schedule_in(10));
            storage_set("every", schedule_every(60));
            let gone = schedule_at(now() + 20);
            storage_set("gone", cancel_timer(gone) + " " + cancel_timer(gone) + " " + timers().len());
        }
        fn on_timer(id) { storage_set("fired", (storage_get("fired") ?? "") + id + ","); }
        "#,
        Snapshot::default(),
    );
    let s = p.take_storage().unwrap();
    let (once, every) = (s["once"].clone(), s["every"].clone());
    assert_eq!(s["gone"], "true false 2");
    let now = api::now();
    assert!(!p.tick(now) && p.next_timer().is_some_and(|t| t >= now + 9));
    // Two minutes later: each once, though the repeating one was due twice.
    assert!(p.tick(now + 120));
    assert_eq!(p.take_storage().unwrap()["fired"], format!("{once},{every},"));
    let next = p.next_timer().unwrap();
    assert!(next > now + 120 && next <= now + 180);
    assert!(p.tick(next));
    assert_eq!(p.take_storage().unwrap()["fired"], format!("{once},{every},{every},"));
    for (call, why) in [
        ("schedule_in(1)", "at least 5"),
        ("schedule_every(0)", "at least 5"),
        ("schedule_at(now() + 1)", "at least 5"),
        ("schedule_at(now() + 99999999)", "30 days"),
        ("for i in 0..25 { schedule_in(60); }", "too many timers"),
    ] {
        assert!(error(&[], &format!("{call};"), Snapshot::default()).contains(why), "{call}");
    }
}

// The web.

#[test]
fn only_allowed_sites() {
    let sites = ["api.example.com", "*.steampowered.com", "localhost", "127.0.0.1", "2130706433", "printer.local"].map(String::from);
    for ok in ["https://api.example.com/x?y=1", "https://API.example.com:8443/", "https://store.steampowered.com/api", "https://steampowered.com/"] {
        assert!(site_allowed(ok, &sites).is_ok(), "{ok}");
    }
    for bad in [
        "http://api.example.com/",
        "https://evil.com/",
        "https://api.example.com.evil.com/",
        "https://evilsteampowered.com/",
        "https://evil.com\\.steampowered.com/",
        "https://evil.com%2f.steampowered.com/",
        "https://evil.com#.steampowered.com/",
        "https://api.example.com@evil.com/",
        "https://me:secret@api.example.com/",
        "https://localhost/",
        "https://127.0.0.1/",
        "https://2130706433/",
        "https://0x7f.1/",
        "https://[::1]/",
        "https://printer.local/",
        "https:api",
        "nonsense",
    ] {
        assert!(site_allowed(bad, &sites).is_err(), "{bad}");
    }
}

#[test]
fn requests_and_their_answers() {
    let mut p = run(
        &[Network, Storage],
        r#"
        fn on_load() {
            storage_set("a", http_fetch(#{url: "https://api.example.com/a", json: #{a: 1}, timeout: 5}));
            storage_set("b", http_fetch(#{url: "https://api.example.com/b", method: "delete", timeout: 999}));
        }
        fn on_http(id, status, body, headers) { storage_set("got", id + " " + status + " " + body + " " + headers["x-rate"]); }
        fn on_click(id) { storage_set("cancelled", http_cancel(id)); }
        "#,
        Snapshot::default(),
    );
    assert!(p.error.is_none(), "{:?}", p.error);
    let s = p.take_storage().unwrap();
    let asked = p.drain();
    assert!(matches!(&asked[0], Request::Http { method, body, headers, timeout: 5, .. } if method == "POST" && body == r#"{"a":1}"# && headers[..] == [("Content-Type".to_string(), "application/json".to_string())]), "{asked:?}");
    assert!(matches!(&asked[1], Request::Http { method, timeout: MAX_TIMEOUT, .. } if method == "DELETE"), "{asked:?}");
    let answer = |p: &mut Plugin, id: &str| p.http_done(id.parse().unwrap(), 200, "ok".into(), vec![("x-rate".into(), "5".into())]);
    p.click(&s["b"]);
    assert_eq!(p.take_storage().unwrap()["cancelled"], "true");
    answer(&mut p, &s["b"]);
    assert!(p.take_storage().is_none(), "the answer to a cancelled request is dropped");
    answer(&mut p, &s["a"]);
    assert_eq!(p.take_storage().unwrap()["got"], format!("{} 200 ok 5", s["a"]));
    answer(&mut p, &s["a"]);
    assert!(p.take_storage().is_none(), "one answer to a request");
}

#[test]
fn requests_are_limited() {
    let p = run(&[Network], "fn on_load() { for i in 0..9 { http_get(\"https://api.example.com/\" + i); } }", Snapshot::default());
    assert!(p.error.as_deref().unwrap().contains("at most 8") && p.drain().len() == MAX_WAITING);
    let e = |body: &str| error(&[Network], body, Snapshot::default());
    assert!(e(r#"http_request("TRACE", "https://api.example.com/", "", #{});"#).contains("unknown method"));
    assert!(e(r#"http_request("GET", "https://api.example.com/", "", #{Host: "evil.com"});"#).contains("can't be set"));
    all_need(Network, &["http_get(\"https://api.example.com/\")", "http_cancel(\"1\")"]);
}

// Pages.

fn page(script: &str) -> Vec<Widget> {
    let mut p = run(&[], &format!("fn page() {{ {script} }}"), Snapshot::default());
    let w = p.page(View::Window);
    assert!(p.error.is_none(), "{:?}", p.error);
    w
}

#[test]
fn widgets_are_read() {
    let w = page(
        r#"[
            #{type: "heading", text: "Hello"},
            #{type: "nonsense"}, 5,
            #{type: "badge", text: "Sale", tone: "good"},
            #{type: "metric", label: "Value", value: "$12", change: "-3%"},
            #{type: "card", title: "Box", items: [#{type: "text", text: "in"}]},
            #{type: "grid", columns: 9, items: [#{type: "pill", text: "a"}]},
            #{type: "select", id: "s", label: "Sort", options: ["name", #{value: "time", label: "Playtime"}], value: "time"},
            #{type: "slider", id: "v", label: "Volume", min: 0, max: 10, value: 42},
            #{type: "tabs", id: "t", items: ["one", "two"], value: "nope"},
            #{type: "avatar", steam_id: "76561197960265728", size: 9999},
            #{type: "chart", kind: "bar", values: [1, 2.5, "x"], labels: ["a", "b"]},
            #{type: "tooltip", text: "Hi", item: #{type: "button", id: "b", text: "B"}},
            #{type: "checkbox", id: "c", text: "C", value: true},
            #{type: "table", columns: ["A"], rows: [[1], [2]]},
            #{type: "divider"},
        ]"#,
    );
    assert_eq!(w.len(), 14, "{w:?}");
    assert_eq!(w[1], Widget::Badge { text: "Sale".into(), tone: Tone::Good });
    assert!(matches!(&w[2], Widget::Metric { tone: Tone::Bad, change: Some(c), .. } if c == "-3%"));
    assert_eq!(w[3], Widget::Card { title: "Box".into(), items: vec![Widget::Text("in".into())] });
    assert!(matches!(&w[4], Widget::Grid { columns: 6, .. }));
    assert!(matches!(&w[5], Widget::Select { options, value, .. } if options[1].1 == "Playtime" && value == "time"));
    assert!(matches!(&w[6], Widget::Slider { value: 10.0, max: 10.0, .. }), "the value stays in range");
    assert!(matches!(&w[7], Widget::Tabs { value, .. } if value == "one"), "an unknown value picks the first");
    assert_eq!(w[8], Widget::Avatar { steam_id: 76561197960265728, size: 256.0 });
    assert!(matches!(&w[9], Widget::Chart { kind: ChartKind::Bar, values, .. } if values[..] == [1.0, 2.5]));
    assert!(matches!(&w[10], Widget::Tooltip { item, .. } if matches!(**item, Widget::Button { .. })));
    assert!(matches!(&w[11], Widget::Toggle { value: true, .. }));
    assert!(matches!(&w[12], Widget::Table { rows, .. } if rows.len() == 2));
    assert_eq!(w[13], Widget::Separator);
}

#[test]
fn pages_are_limited() {
    fn inside(w: &Widget) -> &[Widget] {
        match w {
            Widget::Row(items) | Widget::Card { items, .. } | Widget::Section { items, .. } | Widget::Grid { items, .. } => items,
            Widget::Tooltip { item, .. } => std::slice::from_ref(item),
            _ => &[],
        }
    }
    fn count(ws: &[Widget]) -> usize {
        ws.iter().map(|w| 1 + count(inside(w))).sum()
    }
    fn depth(ws: &[Widget]) -> usize {
        ws.iter().map(|w| 1 + depth(inside(w))).max().unwrap_or(0)
    }
    for (kind, items) in [("row", "items: [w]"), ("card", "items: [w]"), ("tooltip", "item: w")] {
        // A box too deep is left out with all that is in it.
        let deep = page(&format!("let w = #{{type: \"text\", text: \"leaf\"}}; for i in 0..12 {{ w = #{{type: \"{kind}\", {items}}}; }} [w]"));
        assert!(depth(&deep) < MAX_DEPTH, "{kind}: {}", depth(&deep));
        let fits = page(&format!("let w = #{{type: \"text\", text: \"leaf\"}}; for i in 0..6 {{ w = #{{type: \"{kind}\", {items}}}; }} [w]"));
        assert_eq!(depth(&fits), MAX_DEPTH, "{kind}");
    }
    assert_eq!(count(&page("let a = []; for i in 0..800 { a.push(#{type: \"badge\", text: \"x\"}); } [#{type: \"grid\", items: a}]")), MAX_WIDGETS);
    assert!(matches!(&page("let v = []; for i in 0..900 { v.push(i); } [#{type: \"sparkline\", values: v}]")[0], Widget::Sparkline(v) if v.len() == 500));
}

#[test]
fn pages_in_big_picture() {
    let own = "[page]\ntitle = \"B\"\nbigpicture = true\n";
    let mut p = start(
        &manifest(&[Storage], own),
        r#"
        fn page() { [#{type: "text", text: "page in " + view_mode()}] }
        fn bigpicture_page() { [#{type: "text", text: "couch in " + view_mode()}] }
        fn on_select(id, value) { storage_set(id, value); }
        fn on_input(id, text) { storage_set("input " + id, text); }
        "#,
        Snapshot::default(),
        &[],
    );
    assert!(p.in_bigpicture());
    assert_eq!(p.page(View::BigPicture), [Widget::Text("couch in bigpicture".into())]);
    assert_eq!(p.page(View::Window), [Widget::Text("page in window".into())]);
    p.select("sort", "time");
    p.slider("vol", 5.0);
    let s = p.take_storage().unwrap();
    assert_eq!((s["sort"].as_str(), s["input vol"].as_str()), ("time", "5"));
    let mut q = start(&manifest(&[], "[page]\ntitle = \"B\"\n"), "fn page() { [#{type: \"text\", text: view_mode()}] }", Snapshot::default(), &[]);
    assert!(q.has_page() && !q.in_bigpicture(), "only if the plugin says so");
    assert_eq!(q.page(View::BigPicture), [Widget::Text("bigpicture".into())]);
}

#[test]
fn examples_run() {
    let folder = Folder::new();
    install_examples(&folder.0).unwrap();
    let (list, broken) = discover(&folder.0);
    assert!(broken.is_empty() && list.len() == EXAMPLES.len(), "{broken:?}");
    for mut p in list {
        p.set_snapshot(Rc::new(games()));
        let all = p.manifest.permissions.iter().copied().collect();
        p.start(&all, BTreeMap::new());
        assert!(p.is_running() && p.error.is_none(), "{}: {:?}", p.manifest.id, p.error);
        if p.manifest.id == "widget-gallery" {
            for tab in ["basics", "inputs", "data", "layout"] {
                p.select("tab", tab);
                let w = p.page(View::BigPicture);
                assert!(p.error.is_none() && w.len() > 3, "{tab}: {:?} {w:?}", p.error);
            }
            p.click("count");
            p.slider("level", 7.0);
            let s = p.take_storage().unwrap();
            assert_eq!((s["count"].as_str(), s["level"].as_str()), ("1", "7"));
        }
    }
}
