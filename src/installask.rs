//! Installing a game as in Steam: the "Install" window (shortcuts, the drives with their free space), adding
//! a drive or a folder for games, and the licence agreement of the game.

use crate::util::Locked as _;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

use eframe::egui::{self, Color32};

use crate::gamemisc::{DESKTOP_LINK, MENU_LINK};
use crate::net::{Cmd, NetState};
use crate::{launchopts, local, popup, theme, uninstall, LauncherApp};

#[derive(Default)]
pub struct InstallUi {
    /// Shortcuts to make when the game is installed (DESKTOP_LINK, MENU_LINK).
    links: u8,
    add: Option<AddDrive>,
    eula: Option<EulaAsk>,
    /// The last look at what waits for Steam to close.
    checked: Option<Instant>,
}

/// "Add drive": the drives without a library and the one picked (their number - "another folder").
struct AddDrive {
    drives: crate::util::Later<Vec<local::Drive>>,
    pick: usize,
}

struct EulaAsk {
    appid: u32,
    name: String,
    /// Agreements accepted before: the id and its version.
    known: BTreeMap<String, u64>,
    /// The language to read it in; None - the language of the program.
    lang: Option<String>,
}

/// The text of an agreement, as the store gives it.
#[derive(Clone, Debug)]
pub struct EulaText {
    pub title: String,
    pub lines: Vec<String>,
    /// The language of this text and all there are ("russian").
    pub lang: String,
    pub langs: Vec<String>,
}

/// The address of an agreement; only pages of the store are read.
pub fn eula_address(url: &str, lang: &str) -> Option<String> {
    let mut u = url::Url::parse(url).ok()?;
    if u.host_str() != Some("store.steampowered.com") || u.set_scheme("https").is_err() {
        return None;
    }
    u.query_pairs_mut().append_pair("eulaLang", lang).append_pair("json", "1");
    Some(u.to_string())
}

pub fn parse_eula(json: &str) -> Option<EulaText> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    let content = v.get("content")?.as_str().filter(|c| !c.trim().is_empty())?;
    let lines = content
        .split(['\n', '\r'])
        .flat_map(crate::store::description_blocks)
        .map(|b| match b {
            crate::store::Block::Bullet(t) => format!("• {t}"),
            crate::store::Block::Heading(t) | crate::store::Block::Para(t) => t,
            crate::store::Block::Image(_) => String::new(),
        })
        .filter(|l| !l.is_empty())
        .collect();
    let word = |k: &str| v.get(k).and_then(|s| s.as_str()).unwrap_or_default().to_string();
    let langs = v.get("rgLanguages").and_then(|l| l.as_array()).map(|l| l.iter().filter_map(|s| s.as_str().map(String::from)).collect()).unwrap_or_default();
    Some(EulaText { title: word("title"), lines, lang: word("eulaLang"), langs })
}

/// A library as Steam names it: "System (C:)"; its folder when the drive has several.
pub fn library_name(lib: &Path, all: &[PathBuf]) -> String {
    let root = local::drive_root(lib);
    if root.is_some() && all.iter().filter(|l| local::drive_root(l) == root).count() > 1 {
        return lib.display().to_string();
    }
    local::drive_name(lib)
}

