//! Vaporust side of the plugins (vendor/plugins, adapted from SteamInRust, MIT): plugin folders in
//! <data>\plugins\<id>\ (plugin.toml + main.rhai), approved permissions, the data plugins see
//! (snapshot), what they ask for (notifications, launching a game, web requests...), their pages
//! and their items in a game's "More..." menu and a friend's menu.
//!
//! Experimental: plugins run only with the experimental switch on. A plugin starts only after the
//! user turned it on, which approves exactly the permissions its plugin.toml lists. Scripts are
//! sandboxed (no files, processes or modules; limited CPU, strings, arrays), see vendor/plugins.

use crate::net::NetState;
use crate::LauncherApp;
use eframe::egui;
use plugins::{HostEvent, MenuItem, Permission, Plugin, Request, Widget};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

/// Events from any thread (messages come from the network thread), delivered next frame.
static EVENTS: Mutex<Vec<HostEvent>> = Mutex::new(Vec::new());

/// Web requests of plugins on their way now, and how many may run at once.
static HTTP_NOW: AtomicUsize = AtomicUsize::new(0);
const HTTP_MAX: usize = 8;

pub fn emit(e: HostEvent) {
    let mut q = EVENTS.lock().unwrap();
    if q.len() < 200 {
        q.push(e);
    }
}

/// Plugin items for a game's "More..." menu and a friend's menu, refreshed by the host; clicks from
/// those menus come back through CLICKS.
static GAME_MENU: Mutex<Option<(u32, Vec<(String, MenuItem)>)>> = Mutex::new(None);
static FRIEND_MENU: Mutex<Option<(u64, Vec<(String, MenuItem)>)>> = Mutex::new(None);
static WANT_GAME: Mutex<Option<u32>> = Mutex::new(None);
static WANT_FRIEND: Mutex<Option<u64>> = Mutex::new(None);
static CLICKS: Mutex<Vec<Click>> = Mutex::new(Vec::new());

enum Click {
    Game(String, String, u32),
    Friend(String, String, u64),
}

/// Plugin items for the "More..." menu of this game (empty while they are asked).
pub fn game_menu(ui: &mut egui::Ui, appid: u32) {
    *WANT_GAME.lock().unwrap() = Some(appid);
    let items = match &*GAME_MENU.lock().unwrap() {
        Some((a, items)) if *a == appid => items.clone(),
        _ => return,
    };
    if items.is_empty() {
        return;
    }
    ui.separator();
    for (plugin, it) in items {
        if ui.button(&it.text).clicked() {
            CLICKS.lock().unwrap().push(Click::Game(plugin, it.id.clone(), appid));
            ui.close_menu();
        }
    }
}

/// Plugin items for a friend's right-click menu.
pub fn friend_menu(ui: &mut egui::Ui, steam_id: u64) {
    *WANT_FRIEND.lock().unwrap() = Some(steam_id);
    let items = match &*FRIEND_MENU.lock().unwrap() {
        Some((s, items)) if *s == steam_id => items.clone(),
        _ => return,
    };
    if items.is_empty() {
        return;
    }
    ui.separator();
    for (plugin, it) in items {
        if ui.button(&it.text).clicked() {
            CLICKS.lock().unwrap().push(Click::Friend(plugin, it.id.clone(), steam_id));
            ui.close_menu();
        }
    }
}

pub fn dir() -> Option<PathBuf> {
    crate::portable::data_dir().map(|d| d.join("plugins"))
}

pub struct Loaded {
    pub plugin: Plugin,
    /// Plugin page widgets (recomputed after events and clicks, not every frame).
    page: Option<Vec<Widget>>,
    page_dirty: bool,
}

#[derive(Default)]
pub struct Host {
    pub list: Vec<Loaded>,
    /// Folders that failed to load: (folder, why).
    pub broken: Vec<(String, String)>,
    scanned: bool,
    last_snapshot: Option<std::time::Instant>,
    running_game: Option<u32>,
    logged_in: bool,
    /// Answers of web requests: (plugin id, request id, status, body).
    http_rx: Option<std::sync::mpsc::Receiver<(String, u64, u16, String)>>,
    http_tx: Option<std::sync::mpsc::Sender<(String, u64, u16, String)>>,
    /// Open plugin page (plugin id) and text fields being edited on it: (plugin, field) -> what the
    /// script gave and what is typed.
    pub page: Option<String>,
    inputs: HashMap<(String, String), (String, String)>,
    /// The wishlist was requested for a plugin that reads it.
    wishlist_asked: bool,
}

