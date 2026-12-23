//! Section tour with screenshots - for development and UI checks.
//! Launch: VAPORUST_TOUR=<folder> vaporust.exe. Vaporust opens the main window sections
//! one by one and saves a screenshot of each (<folder>\NN_name.png), then writes "done.txt".
//! It buys, sends and changes nothing: it only switches tabs.

use crate::net::NetState;
use crate::{LauncherApp, View};
use eframe::egui;
use std::path::PathBuf;

pub struct Tour {
    dir: PathBuf,
    step: usize,
    next_at: f64,
    /// Which step's screenshot we are waiting for (file name).
    waiting: Option<String>,
    /// When the screenshot was asked (a minimized window loses the request: it is sent again).
    asked_at: f64,
    /// The step is applied, waiting for the section to finish loading.
    shown: Option<String>,
    started: Option<f64>,
    /// Scrolled shots still to take of this step, and its name.
    down: (u32, String),
    clicks: Vec<Vec<Click>>,
}

/// What the mouse does in the tour: the events of one frame after another.
static MOUSE: std::sync::Mutex<std::collections::VecDeque<Vec<egui::Event>>> = std::sync::Mutex::new(std::collections::VecDeque::new());

/// The mouse of the tour instead of the real one (see raw_input_hook in main.rs).
pub fn inject(raw: &mut egui::RawInput) {
    if let Some(events) = MOUSE.lock().unwrap().pop_front() {
        raw.events.extend(events);
    }
}

fn mouse_to(x: f32, y: f32) {
    MOUSE.lock().unwrap().push_back(vec![egui::Event::PointerMoved(egui::pos2(x, y))]);
}

/// The place and the button (None - only the mouse over it).
type Click = (egui::Pos2, Option<egui::PointerButton>);

/// VAPORUST_TOUR_CLICK="x,y;x,y,r|x,y": after the picture of every page - one more for each group of
/// clicks (r - the right button, h - only hover), menus of the previous group closed. Points of the window; a negative
/// one counts from its right or bottom edge.
fn clicks(size: egui::Vec2) -> Vec<Vec<Click>> {
    let v = std::env::var("VAPORUST_TOUR_CLICK").unwrap_or_default();
    let from = |s: &str, max: f32| s.trim().parse::<f32>().ok().map(|n| if n < 0.0 { max + n } else { n });
    let one = |c: &str| {
        let mut p = c.split(',');
        let at = egui::pos2(from(p.next()?, size.x)?, from(p.next()?, size.y)?);
        Some((at, match p.next() { Some("h") => None, Some(_) => Some(egui::PointerButton::Secondary), None => Some(egui::PointerButton::Primary) }))
    };
    v.split('|').map(|g| g.split(';').filter_map(one).collect()).filter(|g: &Vec<Click>| !g.is_empty()).collect()
}

impl Tour {
    pub fn from_env() -> Option<Self> {
        let dir = PathBuf::from(std::env::var_os("VAPORUST_TOUR")?);
        let _ = std::fs::create_dir_all(&dir);
        Some(Tour { dir, step: 0, next_at: 0.0, waiting: None, asked_at: 0.0, shown: None, started: None, down: (0, String::new()), clicks: Vec::new() })
    }
}

/// The tour runs beyond the edge of the screen, without a taskbar button and sounds, unless
/// VAPORUST_TOUR_SHOW asks for a visible window.
pub fn hidden() -> bool {
    std::env::var_os("VAPORUST_TOUR").is_some() && std::env::var_os("VAPORUST_TOUR_SHOW").is_none()
}

