//! What plugins see (vendor/plugins, API of SteamInRust 0.23): the snapshot of the account, friends,
//! library, downloads, wishlist, achievements and inventory, and the lookups plugins ask for (store
//! pages, store search, market prices). Only the parts that some running plugin has a permission for
//! are collected.

use crate::net::{Cmd, NetState};
use crate::{LauncherApp, Row};
use plugins::{model, DownloadInfo, GameInfo, HostEvent, Permission, Snapshot, StoreApp, StoreHit, StorePrice};
use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Store lookups on their way at once (Steam's store limits how often it may be asked).
const LOOKUPS: usize = 2;
/// Market prices are asked one by one with this pause: Steam blocks frequent questions for a while.
const PRICE_PAUSE: Duration = Duration::from_secs(4);
const PRICE_QUEUE: usize = 500;

enum Lookup {
    App(u32),
    Search(String),
}

enum Found {
    App(u32, Result<StoreApp, String>),
    Search(String, Result<Vec<StoreHit>, String>),
}

type Lists<T> = Arc<HashMap<u32, Result<Vec<T>, String>>>;

#[derive(Default)]
pub struct Data {
    /// The library as plugins see it, and the row map it was made from.
    library: Option<(Arc<HashMap<u32, Row>>, Arc<Vec<GameInfo>>)>,
    /// Installed games at the last look (None - not looked yet).
    installed: Option<HashMap<u32, String>>,
    friends: Vec<(u64, String, String, Option<String>)>,
    downloads: Vec<DownloadInfo>,
    watch: plugins::DownloadWatch,
    wishlist: Option<Vec<u32>>,
    wishlist_asked: bool,
    /// Store pages and searches, for the language and country they were asked in.
    store: Arc<HashMap<u32, Result<StoreApp, String>>>,
    searches: Arc<HashMap<String, Result<Vec<StoreHit>, String>>>,
    store_for: (String, String),
    lookups: VecDeque<Lookup>,
    flying: usize,
    channel: Option<(Sender<Found>, Receiver<Found>)>,
    /// Achievement lists as plugins see them, and the lists they were made from.
    achievements: Option<(Lists<aurelia::steam_client::GameAchievement>, Lists<model::Achievement>)>,
    unlocks: plugins::AchievementWatch,
    ach_asked: HashSet<u32>,
    progress_asked: HashSet<u32>,
    progress_seen: usize,
    /// Inventories the plugins asked for.
    inv_asked: HashSet<(u32, u32)>,
    inventory: Arc<HashMap<(u32, u64), Vec<model::InventoryItem>>>,
    prices: Arc<HashMap<(u32, String), u64>>,
    prices_seen: usize,
    price_queue: VecDeque<(u32, String)>,
    price_at: Option<Instant>,
}

impl Data {
    pub fn load_achievements(&mut self, tx: &tokio::sync::mpsc::UnboundedSender<Cmd>, appid: u32, again: bool) {
        if self.ach_asked.insert(appid) || again {
            let _ = tx.send(Cmd::Achievements(appid));
        }
    }

    pub fn load_progress(&mut self, tx: &tokio::sync::mpsc::UnboundedSender<Cmd>, apps: Vec<u32>) {
        let new: Vec<u32> = apps.into_iter().filter(|a| self.progress_asked.insert(*a)).collect();
        for part in new.chunks(100) {
            let _ = tx.send(Cmd::AchProgress(part.to_vec()));
        }
    }

    pub fn load_inventory(&mut self, tx: &tokio::sync::mpsc::UnboundedSender<Cmd>, net: &NetState, appid: u32, ctx: u64) {
        let Ok(ctx) = u32::try_from(ctx) else { return };
        if self.inv_asked.insert((appid, ctx)) {
            let mut s = net.inv.lock().unwrap();
            if s.wallet.is_none() {
                let _ = tx.send(Cmd::Inv(crate::invent::InvCmd::Wallet));
            }
            if !s.items.contains_key(&(appid, ctx)) && s.loading.insert((appid, ctx)) {
                let _ = tx.send(Cmd::Inv(crate::invent::InvCmd::Items { appid, ctx }));
            }
        }
    }

    pub fn load_prices(&mut self, appid: u32, names: Vec<String>) {
        for n in names {
            let key = (appid, n);
            if self.price_queue.len() < PRICE_QUEUE && !self.prices.contains_key(&key) && !self.price_queue.contains(&key) {
                self.price_queue.push_back(key);
            }
        }
    }

    pub fn store_page(&mut self, appid: u32) {
        self.lookups.push_back(Lookup::App(appid));
    }

    pub fn store_search(&mut self, term: String) {
        self.lookups.push_back(Lookup::Search(term));
    }

    /// The game's achievements are known, so the ones unlocked while playing can be told.
    pub fn knows_achievements(&self, appid: u32) -> bool {
        self.unlocks.knows(appid)
    }

    /// Start waiting lookups, take in finished ones.
    fn run_lookups(&mut self, ctx: &eframe::egui::Context, country: &str, events: &mut Vec<HostEvent>) {
        let now_for = (crate::lang::steam().to_string(), country.to_string());
        let (tx, rx) = self.channel.get_or_insert_with(std::sync::mpsc::channel);
        while let Ok(f) = rx.try_recv() {
            self.flying -= 1;
            match f {
                Found::App(id, r) => {
                    Arc::make_mut(&mut self.store).insert(id, r);
                    events.push(HostEvent::AppDetailsLoaded { app_id: id });
                }
                Found::Search(term, r) => {
                    Arc::make_mut(&mut self.searches).insert(term.clone(), r);
                    events.push(HostEvent::StoreSearchLoaded { term });
                }
            }
        }
        // Another language or region: names and prices are asked again.
        if self.store_for != now_for {
            self.store_for = now_for;
            self.store = Default::default();
            self.searches = Default::default();
        }
        while self.flying < LOOKUPS {
            let Some(l) = self.lookups.pop_front() else { break };
            self.flying += 1;
            let (tx, ctx, cc) = (tx.clone(), ctx.clone(), country.to_string());
            std::thread::spawn(move || {
                let _ = tx.send(match l {
                    Lookup::App(id) => Found::App(id, store_app(id, &cc)),
                    Lookup::Search(t) => {
                        let r = store_search(&t, &cc);
                        Found::Search(t, r)
                    }
                });
                ctx.request_repaint();
            });
        }
    }
}

fn status_name(state: Option<u32>) -> &'static str {
    match state.unwrap_or(0) {
        0 => "Offline",
        2 => "Busy",
        3 | 4 => "Away",
        7 => "Invisible",
        _ => "Online",
    }
}

