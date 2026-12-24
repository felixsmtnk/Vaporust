//! "Game properties" window (as in Steam), a separate Windows window with tabs:
//! General (launch options, language), Versions and betas, Files, DLC, Cloud.
//!
//! Language and beta are written to the game file's UserConfig (appmanifest); the files for them
//! are downloaded by Steam itself on the next "Play" (the launcher shows progress). Steam files can be edited
//! only while Steam is closed - otherwise it overwrites them on exit.

use crate::util::Locked as _;
use crate::net::{self, Cmd, NetState};
use crate::{launchopts, local, LauncherApp};
use eframe::egui;
use std::sync::atomic::Ordering;

#[derive(PartialEq, Clone, Copy)]
enum Tab {
    General,
    Launch,
    Updates,
    Betas,
    Files,
    Dlc,
    Cloud,
    Workshop,
    Privacy,
    Look,
}

pub struct PropsWin {
    appid: u32,
    name: String,
    tab: Tab,
    // Launch options
    launch_text: String,
    launch_saved: String,
    lc_path: Option<std::path::PathBuf>,
    /// The Steam overlay in this game, as read from the file.
    overlay: Option<bool>,
    // Choice in the drop-down lists (None - as in the game file)
    lang_choice: Option<String>,
    beta_choice: Option<String>,
    /// The code of a closed beta being typed; whether it is being checked.
    beta_code: String,
    beta_asked: bool,
    move_idx: usize,
    confirm_uninstall: bool,
    /// Game folder size if appmanifest does not have it (an unfinished game).
    dir_size: Option<crate::util::Later<u64>>,
    /// Result of the last action: (went wrong, text).
    note: Option<(bool, String)>,
    /// Save backup or restore running in its own thread.
    job: Option<crate::util::Later<Result<String, String>>>,
    /// What the page needs from the disk, read once a second.
    disk: Option<(std::time::Instant, Disk)>,
    /// Which cloud files are on this PC.
    on_disk: Option<(std::time::Instant, Vec<bool>)>,
    // Workshop: subscriptions already requested.
    ws_loaded: bool,
    // Rollback: entered version numbers per depot.
    dg_inputs: std::collections::BTreeMap<u32, String>,
    // Protection check for launching without Steam (runs in a background thread).
    drm: Option<std::sync::Arc<std::sync::Mutex<Option<crate::direct::DrmReport>>>>,
    /// The launch options were asked for.
    choices_asked: bool,
    // Which save backup restore is being confirmed.
    restore_confirm: Option<std::path::PathBuf>,
}

#[derive(Clone)]
struct Disk {
    acf: local::AcfInfo,
    auto_update: u8,
    depots: std::collections::BTreeMap<u32, u64>,
    sizes: std::collections::HashMap<u32, u64>,
    relink: Vec<std::path::PathBuf>,
}

/// The result of an action for the bottom row; `touched` - the game files are read again.
fn said(touched: &mut bool, r: Result<String, String>) -> Option<(bool, String)> {
    *touched = true;
    Some(match r {
        Ok(t) => (false, t),
        Err(t) => (true, t),
    })
}

const RED: egui::Color32 = crate::theme::ERROR;
const YELLOW: egui::Color32 = crate::theme::WARN;
const GREEN: egui::Color32 = crate::theme::GOOD;

use crate::uninstall::steam_language_name as lang_name;

fn branch_name(key: &str) -> String {
    if key.is_empty() || key == "public" {
        tr!("Основная версия (public)", "Main version (public)").into()
    } else {
        key.to_string()
    }
}

/// Readable depot name: its own name, DLC, language, OS or "base files".
fn depot_desc(d: Option<&steam::steam_client::Depot>) -> String {
    let Some(d) = d else { return tr!("Файлы игры", "Game files").into() };
    if !d.name.is_empty() {
        return d.name.clone();
    }
    if d.dlc != 0 {
        return trf!("Дополнение (DLC {})", "DLC ({})", d.dlc);
    }
    if !d.language.is_empty() {
        return trf!("Язык: {}", "Language: {}", lang_name(&d.language));
    }
    match d.oslist.as_str() {
        o if o.contains("windows") => tr!("Файлы для Windows", "Windows files").into(),
        o if o.contains("linux") => tr!("Файлы для Linux", "Linux files").into(),
        o if o.contains("macos") => tr!("Файлы для macOS", "macOS files").into(),
        _ => tr!("Основные файлы игры", "Main game files").into(),
    }
}

fn fmt_date(unix: u64) -> String {
    use chrono::{Local, TimeZone};
    Local
        .timestamp_opt(unix as i64, 0)
        .single()
        .map(|t| t.format("%d.%m.%Y %H:%M").to_string())
        .unwrap_or_default()
}

impl PropsWin {
    /// Which page to show during the screenshot tour.
    pub(crate) fn tour_tab(&mut self, step: &str) {
        self.tab = match step {
            "props_betas" => Tab::Betas,
            "props_files" => Tab::Files,
            "props_launch" => Tab::Launch,
            "props_updates" => Tab::Updates,
            "props_dlc" => Tab::Dlc,
            "props_cloud" => Tab::Cloud,
            "props_workshop" => Tab::Workshop,
            "props_privacy" => Tab::Privacy,
            "props_look" => Tab::Look,
            _ => Tab::General,
        };
    }
}

impl LauncherApp {
    pub(crate) fn open_props(&mut self, appid: u32, name: String) {
        if crate::custom::is_custom(appid) {
            self.edit_custom(appid);
            return;
        }
        let lc_path = self.steam.as_ref().and_then(|s| launchopts::find_localconfig(&s.dir));
        let (launch, note) = match &lc_path {
            None => (String::new(), Some((true, tr!("Не найден файл настроек Steam (localconfig.vdf).", "Steam settings file (localconfig.vdf) not found.").to_string()))),
            Some(p) => match launchopts::read(p, appid) {
                Ok(v) => (v, None),
                Err(e) => (String::new(), Some((true, e))),
            },
        };
        self.props = Some(PropsWin {
            appid,
            name,
            tab: Tab::General,
            launch_saved: launch.clone(),
            launch_text: launch,
            lc_path,
            overlay: None,
            lang_choice: None,
            beta_choice: None,
            beta_code: String::new(),
            beta_asked: false,
            move_idx: 0,
            confirm_uninstall: false,
            dir_size: None,
            note,
            job: None,
            disk: None,
            on_disk: None,
            ws_loaded: false,
            dg_inputs: Default::default(),
            drm: None,
            choices_asked: false,
            restore_confirm: None,
        });
        let _ = self.tx.send(Cmd::LoadProps(appid));
    }

    /// Game properties - a separate window, as in Steam (the library stays as it was).
    pub(crate) fn props_window(&mut self, ctx: &egui::Context, net: &NetState) {
        let Some(name) = self.props.as_ref().map(|w| w.name.clone()) else { return };
        let builder = egui::ViewportBuilder::default()
            .with_title(trf!("{name} - Свойства", "{name} - Properties"))
            .with_inner_size([780.0, 560.0])
            .with_min_inner_size([600.0, 420.0])
            .with_icon(crate::icons::icon(crate::icons::Kind::Launcher))
            .with_decorations(crate::winframe::system());
        let mut close = false;
        ctx.show_viewport_immediate(egui::ViewportId::from_hash_of("vaporust_props"), builder, |ctx, _| {
            crate::winframe::title_bar_auto(ctx);
            egui::CentralPanel::default().frame(egui::Frame::none().fill(crate::theme::BG())).show(ctx, |ui| self.props_contents(ui, net));
            if ctx.input(|i| i.viewport().close_requested()) {
                close = true;
            }
        });
        if close {
            self.props = None;
        }
    }

