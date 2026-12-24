//! "Screenshots", as the Steam window of the same name: pictures on this PC (Steam folder
//! userdata\<account>\760\remote\<game>\screenshots) and those in the Steam cloud (GetUserFiles) on one
//! page. The grid or the list, the game and the order, choosing several to delete or share.

use crate::util::Locked as _;
use crate::net::{Cmd, NetState};
use crate::viewer::Act;
use crate::{theme, LauncherApp};
use steam::steam_client::CloudScreenshot;
use eframe::egui;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// A screenshot on this PC.
#[derive(Clone)]
pub struct LocalShot {
    pub appid: u64,
    pub path: PathBuf,
    pub thumb: Option<PathBuf>,
    /// File modification time (unix).
    pub time: u64,
    /// Downloaded from the cloud by Vaporust (Pictures\Vaporust\<game>): the game name comes from the folder name.
    pub game: Option<String>,
}

pub struct ShotsWin {
    /// Only this game (None - all).
    pub filter: Option<u32>,
    /// 0 - all, 1 - on this PC, 2 - in the Steam cloud.
    source: u8,
    oldest: bool,
    /// The list instead of the grid.
    rows: bool,
    /// "Select...": choosing and the chosen ones.
    picking: bool,
    picked: std::collections::HashSet<String>,
    /// The search of a game in the filter; games that have screenshots.
    find: String,
    games: std::collections::BTreeMap<u32, String>,
    local: Option<Vec<LocalShot>>,
    /// Looking for screenshots on the disk (its own thread).
    scan: Option<crate::util::Later<Vec<LocalShot>>>,
    /// For which game cloud ones were already requested - so we do not ask every frame; the next page.
    cloud_asked: Option<u32>,
    page_asked: (u32, u32),
    /// Download-to-computer progress.
    status: Arc<Mutex<String>>,
    /// The download finished - reread the folders.
    rescan: Arc<std::sync::atomic::AtomicBool>,
}

impl ShotsWin {
    pub fn new(filter: Option<u32>) -> Self {
        Self {
            filter,
            source: 0,
            oldest: false,
            rows: false,
            picking: false,
            picked: Default::default(),
            find: String::new(),
            games: Default::default(),
            local: None,
            scan: None,
            cloud_asked: None,
            page_asked: (0, 0),
            status: Default::default(),
            rescan: Default::default(),
        }
    }
}

/// Steam user folder (userdata\<account>) - the one whose localconfig.vdf is the most recent.
fn user_dir(steam_dir: &Path) -> Option<PathBuf> {
    crate::launchopts::find_localconfig(steam_dir)?.parent()?.parent().map(Path::to_path_buf)
}

/// All screenshots on this PC, newest first.
pub fn scan_local(steam_dir: &Path) -> Vec<LocalShot> {
    let mut out = Vec::new();
    let Some(remote) = user_dir(steam_dir).map(|u| u.join("760").join("remote")) else { return out };
    let Ok(apps) = std::fs::read_dir(&remote) else { return out };
    for app in apps.flatten() {
        let Some(appid) = app.file_name().to_str().and_then(|s| s.parse::<u64>().ok()) else { continue };
        scan_folder(&app.path(), appid, &mut out);
    }
    out.sort_by(|a, b| b.time.cmp(&a.time));
    out
}

/// Screenshots of one game on this PC, newest first.
pub fn scan_game(steam_dir: &Path, appid: u32) -> Vec<LocalShot> {
    let mut out = Vec::new();
    if let Some(u) = user_dir(steam_dir) {
        scan_folder(&u.join("760").join("remote").join(appid.to_string()), appid.into(), &mut out);
    }
    out.extend(scan_downloads().into_iter().filter(|s| s.appid == u64::from(appid)));
    out.sort_by(|a, b| b.time.cmp(&a.time));
    out
}

fn scan_folder(app: &Path, appid: u64, out: &mut Vec<LocalShot>) {
    let dir = app.join("screenshots");
    if let Ok(files) = std::fs::read_dir(&dir) {
        for f in files.flatten() {
            let path = f.path();
            let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
            if !["jpg", "jpeg", "png"].contains(&ext.as_str()) {
                continue;
            }
            let thumb = path.file_name().map(|n| dir.join("thumbnails").join(n)).filter(|t| t.exists());
            let time = f
                .metadata()
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_secs())
                .unwrap_or(0);
            out.push(LocalShot { appid, path, thumb, time, game: None });
        }
    }
}

/// Thumbnails of downloaded screenshots (in the Vaporust data folder, not in "Pictures").
fn thumbs_dir() -> Option<PathBuf> {
    let base = if crate::portable::enabled() { crate::portable::data_dir() } else { crate::portable::normal_dir() };
    base.map(|d| d.join("shot_thumbs"))
}