/// Collect what the running plugins may read. Also: events that come from comparing with the last
/// look, and whether something changed that a plugin page may be showing.
pub fn collect(app: &mut LauncherApp, ctx: &eframe::egui::Context, net: &NetState, needs: &BTreeSet<Permission>) -> (Snapshot, Vec<HostEvent>, bool) {
    let has = |p: Permission| needs.contains(&p);
    let mut d = std::mem::take(&mut app.plugin_host.data);
    let mut events = Vec::new();
    let mut changed = false;

    let me = net.my_id.map(|id| {
        let name = match net.profiles.get(&id) {
            Some(Ok(p)) => p.persona_name.clone().unwrap_or_default(),
            _ => String::new(),
        };
        (id, name, status_name(Some(app.settings.persona)).to_string())
    });

    let mut friends = Vec::new();
    if has(Permission::FriendsRead) {
        if let Ok(roster) = net.roster.read() {
            friends = roster
                .values()
                .filter(|f| f.relationship == 3 && (f.steam_id >> 52) & 0xF == 1)
                .map(|f| {
                    let game = f.game_name.clone().filter(|g| !g.is_empty()).or_else(|| f.game_app_id.filter(|a| *a > 0).and_then(|a| net.app_names.get(&a).cloned()));
                    (f.steam_id, f.persona_name.clone().unwrap_or_default(), status_name(f.persona_state).to_string(), game)
                })
                .collect();
        }
        friends.sort_unstable();
        changed |= friends != d.friends;
        d.friends.clone_from(&friends);
    }

    let mut library = Arc::new(Vec::new());
    if has(Permission::LibraryRead) || has(Permission::GamesLaunch) {
        let rows = app.row_map(net);
        library = match &d.library {
            Some((from, list)) if Arc::ptr_eq(from, &rows) => list.clone(),
            _ => {
                changed = true;
                let mut list: Vec<GameInfo> = rows.values().map(game_info).collect();
                list.sort_unstable_by_key(|g| g.app_id);
                let list = Arc::new(list);
                d.library = Some((rows, list.clone()));
                list
            }
        };
        let now: HashMap<u32, String> = library.iter().filter(|g| g.installed).map(|g| (g.app_id, g.name.clone())).collect();
        if let Some(before) = &d.installed {
            events.extend(now.iter().filter(|(a, _)| !before.contains_key(a)).map(|(a, n)| HostEvent::GameInstalled { app_id: *a, name: n.clone() }));
            events.extend(before.iter().filter(|(a, _)| !now.contains_key(a)).map(|(a, n)| HostEvent::GameUninstalled { app_id: *a, name: n.clone() }));
        }
        d.installed = Some(now);
    }

    let downloads = if has(Permission::DownloadsRead) || has(Permission::DownloadsWrite) { downloads(app, net) } else { Vec::new() };
    changed |= downloads != d.downloads;
    for x in &downloads {
        let phase = if x.queued { model::DownloadPhase::Queued } else { model::DownloadPhase::Downloading };
        events.extend(d.watch.update(&model::DownloadStatus { app_id: x.app_id, phase, paused: x.paused }));
    }
    for old in d.downloads.iter().filter(|o| !downloads.iter().any(|x| x.app_id == o.app_id)) {
        d.watch.forget(old.app_id);
    }
    d.downloads.clone_from(&downloads);

    let mut snap = Snapshot { me, friends, library, downloads, language: crate::lang::code().into(), ..Default::default() };

    if has(Permission::StoreRead) {
        let country = {
            let st = net.store.lock().unwrap();
            if let Some(Ok(w)) = &st.wishlist {
                if d.wishlist.as_ref() != Some(w) {
                    if let Some(before) = &d.wishlist {
                        events.extend(plugins::wishlist_changes(before, w));
                    }
                    d.wishlist = Some(w.clone());
                    changed = true;
                }
                let added = crate::store::WISH_ADDED.lock().unwrap();
                snap.wishlist = w.iter().map(|a| (*a, added.get(a).copied().unwrap_or(0))).collect();
                snap.app_names = Arc::new(w.iter().filter_map(|a| Some((*a, st.apps.get(a).map(|x| &x.name).or_else(|| net.app_names.get(a))?.clone()))).collect());
            } else if st.wishlist.is_none() && net.account.is_some() && !d.wishlist_asked {
                d.wishlist_asked = true;
                let _ = app.tx.send(Cmd::Store(crate::store::StoreCmd::Wishlist));
            }
            st.country.clone()
        };
        d.run_lookups(ctx, &country, &mut events);
        snap.store = d.store.clone();
        snap.searches = d.searches.clone();
    }

    if has(Permission::AchievementsRead) {
        if d.achievements.as_ref().is_none_or(|(from, _)| !Arc::ptr_eq(from, &net.achievements)) {
            changed = true;
            let all: HashMap<_, _> = net.achievements.iter().map(|(a, r)| (*a, r.as_ref().map(|l| l.iter().map(achievement).collect::<Vec<_>>()).map_err(Clone::clone))).collect();
            for (a, l) in all.iter().filter_map(|(a, r)| Some((a, r.as_ref().ok()?))) {
                events.extend(d.unlocks.update(*a, l));
            }
            d.achievements = Some((net.achievements.clone(), Arc::new(all)));
        }
        let lists = d.achievements.as_ref().map(|a| a.1.clone()).unwrap_or_default();
        let mut progress = net.ach_progress.clone();
        // A loaded list is fresher than Steam's summary.
        progress.extend(lists.iter().filter_map(|(a, r)| Some((*a, r.as_ref().ok().map(|l| (l.iter().filter(|x| x.unlocked).count() as u32, l.len() as u32))?))));
        changed |= progress.len() != std::mem::replace(&mut d.progress_seen, progress.len());
        snap.achievements = lists;
        snap.achievement_progress = Arc::new(progress);
    }

    if has(Permission::InventoryRead) {
        let s = net.inv.lock().unwrap();
        for key in &d.inv_asked {
            let to = (key.0, key.1 as u64);
            if d.inventory.contains_key(&to) || s.loading.contains(key) {
                continue;
            }
            if let Some(r) = s.items.get(key) {
                let list = r.as_ref().map(|l| l.iter().map(|i| item(i, key.1)).collect()).unwrap_or_default();
                Arc::make_mut(&mut d.inventory).insert(to, list);
                changed = true;
            }
        }
        if s.prices.len() != d.prices_seen {
            d.prices_seen = s.prices.len();
            d.prices = Arc::new(s.prices.iter().filter_map(|(k, r)| Some((k.clone(), cents(r.as_ref().ok()?.lowest_price.as_deref()?)?))).collect());
            changed = true;
        }
        if let Some(Ok(w)) = &s.wallet {
            // "12.34 EUR"; a currency Aurelia has no code for ends with "(currency 37)".
            snap.currency = w.formatted.rsplit(' ').next().filter(|c| c.chars().all(char::is_alphabetic)).unwrap_or_default().to_string();
            // Prices come in the wallet's currency, so they wait until it is known.
            if d.price_at.is_none_or(|t| t.elapsed() > PRICE_PAUSE) {
                while let Some((appid, name)) = d.price_queue.pop_front() {
                    if !s.prices.contains_key(&(appid, name.clone())) {
                        d.price_at = Some(Instant::now());
                        let _ = app.tx.send(Cmd::Inv(crate::invent::InvCmd::Price { appid, name }));
                        break;
                    }
                }
            }
        }
        snap.inventory = d.inventory.clone();
        snap.prices = d.prices.clone();
    }
    app.plugin_host.data = d;
    (snap, events, changed)
}