    pub(crate) fn props_contents(&mut self, ui: &mut egui::Ui, net: &NetState) {
        let ctx = &ui.ctx().clone();
        let steam_running = self.steam_running();
        let busy = self.launching.load(Ordering::Relaxed) || self.closing.load(Ordering::Relaxed);
        let op_active = net.install.as_ref().is_some_and(|i| i.active());
        let Some(w) = self.props.as_mut() else { return };
        let appid = w.appid;
        let game = self.games.iter().find(|g| g.appid == w.appid).cloned();
        let data = net.props.get(&w.appid).cloned().unwrap_or_default();
        let mut close_steam = false;
        let mut cmds: Vec<Cmd> = Vec::new();
        let mut do_update = false;
        let mut do_uninstall = false;
        // Beta change: without Steam (like the "Update" button in the library).
        let mut do_update_smart = false;
        // Pin (true) or unpin (false) - done after drawing.
        let mut pin_action: Option<bool> = None;
        let pinned_real = self.settings.pinned.get(&appid).cloned();
        let logged_in = net.account.is_some();
        let my_id = net.my_id;
        let steam_dir = self.steam.as_ref().map(|s| s.dir.clone());
        let mut touched = false;
        if let Some(r) = w.job.as_ref().and_then(|j| j.get()).cloned() {
            w.note = said(&mut touched, r);
            w.job = None;
        }

        // As the Steam game properties: a dark column of sections on the left.
        egui::SidePanel::left("props_tabs")
            .resizable(false)
            .exact_width(180.0)
            .frame(egui::Frame::none().fill(crate::theme::TOP()).inner_margin(egui::Margin::symmetric(8.0, 10.0)))
            .show_inside(ui, |ui| {
                // The name of the game over the sections, as in Steam.
                ui.add(egui::Label::new(egui::RichText::new(&w.name).font(crate::theme::semibold(14.0)).color(crate::theme::ACCENT())).wrap().selectable(false));
                ui.add_space(8.0);
                ui.spacing_mut().item_spacing.y = 2.0;
                for (tab, label) in [
                    (Tab::General, tr!("Общие", "General")),
                    (Tab::Launch, tr!("Запуск", "Launch")),
                    (Tab::Updates, tr!("Обновления", "Updates")),
                    (Tab::Files, tr!("Установленные файлы", "Installed files")),
                    (Tab::Betas, tr!("Версии и беты", "Versions and betas")),
                    (Tab::Dlc, "DLC"),
                    (Tab::Cloud, tr!("Облако Steam", "Steam Cloud")),
                    (Tab::Workshop, tr!("Мастерская", "Workshop")),
                    (Tab::Privacy, tr!("Приватность", "Privacy")),
                    (Tab::Look, tr!("Оформление", "Customization")),
                ] {
                    if crate::theme::side_item(ui, w.tab == tab, label, None).clicked() {
                        w.tab = tab;
                    }
                }
            });

        // Bottom row: result of the last action (panels are declared before the central one).
        if let Some((bad, n)) = &w.note {
            egui::TopBottomPanel::bottom("props_note").show_inside(ui, |ui| {
                ui.colored_label(if *bad { RED } else { GREEN }, n);
            });
        }

        egui::CentralPanel::default().frame(egui::Frame::none().fill(crate::theme::BG()).inner_margin(egui::Margin { left: 20.0, right: 14.0, top: 12.0, bottom: 8.0 })).show_inside(ui, |ui| {
            let title = match w.tab {
                Tab::General => tr!("Общие", "General"),
                Tab::Launch => tr!("Запуск", "Launch"),
                Tab::Updates => tr!("Обновления", "Updates"),
                Tab::Betas => tr!("Версии и беты", "Versions and betas"),
                Tab::Files => tr!("Установленные файлы", "Installed files"),
                Tab::Dlc => "DLC",
                Tab::Cloud => tr!("Облако Steam", "Steam Cloud"),
                Tab::Workshop => tr!("Мастерская", "Workshop"),
                Tab::Privacy => tr!("Приватность", "Privacy"),
                Tab::Look => tr!("Оформление", "Customization"),
            };
            ui.label(egui::RichText::new(title).font(crate::theme::semibold(20.0)).color(egui::Color32::WHITE));
            // These two do not touch the game files: they work for games that are not installed too.
            match w.tab {
                Tab::Privacy => {
                    ui.add_space(6.0);
                    let holds = |id: &str| net.collections.as_deref().is_some_and(|l| l.iter().any(|c| c.id == id && c.apps.contains(&appid)));
                    let mut hidden = holds("hidden");
                    if crate::settingsui::on_off(ui, tr!("Скрыть в библиотеке", "Hide in library"), tr!("Игра пропадет из списков. Найти ее: меню «Вид», «Скрытые игры».", "The game disappears from the lists. To find it: the View menu, \"Hidden games\"."), &mut hidden) {
                        cmds.push(Cmd::Coll(crate::colls::CollCmd::Toggle { id: "hidden".into(), appid, add: hidden }));
                    }
                    if logged_in {
                        let mut private = net.prefs.private.contains(&appid);
                        if crate::settingsui::on_off(ui, tr!("Отметить как личную", "Mark as private"), tr!("Никто, кроме вас, не увидит, что у вас есть эта игра, что вы в нее играете и сколько. Хранит сам Steam.", "Nobody except you sees that you have this game, that you play it and for how long. Steam itself keeps it."), &mut private) {
                            cmds.push(Cmd::Prefs(crate::steamprefs::PrefCmd::Private(appid, private)));
                        }
                    }
                    return;
                }
                Tab::Look => {
                    ui.add_space(6.0);
                    if crate::gamemisc::art_grid(ui, &mut self.settings.custom_art, appid) {
                        crate::covers::sync_custom(&self.settings.custom_art);
                        self.covers.forget(appid);
                    }
                    return;
                }
                _ => {}
            }
            if steam_running {
                ui.horizontal_wrapped(|ui| {
                    ui.colored_label(
                        YELLOW,
                        tr!("Steam открыт: менять настройки и файлы игры можно, когда он закрыт.", "Steam is open: game settings and files can be changed when it is closed."),
                    );
                    if !busy && ui.button(tr!("Закрыть Steam", "Close Steam")).clicked() {
                        close_steam = true;
                    }
                });
            }
            let locked = steam_running || busy || op_active || w.job.is_some();
            ui.add_space(6.0);
            let Some(game) = game else {
                ui.label(tr!("Игра не установлена.", "The game is not installed."));
                return;
            };
            let acf_path = local::appmanifest_path(&game);
            if w.disk.as_ref().is_none_or(|d| d.0.elapsed().as_millis() > 1000) {
                w.disk = Some((
                    std::time::Instant::now(),
                    Disk {
                        acf: local::read_acf(&acf_path),
                        auto_update: local::acf_top(&acf_path, "AutoUpdateBehavior").and_then(|v| v.parse().ok()).unwrap_or(0),
                        depots: local::installed_depots(&acf_path),
                        sizes: local::installed_depot_sizes(&acf_path).into_iter().collect(),
                        relink: steam_dir.as_ref().map(|d| local::relink_candidates(d, &game)).unwrap_or_default(),
                    },
                ));
            }
            let disk = w.disk.as_ref().map(|d| d.1.clone()).unwrap();
            let acf = disk.acf.clone();
            // For unfinished games (especially those hidden from Steam) the appmanifest size is 0 - count by the folder.
            let disk_size = if acf.size_on_disk > 0 && game.ready {
                acf.size_on_disk
            } else {
                let dir = game.dir.clone();
                w.dir_size.get_or_insert_with(|| crate::util::Later::new(ctx, move || local::dir_size(&dir))).get().copied().unwrap_or(0)
            };

            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| match w.tab {
                Tab::General => {
                    crate::theme::caps_title(ui, tr!("Язык игры", "Game language"), None);
                    crate::theme::block(ui, |ui|                     match &data.languages {
                        None => {
                            crate::spin::spinner(ui);
                        }
                        Some(Err(e)) => {
                            ui.label(trf!("Не удалось узнать языки: {e}", "Could not get the languages: {e}"));
                        }
                        Some(Ok(langs)) if langs.is_empty() => {
                            ui.weak(tr!("Steam не сообщает список языков этой игры.", "Steam does not report the language list of this game."));
                        }
                        Some(Ok(langs)) => {
                            let current = if !acf.user_language.is_empty() {
                                acf.user_language.clone()
                            } else if !acf.mounted_language.is_empty() {
                                acf.mounted_language.clone()
                            } else {
                                "english".into()
                            };
                            let choice = w.lang_choice.get_or_insert_with(|| current.clone());
                            ui.horizontal(|ui| {
                                egui::ComboBox::from_id_salt("lang")
                                    .selected_text(lang_name(choice))
                                    .width(240.0)
                                    .show_ui(ui, |ui| {
                                        for l in langs {
                                            ui.selectable_value(choice, l.clone(), lang_name(l));
                                        }
                                    });
                                if ui
                                    .add_enabled(!locked && *choice != current, egui::Button::new(tr!("Применить", "Apply")))
                                    .clicked()
                                {
                                    w.note = said(&mut touched, local::set_user_config(&acf_path, "language", choice).map(|_| trf!(
                                        "Язык: {}. Нажмите «Обновить сейчас» (или Steam докачает файлы при следующем «Играть»).", "Language: {}. Press \"Update now\" (or Steam downloads the files at the next \"Play\").",
                                        lang_name(choice)
                                    )));
                                }
                            });
                            if acf.language_pending() {
                                ui.colored_label(YELLOW, trf!(
                                    "Сейчас установлен: {}. Переключение ждет загрузки через Steam.", "Installed now: {}. The switch waits for a download through Steam.",
                                    lang_name(acf.installed_language())
                                ));
                                if ui
                                    .add_enabled(!locked, egui::Button::new(tr!("Обновить сейчас", "Update now")))
                                    .on_hover_text(tr!("Скачать файлы выбранного языка. Steam не запускается (если в «Настройках» не выбрано обновление через Steam).", "Download the files of the selected language. Steam is not started (unless updates via Steam are chosen in \"Settings\")."))
                                    .clicked()
                                {
                                    do_update_smart = true;
                                }
                            }
                        }
                    });
                    ui.add_space(12.0);
                    crate::theme::caps_title(ui, tr!("Параметры запуска", "Launch options"), None);
                    crate::theme::block(ui, |ui| {
                        ui.label(egui::RichText::new(tr!("Команды для игры при запуске. Можно использовать %command%, как в Steam.", "Commands for the game at launch. You can use %command%, as in Steam.")).size(12.0).color(crate::theme::WEAK));
                        ui.add_space(4.0);
                        ui.add_enabled(
                            w.lc_path.is_some() && !locked,
                            egui::TextEdit::multiline(&mut w.launch_text)
                                .desired_rows(2)
                                .desired_width(f32::INFINITY)
                                .hint_text(tr!("например: -novid -high -w 1280 -h 720", "for example: -novid -high -w 1280 -h 720")),
                        );
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            let changed = w.launch_text.trim() != w.launch_saved.trim();
                            if ui.add_enabled(w.lc_path.is_some() && !locked && changed, crate::theme::main_button(tr!("Сохранить", "Save"))).clicked() {
                                if let Some(p) = &w.lc_path {
                                    match launchopts::write(p, w.appid, &w.launch_text) {
                                        Ok(()) => {
                                            w.launch_saved = w.launch_text.trim().to_string();
                                            w.note = Some((false, tr!("Параметры запуска сохранены.", "Launch options saved.").into()));
                                        }
                                        Err(e) => w.note = Some((true, e)),
                                    }
                                }
                            }
                            if ui.add_enabled(changed, egui::Button::new(tr!("Вернуть как было", "Revert"))).clicked() {
                                w.launch_text = w.launch_saved.clone();
                            }
                        });
                    });
                }

                Tab::Launch => {
                    // Family games (others', from the family library) - only through Steam: launching around
                    // Steam would bypass family sharing rules (for example the lock while the owner plays).
                    let family = crate::is_family_only(net, appid);
                    let mut direct = self.settings.no_steam.contains(&appid) && !family;
                    let mut switched = false;
                    let why = if family {
                        tr!("Игра из семейной библиотеки: запускается только через Steam, чтобы соблюдались правила семейного доступа.", "A game from the family library: it is launched only through Steam so that family sharing rules are followed.")
                    } else {
                        tr!("Быстрее и легче: Steam не запускается вовсе. Облачные сохранения и оверлей не работают; достижения и время в игре - только со своим steamclient (экспериментальная функция в «Настройках»).", "Faster and lighter: Steam does not start at all. Cloud saves and the overlay do not work; achievements and playtime - only with our own steamclient (an experimental feature in \"Settings\").")
                    };
                    crate::settingsui::card_item(ui, tr!("Запускать без Steam", "Launch without Steam"), why, |ui| {
                        ui.add_enabled_ui(!family, |ui| switched = crate::theme::toggle(ui, &mut direct).changed());
                    });
                    if switched
                    {
                        if direct {
                            self.settings.no_steam.insert(appid);
                        } else {
                            self.settings.no_steam.remove(&appid);
                        }
                    }
                    if !direct {
                        if let Some(p) = &w.lc_path {
                            let id = appid.to_string();
                            let path = launchopts::app_path(&id);
                            let on = w.overlay.get_or_insert_with(|| launchopts::read_key(p, &path, "OverlayAppEnable").ok().flatten().as_deref() != Some("0"));
                            let why = if steam_running { tr!("Менять можно, когда Steam закрыт.", "Can be changed while Steam is closed.") } else { tr!("Окно Steam поверх игры по Shift+Tab", "The Steam window over the game on Shift+Tab") };
                            let mut changed = false;
                            crate::settingsui::card_item(ui, tr!("Оверлей Steam в этой игре", "Enable the Steam Overlay while in-game"), why, |ui| {
                                ui.add_enabled_ui(!steam_running, |ui| changed = crate::theme::toggle(ui, on).changed());
                            });
                            if changed {
                                if let Err(e) = launchopts::write_key(p, &path, "OverlayAppEnable", if *on { "1" } else { "0" }) {
                                    w.overlay = None;
                                    crate::popup::push(crate::popup::Kind::Info, tr!("Настройки Steam", "Steam settings"), e);
                                }
                            }
                        }
                    }
                    // What to start, when Steam lists several commands (as its own "Launch options" question).
                    if direct && net.account.is_some() {
                        if !w.choices_asked {
                            w.choices_asked = true;
                            let _ = self.tx.send(Cmd::LaunchChoices(appid));
                        }
                        if let Some(Ok(list)) = net.launch_choices.get(&appid).filter(|r| r.as_ref().is_ok_and(|l| l.len() > 1)) {
                            let mut id = self.settings.direct_choice.get(&appid).filter(|id| list.iter().any(|c| c.id == **id)).cloned().unwrap_or_else(|| list[0].id.clone());
                            let before = id.clone();
                            crate::settingsui::card_item(ui, tr!("Что запускать", "What to start"), "", |ui| {
                                let label = list.iter().find(|c| c.id == id).map(|c| c.label.clone()).unwrap_or_default();
                                egui::ComboBox::from_id_salt(("launch_choice", appid)).width(260.0).truncate().selected_text(label).show_ui(ui, |ui| {
                                    for c in list {
                                        ui.selectable_value(&mut id, c.id.clone(), &c.label);
                                    }
                                });
                            });
                            if id != before {
                                if id == list[0].id {
                                    self.settings.direct_choice.remove(&appid);
                                } else {
                                    self.settings.direct_choice.insert(appid, id.clone());
                                }
                                // Also for a start without the internet.
                                if let Some(s) = crate::direct::chosen(list, Some(&id)) {
                                    self.settings.direct_specs.insert(appid, s);
                                }
                            }
                        }
                    }
                    // Protection check: game files (SteamStub, steam_api) and store notes.
                    let slot = w
                        .drm
                        .get_or_insert_with(|| {
                            let slot = std::sync::Arc::new(std::sync::Mutex::new(None));
                            let (s, dir, ctx2) = (slot.clone(), game.dir.clone(), ui.ctx().clone());
                            std::thread::spawn(move || {
                                let r = crate::direct::check_drm(appid, &dir);
                                *s.locked() = Some(r);
                                ctx2.request_repaint();
                            });
                            slot
                        })
                        .clone();
                    let report = slot.locked().clone();
                    crate::theme::block(ui, |ui| match report {
                        None => {
                            ui.horizontal(|ui| {
                                crate::spin::spinner(ui);
                                ui.weak(tr!("Проверяю защиту игры...", "Checking the game protection..."));
                            });
                        }
                        Some(r) => {
                            let (ok, text) = r.verdict();
                            let color = match ok {
                                Some(true) => GREEN,
                                Some(false) => crate::theme::ERROR,
                                None => YELLOW,
                            };
                            ui.colored_label(color, text);
                            if !r.steamstub.is_empty() {
                                ui.weak(trf!("Защищенные файлы: {}", "Protected files: {}", r.steamstub.join(", ")));
                            }
                            if let Some(n) = &r.drm_notice {
                                ui.weak(trf!("Магазин Steam: защита {n}", "Steam store: protection {n}"));
                            }
                            if let Some(n) = &r.account_notice {
                                ui.weak(trf!("Магазин Steam: нужен {n}", "Steam store: requires {n}"));
                            }
                            if direct && ok == Some(false) {
                                ui.colored_label(YELLOW, tr!("Галочку лучше снять: игра будет запускаться через Steam.", "Better uncheck it: the game will be launched through Steam."));
                            }
                            if ui.button(tr!("Проверить еще раз", "Check again")).clicked() {
                                w.drm = None;
                            }
                        }
                    });
                    ui.add_space(12.0);
                    crate::theme::caps_title(ui, tr!("Скрипты запуска", "Launch scripts"), None);
                    let mut sc = self.settings.scripts.get(&appid).cloned().unwrap_or_default();
                    let before = sc.clone();
                    crate::theme::block(ui, |ui| {
                        ui.label(tr!("Перед запуском", "Before launch"));
                        ui.add(
                            egui::TextEdit::singleline(&mut sc.before)
                                .desired_width(f32::INFINITY)
                                .hint_text(tr!("например: start \"\" \"C:\\Tools\\mod.exe\"", "for example: start \"\" \"C:\\Tools\\mod.exe\"")),
                        );
                        ui.add_space(4.0);
                        ui.label(tr!("После выхода", "After exit"));
                        ui.add(egui::TextEdit::singleline(&mut sc.after).desired_width(f32::INFINITY));
                        ui.add_space(4.0);
                    ui.weak(
                        tr!("Команды как в cmd.exe, выполняются в папке игры. Игра запускается, когда команда «перед \
                         запуском» закончится (не дольше 2 минут). Есть переменные %VAPORUST_APPID%, \
                         %VAPORUST_GAME_NAME%, %VAPORUST_GAME_DIR%. Берите их в кавычки: \"%VAPORUST_GAME_NAME%\" \
                         (знак & в названии игры иначе выполнится как команда).", "Commands as in cmd.exe, run in the game folder. The game starts when the \"before launch\" command finishes (at most 2 minutes). Variables: %VAPORUST_APPID%, %VAPORUST_GAME_NAME%, %VAPORUST_GAME_DIR%. Put them in quotes: \"%VAPORUST_GAME_NAME%\" (otherwise an & in the game name runs as a command)."),
                    );
                    });
                    if sc != before {
                        if sc.is_empty() {
                            self.settings.scripts.remove(&appid);
                        } else {
                            self.settings.scripts.insert(appid, sc);
                        }
                    }
                }

                Tab::Updates => {
                    // Auto-update of this game (the AutoUpdateBehavior field in appmanifest, as in
                    // Steam's "Properties -> Updates"). Change only while Steam is closed.
                    let cur = disk.auto_update;
                    let names = [
                        (0u8, tr!("Всегда обновлять эту игру", "Always keep this game updated")),
                        (1, tr!("Обновлять только при запуске", "Only update when I launch it")),
                        (2, tr!("Высокий приоритет (обновлять раньше других)", "High priority (update before others)")),
                    ];
                    let mut pick = cur;
                    crate::settingsui::card_item(ui, tr!("Автоматические обновления", "Automatic updates"), tr!("Так же, как в Steam. Vaporust сам игры в фоне не обновляет: кнопка «Обновить» появляется, когда обновление есть.", "The same as in Steam. Vaporust does not update games in the background itself: the \"Update\" button appears when an update is available."), |ui| {
                        ui.add_enabled_ui(!locked, |ui| {
                            egui::ComboBox::from_id_salt("auto_update")
                                .width(230.0)
                                .truncate()
                                .selected_text(names.iter().find(|n| n.0 == cur).map_or(tr!("Всегда обновлять эту игру", "Always keep this game updated"), |n| n.1))
                                .show_ui(ui, |ui| {
                                    for (v, l) in names {
                                        ui.selectable_value(&mut pick, v, l);
                                    }
                                });
                        });
                    });
                    if pick != cur {
                        let r = local::set_acf_top(&acf_path, "AutoUpdateBehavior", &pick.to_string());
                        w.note = said(&mut touched, r.map(|_| tr!("Настройка обновлений сохранена.", "Update setting saved.").into()));
                    }
                    if acf.last_updated > 0 {
                        crate::settingsui::card_item(ui, tr!("Последнее обновление", "Last updated"), "", |ui| {
                            ui.label(egui::RichText::new(fmt_date(acf.last_updated)).color(crate::theme::TEXT2));
                        });
                    }
                    let desc = if acf.updating() {
                        tr!("Игре нужно обновление (или смена языка/беты ждет загрузки).", "The game needs an update (or a language/beta change waits for a download).")
                    } else {
                        tr!("Steam откроется незаметно, скачает обновление и закроется. Игра не запускается.", "Steam opens unnoticed, downloads the update and closes. The game does not start.")
                    };
                    crate::settingsui::card_item(ui, tr!("Обновить через Steam", "Update via Steam"), desc, |ui| {
                        if ui.add_enabled(!locked && pinned_real.is_none(), egui::Button::new(tr!("Обновить", "Update"))).clicked() {
                            do_update = true;
                        }
                    });
                }

                Tab::Betas => {
                    let mounted = acf.mounted_beta.clone();
                    crate::theme::caps_title(ui, tr!("Участие в бета-версиях", "Beta participation"), None);
                    ui.label(trf!("Установлена: {}", "Installed: {}", branch_name(&mounted)));
                    if acf.user_beta != mounted {
                        ui.colored_label(YELLOW, trf!(
                            "Выбрана: {}. Ждет загрузки через Steam.", "Selected: {}. Waits for a download through Steam.",
                            branch_name(&acf.user_beta)
                        ));
                        if ui
                            .add_enabled(!locked, egui::Button::new(tr!("Обновить сейчас", "Update now")))
                            .on_hover_text(tr!("Скачать файлы выбранной версии. Steam не запускается (если в «Настройках» не выбрано обновление через Steam).", "Download the files of the selected version. Steam is not started (unless updates via Steam are chosen in \"Settings\")."))
                            .clicked()
                        {
                            do_update_smart = true;
                        }
                    }
                    ui.add_space(6.0);
                    match &data.branches {
                        None => {
                            crate::spin::spinner(ui);
                        }
                        Some(Err(e)) => {
                            ui.label(trf!("Не удалось получить ветки: {e}", "Could not get the branches: {e}"));
                        }
                        Some(Ok(branches)) => {
                            let current = if acf.user_beta.is_empty() { "public".to_string() } else { acf.user_beta.clone() };
                            let choice = w.beta_choice.get_or_insert_with(|| current.clone());
                            for (b, desc) in branches {
                                // The description goes under the name when it is long: in one row it pushed
                                // the whole page past the edge of the window.
                                ui.horizontal_wrapped(|ui| {
                                    ui.radio_value(choice, b.clone(), branch_name(b));
                                    if let Some(d) = desc {
                                        ui.weak(format!("- {d}"));
                                    }
                                });
                            }
                            if ui
                                .add_enabled(!locked && *choice != current, egui::Button::new(tr!("Переключить", "Switch")))
                                .clicked()
                            {
                                let key = if choice == "public" { "" } else { choice.as_str() };
                                // Steam itself has to know the key of a closed branch too.
                                if let (Some(b), Some(lc)) = (self.settings.opened_betas.iter().find(|o| o.0 == launchopts::account() && o.1 == appid && o.2.branch == *choice), &w.lc_path) {
                                    if let Err(e) = launchopts::write_beta(lc, appid, &b.2) {
                                        crate::errlog::write("beta", &e);
                                    }
                                }
                                w.note = said(&mut touched, local::set_user_config(&acf_path, "BetaKey", key).map(|_| trf!(
                                    "Выбрана {}. Нажмите «Обновить сейчас» (или Steam скачает ее при следующем «Играть»).", "{} selected. Press \"Update now\" (or Steam downloads it at the next \"Play\").",
                                    branch_name(choice)
                                )));
                            }
                        }
                    }

                    // ---------- A code of a closed beta, as under the list of Steam ----------
                    ui.add_space(12.0);
                    crate::theme::caps_title(ui, tr!("Закрытая бета", "Private betas"), None);
                    ui.weak(tr!("Введите код доступа, чтобы открыть закрытую бета-версию.", "Enter an access code to unlock a private beta."));
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        let q = ui.add(egui::TextEdit::singleline(&mut w.beta_code).margin(egui::Margin::symmetric(8.0, 6.0)).desired_width((ui.available_width() - 150.0).clamp(80.0, 260.0)));
                        if q.changed() {
                            w.note = None;
                        }
                        let ready = logged_in && !w.beta_asked && !w.beta_code.trim().is_empty();
                        let enter = q.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                        if (ui.add_enabled(ready, egui::Button::new(tr!("Проверить код", "Check Code"))).clicked() || (enter && ready)) && ready {
                            w.beta_asked = true;
                            cmds.push(Cmd::BetaCode(appid, w.beta_code.trim().to_string()));
                        }
                        if w.beta_asked {
                            crate::spin::spinner(ui);
                        }
                    });
                    if let Some(r) = data.beta_code.clone() {
                        w.beta_asked = false;
                        self.net.locked().props.entry(appid).or_default().beta_code = None;
                        w.note = said(&mut touched, match r {
                            Ok(list) if list.is_empty() => Err(tr!("Код не подходит ни к одной бете этой игры.", "The code opens no beta of this game.").into()),
                            Ok(list) => {
                                let names = list.iter().map(|b| b.branch.clone()).collect::<Vec<_>>().join(", ");
                                w.beta_choice = list.first().map(|b| b.branch.clone());
                                w.beta_code.clear();
                                let me = launchopts::account();
                                for b in list {
                                    self.settings.opened_betas.retain(|o| (o.0, o.1, &o.2.branch) != (me, appid, &b.branch));
                                    self.settings.opened_betas.push((me, appid, b));
                                }
                                launchopts::betas_tick(&[]);
                                launchopts::betas_tick(&self.settings.opened_betas);
                                cmds.push(Cmd::LoadProps(appid));
                                Ok(trf!("Код принят. Открыта бета: {names}. Нажмите «Переключить».", "The code is right. Unlocked: {names}. Press \"Switch\"."))
                            }
                            Err(e) => Err(trf!("Код не проверен: {e}", "The code was not checked: {e}")),
                        });
                    }

                    // ---------- Pinning and rollback ----------
                    ui.add_space(12.0);
                    crate::theme::caps_title(ui, tr!("Версия игры", "Game version"), None);
                    match &pinned_real {
                        Some(_) => {
                            ui.colored_label(GREEN, tr!("Версия закреплена: Steam не будет обновлять эту игру.", "Version pinned: Steam will not update this game."));
                            ui.weak(
                                tr!("Перед каждым запуском Vaporust сообщает Steam, что игра уже обновлена. \
                                 Проверка файлов и обновление недоступны, пока версия закреплена.", "Before every launch Vaporust tells Steam that the game is already up to date. File verification and updates are unavailable while the version is pinned."),
                            );
                            if ui.add_enabled(!locked, egui::Button::new(tr!("Открепить", "Unpin"))).clicked() {
                                pin_action = Some(false);
                            }
                        }
                        None => {
                            ui.weak(
                                tr!("Закрепление не дает Steam обновлять игру - например, чтобы после \
                                 обновления не сломались моды или сохранения.", "Pinning keeps Steam from updating the game - for example so that mods or saves do not break after an update."),
                            );
                            if ui
                                .add_enabled(!locked && logged_in && crate::exp::on(), egui::Button::new(tr!("Закрепить текущую версию", "Pin the current version")))
                                .on_disabled_hover_text(crate::exp::HINT())
                                .clicked()
                            {
                                pin_action = Some(true);
                            }
                        }
                    }

                    ui.add_space(8.0);
                    if !crate::exp::on() {
                        crate::exp::note(ui, tr!("Закрепление и откат версии", "Version pinning and rollback"));
                    }
                    egui::CollapsingHeader::new(tr!("Откатить на старую версию", "Roll back to an older version")).id_salt("downgrade").show(ui, |ui| {
                        ui.weak(
                            tr!("Steam делит игру на части (хранилища): основные файлы, языки, файлы для \
                             разных систем - у каждой своя история версий. Steam не хранит список старых \
                             версий, номер нужной (Manifest ID) есть на SteamDB: откройте ссылку, найдите \
                             дату и скопируйте число. Обычно хватает отката «Основных файлов игры». \
                             Пустое поле - часть не меняется.", "Steam splits a game into parts (depots): main files, languages, files for different systems - each has its own version history. Steam does not keep a list of old versions, the number you need (Manifest ID) is on SteamDB: open the link, find the date and copy the number. Rolling back the \"Main game files\" is usually enough. An empty field - the part does not change."),
                        );
                        ui.add_space(4.0);
                        // Real versions: a pinned game has "masking" ones written in its file.
                        let current = pinned_real.clone().unwrap_or_else(|| disk.depots.clone());
                        if current.is_empty() {
                            ui.weak(tr!("В файле игры нет списка хранилищ.", "The game file has no depot list."));
                            return;
                        }
                        let sizes = &disk.sizes;
                        let descs = data.depots.as_ref().and_then(|r| r.as_ref().ok());
                        egui::Grid::new("dg_grid").num_columns(4).spacing([10.0, 6.0]).show(ui, |ui| {
                            ui.weak(tr!("Часть игры (хранилище)", "Game part (depot)"));
                            ui.weak(tr!("Версия сейчас", "Current version"));
                            ui.weak(tr!("Нужная версия", "Wanted version"));
                            ui.end_row();
                            for (depot, m) in &current {
                                ui.vertical(|ui| {
                                    ui.label(depot_desc(descs.and_then(|d| d.get(depot))));
                                    let size = sizes.get(depot).map(|s| format!(" · {}", net::fmt_bytes(*s))).unwrap_or_default();
                                    ui.weak(format!("№ {depot}{size}"));
                                });
                                ui.weak(m.to_string());
                                let input = w.dg_inputs.entry(*depot).or_default();
                                ui.add(egui::TextEdit::singleline(input).desired_width(170.0).hint_text("Manifest ID"));
                                ui.hyperlink_to("SteamDB", format!("https://steamdb.info/depot/{depot}/manifests/"))
                                    .on_hover_text(tr!("История версий этого хранилища", "Version history of this depot"));
                                ui.end_row();
                            }
                        });
                        let overrides: std::collections::HashMap<u32, u64> = w
                            .dg_inputs
                            .iter()
                            .filter_map(|(d, s)| s.trim().parse::<u64>().ok().map(|m| (*d, m)))
                            .filter(|(d, m)| current.get(d) != Some(m))
                            .collect();
                        let bad = w.dg_inputs.values().any(|s| !s.trim().is_empty() && s.trim().parse::<u64>().is_err());
                        if bad {
                            ui.colored_label(YELLOW, tr!("Номер версии - это только цифры.", "A version number has digits only."));
                        }
                        ui.add_space(4.0);
                        if ui
                            .add_enabled(
                                !locked && logged_in && !bad && !overrides.is_empty() && crate::exp::on(),
                                egui::Button::new(tr!("Скачать выбранную версию", "Download the selected version")),
                            )
                            .on_hover_text(tr!("Ход загрузки - внизу главного окна. После отката версия закрепится.", "The download progress is at the bottom of the main window. After the rollback the version is pinned."))
                            .clicked()
                        {
                            let library = game
                                .dir
                                .parent()
                                .and_then(|p| p.parent())
                                .and_then(|p| p.parent())
                                .map(|p| p.to_path_buf())
                                .unwrap_or_default();
                            cmds.push(Cmd::Downgrade { appid, name: w.name.clone(), library, overrides });
                            w.dg_inputs.clear();
                            w.note = Some((false, tr!("Откат начат - ход загрузки внизу главного окна.", "Rollback started - the download progress is at the bottom of the main window.").into()));
                        }
                    });
                }

