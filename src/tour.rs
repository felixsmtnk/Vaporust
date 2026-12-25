//! Section tour with screenshots - for development and UI checks.
//! Launch: VAPORUST_TOUR=<folder> vaporust.exe. Vaporust opens the main window sections
//! one by one and saves a screenshot of each (<folder>\NN_name.png), then writes "done.txt".
//! It buys, sends and changes nothing: it only switches tabs.

use crate::util::{Locked as _, Shared as _};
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
    if let Some(events) = MOUSE.locked().pop_front() {
        raw.events.extend(events);
    }
}

fn mouse_to(x: f32, y: f32) {
    MOUSE.locked().push_back(vec![egui::Event::PointerMoved(egui::pos2(x, y))]);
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
    // SAFETY: our own window handle; for one that is gone the call only fails.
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
    ("order_friends", 8.0),
    ("order_achievements", 8.0),
    ("order_added", 8.0),
    ("order_metacritic", 14.0),
    ("library_empty", 2.0),
    ("game_page", 6.0),
    ("game_custom", 4.0),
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
    ("store_chart_week", 7.0),
    ("store_chart_month", 7.0),
    ("store_chart_deck", 7.0),
    ("store_calendar", 9.0),
    ("store_sales", 9.0),
    ("store_sale", 12.0),
    ("store_discovery", 8.0),
    ("store_wishlist", 8.0),
    ("store_wish_opts", 8.0),
    ("store_page", 12.0),
    ("store_my_tags", 3.0),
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
    ("broadcast", 16.0),
    ("tab_shots", 7.0),
    ("hub_picture", 6.0),
    ("hub_unknown", 7.0),
    ("tab_art", 7.0),
    ("tab_live", 7.0),
    ("tab_videos", 7.0),
    ("tab_news", 7.0),
    ("tab_reviews", 7.0),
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
    ("inventory", 9.0),
    ("inventory_offers", 6.0),
    // The same page with offers made up of the own items (nothing is sent).
    ("inventory_offers_sample", 3.0),
    ("inventory_gems", 6.0),
    ("inventory_trades", 6.0),
    ("inventory_history", 6.0),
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
    ("screenshots_list", 3.0),
    ("storage", 6.0),
    ("badges", 8.0),
    ("badges_cards", 8.0),
    ("badges_cards_other", 8.0),
    ("friends_page", 5.0),
    ("friends_add", 3.0),
    ("friends_manage", 3.0),
    ("points", 8.0),
    ("family", 8.0),
    // A family that does not exist: its pages.
    ("family_members", 3.0),
    ("family_library", 5.0),
    ("family_requests", 2.0),
    ("family_playtime", 3.0),
    ("family_history", 2.0),
    ("family_rules", 2.0),
    ("stats_achievements", 6.0),
    ("profile_look", 7.0),
    ("profile_edit_avatar", 3.0),
    ("profile_look_theme", 3.0),
    ("profile_look_mini", 3.0),
    ("profile_look_game", 3.0),
    ("profile_look_badge", 5.0),
    ("profile_showcases", 5.0),
    ("stats", 4.0),
    ("servers", 9.0),
    ("history", 8.0),
    ("friends_states", 5.0),
    ("friends_compact", 3.0),
    ("small", 3.0),
    ("help_doc", 5.0),
    ("help_system", 5.0),
    ("backup", 3.0),
    // Every small window over the library.
    ("win_accounts", 1.5),
    ("win_key", 1.5),
    ("win_wallet", 1.5),
    ("win_custom", 1.5),
    ("win_link", 1.5),
    ("win_exp", 1.5),
    ("win_quit", 1.5),
    ("win_group", 1.5),
    ("win_award", 6.0),
    ("win_review", 6.0),
    ("win_topic", 1.5),
    ("win_note", 1.5),
    ("win_nick", 1.5),
    ("win_remove", 1.5),
    ("win_block", 1.5),
    ("win_games", 6.0),
    ("win_art", 1.5),
    ("win_leave", 1.5),
    ("win_smart", 1.5),
    ("win_uninstall", 1.5),
    ("win_fnote", 1.5),
    ("community", 8.0),
    // Pages of the person VAPORUST_TOUR_PERSON (a SteamID), their profile first.
    ("person", 8.0),
    ("person_badges", 6.0),
    ("person_inventory", 7.0),
    ("person_friends", 5.0),
    ("person_groups", 5.0),
    ("person_reviews", 5.0),
    ("person_screenshots", 7.0),
    ("person_artwork", 5.0),
    ("person_videos", 5.0),
    ("person_workshop", 5.0),
    ("person_guides", 5.0),
    ("person_awards", 5.0),
    ("community_topics", 6.0),
    ("community_guides", 6.0),
    ("guide", 8.0),
    ("topic", 6.0),
    // The same topic as if it were an own one: the editors (nothing is sent).
    ("topic_edit", 2.0),
    ("forums", 5.0),
    ("forum", 5.0),
    ("forum_search", 5.0),
    ("shelves", 9.0),
    ("link", 7.0),
    ("group", 9.0),
    ("group_news", 3.0),
    ("group_topics", 6.0),
    ("group_members", 6.0),
    ("group_events", 6.0),
    ("group_invite", 3.0),
    ("group_manage", 3.0),
    ("group_manage_event", 3.0),
    ("group_manage_people", 5.0),
    ("group_manage_requests", 5.0),
    ("group_manage_history", 5.0),
    ("group_manage_profile", 5.0),
    ("group_manage_rights", 5.0),
    ("hub", 8.0),
    ("workshop", 8.0),
    ("workshop_item", 6.0),
    ("workshop_collection", 12.0),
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
    ("support", 7.0),
    ("support_game", 5.0),
    ("support_issue", 5.0),
    ("support_article", 5.0),
    ("support_requests", 5.0),
    // The header and the pages without a connection or a login; the last steps, the session is left as it is.
    ("state_nonet", 2.0),
    ("state_offline", 2.0),
    ("state_wait", 2.0),
    ("state_local", 2.0),
    ("state_login", 2.0),
    ("state_wizard", 2.0),
    ("state_end", 1.0),
    ("bigpicture", 4.0),
    ("bigpicture_plugin", 4.0),
];