fn game_info(r: &Row) -> GameInfo {
    let known = |v: u64| (v > 0).then_some(v);
    GameInfo {
        app_id: r.appid,
        name: r.name.clone(),
        installed: r.ready,
        owned: !r.family && r.playtime_min.is_some() && !crate::custom::is_custom(r.appid),
        playtime_minutes: r.playtime_min.unwrap_or(0) as u64,
        last_played: known(r.last_played),
        size_on_disk: known(r.size),
        update_required: r.needs_update,
        kind: "game".into(),
        os_list: String::new(),
        ..Default::default()
    }
}

/// The running download, then the queue in order.
fn downloads(app: &LauncherApp, net: &NetState) -> Vec<DownloadInfo> {
    let running = net.install.as_ref().filter(|i| i.active());
    let now = running.map(|i| DownloadInfo {
        app_id: i.appid,
        name: i.name.clone(),
        progress: if i.total > 0 { (i.done as f32 / i.total as f32).clamp(0.0, 1.0) } else { 0.0 },
        bytes_per_second: i.speed.max(0.0) as u64,
        phase: match (i.download, i.total) {
            (false, _) => "verifying",
            (true, 0) => "preparing",
            _ => "downloading",
        },
        bytes_done: i.done,
        bytes_total: i.total,
        ..Default::default()
    });
    let queue = app.settings.downloads.iter().filter(|q| running.is_none_or(|i| i.appid != q.appid));
    now.into_iter().chain(queue.map(|q| DownloadInfo { app_id: q.appid, name: q.name.clone(), paused: q.paused, queued: true, phase: "queued", ..Default::default() })).collect()
}