/// One drive of the list: the sign, its name, the star of the usual one, the free space.
fn drive_row(ui: &mut egui::Ui, name: &str, star: bool, on: bool, state: Result<String, String>) -> egui::Response {
    let ok = state.is_ok();
    let (r, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 38.0), if ok { egui::Sense::click() } else { egui::Sense::hover() });
    let resp = if ok { resp.on_hover_cursor(egui::CursorIcon::PointingHand) } else { resp };
    let t = if ok { ui.ctx().animate_bool_with_time(resp.id, resp.hovered(), 0.1) } else { 0.0 };
    let p = ui.painter_at(r);
    p.rect_filled(r, 2.0, if on && ok { theme::ACCENT() } else { theme::lerp_color(theme::BUTTON(), theme::BUTTON_HOVER(), t) });
    let color = if ok { Color32::WHITE } else { theme::WEAK };
    let sign = egui::Rect::from_center_size(egui::pos2(r.left() + 22.0, r.center().y), egui::vec2(15.0, 15.0));
    theme::icon_disk(&p, sign, if ok { color } else { theme::WARN });
    let (right, tint) = match &state {
        Ok(t) => (t, color),
        Err(t) => (t, theme::WARN),
    };
    let right = p.layout_no_wrap(right.to_uppercase(), theme::semibold(12.0), tint);
    let x = r.right() - 14.0 - right.size().x;
    p.galley(egui::pos2(x, r.center().y - right.size().y / 2.0), right, tint);
    let mut end = x - 12.0;
    if star {
        end -= 16.0;
        theme::icon_star(&p, egui::Rect::from_center_size(egui::pos2(end + 8.0, r.center().y), egui::vec2(14.0, 14.0)), color);
        end -= 8.0;
    }
    let text = crate::richtext::fix(ui, name);
    let galley = theme::fit_line(ui, &text, egui::FontId::proportional(14.5), color, (end - sign.right() - 12.0).max(20.0));
    p.galley(egui::pos2(sign.right() + 12.0, r.center().y - galley.size().y / 2.0), galley, color);
    resp
}

/// A thin line across the dialog.
fn line(ui: &mut egui::Ui) {
    let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 1.0), egui::Sense::hover());
    ui.painter().rect_filled(r, 0.0, theme::BUTTON());
}

impl LauncherApp {
    /// The screenshot tour: the agreement or "Add drive" of the open window. Nothing is installed.
    pub(crate) fn tour_install(&mut self, eula: bool, ctx: &egui::Context) {
        self.install_ui.add = None;
        if !eula {
            self.open_add_drive(ctx);
        } else if let Some((appid, name)) = self.install_ask.clone() {
            self.install_ui.eula = Some(EulaAsk { appid, name, known: BTreeMap::new(), lang: None });
        }
    }

    pub(crate) fn ask_install(&mut self, appid: u32, name: String) {
        self.install_ask = Some((appid, name));
        self.install_ui.links = 0;
    }

    /// One of the windows of an installation is open: the keys belong to it.
    pub(crate) fn install_asked(&self) -> bool {
        self.install_ask.is_some() || self.install_ui.eula.is_some()
    }

    /// The window that is open now: the agreement, "Add drive" or "Install".
    pub(crate) fn install_windows(&mut self, ctx: &egui::Context, net: &NetState) {
        if self.install_ui.eula.is_some() {
            self.eula_dialog(ctx, net);
        } else if self.install_ui.add.is_some() {
            self.add_drive_dialog(ctx);
        } else {
            self.install_ask_dialog(ctx, net);
        }
    }