                Tab::Files => {
                    crate::settingsui::card_item(ui, &trf!("Размер на диске: {}", "Size of installation: {}", net::fmt_bytes(disk_size)), &game.dir.display().to_string(), |ui| {
                        if ui.button(tr!("Открыть папку", "Browse...")).clicked() {
                            local::open_folder(&game.dir);
                        }
                    });
                    crate::settingsui::card_item(
                        ui,
                        tr!("Проверить целостность файлов", "Verify integrity of game files"),
                        tr!("Сравнить файлы с серверами Steam и докачать испорченные. Ход проверки - внизу главного окна.", "Compare the files with Steam servers and re-download damaged ones. The progress is at the bottom of the main window."),
                        |ui| {
                            if ui.add_enabled(!locked && pinned_real.is_none(), egui::Button::new(tr!("Проверить", "Verify"))).clicked() {
                                cmds.push(Cmd::Verify { appid: w.appid, name: w.name.clone(), acf: local::appmanifest_path(&game) });
                            }
                        },
                    );
                    let others: Vec<_> = self
                        .libraries
                        .iter()
                        .filter(|l| !game.dir.starts_with(l))
                        .cloned()
                        .collect();
                    if others.is_empty() {
                        crate::settingsui::card_item(ui, tr!("Перенести на другой диск", "Move install folder"), tr!("У Steam одна папка библиотеки. Добавить другую можно в «Настройки -> Библиотека».", "Steam has a single library folder. Add another one in \"Settings -> Library\"."), |_| {});
                    } else {
                        w.move_idx = w.move_idx.min(others.len() - 1);
                        crate::settingsui::card_item(ui, tr!("Перенести на другой диск", "Move install folder"), "", |ui| {
                            egui::ComboBox::from_id_salt("move").width(200.0).truncate()
                                .selected_text(others[w.move_idx].display().to_string())
                                .show_ui(ui, |ui| {
                                    for (i, l) in others.iter().enumerate() {
                                        let free = local::free_space(l)
                                            .map(|f| trf!(" (свободно {})", " ({} free)", net::fmt_bytes(f)))
                                            .unwrap_or_default();
                                        ui.selectable_value(&mut w.move_idx, i, format!("{}{free}", l.display()));
                                    }
                                });
                            if ui.add_enabled(!locked, egui::Button::new(tr!("Перенести", "Move"))).clicked() {
                                cmds.push(Cmd::Move {
                                    appid: w.appid,
                                    name: w.name.clone(),
                                    acf: local::appmanifest_path(&game),
                                    dest: others[w.move_idx].clone(),
                                });
                            }
                        });
                    }

                    // Relink: the game files already lie in another library (moved manually).
                    if let Some(steam) = self.steam.clone() {
                        for lib in disk.relink.iter() {
                            ui.add_space(6.0);
                            ui.weak(trf!("Папка этой игры есть и в библиотеке {}.", "This game's folder is also in library {}.", lib.display()));
                            if ui
                                .add_enabled(!locked, egui::Button::new(tr!("Привязать игру к этой библиотеке", "Link the game to this library")))
                                .on_hover_text(
                                    tr!("Если вы перенесли файлы игры вручную: Steam и Vaporust будут брать игру\n\
                                     оттуда. Файлы не копируются и не удаляются, переносится только запись\n\
                                     об установке. Старую папку потом можно удалить вручную.", "If you moved the game files manually: Steam and Vaporust will take the game\nfrom there. Files are not copied or deleted, only the installation record\nis moved. You can delete the old folder manually later."),
                                )
                                .clicked()
                            {
                                let r = local::relink_game(&steam.dir, &game, lib);
                                if r.is_ok() {
                                    self.rescan_needed.store(true, std::sync::atomic::Ordering::Relaxed);
                                }
                                w.note = said(&mut touched, r
                                    .map(|p| trf!("Готово: игра теперь в {}.", "Done: the game is now in {}.", p.display()))
                                    .map_err(|e| trf!("Не получилось: {e}", "Failed: {e}")));
                            }
                        }
                    }

                    if !w.confirm_uninstall {
                        crate::settingsui::card_item(ui, tr!("Удалить игру", "Uninstall the game"), tr!("Игра останется на аккаунте, сохранения в облаке не пострадают.", "The game stays on the account, saves in the cloud are not affected."), |ui| {
                            if ui.add_enabled(!locked, egui::Button::new(tr!("Удалить...", "Uninstall..."))).clicked() {
                                w.confirm_uninstall = true;
                            }
                        });
                    } else {
                        ui.add_space(8.0);
                        ui.colored_label(crate::theme::ERROR, trf!(
                            "Удалить «{}» с диска? Будет удалена папка игры ({}). Игра останется на аккаунте, \
                             сохранения в облаке Steam не пострадают.", "Remove \"{}\" from the disk? The game folder ({}) will be deleted. The game stays on the account, saves in the Steam cloud are not affected.",
                            w.name,
                            net::fmt_bytes(disk_size)
                        ));
                        ui.horizontal_wrapped(|ui| {
                            if ui.add_enabled(!locked, crate::theme::main_button(tr!("Да, удалить", "Yes, uninstall"))).clicked() {
                                do_uninstall = true;
                                w.confirm_uninstall = false;
                            }
                            if ui.button(tr!("Отмена", "Cancel")).clicked() {
                                w.confirm_uninstall = false;
                            }
                        });
                    }
                }

