//! Steam screenshots: "On this PC" (Steam folder userdata\<account>\760\remote\<game>\screenshots)
//! and "In the Steam cloud" (uploaded screenshots - PublishedFile.GetUserFiles, filter 4).
//! A grid of thumbnails (Steam thumbnails for local ones), click - full size,
//! right click - show in folder / page in Steam / download to the computer.

use crate::net::{Cmd, NetState};
use crate::LauncherApp;
use eframe::egui;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

const TILE: egui::Vec2 = egui::vec2(220.0, 124.0);
const ROW_H: f32 = 24.0;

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
    /// 0 - on this PC, 1 - in the Steam cloud.
    pub tab: u8,
    /// Only this game (None - all).
    pub filter: Option<u32>,
    local: Option<Vec<LocalShot>>,
    /// Looking for screenshots on the disk (its own thread).
    scan: Option<crate::util::Later<Vec<LocalShot>>>,
    /// For which filter cloud ones were already requested: (whose, game) - so we do not ask every frame.
    cloud_asked: Option<(u64, u32)>,
    /// A friend's screenshots (SteamID64, name); None - own.
    pub user: Option<(u64, String)>,
    /// Download-to-computer progress.
    status: Arc<Mutex<String>>,
    /// The download finished - reread "On this PC".
    rescan: Arc<std::sync::atomic::AtomicBool>,
    /// Games seen in cloud screenshots (for the filter).
    cloud_games: std::collections::BTreeMap<u32, String>,
}