/// What turning a plugin on approves, as kept in the settings: permission keys and "host:<site>".
fn approval(m: &plugins::Manifest) -> Vec<String> {
    m.permissions.iter().map(|p| p.key().to_string()).chain(m.hosts.iter().map(|h| format!("host:{h}"))).collect()
}

/// Plugin items in menus are asked again (a plugin started, stopped or did something).
fn forget_menus() {
    *GAME_MENU.lock().unwrap() = None;
    *FRIEND_MENU.lock().unwrap() = None;
}

fn storage_path(p: &Plugin) -> PathBuf {
    p.dir.join("vaporust_storage.json")
}

fn read_storage(p: &Plugin) -> BTreeMap<String, String> {
    std::fs::read(storage_path(p)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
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

impl Host {
    /// Read the plugin folder again (all plugins stop).
    pub fn rescan(&mut self) {
        for l in &mut self.list {
            l.plugin.stop();
        }
        self.list.clear();
        self.broken.clear();
        self.inputs.clear();
        forget_menus();
        self.scanned = true;
        let Some(d) = dir() else { return };
        let _ = std::fs::create_dir_all(&d);
        for r in plugins::discover(&d) {
            match r {
                Ok(p) => self.list.push(Loaded { plugin: p, page: None, page_dirty: true }),
                Err((path, e)) => self.broken.push((path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(), e.to_string())),
            }
        }
    }

    fn find(&mut self, id: &str) -> Option<&mut Loaded> {
        self.list.iter_mut().find(|l| l.plugin.manifest.id == id)
    }
}

impl LauncherApp {
    /// Every frame: start/stop plugins by the settings, give them data and events, do what they ask.
    pub(crate) fn plugins_tick(&mut self, ctx: &egui::Context, net: &NetState) {
        let on = crate::exp::on();
        let host = &mut self.plugin_host;
        if !on {
            if host.list.iter().any(|l| l.plugin.is_running()) {
                for l in &mut host.list {
                    l.plugin.stop();
                }
                forget_menus();
            }
            EVENTS.lock().unwrap().clear();
            return;
        }
        if !host.scanned {
            host.rescan();
        }
        if host.http_tx.is_none() {
            let (tx, rx) = std::sync::mpsc::channel();
            host.http_tx = Some(tx);
            host.http_rx = Some(rx);
        }
        // Stop the turned-off ones; which ones have to start.
        let mut start = Vec::new();
        for (i, l) in host.list.iter_mut().enumerate() {
            match (self.settings.plugins_on.get(&l.plugin.manifest.id), l.plugin.is_running()) {
                (Some(ok), false) if l.plugin.error.is_none() => {
                    if approval(&l.plugin.manifest).iter().all(|a| ok.contains(a)) {
                        start.push(i);
                    } else {
                        // Its files changed since it was turned on.
                        l.plugin.error = Some(tr!("Плагину нужно больше, чем вы разрешили при включении. Проверьте список ниже, затем выключите плагин и включите снова.", "The plugin wants more than you allowed when turning it on. Check the list below, then turn the plugin off and on again.").into());
                    }
                }
                (None, running) => {
                    if running {
                        l.plugin.stop();
                        forget_menus();
                    }
                    // Turned on again, it gets another try.
                    l.plugin.error = None;
                }
                _ => {}
            }
        }
        // Data for the scripts, once a second and before a script starts: on_load reads it already.
        let running = host.list.iter().any(|l| l.plugin.is_running());
        if !start.is_empty() || running && host.last_snapshot.is_none_or(|t| t.elapsed() > std::time::Duration::from_secs(1)) {
            host.last_snapshot = Some(std::time::Instant::now());
            // Only what some plugin may read: the library list is not small.
            let needs: BTreeSet<Permission> =
                host.list.iter().enumerate().filter(|(i, l)| l.plugin.is_running() || start.contains(i)).flat_map(|(_, l)| l.plugin.manifest.permissions.iter().copied()).collect();
            if needs.contains(&Permission::StoreRead) && net.account.is_some() && !host.wishlist_asked {
                host.wishlist_asked = true;
                if net.store.lock().unwrap().wishlist.is_none() {
                    let _ = self.tx.send(crate::net::Cmd::Store(crate::store::StoreCmd::Wishlist));
                }
            }
            let snap = snapshot(self, net, &needs);
            for (i, l) in self.plugin_host.list.iter_mut().enumerate() {
                if l.plugin.is_running() || start.contains(&i) {
                    l.plugin.set_snapshot(snap.clone());
                }
                if start.contains(&i) {
                    let perms = l.plugin.manifest.permissions.iter().copied().collect();
                    let st = read_storage(&l.plugin);
                    l.plugin.start(&perms, st);
                    l.page_dirty = true;
                    forget_menus();
                }
            }
        }
        let host = &mut self.plugin_host;
        // Events: logged in, a game started/stopped, and those from other places.
        let mut events = std::mem::take(&mut *EVENTS.lock().unwrap());
        if net.account.is_some() && !host.logged_in {
            events.push(HostEvent::LoggedIn);
        }
        host.logged_in = net.account.is_some();
        let running = crate::local::RUNNING.lock().unwrap().as_ref().map(|r| r.0);
        if running != host.running_game {
            if let Some(a) = host.running_game {
                events.push(HostEvent::GameStopped { app_id: a });
            }
            if let Some(a) = running {
                events.push(HostEvent::GameStarted { app_id: a });
            }
            host.running_game = running;
        }
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        let mut answers = Vec::new();
        if let Some(rx) = &host.http_rx {
            while let Ok(a) = rx.try_recv() {
                answers.push(a);
            }
        }
        for l in &mut host.list {
            if !l.plugin.is_running() {
                continue;
            }
            for e in &events {
                l.plugin.event(e);
                l.page_dirty = true;
            }
            for (pid, id, status, body) in &answers {
                if *pid == l.plugin.manifest.id {
                    l.plugin.http_done(*id, *status, body.clone());
                    l.page_dirty = true;
                }
            }
            if l.plugin.tick(now) {
                l.page_dirty = true;
            }
        }
        // Menus asked by the game page / friend menu.
        if let Some(appid) = WANT_GAME.lock().unwrap().take() {
            let fresh = !matches!(&*GAME_MENU.lock().unwrap(), Some((a, _)) if *a == appid);
            if fresh {
                let mut items = Vec::new();
                for l in &mut host.list {
                    if l.plugin.is_running() && l.plugin.defines("game_actions") {
                        items.extend(l.plugin.game_actions(appid).into_iter().map(|i| (l.plugin.manifest.id.clone(), i)));
                    }
                }
                *GAME_MENU.lock().unwrap() = Some((appid, items));
            }
        }
        if let Some(sid) = WANT_FRIEND.lock().unwrap().take() {
            let fresh = !matches!(&*FRIEND_MENU.lock().unwrap(), Some((s, _)) if *s == sid);
            if fresh {
                let mut items = Vec::new();
                for l in &mut host.list {
                    if l.plugin.is_running() && l.plugin.defines("friend_menu") {
                        items.extend(l.plugin.friend_menu(sid).into_iter().map(|i| (l.plugin.manifest.id.clone(), i)));
                    }
                }
                *FRIEND_MENU.lock().unwrap() = Some((sid, items));
            }
        }
        for c in std::mem::take(&mut *CLICKS.lock().unwrap()) {
            match c {
                Click::Game(pid, id, appid) => {
                    if let Some(l) = host.find(&pid) {
                        l.plugin.game_action(&id, appid);
                        l.page_dirty = true;
                    }
                    *GAME_MENU.lock().unwrap() = None;
                }
                Click::Friend(pid, id, sid) => {
                    if let Some(l) = host.find(&pid) {
                        l.plugin.friend_menu_click(&id, sid);
                        l.page_dirty = true;
                    }
                    *FRIEND_MENU.lock().unwrap() = None;
                }
            }
        }
        // What the plugins asked for, and their saved data.
        let mut todo = Vec::new();
        for l in &self.plugin_host.list {
            for r in l.plugin.drain() {
                todo.push((l.plugin.manifest.id.clone(), l.plugin.manifest.name.clone(), r));
            }
            if let Some(st) = l.plugin.take_storage() {
                if let Ok(b) = serde_json::to_vec_pretty(&st) {
                    let _ = crate::util::write_atomic(&storage_path(&l.plugin), &b);
                }
            }
        }
        for (pid, name, r) in todo {
            self.plugin_request(ctx, net, &pid, &name, r);
        }
    }

    fn plugin_request(&mut self, ctx: &egui::Context, net: &NetState, pid: &str, name: &str, r: Request) {
        match r {
            Request::Notify(text) => crate::popup::push(crate::popup::Kind::Info, name, &text),
            Request::SetStatus(s) => {
                use plugins::model::PersonaState as P;
                let v = match s {
                    P::Online => 1,
                    P::Busy => 2,
                    P::Away => 3,
                    P::Invisible => 7,
                    _ => return,
                };
                self.settings.persona = v;
                let _ = self.tx.send(crate::net::Cmd::SetPersona(v));
            }
            Request::SendMessage(to, text) => {
                let _ = self.tx.send(crate::net::Cmd::SendChat { to, text });
            }
            Request::Http { id, method, url, body, headers } => {
                let Some(tx) = self.plugin_host.http_tx.clone() else { return };
                let pid = pid.to_string();
                if HTTP_NOW.fetch_add(1, Ordering::Relaxed) >= HTTP_MAX {
                    HTTP_NOW.fetch_sub(1, Ordering::Relaxed);
                    let _ = tx.send((pid, id, 0, "too many requests at once".into()));
                    return;
                }
                let ctx = ctx.clone();
                std::thread::spawn(move || {
                    let (status, text) = plugin_http(&method, &url, body, &headers);
                    HTTP_NOW.fetch_sub(1, Ordering::Relaxed);
                    let _ = tx.send((pid, id, status, text));
                    ctx.request_repaint();
                });
            }
            Request::Launch(appid) => {
                if self.games.iter().any(|g| g.appid == appid && g.ready) {
                    self.start(appid, ctx);
                }
            }
            Request::Navigate(page, _arg) => {
                use crate::View;
                let v = match page.as_str() {
                    "store" => View::Store,
                    "library" => View::Library,
                    "community" => View::Activity,
                    "profile" => View::Profile,
                    "downloads" => View::Downloads,
                    "settings" => View::Settings,
                    _ => {
                        self.plugin_host.page = Some(pid.to_string());
                        View::Plugin
                    }
                };
                self.close_extras(v);
                self.view = v;
            }
            Request::Copy(text) => ctx.copy_text(text.chars().take(10_000).collect()),
            Request::LoadTrades | Request::RespondTrade(..) | Request::ReviewTrade(_) | Request::ProposeTrade { .. } | Request::LoadInventory(..) | Request::Prices(..) => {
                // Trades and inventory are not given to plugins in Vaporust yet.
                let _ = net;
            }
        }
    }

    /// Settings -> Plugins.
    pub(crate) fn plugins_settings(&mut self, ui: &mut egui::Ui) {
        if !crate::exp::on() {
            crate::exp::note(ui, tr!("Плагины", "Plugins"));
            return;
        }
        ui.label(tr!(
            "Плагины - небольшие скрипты на языке Rhai: уведомления о друзьях, выбор игры из непройденных, скидки желаемого и т.п. Формат тот же, что у SteamInRust. Плагин работает в песочнице: без доступа к файлам и программам, только с разрешениями, которые вы видите ниже.",
            "Plugins are small Rhai scripts: friend alerts, picking an unplayed game, wishlist sales and so on. The format is the same as in SteamInRust. A plugin runs in a sandbox: no access to files or programs, only the permissions you see below."
        ));
        ui.horizontal(|ui| {
            if ui.button(tr!("Открыть папку плагинов", "Open the plugins folder")).clicked() {
                if let Some(d) = dir() {
                    let _ = std::fs::create_dir_all(&d);
                    crate::local::open_folder(&d);
                }
            }
            if ui.button(tr!("Добавить примеры", "Add the examples")).clicked() {
                if let Some(d) = dir() {
                    let _ = std::fs::create_dir_all(&d);
                    plugins::install_examples(&d);
                    self.plugin_host.rescan();
                }
            }
            if ui.button(tr!("Перечитать", "Reload")).clicked() {
                self.plugin_host.rescan();
            }
        });
        ui.add_space(8.0);
        if self.plugin_host.list.is_empty() && self.plugin_host.broken.is_empty() {
            ui.weak(tr!("Плагинов нет. Нажмите «Добавить примеры» или положите папку плагина в папку плагинов.", "No plugins. Press \"Add the examples\" or put a plugin folder into the plugins folder."));
        }
        let mut changed: Option<(String, Option<Vec<String>>)> = None;
        for l in &self.plugin_host.list {
            let m = &l.plugin.manifest;
            egui::Frame::none().fill(crate::theme::CARD()).rounding(4.0).inner_margin(egui::Margin::same(10.0)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.strong(&m.name);
                    ui.weak(format!("{} · {}", m.version, if m.author.is_empty() { "?" } else { &m.author }));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let mut on = self.settings.plugins_on.contains_key(&m.id);
                        if crate::theme::toggle(ui, &mut on).changed() {
                            changed = Some((m.id.clone(), on.then(|| approval(m))));
                        }
                    });
                });
                if !m.description.is_empty() {
                    ui.label(&m.description);
                }
                if !m.permissions.is_empty() {
                    ui.weak(tr!("Разрешения (даются при включении):", "Permissions (given when turned on):"));
                    for p in &m.permissions {
                        let t = format!("- {}", permission_text(*p));
                        if p.sensitive() {
                            ui.colored_label(crate::theme::WARN, t);
                        } else {
                            ui.label(egui::RichText::new(t).size(12.5));
                        }
                    }
                    if !m.hosts.is_empty() {
                        ui.weak(trf!("Сайты: {}", "Websites: {}", m.hosts.join(", ")));
                    }
                }
                if let Some(e) = &l.plugin.error {
                    ui.colored_label(crate::theme::ERROR, e);
                }
                let logs = l.plugin.logs();
                if !logs.is_empty() {
                    egui::CollapsingHeader::new(tr!("Журнал", "Log")).id_salt(("plog", &m.id)).show(ui, |ui| {
                        for s in logs.iter().rev().take(30) {
                            ui.label(egui::RichText::new(s).monospace().size(11.0));
                        }
                    });
                }
            });
            ui.add_space(6.0);
        }
        for (folder, why) in &self.plugin_host.broken {
            ui.colored_label(crate::theme::ERROR, trf!("Папка «{folder}» не загрузилась: {why}", "Folder \"{folder}\" did not load: {why}"));
        }
        if let Some((id, perms)) = changed {
            match perms {
                Some(p) => {
                    self.settings.plugins_on.insert(id, p);
                }
                None => {
                    self.settings.plugins_on.remove(&id);
                }
            }
        }
    }

    /// Plugin pages for the Vaporust menu.
    pub(crate) fn plugin_pages_menu(&mut self, ui: &mut egui::Ui) {
        if !crate::exp::on() {
            return;
        }
        let pages: Vec<(String, String)> = self
            .plugin_host
            .list
            .iter()
            .filter(|l| l.plugin.is_running() && l.plugin.has_page())
            .map(|l| (l.plugin.manifest.id.clone(), l.plugin.manifest.page.as_ref().map(|p| p.title.clone()).unwrap_or_else(|| l.plugin.manifest.name.clone())))
            .collect();
        ui.menu_button(tr!("Плагины", "Plugins"), |ui| {
            for (id, title) in pages {
                if ui.button(title).clicked() {
                    self.plugin_host.page = Some(id);
                    self.close_extras(crate::View::Plugin);
                    self.view = crate::View::Plugin;
                    ui.close_menu();
                }
            }
            if ui.button(tr!("Управление плагинами...", "Manage plugins...")).clicked() {
                self.settings_section = crate::settingsui::PLUGINS_SECTION;
                self.view = crate::View::Settings;
                ui.close_menu();
            }
        });
    }

    /// A plugin's page.
    pub(crate) fn plugin_page_contents(&mut self, ui: &mut egui::Ui, net: &NetState) {
        let Some(id) = self.plugin_host.page.clone() else { return };
        let rows = self.row_map(net);
        let Some(l) = self.plugin_host.find(&id) else {
            ui.weak(tr!("Плагин не найден.", "The plugin is not found."));
            return;
        };
        if !l.plugin.is_running() {
            ui.weak(tr!("Плагин выключен.", "The plugin is off."));
            return;
        }
        if l.page_dirty || l.page.is_none() {
            l.page = Some(l.plugin.page());
            l.page_dirty = false;
        }
        let widgets = l.page.clone().unwrap_or_default();
        // Pictures: Steam's servers, and the plugin's own sites if it may use the network.
        let sites = if l.plugin.manifest.permissions.contains(&Permission::Network) { l.plugin.manifest.hosts.clone() } else { Vec::new() };
        let title = l.plugin.manifest.page.as_ref().map(|p| p.title.clone()).unwrap_or_else(|| l.plugin.manifest.name.clone());
        let mut events: Vec<PageEvent> = Vec::new();
        egui::ScrollArea::vertical().id_salt(("plugin_page", &id)).auto_shrink([false, false]).show(ui, |ui| {
            crate::theme::page_head(ui, None, &title, |_| {});
            for w in &widgets {
                draw(ui, w, &id, &sites, &mut self.plugin_host.inputs, &mut events, &rows);
            }
        });
        let Some(l) = self.plugin_host.find(&id) else { return };
        for e in events {
            match e {
                PageEvent::Click(b) => l.plugin.click(&b),
                PageEvent::Input(f, t) => l.plugin.input(&f, &t),
                PageEvent::Toggle(f, on) => l.plugin.toggle(&f, on),
                PageEvent::Game(appid) => {
                    self.lib_page = Some(appid);
                    self.view = crate::View::Library;
                    return;
                }
            }
            l.page_dirty = true;
        }
    }
}