fn achievement(a: &aurelia::steam_client::GameAchievement) -> model::Achievement {
    model::Achievement {
        name: a.name.clone(),
        description: a.description.clone(),
        icon: a.icon_unlocked.clone(),
        icon_gray: a.icon_locked.clone(),
        hidden: a.hidden,
        unlocked: a.unlocked,
        unlock_time: a.unlock_time.unwrap_or(0) as u64,
        global_percent: a.global_percent,
    }
}

fn item(i: &aurelia::steam_client::InventoryItem, ctx: u32) -> model::InventoryItem {
    model::InventoryItem {
        asset_id: i.asset_id.parse().unwrap_or(0),
        class_id: i.class_id.parse().unwrap_or(0),
        amount: i.amount,
        name: i.name.clone(),
        kind: i.item_type.clone(),
        name_color: i.name_color.clone(),
        icon: i.icon_url.clone().unwrap_or_default(),
        tradable: i.tradable,
        marketable: i.marketable,
        market_hash_name: i.market_hash_name.clone(),
        description: i.description.iter().map(|t| (t.clone(), None)).collect(),
        context_id: ctx as u64,
        ..Default::default()
    }
}

/// A price as the market writes it ("12,50₴", "$1,234.56", "1 234 pуб.", "5,--€") in cents.
fn cents(text: &str) -> Option<u64> {
    let t = text.trim_matches(|c: char| !c.is_ascii_digit());
    let frac = t.rfind([',', '.']).filter(|i| t.len() - i - 1 <= 2);
    let digits = |s: &str| s.chars().filter(char::is_ascii_digit).collect::<String>();
    let (whole, part) = match frac {
        Some(i) => (digits(&t[..i]), digits(&t[i + 1..])),
        None => (digits(t), String::new()),
    };
    let part: u64 = format!("{part:0<2}").parse().ok()?;
    whole.parse::<u64>().ok()?.checked_mul(100)?.checked_add(part)
}