/// Screenshots downloaded from the cloud to Pictures\Vaporust\<game>\<appid>_<id>.jpg.
pub fn scan_downloads() -> Vec<LocalShot> {
    let mut out = Vec::new();
    let Ok(games) = std::fs::read_dir(download_dir("")) else { return out };
    for g in games.flatten() {
        let game = g.file_name().to_string_lossy().to_string();
        let Ok(files) = std::fs::read_dir(g.path()) else { continue };
        for f in files.flatten() {
            let path = f.path();
            let Some(stem) = path.file_stem().and_then(|s| s.to_str()).map(str::to_string) else { continue };
            if !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("jpg") || e.eq_ignore_ascii_case("png")) {
                continue;
            }
            let (appid, id) = match stem.split_once('_') {
                Some((a, i)) => (a.parse().unwrap_or(0), i.to_string()),
                None => (0, stem.clone()),
            };
            let thumb = thumbs_dir().map(|d| d.join(format!("{id}.jpg"))).filter(|t| t.exists());
            let time = f
                .metadata()
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_secs())
                .unwrap_or(0);
            out.push(LocalShot { appid, path, thumb, time, game: Some(game.clone()) });
        }
    }
    out
}

pub(crate) fn file_uri(p: &Path) -> String {
    format!("file://{}", p.display())
}

/// Folder for downloaded screenshots: Pictures\Vaporust\<game>.
fn download_dir(game: &str) -> PathBuf {
    let dir = crate::util::pictures().join("Vaporust");
    if game.is_empty() { dir } else { dir.join(crate::util::safe_filename(game)) }
}

/// Show a file in Explorer (selected).
fn show_in_folder(p: &Path) {
    // Explorer understands only /select,"path" - with quotes around the path, not the whole argument,
    // so we build the string ourselves (otherwise a path with spaces opens "Documents").
    let mut cmd = crate::http::command(crate::util::system_exe("explorer.exe"));
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.raw_arg(format!("/select,\"{}\"", p.display().to_string().replace('/', "\\")));
    }
    let _ = cmd.spawn();
}

impl LauncherApp {
    /// Open "Screenshots" (filtered by game, if given).
    pub(crate) fn open_shots(&mut self, filter: Option<u32>) {
        self.close_extras(crate::View::Screenshots);
        let w = self.shots_win.get_or_insert_with(|| ShotsWin::new(filter));
        w.filter = filter;
        self.view = crate::View::Screenshots;
    }

    /// Game name by appid: the library, then the name cache.
    pub(crate) fn game_name(&self, appid: u64, net: &NetState) -> String {
        let id = appid as u32;
        if appid <= u32::MAX as u64 {
            if let Some(g) = self.games.iter().find(|g| g.appid == id) {
                return g.name.clone();
            }
            if let Some(g) = net.owned.iter().find(|g| g.app_id == id) {
                return g.name.clone();
            }
            if let Some(n) = net.app_names.get(&id) {
                return n.clone();
            }
            if let Some(f) = net.family.iter().find(|f| f.app_id == id) {
                return f.name.clone();
            }
        }
        trf!("Игра {appid}", "Game {appid}")
    }
}

/// One picture of the page: a file on this PC or one in the Steam cloud.
struct Item<'a> {
    app: u64,
    name: String,
    time: u64,
    thumb: String,
    full: String,
    from: From<'a>,
}

enum From<'a> {
    Pc(&'a LocalShot),
    Cloud(&'a CloudScreenshot),
}

impl Item<'_> {
    fn key(&self) -> String {
        match self.from {
            From::Pc(s) => s.path.display().to_string(),
            From::Cloud(s) => s.id.to_string(),
        }
    }

    fn del(&self) -> Del {
        match self.from {
            From::Pc(s) => Del::Pc(s.path.clone(), s.thumb.clone()),
            From::Cloud(s) => Del::Cloud(s.id, s.appid),
        }
    }
}

fn who_sees(v: u32) -> &'static str {
    match v {
        0 => tr!("Видят все", "Visibility: Public"),
        1 => tr!("Видят друзья", "Visibility: Friends-only"),
        2 => tr!("Вижу только я", "Visibility: Private"),
        _ => tr!("По ссылке", "Visibility: Unlisted"),
    }
}

fn link(id: u64) -> String {
    format!("https://steamcommunity.com/sharedfiles/filedetails/?id={id}")
}

/// What the viewer shows about a picture.
fn pic(i: &Item, me: u64) -> crate::viewer::Pic {
    use crate::viewer::{Act, Pic};
    let day = crate::fmt_time(i.time);
    let one = |f: theme::Icon, name: &'static str, a: Act| (f, name, a);
    let del = one(theme::icon_trash, tr!("Удалить", "Delete"), Act::Delete(vec![i.del()]));
    match i.from {
        From::Pc(s) => {
            let size = std::fs::metadata(&s.path).map(|m| trf!("{:.1} МБ", "{:.1} MB", m.len() as f64 / 1048576.0)).unwrap_or_default();
            Pic {
                url: i.full.clone(),
                game: i.name.clone(),
                line: trf!("Снято: {day}  ·  {size}", "Taken: {day}  ·  {size}"),
                side: tr!("Только на этом ПК", "On this PC only").into(),
                acts: vec![del, one(theme::icon_folder, tr!("Показать в папке", "Show on disk"), Act::Folder(s.path.clone()))],
                ..Default::default()
            }
        }
        From::Cloud(s) => Pic {
            url: i.full.clone(),
            caption: s.caption.clone(),
            game: i.name.clone(),
            line: trf!("Снято: {day}", "Taken: {day}"),
            side: who_sees(s.visibility).into(),
            acts: vec![
                del,
                one(theme::icon_note, tr!("Подпись", "Caption"), Act::Caption(s.id, s.appid, s.caption.clone())),
                one(theme::icon_download, tr!("Скачать", "Download"), Act::Download(Box::new(s.clone()))),
                one(theme::icon_chat, tr!("Комментарии", "Comments"), Act::Comments(me, s.id, s.caption.clone(), s.preview_url.clone())),
                one(theme::icon_share, tr!("Скопировать ссылку", "Copy link"), Act::Copy(link(s.id))),
            ],
        },
    }
}