                Tab::Dlc => match &data.dlc {
                    None => {
                        crate::spin::spinner(ui);
                    }
                    Some(Err(e)) => {
                        ui.label(trf!("Не удалось получить DLC: {e}", "Could not get DLC: {e}"));
                    }
                    Some(Ok(list)) if list.is_empty() => {
                        crate::theme::empty(ui, crate::theme::icon_box, tr!("Дополнений нет", "No DLC"), tr!("У этой игры нет DLC.", "This game has no DLC."));
                    }
                    Some(Ok(list)) => {
                        let owned = list.iter().filter(|d| d.owned).count();
                        ui.label(egui::RichText::new(trf!("Всего {}, куплено {owned}", "{} in total, {owned} owned", list.len())).size(12.5).color(crate::theme::WEAK));
                        ui.add_space(2.0);
                        let mut unknown = Vec::new();
                        for d in list {
                            let name = net
                                .app_names
                                .get(&d.app_id)
                                .cloned()
                                .or_else(|| net.owned.iter().find(|g| g.app_id == d.app_id).map(|g| g.name.clone()))
                                .unwrap_or_else(|| {
                                    unknown.push(d.app_id);
                                    trf!("Дополнение без названия (№ {})", "DLC without a name (No. {})", d.app_id)
                                });
                            crate::settingsui::card_item(ui, &name, "", |ui| {
                                if d.owned && d.installed {
                                    let mut on = !d.disabled;
                                    ui.add_enabled_ui(!locked, |ui| {
                                        if crate::theme::toggle(ui, &mut on).changed() {
                                            cmds.push(Cmd::SetDlc { base: w.appid, acf: local::appmanifest_path(&game), dlc: d.app_id, enabled: on });
                                        }
                                    });
                                } else if d.owned {
                                    if ui.add_enabled(!locked, egui::Button::new(tr!("Установить", "Install"))).clicked() {
                                        if let Some(lib) = game.dir.parent().and_then(|p| p.parent()).and_then(|p| p.parent()) {
                                            cmds.push(Cmd::Install {
                                                appid: d.app_id,
                                                name: name.clone(),
                                                library: lib.to_path_buf(),
                                                // DLC follows the language of its game.
                                                language: Some(crate::local::read_acf(&crate::local::appmanifest_path(&game)).files_language().to_string()),
                                            });
                                        }
                                    }
                                } else {
                                    if crate::theme::text_link(ui, tr!("Не куплено", "Not owned")).on_hover_text(tr!("Страница в магазине", "Store page")).clicked() {
                                        crate::storewin::UI_REQ.locked().push(crate::storewin::UiReq::Store(d.app_id));
                                    }
                                }
                            });
                        }
                        unknown.retain(|a| self.requested_apps.insert(*a));
                        if !unknown.is_empty() {
                            cmds.push(Cmd::ResolveApps(unknown));
                        }
                        if let Some(e) = &data.error {
                            ui.colored_label(crate::theme::ERROR, e);
                        }
                    }
                },

