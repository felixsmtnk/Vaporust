//! Tests of the network part: live ones go to Steam with the saved login (#[ignore]), the rest work offline.

#[cfg(test)]
pub(crate) mod live {
    use std::future::Future;
    use std::path::{Path, PathBuf};
    use std::sync::{Arc, RwLock};
    use std::time::{Duration, Instant};
    use steam::steam_client::{Friend, InstallOptions, Job, Phase, Roster, SteamClient};

    pub fn run<T>(test: impl Future<Output = T>) -> T {
        tokio::runtime::Runtime::new().unwrap().block_on(test)
    }

    pub async fn signed_in() -> SteamClient {
        let mut c = SteamClient::new();
        c.restore_session().await.unwrap();
        c
    }

    /// The friends of the account, as they come within a few seconds.
    pub async fn friends(c: &SteamClient) -> Vec<Friend> {
        let roster: Arc<RwLock<Roster>> = Default::default();
        let _ = tokio::time::timeout(Duration::from_secs(5), c.run_friends_watcher(roster.clone())).await;
        let roster = roster.read().unwrap();
        roster.values().filter(|f| f.is_friend()).cloned().collect()
    }

    fn told<T, E: std::fmt::Display>(what: &str, result: Result<T, E>, show: impl FnOnce(T) -> String) -> bool {
        match result {
            Ok(v) => println!("ok   {what}: {}", show(v)),
            Err(e) => {
                println!("FAIL {what}: {e:#}");
                return false;
            }
        }
        true
    }