impl LauncherApp {
    pub(crate) fn shots_contents(&mut self, ui: &mut egui::Ui, net: &NetState) {
        let Some(mut w) = self.shots_win.take() else { return };
        if SHOTS_RESCAN.swap(false, std::sync::atomic::Ordering::Relaxed) || w.rescan.swap(false, std::sync::atomic::Ordering::Relaxed) {
            w.local = None;
        }
        if w.local.is_none() {
            // Steam screenshot folder + those downloaded by Vaporust from the cloud; newest first.
            let dir = self.steam.as_ref().map(|s| s.dir.clone());
            let scan = w.scan.get_or_insert_with(|| {
                crate::util::Later::new(ui.ctx(), move || {
                    let mut v = dir.map(|d| scan_local(&d)).unwrap_or_default();
                    v.extend(scan_downloads());
                    v
                })
            });
            if let Some(v) = scan.get().cloned() {
                w.local = Some(v);
                w.scan = None;
            }
        }
        let app = w.filter.unwrap_or(0);
        if net.account.is_some() && w.cloud_asked != Some(app) {
            w.cloud_asked = Some(app);
            let _ = self.tx.send(Cmd::CloudShots { appid: app, page: 1 });
        }
        let (total, cloud): (u32, &[CloudScreenshot]) = match &net.cloud_shots {
            Some(Ok((a, t, v))) if *a == app => (*t, v),
            _ => (0, &[]),
        };
        let waiting = w.local.is_none() || (net.account.is_some() && net.cloud_shots.as_ref().is_none_or(|r| r.as_ref().is_ok_and(|r| r.0 != app)));
        // Games of both kinds go into the filter (remembered while the page is open).
        for s in cloud {
            w.games.entry(s.appid).or_insert_with(|| if s.app_name.is_empty() { self.game_name(s.appid as u64, net) } else { s.app_name.clone() });
        }
        for s in w.local.iter().flatten().filter(|s| s.appid != 0 && s.appid <= u32::MAX as u64) {
            w.games.entry(s.appid as u32).or_insert_with(|| s.game.clone().unwrap_or_else(|| self.game_name(s.appid, net)));
        }
        let local = w.local.take();
        let mut items: Vec<Item> = Vec::new();
        if w.source != 2 {
            items.extend(local.iter().flatten().filter(|s| app == 0 || s.appid == app as u64).map(|s| Item {
                app: s.appid,
                name: s.game.clone().unwrap_or_else(|| self.game_name(s.appid, net)),
                time: s.time,
                thumb: file_uri(s.thumb.as_ref().unwrap_or(&s.path)),
                full: file_uri(&s.path),
                from: From::Pc(s),
            }));
        }
        if w.source != 1 {
            items.extend(cloud.iter().map(|s| Item {
                app: s.appid as u64,
                name: w.games.get(&s.appid).cloned().unwrap_or_default(),
                time: s.time as u64,
                thumb: if s.preview_url.is_empty() { s.file_url.clone() } else { s.preview_url.clone() },
                full: s.file_url.clone(),
                from: From::Cloud(s),
            }));
        }
        items.sort_by_key(|i| std::cmp::Reverse(i.time));
        if w.oldest {
            items.reverse();
        }

        self.shots_bar(ui, &mut w, &items);
        let status = w.status.locked().clone();
        if !status.is_empty() {
            ui.label(egui::RichText::new(status).size(12.5).color(theme::WEAK));
        }
        if let Some(Err(e)) = &net.cloud_shots {
            ui.label(egui::RichText::new(trf!("Облако Steam не ответило: {e}", "The Steam cloud did not answer: {e}")).size(12.5).color(theme::WARN));
        }
        ui.add_space(6.0);
        let me = net.my_id.unwrap_or(0);
        if items.is_empty() && waiting {
            crate::spin::spinner(ui);
        } else if items.is_empty() {
            theme::empty(
                ui,
                theme::icon_picture,
                tr!("Скриншотов пока нет", "No screenshots yet"),
                tr!("Нажмите F12 в игре, запущенной через Steam: снимок появится здесь.", "Press F12 in a game launched through Steam: the picture appears here."),
            );
        } else {
            let open = |ctx: &egui::Context, n: usize| crate::viewer::open_pics(ctx, items.iter().map(|i| pic(i, me)).collect(), n);
            egui::ScrollArea::vertical().id_salt(("shots", app, w.source, w.rows)).auto_shrink([false, false]).show_viewport(ui, |ui, view| {
                if w.rows {
                    rows(ui, view, &items, &mut w, me, &open);
                } else {
                    grid(ui, view, &items, &mut w, me, &open);
                }
                // The next page comes when the end is close.
                let more = (cloud.len() as u32) < total && w.source != 1;
                if more {
                    let r = ui.max_rect();
                    if !net.cloud_shots_busy && view.bottom() + 900.0 > ui.min_rect().height() {
                        let page = net.cloud_shots_page.max(1) + 1;
                        if w.page_asked != (app, page) {
                            w.page_asked = (app, page);
                            let _ = self.tx.send(Cmd::CloudShots { appid: app, page });
                        }
                    }
                    let _ = r;
                }
            });
        }
        drop(items);
        w.local = local;
        self.shots_win = Some(w);
    }