/// Keeps the window of a hidden tour out of sight: fully transparent, not taking clicks or the focus, and
/// beyond the edge of the screen. Called before the window is first shown and on every frame, because
/// winit writes its own styles and position when the window appears.
#[cfg(windows)]
pub fn keep_hidden() {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetWindowLongPtrW, GetWindowRect, SetLayeredWindowAttributes, SetWindowLongPtrW, SetWindowPos, GWL_EXSTYLE, LWA_ALPHA, SWP_NOACTIVATE, SWP_NOSIZE,
        SWP_NOZORDER, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT,
    };
    let h = crate::notify::main_hwnd();
    if h == 0 || !hidden() {
        return;
    }
    const X: i32 = -9000;
    unsafe {
        let want = (WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW) as i64;
        let now = GetWindowLongPtrW(h as _, GWL_EXSTYLE) as i64;
        if now & want != want {
            SetWindowLongPtrW(h as _, GWL_EXSTYLE, (now | want) as _);
            SetLayeredWindowAttributes(h as _, 0, 0, LWA_ALPHA);
        }
        let mut r = std::mem::zeroed();
        if GetWindowRect(h as _, &mut r) != 0 && r.left != X {
            SetWindowPos(h as _, std::ptr::null_mut(), X, 100, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
        }
    }
}

#[cfg(not(windows))]
pub fn keep_hidden() {}

/// The friends list shows sample games: how a row looks for people who play.
pub static SAMPLE_GAMES: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Tour steps: name and how many seconds to wait for the section to load.
const STEPS: &[(&str, f64)] = &[
    ("library_grid", 4.0),
    ("library_games", 20.0),
    ("library_list", 3.0),
    ("library_groups", 3.0),
    ("library_empty", 2.0),
    ("game_page", 6.0),
    ("downloads", 3.0),
    ("downloads_run", 8.0),
    ("profile", 8.0),
    ("friends", 5.0),
    ("notifications", 5.0),
    ("overlay_friends", 5.0),
    ("install_ask", 8.0),
    ("install_add", 2.0),
    ("install_eula", 5.0),
    ("chat", 8.0),
    ("friends_window", 25.0),
    ("store_home", 10.0),
    ("cart", 5.0),
    ("cart_added", 3.0),
    ("store_search", 8.0),
    ("store_deals", 8.0),
    ("store_charts", 8.0),
    ("store_discovery", 8.0),
    ("store_wishlist", 8.0),
    ("store_page", 12.0),
    ("store_new", 8.0),
    ("store_genre", 8.0),
    ("store_tags", 4.0),
    ("store_curators", 6.0),
    ("store_panel_1", 4.0),
    ("store_panel_2", 6.0),
    ("store_panel_3", 4.0),
    ("profile_edit", 6.0),
    ("profile_edit_privacy", 2.0),
    ("friends_coplay", 6.0),
    ("friends_groups", 6.0),
    ("friends_followed", 7.0),
    ("hub_live", 7.0),
    ("review_page", 6.0),
    ("achievements", 6.0),
    ("props_betas", 5.0),
    ("props_launch", 5.0),
    ("props_updates", 3.0),
    ("props_files", 5.0),
    ("props_dlc", 12.0),
    ("props_cloud", 5.0),
    ("props_privacy", 3.0),
    ("props_look", 3.0),
    ("props_workshop", 5.0),
    ("props", 6.0),
    ("music", 3.0),
    ("workshop_collections", 8.0),
    ("workshops", 6.0),
    ("workshop_browse", 5.0),
    ("inventory", 8.0),
    ("market", 6.0),
    ("market_item", 6.0),
    ("market_home", 9.0),
    ("market_skin", 7.0),
    ("inventory_sell", 10.0),
    ("news", 10.0),
    ("news_item", 12.0),
    ("hub_news", 8.0),
    ("activity", 8.0),
    ("groups", 5.0),
    ("screenshots", 6.0),
    ("storage", 6.0),
    ("badges", 8.0),
    ("points", 8.0),
    ("family", 8.0),
    ("stats_achievements", 6.0),
    ("profile_look", 7.0),
    ("profile_look_theme", 5.0),
    ("stats", 4.0),
    ("servers", 9.0),
    ("history", 8.0),
    ("friends_states", 5.0),
    ("friends_compact", 3.0),
    ("small", 3.0),
    ("help_doc", 5.0),
    ("help_system", 5.0),
    ("backup", 3.0),
    ("community", 8.0),
    // Pages of the person VAPORUST_TOUR_PERSON (a SteamID), their profile first.
    ("person", 8.0),
    ("person_badges", 6.0),
    ("person_inventory", 7.0),
    ("person_friends", 5.0),
    ("person_groups", 5.0),
    ("person_reviews", 5.0),
    ("person_artwork", 5.0),
    ("person_videos", 5.0),
    ("person_workshop", 5.0),
    ("person_guides", 5.0),
    ("person_awards", 5.0),
    ("community_topics", 6.0),
    ("community_guides", 6.0),
    ("guide", 8.0),
    ("topic", 6.0),
    ("forums", 5.0),
    ("forum", 5.0),
    ("forum_search", 5.0),
    ("group", 9.0),
    ("group_news", 3.0),
    ("group_topics", 6.0),
    ("group_members", 6.0),
    ("hub", 8.0),
    ("workshop", 8.0),
    ("workshop_item", 6.0),
    ("points_stickers", 8.0),
    ("settings_0", 4.0),
    ("settings_1", 2.0),
    ("settings_2", 2.0),
    ("settings_3", 2.0),
    ("settings_4", 2.0),
    ("settings_5", 2.0),
    ("settings_6", 2.0),
    ("settings_7", 2.0),
    ("settings_8", 2.0),
    ("settings_9", 2.0),
    ("settings_10", 2.0),
    ("settings_11", 2.0),
    ("settings_12", 2.0),
    ("settings_13", 2.0),
    ("settings_14", 2.0),
    ("theme_oled", 3.0),
    ("theme_classic", 3.0),
    ("plugin_backlog", 4.0),
    ("plugin_widget-gallery", 4.0),
    ("bigpicture", 4.0),
    ("bigpicture_plugin", 4.0),
];