enum PageEvent {
    Click(String),
    Input(String, String),
    Toggle(String, bool),
    Game(u32),
}

fn draw(ui: &mut egui::Ui, w: &Widget, pid: &str, sites: &[String], inputs: &mut HashMap<(String, String), (String, String)>, ev: &mut Vec<PageEvent>, rows: &HashMap<u32, crate::Row>) {
    match w {
        Widget::Heading(t) => {
            ui.add_space(4.0);
            ui.label(egui::RichText::new(t).font(crate::theme::semibold(17.0)).color(egui::Color32::WHITE));
        }
        Widget::Text(t) => {
            ui.label(t);
        }
        Widget::Muted(t) => {
            ui.weak(t);
        }
        Widget::Button { id, text } => {
            if ui.button(text).clicked() {
                ev.push(PageEvent::Click(id.clone()));
            }
        }
        Widget::Stat { label, value } => {
            ui.vertical(|ui| {
                ui.label(egui::RichText::new(value).size(20.0).strong());
                ui.weak(label);
            });
        }
        Widget::Separator => {
            ui.separator();
        }
        Widget::Row(items) => {
            ui.horizontal_wrapped(|ui| {
                for i in items {
                    draw(ui, i, pid, sites, inputs, ev, rows);
                    ui.add_space(12.0);
                }
            });
        }
        Widget::Progress(v) => {
            crate::theme::progress(ui, *v, 300.0, None);
        }
        Widget::Game(appid) => {
            let name = rows.get(appid).map(|r| r.name.clone()).unwrap_or_else(|| appid.to_string());
            ui.horizontal(|ui| {
                crate::theme::game_tile(ui, egui::vec2(184.0, 69.0), &format!("https://shared.fastly.steamstatic.com/store_item_assets/steam/apps/{appid}/capsule_184x69.jpg"), "");
                if ui.link(name).clicked() {
                    ev.push(PageEvent::Game(*appid));
                }
            });
        }
        Widget::Input { id, value, hint } => {
            let key = (pid.to_string(), id.clone());
            let (given, text) = inputs.entry(key).or_insert_with(|| (value.clone(), value.clone()));
            // The script put another value into the field.
            if given != value {
                (*given, *text) = (value.clone(), value.clone());
            }
            let r = ui.add(egui::TextEdit::singleline(text).hint_text(hint.as_str()).desired_width(300.0));
            if r.lost_focus() && (text != given || ui.input(|i| i.key_pressed(egui::Key::Enter))) {
                *given = text.clone();
                ev.push(PageEvent::Input(id.clone(), text.clone()));
            }
        }
        Widget::Toggle { id, text, value } => {
            let mut on = *value;
            ui.horizontal(|ui| {
                if crate::theme::toggle(ui, &mut on).changed() {
                    ev.push(PageEvent::Toggle(id.clone(), on));
                }
                ui.label(text);
            });
        }
        Widget::Link { text, page, arg } => {
            if ui.link(text).clicked() {
                // Only Steam pages open in the browser; app pages are not given to plugins here.
                if let Some(a) = arg.as_ref().filter(|a| page == "url" && (a.starts_with("https://store.steampowered.com/") || a.starts_with("https://steamcommunity.com/"))) {
                    crate::util::open_url(ui.ctx(), a);
                }
            }
        }
        Widget::Table { columns, rows: table } => {
            egui::Grid::new(("ptable", pid, columns.len())).striped(true).show(ui, |ui| {
                for c in columns {
                    ui.strong(c);
                }
                ui.end_row();
                for r in table.iter().take(500) {
                    for c in r {
                        ui.label(c);
                    }
                    ui.end_row();
                }
            });
        }
        Widget::Pill(t) => {
            egui::Frame::none().fill(crate::theme::BUTTON()).rounding(8.0).inner_margin(egui::Margin::symmetric(8.0, 2.0)).show(ui, |ui| {
                ui.label(egui::RichText::new(t).size(12.0));
            });
        }
        Widget::Image { url, width, height } => {
            // A picture from any other server would carry what the plugin knows in its address.
            if crate::chatfmt::trusted_image(url) || plugins::host_allowed(url, sites).is_ok() {
                ui.add(egui::Image::new(url.as_str()).fit_to_exact_size(egui::vec2(width.clamp(8.0, 800.0), height.clamp(8.0, 800.0))));
            }
        }
    }
}