    /// The bar above the pictures: the look, the game and the order, where from; share, delete, select.
    fn shots_bar(&mut self, ui: &mut egui::Ui, w: &mut ShotsWin, items: &[Item]) {
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(tr!("Скриншоты", "Screenshots")).font(theme::semibold(20.0)).color(theme::LINK));
            ui.add_space(10.0);
            if theme::icon_button(ui, theme::icon_grid, !w.rows).on_hover_text(tr!("Плитка", "Grid")).clicked() {
                w.rows = false;
            }
            if theme::icon_button(ui, icon_rows, w.rows).on_hover_text(tr!("Список", "List")).clicked() {
                w.rows = true;
            }
            ui.add_space(6.0);
            let game = w.filter.map_or(tr!("Все игры", "All Games").to_string(), |f| w.games.get(&f).cloned().unwrap_or_else(|| trf!("Игра {f}", "Game {f}")));
            let order = if w.oldest { tr!("сначала старые", "Oldest") } else { tr!("сначала новые", "Most Recent") };
            let title = theme::fit_line(ui, &format!("{game} - {order}"), egui::FontId::proportional(13.5), theme::TEXT, (ui.available_width() - 330.0).clamp(120.0, 300.0));
            let (r, resp) = ui.allocate_exact_size(egui::vec2(title.size().x + 34.0, 28.0), egui::Sense::click());
            ui.painter().rect_filled(r, 2.0, if resp.hovered() { theme::BUTTON() } else { theme::CARD() });
            ui.painter().galley(egui::pos2(r.left() + 10.0, r.center().y - title.size().y / 2.0), title, theme::TEXT);
            theme::icon_caret(ui.painter(), egui::Rect::from_center_size(egui::pos2(r.right() - 13.0, r.center().y + 1.0), egui::vec2(9.0, 9.0)), theme::TEXT);
            let id = ui.make_persistent_id("shots_games");
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                ui.memory_mut(|m| m.toggle_popup(id));
                w.find.clear();
            }
            egui::popup::popup_below_widget(ui, id, &ui.interact(r, id.with("at"), egui::Sense::hover()), egui::PopupCloseBehavior::CloseOnClickOutside, |ui| {
                theme::menu_style(ui);
                ui.set_width(260.0);
                theme::search_field(ui, &mut w.find, tr!("Поиск игры", "Search by game name"), 250.0);
                if theme::menu_check(ui, !w.oldest, tr!("Сначала новые", "Most recent")) {
                    w.oldest = false;
                }
                if theme::menu_check(ui, w.oldest, tr!("Сначала старые", "Oldest")) {
                    w.oldest = true;
                }
                theme::menu_sep(ui);
                let q = w.find.trim().to_lowercase();
                let mut games: Vec<(&u32, &String)> = w.games.iter().filter(|g| g.1.to_lowercase().contains(&q)).collect();
                games.sort_by_key(|g| g.1.to_lowercase());
                let mut to = None;
                egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                    if q.is_empty() && theme::menu_check(ui, w.filter.is_none(), tr!("Все игры", "All Games")) {
                        to = Some(None);
                    }
                    for (g, n) in games {
                        if theme::menu_check(ui, w.filter == Some(*g), n) {
                            to = Some(Some(*g));
                        }
                    }
                });
                if let Some(t) = to {
                    w.filter = t;
                    w.picked.clear();
                    ui.memory_mut(|m| m.close_popup());
                }
            });
            egui::Frame::none().fill(theme::CARD()).rounding(2.0).inner_margin(egui::Margin::symmetric(10.0, 3.0)).show(ui, |ui| {
                let all = [(0u8, tr!("Все", "All Media")), (1, tr!("На этом ПК", "On this PC")), (2, tr!("В облаке Steam", "In the Steam cloud"))];
                if crate::pagekit::link_menu(ui, &mut w.source, &all) {
                    w.picked.clear();
                }
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if w.picking {
                    if ui.button(tr!("Отмена", "Cancel")).clicked() {
                        w.picking = false;
                        w.picked.clear();
                    }
                    let all = w.picked.len() == items.len();
                    if ui.button(if all { tr!("Снять выбор", "Deselect All") } else { tr!("Выбрать все", "Select All") }).clicked() {
                        w.picked = if all { Default::default() } else { items.iter().map(Item::key).collect() };
                    }
                } else {
                    let folder = items.iter().find_map(|i| match i.from {
                        From::Pc(s) => Some(s.path.clone()),
                        _ => None,
                    });
                    if ui.add_enabled(!items.is_empty(), egui::Button::new(tr!("Выбрать...", "Select..."))).clicked() {
                        w.picking = true;
                    }
                    if theme::bare_icon(ui, theme::icon_folder, 17.0, folder.is_some(), false).on_hover_text(tr!("Папка скриншотов", "Screenshots folder")).clicked() {
                        if let Some(p) = folder {
                            show_in_folder(&p);
                        }
                    }
                }
                let chosen: Vec<&Item> = items.iter().filter(|i| w.picked.contains(&i.key())).collect();
                if theme::bare_icon(ui, theme::icon_trash, 17.0, !chosen.is_empty(), false).on_hover_text(tr!("Удалить выбранные", "Delete")).clicked() {
                    crate::viewer::act(Act::Delete(chosen.iter().map(|i| i.del()).collect()));
                }
                let links: Vec<String> = chosen.iter().filter_map(|i| match i.from {
                    From::Cloud(s) => Some(link(s.id)),
                    _ => None,
                }).collect();
                if theme::bare_icon(ui, theme::icon_share, 17.0, !links.is_empty(), false).on_hover_text(tr!("Скопировать ссылки на загруженные в Steam", "Copy links to the uploaded ones")).clicked() {
                    crate::viewer::act(Act::Copy(links.join("\n")));
                }
                if !w.picked.is_empty() {
                    ui.label(egui::RichText::new(trf!("выбрано: {}", "{} selected", w.picked.len())).size(12.5).color(theme::WEAK));
                }
            });
        });
        ui.add_space(4.0);
    }

    /// Buttons of the viewer and of the screenshots page.
    pub(crate) fn viewer_acts(&mut self, ctx: &egui::Context) {
        for a in crate::viewer::take_acts() {
            match a {
                Act::Comments(owner, id, title, preview) => self.open_shot_comments(owner, id, title, preview),
                Act::Copy(t) => {
                    ctx.copy_text(t);
                    crate::popup::push(crate::popup::Kind::Info, tr!("Скриншоты", "Screenshots"), tr!("Ссылка скопирована.", "The link is copied."));
                }
                Act::Delete(list) => *SHOT_DELETE.locked() = list,
                Act::Folder(p) => show_in_folder(&p),
                Act::Download(s) => {
                    let (status, rescan) = self.shots_win.as_ref().map(|w| (w.status.clone(), w.rescan.clone())).unwrap_or_default();
                    download(*s, status, rescan, ctx.clone());
                }
                Act::Caption(id, app, text) => {
                    if crate::exp::on() {
                        *SHOT_CAPTION.locked() = Some((id, app, text));
                    } else {
                        crate::exp::ask(tr!("Изменить подпись", "Edit the caption"));
                    }
                }
            }
        }
    }

    /// The question before deleting: files go to the Recycle Bin, those in the cloud are gone for good.
    pub(crate) fn shot_delete_dialog(&mut self, ctx: &egui::Context) {
        let list = SHOT_DELETE.locked().clone();
        if list.is_empty() {
            return;
        }
        let pc = list.iter().filter(|d| matches!(d, Del::Pc(..))).count();
        let cloud = list.len() - pc;
        let mut close = theme::esc(ctx);
        theme::win(tr!("Удалить скриншоты?", "Delete screenshots?"), 440.0).show(ctx, |ui| {
            if pc > 0 {
                ui.label(trf!("С этого ПК в Корзину: {pc}.", "From this PC to the Recycle Bin: {pc}."));
            }
            if cloud > 0 {
                ui.label(trf!("Из облака Steam и из профиля навсегда, вместе с оценками и комментариями: {cloud}.", "From the Steam cloud and the profile for good, with votes and comments: {cloud}."));
            }
            theme::dialog_buttons(ui, |ui| {
                let go = if cloud > 0 { crate::exp::button(ui, tr!("Удалить", "Delete")) } else { theme::accent_button(ui, tr!("Удалить", "Delete")) };
                if go.clicked() {
                    let mut files: Vec<&Path> = Vec::new();
                    for d in &list {
                        match d {
                            Del::Pc(p, t) => {
                                files.push(p);
                                files.extend(t.as_deref());
                            }
                            Del::Cloud(id, appid) => {
                                let _ = self.tx.send(Cmd::DeleteShot { id: *id, appid: *appid });
                            }
                        }
                    }
                    if !files.is_empty() {
                        if let Err(e) = crate::storage::to_recycle_bin(&files) {
                            crate::popup::push(crate::popup::Kind::Info, tr!("Скриншоты", "Screenshots"), e);
                        }
                        self.shots_rescan();
                    }
                    if let Some(w) = self.shots_win.as_mut() {
                        w.picked.clear();
                        w.picking = false;
                    }
                    close = true;
                }
                if ui.button(tr!("Отмена", "Cancel")).clicked() {
                    close = true;
                }
            });
        });
        if close {
            SHOT_DELETE.locked().clear();
        }
    }
}