                Tab::Workshop => {
                    // Only enabling/disabling subscribed mods; search is on the game page.
                    if !w.ws_loaded {
                        w.ws_loaded = true;
                        cmds.push(Cmd::Social(crate::social::SocialCmd::WorkshopSubscribed(w.appid)));
                    }
                    let ws = net.workshop.locked();
                    crate::workshopui::subscriptions(ui, w.appid, &ws, &mut cmds);
                }

                // Drawn above, before the check that the game is installed.
                Tab::Privacy | Tab::Look => {}

                Tab::Cloud => {
                    // ---------- Manual sync ----------
                    if let Some((_, used, _, max)) = data.cloud_quota.filter(|q| q.3 > 0) {
                        crate::theme::block(ui, |ui| {
                            ui.label(trf!("{} сохранено", "{} stored", net::fmt_bytes(used)));
                            crate::theme::progress(ui, used as f32 / max as f32, ui.available_width(), None);
                            ui.label(egui::RichText::new(trf!("Доступно {}", "{} available", net::fmt_bytes(max.saturating_sub(used)))).size(12.0).color(crate::theme::WEAK));
                        });
                        ui.add_space(8.0);
                    }
                    crate::theme::caps_title(ui, tr!("Синхронизация вручную", "Manual sync"), None);
                    ui.weak(
                        tr!("Steam сам синхронизирует сохранения при запуске игры и после выхода. Здесь это можно \
                         сделать вручную, не запуская игру. Сохранения лежат в папке игры на этом ПК (она указана \
                         ниже, над списком файлов).", "Steam syncs saves itself when the game starts and after it exits. Here you can do it manually without starting the game. Saves are in the game folder on this PC (shown below, above the file list)."),
                    );
                    ui.weak(
                        tr!("«Скачать из облака» - заменить файлы на ПК облачными (например, после переустановки \
                         Windows или игры). «Отправить в облако» - наоборот. «Синхронизировать» - новые файлы \
                         в обе стороны.", "\"Download from cloud\" - replace the files on the PC with the cloud ones (for example after reinstalling Windows or the game). \"Upload to cloud\" - the other way. \"Sync\" - new files in both directions."),
                    );
                    let remote = match (&steam_dir, my_id) {
                        (Some(s), Some(id)) => Some(
                            s.join("userdata").join((id as u32).to_string()).join(appid.to_string()).join("remote"),
                        ),
                        _ => None,
                    };
                    let can = !locked && logged_in && remote.is_some() && !data.cloud_busy;
                    let mut go: Option<(u8, Option<bool>)> = None;
                    ui.horizontal_wrapped(|ui| {
                        if ui.add_enabled(can, egui::Button::new(tr!("Скачать из облака", "Download from cloud"))).clicked() {
                            go = Some((0, None));
                        }
                        if ui.add_enabled(can, egui::Button::new(tr!("Отправить в облако", "Upload to cloud"))).clicked() {
                            go = Some((1, None));
                        }
                        if ui
                            .add_enabled(can, egui::Button::new(tr!("Синхронизировать", "Sync")))
                            .on_hover_text(tr!("Новое из облака - сюда, новое с диска - в облако", "New from the cloud - here, new from the disk - to the cloud"))
                            .clicked()
                        {
                            go = Some((2, None));
                        }
                        if data.cloud_busy {
                            crate::spin::spinner(ui);
                        }
                    });
                    match &data.cloud_sync {
                        Some(Ok(o)) => {
                            if o.downloaded == 0 && o.uploaded == 0 && o.conflicts.is_empty() && o.failed.is_empty() {
                                ui.colored_label(GREEN, tr!("Все уже совпадает: сохранения на ПК и в облаке одинаковые.", "Everything matches already: the saves on the PC and in the cloud are the same."));
                            } else {
                                ui.colored_label(
                                    GREEN,
                                    trf!("Скачано файлов: {}, отправлено: {}.", "Files downloaded: {}, uploaded: {}.", o.downloaded, o.uploaded),
                                );
                            }
                            if o.skipped > 0 {
                                ui.weak(trf!("Пропущено (неизвестная папка сохранений): {}", "Skipped (unknown save folder): {}", o.skipped));
                            }
                            for f in &o.failed {
                                ui.colored_label(crate::theme::ERROR, f);
                            }
                            if !o.conflicts.is_empty() {
                                ui.colored_label(
                                    YELLOW,
                                    trf!(
                                        "Расходятся (изменены и у вас, и в облаке): {}. Какую копию оставить?", "Differ (changed both on your PC and in the cloud): {}. Which copy to keep?",
                                        o.conflicts.len()
                                    ),
                                );
                                for (name, local, cloud) in &o.conflicts {
                                    ui.weak(trf!(
                                        "{name}: у вас {}, в облаке {}", "{name}: yours {}, cloud {}",
                                        net::fmt_bytes(*local),
                                        net::fmt_bytes(*cloud)
                                    ));
                                }
                                ui.horizontal_wrapped(|ui| {
                                    if ui.add_enabled(can, egui::Button::new(tr!("Взять из облака", "Take from cloud"))).clicked() {
                                        go = Some((2, Some(true)));
                                    }
                                    if ui.add_enabled(can, egui::Button::new(tr!("Оставить мои", "Keep mine"))).clicked() {
                                        go = Some((2, Some(false)));
                                    }
                                });
                            }
                        }
                        Some(Err(e)) => {
                            ui.colored_label(crate::theme::ERROR, trf!("Не получилось: {e}", "Failed: {e}"));
                        }
                        None => {}
                    }
                    if let (Some((direction, take)), Some(remote)) = (go, remote.clone()) {
                        cmds.push(Cmd::CloudSync { appid, remote, dir: game.dir.clone(), direction, take });
                    }
                    ui.add_space(8.0);
                    ui.separator();
                    match &data.cloud {
                    None => {
                        crate::spin::spinner(ui);
                    }
                    Some(Err(e)) => {
                        ui.label(trf!("Не удалось получить список: {e}", "Could not get the list: {e}"));
                    }
                    Some(Ok(files)) if files.is_empty() => {
                        ui.label(tr!("В облаке Steam нет сохранений этой игры.", "The Steam cloud has no saves of this game."));
                    }
                    Some(Ok(files)) => {
                        let total: u64 = files.iter().map(|f| f.size).sum();
                        // Where these files live on this PC: %WinAppDataLocalLow% and the like -> real folders.
                        // The same rules as the sync.
                        let resolver = remote.clone().map(|r| {
                            let rules = data.cloud_rules.clone().unwrap_or_default();
                            steam::steam_client::SavePaths::new(r, game.dir.clone(), rules, net.my_id.unwrap_or(0))
                        });
                        let local: Vec<Option<std::path::PathBuf>> = files
                            .iter()
                            .map(|f| resolver.as_ref().and_then(|r| r.resolve(&f.name).ok()))
                            .collect();
                        let base = common_dir(local.iter().flatten());
                        if let Some(b) = &base {
                            ui.horizontal_wrapped(|ui| {
                                ui.label(tr!("Сохранения на этом ПК:", "Saves on this PC:"));
                                ui.monospace(b.display().to_string());
                                if ui.button(tr!("Открыть папку", "Open folder")).clicked() {
                                    let dir = if b.is_dir() { b.clone() } else { b.parent().unwrap_or(b).to_path_buf() };
                                    local::open_folder(&dir);
                                }
                            });
                        }
                        // Save backups (zip in Documents\Vaporust\Сохранения).
                        ui.horizontal_wrapped(|ui| {
                            crate::theme::caps_title(ui, tr!("Резервные копии", "Backups"), None);
                            if ui
                                .button(tr!("Сделать копию", "Make a backup"))
                                .on_hover_text(trf!("Сложить сохранения с этого ПК в zip-архив ({})", "Put the saves from this PC into a zip archive ({})", crate::backup::game_dir(&w.name).display()))
                                .clicked()
                                && w.job.is_none()
                            {
                                let paths: Vec<std::path::PathBuf> = local.iter().flatten().cloned().collect();
                                let name = w.name.clone();
                                w.job = Some(crate::util::Later::new(ctx, move || {
                                    crate::backup::backup(&name, &paths).map(|(p, n)| trf!("Копия сделана: {} (файлов: {n}).", "Backup made: {} (files: {n}).", p.display()))
                                }));
                            }
                            if w.job.is_some() {
                                crate::spin::spinner(ui);
                            }
                            if ui.button(tr!("Открыть папку копий", "Open the backups folder")).clicked() {
                                let d = crate::backup::game_dir(&w.name);
                                let _ = std::fs::create_dir_all(&d);
                                local::open_folder(&d);
                            }
                        });
                        for (zip, time, size) in crate::backup::list(&w.name).into_iter().take(8) {
                            ui.horizontal_wrapped(|ui| {
                                let when: chrono::DateTime<chrono::Local> = time.into();
                                ui.label(when.format("%d.%m.%Y %H:%M").to_string());
                                ui.weak(net::fmt_bytes(size));
                                if w.restore_confirm.as_ref() == Some(&zip) {
                                    ui.colored_label(YELLOW, tr!("Текущие сохранения будут заменены. Восстановить?", "The current saves will be replaced. Restore?"));
                                    if ui.add_enabled(!locked, crate::theme::main_button(tr!("Да", "Yes"))).clicked() {
                                        // First - a backup of the current state so it is possible to go back.
                                        // If the backup failed (no space, no access) - replace nothing:
                                        // otherwise the current saves would be lost for good.
                                        let paths: Vec<std::path::PathBuf> = local.iter().flatten().cloned().collect();
                                        let (name, zip) = (w.name.clone(), zip.clone());
                                        w.job = Some(crate::util::Later::new(ctx, move || {
                                            let has_current = paths.iter().any(|p| p.is_file());
                                            if has_current {
                                                crate::backup::backup(&name, &paths).map_err(|e| trf!("Не восстановлено: не удалось сначала сохранить копию текущих сохранений ({e}). Файлы игры не тронуты.", "Not restored: could not save a backup of the current saves first ({e}). The game files are untouched."))?;
                                            }
                                            let n = crate::backup::restore(&zip, &paths)?;
                                            Ok(if has_current {
                                                trf!("Восстановлено файлов: {n}. Прежние сохранения - в новой копии сверху.", "Files restored: {n}. The previous saves are in the new backup at the top.")
                                            } else {
                                                trf!("Восстановлено файлов: {n}.", "Files restored: {n}.")
                                            })
                                        }));
                                        w.restore_confirm = None;
                                    }
                                    if ui.button(tr!("Нет", "No")).clicked() {
                                        w.restore_confirm = None;
                                    }
                                } else if ui
                                    .add_enabled(!locked, egui::Button::new(tr!("Восстановить...", "Restore...")))
                                    .on_disabled_hover_text(tr!("Сначала закройте Steam и игру", "Close Steam and the game first"))
                                    .clicked()
                                {
                                    w.restore_confirm = Some(zip.clone());
                                }
                            });
                        }
                        ui.weak(
                            tr!("Steam при запуске игры может сам заменить файлы версией из облака. Чтобы оставить \
                             восстановленные, после восстановления нажмите выше «Отправить в облако».", "When the game starts, Steam may replace the files with the cloud version itself. To keep the restored ones, press \"Upload to cloud\" above after restoring."),
                        );
                        ui.separator();
                        ui.label(trf!("Файлов в облаке: {}, всего {}", "Files in the cloud: {}, total {}", files.len(), net::fmt_bytes(total)));
                        ui.separator();
                        egui::Grid::new("cloud").striped(true).num_columns(4).show(ui, |ui| {
                            if w.on_disk.as_ref().is_none_or(|d| d.0.elapsed().as_secs() >= 2 || d.1.len() != local.len()) {
                                w.on_disk = Some((std::time::Instant::now(), local.iter().map(|p| p.as_ref().is_some_and(|p| p.is_file())).collect()));
                            }
                            let there = w.on_disk.as_ref().map(|d| d.1.clone()).unwrap_or_default();
                            for (i, (f, p)) in files.iter().zip(&local).enumerate() {
                                let short = match (p, &base) {
                                    (Some(p), Some(b)) => p
                                        .strip_prefix(b)
                                        .map(|r| r.display().to_string())
                                        .unwrap_or_else(|_| p.display().to_string()),
                                    (Some(p), None) => p.display().to_string(),
                                    (None, _) => f.name.clone(),
                                };
                                let resp = ui.label(short);
                                if let Some(p) = p {
                                    resp.on_hover_text(p.display().to_string());
                                }
                                ui.label(net::fmt_bytes(f.size));
                                ui.weak(fmt_date(f.time));
                                match p {
                                    Some(_) if there.get(i) == Some(&true) => ui.weak(tr!("есть на диске", "on disk")),
                                    Some(_) => ui.colored_label(YELLOW, tr!("нет на диске", "not on disk")),
                                    None => ui.weak(""),
                                };
                                ui.end_row();
                            }
                        });
                    }
                    }
                }
            });
        });

        if touched {
            w.disk = None;
            w.on_disk = None;
        }
        for c in cmds {
            let _ = self.tx.send(c);
        }
        if do_uninstall {
            let name = self.props.as_ref().map(|p| p.name.clone()).unwrap_or_default();
            self.uninstall_game(appid, name);
        }
        if close_steam {
            self.close_steam(ctx);
        }
        if do_update {
            // "Update via Steam" and a language change (other depots needed) - through Steam.
            self.start_update_steam(appid, ctx);
        }
        if do_update_smart {
            self.start_update(appid, ctx);
        }
        if let Some(on) = pin_action {
            let res = if on { self.pin_game(appid) } else { self.unpin_game(appid) };
            if let Some(w) = self.props.as_mut() {
                w.note = said(&mut touched, res);
                w.disk = None;
            }
        }
    }
}

/// Common folder for all paths (the deepest common ancestor).
fn common_dir<'a>(paths: impl Iterator<Item = &'a std::path::PathBuf>) -> Option<std::path::PathBuf> {
    let mut base: Option<std::path::PathBuf> = None;
    for p in paths {
        let dir = p.parent()?.to_path_buf();
        base = Some(match base {
            None => dir,
            Some(b) => {
                let mut c = std::path::PathBuf::new();
                for (x, y) in b.components().zip(dir.components()) {
                    if x != y {
                        break;
                    }
                    c.push(x);
                }
                c
            }
        });
    }
    base.filter(|b| b.components().count() > 1)
}