fn permission_text(p: Permission) -> String {
    match p {
        Permission::AccountRead => tr!("Видеть имя профиля и SteamID", "See your profile name and SteamID").into(),
        Permission::FriendsRead => tr!("Видеть друзей и во что они играют", "See your friends and what they play").into(),
        Permission::LibraryRead => tr!("Видеть ваши игры и время в них", "See your games and playtime").into(),
        Permission::ChatRead => tr!("Читать входящие сообщения", "Read incoming chat messages").into(),
        Permission::ChatWrite => tr!("Отправлять сообщения от вашего имени", "Send chat messages as you").into(),
        Permission::StatusWrite => tr!("Менять ваш статус в сети", "Change your online status").into(),
        Permission::Notifications => tr!("Показывать уведомления", "Show notifications").into(),
        Permission::Storage => tr!("Сохранять свои настройки", "Save its own settings").into(),
        Permission::Network => tr!("Обращаться к сайтам из своего списка", "Connect to the websites it lists").into(),
        Permission::GamesLaunch => tr!("Запускать установленные игры", "Start your installed games").into(),
        Permission::DownloadsRead => tr!("Видеть загрузки", "See your downloads").into(),
        Permission::StoreRead => tr!("Видеть список желаемого", "See your wishlist").into(),
        Permission::Clipboard => tr!("Копировать текст в буфер обмена", "Copy text to the clipboard").into(),
        other => trf!("{} (в Vaporust пока не работает)", "{} (does not work in Vaporust yet)", other.describe()),
    }
}