    fn install_ask_dialog(&mut self, ctx: &egui::Context, net: &NetState) {
        let Some((appid, name)) = self.install_ask.clone() else { return };
        let mut close = theme::esc(ctx); // Esc - cancel
        let mut go = false;
        // The library: the one chosen in the window, otherwise the usual one.
        let mut lib = self.lib_pick.clone().filter(|(a, _)| *a == appid).map(|(_, l)| l).or_else(|| self.library_for(appid));
        let size = net.install_sizes.get(&appid).copied();
        let asked = net.account.is_some() && !crate::custom::is_custom(appid);
        // Languages, size and agreements: asked once per game.
        if asked && !net.install_langs.contains_key(&appid) && self.lang_asked.insert(appid) {
            let _ = self.tx.send(Cmd::InstallPreview(appid));
        }
        theme::win(tr!("Установка", "Install"), 470.0).show(ctx, |ui| {
            line(ui);
            ui.add_space(2.0);
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(egui::vec2(88.0, 41.0), egui::Sense::hover());
                theme::game_pic(ui, r, &format!("https://shared.fastly.steamstatic.com/store_item_assets/steam/apps/{appid}/header.jpg"), "");
                ui.add_space(4.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    match size {
                        Some(s) => {
                            ui.label(egui::RichText::new(crate::net::fmt_bytes(s).to_uppercase()).font(theme::semibold(12.5)).color(theme::TEXT2));
                        }
                        None if asked && !matches!(net.install_langs.get(&appid), Some(Err(_))) => {
                            crate::spin::spinner(ui);
                        }
                        None => {}
                    }
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        ui.add(egui::Label::new(egui::RichText::new(crate::richtext::fix(ui, &name)).size(15.5).color(theme::TEXT)).truncate());
                    });
                });
            });
            ui.add_space(2.0);
            line(ui);
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                for (bit, text) in [(DESKTOP_LINK, tr!("Создать ярлык на рабочем столе", "Create desktop shortcut")), (MENU_LINK, tr!("Создать ярлык в меню «Пуск»", "Create start menu shortcut"))] {
                    let mut on = self.install_ui.links & bit != 0;
                    if ui.checkbox(&mut on, text).changed() {
                        self.install_ui.links ^= bit;
                    }
                }
            });
            // The game language: Steam asks it later, in the properties; here at once.
            if asked {
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.label(tr!("Язык игры", "Game language"));
                    match net.install_langs.get(&appid) {
                        None => {
                            crate::spin::spinner(ui);
                        }
                        Some(Err(_)) => {
                            ui.weak(tr!("как решит Steam", "as Steam picks"));
                        }
                        Some(Ok((langs, default))) => {
                            // The choice lives in the window until "Install": Cancel and Esc forget it.
                            let mut pick = self.lang_pick.clone().filter(|(a, _)| *a == appid).map(|(_, l)| l).unwrap_or_else(|| default.clone());
                            egui::ComboBox::from_id_salt(("install_lang", appid)).selected_text(uninstall::steam_language_name(&pick)).height(300.0).show_ui(ui, |ui| {
                                for l in langs {
                                    ui.selectable_value(&mut pick, l.clone(), uninstall::steam_language_name(l));
                                }
                            });
                            self.lang_pick = Some((appid, pick));
                        }
                    }
                });
            }
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                theme::caps_title(ui, tr!("Установить в:", "Install to:"), None);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if theme::icon_button(ui, theme::icon_gear, false).on_hover_text(tr!("Управление хранилищем", "Manage storage")).clicked() {
                        close = true;
                        self.open_settings(crate::settingsui::Sect::Storage);
                    }
                });
            });
            let mut fits = true;
            let usual = self.libraries.get(self.lib_idx).cloned();
            egui::ScrollArea::vertical().max_height(210.0).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 4.0;
                for l in self.libraries.clone() {
                    let on = lib.as_ref() == Some(&l);
                    let state = match local::free_space(&l) {
                        Some(f) if size.is_none_or(|need| need <= f) => Ok(trf!("свободно {}", "{} free", crate::net::fmt_bytes(f))),
                        Some(f) => Err(trf!("мало места: {}", "not enough space: {}", crate::net::fmt_bytes(f))),
                        None if l.is_dir() => Ok(String::new()),
                        None => Err(tr!("диск не подключен", "drive not connected").into()),
                    };
                    if on {
                        fits = state.is_ok();
                    }
                    if drive_row(ui, &library_name(&l, &self.libraries), usual.as_ref() == Some(&l), on, state).on_hover_text(l.display().to_string()).clicked() {
                        self.lib_pick = Some((appid, l.clone()));
                        lib = Some(l);
                    }
                }
            });
            if self.libraries.is_empty() {
                ui.weak(tr!("папки библиотек Steam не найдены", "Steam library folders not found"));
                fits = false;
            }
            ui.add_space(2.0);
            if self.steam.is_some() && theme::text_link(ui, tr!("Добавить диск или папку...", "Add a drive or folder...")).clicked() {
                self.open_add_drive(ctx);
            }
            let writable = lib.as_ref().is_none_or(|l| local::can_write_library_cached(l));
            if let Some(l) = lib.as_ref().filter(|_| fits && !writable) {
                ui.colored_label(theme::WARN, local::read_only_library(l));
            } else if !fits && !self.libraries.is_empty() {
                ui.colored_label(theme::WARN, tr!("На выбранном диске не хватает места или он не подключен. Выберите другой.", "The chosen drive has not enough space or is not connected. Choose another one."));
            }
            if net.install.as_ref().is_some_and(|i| i.active()) {
                ui.weak(tr!("Сейчас качается другая игра - эта встанет в очередь.", "Another game is downloading now - this one will be queued."));
            }
            theme::dialog_buttons(ui, |ui| {
                if ui.add_enabled(writable && fits, theme::main_button(tr!("Установить", "Install"))).clicked() {
                    go = true;
                }
                if ui.button(tr!("Отмена", "Cancel")).clicked() {
                    close = true;
                }
            });
        });
        if go || close {
            self.answer_install(go, net);
        }
    }

    /// "Install" or "Cancel" in the open window (also from Big Picture).
    pub(crate) fn answer_install(&mut self, yes: bool, net: &NetState) {
        if self.install_ui.eula.is_some() {
            self.answer_eula(yes, net);
            return;
        }
        let Some((appid, name)) = self.install_ask.take() else { return };
        let lang = self.lang_pick.take().filter(|(a, _)| *a == appid);
        let to = self.lib_pick.take().filter(|(a, _)| *a == appid);
        if !yes {
            return;
        }
        if let Some((_, to)) = to {
            self.settings.install_to.insert(appid, to.to_string_lossy().into_owned());
        }
        if let Some((_, lang)) = lang {
            self.settings.install_lang.insert(appid, lang);
        }
        match self.install_ui.links {
            0 => self.settings.install_links.remove(&appid),
            links => self.settings.install_links.insert(appid, links),
        };
        if net.account.is_none() || crate::custom::is_custom(appid) {
            self.enqueue(appid, name, net);
            return;
        }
        // The agreements come with the languages; the window shows itself only when one is not accepted yet.
        let mut known: BTreeMap<String, u64> = self
            .steam
            .as_ref()
            .and_then(|s| launchopts::find_localconfig(&s.dir))
            .map(|p| launchopts::accepted_eulas(&p, appid))
            .unwrap_or_default();
        known.extend(self.settings.eulas_accepted.iter().filter(|e| (e.0, e.1) == (launchopts::account(), appid)).map(|e| (e.2.clone(), e.3)));
        self.install_ui.eula = Some(EulaAsk { appid, name, known, lang: None });
        self.eula_tick(net);
    }

    /// The agreement to show now. None - the window is closed: the game went to the downloads, or its
    /// agreements are not known yet.
    fn eula_tick(&mut self, net: &NetState) -> Option<steam::steam_client::Eula> {
        let ask = self.install_ui.eula.as_ref()?;
        // Not known (no connection): the download asks Steam for the game anyway and tells about it.
        let list = match net.install_eulas.get(&ask.appid) {
            Some(Ok(list)) => list.as_slice(),
            None if net.account.is_some() => return None,
            _ => &[],
        };
        if let Some(e) = list.iter().find(|e| ask.known.get(&e.id).is_none_or(|v| *v < e.version)) {
            return Some(e.clone());
        }
        let ask = self.install_ui.eula.take()?;
        self.enqueue(ask.appid, ask.name, net);
        None
    }

    fn answer_eula(&mut self, yes: bool, net: &NetState) {
        let now = self.eula_tick(net);
        let Some(ask) = self.install_ui.eula.as_mut() else { return };
        match now {
            // Big Picture answers with a button of the gamepad: only what has been shown can be accepted.
            Some(e) if yes && !net.eula_texts.iter().any(|((u, _), t)| *u == e.url && t.is_ok()) => {}
            Some(e) if yes => {
                ask.known.insert(e.id.clone(), e.version);
                ask.lang = None;
                let appid = ask.appid;
                let me = launchopts::account();
                self.settings.eulas_accepted.retain(|a| (a.0, &a.2) != (me, &e.id));
                self.settings.eulas_accepted.push((me, appid, e.id, e.version));
                self.eula_tick(net);
            }
            _ if yes => {}
            _ => {
                self.settings.install_links.remove(&ask.appid);
                self.settings.install_to.remove(&ask.appid);
                self.settings.install_lang.remove(&ask.appid);
                self.install_ui.eula = None;
            }
        }
    }

    fn eula_dialog(&mut self, ctx: &egui::Context, net: &NetState) {
        let now = self.eula_tick(net);
        let Some((name, lang)) = self.install_ui.eula.as_ref().map(|a| (a.name.clone(), a.lang.clone())) else { return };
        let mut answer = theme::esc(ctx).then_some(false);
        let mut ready = false;
        theme::win(tr!("Лицензионное соглашение", "License agreement"), 640.0).show(ctx, |ui| {
            let Some(e) = now else {
                ui.horizontal(|ui| {
                    crate::spin::spinner(ui);
                    ui.weak(tr!("Узнаю у Steam...", "Asking Steam..."));
                });
                theme::dialog_buttons(ui, |ui| {
                    if ui.button(tr!("Отмена", "Cancel")).clicked() {
                        answer = Some(false);
                    }
                });
                return;
            };
            ui.add(egui::Label::new(egui::RichText::new(trf!("Чтобы установить «{}», нужно принять соглашение.", "To install \"{}\", you have to accept the agreement.", crate::richtext::fix(ui, &name))).color(theme::TEXT2)).wrap());
            let lang = lang.unwrap_or_else(|| crate::lang::steam().to_string());
            let key = (e.url.clone(), lang.clone());
            let height = (ui.ctx().screen_rect().height() - 260.0).clamp(140.0, 420.0);
            match net.eula_texts.get(&key) {
                None => {
                    if net.store.locked().first_ask(format!("eula {} {lang}", e.url)) {
                        let _ = self.tx.send(Cmd::EulaText { url: e.url.clone(), lang: lang.to_string() });
                    }
                    ui.add_space(height / 2.0);
                    ui.vertical_centered(crate::spin::spinner);
                    ui.add_space(height / 2.0);
                }
                Some(Err(_)) => {
                    ui.add_space(8.0);
                    ui.colored_label(theme::WARN, tr!("Не удалось загрузить соглашение.", "Could not load the agreement."));
                    ui.horizontal(|ui| {
                        if ui.button(tr!("Повторить", "Try again")).clicked() {
                            let _ = self.tx.send(Cmd::EulaText { url: e.url.clone(), lang: lang.to_string() });
                        }
                        if e.url.starts_with("http") && ui.button(tr!("Открыть в браузере", "Open in the browser")).clicked() {
                            crate::util::open_url(ui.ctx(), &e.url);
                        }
                    });
                }
                Some(Ok(t)) => {
                    ready = true;
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if t.langs.len() > 1 {
                                egui::ComboBox::from_id_salt("eula_lang").selected_text(uninstall::steam_language_name(&t.lang)).show_ui(ui, |ui| {
                                    for l in &t.langs {
                                        if ui.selectable_label(t.lang == *l, uninstall::steam_language_name(l)).clicked() {
                                            if let Some(a) = self.install_ui.eula.as_mut() {
                                                a.lang = Some(l.clone());
                                            }
                                        }
                                    }
                                });
                            }
                            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                                let title = if t.title.is_empty() { &e.name } else { &t.title };
                                ui.add(egui::Label::new(egui::RichText::new(crate::richtext::fix(ui, title)).font(theme::semibold(14.0)).color(theme::TEXT)).truncate());
                            });
                        });
                    });
                    ui.add_space(4.0);
                    egui::Frame::none().fill(theme::BG()).inner_margin(10.0).show(ui, |ui| {
                        egui::ScrollArea::vertical().id_salt(&key).max_height(height).min_scrolled_height(height).auto_shrink([false, true]).show(ui, |ui| {
                            for l in &t.lines {
                                ui.add(egui::Label::new(egui::RichText::new(crate::richtext::fix(ui, l)).size(13.0).color(theme::TEXT2)).wrap());
                            }
                        });
                    });
                }
            }
            theme::dialog_buttons(ui, |ui| {
                if ui.add_enabled(ready, theme::main_button(tr!("Принять", "Accept"))).clicked() {
                    answer = Some(true);
                }
                if ui.button(tr!("Отмена", "Cancel")).clicked() {
                    answer = Some(false);
                }
            });
        });
        if let Some(yes) = answer {
            self.answer_eula(yes, net);
        }
    }

    /// "Add drive": the drives without games, or any folder.
    pub(crate) fn open_add_drive(&mut self, ctx: &egui::Context) {
        let libs = self.libraries.clone();
        self.install_ui.add = Some(AddDrive { drives: crate::util::Later::new(ctx, move || local::drives_without(&libs)), pick: 0 });
    }

    fn add_drive_dialog(&mut self, ctx: &egui::Context) {
        let mut close = theme::esc(ctx);
        let mut chosen: Option<Option<PathBuf>> = None;
        theme::win(tr!("Новая папка для игр", "New folder for games"), 470.0).show(ctx, |ui| {
            let Some(add) = self.install_ui.add.as_mut() else { return };
            let Some(drives) = add.drives.get() else {
                crate::spin::spinner(ui);
                return;
            };
            let about = if drives.is_empty() {
                tr!("На каждом диске этого ПК уже есть место для игр Steam. Можно выбрать отдельную папку или создать новую в окне выбора.", "Every drive of this PC already has a place for Steam games. You can choose a separate folder, or make a new one in the window that opens.")
            } else {
                tr!("На выбранном диске появится папка SteamLibrary, и туда можно будет ставить игры.", "A SteamLibrary folder appears on the chosen drive, and games can be installed there.")
            };
            ui.add(egui::Label::new(egui::RichText::new(about).color(theme::TEXT2)).wrap());
            ui.add_space(8.0);
            ui.spacing_mut().item_spacing.y = 4.0;
            for (i, d) in drives.iter().enumerate() {
                let state = Ok(trf!("свободно {} из {}", "{} free of {}", crate::net::fmt_bytes(d.free), crate::net::fmt_bytes(d.total)));
                if drive_row(ui, &local::drive_name(&d.root), false, add.pick == i, state).clicked() {
                    add.pick = i;
                }
            }
            if !drives.is_empty() && drive_row(ui, tr!("Выбрать другую папку...", "Choose another folder..."), false, add.pick >= drives.len(), Ok(String::new())).clicked() {
                add.pick = drives.len();
            }
            let picked = drives.get(add.pick).map(|d| d.root.clone());
            theme::dialog_buttons(ui, |ui| {
                let text = if picked.is_some() { tr!("Добавить", "Add") } else { tr!("Выбрать папку...", "Choose folder...") };
                if ui.add(theme::main_button(text)).clicked() {
                    chosen = Some(picked);
                }
                if ui.button(tr!("Отмена", "Cancel")).clicked() {
                    close = true;
                }
            });
        });
        if let Some(dir) = chosen {
            // The Windows window has its own "New folder" button.
            let dir = dir.or_else(|| rfd::FileDialog::new().set_title(tr!("Папка для игр Steam", "Folder for Steam games")).pick_folder());
            let Some(dir) = dir else { return };
            match self.add_library(&dir) {
                Ok(lib) => {
                    // For the game being installed; from the settings - for all new games.
                    if let Some((appid, _)) = self.install_ask {
                        self.lib_pick = Some((appid, lib));
                    } else {
                        self.lib_idx = self.libraries.iter().position(|l| *l == lib).unwrap_or(self.lib_idx);
                    }
                    close = true;
                }
                Err(e) => popup::push(popup::Kind::Info, tr!("Папка для игр", "Folder for games"), e),
            }
        }
        if close {
            self.install_ui.add = None;
        }
    }

    /// Make a library of a folder. Steam rewrites its list of libraries when it exits, so with Steam open
    /// the folder is made now and written into the list once Steam has closed.
    fn add_library(&mut self, picked: &Path) -> Result<PathBuf, String> {
        let steam = self.steam.clone().ok_or_else(|| tr!("Steam не найден", "Steam not found").to_string())?;
        let dir = local::library_folder(picked);
        local::make_library(&steam.dir, &dir)?;
        if local::steam_running() {
            self.settings.pending_libraries.push(dir.to_string_lossy().into_owned());
        } else {
            local::list_library(&steam.dir, &dir)?;
        }
        self.rescan();
        let want = local::pretty_path(&dir).to_lowercase();
        self.libraries.iter().find(|l| local::pretty_path(l).to_lowercase() == want).cloned().ok_or_else(|| tr!("папка не появилась в списке библиотек", "the folder did not appear in the library list").into())
    }

    /// What Steam must be closed for: new library folders in its list and the accepted agreements (without
    /// them the hidden Steam would stop at its own agreement window). `now` - before Steam is started.
    pub(crate) fn steam_closed_tick(&mut self, now: bool) {
        if self.settings.pending_libraries.is_empty() && self.settings.eulas_accepted.is_empty() {
            return;
        }
        if !now && self.install_ui.checked.is_some_and(|t| t.elapsed().as_secs() < 5) {
            return;
        }
        self.install_ui.checked = Some(Instant::now());
        let Some(steam) = self.steam.clone().filter(|_| !local::steam_running()) else { return };
        if !self.settings.pending_libraries.is_empty() {
            // A drive that is not connected now stays for the next time.
            let (ready, away): (Vec<String>, Vec<String>) = std::mem::take(&mut self.settings.pending_libraries).into_iter().partition(|d| Path::new(d).is_dir());
            self.settings.pending_libraries = away;
            for dir in &ready {
                if let Err(e) = local::list_library(&steam.dir, Path::new(dir)) {
                    crate::errlog::write(tr!("папка библиотеки", "library folder"), &format!("{dir}: {e}"));
                }
            }
            if !ready.is_empty() {
                self.rescan();
            }
        }
        let Some(config) = launchopts::find_localconfig(&steam.dir) else { return };
        let (mine, others): (Vec<_>, Vec<_>) = std::mem::take(&mut self.settings.eulas_accepted).into_iter().partition(|e| e.0 == launchopts::account());
        self.settings.eulas_accepted = others;
        for (_, appid, id, version) in mine {
            if let Err(e) = launchopts::write_key(&config, &launchopts::app_path(&appid.to_string()), &id, &version.to_string()) {
                crate::errlog::write(tr!("соглашение", "agreement"), &format!("{appid}: {e}"));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn agreement_text() {
        let t = parse_eula(r#"{"title":"T","content":"I accept.\r\r\n\r\r\nTerms - [url]https:\/\/a.example\/tos[\/url]\r\n[*]One","eulaLang":"english","rgLanguages":["english","russian"]}"#).unwrap();
        assert_eq!(t.lines.len(), 3, "{:?}", t.lines);
        assert!(t.lines[1].contains("a.example"));
        assert_eq!((t.lang.as_str(), t.langs.len()), ("english", 2));
        assert!(parse_eula(r#"{"title":"T","content":""}"#).is_none());
        assert!(parse_eula("<html>").is_none());
    }

    #[test]
    fn agreement_address() {
        assert_eq!(eula_address("http://store.steampowered.com//eula/1_eula_0", "russian").unwrap(), "https://store.steampowered.com//eula/1_eula_0?eulaLang=russian&json=1");
        assert!(eula_address("https://store.steampowered.com.evil.example/eula/1", "russian").is_none());
        assert!(eula_address("file:///c:/x", "russian").is_none());
    }
}