impl ShotsWin {
    pub fn new(filter: Option<u32>) -> Self {
        Self {
            tab: 0,
            filter,
            local: None,
            scan: None,
            cloud_asked: None,
            user: None,
            status: Default::default(),
            rescan: Default::default(),
            cloud_games: Default::default(),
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

/// Open a file with the default program (photo viewer).
fn open_file(p: &Path) {
    let _ = crate::http::command(crate::util::system_exe("explorer.exe")).arg(p).spawn();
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
        // A friend's screenshots were open - start over with own ones.
        if self.shots_win.as_ref().is_some_and(|w| w.user.is_some()) {
            self.shots_win = None;
        }
        let w = self.shots_win.get_or_insert_with(|| ShotsWin::new(filter));
        w.filter = filter;
        self.view = crate::View::Screenshots;
    }

    /// A friend's screenshots (those they show to you).
    pub(crate) fn open_friend_shots(&mut self, id: u64, name: String) {
        self.close_extras(crate::View::Screenshots);
        let mut w = ShotsWin::new(None);
        w.user = Some((id, name));
        w.tab = 1;
        self.shots_win = Some(w);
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

    pub(crate) fn shots_contents(&mut self, ui: &mut egui::Ui, net: &NetState) {
        let Some(mut w) = self.shots_win.take() else { return };
        if SHOTS_RESCAN.swap(false, std::sync::atomic::Ordering::Relaxed) {
            w.local = None;
        }
        if w.rescan.swap(false, std::sync::atomic::Ordering::Relaxed) {
            w.local = None;
        }
        if w.local.is_none() {
            // Steam screenshot folder + those downloaded by Vaporust from the cloud; newest first.
            let dir = self.steam.as_ref().map(|s| s.dir.clone());
            let scan = w.scan.get_or_insert_with(|| {
                crate::util::Later::new(ui.ctx(), move || {
                    let mut v = dir.map(|d| scan_local(&d)).unwrap_or_default();
                    v.extend(scan_downloads());
                    v.sort_by(|a, b| b.time.cmp(&a.time));
                    v
                })
            });
            if let Some(v) = scan.get().cloned() {
                w.local = Some(v);
                w.scan = None;
            }
        }
        // Games from cloud screenshots go into the filter (remembered while the section is open).
        if let Some(Ok((_, _, list))) = &net.cloud_shots {
            for s in list {
                let name = if s.app_name.is_empty() { self.game_name(s.appid as u64, net) } else { s.app_name.clone() };
                w.cloud_games.entry(s.appid).or_insert(name);
            }
        }
        let uid = w.user.as_ref().map_or(0, |u| u.0);
        if uid != 0 {
            w.tab = 1; // for a friend - only the cloud
        }
        if w.tab == 1 && net.account.is_some() && w.cloud_asked != Some((uid, w.filter.unwrap_or(0))) {
            w.cloud_asked = Some((uid, w.filter.unwrap_or(0)));
            let _ = self.tx.send(Cmd::CloudShots { user: uid, appid: w.filter.unwrap_or(0), page: 1 });
        }
        // None while the folders are being read (in a thread).
        let scanning = w.local.is_none();
        let local: Vec<LocalShot> = w
            .local
            .iter()
            .flatten()
            .filter(|s| w.filter.is_none_or(|f| s.appid == f as u64))
            .cloned()
            .collect();
        let cloud_all = match &net.cloud_shots {
            Some(Ok((a, total, v))) if *a == w.filter.unwrap_or(0) && net.cloud_shots_user == uid => Some((*total, v.clone())),
            _ => None,
        };

        let title = match &w.user {
            Some((_, name)) => trf!("Скриншоты: {name}", "Screenshots: {name}"),
            None => tr!("Скриншоты", "Screenshots").to_string(),
        };
        let mut again = false;
        crate::theme::page_head(ui, None, &title, |ui| {
            again = w.tab == 0 && crate::theme::text_link(ui, tr!("Обновить", "Refresh")).on_hover_text(tr!("Перечитать папку скриншотов", "Reread the screenshot folder")).clicked();
        });
        if again {
            w.local = None;
        }
        ui.horizontal_wrapped(|ui| {
            if w.user.is_some() {
                if let Some((total, _)) = &cloud_all {
                    ui.weak(trf!("Всего: {total}", "Total: {total}"));
                }
            } else {
                crate::theme::tab_value(ui, &mut w.tab, 0, trf!("На этом ПК ({})", "On this PC ({})", local.len()));
                let cloud_label = match &cloud_all {
                    Some((total, _)) => trf!("В облаке Steam ({total})", "In the Steam cloud ({total})"),
                    None => tr!("В облаке Steam", "In the Steam cloud").to_string(),
                };
                crate::theme::tab_value(ui, &mut w.tab, 1, cloud_label);
            }
            // Game filter: games that have screenshots on the PC, plus the current filter.
            let mut games: Vec<(u32, String)> = w
                .local
                .iter()
                .flatten()
                .filter(|s| s.appid <= u32::MAX as u64)
                .map(|s| s.appid as u32)
                .chain(w.filter)
                .chain(w.cloud_games.keys().copied())
                .collect::<std::collections::BTreeSet<_>>()
                .into_iter()
                .map(|a| (a, w.cloud_games.get(&a).cloned().unwrap_or_else(|| self.game_name(a as u64, net))))
                .collect();
            games.sort_by_key(|a| a.1.to_lowercase());
            let current = w
                .filter
                .map(|f| w.cloud_games.get(&f).cloned().unwrap_or_else(|| self.game_name(f as u64, net)))
                .unwrap_or_else(|| tr!("Все игры", "All games").into());
            egui::ComboBox::from_id_salt("shots_game").selected_text(trf!("Игра: {current}", "Game: {current}")).show_ui(ui, |ui| {
                ui.selectable_value(&mut w.filter, None, tr!("Все игры", "All games"));
                for (a, n) in &games {
                    ui.selectable_value(&mut w.filter, Some(*a), n);
                }
            });
        });
        let status = w.status.lock().unwrap().clone();
        if !status.is_empty() {
            ui.weak(status);
        }
        ui.add_space(6.0);

        if w.tab == 0 {
            if scanning {
                crate::spin::spinner(ui);
            } else if local.is_empty() {
                crate::theme::empty(
                    ui,
                    crate::theme::icon_picture,
                    tr!("На этом ПК скриншотов нет", "No screenshots on this PC"),
                    tr!("Нажмите F12 в игре, запущенной через Steam: снимок появится здесь. Загруженные раньше - на вкладке «В облаке Steam».", "Press F12 in a game launched through Steam: the picture appears here. Ones uploaded before are on the \"In the Steam cloud\" tab."),
                );
            } else {
                let all: Vec<(String, String)> = local.iter().map(|s| (file_uri(&s.path), format!("{} · {}", s.game.clone().unwrap_or_else(|| self.game_name(s.appid, net)), crate::fmt_day(s.time)))).collect();
                self.shots_grid(ui, local.len(), |app, ui, i, size| {
                    let s = &local[i];
                    let uri = file_uri(s.thumb.as_ref().unwrap_or(&s.path));
                    let resp = shot_tile(ui, size, &uri);
                    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tr!("Открыть в полном размере", "Open full size"));
                    if resp.clicked() {
                        crate::viewer::open(ui.ctx(), all.clone(), i);
                    }
                    resp.context_menu(|ui| {
                        crate::theme::menu_style(ui);
                        if ui.button(tr!("Открыть в просмотрщике Windows", "Open in the Windows viewer")).clicked() {
                            open_file(&s.path);
                            ui.close_menu();
                        }
                        if ui.button(tr!("Показать в папке", "Show in folder")).clicked() {
                            show_in_folder(&s.path);
                            ui.close_menu();
                        }
                        // As Steam's screenshot manager "Delete": here the file goes to the Recycle Bin.
                        if ui.button(tr!("Удалить в Корзину", "Delete to the Recycle Bin")).clicked() {
                            let mut paths: Vec<&std::path::Path> = vec![s.path.as_path()];
                            if let Some(t) = &s.thumb {
                                paths.push(t.as_path());
                            }
                            if let Err(e) = crate::storage::to_recycle_bin(&paths) {
                                crate::popup::push(crate::popup::Kind::Info, tr!("Скриншоты", "Screenshots"), e);
                            }
                            app.shots_rescan();
                            ui.close_menu();
                        }
                    });
                    let name = s.game.clone().unwrap_or_else(|| app.game_name(s.appid, net));
                    let from = if s.game.is_some() { tr!(" · скачан", " · downloaded") } else { "" };
                    ui.add(egui::Label::new(egui::RichText::new(format!("{name} · {}{from}", crate::fmt_day(s.time))).small()).truncate());
                });
            }
        } else {
            match (&net.cloud_shots, &cloud_all) {
                (_, Some((total, list))) => {
                    if list.is_empty() {
                        crate::theme::empty(
                            ui,
                            crate::theme::icon_picture,
                            tr!("Скриншотов нет", "No screenshots"),
                            if uid != 0 {
                                tr!("У друга нет скриншотов, которые он показывает вам.", "The friend has no screenshots shown to you.")
                            } else {
                                tr!("В облаке Steam нет загруженных скриншотов. Загрузить можно в самом Steam (менеджер скриншотов).", "The Steam cloud has no uploaded screenshots. You can upload them in Steam itself (the screenshot manager).")
                            },
                        );
                    } else {
                        let list = list.clone();
                        let status = w.status.clone();
                        let rescan = w.rescan.clone();
                        let all: Vec<(String, String)> = list.iter().map(|s| (s.file_url.clone(), if s.caption.is_empty() { s.app_name.clone() } else { format!("{} · {}", s.caption, s.app_name) })).collect();
                        self.shots_grid(ui, list.len(), |app, ui, i, size| {
                            let s = &list[i];
                            let resp = shot_tile(ui, size, if s.preview_url.is_empty() { &s.file_url } else { &s.preview_url });
                            let resp = resp
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                .on_hover_text(if s.caption.is_empty() { tr!("Открыть в полном размере", "Open full size").to_string() } else { s.caption.clone() });
                            if resp.clicked() {
                                crate::viewer::open(ui.ctx(), all.clone(), i);
                            }
                            resp.context_menu(|ui| {
                                crate::theme::menu_style(ui);
                                if ui.button(tr!("Скачать на компьютер", "Download to the computer")).clicked() {
                                    download(s.clone(), status.clone(), rescan.clone(), ui.ctx().clone());
                                    ui.close_menu();
                                }
                                if ui.button(tr!("Комментарии и оценка", "Comments and rating")).clicked() {
                                    let owner = if uid != 0 { uid } else { net.my_id.unwrap_or(0) };
                                    app.open_shot_comments(owner, s.id, s.caption.clone(), s.preview_url.clone());
                                    ui.close_menu();
                                }
                                // Own uploaded screenshot: change its caption (shown on the profile; experimental).
                                if uid == 0 && crate::exp::button(ui, tr!("Изменить подпись...", "Edit the caption...")).clicked() {
                                    *SHOT_CAPTION.lock().unwrap() = Some((s.id, s.appid, s.caption.clone()));
                                    ui.close_menu();
                                }
                                // Own uploaded screenshot: delete it from Steam (asked first; experimental).
                                if uid == 0 && crate::exp::button(ui, tr!("Удалить из Steam...", "Delete from Steam...")).clicked() {
                                    *SHOT_DELETE.lock().unwrap() = Some((s.id, s.appid, s.caption.clone()));
                                    ui.close_menu();
                                }
                            });
                            let name = if s.app_name.is_empty() { app.game_name(s.appid as u64, net) } else { s.app_name.clone() };
                            let vis = match s.visibility {
                                1 => tr!(" · для друзей", " · friends"),
                                2 => tr!(" · только я", " · only me"),
                                3 => tr!(" · скрыт", " · hidden"),
                                _ => "",
                            };
                            let social = match (s.votes_up, s.comments) {
                                (0, 0) => String::new(),
                                (v, 0) => trf!(" · оценок {v}", " · {v} votes"),
                                (0, c) => trf!(" · комм. {c}", " · {c} comm."),
                                (v, c) => trf!(" · оценок {v}, комм. {c}", " · {v} votes, {c} comm."),
                            };
                            ui.add(
                                egui::Label::new(egui::RichText::new(format!("{name} · {}{vis}{social}", crate::fmt_day(s.time as u64))).small())
                                    .truncate(),
                            );
                        });
                        if (list.len() as u32) < *total {
                            ui.horizontal(|ui| {
                                if ui.add_enabled(!net.cloud_shots_busy, egui::Button::new(tr!("Показать еще", "Show more"))).clicked() {
                                    let page = net.cloud_shots_page.max(1) + 1;
                                    let _ = self.tx.send(Cmd::CloudShots { user: uid, appid: w.filter.unwrap_or(0), page });
                                }
                            });
                        }
                    }
                }
                (Some(Err(e)), _) => {
                    ui.colored_label(crate::theme::ERROR, trf!("Не удалось получить список: {e}", "Could not get the list: {e}"));
                }
                _ if net.account.is_none() => {
                    ui.weak(tr!("Нужен вход в аккаунт.", "An account login is needed."));
                }
                _ => {
                    crate::spin::spinner(ui);
                }
            }
        }
        self.shots_win = Some(w);
    }

    /// Grid: as many pictures in a row as fit, stretched to the whole width; only visible ones are drawn.
    fn shots_grid(&mut self, ui: &mut egui::Ui, n: usize, mut tile: impl FnMut(&mut LauncherApp, &mut egui::Ui, usize, egui::Vec2)) {
        let gap = 10.0;
        let all = ui.available_width() - 12.0;
        let cols = ((all + gap) / (TILE.x + gap)).floor().max(1.0) as usize;
        let w = (all + gap) / cols as f32 - gap;
        let size = egui::vec2(w, w * TILE.y / TILE.x);
        egui::ScrollArea::vertical().auto_shrink([false, false]).show_rows(ui, size.y + ROW_H, n.div_ceil(cols), |ui, range| {
            for r in range {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    for i in (r * cols)..((r + 1) * cols).min(n) {
                        ui.allocate_ui(egui::vec2(w, size.y + ROW_H), |ui| {
                            ui.vertical(|ui| {
                                ui.set_width(w);
                                ui.spacing_mut().item_spacing.y = 3.0;
                                tile(self, ui, i, size);
                            });
                        });
                    }
                });
            }
        });
    }
}