fn tour_down() -> u32 {
    std::env::var("VAPORUST_TOUR_DOWN").ok().and_then(|v| v.parse().ok()).unwrap_or(0)
}

impl LauncherApp {
    pub(crate) fn tour_tick(&mut self, ctx: &egui::Context, net: &NetState) {
        let Some(t) = self.tour.as_mut() else { return };
        // Screenshots do not need tooltips from a mouse that happens to be over the window.
        ctx.style_mut(|s| s.interaction.tooltip_delay = 1.0e6);
        // VAPORUST_TOUR_PRIVATE=1 (screenshots for the README): no friends panel - other people's
        // names and avatars do not belong in public pictures.
        if std::env::var_os("VAPORUST_TOUR_PRIVATE").is_some() {
            self.show_friends = false;
        }
        let now = ctx.input(|i| i.time);
        // Finished screenshots.
        let shots: Vec<std::sync::Arc<egui::ColorImage>> = ctx.input(|i| {
            i.events
                .iter()
                .filter_map(|e| if let egui::Event::Screenshot { image, .. } = e { Some(image.clone()) } else { None })
                .collect()
        });
        for img in shots {
            if let Some(name) = t.waiting.take() {
                let [w, h] = img.size;
                let raw: Vec<u8> = img.pixels.iter().flat_map(|c| c.to_array()).collect();
                if let Some(buf) = image::RgbaImage::from_raw(w as u32, h as u32, raw) {
                    let _ = buf.save(t.dir.join(format!("{name}.png")));
                }
                // Memory at each step (for measurements): time, step, working set, private, image cache.
                let (ws, private) = crate::stats::memory();
                let line = format!(
                    "{} {name} taskmgr={:.1} private={:.1} images={:.1}\n",
                    chrono::Local::now().format("%H:%M:%S"),
                    ws as f64 / 1048576.0,
                    private as f64 / 1048576.0,
                    crate::imgload::cache_bytes(ctx) as f64 / 1048576.0
                );
                use std::io::Write;
                if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(t.dir.join("mem.txt")) {
                    let _ = f.write_all(line.as_bytes());
                }
            }
        }
        // Windows of their own (properties, chat) are drawn inside the main one: they get into the pictures.
        if !ctx.embed_viewports() && (hidden() || std::env::var_os("VAPORUST_TOUR_EMBED").is_some()) {
            ctx.set_embed_viewports(true);
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(if MOUSE.lock().unwrap().is_empty() { 300 } else { 20 }));
        if t.waiting.is_some() && now - t.asked_at > 10.0 {
            t.asked_at = now;
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot);
        }
        if t.waiting.is_some() || now < t.next_at {
            return;
        }
        // VAPORUST_TOUR_SIZE=760x460: the size of the window.
        if t.started.is_none() {
            let size = std::env::var("VAPORUST_TOUR_SIZE").ok().and_then(|v| v.split_once('x').and_then(|(w, h)| Some(egui::vec2(w.parse().ok()?, h.parse().ok()?))));
            if let Some(s) = size {
                ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(s));
            }
        }
        // Waiting for login and the library (up to 40 s).
        let started = *t.started.get_or_insert(now);
        if t.step == 0 && t.shown.is_none() && (net.owned.is_empty() || self.games.is_empty()) && now - started < 40.0 {
            return;
        }
        if let Some(name) = t.shown.take() {
            t.waiting = Some(name);
            t.asked_at = now;
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot);
            return;
        }
        if let Some(group) = t.clicks.pop() {
            let key = |pressed| vec![egui::Event::Key { key: egui::Key::Escape, physical_key: None, pressed, repeat: false, modifiers: Default::default() }];
            let mut q = MOUSE.lock().unwrap();
            // Not before the first one: the page may be a dialog, and Esc closes it.
            if t.clicks.len() + 1 < clicks(ctx.screen_rect().size()).len() {
                q.extend([key(true), key(false)]);
            }
            for (pos, button) in group {
                // A few empty frames before the click: the menu of the previous one has to open first.
                q.extend((0..15).map(|_| Vec::new()));
                q.push_back(vec![egui::Event::PointerMoved(pos)]);
                if let Some(button) = button {
                    let press = |pressed| vec![egui::Event::PointerButton { pos, button, pressed, modifiers: Default::default() }];
                    q.extend([press(true), press(false)]);
                }
            }
            t.shown = Some(format!("{}_c{}", t.down.1, clicks(ctx.screen_rect().size()).len() - t.clicks.len()));
            t.next_at = now + 1.6;
            return;
        }
        // VAPORUST_TOUR_DOWN=N: every page also scrolled down N times (by most of the window height).
        if t.down.0 > 0 {
            t.down.0 -= 1;
            let c = ctx.screen_rect().center();
            mouse_to(c.x, c.y);
            let delta = egui::vec2(0.0, -ctx.screen_rect().height() * 0.75);
            MOUSE.lock().unwrap().push_back(vec![egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta, modifiers: Default::default() }]);
            t.shown = Some(format!("{}_down{}", t.down.1, tour_down() - t.down.0));
            t.next_at = now + 2.5;
            return;
        }
        // VAPORUST_TOUR_STEPS=inventory,settings_* - only these steps (a star - any ending).
        let only: Vec<String> = std::env::var("VAPORUST_TOUR_STEPS").map(|v| v.split(',').map(|x| x.trim().to_string()).collect()).unwrap_or_default();
        while !only.is_empty() && STEPS.get(t.step).is_some_and(|(n, _)| !only.iter().any(|o| o.strip_suffix('*').map_or(n == o, |p| n.starts_with(p)))) {
            t.step += 1;
        }
        let Some(&(name, wait)) = STEPS.get(t.step) else {
            let _ = std::fs::write(t.dir.join("done.txt"), "ok");
            self.tour = None;
            return;
        };
        let idx = t.step;
        t.step += 1;
        t.shown = Some(format!("{:02}_{name}", idx + 1));
        t.next_at = now + wait;
        t.down = (tour_down(), format!("{:02}_{name}", idx + 1));
        t.clicks = clicks(ctx.screen_rect().size());
        t.clicks.reverse();
        mouse_to(-1.0, -1.0);
        self.tour_apply(ctx, name, net);
    }

    fn tour_apply(&mut self, ctx: &egui::Context, name: &str, net: &NetState) {
        use crate::storewin::Tab;
        let game = self
            .games
            .iter()
            .find(|g| g.ready && Some(g.appid) == std::env::var("VAPORUST_TOUR_APP").ok().and_then(|v| v.parse().ok()))
            .or_else(|| self.games.iter().find(|g| g.ready && g.appid == 550))
            .or_else(|| self.games.iter().find(|g| g.ready))
            .map(|g| (g.appid, g.name.clone()));
        let store_tab = |app: &mut LauncherApp, tab: Tab| {
            app.open_store(None, false);
            if let Some(w) = app.store_win.as_mut() {

                w.set_tab(tab);
            }
        };
        match name {
            "library_groups" => {
                // The whole library split by collections.
                self.close_extras(View::Library);
                self.view = View::Library;
                self.only_installed = false;
                self.collection = None;
            }
            "library_empty" => {
                // A search that finds nothing: the "Nothing found" screen with its buttons.
                self.close_extras(View::Library);
                self.view = View::Library;
                self.lib_page = None;
                self.filter = "zzzz-no-such-game".into();
            }
            "library_grid" | "library_list" | "library_games" => {
                self.filter.clear();
                if name == "library_games" {
                    // VAPORUST_TOUR_ROW=N: row N at the bottom of the window; otherwise - the very bottom.
                    let row = std::env::var("VAPORUST_TOUR_ROW").ok().and_then(|v| v.parse::<usize>().ok()).map_or(1000, |r| 2000 + r);
                    crate::libview::TOUR_GRID_ROW.store(row, std::sync::atomic::Ordering::Relaxed);
                }
                self.close_extras(View::Library);
                self.view = View::Library;
                self.lib_page = None;
                self.settings.view =
                    if name != "library_list" { crate::settings::View::Grid } else { crate::settings::View::List };
            }
            "game_page" => {
                self.filter.clear();
                self.settings.view = crate::settings::View::Grid;
                self.view = View::Library;
                self.lib_page = game.as_ref().map(|g| g.0);
            }
            "workshop_item" => {
                let id = net.ws.lock().unwrap().lists.iter().filter(|l| l.0.app == self.ws_ui.appid).find_map(|l| l.1.as_ref()?.as_ref().ok()?.items.first()).map(|i| i.id);
                if let Some(id) = id {
                    self.ws_ui.open(id);
                }
            }
            "points_stickers" => {
                self.open_points();
                self.points_ui.class = 11;
            }
            "friends" => self.open_friends_page(0),
            "overlay_friends" => crate::overlay::toggle(),
            "notifications" => {
                self.view = View::Library;
                self.settings.fav_friends = net.roster.read().unwrap().values().filter(|f| f.relationship == 3 && (f.steam_id >> 52) & 0xF == 1).take(5).map(|f| f.steam_id).collect();
                self.show_friends = true;
                crate::steamnotif::TOUR_OPEN.store(true, std::sync::atomic::Ordering::Relaxed);
            }
            "friends_window" => {
                // The friends list as a separate window (not saved: the tour does not write settings).
                self.settings.friends_window = true;
                self.show_friends = true;
                self.view = View::Library;
            }
            // Every page of the Properties window (it is a window of its own: photographed from outside).
            _ if name.starts_with("props_") => {
                if let Some((id, n)) = game.clone() {
                    self.open_props(id, n);
                    if let Some(w) = self.props.as_mut() {
                        w.tour_tab(name);
                    }
                }
            }
            // The "Install game" window (nothing is installed).
            "install_ask" => {
                self.view = View::Library;
                // VAPORUST_TOUR_LIBRARY: a second library, as one added with Steam open (tours save nothing).
                if let Ok(dir) = std::env::var("VAPORUST_TOUR_LIBRARY") {
                    if self.settings.pending_libraries.is_empty() {
                        self.settings.pending_libraries.push(dir);
                        self.rescan();
                    }
                }
                // A game that is not installed, when it is asked for.
                let wanted = std::env::var("VAPORUST_TOUR_APP").ok().and_then(|v| v.parse::<u32>().ok());
                let other = net.owned.iter().find(|g| Some(g.app_id) == wanted).map(|g| (g.app_id, g.name.clone()));
                if let Some((id, n)) = other.or(game.clone()) {
                    self.ask_install(id, n);
                }
            }
            "install_add" => self.tour_install(false, ctx),
            "install_eula" => self.tour_install(true, ctx),
            "chat" => {
                self.install_ask = None;
                self.install_ui = Default::default();
                // The chat with a friend (its window is not in the screenshot: it shows the friends list).
                self.show_friends = true;
                self.view = View::Library;
                let pick = {
                    let roster = net.roster.read().unwrap();
                    let mut friends: Vec<_> = roster.values().filter(|f| f.relationship == 3 && (f.steam_id >> 52) & 0xF == 1).collect();
                    friends.sort_by_key(|f| std::cmp::Reverse(net.chats.get(&f.steam_id).map_or(0, |c| c.lines.len())));
                    // VAPORUST_TOUR_CHAT=<name>: this friend, with another conversation in a second tab.
                    let wanted = std::env::var("VAPORUST_TOUR_CHAT").ok();
                    let one = friends.iter().find(|f| wanted.is_some() && f.persona_name.as_deref().map(str::trim) == wanted.as_deref());
                    let first = friends.first().filter(|f| one.is_some_and(|o| o.steam_id != f.steam_id));
                    [first.or(one).or(friends.first()), one.filter(|_| first.is_some())].map(|f| f.map(|f| (f.steam_id, f.persona_name.clone().unwrap_or_default())))
                };
                for (id, name) in pick.into_iter().flatten() {
                    self.open_chat(ctx, id, name, net);
                }
            }
            // A download that is not real (nothing is fetched or written): the page while something runs.
            "downloads_run" => {
                let mut mine: Vec<(u32, String)> = net.owned.iter().filter(|g| !self.games.iter().any(|x| x.appid == g.app_id)).map(|g| (g.app_id, g.name.clone())).collect();
                mine.sort_by(|a, b| a.1.cmp(&b.1));
                const MB: u64 = 1024 * 1024;
                if let Some((appid, name)) = game.clone().or_else(|| mine.first().cloned()) {
                    self.net.lock().unwrap().install = Some(crate::net::Install {
                        appid,
                        name,
                        stage: String::new(),
                        done: 367 * MB,
                        total: 963 * MB,
                        speed: 47.0 * MB as f64,
                        result: None,
                        abort: Default::default(),
                        done_text: String::new(),
                        download: true,
                    });
                    self.settings.downloads = mine.iter().skip(1).take(3).enumerate().map(|(i, g)| crate::settings::QueueItem { done: 159 * MB * i as u64, total: 962 * MB, ..crate::settings::QueueItem::new(g.0, g.1.clone(), i == 2) }).collect();
                }
                crate::downloads::tour_fill(mine.get(4).cloned());
                self.close_extras(View::Downloads);
                self.view = View::Downloads;
            }
            "downloads" => {
                self.close_extras(View::Downloads);
                self.view = View::Downloads;
            }
            "profile" => {
                if let Some(me) = net.my_id {
                    self.open_profile(me, net);
                }
            }
            "store_search" => {
                store_tab(self, Tab::Home);
                if let Some(w) = self.store_win.as_mut() {
                    w.tour_search("portal");
                }
            }
            "store_home" => store_tab(self, Tab::Home),
            "store_curators" => store_tab(self, Tab::Curators),
            "store_panel_1" => {
                store_tab(self, Tab::Home);
                mouse_to(50.0, 88.0);
            }
            "store_panel_2" => mouse_to(170.0, 88.0),
            "store_panel_3" => mouse_to(300.0, 88.0),
            "store_new" | "store_genre" => {
                store_tab(self, Tab::Home);
                if let Some(w) = self.store_win.as_mut() {
                    let (t, q) = if name == "store_new" { ("Популярные новинки", "filter=popularnew&sort_by=Released_DESC&os=win") } else { ("Ролевая игра", "tags=122") };
                    w.tour_page(t, q);
                }
            }
            "store_tags" => {
                store_tab(self, Tab::Home);
                if let Some(w) = self.store_win.as_mut() {
                    w.tour_page("", "");
                }
            }
            "cart" => self.open_cart(),
            // The window after "Add to Cart", for the first line of the real cart: nothing is added.
            "cart_added" => {
                let mut net = self.net.lock().unwrap();
                net.cart_added = match &net.cart {
                    Some(Ok(c)) => c.lines.first().map(|l| l.line_id),
                    _ => None,
                };
            }
            "profile_edit" => self.open_profile_edit(),
            "profile_edit_privacy" => self.edit_ui.tab = 2,
            "profile_look" => {
                self.open_profile_edit();
                self.edit_ui.tab = 3;
            }
            "profile_look_theme" => self.edit_ui.tab = 7,
            "stats_achievements" => {
                self.open_stats();
                self.stats_ui.tab = 1;
            }
            "friends_coplay" => self.open_friends_page(3),
            "friends_groups" => {
                self.open_friends_page(6);
                let _ = self.tx.send(crate::net::Cmd::GroupSearch("valve".into(), 0));
            }
            "friends_followed" => self.open_friends_page(7),
            "review_page" => {
                if let Ok(url) = std::env::var("VAPORUST_TOUR_REVIEW") {
                    crate::reviewpage::open(&url);
                }
            }
            "hub_live" => {
                self.open_hub();
                self.hub_ui.sub = 13;
            }
            "achievements" => {
                if let Some((id, n)) = game.clone() {
                    let _ = self.tx.send(crate::net::Cmd::Achievements(id));
                    self.close_extras(View::Achievements);
                    self.ach_open = Some((id, n));
                    self.view = View::Achievements;
                }
            }
            "props" => {
                if let Some((id, n)) = game.clone() {
                    self.open_props(id, n);
                }
            }
            "music" => self.open_music(),
            "workshop_collections" => {
                if let Some((id, n)) = game.clone() {
                    self.open_workshop(id, n, false);
                    self.ws_ui.ensure(self.ws_open.as_ref().map_or(0, |w| w.0), &mut Vec::new());
                    self.ws_ui.list = Some(crate::workshop::Key::new(self.ws_ui.appid, crate::workshop::Kind::Collections));
                }
            }
            "store_deals" => store_tab(self, Tab::Deals),
            "store_charts" => store_tab(self, Tab::Charts),
            "store_discovery" => store_tab(self, Tab::Discovery),
            "store_wishlist" => store_tab(self, Tab::Wishlist),
            "store_page" => self.open_store(Some(std::env::var("VAPORUST_TOUR_APP").ok().and_then(|v| v.parse().ok()).unwrap_or(620)), false),
            "inventory" => self.open_inventory(false),
            "inventory_sell" => {
                // The first sellable item of the loaded inventory (nothing is sold - only the block is shown).
                let inv = net.inv.lock().unwrap();
                let pick = inv.items.iter().find_map(|((app, ctx), r)| {
                    r.as_ref().ok()?.iter().find(|i| i.marketable).map(|i| (*app, *ctx, i.asset_id.clone()))
                });
                drop(inv);
                if let (Some((app, ctx, asset)), Some(w)) = (pick, self.inv_win.as_mut()) {
                    w.tour_select(app, ctx, &asset);
                }
            }
            "news_item" => {
                let item = net.news_feed.as_ref().and_then(|r| r.as_ref().ok()).and_then(|v| v.iter().filter(|n| game.as_ref().is_some_and(|g| g.0 == n.appid)).max_by_key(|n| n.comments).or(v.iter().max_by_key(|n| n.comments)).cloned());
                if let Some(n) = item {
                    self.open_news_item(n);
                }
            }
            "hub_news" => {
                if let Some((id, name)) = game {
                    crate::storewin::ask(crate::storewin::UiReq::HubNews(id, name));
                }
            }
            "news" => {
                self.close_extras(View::News);
                self.view = View::News;
            }
            "activity" => self.open_activity(),
            "groups" => self.open_groups(),
            "screenshots" => self.open_shots(None),
            "storage" => self.open_storage(),
            "badges" => self.open_badges(),
            "points" => self.open_points(),
            "family" => self.open_family(),
            "servers" => self.open_servers(),
            "history" => self.open_history(),
            // The friends list with people in games (friendslist.rs draws samples).
            "friends_states" | "friends_compact" => {
                self.open_history();
                self.settings.friends_compact = name == "friends_compact";
                SAMPLE_GAMES.store(true, std::sync::atomic::Ordering::Relaxed);
            }
            "help_doc" => self.open_help(1),
            "help_system" => self.open_help(crate::helpdocs::SYSTEM),
            "small" => self.small_on(ctx),
            "backup" => self.backup_ui.open = true,
            "stats" => {
                self.open_stats();
                self.stats_ui.tab = 0;
            }
            "market" => {
                self.open_market();
                self.inv_win.as_mut().unwrap().tour_search("Mann Co. Supply Crate Key");
            }
            "market_home" => self.open_market(),
            "market_skin" => {
                self.open_market();
                self.inv_win.as_mut().unwrap().mk.open(crate::tradeui::MarketItem { appid: 730, hash: "AK-47 | Redline (Field-Tested)".into(), name: "AK-47 | Redline".into(), icon: None, about: "Counter-Strike 2".into() });
            }
            "market_item" => {
                self.open_market();
                self.inv_win.as_mut().unwrap().mk.open(crate::tradeui::MarketItem { appid: 440, hash: "Mann Co. Supply Crate Key".into(), name: "Mann Co. Supply Crate Key".into(), icon: None, about: "Team Fortress 2".into() });
            }
            "hub" => self.open_hub(),
            p if p == "person" || p.starts_with("person_") => {
                if let Some(id) = std::env::var("VAPORUST_TOUR_PERSON").ok().and_then(|p| p.parse().ok()).or(net.my_id) {
                    match crate::person::Tab::from_section(p.trim_start_matches("person_").replace("artwork", "images").replace("workshop", "myworkshopfiles").as_str()) {
                        Some(t) => self.open_person(id, String::new(), t),
                        None => self.open_profile(id, net),
                    }
                }
            }
            "guide" => {
                if let Some((_, _, Ok(l))) = &net.comm_guides {
                    if let Some(g) = l.list.first() {
                        let _ = self.tx.send(crate::net::Cmd::CommGuide(g.id));
                    }
                }
            }
            "forums" => self.open_forums(None),
            "forum" => self.open_forums(Some("https://steamcommunity.com/discussions/forum/1/")),
            "forum_search" => {
                self.community_ui.tab = 0;
                if let Some((_, f)) = &mut self.community_ui.forum {
                    f.key.query = "crash".into();
                }
            }
            "topic" => {
                self.community_ui.tab = 0;
                if let Some((_, Ok(f))) = &net.forum {
                    if let Some(t) = f.list.iter().max_by_key(|t| t.replies) {
                        let _ = self.tx.send(crate::net::Cmd::CommTopic { url: t.url.clone(), page: 0 });
                    }
                }
            }
            "group" => self.open_group("https://steamcommunity.com/groups/steamuniverse".into()),
            "group_news" => self.group_ui.tab = crate::grouppage::Tab::News,
            "group_topics" => self.group_ui.tab = crate::grouppage::Tab::Topics,
            "group_members" => self.group_ui.tab = crate::grouppage::Tab::Members,
            "community_topics" => self.community_ui.tab = 0,
            "community_guides" => self.community_ui.tab = 1,
            "community" => {
                if let Some((id, n)) = game.clone() {
                    self.open_community(id, n);
                }
            }
            "workshops" => self.open_workshops(),
            "workshop_browse" => self.ws_ui.list = Some(crate::workshop::Key::new(self.ws_ui.appid, crate::workshop::Kind::Items)),
            "workshop" => {
                if let Some((id, n)) = game.clone() {
                    self.open_workshop(id, n, false);
                }
            }
            s if s.starts_with("settings_") => {
                self.close_extras(View::Settings);
                self.view = View::Settings;
                let i: usize = s[9..].parse().unwrap_or(0);
                self.settings_section = crate::settingsui::Sect::ALL.get(i).copied().unwrap_or(crate::settingsui::Sect::About);
            }
            "theme_oled" | "theme_classic" => {
                self.view = View::Library;
                self.lib_page = None;
                crate::theme::set_palette(&name[6..], "");
                crate::theme::apply(ctx);
            }
            // A plugin's page, if that plugin is installed and turned on.
            s if s.starts_with("plugin_") => {
                self.plugin_host.page = Some(s[7..].to_string());
                self.close_extras(View::Plugin);
                self.view = View::Plugin;
            }
            "bigpicture" | "bigpicture_plugin" => {
                crate::theme::set_palette("steam", "");
                crate::theme::apply(ctx);
                self.bp.on = true;
                self.bp.plugin = (name == "bigpicture_plugin").then(|| self.plugin_big_pages().last().map(|p| p.0.clone())).flatten();
            }
            _ => {}
        }
        let _ = net;
    }
}