/// The menu of a picture, as in Steam: view, share, delete.
fn menu(ui: &mut egui::Ui, i: &Item, me: u64, view: &mut bool) {
    theme::menu_style(ui);
    if theme::menu_item(ui, tr!("Просмотр", "View")) {
        *view = true;
    }
    theme::menu_sep(ui);
    // The same actions as in the viewer.
    for (_, name, a) in pic(i, me).acts.iter().rev() {
        if theme::menu_item(ui, *name) {
            crate::viewer::act(a.clone());
        }
    }
}

/// The little cloud with a check in the corner of an uploaded picture.
fn cloud_mark(p: &egui::Painter, at: egui::Pos2) {
    let c = egui::Color32::from_rgb(230, 235, 240);
    p.circle_filled(at + egui::vec2(-5.0, 1.5), 4.0, c);
    p.circle_filled(at + egui::vec2(0.5, -1.5), 5.5, c);
    p.circle_filled(at + egui::vec2(6.0, 1.5), 4.0, c);
    p.rect_filled(egui::Rect::from_min_max(at + egui::vec2(-5.0, 0.0), at + egui::vec2(6.0, 5.5)), 0.0, c);
    p.add(egui::Shape::line(vec![at + egui::vec2(-2.5, 1.0), at + egui::vec2(-0.3, 3.2), at + egui::vec2(4.0, -1.6)], egui::Stroke::new(1.5_f32, egui::Color32::from_rgb(20, 30, 42))));
}