/// A screenshot in the grid: fills its plate, a light edge on hover.
fn shot_tile(ui: &mut egui::Ui, size: egui::Vec2, url: &str) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(size, egui::Sense::click());
    ui.painter().rect_filled(r, 0.0, crate::theme::CARD());
    crate::newsfeed::cover_image(ui, r, url);
    if resp.hovered() {
        ui.painter().rect_stroke(r, 0.0, egui::Stroke::new(2.0_f32, crate::theme::LIGHT_BLUE));
    }
    resp
}

/// Download a cloud screenshot to Pictures\Vaporust\<game>.
fn download(
    s: steam::steam_client::CloudScreenshot,
    status: Arc<Mutex<String>>,
    rescan: Arc<std::sync::atomic::AtomicBool>,
    ctx: egui::Context,
) {
    *status.lock().unwrap() = tr!("Скачиваю...", "Downloading...").into();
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
        *status.lock().unwrap() = msg;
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

/// "Delete from Steam" waiting for confirmation: (file id, game, caption).
static SHOT_DELETE: std::sync::Mutex<Option<(u64, u32, String)>> = std::sync::Mutex::new(None);
/// "Edit the caption" being typed: (file id, game, text).
static SHOT_CAPTION: std::sync::Mutex<Option<(u64, u32, String)>> = std::sync::Mutex::new(None);
/// Another account: questions about the previous one's screenshots are closed.
pub fn forget_dialogs() {
    *SHOT_DELETE.lock().unwrap() = None;
    *SHOT_CAPTION.lock().unwrap() = None;
}

/// The local screenshots changed (deleted): read the folders again.
static SHOTS_RESCAN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

impl LauncherApp {
    pub(crate) fn shots_rescan(&mut self) {
        SHOTS_RESCAN.store(true, std::sync::atomic::Ordering::Relaxed);
    }

    /// The caption editor of an uploaded screenshot.
    pub(crate) fn shot_caption_dialog(&mut self, ctx: &egui::Context) {
        let mut guard = SHOT_CAPTION.lock().unwrap();
        let Some((id, appid, text)) = guard.as_mut() else { return };
        let mut close = crate::theme::esc(ctx);
        crate::theme::win(tr!("Подпись скриншота", "Screenshot caption"), 440.0)
            .show(ctx, |ui| {
                ui.label(tr!("Подпись видна в вашем профиле и в облаке Steam.", "The caption is shown on your profile and in the Steam cloud."));
                ui.add(egui::TextEdit::singleline(text).desired_width(360.0).char_limit(140));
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

    /// The confirmation for deleting an uploaded screenshot from Steam (it cannot be undone).
    pub(crate) fn shot_delete_dialog(&mut self, ctx: &egui::Context) {
        let Some((id, appid, caption)) = SHOT_DELETE.lock().unwrap().clone() else { return };
        let mut close = crate::theme::esc(ctx);
        crate::theme::win(tr!("Удалить скриншот из Steam?", "Delete the screenshot from Steam?"), 440.0)
            .show(ctx, |ui| {
                if !caption.is_empty() {
                    ui.label(egui::RichText::new(&caption).italics());
                }
                ui.label(tr!(
                    "Скриншот пропадет из облака Steam и из вашего профиля вместе с оценками и комментариями. Отменить это нельзя. Файл на этом ПК (если есть) останется.",
                    "The screenshot disappears from the Steam cloud and your profile with its votes and comments. This cannot be undone. The file on this PC (if any) stays."
                ));
                crate::theme::dialog_buttons(ui, |ui| {
                    if crate::theme::accent_button(ui, tr!("Удалить", "Delete")).clicked() {
                        let _ = self.tx.send(Cmd::DeleteShot { id, appid });
                        close = true;
                    }
                    if ui.button(tr!("Отмена", "Cancel")).clicked() {
                        close = true;
                    }
                });
            });
        if close {
            *SHOT_DELETE.lock().unwrap() = None;
        }
    }
}