fn tour_down() -> u32 {
    std::env::var("VAPORUST_TOUR_DOWN").ok().and_then(|v| v.parse().ok()).unwrap_or(0)
}

impl LauncherApp {
    /// The small windows of the previous step do not stay over the next pages.
    fn tour_close_windows(&mut self) {
        self.accounts_open = false;
        self.key_input = None;
        self.wallet_input = None;
        self.custom_edit = None;
        self.quit_ask = false;
        self.dialogs = Default::default();
        self.social_ui = Default::default();
        (self.note_edit, self.art_edit, self.uninstall_ask) = (None, None, None);
        self.groups_ui.leave = None;
        self.smart_edit.open = false;
        crate::viewer::close();
        crate::chatwin::tour_link(None);
        crate::exp::tour_ask(None);
    }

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
        ctx.request_repaint_after(std::time::Duration::from_millis(if MOUSE.locked().is_empty() { 300 } else { 20 }));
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
            let mut q = MOUSE.locked();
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
            // In parts, each with the pointer: the real mouse may take it away in between.
            let delta = egui::vec2(0.0, -ctx.screen_rect().height() * 0.75 / 6.0);
            let part = vec![egui::Event::PointerMoved(c), egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta, modifiers: Default::default() }];
            MOUSE.locked().extend(std::iter::repeat_n(part, 6).chain(std::iter::repeat_n(vec![egui::Event::PointerMoved(c)], 12)));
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
        use crate::storewin::{Page, Tab};
        let wanted = std::env::var("VAPORUST_TOUR_APP").ok().and_then(|v| v.parse::<u32>().ok());
        let owned = net.owned.iter().find(|g| Some(g.app_id) == wanted).map(|g| (g.app_id, g.name.clone()));
        let game = self
            .games
            .iter()
            .find(|g| g.ready && Some(g.appid) == wanted)
            .or_else(|| self.games.iter().find(|g| g.ready && g.appid == 550))
            .or_else(|| self.games.iter().find(|g| g.ready))
            .map(|g| (g.appid, g.name.clone()));
        let game = owned.or(game);
        let store_tab = |app: &mut LauncherApp, tab: Tab| {
            app.open_store(None, false);
            if let Some(w) = app.store_win.as_mut() {

                w.set_tab(tab);
            }
        };
        self.tour_close_windows();
        match name {
            s if s.starts_with("order_") => {
                use crate::settings::Sort;
                self.settings.sort = [Sort::Friends, Sort::Achievements, Sort::Added, Sort::Metacritic].into_iter().find(|o| s.ends_with(&format!("{o:?}").to_lowercase())).unwrap_or_default();
            }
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
            "game_custom" => {
                self.view = View::Library;
                self.lib_page = self.settings.custom_games.first().map(|g| g.id);
            }
            "workshop_collection" => {
                let id = net.ws.locked().lists.iter().filter(|l| l.0.app == self.ws_ui.appid && l.0.kind == crate::workshop::Kind::Collections).find_map(|l| l.1.as_ref()?.as_ref().ok()?.items.first()).map(|i| i.id);
                if let Some(id) = id {
                    self.ws_ui.open(id);
                }
            }
            "workshop_item" => {
                let id = net.ws.locked().lists.iter().filter(|l| l.0.app == self.ws_ui.appid).find_map(|l| l.1.as_ref()?.as_ref().ok()?.items.first()).map(|i| i.id);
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
                self.settings.fav_friends = net.roster.reading().values().filter(|f| f.is_friend()).take(5).map(|f| f.steam_id).collect();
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
                    let roster = net.roster.reading();
                    let mut friends: Vec<_> = roster.values().filter(|f| f.is_friend()).collect();
                    friends.sort_by_key(|f| std::cmp::Reverse(net.chats.get(&f.steam_id).map_or(0, |c| c.lines.len())));
                    // VAPORUST_TOUR_CHAT=<name>: this friend, with another conversation in a second tab.
                    let wanted = std::env::var("VAPORUST_TOUR_CHAT").ok();
                    let one = friends.iter().find(|f| wanted.is_some() && f.persona_name.as_deref().map(str::trim) == wanted.as_deref());
                    let first = friends.first().filter(|f| one.is_some_and(|o| o.steam_id != f.steam_id));
                    [first.or(one).or(friends.first()), one.filter(|_| first.is_some())].map(|f| f.map(|f| (f.steam_id, f.persona_name.clone().unwrap_or_default())))
                };
                for (id, name) in pick.into_iter().flatten() {
                    // VAPORUST_TOUR_INVITE=1: invitations that nobody sent, only on this screen.
                    if std::env::var_os("VAPORUST_TOUR_INVITE").is_some() {
                        let now = crate::util::unix_now();
                        // Steam keeps telling the real status: hold ours while the picture is taken.
                        let roster = net.roster.clone();
                        std::thread::spawn(move || {
                            for _ in 0..100 {
                                if let Some(f) = roster.writing().get_mut(&id) {
                                    f.game_app_id = Some(550);
                                }
                                std::thread::sleep(std::time::Duration::from_millis(100));
                            }
                        });
                        let mut n = self.net.locked();
                        let lines = &mut std::sync::Arc::make_mut(&mut n.chats).entry(id).or_default().lines;
                        for (i, (from_self, app)) in [(false, 550), (false, 620), (true, 550)].into_iter().enumerate() {
                            let text = format!("[lobbyinvite appid=\"{app}\" lobbyid=\"1\"][/lobbyinvite]");
                            lines.push(crate::net::ChatLine { from_self, text, time: now + i as u64, ordinal: 0, exact: true, reactions: Vec::new() });
                        }
                    }
                    self.open_chat(ctx, id, name, net);
                }
            }
            // A download that is not real (nothing is fetched or written): the page while something runs.
            "downloads_run" => {
                let mut mine: Vec<(u32, String)> = net.owned.iter().filter(|g| !self.games.iter().any(|x| x.appid == g.app_id)).map(|g| (g.app_id, g.name.clone())).collect();
                mine.sort_by(|a, b| a.1.cmp(&b.1));
                const MB: u64 = 1024 * 1024;
                if let Some((appid, name)) = game.clone().or_else(|| mine.first().cloned()) {
                    self.net.locked().install = Some(crate::net::Install {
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
                let mut net = self.net.locked();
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
            "profile_look_theme" => self.edit_ui.tab = 5,
            "profile_edit_avatar" => self.edit_ui.tab = 1,
            "profile_look_mini" => self.edit_ui.tab = 4,
            "profile_look_game" => self.edit_ui.tab = 6,
            "profile_look_badge" => self.edit_ui.tab = 7,
            "profile_showcases" => self.edit_ui.tab = 8,
            "stats_achievements" => {
                self.open_stats();
                self.stats_ui.tab = 1;
            }
            "friends_coplay" => self.open_friends_page(3),
            "friends_page" => self.open_friends_page(0),
            "friends_add" => self.open_add_friend(),
            "friends_manage" => {
                self.open_friends_page(0);
                self.friends_page.show_manage();
            }
            "badges_cards" => self.open_cards(net.my_id.unwrap_or(0), 550, false),
            "badges_cards_other" => self.open_cards(std::env::var("VAPORUST_TOUR_PERSON").ok().and_then(|p| p.parse().ok()).unwrap_or(0), 440, false),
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
            "broadcast" => {
                // The first one of the list: whoever broadcasts now.
                let first = net.hub.cards.iter().find(|c| c.kind == crate::hub::Kind::Broadcast).map(|c| c.id);
                if let Some(id) = first {
                    self.open_broadcast(id, "");
                }
            }
            "hub_live" => {
                self.open_hub();
                self.hub_ui.sub = 13;
            }
            "tab_shots" | "tab_art" | "tab_live" | "tab_videos" | "tab_news" | "tab_reviews" => {
                use crate::community::{FEED, NEWS};
                if let Some((id, n)) = game.clone() {
                    self.open_community(id, n);
                }
                self.community_ui.tab = match name {
                    "tab_shots" => FEED + 2,
                    "tab_art" => FEED + 4,
                    "tab_live" => FEED + crate::hub::LIVE,
                    "tab_videos" => FEED + 3,
                    "tab_reviews" => FEED + 10,
                    _ => NEWS,
                };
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
            "store_chart_week" | "store_chart_month" | "store_chart_deck" => {
                use crate::storecharts::{last_week, month_start, Kind};
                store_tab(self, Tab::Charts);
                let now = crate::util::unix_now();
                if let Some(w) = &mut self.store_win {
                    w.chart = match name {
                        "store_chart_week" => Kind::Weekly(last_week(now), [0, 0]),
                        "store_chart_month" => Kind::Monthly(month_start(now, 1)),
                        _ => Kind::Deck(2),
                    };
                }
            }
            "store_calendar" => self.open_store_page(Page::Calendar),
            "store_sales" => self.open_store_page(Page::Sales),
            "store_sale" => {
                let first = net.store.locked().sale_list.as_ref().and_then(|r| r.as_ref().ok()).and_then(|l| l.first()).map(|c| format!("{}/{}", c.clan, c.gid));
                let key = std::env::var("VAPORUST_TOUR_SALE").ok().or(first);
                self.open_store_page(key.map_or(Page::Sales, Page::Sale));
            }
            "store_discovery" => store_tab(self, Tab::Discovery),
            "store_wishlist" => store_tab(self, Tab::Wishlist),
            "store_wish_opts" => {
                store_tab(self, Tab::Wishlist);
                if let Some(w) = &mut self.store_win {
                    (w.wish_opts.open, w.wish_opts.compact) = (true, true);
                }
            }
            "store_my_tags" => crate::storetags::open(std::env::var("VAPORUST_TOUR_APP").ok().and_then(|v| v.parse().ok()).unwrap_or(620)),
            "store_page" => self.open_store(Some(std::env::var("VAPORUST_TOUR_APP").ok().and_then(|v| v.parse().ok()).unwrap_or(620)), false),
            "inventory" => {
                self.open_inventory(false);
                if let Some(w) = &mut self.inv_win {
                    w.tour_page(0);
                }
            }
            "inventory_offers" | "inventory_gems" | "inventory_trades" | "inventory_history" => {
                if let Some(w) = &mut self.inv_win {
                    w.tour_page(match name {
                        "inventory_offers" => 1,
                        "inventory_gems" => 2,
                        "inventory_trades" => 3,
                        _ => 4,
                    });
                }
            }
            "inventory_offers_sample" => {
                let mut inv = net.inv.locked();
                let items: Vec<_> = inv.items.values().filter_map(|i| i.as_ref().ok()).flatten().take(9).map(|i| crate::trade::OfferItem { name: i.name.clone(), icon: i.icon_url.clone(), amount: i.amount }).collect();
                let who = net.roster.reading().values().find(|f| f.is_friend()).map_or(0, |f| f.steam_id);
                let one = crate::trade::Offer { id: "1".into(), partner: who, name: "Pat".into(), message: "This for that?".into(), give: items.iter().take(2).cloned().collect(), get: items.iter().skip(2).cloned().collect(), incoming: true, state: 2, time: crate::util::unix_now(), ..Default::default() };
                let two = crate::trade::Offer { id: "2".into(), give: Vec::new(), message: String::new(), state: 11, ..one.clone() };
                inv.trade.offers = Some(Ok(vec![one, two]));
            }
            "inventory_sell" => {
                // The first sellable item of the loaded inventory (nothing is sold - only the block is shown).
                let inv = net.inv.locked();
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
            "screenshots_list" => {
                let some = net.cloud_shots.iter().filter_map(|c| c.as_ref().ok()).flat_map(|c| c.2.iter().take(3)).map(|s| s.id.to_string()).collect::<Vec<_>>();
                if let Some(w) = &mut self.shots_win {
                    w.tour_list(some.into_iter());
                }
            }
            "hub_picture" => {
                // The picture with most comments of the hub on the screen.
                if let Some(c) = net.hub.cards.iter().filter(|c| c.kind == crate::hub::Kind::Picture).max_by_key(|c| c.comments) {
                    crate::hub::open_card(ctx, &net.hub, c);
                }
            }
            "hub_unknown" => self.open_link(ctx, "https://steamcommunity.com/app/524220"),
            "storage" => self.open_storage(),
            "badges" => self.open_badges(),
            "points" => self.open_points(),
            "family" => self.open_family(),
            s if s.starts_with("family_") => {
                use crate::family::Tab;
                self.open_family();
                self.family_ui.asked = true;
                let mut some = net.roster.reading().values().filter(|f| f.is_friend()).map(|f| f.steam_id).collect::<Vec<_>>().into_iter();
                let sample = crate::family::sample(net.my_id.unwrap_or(0), std::array::from_fn(|_| some.next().unwrap_or(0)));
                self.family_ui.tab = match s {
                    "family_library" => Tab::Library,
                    "family_requests" => Tab::Requests,
                    "family_playtime" => Tab::Playtime,
                    "family_history" => Tab::History,
                    _ => Tab::Members,
                };
                if s == "family_rules" {
                    self.family_ui.rules = sample.rules.iter().next().map(|(id, r)| (*id, r.clone(), String::new()));
                }
                self.net.locked().family_group = Some(Ok(std::sync::Arc::new(sample)));
            }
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
            w if w.starts_with("win_") => {
                self.view = View::Library;
                self.lib_page = None;
                self.tour_close_windows();
                let friend = net.roster.reading().values().find(|f| f.relationship == 3 && f.persona_name.is_some()).map(|f| (f.steam_id, f.persona_name.clone().unwrap_or_default()));
                let (who, whose) = friend.unwrap_or((1, "Friend".into()));
                let (app, title) = game.clone().unwrap_or((550, "Left 4 Dead 2".into()));
                match &w[4..] {
                    "accounts" => self.accounts_open = true,
                    "key" => self.key_input = Some(String::new()),
                    "wallet" => self.wallet_input = Some(String::new()),
                    "custom" => self.custom_edit = Some(Default::default()),
                    "link" => crate::chatwin::tour_link(Some("https://example.com/some/page".into())),
                    "exp" => crate::exp::tour_ask(Some("Award".into())),
                    "quit" => self.quit_ask = true,
                    "group" => self.social_ui.group_create = Some((String::new(), Default::default())),
                    "award" => self.social_ui.award = Some((3, who.to_string(), whose)),
                    "review" => self.open_review(app, title),
                    "topic" => self.open_topic("https://steamcommunity.com/app/550/discussions/".into(), title),
                    "note" => self.note_edit = Some((app, title, "Hard to forget.".into())),
                    "nick" => self.social_ui.nick_edit = Some((who, whose, String::new())),
                    "fnote" => self.social_ui.note_edit = Some((who, whose, String::new())),
                    "remove" => self.social_ui.confirm_remove = Some(who),
                    "block" => self.social_ui.confirm_block = Some((who, true)),
                    "games" => {
                        let _ = self.tx.send(crate::net::Cmd::UserGames(who));
                        self.social_ui.user_games = Some((who, whose));
                    }
                    "art" => self.art_edit = Some((app, title)),
                    "leave" => self.groups_ui.leave = Some((1, "Group".into())),
                    "smart" => self.smart_edit.open = true,
                    _ => self.uninstall_ask = Some((app, title, 0)),
                }
            }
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
            "shelves" => {
                self.settings.shelves = vec!["friends".into(), "most".into()];
                self.close_extras(View::Library);
                self.view = View::Library;
                (self.lib_page, self.collections_page) = (None, false);
            }
            // VAPORUST_TOUR_LINK=<address>: the program's own page for it.
            "link" => {
                if let Some(u) = std::env::var("VAPORUST_TOUR_LINK").ok().filter(|u| crate::route::goto(u).is_some()) {
                    self.open_link(ctx, &u);
                }
            }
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
            "topic_edit" => {
                if let Some(Ok(t)) = &mut self.net.locked().comm_topic {
                    (t.can_edit, t.can_delete) = (true, true);
                    if let Some(r) = t.replies.first_mut() {
                        (r.can_edit, r.can_delete) = (true, true);
                    }
                    ctx.data_mut(|d| d.insert_temp(crate::community::edit_key(&t.topic, ""), (t.title.clone(), t.raw.clone())));
                }
            }
            "group" => self.open_group(std::env::var("VAPORUST_TOUR_GROUP").unwrap_or_else(|_| "https://steamcommunity.com/groups/steamuniverse".into())),
            "group_news" => self.group_ui.tab = crate::grouppage::Tab::News,
            "group_topics" => self.group_ui.tab = crate::grouppage::Tab::Topics,
            "group_members" => self.group_ui.tab = crate::grouppage::Tab::Members,
            "group_events" => self.group_ui.tab = crate::grouppage::Tab::Events,
            "group_invite" => self.group_ui.admin.invite = Some(Default::default()),
            _ if name.starts_with("group_manage") => {
                self.group_ui.admin.invite = None;
                self.group_ui.tab = crate::grouppage::Tab::Manage;
                self.group_ui.admin.tour(name.trim_start_matches("group_manage"));
            }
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
            "support" => {
                self.open_support(None);
            }
            "support_game" => self.open_support(Some("https://help.steampowered.com/wizard/HelpWithGame/?appid=550")),
            "support_issue" => self.open_support(Some("https://help.steampowered.com/wizard/HelpWithSteamIssue/?issueid=816")),
            "support_article" => self.open_support(Some("https://help.steampowered.com/faqs/view/054C-3167-DD7F-49D4")),
            "support_requests" => self.open_support(Some("https://help.steampowered.com/wizard/HelpRequests")),
            s if s.starts_with("state_") => {
                self.close_extras(View::Library);
                self.view = View::Library;
                self.lib_page = None;
                self.settings.view = crate::settings::View::Grid;
                self.settings.local_mode = s == "state_local";
                self.settings.wizard_done = s != "state_wizard";
                self.offline_retry = Some(std::time::Instant::now());
                static LOGIN: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);
                let mut kept = LOGIN.locked();
                let mut n = self.net.locked();
                if kept.is_none() {
                    *kept = n.account.take();
                }
                let online = s == "state_wizard" || s == "state_end";
                n.account = if online { kept.clone() } else { None };
                n.offline = s == "state_nonet" || s == "state_offline";
                n.stay_offline = s == "state_offline";
                n.need_login = s == "state_login";
                n.busy = s == "state_wait";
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

/// The wizard is shown in a tour only on its own step.
pub fn wizard_step() -> bool {
    std::env::var("VAPORUST_TOUR_STEPS").is_ok_and(|v| v.split(',').any(|s| s.trim() == "state_wizard" || s.trim() == "state_*"))
}