/// The box of a picture that can be chosen.
pub(crate) fn check_box(p: &egui::Painter, at: egui::Pos2, on: bool) {
    let r = egui::Rect::from_min_size(at, egui::vec2(18.0, 18.0));
    p.rect(r, 2.0, if on { theme::ACCENT() } else { egui::Color32::from_black_alpha(150) }, egui::Stroke::new(1.0_f32, egui::Color32::WHITE));
    if on {
        theme::icon_check(p, r.shrink(4.0), egui::Color32::WHITE);
    }
}

/// The card under the mouse: the game, what it is, when.
fn hover_card(ui: &mut egui::Ui, i: &Item) {
    ui.set_max_width(260.0);
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(egui::vec2(62.0, 23.0), egui::Sense::hover());
        if i.app != 0 && i.app <= u32::MAX as u64 {
            theme::game_pic(ui, r, &format!("https://shared.fastly.steamstatic.com/store_item_assets/steam/apps/{}/capsule_184x69.jpg", i.app), "");
        }
        ui.label(egui::RichText::new(&i.name).font(theme::semibold(13.5)).color(egui::Color32::WHITE));
    });
    if let From::Cloud(s) = i.from {
        if !s.caption.is_empty() {
            ui.label(egui::RichText::new(&s.caption).italics());
        }
        let votes = if s.votes_up + s.comments > 0 { trf!("оценок {}, комментариев {}", "{} votes, {} comments", s.votes_up, s.comments) } else { String::new() };
        ui.label(egui::RichText::new([who_sees(s.visibility), votes.as_str()].iter().filter(|t| !t.is_empty()).copied().collect::<Vec<_>>().join(" · ")).size(12.0).color(theme::WEAK));
    } else {
        ui.label(egui::RichText::new(tr!("На этом ПК", "On this PC")).size(12.0).color(theme::WEAK));
    }
    ui.label(egui::RichText::new(crate::fmt_time(i.time)).size(12.0).color(theme::WEAK));
}

/// A click: chooses while choosing, otherwise opens.
fn clicked(w: &mut ShotsWin, i: &Item) -> bool {
    if !w.picking {
        return true;
    }
    let k = i.key();
    if !w.picked.remove(&k) {
        w.picked.insert(k);
    }
    false
}

/// Pictures side by side over the whole width; only the visible rows are drawn.
fn grid(ui: &mut egui::Ui, view: egui::Rect, items: &[Item], w: &mut ShotsWin, me: u64, open: &dyn Fn(&egui::Context, usize)) {
    let gap = 6.0;
    let all = ui.available_width() - 8.0;
    let cols = ((all + gap) / (210.0 + gap)).floor().max(1.0) as usize;
    let tw = (all + gap) / cols as f32 - gap;
    let th = (tw * 0.5625).floor();
    let lines = items.len().div_ceil(cols);
    let top = ui.max_rect().min;
    ui.allocate_space(egui::vec2(all, lines as f32 * (th + gap)));
    let from = (view.top() / (th + gap)).floor().max(0.0) as usize;
    let to = ((view.bottom() / (th + gap)).ceil().max(0.0) as usize).min(lines);
    let mut raised = None;
    for n in from * cols..(to * cols).min(items.len()) {
        let i = &items[n];
        let r = egui::Rect::from_min_size(top + egui::vec2((n % cols) as f32 * (tw + gap), (n / cols) as f32 * (th + gap)), egui::vec2(tw, th));
        let resp = ui.interact(r, ui.id().with(("shot", n)), egui::Sense::click());
        let draw = |ui: &egui::Ui, r: egui::Rect| {
            ui.painter().rect_filled(r, 0.0, theme::CARD());
            crate::newsfeed::cover_image(ui, r, &i.thumb);
            if matches!(i.from, From::Cloud(_)) {
                cloud_mark(ui.painter(), r.right_bottom() - egui::vec2(16.0, 13.0));
            }
            if w.picking {
                check_box(ui.painter(), r.min + egui::vec2(7.0, 7.0), w.picked.contains(&i.key()));
            }
        };
        let up = ui.ctx().animate_bool_with_time(resp.id, resp.hovered(), if crate::imgload::animations() { 0.12 } else { 0.0 });
        draw(ui, r);
        if up > 0.0 {
            raised = Some((n, r.expand2(egui::vec2(tw, th) * 0.04 * up), up));
        }
        let mut view = false;
        resp.context_menu(|ui| menu(ui, i, me, &mut view));
        let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_ui(|ui| hover_card(ui, i));
        if view || (resp.clicked() && clicked(w, i)) {
            open(ui.ctx(), n);
        }
    }
    // The one under the mouse is drawn last: it grows over its neighbours.
    if let Some((n, r, up)) = raised {
        let i = &items[n];
        for k in 1..5 {
            ui.painter().rect_filled(r.expand(k as f32 * 3.0 * up), 4.0, egui::Color32::from_white_alpha((9.0 * up) as u8));
        }
        crate::newsfeed::cover_image(ui, r, &i.thumb);
        ui.painter().rect_stroke(r, 0.0, egui::Stroke::new(1.5_f32, egui::Color32::from_white_alpha((150.0 * up) as u8)));
        if matches!(i.from, From::Cloud(_)) {
            cloud_mark(ui.painter(), r.right_bottom() - egui::vec2(16.0, 13.0));
        }
        if w.picking {
            check_box(ui.painter(), r.min + egui::vec2(7.0, 7.0), w.picked.contains(&i.key()));
        }
    }
}