fn json(url: &str) -> Result<serde_json::Value, String> {
    let (body, _) = crate::http::get(url, 4 << 20, &|| true)?;
    serde_json::from_slice(&body).map_err(|e| e.to_string())
}

fn region(cc: &str) -> String {
    let cc = if cc.is_empty() { String::new() } else { format!("&cc={}", crate::util::urlencode(cc)) };
    format!("{cc}&l={}", crate::lang::steam())
}

fn store_app(appid: u32, cc: &str) -> Result<StoreApp, String> {
    let v = json(&format!("https://store.steampowered.com/api/appdetails?appids={appid}{}", region(cc)))?;
    parse_app(&v, appid).ok_or_else(|| "the store has no page for it".into())
}

fn store_search(term: &str, cc: &str) -> Result<Vec<StoreHit>, String> {
    let v = json(&format!("https://store.steampowered.com/api/storesearch/?term={}{}", crate::util::urlencode(term), region(cc)))?;
    Ok(parse_hits(&v))
}

fn parse_app(v: &serde_json::Value, appid: u32) -> Option<StoreApp> {
    let v = v.get(appid.to_string())?.get("data")?;
    let text = |k: &str| v[k].as_str().unwrap_or_default().to_string();
    let names = |k: &str| -> Vec<String> { v[k].as_array().into_iter().flatten().filter_map(|x| x.as_str().or(x["description"].as_str()).map(str::to_string)).collect() };
    let p = &v["price_overview"];
    let on = |k: &str| v["platforms"][k].as_bool().unwrap_or(false);
    Some(StoreApp {
        app_id: appid,
        name: text("name"),
        kind: text("type"),
        short_description: crate::store::plain_text(&text("short_description")),
        developers: names("developers"),
        publishers: names("publishers"),
        genres: names("genres"),
        categories: names("categories"),
        release_date: v["release_date"]["date"].as_str().unwrap_or_default().into(),
        coming_soon: v["release_date"]["coming_soon"].as_bool().unwrap_or(false),
        is_free: v["is_free"].as_bool().unwrap_or(false),
        price: p.is_object().then(|| StorePrice {
            initial: p["initial"].as_u64(),
            final_: p["final"].as_u64(),
            discount: p["discount_percent"].as_u64().unwrap_or(0).min(100) as u8,
            currency: p["currency"].as_str().unwrap_or_default().into(),
            text: p["final_formatted"].as_str().map(str::to_string),
        }),
        metacritic: v["metacritic"]["score"].as_u64().map(|n| n as u32),
        recommendations: v["recommendations"]["total"].as_u64(),
        platforms: (on("windows"), on("mac"), on("linux")),
        website: v["website"].as_str().map(str::to_string),
        header: text("header_image"),
        background: text("background_raw"),
        dlc: v["dlc"].as_array().into_iter().flatten().filter_map(|x| u32::try_from(x.as_u64()?).ok()).collect(),
        demo: v["demos"][0]["appid"].as_u64().and_then(|a| u32::try_from(a).ok()),
    })
}