/// What plugins see: the account, friends, the library, downloads, the wishlist, the language
/// (only the parts some plugin has a permission for).
fn snapshot(app: &LauncherApp, net: &NetState, needs: &BTreeSet<Permission>) -> plugins::Snapshot {
    let has = |p: Permission| needs.contains(&p);
    let roster = if has(Permission::FriendsRead) { net.roster.read().map(|r| r.clone()).unwrap_or_default() } else { Default::default() };
    let me = net.my_id.map(|id| {
        let name = match net.profiles.get(&id) {
            Some(Ok(p)) => p.persona_name.clone().unwrap_or_default(),
            _ => String::new(),
        };
        (id, name, status_name(Some(app.settings.persona)).to_string())
    });
    let friends = roster
        .values()
        .filter(|f| f.relationship == 3 && (f.steam_id >> 52) & 0xF == 1)
        .map(|f| {
            let game = f.game_name.clone().filter(|g| !g.is_empty()).or_else(|| f.game_app_id.filter(|a| *a > 0).and_then(|a| net.app_names.get(&a).cloned()));
            (f.steam_id, f.persona_name.clone().unwrap_or_default(), status_name(f.persona_state).to_string(), game)
        })
        .collect();
    let library = if has(Permission::LibraryRead) {
        app.row_map(net).values().map(|r| (r.appid, r.name.clone(), r.installed, r.playtime_min.unwrap_or(0) as u64)).collect()
    } else {
        Vec::new()
    };
    let downloads = app.settings.downloads.iter().map(|d| (d.appid, d.name.clone(), 0.0, 0, d.paused, true)).collect();
    let wishlist = match &net.store.lock().unwrap().wishlist {
        Some(Ok(w)) if has(Permission::StoreRead) => w.clone(),
        _ => Vec::new(),
    };
    plugins::Snapshot {
        me,
        friends,
        library,
        downloads,
        wishlist,
        language: crate::lang::code().into(),
        currency: String::new(),
        ..Default::default()
    }
}