    /// Sends to ONE friend named in VAPORUST_CHAT (their name) one message of every kind: two lines with an
    /// emoticon, a sticker, the picture VAPORUST_PICTURE and a room effect. Does nothing without the name.
    #[test]
    #[ignore]
    fn chat_send_live() {
        let Ok(name) = std::env::var("VAPORUST_CHAT") else { return };
        run(async {
            let c = signed_in().await;
            let roster: Arc<RwLock<Roster>> = Default::default();
            let _ = tokio::time::timeout(Duration::from_secs(3), c.run_friends_watcher(roster.clone())).await;
            crate::net::fill_roster(&c, &roster).await.unwrap();
            let to = roster.read().unwrap().values().filter(|f| f.is_friend()).find(|f| f.persona_name.as_deref().map(str::trim) == Some(name.trim())).expect("no such friend").steam_id;
            let mut ok = told("typing", c.send_typing(to).await, |_| String::new());
            let items = c.chat_items().await.unwrap();
            let mut texts = vec![format!("Vaporust: проверка чата\nвторая строка {}", items.emoticons.first().map(|e| format!("ː{e}ː")).unwrap_or_default())];
            texts.extend(items.stickers.first().map(|s| format!("/sticker {s}")));
            texts.extend(items.effects.first().map(|s| format!("/roomeffect {s}")));
            for text in texts {
                let what = text.split_whitespace().next().unwrap_or_default().to_string();
                ok &= told(&what, c.send_chat_message(to, text).await, |m| m.modified_message.unwrap_or_default());
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
            if let Ok(path) = std::env::var("VAPORUST_PICTURE") {
                let (bytes, kind, w, h) = super::super::prepare_image(Path::new(&path)).unwrap();
                ok &= told("picture", c.upload_chat_image(to, bytes, kind, (w, h)).await, |u| u);
            }
            let (list, _) = c.chat_history(to, 10, None).await.unwrap();
            for m in list {
                println!("{} {}", m.ordinal, m.message);
            }
            assert!(ok);
        });
    }

    /// Everything that only reads: numbers, no names of people.
    #[test]
    #[ignore]
    fn account_live() {
        run(async {
            let c = signed_in().await;
            let me = c.steam_id().unwrap();
            let cc = c.ip_country().unwrap_or("US").to_string();
            println!("country {cc}, saved encrypted: {}", steam::core::config::session_is_saved());
            let mut ok = true;
            ok &= told("own games", c.fetch_owned_games().await, |v| format!("{}, played {}", v.len(), v.iter().filter(|g| g.playtime_forever_minutes > 0).count()));
            ok &= told("family games", c.fetch_family_shared_apps().await, |v| v.len().to_string());
            ok &= told("collections", c.collections().await, |v| format!("{}, with games {}, by filter {}", v.len(), v.iter().filter(|c| !c.added.is_empty()).count(), v.iter().filter(|c| c.filter.is_some()).count()));
            ok &= told("profile", c.user_profile(me).await, |p| format!("name {}, avatar {}, created {:?}", p.persona_name.is_some(), p.avatar_url.is_some(), p.created.is_some()));
            ok &= told("profile items", c.profile_items_equipped(me).await, |i| format!("frame {}, avatar {}, mini {}", i.avatar_frame.is_some(), i.animated_avatar.is_some(), i.mini_background.is_some()));
            ok &= told("chat items", c.chat_items().await, |i| format!("{} emoticons, {} stickers, {} effects", i.emoticons.len(), i.stickers.len(), i.effects.len()));
            ok &= told("chat groups", c.my_chat_groups().await, |g| g.len().to_string());
            ok &= told("achievements", c.fetch_achievements(550, "russian", me).await, |a| format!("{} of {}", a.iter().filter(|a| a.unlocked).count(), a.len()));
            ok &= told("own screenshots", c.user_screenshots(me, 0, 1, 50).await, |(n, v)| format!("{n}, here {}", v.len()));
            ok &= told("steam guard", c.guard_details().await, |_| "answered".into());
            for app in [70u32, 550] {
                ok &= told(&format!("app {app}"), c.app_info(app).await, |i| {
                    let d = i.depots();
                    format!("{:?}, languages {}, branches {}, depots {}, launch {}, cloud rules {}", i.name(), i.languages().len(), i.branches().len(), d.len(), i.launch_options().len(), i.cloud_rules().saves.len())
                });
                ok &= told("  size", c.estimate_install_size(app, None).await, |n| format!("{} MB", n / 1_000_000));
                ok &= told("  languages to install", c.install_languages(app).await, |(all, own)| format!("{}, default {own}", all.len()));
                ok &= told("  dlc", c.dlc_states(app, None).await, |v| format!("{}, owned {}", v.len(), v.iter().filter(|d| d.owned).count()));
                ok &= told("  cloud", c.cloud_saves(app).await, |v| v.len().to_string());
            }
            ok &= told("names", c.app_infos(&[10, 20, 30, 40, 50, 60]).await, |v| v.values().filter(|i| i.name().is_some()).count().to_string());
            ok &= told("store", c.fetch_store_apps(&[70, 2280], "russian", &cc).await, |v| format!("{:?}", v.iter().map(|a| (a.app_id, a.price.clone(), a.required_age, a.screenshots.len(), a.tags.len(), a.review_summary.is_some())).collect::<Vec<_>>()));
            ok &= told("wishlist", c.wishlist(me).await, |v| v.len().to_string());
            ok &= told("discounts", c.discounted_top_sellers(10, "russian", &cc).await, |v| v.len().to_string());
            ok &= told("similar", c.similar_apps(70, 5, "russian", &cc).await, |v| v.len().to_string());
            ok &= told("sales", c.active_store_events(&cc).await, |v| v.len().to_string());
            ok &= told("players", c.current_players(70).await, |n| n.to_string());
            let web = c.web_session().await.unwrap();
            ok &= told("inventory", steam::steam_client::inventory_via_lang(&web, 753, 6, "russian").await, |v| v.len().to_string());
            ok &= told("wallet", steam::steam_client::wallet_via(&web).await, |w| format!("currency {}, fees known {}", w.currency, w.fee_rules.is_some()));
            let all = friends(&c).await;
            let count = |f: fn(&Friend) -> bool| all.iter().filter(|x| f(x)).count();
            println!("friends {}, named {}, online {}, in a game {}", all.len(), count(|f| f.persona_name.is_some()), count(|f| f.persona_state.unwrap_or(0) > 0), count(|f| f.game_app_id.is_some()));
            assert!(ok && !all.is_empty());
        });
    }

    /// Which installed games want an update, and what Steam says about their own language files.
    #[test]
    #[ignore]
    fn installed_live() {
        let games: Vec<_> = crate::local::scan_games(&crate::local::find_steam().unwrap().dir).into_iter().filter(|g| g.ready).collect();
        let manifests: Vec<_> = games.iter().map(crate::local::appmanifest_path).collect();
        run(async {
            let c = signed_in().await;
            let start = Instant::now();
            let ids = c.games_needing_update(&manifests).await.unwrap();
            let names: Vec<_> = games.iter().filter(|g| ids.contains(&g.appid)).map(|g| g.name.as_str()).collect();
            println!("checked {} in {:.1} s, need an update: {names:?}", games.len(), start.elapsed().as_secs_f32());
            for (g, manifest) in games.iter().zip(&manifests) {
                let Ok(info) = c.app_info(g.appid).await else { continue };
                let own: std::collections::BTreeSet<_> =
                    info.depots().into_iter().filter(|d| d.from_app.is_none() && d.dlc == 0 && !d.language.is_empty()).map(|d| d.language).collect();
                if !own.is_empty() {
                    println!("{} ({}, {} MB): {own:?}, now {:?}", g.name, g.appid, g.size / 1_000_000, crate::local::read_acf(manifest).mounted_language);
                }
            }
        });
    }

    /// Run an operation and tell how fast it went.
    async fn done(what: &str, job: Arc<Job>, work: impl Future<Output = anyhow::Result<()>>) {
        let start = Instant::now();
        work.await.unwrap_or_else(|e| panic!("{what}: {e:#}"));
        println!("{what}: {:.1} s, fetched {} of {}", start.elapsed().as_secs_f32(), job.fetched(), job.total());
    }

    fn files_in(dir: &Path) -> usize {
        std::fs::read_dir(dir).map_or(0, |list| list.flatten().map(|e| if e.path().is_dir() { files_in(&e.path()) } else { 1 }).sum())
    }

    /// A game that is not installed in Steam (Ricochet, 5 MB) in a library of its own (VAPORUST_DUMP):
    /// install, repair a spoiled file, update from an "old" version, change the language there and back,
    /// move, all without Steam.
    #[test]
    #[ignore]
    fn files_live() {
        let app = 60u32;
        let steam = crate::local::find_steam().unwrap();
        assert!(!crate::local::scan_games(&steam.dir).iter().any(|g| g.appid == app), "it is installed in Steam: not touched");
        let root = PathBuf::from(std::env::var("VAPORUST_DUMP").unwrap()).join(format!("files_{}", std::process::id()));
        let (lib, other) = (root.join("lib"), root.join("other"));
        for l in [&lib, &other] {
            std::fs::create_dir_all(l.join("steamapps")).unwrap();
        }
        let acf = lib.join("steamapps").join(format!("appmanifest_{app}.acf"));
        let dir = lib.join("steamapps").join("common").join("Half-Life");
        run(async {
            let c = signed_in().await;
            let job = Arc::new(Job::default());
            let options = InstallOptions { library: lib.clone(), language: Some("english".into()), ..Default::default() };
            done("install", job.clone(), c.install_game(app, options, &job)).await;
            assert_eq!(job.phase(), Phase::Downloading);
            let info = crate::local::read_acf(&acf);
            assert_eq!((info.state_flags, info.files_language()), (4, "english"));
            let (files, versions) = (files_in(&dir), crate::local::installed_depots(&acf));
            println!("{files} files, depots {versions:?}");
            assert!(files > 20 && c.games_needing_update(std::slice::from_ref(&acf)).await.unwrap().is_empty());

            // A spoiled file is put right.
            let victim = dir.join("ricochet").join("liblist.gam");
            let good = std::fs::read(&victim).unwrap();
            std::fs::write(&victim, vec![b'x'; good.len()]).unwrap();
            let job = Arc::new(Job::default());
            done("verify", job.clone(), c.verify_game(&acf, &job)).await;
            assert!(std::fs::read(&victim).unwrap() == good && job.fetched() > 0 && job.fetched() < job.total());

            // An "old" version, and what Steam alone writes into the record.
            let old = versions.keys().map(|d| (*d, 1111)).collect();
            crate::local::write_depot_versions(&acf, &old, Some("1"), 6).unwrap();
            let mut text = std::fs::read_to_string(&acf).unwrap();
            text.insert_str(text.rfind('}').unwrap(), "\t\"InstallScripts\"\n\t{\n\t\t\"5\"\t\t\"run.vdf\"\n\t}\n");
            std::fs::write(&acf, text).unwrap();
            assert_eq!(c.games_needing_update(std::slice::from_ref(&acf)).await.unwrap(), [app]);
            let job = Arc::new(Job::default());
            done("update", job.clone(), c.update_game(&acf, &job)).await;
            assert_eq!(crate::local::installed_depots(&acf), versions);
            let text = std::fs::read_to_string(&acf).unwrap();
            assert!(text.contains("run.vdf") && crate::local::read_acf(&acf).state_flags == 4, "{text}");

            // French: its own depot 62 is downloaded, 72 is shared from Half-Life (a made-up record of it).
            let half_life = lib.join("steamapps").join("appmanifest_70.acf");
            std::fs::write(&half_life, "\"AppState\"\n{\n\t\"appid\"\t\t\"70\"\n\t\"InstalledDepots\"\n\t{\n\t\t\"72\"\n\t\t{\n\t\t\t\"manifest\"\t\t\"491735997354925434\"\n\t\t\t\"size\"\t\t\"1\"\n\t\t}\n\t}\n}\n").unwrap();
            let (st, ctx, abort): (crate::net::Shared, _, _) = Default::default();
            for (lang, more) in [("french", true), ("english", false)] {
                crate::net::switch_language(&c, app, &acf, lang, &abort, &st, &ctx).await.unwrap();
                let (i, now) = (crate::local::read_acf(&acf), files_in(&dir));
                println!("{lang}: {now} files");
                assert_eq!((i.user_language.as_str(), i.mounted_language.as_str(), i.state_flags), (lang, lang, 4));
                assert_eq!(crate::local::installed_depots(&acf).contains_key(&62), more);
                assert_eq!(crate::local::shared_depots(&acf).contains_key(&72), more);
                assert_eq!(now > files, more);
            }

            std::fs::remove_file(half_life).unwrap();
            let job = Arc::new(Job::default());
            done("move", job.clone(), async { c.move_install(c.plan_move(app, &acf, &other).await?, &job).await }).await;
            assert!(!dir.exists() && !acf.exists());
            assert_eq!(files_in(&other.join("steamapps").join("common").join("Half-Life")), files);
        });
        // Only what this test made.
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// A game over 50 MB that is not installed (VAPORUST_APP) with a speed limit put on after 8 seconds, then stopped.
    #[test]
    #[ignore]
    fn download_limit_live() {
        let app: u32 = std::env::var("VAPORUST_APP").unwrap().parse().unwrap();
        let lib = PathBuf::from(std::env::var("VAPORUST_DUMP").unwrap()).join(format!("limit_{}", std::process::id()));
        std::fs::create_dir_all(lib.join("steamapps")).unwrap();
        run(async {
            let c = signed_in().await;
            let job = Arc::new(Job::default());
            let options = InstallOptions { library: lib.clone(), ..Default::default() };
            let (c2, job2) = (c.clone(), job.clone());
            let work = tokio::spawn(async move { c2.install_game(app, options, &job2).await });
            tokio::time::sleep(Duration::from_secs(8)).await;
            steam::steam_client::set_download_limit_now(8000);
            tokio::time::sleep(Duration::from_secs(2)).await;
            let (before, start) = (job.fetched(), Instant::now());
            println!("without a limit: {} MB in 10 s", before / 1_000_000);
            tokio::time::sleep(Duration::from_secs(10)).await;
            println!("limit of 1 MB/s: {:.2} MB/s", (job.fetched() - before) as f64 / 1e6 / start.elapsed().as_secs_f64());
            job.abort.store(true, std::sync::atomic::Ordering::Relaxed);
            let stop = Instant::now();
            println!("stopped in {:.1} s: {:?}", stop.elapsed().as_secs_f32(), work.await.unwrap().map_err(|e| e.to_string()));
        });
        std::fs::remove_dir_all(&lib).unwrap();
    }

    /// Small games of the account that are not on this PC (for the tests above).
    #[test]
    #[ignore]
    fn small_games_live() {
        let steam = crate::local::find_steam().unwrap();
        let installed: std::collections::HashSet<u32> = crate::local::scan_games(&steam.dir).iter().map(|g| g.appid).collect();
        run(async {
            let c = signed_in().await;
            let mut out = Vec::new();
            for g in c.fetch_owned_games().await.unwrap().into_iter().filter(|g| !installed.contains(&g.app_id)).take(120) {
                if let Ok(size @ 1..200_000_000) = c.estimate_install_size(g.app_id, None).await {
                    out.push((size, g.app_id, g.name));
                }
            }
            out.sort();
            for (size, id, name) in out {
                println!("{id} {name}: {} MB", size / 1_000_000);
            }
        });
    }

    /// Which games of the account have a licence agreement, and what its page answers. Reads only.
    #[test]
    #[ignore]
    fn eulas_live() {
        run(async {
            let c = signed_in().await;
            let mut seen = 0;
            for g in c.fetch_owned_games().await.unwrap() {
                for e in c.eulas(g.app_id).await.unwrap_or_default() {
                    println!("{} {}: {e:?}", g.app_id, g.name);
                    seen += 1;
                    if seen <= 3 {
                        let url = e.url.clone();
                        let r = tokio::task::spawn_blocking(move || crate::http::get(&format!("{}{}eulaLang=russian&json=1", url.replace("http://", "https://"), if url.contains('?') { '&' } else { '?' }), 4 << 20, &|| true)).await.unwrap();
                        println!("   {}", r.map(|(b, t)| format!("{t:?} {}", String::from_utf8_lossy(&b).chars().take(900).collect::<String>())).unwrap_or_else(|e| e));
                    }
                }
            }
        });
    }

    /// "No network" without pulling the cable: a proxy that is not there. It must look like a lost connection,
    /// not like a refused login.
    #[test]
    #[ignore]
    fn offline_live() {
        for v in ["HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY"] {
            std::env::set_var(v, "http://127.0.0.1:9");
        }
        run(async {
            let start = Instant::now();
            let e = SteamClient::new().restore_session().await.expect_err("no network");
            println!("{:.1} s, {:?}: {e:#}", start.elapsed().as_secs_f32(), steam::core::error::classify(&e).kind);
            assert!(crate::net::network_failure(&e).await);
        });
    }

    /// What uninstalling a game in a shared folder would delete (Counter-Strike, or VAPORUST_APP). Deletes nothing.
    #[test]
    #[ignore]
    fn shared_plan_live() {
        let appid: u32 = std::env::var("VAPORUST_APP").ok().and_then(|v| v.parse().ok()).unwrap_or(10);
        let games = crate::local::scan_games(&crate::local::find_steam().unwrap().dir);
        let me = games.iter().find(|g| g.appid == appid).expect("the game is not installed");
        let same = |g: &&crate::local::Game| g.appid != appid && g.dir.to_string_lossy().eq_ignore_ascii_case(&me.dir.to_string_lossy());
        let others: Vec<u32> = games.iter().filter(same).map(|g| g.appid).collect();
        let steamapps = me.dir.parent().unwrap().parent().unwrap();
        run(async {
            let c = signed_in().await;
            let list = crate::net::shared_remove_list(&c, appid, steamapps, &others).await.unwrap();
            let mut tops = std::collections::BTreeMap::<String, usize>::new();
            for f in &list {
                *tops.entry(f.split(['/', '\\']).next().unwrap_or("").to_lowercase()).or_default() += 1;
            }
            println!("{} ({appid}), neighbours {others:?}: {} files, {tops:?}", me.name, list.len());
        });
    }

    /// One request fills the list of friends (counts only).
    #[test]
    #[ignore]
    fn roster_fill_live() {
        run(async {
            let c = signed_in().await;
            let roster: Arc<RwLock<Roster>> = Default::default();
            let (c2, r2) = (c.clone(), roster.clone());
            tokio::spawn(async move { c2.run_friends_watcher(r2).await });
            tokio::time::sleep(Duration::from_millis(1500)).await;
            crate::net::fill_roster(&c, &roster).await.unwrap();
            let all = roster.read().unwrap();
            let named = all.values().filter(|f| f.is_friend() && f.persona_name.is_some()).count();
            println!("friends {}, named {named}", all.values().filter(|f| f.is_friend()).count());
            assert!(named > 0 && named == all.values().filter(|f| f.is_friend()).count());
        });
    }
}

#[cfg(test)]
mod family_busy {
    use std::{collections::HashMap, sync::Arc};

    /// A shared game is busy only when others play every copy of it.
    #[test]
    fn copies_of_a_shared_game() {
        let shared = |app_id| steam::steam_client::SharedApp { app_id, name: String::new(), owner_steamid: None, last_played: None };
        let mut n = crate::NetState { my_id: Some(1), family: Arc::new(vec![shared(420)]), ..Default::default() };
        let set = |v: &[u64]| Arc::new(HashMap::from([(420, v.to_vec())]));
        // Nobody plays; the owners are not known yet.
        assert_eq!(crate::family_busy(&n, 420), None);
        n.family_running = set(&[2]);
        assert_eq!(crate::family_busy(&n, 420), None);
        n.family_owners = set(&[2]);
        assert_eq!(crate::family_busy(&n, 420), Some(vec![2]));
        // Two copies, one is free; I play one myself.
        n.family_owners = set(&[2, 3]);
        assert_eq!(crate::family_busy(&n, 420), None);
        n.family_running = set(&[1, 2]);
        assert_eq!(crate::family_busy(&n, 420), None);
        n.family_running = set(&[2, 3]);
        assert_eq!(crate::family_busy(&n, 420), Some(vec![2, 3]));
        // Not a shared game.
        assert_eq!(crate::family_busy(&n, 70), None);
    }

    /// Live: Steam answers with the owners and the list of what is played now (numbers only).
    #[test]
    #[ignore]
    fn family_running_live() {
        use tokio_stream::StreamExt;
        tokio::runtime::Runtime::new().unwrap().block_on(async {
            let mut c = steam::steam_client::SteamClient::new();
            c.restore_session().await.unwrap();
            let Some((owners, s)) = c.family_running().await.unwrap() else { return println!("not in a family") };
            let mut s = std::pin::pin!(s);
            let first = tokio::time::timeout(std::time::Duration::from_secs(15), s.next()).await;
            println!("shared {}, most copies {:?}, playing now {:?}", owners.len(), owners.values().map(|o| o.len()).max(), first.map(|l| l.map(|l| l.len())));
        });
    }
}

#[cfg(test)]
mod session_tests {
    use crate::net::*;

    /// Both tests change the shared login number - one at a time.
    static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

    /// A response of a previous-login task arriving after a logout or a new login is not written;
    /// tasks of the current login and normal code write as before.
    #[test]
    fn stale_task_writes_are_dropped() {
        let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let rt = tokio::runtime::Runtime::new().unwrap();
        let st: Shared = Arc::new(SharedNet::default());
        let ctx = egui::Context::default();
        rt.block_on(async {
            let (tx, rx) = tokio::sync::oneshot::channel::<()>();
            let (st2, ctx2) = (st.clone(), ctx.clone());
            let old = spawn_session(async move {
                let _ = rx.await; // a "long request" of the old account
                upd(&st2, &ctx2, |s| s.message = "old account".into());
            });
            // While the request was running, another account logged in.
            SESSION_GEN.fetch_add(1, Ordering::Relaxed);
            let _ = tx.send(());
            old.await.unwrap();
            assert!(st.lock().unwrap().message.is_empty(), "an answer from the previous login is dropped");
            let (st3, ctx3) = (st.clone(), ctx.clone());
            spawn_session(async move { upd(&st3, &ctx3, |s| s.message = "new".into()) }).await.unwrap();
            assert_eq!(st.lock().unwrap().message, "new");
        });
        upd(&st, &ctx, |s| s.message = "outside tasks".into());
        assert_eq!(st.lock().unwrap().message, "outside tasks");
    }

    /// QA-03: a subtask started from a login task also counts as that login's task - even if
    /// it started after the account switch.
    #[test]
    fn child_tasks_inherit_session() {
        let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let rt = tokio::runtime::Runtime::new().unwrap();
        let st: Shared = Arc::new(SharedNet::default());
        let ctx = egui::Context::default();
        rt.block_on(async {
            let (tx, rx) = tokio::sync::oneshot::channel::<()>();
            let (st2, ctx2) = (st.clone(), ctx.clone());
            let parent = spawn_session(async move {
                let _ = rx.await;
                // The subtask is created after the login switch.
                spawn_session(async move { upd(&st2, &ctx2, |s| s.message = "subtask answer".into()) }).await.unwrap();
            });
            SESSION_GEN.fetch_add(1, Ordering::Relaxed);
            let _ = tx.send(());
            parent.await.unwrap();
            assert!(st.lock().unwrap().message.is_empty(), "a subtask of the previous login wrote nothing");
        });
    }
}

#[cfg(test)]
mod merge_tests {
    use crate::net::{merge_history, ChatLine};

    fn l(from_self: bool, text: &str, time: u64) -> ChatLine {
        ChatLine { from_self, text: text.into(), time, ..Default::default() }
    }

    /// A late history response does not remove a message sent while it was loading.
    #[test]
    fn late_history_keeps_new_lines() {
        let history = vec![l(false, "hi", 1000), l(true, "how are you", 1010)];
        let current = vec![l(true, "how are you", 1012), l(true, "new", 1100)];
        let m = merge_history(history, current);
        let texts: Vec<&str> = m.iter().map(|x| x.text.as_str()).collect();
        assert_eq!(texts, vec!["hi", "how are you", "new"], "no duplicates, the new line is kept");
        // Old lines that are not in the history (long ago) are not added.
        let m = merge_history(vec![l(false, "a", 5000)], vec![l(false, "old", 100)]);
        assert_eq!(m.len(), 1);
    }

    /// Two identical messages in a row are two messages: a history line covers only one.
    #[test]
    fn same_text_twice_is_not_dup() {
        let current = vec![l(true, "yes", 1000), l(true, "yes", 1060)];
        assert_eq!(merge_history(vec![l(false, "hi", 990)], current.clone()).len(), 3);
        assert_eq!(merge_history(vec![l(true, "yes", 1000)], current).len(), 2);
    }

    /// A new "yes" sent while the history (with an older "yes" a minute ago) was loading stays on screen.
    #[test]
    fn new_message_not_swallowed_by_older_same_text() {
        let merged = merge_history(vec![l(true, "yes", 1000)], vec![l(true, "yes", 1060)]);
        assert_eq!(merged.iter().map(|m| m.time).collect::<Vec<_>>(), vec![1000, 1060]);
    }

    fn x(from_self: bool, text: &str, time: u64, ordinal: u32) -> ChatLine {
        ChatLine { from_self, text: text.into(), time, ordinal, exact: true, ..Default::default() }
    }

    /// Lines with a server identity: two separate "yes" one second (or zero seconds) apart are
    /// two messages, even when the history arrives late and holds only the first one.
    #[test]
    fn quick_repeats_with_server_ids() {
        for from_self in [true, false] {
            // History has "yes" at 1000; on screen only the new "yes" at 1001 (arrived after the request).
            let m = merge_history(vec![x(from_self, "yes", 1000, 0)], vec![x(from_self, "yes", 1001, 0)]);
            assert_eq!(m.len(), 2, "one second later");
            // Same second, next ordinal.
            let m = merge_history(vec![x(from_self, "yes", 1000, 0)], vec![x(from_self, "yes", 1000, 1)]);
            assert_eq!(m.len(), 2, "in the same second");
            assert_eq!(m.iter().map(|l| l.ordinal).collect::<Vec<_>>(), vec![0, 1]);
            // The same message seen twice is one line.
            let m = merge_history(vec![x(from_self, "yes", 1000, 1)], vec![x(from_self, "yes", 1000, 1)]);
            assert_eq!(m.len(), 1, "the same message");
            // Server rewrote the text (sticker command): still one message by its identity.
            let m = merge_history(vec![x(from_self, "[sticker]", 1000, 0)], vec![x(from_self, "/sticker A", 1000, 0)]);
            assert_eq!(m.len(), 1, "text changed by the server");
        }
    }
}