/// The list: a small picture, the game, where it is, when.
fn rows(ui: &mut egui::Ui, view: egui::Rect, items: &[Item], w: &mut ShotsWin, me: u64, open: &dyn Fn(&egui::Context, usize)) {
    let h = 52.0;
    let all = ui.available_width() - 8.0;
    let top = ui.max_rect().min;
    ui.allocate_space(egui::vec2(all, items.len() as f32 * h));
    let to = ((view.bottom() / h).ceil().max(0.0) as usize).min(items.len());
    for (n, i) in items.iter().enumerate().take(to).skip((view.top() / h).floor().max(0.0) as usize) {
        let r = egui::Rect::from_min_size(top + egui::vec2(0.0, n as f32 * h), egui::vec2(all, h - 2.0));
        let resp = ui.interact(r, ui.id().with(("shot_row", n)), egui::Sense::click());
        ui.painter().rect_filled(r, 2.0, if resp.hovered() || w.picked.contains(&i.key()) { theme::BUTTON() } else { theme::CARD() });
        let mut x = r.left() + 5.0;
        if w.picking {
            check_box(ui.painter(), egui::pos2(x + 4.0, r.center().y - 9.0), w.picked.contains(&i.key()));
            x += 32.0;
        }
        let p = egui::Rect::from_min_size(egui::pos2(x, r.top() + 4.0), egui::vec2(75.0, 42.0));
        crate::newsfeed::cover_image(ui, p, &i.thumb);
        let room = all - (p.right() - r.left()) - 24.0;
        let title = theme::fit_line(ui, &i.name, theme::semibold(13.5), egui::Color32::WHITE, room * 0.5);
        ui.painter().galley(egui::pos2(p.right() + 12.0, r.top() + 8.0), title, egui::Color32::WHITE);
        let (what, side) = match i.from {
            From::Pc(s) => (if s.game.is_some() { tr!("Скачан из облака", "Downloaded from the cloud") } else { tr!("Скриншот", "Screenshot") }, tr!("На этом ПК", "On this PC")),
            From::Cloud(s) => (if s.caption.is_empty() { tr!("Скриншот", "Screenshot") } else { s.caption.as_str() }, who_sees(s.visibility)),
        };
        let g = theme::fit_line(ui, what, egui::FontId::proportional(12.0), theme::WEAK, room * 0.5);
        ui.painter().galley(egui::pos2(p.right() + 12.0, r.top() + 27.0), g, theme::WEAK);
        let g = theme::fit_line(ui, side, egui::FontId::proportional(12.5), theme::TEXT2, room * 0.22);
        ui.painter().galley(egui::pos2(p.right() + 12.0 + room * 0.54, r.center().y - 8.0), g, theme::TEXT2);
        ui.painter().text(egui::pos2(r.right() - 12.0, r.center().y), egui::Align2::RIGHT_CENTER, crate::fmt_time(i.time), egui::FontId::proportional(12.5), theme::TEXT2);
        let mut view = false;
        resp.context_menu(|ui| menu(ui, i, me, &mut view));
        if view || (resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() && clicked(w, i)) {
            open(ui.ctx(), n);
        }
    }
}

fn icon_rows(p: &egui::Painter, r: egui::Rect, c: egui::Color32) {
    for k in 0..3 {
        let y = r.top() + r.height() * (0.2 + 0.3 * k as f32);
        p.rect_filled(egui::Rect::from_min_size(egui::pos2(r.left(), y - 1.0), egui::vec2(r.width() * 0.2, 2.5)), 0.0, c);
        p.rect_filled(egui::Rect::from_min_size(egui::pos2(r.left() + r.width() * 0.32, y - 1.0), egui::vec2(r.width() * 0.68, 2.5)), 0.0, c);
    }
}