/// A plugin's web request (the plugin library already checked the address against its hosts).
fn plugin_http(method: &str, url: &str, body: String, headers: &[(String, String)]) -> (u16, String) {
    let url = match url::Url::parse(url) {
        Ok(u) if u.scheme() == "https" => u,
        _ => return (0, "only https".into()),
    };
    let headers = &headers[..headers.len().min(20)];
    let ask = crate::http::Ask {
        method,
        url,
        headers,
        body: (!body.is_empty()).then(|| body.into_bytes()),
        agent: "Vaporust-plugin",
        timeout: std::time::Duration::from_secs(15),
        max: 1 << 20,
    };
    match crate::http::ask_public(ask) {
        Ok(a) => (a.status, String::from_utf8_lossy(&a.body).into_owned()),
        Err(crate::http::Fail::TimedOut) => (0, "timed out".into()),
        Err(crate::http::Fail::Other(e)) => (0, e),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    /// The bundled examples install, load and draw their pages with the data Vaporust gives them.
    #[test]
    fn examples_run() {
        let d = std::env::temp_dir().join(format!("vaporust_plugins_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        plugins::install_examples(&d);
        let list: Vec<_> = plugins::discover(&d).into_iter().map(|r| r.map_err(|(p, e)| format!("{}: {e}", p.display())).unwrap()).collect();
        assert_eq!(list.len(), 3);
        for mut p in list {
            let perms: BTreeSet<_> = p.manifest.permissions.iter().copied().collect();
            // 150 wishlisted games: the example asks the store for them in two parts from on_load.
            p.set_snapshot(plugins::Snapshot { wishlist: (1..=150).collect(), language: "ru".into(), ..Default::default() });
            p.start(&perms, Default::default());
            assert!(p.is_running(), "{}: {:?}", p.manifest.id, p.error);
            if p.manifest.id == "wishlist-sales" {
                let asked = |p: &plugins::Plugin| -> Vec<(u64, usize)> {
                    p.drain().into_iter().filter_map(|r| if let plugins::Request::Http { id, url, .. } = r { Some((id, url.matches(',').count() + 1)) } else { None }).collect()
                };
                let sale = |app: u32| format!(r#"{{"{app}":{{"success":true,"data":{{"price_overview":{{"discount_percent":50,"final_formatted":"1$"}}}}}}}}"#);
                let first = asked(&p);
                assert_eq!(first.iter().map(|x| x.1).collect::<Vec<_>>(), [100], "{:?}", p.logs());
                p.http_done(first[0].0, 200, sale(7));
                let second = asked(&p);
                assert_eq!(second.iter().map(|x| x.1).collect::<Vec<_>>(), [50], "{:?}", p.logs());
                p.http_done(second[0].0, 200, sale(120));
                let games: Vec<u32> = p.page().into_iter().filter_map(|w| if let plugins::Widget::Game(a) = w { Some(a) } else { None }).collect();
                assert_eq!(games, [7, 120], "{:?}", p.logs());
            }
            p.set_snapshot(plugins::Snapshot { library: vec![(70, "Half-Life".into(), true, 0), (10, "CS".into(), true, 600)], language: "ru".into(), ..Default::default() });
            if p.has_page() {
                let w = p.page();
                assert!(!w.is_empty(), "{} page is empty: {:?}", p.manifest.id, p.error);
            }
            if p.manifest.id == "backlog" {
                p.click("pick");
                let w = p.page();
                assert!(w.iter().any(|x| matches!(x, plugins::Widget::Game(70))), "{w:?}");
            }
        }
        let _ = std::fs::remove_dir_all(&d);
    }
}