fn parse_hits(v: &serde_json::Value) -> Vec<StoreHit> {
    let hit = |i: &serde_json::Value| {
        let p = &i["price"];
        let (initial, final_) = (p["initial"].as_u64(), p["final"].as_u64());
        let discount = match (initial, final_) {
            (Some(a), Some(b)) if a > b => ((a - b) * 100 / a) as u8,
            _ => 0,
        };
        Some(StoreHit {
            app_id: u32::try_from(i["id"].as_u64()?).ok()?,
            name: i["name"].as_str()?.into(),
            header: i["tiny_image"].as_str().unwrap_or_default().into(),
            price: StorePrice { initial, final_, discount, currency: p["currency"].as_str().unwrap_or_default().into(), text: None },
        })
    };
    v["items"].as_array().into_iter().flatten().filter(|i| i["type"] == "app").filter_map(hit).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn market_prices_in_cents() {
        for (t, c) in [("12,50₴", 1250), ("$1,234.56", 123456), ("1 234,5 pуб.", 123450), ("5,--€", 500), ("¥ 1,200", 120000), ("0,03₴", 3), ("1.234,56€", 123456)] {
            assert_eq!(cents(t), Some(c), "{t}");
        }
        assert_eq!(cents("--"), None);
    }

    #[test]
    fn store_answers() {
        let v = serde_json::json!({"620": {"success": true, "data": {"type": "game", "name": "Portal 2", "is_free": false, "dlc": [323180],
            "price_overview": {"currency": "USD", "initial": 999, "final": 199, "discount_percent": 80, "final_formatted": "$1.99"},
            "platforms": {"windows": true, "mac": false, "linux": true}, "metacritic": {"score": 95}, "genres": [{"id": "1", "description": "Action"}],
            "developers": ["Valve"], "release_date": {"coming_soon": false, "date": "Apr 18, 2011"}}}, "9": {"success": false}});
        let a = parse_app(&v, 620).unwrap();
        assert_eq!((a.name.as_str(), a.dlc.as_slice(), a.genres[0].as_str(), a.developers[0].as_str()), ("Portal 2", &[323180][..], "Action", "Valve"));
        assert_eq!(a.price.unwrap(), StorePrice { initial: Some(999), final_: Some(199), discount: 80, currency: "USD".into(), text: Some("$1.99".into()) });
        assert!(parse_app(&v, 9).is_none() && parse_app(&serde_json::json!([]), 620).is_none());
        let hits = parse_hits(&serde_json::json!({"items": [{"type": "app", "id": 620, "name": "Portal 2", "price": {"currency": "USD", "initial": 1000, "final": 250}}, {"type": "sub", "id": 1, "name": "x"}]}));
        assert_eq!((hits.len(), hits[0].price.discount), (1, 75));
        assert!(parse_hits(&serde_json::Value::Null).is_empty());
    }
}