/// Download a cloud screenshot to Pictures\Vaporust\<game>.
fn download(
    s: steam::steam_client::CloudScreenshot,
    status: Arc<Mutex<String>>,
    rescan: Arc<std::sync::atomic::AtomicBool>,
    ctx: egui::Context,
) {
    *status.locked() = tr!("Скачиваю...", "Downloading...").into();
    std::thread::spawn(move || {
        let dir = download_dir(if s.app_name.is_empty() { "Steam" } else { &s.app_name });
        // <appid>_<id>.jpg - so the "On this PC" tab knows the game.
        let file = dir.join(format!("{}_{}.jpg", s.appid, s.id));
        // A thumbnail for the grid - into the Vaporust data folder.
        if let Some(td) = thumbs_dir() {
            if let Ok((bytes, _)) = crate::http::get(&s.preview_url, 8 << 20, &|| true) {
                if std::fs::create_dir_all(&td).is_ok() {
                    let _ = std::fs::write(td.join(format!("{}.jpg", s.id)), &bytes);
                }
            }
        }
        let msg = match crate::http::get(&s.file_url, 100 << 20, &|| true) {
            Ok((bytes, _)) => match std::fs::create_dir_all(&dir).and_then(|_| std::fs::write(&file, &bytes)) {
                Ok(()) => {
                    show_in_folder(&file);
                    trf!("Сохранено: {}", "Saved: {}", file.display())
                }
                Err(e) => trf!("Не удалось сохранить: {e}", "Could not save: {e}"),
            },
            Err(e) => trf!("Не удалось скачать: {e}", "Could not download: {e}"),
        };
        *status.locked() = msg;
        rescan.store(true, std::sync::atomic::Ordering::Relaxed);
        ctx.request_repaint();
    });
}

#[cfg(test)]
mod tests {
    #[test]
    fn scan_local_layout() {
        let root = std::env::temp_dir().join(format!("vaporust_shots_{}", std::process::id()));
        let user = root.join("userdata").join("12345");
        std::fs::create_dir_all(user.join("config")).unwrap();
        std::fs::write(user.join("config").join("localconfig.vdf"), "\"UserLocalConfigStore\"\n{\n}\n").unwrap();
        let dir = user.join("760").join("remote").join("70").join("screenshots");
        std::fs::create_dir_all(dir.join("thumbnails")).unwrap();
        std::fs::write(dir.join("20240101_1.jpg"), b"x").unwrap();
        std::fs::write(dir.join("thumbnails").join("20240101_1.jpg"), b"x").unwrap();
        std::fs::write(dir.join("notes.txt"), b"x").unwrap();
        let v = super::scan_local(&root);
        let _ = std::fs::remove_dir_all(&root);
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].appid, 70);
        assert!(v[0].thumb.is_some());
    }
}

#[cfg(test)]
mod friend_live {
    /// Live test (read only): how many screenshots several friends show. Prints numbers only.
    #[test]
    #[ignore]
    fn friend_shots_live() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let mut c = steam::steam_client::SteamClient::new();
            c.restore_session().await.unwrap();
            let friends = crate::net::livetests::live::friends(&c).await;
            let mut any = false;
            for f in friends.iter().take(8) {
                match c.user_screenshots(f.steam_id, 0, 1, 50).await {
                    Ok((total, v)) => {
                        any |= !v.is_empty();
                        println!("friend: total {total}, on the page {}, with an image {}", v.len(), v.iter().filter(|s| !s.preview_url.is_empty()).count());
                    }
                    Err(e) => println!("friend: error {e:#}"),
                }
            }
            assert!(any, "no friend has visible screenshots");
        });
    }
}

/// Screenshots about to be deleted, waiting for the answer.
static SHOT_DELETE: Mutex<Vec<Del>> = Mutex::new(Vec::new());

/// One to delete: a file with its thumbnail, or one in the Steam cloud (file, game).
#[derive(Clone, Debug)]
pub enum Del {
    Pc(PathBuf, Option<PathBuf>),
    Cloud(u64, u32),
}

/// "Edit the caption" being typed: (file id, game, text).
static SHOT_CAPTION: std::sync::Mutex<Option<(u64, u32, String)>> = std::sync::Mutex::new(None);
/// Another account: questions about the previous one's screenshots are closed.
pub fn forget_dialogs() {
    SHOT_DELETE.locked().clear();
    *SHOT_CAPTION.locked() = None;
}

/// The local screenshots changed (deleted): read the folders again.
static SHOTS_RESCAN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

impl LauncherApp {
    pub(crate) fn shots_rescan(&mut self) {
        SHOTS_RESCAN.store(true, std::sync::atomic::Ordering::Relaxed);
    }

    /// The caption editor of an uploaded screenshot.
    pub(crate) fn shot_caption_dialog(&mut self, ctx: &egui::Context) {
        let mut guard = SHOT_CAPTION.locked();
        let Some((id, appid, text)) = guard.as_mut() else { return };
        let mut close = crate::theme::esc(ctx);
        crate::theme::win(tr!("Подпись скриншота", "Screenshot caption"), 440.0)
            .show(ctx, |ui| {
                ui.label(tr!("Подпись видна в вашем профиле и в облаке Steam.", "The caption is shown on your profile and in the Steam cloud."));
                ui.add(egui::TextEdit::singleline(text).desired_width(f32::INFINITY).margin(egui::vec2(8.0, 6.0)).char_limit(140));
                crate::theme::dialog_buttons(ui, |ui| {
                    if crate::theme::accent_button(ui, tr!("Сохранить", "Save")).clicked() {
                        let _ = self.tx.send(Cmd::ShotCaption { id: *id, appid: *appid, caption: text.trim().to_string() });
                        close = true;
                    }
                    if ui.button(tr!("Отмена", "Cancel")).clicked() {
                        close = true;
                    }
                });
            });
        if close {
            *guard = None;
        }
    }
}
