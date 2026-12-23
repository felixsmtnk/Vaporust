//! "Settings", built like the Steam settings window: named sections with icons on the left (grouped
//! by thin lines), and on the right one row per setting: its name, a short explanation under it, the
//! control at the right edge. The search field above the list looks through every section.
//! Everything is saved automatically (eframe persistence).

use crate::net::{self, Cmd, NetState};
use crate::theme::QuietImage;
use crate::theme::{self, segment};
use crate::{local, portable, settings, tray, LauncherApp};
use eframe::egui;

const GITHUB: &str = "https://github.com/felixsmtnk/Vaporust";

/// Sections of the settings page.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Sect {
    Account,
    Security,
    Friends,
    Notifications,
    Interface,
    Store,
    Library,
    Downloads,
    Storage,
    Launch,
    Performance,
    Network,
    Plugins,
    Experimental,
    About,
}

impl Sect {
    pub const ALL: [Sect; 15] = [
        Sect::Account,
        Sect::Security,
        Sect::Friends,
        Sect::Notifications,
        Sect::Interface,
        Sect::Store,
        Sect::Library,
        Sect::Downloads,
        Sect::Storage,
        Sect::Launch,
        Sect::Performance,
        Sect::Network,
        Sect::Plugins,
        Sect::Experimental,
        Sect::About,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Sect::Account => tr!("Аккаунт", "Account"),
            Sect::Security => tr!("Безопасность", "Security"),
            Sect::Friends => tr!("Друзья и чат", "Friends & Chat"),
            Sect::Notifications => tr!("Уведомления", "Notifications"),
            Sect::Interface => tr!("Интерфейс", "Interface"),
            Sect::Store => tr!("Магазин", "Store"),
            Sect::Library => tr!("Библиотека", "Library"),
            Sect::Downloads => tr!("Загрузки", "Downloads"),
            Sect::Storage => tr!("Хранилище", "Storage"),
            Sect::Launch => tr!("Запуск игр", "Launching games"),
            Sect::Performance => tr!("Производительность", "Performance"),
            Sect::Network => tr!("Сеть", "Network"),
            Sect::Plugins => tr!("Плагины", "Plugins"),
            Sect::Experimental => tr!("Эксперименты", "Experimental"),
            Sect::About => tr!("О программе", "About"),
        }
    }

    fn icon(self) -> theme::Icon {
        match self {
            Sect::Account => theme::icon_person,
            Sect::Security => theme::icon_shield,
            Sect::Friends => theme::icon_chat,
            Sect::Notifications => theme::icon_bell,
            Sect::Interface => theme::icon_monitor,
            Sect::Store => theme::icon_tag,
            Sect::Library => theme::icon_grid,
            Sect::Downloads => theme::icon_download,
            Sect::Storage => theme::icon_disk,
            Sect::Launch => theme::icon_play_circle,
            Sect::Performance => theme::icon_speed,
            Sect::Network => theme::icon_globe,
            Sect::Plugins => theme::icon_plugin,
            Sect::Experimental => theme::icon_flask,
            Sect::About => theme::icon_info,
        }
    }

    /// A line above this section in the list: a new group begins.
    fn group_start(self) -> bool {
        matches!(self, Sect::Notifications | Sect::Launch | Sect::About)
    }
}

thread_local! {
    /// The search text (lower case; empty - no search) and the section title waiting for its first row.
    static SEARCH: std::cell::RefCell<(String, Option<&'static str>)> = const { std::cell::RefCell::new((String::new(), None)) };
}

pub(crate) fn searching() -> bool {
    SEARCH.with(|s| !s.borrow().0.is_empty())
}

/// The row is shown: always without a search, otherwise when its texts contain what is searched.
/// The first found row of a section draws the section's title.
fn found(ui: &mut egui::Ui, title: &str, desc: &str) -> bool {
    let head = SEARCH.with(|s| {
        let mut s = s.borrow_mut();
        if s.0.is_empty() {
            return Some(None);
        }
        if !title.to_lowercase().contains(&s.0) && !desc.to_lowercase().contains(&s.0) {
            return None;
        }
        Some(s.1.take())
    });
    let Some(head) = head else { return false };
    if let Some(h) = head {
        section_title(ui, h);
    }
    true
}

fn section_title(ui: &mut egui::Ui, text: &str) {
    ui.add_space(6.0);
    ui.label(egui::RichText::new(text).font(theme::semibold(22.0)).color(egui::Color32::WHITE));
    ui.add_space(8.0);
}

/// A heading inside a section ("Purchases", "Schedule"). Hidden while searching.
pub(crate) fn sub(ui: &mut egui::Ui, text: &str) {
    if searching() {
        return;
    }
    ui.add_space(16.0);
    theme::caps_title(ui, text, None);
    ui.add_space(4.0);
}

/// One setting: the name and a grey explanation on the left, the control at the right edge. A control
/// too wide for that (a narrow window, a large scale) goes under the text.
pub(crate) fn item(ui: &mut egui::Ui, title: &str, desc: &str, add: impl FnOnce(&mut egui::Ui)) {
    if found(ui, title, desc) {
        card_item(ui, title, desc, add);
    }
}

/// The same card outside the settings page (game properties).
pub(crate) fn card_item(ui: &mut egui::Ui, title: &str, desc: &str, add: impl FnOnce(&mut egui::Ui)) {
    let id = ui.id().with(("setting", title));
    let full = ui.available_width();
    let known = ui.data(|d| d.get_temp::<f32>(id));
    let cw = known.unwrap_or(120.0);
    let below = cw > full * 0.6;
    egui::Frame::none().fill(theme::lerp_color(theme::BG(), theme::CARD(), 0.7)).rounding(3.0).inner_margin(egui::Margin::symmetric(12.0, 9.0)).show(ui, |ui| {
        ui.set_width(full - 24.0);
        let area = ui.available_rect_before_wrap();
        let text_w = if below { area.width() } else { area.width() - cw - 20.0 };
        let mut control_h = 22.0;
        let mut add = Some(add);
        if !below {
            // The control first (its height is needed for the row), placed by the width it had last time.
            let r = egui::Rect::from_min_max(egui::pos2(area.right() - cw, area.top()), egui::pos2(area.right(), area.top() + 24.0));
            let mut c = ui.new_child(egui::UiBuilder::new().max_rect(r).layout(egui::Layout::left_to_right(egui::Align::Center)));
            c.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
            if let Some(f) = add.take() {
                f(&mut c);
            }
            let used = c.min_rect();
            control_h = used.height();
            if (used.width() - cw).abs() > 0.6 || known.is_none() {
                ui.data_mut(|d| d.insert_temp(id, used.width()));
                ui.ctx().request_repaint();
            }
        }
        let text = |ui: &mut egui::Ui| {
            ui.add(egui::Label::new(egui::RichText::new(desc).size(12.0).color(theme::WEAK)).wrap());
        };
        // Next to a wide control a long explanation would become a tall narrow column: then it goes
        // under both, over the whole width.
        let tall = !below && !desc.is_empty() && {
            let g = ui.painter().layout(desc.to_string(), egui::FontId::proportional(12.0), theme::WEAK, text_w.max(40.0));
            g.rows.len() > 2 && text_w < area.width() * 0.8
        };
        ui.allocate_ui_with_layout(egui::vec2(text_w, control_h.max(24.0)), egui::Layout::top_down(egui::Align::LEFT), |ui| {
            ui.set_min_size(egui::vec2(text_w, control_h.max(24.0)));
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.add_space(if desc.is_empty() { 3.0 } else { 1.0 });
            ui.add(egui::Label::new(egui::RichText::new(title).size(14.0).color(theme::TEXT)).wrap());
            if !desc.is_empty() && !tall {
                text(ui);
            }
        });
        if tall {
            text(ui);
        }
        if let Some(f) = add.take() {
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                let start = ui.cursor().left();
                f(ui);
                let used = ui.min_rect().right() - start;
                ui.data_mut(|d| d.insert_temp(id, used.max(full * 0.6 + 1.0).min(cw.max(used))));
            });
        }
    });
    ui.add_space(-2.0);
}

/// An on/off setting. True when switched.
pub(crate) fn on_off(ui: &mut egui::Ui, title: &str, desc: &str, on: &mut bool) -> bool {
    let mut changed = false;
    item(ui, title, desc, |ui| changed = theme::toggle(ui, on).changed());
    changed
}

/// A value to read ("Login", "Wallet").
fn info(ui: &mut egui::Ui, title: &str, value: &str) {
    item(ui, title, "", |ui| {
        ui.label(egui::RichText::new(value).color(theme::TEXT2));
    });
}

/// A larger free block of a section (tables). Hidden while searching.
fn free(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    if searching() {
        return;
    }
    egui::Frame::none().fill(theme::lerp_color(theme::BG(), theme::CARD(), 0.7)).rounding(3.0).inner_margin(egui::Margin::symmetric(12.0, 9.0)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        add(ui);
    });
}

/// The last "Measure" result in "Performance".
static STEAM_MEM: std::sync::Mutex<Option<crate::local::SteamMem>> = std::sync::Mutex::new(None);

impl LauncherApp {
    /// The interface language changed: Steam texts loaded in the old language (game descriptions,
    /// achievements, effect captions) are dropped and load again in the new one.
    pub(crate) fn language_tick(&mut self) {
        let code = crate::lang::code();
        if self.lang_seen.replace(code).is_none_or(|old| old == code) {
            return;
        }
        crate::tray::refresh();
        self.page_loaded = None;
        self.genre_asked = false;
        let mut n = self.net.lock().unwrap();
        n.achievements = Default::default();
        n.friend_achievements = Default::default();
        n.message.clear();
        let store = n.store.clone();
        drop(n);
        store.lock().unwrap().forget_texts();
        if let Some(w) = self.store_win.as_mut() {
            w.forget_asked();
        }
    }
    /// Interface scale: setting -> egui; Ctrl+plus/minus (egui changes it itself) -> setting.
    pub(crate) fn zoom_tick(&mut self, ctx: &egui::Context) {
        // Own scale steps instead of egui's (it uses 10% steps without a limit): Ctrl+plus/minus - the next
        // step from settings, Ctrl+0 - 100%.
        ctx.options_mut(|o| o.zoom_with_keyboard = false);
        let cur = SCALES.iter().position(|v| (v - self.settings.ui_scale).abs() < 0.01).unwrap_or(2);
        let (plus, minus, reset) = ctx.input_mut(|i| {
            let m = egui::Modifiers::COMMAND;
            (
                i.consume_key(m, egui::Key::Plus) || i.consume_key(m, egui::Key::Equals),
                i.consume_key(m, egui::Key::Minus),
                i.consume_key(m, egui::Key::Num0),
            )
        });
        if plus {
            self.settings.ui_scale = SCALES[(cur + 1).min(SCALES.len() - 1)];
        } else if minus {
            self.settings.ui_scale = SCALES[cur.saturating_sub(1)];
        } else if reset {
            self.settings.ui_scale = 1.0;
        }
        // A value not from the list (old settings) - to the nearest step.
        if !SCALES.iter().any(|v| (v - self.settings.ui_scale).abs() < 0.01) {
            let s = self.settings.ui_scale;
            self.settings.ui_scale = *SCALES.iter().min_by(|a, b| (*a - s).abs().total_cmp(&(*b - s).abs())).unwrap_or(&1.0);
        }
        let want = self.settings.ui_scale;
        if (want - ctx.zoom_factor()).abs() > 0.001 {
            ctx.set_zoom_factor(want);
            self.zoom_applied = want;
        }
        // The minimum window size grows with the scale: at 150% in a 760x460 window the sections on top
        // overlapped the window buttons. But not larger than the screen. (The size is in points, which already include
        // the scale, so - on the next frame, once the scale is applied.)
        let ppp = ctx.pixels_per_point();
        let screen = ctx.input(|i| i.viewport().monitor_size).unwrap_or(egui::vec2(1920.0, 1080.0));
        // In small mode the window may be as narrow as the game list.
        let min = if self.small.is_some() { crate::smallmode::MIN } else { egui::vec2(760.0f32.min(screen.x * 0.95), 460.0f32.min(screen.y * 0.9)) };
        if (ppp - self.min_ppp_sent).abs() > 0.001 {
            self.min_ppp_sent = ppp;
            ctx.send_viewport_cmd(egui::ViewportCommand::MinInnerSize(min));
        }
        // The window is below the minimum (the scale was just increased) - enlarge it. Checked every frame, but
        // the command is sent at most twice a second: Windows does not apply the size immediately.
        let (inner, minimized) = ctx.input(|i| (i.viewport().inner_rect, i.viewport().minimized == Some(true)));
        if let Some(r) = inner.filter(|_| !minimized && !crate::notify::in_tray()) {
            let small = r.width() < min.x - 1.0 || r.height() < min.y - 1.0;
            if small && self.min_grow_at.is_none_or(|t| t.elapsed() > std::time::Duration::from_millis(500)) {
                self.min_grow_at = Some(std::time::Instant::now());
                ctx.send_viewport_cmd(egui::ViewportCommand::MinInnerSize(min));
                ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(r.width().max(min.x), r.height().max(min.y))));
            }
        }
    }

    /// Pass the download speed limit and proxy to the network thread.
    pub(crate) fn send_net_config(&mut self) {
        let proxy = Some(self.settings.proxy.trim().to_string()).filter(|p| !p.is_empty());
        // With the schedule taken into account: in its hours a separate speed may apply.
        let kb = crate::schedule::effective_limit_kb(&self.settings);
        self.sent_limit = Some(kb);
        let _ = self.tx.send(Cmd::NetConfig { limit_kbit: kb * 8, proxy, region: self.settings.download_cell });
    }
    /// Open the settings at a section.
    pub(crate) fn open_settings(&mut self, s: Sect) {
        self.close_extras(crate::View::Settings);
        self.settings_section = s;
        self.settings_search.clear();
        self.view = crate::View::Settings;
    }

    pub(crate) fn settings_contents(&mut self, ui: &mut egui::Ui, net: &NetState) {
        let side = egui::Frame::none().fill(theme::SIDEBAR()).inner_margin(egui::Margin::symmetric(8.0, 10.0));
        egui::SidePanel::left("settings_sections").resizable(false).exact_width(206.0).frame(side).show_inside(ui, |ui| {
            ui.add_space(2.0);
            ui.add(egui::Label::new(theme::spaced(&tr!("Настройки", "Settings").to_uppercase(), theme::semibold(15.0), theme::ACCENT(), 1.2)).selectable(false));
            ui.add_space(6.0);
            let w = ui.available_width();
            theme::search_field(ui, &mut self.settings_search, tr!("Поиск настройки", "Search settings"), w);
            ui.add_space(6.0);
            egui::ScrollArea::vertical().id_salt("settings_list").auto_shrink([false, false]).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                for s in Sect::ALL {
                    if s.group_start() {
                        theme::menu_sep(ui);
                    }
                    let on = self.settings_section == s && self.settings_search.trim().is_empty();
                    if theme::side_item(ui, on, s.title(), Some(s.icon())).clicked() {
                        self.settings_section = s;
                        self.settings_search.clear();
                    }
                }
            });
        });
        let q = self.settings_search.trim().to_lowercase();
        SEARCH.with(|s| *s.borrow_mut() = (q.clone(), None));
        let main = egui::Frame::none().fill(theme::BG()).inner_margin(egui::Margin { left: 20.0, right: 12.0, top: 8.0, bottom: 0.0 });
        egui::CentralPanel::default().frame(main).show_inside(ui, |ui| {
            egui::ScrollArea::vertical().id_salt(("settings", self.settings_section as u8, q.is_empty())).auto_shrink([false, false]).show(ui, |ui| {
                ui.set_max_width((ui.available_width() - 6.0).min(860.0));
                ui.spacing_mut().item_spacing.y = 6.0;
                if q.is_empty() {
                    let s = self.settings_section;
                    section_title(ui, s.title());
                    self.settings_part(ui, net, s);
                } else {
                    let top = ui.min_rect().height();
                    for s in Sect::ALL {
                        SEARCH.with(|x| x.borrow_mut().1 = Some(s.title()));
                        self.settings_part(ui, net, s);
                    }
                    if ui.min_rect().height() - top < 4.0 {
                        theme::empty(ui, theme::icon_search, tr!("Ничего не найдено", "Nothing found"), tr!("Попробуйте другое слово", "Try another word"));
                    }
                }
                ui.add_space(20.0);
            });
        });
        SEARCH.with(|s| *s.borrow_mut() = (String::new(), None));
    }

    fn settings_part(&mut self, ui: &mut egui::Ui, net: &NetState, s: Sect) {
        match s {
            Sect::Account => self.set_account(ui, net),
            Sect::Security => self.set_security(ui, net),
            Sect::Friends => {
                self.set_friends(ui);
                self.text_filter_pref(ui, net);
            }
            Sect::Notifications => {
                self.set_notifications(ui);
                self.steam_notif_settings(ui, net);
            }
            Sect::Interface => self.set_interface(ui),
            Sect::Store => {
                self.set_store(ui, net);
                self.store_prefs(ui, net);
            }
            Sect::Library => self.set_library(ui, net),
            Sect::Downloads => self.set_downloads(ui),
            Sect::Storage => self.set_storage(ui),
            Sect::Launch => self.set_launch(ui),
            Sect::Performance => self.set_performance(ui),
            Sect::Network => self.set_network(ui),
            Sect::Plugins => {
                if !searching() {
                    self.plugins_settings(ui);
                }
            }
            Sect::Experimental => self.set_experimental(ui),
            Sect::About => self.set_about(ui, net),
        }
    }

    fn set_account(&mut self, ui: &mut egui::Ui, net: &NetState) {
        let (Some(login), Some(me)) = (net.account.clone(), net.my_id) else {
            if !searching() {
                theme::empty(ui, theme::icon_person, tr!("Вы не вошли в Steam", "You are not signed in to Steam"), tr!("Войдите в аккаунт Steam, чтобы увидеть сведения о нем.", "Log in to your Steam account to see its details."));
            }
            return;
        };
        if !self.account_asked {
            self.account_asked = true;
            let _ = self.tx.send(Cmd::AccountInfo);
            if !net.profiles.contains_key(&me) {
                let _ = self.tx.send(Cmd::Social(crate::social::SocialCmd::Profile(me)));
            }
            let has_wallet = net.inv.lock().unwrap().wallet.as_ref().is_some_and(|w| w.is_ok());
            if !has_wallet {
                let _ = self.tx.send(Cmd::Inv(crate::invent::InvCmd::Wallet));
            }
        }
        let profile = net.profiles.get(&me).and_then(|p| p.as_ref().ok());
        let demo = crate::demo::on();
        let wallet = net.inv.lock().unwrap().wallet.clone();
        // The card of the account: picture, name, login, wallet, and what is done most.
        let name = profile.and_then(|p| p.persona_name.clone()).unwrap_or_else(|| login.clone());
        let (mut out, mut change, mut open) = (false, false, false);
        let mut buttons = |ui: &mut egui::Ui| {
            out |= ui.button(tr!("Выйти из аккаунта", "Sign out")).clicked();
            change |= ui.button(tr!("Сменить аккаунт...", "Change account...")).clicked();
            open |= ui.button(tr!("Профиль", "Profile")).clicked();
        };
        free(ui, |ui| {
            let wide = ui.available_width() > 560.0;
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(egui::vec2(64.0, 64.0), egui::Sense::hover());
                ui.painter().rect_filled(r, 2.0, theme::BUTTON());
                if let Some(u) = profile.and_then(|p| p.avatar_url.clone()).filter(|_| !demo) {
                    egui::Image::new(u.replace("_medium.jpg", "_full.jpg")).rounding(2.0).paint_quiet(ui, r);
                }
                ui.add_space(6.0);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.label(egui::RichText::new(if demo { "Vaporust".into() } else { crate::richtext::fix(ui, &name) }).font(theme::semibold(18.0)).color(egui::Color32::WHITE));
                    ui.label(egui::RichText::new(trf!("Логин: {}", "Login: {}", if demo { "vaporust" } else { &login })).color(theme::TEXT2));
                    match &wallet {
                        Some(Ok(w)) => {
                            ui.label(egui::RichText::new(trf!("Кошелек: {}", "Wallet: {}", if demo { "-".into() } else { crate::invent::money(w.balance_cents, w.currency) })).color(theme::TEXT2));
                        }
                        Some(Err(e)) => {
                            ui.weak(tr!("не удалось узнать", "could not find out")).on_hover_text(e);
                        }
                        None => {
                            crate::spin::spinner(ui);
                        }
                    }
                });
                if wide {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), &mut buttons);
                }
            });
            if !wide {
                ui.add_space(4.0);
                ui.horizontal_wrapped(&mut buttons);
            }
        });
        if out {
            let _ = self.tx.send(Cmd::Logout);
        }
        if change {
            self.accounts_open = true;
        }
        if open {
            self.open_profile(me, net);
        }
        // Demo mode (screenshots): made-up numbers.
        let shown = if demo { crate::social::STEAMID64_BASE + 12345678 } else { me };
        let copy_row = |ui: &mut egui::Ui, title: &str, desc: &str, v: String| {
            item(ui, title, desc, |ui| {
                ui.label(egui::RichText::new(&v).color(theme::TEXT2));
                if ui.button(tr!("Копировать", "Copy")).clicked() {
                    ui.ctx().copy_text(v.clone());
                }
            });
        };
        copy_row(ui, tr!("Код друга", "Friend code"), tr!("По нему вас найдут в «Добавить друга»", "People find you by it in \"Add a friend\""), shown.saturating_sub(crate::social::STEAMID64_BASE).to_string());
        copy_row(ui, "SteamID", "", shown.to_string());
        if let Some(c) = profile.and_then(|p| p.created) {
            info(ui, tr!("В Steam с", "On Steam since"), &crate::socialwin::fmt_date(c));
        }
        if let Some(country) = &net.ip_country {
            info(ui, tr!("Страна по подключению", "Country by connection"), country);
        }
        if profile.is_some_and(|p| p.is_limited) {
            item(ui, tr!("ограниченный аккаунт", "limited account"), tr!("Steam ограничивает аккаунты, на которых потрачено меньше 5 $: нельзя добавлять друзей, торговать и т.п.", "Steam limits accounts that spent less than $5: you cannot add friends, trade and so on."), |ui| {
                ui.colored_label(theme::WARN, "!");
            });
        }
        let own = net.owned.len();
        let fam = net.family.iter().filter(|f| !net.owned.iter().any(|o| o.app_id == f.app_id)).count();
        let mut t = trf!("{own} на аккаунте", "{own} on the account");
        if fam > 0 {
            t.push_str(&trf!(", еще {fam} в семейной библиотеке", ", {fam} more in the family library"));
        }
        t.push_str(&trf!(", установлено {}", ", {} installed", self.games.len()));
        item(ui, tr!("Игр", "Games"), &t, |ui| {
            if net.busy {
                crate::spin::spinner(ui);
            }
            if ui.add_enabled(!net.busy, egui::Button::new(tr!("Обновить", "Refresh"))).on_hover_text(tr!("Заново загрузить из Steam список купленных игр и время в игре (например, после покупки).", "Reload the list of owned games and playtime from Steam (for example after a purchase).")).clicked() {
                let _ = self.tx.send(Cmd::RefreshLibrary);
                self.account_asked = false;
                net.inv.lock().unwrap().wallet = None;
            }
        });

        // What Steam lets change only on its own site: payments, mail, account data.
        sub(ui, tr!("На сайте Steam", "On the Steam website"));
        free(ui, |ui| {
            ui.label(egui::RichText::new(tr!("Эти страницы откроются в браузере: деньги, почта и пароль меняются только там.", "These pages open in the browser: money, email and password are changed only there.")).size(12.0).color(theme::WEAK));
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 16.0;
                for (name, url) in [
                    (tr!("Пополнить кошелек", "Add funds to the wallet"), "https://store.steampowered.com/steamaccount/addfunds"),
                    (tr!("Подарочные карты", "Gift cards"), "https://store.steampowered.com/digitalgiftcards/"),
                    (tr!("Способы оплаты, почта и телефон", "Payment methods, email and phone"), "https://store.steampowered.com/account/"),
                    (tr!("Подписки", "Subscriptions"), "https://store.steampowered.com/account/subscriptions"),
                    (tr!("Cookie", "Cookies"), "https://store.steampowered.com/account/cookiepreferences/"),
                    (tr!("Итоги года", "Steam Replay"), "https://store.steampowered.com/replay"),
                    (tr!("Лаборатория Steam", "Steam Labs"), "https://store.steampowered.com/labs/"),
                    (tr!("Устройства Steam", "Steam Hardware"), "https://store.steampowered.com/hardware"),
                    (tr!("Данные аккаунта", "Account data"), "https://help.steampowered.com/accountdata"),
                    (tr!("Удалить аккаунт Steam", "Delete the Steam account"), "https://help.steampowered.com/wizard/HelpDeleteAccount"),
                ] {
                    if theme::text_link(ui, name).clicked() {
                        crate::util::open_url(ui.ctx(), url);
                    }
                }
            });
        });

        // Licenses and purchase history - like "Account details" in Steam (view only).
        sub(ui, tr!("Покупки", "Purchases"));
        free(ui, |ui| {
                    let lic = egui::CollapsingHeader::new(match &net.licenses {
                        Some(l) => trf!("Мои лицензии ({})", "My licenses ({})", l.len()),
                        None => tr!("Мои лицензии", "My licenses").to_string(),
                    })
                    .id_salt("licenses")
                    .show(ui, |ui| {
                        match &net.licenses {
                            None => {
                                crate::spin::spinner(ui);
                            }
                            Some(list) => {
                                crate::theme::search_field(ui, &mut self.lic_filter, tr!("поиск", "search"), 260.0);
                                let f = self.lic_filter.to_lowercase();
                                egui::ScrollArea::vertical().id_salt("lic_scroll").max_height(320.0).show(ui, |ui| {
                                    egui::Grid::new("lic_grid").num_columns(3).spacing([14.0, 3.0]).striped(true).show(ui, |ui| {
                                        for l in list.iter().filter(|l| f.is_empty() || l.name.to_lowercase().contains(&f)) {
                                            let when = chrono::DateTime::from_timestamp(l.date, 0)
                                                .map(|t| t.format("%d.%m.%Y").to_string())
                                                .unwrap_or_default();
                                            ui.weak(when);
                                            ui.label(&l.name);
                                            ui.weak(match l.method.as_str() {
                                                "Steam Store" => tr!("магазин Steam", "Steam store"),
                                                "Complimentary" => tr!("бесплатно", "free"),
                                                "Gift/Guest Pass" => tr!("подарок", "gift"),
                                                "Retail" => tr!("ключ", "key"),
                                                other => other,
                                            });
                                            ui.end_row();
                                        }
                                    });
                                });
                            }
                        }
                    });
                    if lic.fully_open() && net.licenses.is_none() && !self.licenses_asked {
                        self.licenses_asked = true;
                        let _ = self.tx.send(Cmd::Licenses);
                    }
        });
    }

    fn set_security(&mut self, ui: &mut egui::Ui, net: &NetState) {
        match net.session_saved {
            Some(true) => item(ui, tr!("Сохраненный вход", "Saved login"), tr!("Ключ шифрования хранится в диспетчере учетных данных Windows и доступен только вашему пользователю Windows.", "The encryption key is kept in the Windows Credential Manager and is available only to your Windows user."), |ui| {
                ui.colored_label(theme::GOOD, tr!("зашифрован", "encrypted"));
            }),
            Some(false) => item(ui, tr!("Сохраненный вход", "Saved login"), tr!("Хранилище ключей Windows недоступно, а без него вход не зашифровать. При следующем запуске войти придется заново.", "The Windows key storage is unavailable, and without it the login cannot be encrypted. You will have to log in again at the next start."), |ui| {
                ui.colored_label(theme::WARN, tr!("не сохранен", "not saved"));
            }),
            None => {}
        }
        if net.account.is_none() {
            return;
        }
        // Steam Guard, authenticator, phone and when the password / email changed (Steam's Credentials
        // service, read only; changing them is on the Steam website). Asked once the section is open.
        if !searching() && !self.security_asked {
            self.security_asked = true;
            let _ = self.tx.send(Cmd::Security);
            let _ = self.tx.send(Cmd::Sessions);
        }
        let since = |t: u64| if t > 0 { trf!("с {}", "since {}", crate::socialwin::fmt_date(t)) } else { String::new() };
        let state = |ui: &mut egui::Ui, on: bool| {
            ui.colored_label(if on { theme::GOOD } else { theme::WARN }, if on { tr!("включен", "on") } else { tr!("выключен", "off") });
        };
        match &net.security {
            None => {
                if !searching() {
                    crate::spin::spinner(ui);
                }
            }
            Some(Err(e)) => free(ui, |ui| {
                ui.weak(trf!("Не удалось узнать: {e}", "Could not find out: {e}"));
            }),
            Some(Ok(s)) => {
                item(ui, "Steam Guard", &since(s.guard_since), |ui| state(ui, s.guard));
                item(ui, tr!("Мобильный аутентификатор", "Mobile authenticator"), &since(s.authenticator_since), |ui| state(ui, s.authenticator));
                info(ui, tr!("Телефон", "Phone"), if s.phone { tr!("привязан и подтвержден", "added and verified") } else { tr!("не привязан", "not added") });
                if s.password_changed > 0 {
                    info(ui, tr!("Пароль менялся", "Password changed"), &crate::socialwin::fmt_date(s.password_changed));
                }
                if s.email_changed > 0 {
                    info(ui, tr!("Почта менялась", "Email changed"), &crate::socialwin::fmt_date(s.email_changed));
                }
            }
        }
        item(ui, tr!("Пароль, почта, Steam Guard", "Password, email, Steam Guard"), tr!("Их меняют только на сайте Steam: пароль нельзя вводить в сторонних программах.", "They are changed only on the Steam website: never type your password for that into other programs."), |ui| {
            if ui.button(tr!("Открыть сайт", "Open the website")).clicked() {
                crate::util::open_url(ui.ctx(), "https://store.steampowered.com/account/");
            }
        });
        sub(ui, tr!("Где выполнен вход", "Where you are logged in"));
        free(ui, |ui| {
            match &net.sessions {
                None => {
                    crate::spin::spinner(ui);
                }
                Some(Err(e)) => {
                    ui.weak(trf!("Не удалось узнать: {e}", "Could not find out: {e}"));
                }
                Some(Ok(list)) => {
                    let row_h = 34.0;
                    for s in list {
                        let (r, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), row_h), egui::Sense::hover());
                        let p = ui.painter_at(r);
                        let font = egui::FontId::proportional(13.0);
                        let small = egui::FontId::proportional(11.5);
                        // A browser signs in with its whole user agent line: "Chrome, Windows" says the same.
                        let mut job = egui::text::LayoutJob::simple_singleline(device_name(&s.name), font, theme::TEXT);
                        job.wrap = egui::text::TextWrapping::truncate_at_width((r.width() - 130.0).max(60.0));
                        let g = p.layout_job(job);
                        p.galley(r.left_top() + egui::vec2(0.0, 2.0), g, theme::TEXT);
                        p.text(r.left_bottom() - egui::vec2(0.0, 1.0), egui::Align2::LEFT_BOTTOM, &s.kind, small.clone(), theme::WEAK);
                        let last = if s.last_time > 0 { crate::socialwin::fmt_date(s.last_time) } else { String::new() };
                        p.text(r.right_top() + egui::vec2(0.0, 2.0), egui::Align2::RIGHT_TOP, if s.logged_in { tr!("вход активен", "signed in") } else { &last }, egui::FontId::proportional(12.0), if s.logged_in { theme::GOOD } else { theme::TEXT2 });
                        p.text(r.right_bottom() - egui::vec2(0.0, 1.0), egui::Align2::RIGHT_BOTTOM, &s.last_place, small, theme::WEAK);
                        if s.first_time > 0 {
                            resp.on_hover_text(trf!("Впервые: {}", "First seen: {}", crate::socialwin::fmt_date(s.first_time)));
                        }
                    }
                }
            }
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(egui::RichText::new(tr!("Незнакомое устройство - смените пароль и выйдите на всех устройствах на сайте Steam.", "An unfamiliar device - change the password and log out on all devices on the Steam website.")).size(12.0).color(theme::WEAK));
                if theme::text_link(ui, tr!("Управление на сайте", "Manage on the website")).clicked() {
                    crate::util::open_url(ui.ctx(), "https://store.steampowered.com/account/authorizeddevices");
                }
            });
        });
    }

    fn set_friends(&mut self, ui: &mut egui::Ui) {
        item(ui, tr!("Статус", "Status"), tr!("Каким вас видят друзья, пока Vaporust открыт", "How friends see you while Vaporust is open"), |ui| {
            let before = self.settings.persona;
            egui::ComboBox::from_id_salt("set_persona").width(170.0).selected_text(crate::settings::persona_label(before)).show_ui(ui, |ui| {
                for (state, label) in crate::settings::PERSONAS() {
                    ui.selectable_value(&mut self.settings.persona, state, label);
                }
            });
            if self.settings.persona != before {
                let _ = self.tx.send(Cmd::SetPersona(self.settings.persona));
            }
        });
        item(ui, tr!("Список друзей", "Friends list"), tr!(
                        "Отдельное окно друзей, как в Steam, можно двигать и держать на другом мониторе; справа список занимает часть главного окна. Чат открывается отдельным окном или, если отмечено ниже, в окне друзей.",
                        "A separate friends window, as in Steam, can be moved and kept on another monitor; on the right the list takes part of the main window. The chat opens in its own window or, if ticked below, in the friends window."
                    ), |ui| {
            segment(ui, &mut self.settings.friends_window, &[(false, tr!("В главном окне", "In the main window")), (true, tr!("Отдельным окном", "In a separate window"))]);
        });
        on_off(ui, tr!("Компактный список друзей", "Compact friends list"), tr!("Одна строка на друга: имя и рядом игра или статус. Помещается вдвое больше друзей.", "One line per friend: the name with the game or status beside it. Twice as many friends fit."), &mut self.settings.friends_compact);
        if self.settings.friends_window {
            on_off(ui, tr!("Чат в окне друзей", "Chat in the friends window"), tr!("В том же окне, рядом со списком друзей (как в Steam)", "In the same window, beside the friends list (as in Steam)"), &mut self.settings.chat_docked);
        }
        item(ui, tr!("Друзья и чат поверх игры", "Friends and chat over a game"), tr!("Клавиши покажут список друзей и чат поверх игры в оконном или безрамочном режиме; повторное нажатие или Esc уберет их. В саму игру ничего не внедряется.", "The keys show the friends list and the chat over a game in windowed or borderless mode; pressing again or Esc hides them. Nothing is injected into the game."), |ui| {
            egui::ComboBox::from_id_salt("set_overlay").width(170.0).selected_text(crate::overlay::KEYS[(self.settings.overlay_key as usize).min(4)].0()).show_ui(ui, |ui| {
                for (i, k) in crate::overlay::KEYS.iter().enumerate() {
                    ui.selectable_value(&mut self.settings.overlay_key, i as u8, k.0());
                }
            });
        });
        if crate::overlay::failed() {
            ui.label(egui::RichText::new(tr!("Эти клавиши занимает другая программа: выберите другие.", "Another program uses these keys: choose others.")).size(12.5).color(theme::WARN));
        }
        on_off(ui, tr!("Анимации в чате", "Chat animations"), tr!("Без анимаций стикеры и GIF показываются первым кадром, эффекты чата сами не запускаются. Меньше работы видеокарте.", "Without animations stickers and GIFs show their first frame, chat effects do not start by themselves. Less work for the graphics card."), &mut self.settings.animations);
        on_off(ui, tr!("Эффекты чата от друзей", "Chat effects from friends"), tr!("Шарики, снег, салют и другие. Если выключить, эффект запускается только щелчком в переписке.", "Balloons, snow, fireworks and others. If off, an effect starts only by a click in the conversation."), &mut self.settings.room_effects);
        on_off(ui, tr!("Показывать картинки в чате", "Show pictures in the chat"), tr!("Если выключить, картинка появится после щелчка по ней.", "If off, a picture appears after a click on it."), &mut self.settings.chat_pictures);
        item(ui, tr!("Уведомления", "Notifications"), tr!("О сообщениях, играх друзей и их появлении в сети", "About messages, friends' games and friends coming online"), |ui| {
            if ui.button(tr!("Открыть", "Open")).clicked() {
                self.settings_section = Sect::Notifications;
                self.settings_search.clear();
            }
        });
    }

    fn set_notifications(&mut self, ui: &mut egui::Ui) {
        on_off(ui, tr!("Показывать уведомления", "Show notifications"), tr!("Небольшие карточки в правом нижнем углу экрана на 6 секунд (пока над карточкой мышь - не \
                     исчезают). Щелчок открывает чат с другом или страницу игры, крестик - закрыть. У каждого вида \
                     свой звук. Работают и когда Vaporust свернут в трей.", "Small cards in the lower right corner of the screen for 6 seconds (they stay while the mouse is over a card). A click opens the chat with the friend or the game page, the cross closes it. Each kind has its own sound. They work when Vaporust is in the tray too."), &mut self.settings.notify_on);
        item(ui, tr!("Проверка", "Test"), tr!("Показать пробное уведомление", "Show a test notification"), |ui| {
            if ui.button(tr!("Проверить", "Test")) .clicked() {
                crate::popup::push(crate::popup::Kind::Info, "Vaporust", tr!("Так будут выглядеть уведомления.", "This is how notifications will look."));
            }
        });
        item(ui, tr!("Набор звуков", "Sound set"), tr!("У каждого вида уведомлений своя короткая мелодия. Щелчок по набору сразу дает его послушать", "Every kind of notification has its own short tune. A click on a set plays it"), |ui| {
            for (i, name) in crate::popup::sound::names().into_iter().enumerate() {
                if ui.selectable_label(self.settings.notify_voice as usize == i, name).clicked() {
                    self.settings.notify_voice = i as u8;
                    crate::popup::sound::choose(i);
                    std::thread::spawn(|| {
                        use crate::popup::Kind;
                        for k in [Kind::Message(0), Kind::FriendGame(0), Kind::Download(0)] {
                            crate::popup::sound::play(k);
                            std::thread::sleep(std::time::Duration::from_millis(900));
                        }
                    });
                }
            }
        });
        if searching() {
            return;
        }
        // The table of Steam's notification settings: what to report, a card, a sound.
        let on = self.settings.notify_on;
        let s = &mut self.settings;
        ui.add_space(8.0);
        ui.add_enabled_ui(on, |ui| {
            let (c1, c2) = (190.0, 90.0);
            let head = |ui: &mut egui::Ui| {
                let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 20.0), egui::Sense::hover());
                let f = theme::semibold(11.5);
                ui.painter().text(egui::pos2(r.right() - c1, r.center().y), egui::Align2::CENTER_CENTER, tr!("ПОКАЗАТЬ", "SHOW"), f.clone(), theme::SECTION);
                ui.painter().text(egui::pos2(r.right() - c2 + 30.0, r.center().y), egui::Align2::CENTER_CENTER, tr!("ЗВУК", "SOUND"), f, theme::SECTION);
            };
            head(ui);
            let sound = &mut s.notify_sound;
            let mute = &mut s.notify_mute;
            let rows: [(&str, &mut bool, u32); 7] = [
                (tr!("Новое сообщение", "New message"), &mut s.notify_msg, 0),
                (tr!("Друг зашел в игру", "A friend started a game"), &mut s.notify_friend_game, 1),
                (tr!("Друг появился в сети", "A friend came online"), &mut s.notify_friend_online, 2),
                (tr!("Скидка на игру из списка желаемого", "A discount on a wishlist game"), &mut s.notify_wishlist, 3),
                (tr!("Раздача платной игры", "A paid game is given away"), &mut s.notify_free, 6),
                (tr!("Игра скачана", "Game downloaded"), &mut s.notify_download, 4),
                (tr!("Уведомления Steam (подарки, предметы, обмены)", "Steam notifications (gifts, items, trades)"), &mut s.notify_steam, 5),
            ];
            for (text, show, bit) in rows {
                let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 36.0), egui::Sense::hover());
                ui.painter().rect_filled(r, 3.0, theme::lerp_color(theme::BG(), theme::CARD(), 0.7));
                ui.painter().text(r.left_center() + egui::vec2(12.0, 0.0), egui::Align2::LEFT_CENTER, text, egui::FontId::proportional(14.0), theme::TEXT);
                let at = |x: f32| egui::Rect::from_center_size(egui::pos2(x, r.center().y), egui::vec2(34.0, 18.0));
                let mut a = ui.new_child(egui::UiBuilder::new().id_salt((bit, 0)).max_rect(at(r.right() - c1)));
                theme::toggle(&mut a, show);
                let mut b = ui.new_child(egui::UiBuilder::new().id_salt((bit, 1)).max_rect(at(r.right() - c2 + 30.0)));
                let mut snd = *sound && *mute & (1 << bit) == 0;
                b.add_enabled_ui(*show, |ui| {
                    if theme::toggle(ui, &mut snd).changed() {
                        // The first sound turned on after "all off": only this kind sounds.
                        if snd && !*sound {
                            *sound = true;
                            *mute = 0x3f;
                        }
                        if snd {
                            *mute &= !(1 << bit);
                        } else {
                            *mute |= 1 << bit;
                        }
                    }
                });
            }
        });
        ui.add_space(4.0);
        ui.add(egui::Label::new(egui::RichText::new(tr!("О сообщении - если не открыт чат именно с этим другом. Скидки проверяются при входе и раз в 6 часов, о каждой скидке - один раз.", "About a message - unless the chat with exactly this friend is open. Discounts are checked at login and every 6 hours, about each discount - once.")).size(12.0).color(theme::WEAK)).wrap());
    }

    fn set_interface(&mut self, ui: &mut egui::Ui) {
        item(ui, tr!("Язык интерфейса", "Interface language"), tr!(
                        "Меняется сразу. Тексты Steam (описания, новости) приходят на выбранном языке после обновления раздела.",
                        "Changes right away. Steam texts (descriptions, news) come in the chosen language after the section reloads."
                    ), |ui| {
                    // Language names are written in their own language: easy to find even in an unknown one.
                    let auto = tr!("Как в Windows", "As in Windows");
                    let langs = crate::lang::all();
                    let current = langs.iter().find(|l| l.code == self.settings.language).map(|l| l.name.as_str()).unwrap_or(auto);
                    egui::ComboBox::from_id_salt("settings_lang").selected_text(current).show_ui(ui, |ui| {
                        if ui.selectable_label(self.settings.language.is_empty(), auto).clicked() {
                            self.settings.language.clear();
                            crate::lang::set_code(crate::lang::resolve(""));
                        }
                        for l in langs {
                            if ui.selectable_label(self.settings.language == l.code, &l.name).clicked() {
                                self.settings.language = l.code.clone();
                                crate::lang::set_code(&l.code);
                            }
                        }
                    });
                    if ui.small_button(tr!("Папка переводов", "Translations folder")).on_hover_text(tr!("Свой перевод: файл <код>.tsv в этой папке (образец - lang/template.tsv на GitHub). Появится в списке после перезапуска.", "Your own translation: a <code>.tsv file in this folder (sample: lang/template.tsv on GitHub). It shows in the list after a restart.")).clicked() {
                        if let Some(d) = crate::portable::data_dir().map(|d| d.join("lang")) {
                            let _ = std::fs::create_dir_all(&d);
                            crate::local::open_folder(&d);
                        }
                    }
        });
        let mut changed = false;
        item(ui, tr!("Тема", "Theme"), "", |ui| {
            let mut cur = if self.settings.theme.is_empty() { "steam".to_string() } else { self.settings.theme.clone() };
            let list = theme::THEMES();
            let opts: Vec<(String, &str)> = list.iter().map(|(id, n)| (id.to_string(), *n)).collect();
            if segment(ui, &mut cur, &opts) {
                self.settings.theme = cur;
                changed = true;
            }
        });
        item(ui, tr!("Акцент", "Accent"), tr!("Цвет выбранных пунктов, ссылок и полос загрузки", "The color of selected items, links and progress bars"), |ui| {
                    for (id, c) in crate::theme::ACCENTS {
                        let (r, resp) = ui.allocate_exact_size(egui::vec2(20.0, 20.0), egui::Sense::click());
                        let col = egui::Color32::from_rgb(c[0], c[1], c[2]);
                        ui.painter().rect_filled(r.shrink(2.0), 3.0, col);
                        let on = self.settings.accent == id || (self.settings.accent.is_empty() && id == "blue");
                        if on {
                            ui.painter().rect_stroke(r, 4.0, egui::Stroke::new(2.0_f32, egui::Color32::WHITE));
                        }
                        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                            self.settings.accent = id.to_string();
                            changed = true;
                        }
                    }
        });
        if changed {
            theme::set_palette(&self.settings.theme, &self.settings.accent);
            theme::apply(ui.ctx());
        }
        item(ui, tr!("Масштаб интерфейса", "Interface scale"), tr!("Размер текста и кнопок во всех окнах. Также Ctrl+плюс / Ctrl+минус, Ctrl+0 - вернуть 100%.", "Size of text and buttons in all windows. Also Ctrl+plus / Ctrl+minus, Ctrl+0 - back to 100%."), |ui| {
            let mut v = SCALES.iter().position(|v| (v - self.settings.ui_scale).abs() < 0.01).unwrap_or(2);
            if segment(ui, &mut v, &[(0, "75%"), (1, "90%"), (2, "100%"), (3, "110%"), (4, "125%"), (5, "150%"), (6, "200%")]) {
                self.settings.ui_scale = SCALES[v];
            }
        });
        item(ui, tr!("Значок программы", "Program icon"), tr!(
                        "Значок окна и панели задач меняется сразу. У самого файла vaporust.exe и ярлыков остается обычный значок.",
                        "The window and taskbar icon change at once. The vaporust.exe file and shortcuts keep the usual icon."
                    ), |ui| {
            let names = crate::icons::style_names();
            let opts: Vec<(u8, &str)> = names.iter().enumerate().map(|(i, n)| (i as u8, *n)).collect();
            if segment(ui, &mut self.settings.app_icon, &opts) {
                crate::icons::set_style(self.settings.app_icon);
                tray::refresh();
                let hwnd = crate::notify::main_hwnd();
                if hwnd != 0 {
                    crate::icons::set_taskbar_icon(hwnd);
                }
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Icon(Some(crate::icons::icon(crate::icons::Kind::Launcher))));
            }
        });
        if on_off(ui, tr!("Скрыть магазин, сообщество, профиль и друзей", "Hide the store, community, profile and friends"), tr!(
                        "Для слабого ПК: остаются библиотека, запуск, загрузки и настройки, включается легкий режим. Сообщения друзей по-прежнему приходят уведомлениями. Настройки - в меню «Vaporust».",
                        "For a weak PC: the library, launching, downloads and settings stay, light mode turns on. Friends' messages still arrive as notifications. Settings are in the \"Vaporust\" menu."
                    ), &mut self.settings.games_only) && self.settings.games_only {
            // A weak PC: less background work together with the simpler interface.
            self.settings.light_mode = true;
            self.settings.animations = false;
            self.settings.economy = true;
            self.settings.trim_memory = true;
        }

        sub(ui, tr!("Запуск и окно", "Startup and window"));
        item(ui, tr!("При запуске открывать", "Open at startup"), tr!("Библиотека на весь экран для геймпада. При запуске в трей не открывается.", "The full-screen library for a controller. Not opened when starting in the tray."), |ui| {
            segment(ui, &mut self.settings.start_view, &[(0, tr!("Библиотеку", "Library")), (1, tr!("Магазин", "Store")), (2, "Big Picture")]);
        });
        let mut auto = *self.autostart_on.get_or_insert_with(crate::autostart::enabled);
        if on_off(ui, tr!("Запускать вместе с Windows (сразу в трей)", "Start with Windows (straight to the tray)"), tr!("Удобно для уведомлений и расписания загрузок. Если перенесете vaporust.exe в другую папку - \
                     включите галочку заново.", "Handy for notifications and the download schedule. If you move vaporust.exe to another folder, turn the checkbox on again."), &mut auto) {
            match crate::autostart::set(auto) {
                Ok(()) => self.autostart_on = Some(auto),
                Err(e) => {
                    self.autostart_on = None;
                    crate::popup::push(crate::popup::Kind::Info, "Vaporust", e);
                }
            }
        }
        let mut tray_on = tray::close_to_tray();
        if on_off(ui, tr!("Крестик окна сворачивает Vaporust в трей", "The window close button minimizes Vaporust to the tray"), tr!("Чат продолжает работать. Вернуть - щелчок по иконке у часов, выйти - правый щелчок -> «Выход».", "Chat keeps working. To bring it back - click the icon near the clock, to quit - right click -> \"Exit\"."), &mut tray_on) {
            tray::set_close_to_tray(tray_on);
        }
        on_off(ui, tr!("Запоминать размер и положение окна", "Remember the window size and position"), tr!("Окно откроется там же и такого же размера, как при закрытии. Если тот монитор отключен или окно не помещается, - обычное окно посередине экрана.", "The window opens in the same place and size as when it was closed. If that monitor is disconnected or the window does not fit - a normal window in the middle of the screen."), &mut self.settings.remember_window);
        item(ui, tr!("Рамка окон", "Window frame"), tr!("Своя рамка - темный заголовок в стиле программы. Обычная - стандартная рамка Windows. Меняется сразу.", "Own frame - a dark title bar in the program's style. Normal - the standard Windows frame. Changes right away."), |ui| {
            segment(ui, &mut self.settings.system_frame, &[(false, tr!("Своя (Vaporust)", "Own (Vaporust)")), (true, tr!("Обычная Windows", "Normal Windows"))]);
        });
    }

    fn set_store(&mut self, ui: &mut egui::Ui, net: &NetState) {
        item(ui, tr!("Регион цен", "Price region"), tr!("Цены в магазине показываются для этого региона. По умолчанию - регион вашего кошелька Steam. Выбор запоминается отдельно для каждого аккаунта.", "Store prices are shown for this region. By default - the region of your Steam wallet. The choice is remembered for each account separately."), |ui| {
                    let current = net.store.lock().unwrap().country.clone();
                    let mut picked = None;
                    let name = crate::store::COUNTRIES().iter().find(|(c, _)| *c == current).map_or_else(|| current.clone(), |(_, n)| n.to_string());
                    let by_hand = net.my_id.is_some_and(|id| self.settings.store_countries.contains_key(&id));
                    let label = match (by_hand, name.is_empty()) {
                        (true, _) => name,
                        (false, true) => tr!("как у кошелька", "as the wallet").into(),
                        (false, false) => trf!("как у кошелька ({name})", "as the wallet ({name})"),
                    };
                    egui::ComboBox::from_id_salt("settings_country").selected_text(label).width(220.0).show_ui(ui, |ui| {
                        if ui.selectable_label(!by_hand, tr!("как у кошелька", "as the wallet")).clicked() && by_hand {
                            picked = Some(String::new());
                        }
                        for &(cc, name) in crate::store::COUNTRIES().iter() {
                            if ui.selectable_label(by_hand && current == cc, name).clicked() {
                                picked = Some(cc.to_string());
                            }
                        }
                    });
                    if let (Some(cc), Some(id)) = (picked, net.my_id) {
                        if cc.is_empty() {
                            self.settings.store_countries.remove(&id);
                        } else {
                            self.settings.store_countries.insert(id, cc.clone());
                        }
                        let _ = self.tx.send(Cmd::Store(crate::store::StoreCmd::Country(cc)));
                        // Prices of the shown lists are asked again in the new region.
                        self.store_win = None;
                    }
        });
        let mut ask = !self.settings.mature_ok;
        if on_off(ui, tr!("Спрашивать перед страницей 18+", "Ask before opening mature content"), "", &mut ask) {
            self.settings.mature_ok = !ask;
        }
        on_off(ui, tr!("Смотреть трейлеры в Vaporust", "Watch trailers in Vaporust"), tr!("Трейлер играет прямо на странице игры, видео декодирует сама Windows. Если выключить - откроется в браузере.", "The trailer plays right on the game page, Windows itself decodes the video. Turned off, it opens in the browser."), &mut self.settings.trailer_in_app);
        if self.settings.trailer_in_app {
            on_off(ui, tr!("Автовоспроизведение", "Autoplay videos"), tr!("Трейлер начинается сам, когда открывается страница игры. В легком режиме - только по щелчку.", "The trailer starts by itself when a game page opens. In the light mode - only on a click."), &mut self.settings.trailer_autoplay);
        }
        item(ui, tr!("История цен", "Price history"), tr!(
                        "Свой бесплатный ключ IsThereAnyDeal: на странице игры появится история цен в Steam. Ключ хранится только на этом ПК и уходит только на isthereanydeal.com.",
                        "Your own free IsThereAnyDeal key: game pages then show the Steam price history. The key stays on this PC and is sent only to isthereanydeal.com."
                    ), |ui| {
                    ui.add(egui::TextEdit::singleline(&mut self.settings.itad_key).hint_text(tr!("ключ IsThereAnyDeal", "IsThereAnyDeal key")).password(true).desired_width(260.0));
                    if crate::theme::text_link(ui, tr!("Получить ключ", "Get a key")).clicked() {
                        crate::util::open_url(ui.ctx(), "https://isthereanydeal.com/apps/my/");
                    }
        });
        sub(ui, tr!("Торговая площадка", "Community Market"));
        // Quick sell on the market: how much cheaper than the lowest listing.
        let (cur, step) = match &net.inv.lock().unwrap().wallet {
            Some(Ok(w)) => (w.currency, w.fee_rules.map(|r| r.currency_increment).unwrap_or(1)),
            _ => (1, 1),
        };
        item(
            ui,
            tr!("Быстрая продажа: дешевле самого дешевого лота на", "Quick sale: cheaper than the cheapest listing by"),
            &trf!(
                            "0 - на один шаг цены вашей валюты ({}). Меньше шага Steam не разрешит: сумма округлится вверх до шага.", "0 - by one price step of your currency ({}). Steam does not allow less than a step: the amount is rounded up to the step.",
                            crate::invent::money(step, cur)
                        ),
            |ui| {
                let mut v = self.settings.quick_undercut as f64 / 100.0;
                if ui.add(egui::DragValue::new(&mut v).range(0.0..=100000.0).speed(0.05).fixed_decimals(2)).changed() {
                    self.settings.quick_undercut = (v * 100.0).round() as i64;
                }
            },
        );
    }

    fn set_library(&mut self, ui: &mut egui::Ui, net: &NetState) {
        item(ui, tr!("Вид", "View"), tr!("Плитка - обложки игр, таблица - компактные строки.", "Grid - game covers, table - compact rows."), |ui| {
            segment(ui, &mut self.settings.view, &[(settings::View::Grid, tr!("Плитка", "Grid")), (settings::View::List, tr!("Таблица", "Table"))]);
        });
        on_off(ui, tr!("Показывать «Что нового» (новости своих игр) на главной", "Show \"What's new\" (news of your games) on the home page"), "", &mut self.settings.whats_new);
        let less = self.settings.news_less.len();
        if less > 0 {
            item(ui, tr!("Скрытые новости игр", "Hidden news of games"), &trf!("Игр, чьи новости не показываются в «Что нового»: {less}", "Games whose news are not shown in \"What's new\": {less}"), |ui| {
                if ui.button(tr!("Показывать все", "Show all")).clicked() {
                    self.settings.news_less.clear();
                }
            });
        }
        item(ui, tr!("Размер обложек", "Cover size"), tr!("Для вида плиткой", "For the grid view"), |ui| {
            segment(ui, &mut self.settings.cover_size, &[(0, tr!("Мелкие", "Small")), (1, tr!("Обычные", "Normal")), (2, tr!("Крупные", "Large"))]);
        });
        on_off(ui, tr!("Обложки, фоны и значки игр в библиотеке", "Covers, backgrounds and game icons in the library"), tr!("Без обложек библиотека - простой список, а у страницы игры нет большого фона. Так меньше всего памяти.", "Without covers the library is a simple list, and the game page has no big background. This uses the least memory."), &mut self.settings.covers);
        let n = net.family.len();
        let mut d = tr!("Игры, которыми с вами делятся члены семьи Steam. Их можно установить и запустить, но только \
                     пока в них не играет кто-то другой из семьи. Отдельно их можно открыть пунктом «Семейная \
                     библиотека» в списке коллекций.", "Games shared with you by Steam Family members. You can install and play them, but only while nobody else in the family plays them. They can be opened separately with \"Family library\" in the collection list.").to_string();
        if n > 0 {
            d = format!("{} {d}", trf!("доступно игр: {n}", "games available: {n}"));
        }
        on_off(ui, tr!("Показывать игры семьи в «Все игры»", "Show family games in \"All games\""), &d, &mut self.settings.show_family);
        on_off(ui, tr!("Добавлять сторонние игры и в Steam", "Add non-Steam games to Steam too"), tr!("Новая сторонняя игра появится и в настоящем Steam (если Steam открыт - после его закрытия).", "A new non-Steam game also appears in the real Steam (if Steam is open - after it closes)."), &mut self.settings.custom_to_steam);
        let done = self.export_note.clone();
        item(ui, tr!("Сохранить в таблицу (CSV)", "Save to a table (CSV)"), done.as_deref().unwrap_or(tr!("Все игры: установлена ли, размер, часы, коллекции - для Excel", "All games: installed or not, size, hours, collections - for Excel")), |ui| {
            if ui.button(tr!("Сохранить...", "Save...")).clicked() {
                if let Some(m) = self.export_library(net) {
                    self.export_note = Some(m);
                }
            }
        });
    }

    fn set_downloads(&mut self, ui: &mut egui::Ui) {
        let cur = self.settings.download_cell;
        item(ui, tr!("Регион загрузки", "Download region"), tr!("С каких серверов Steam скачивать игры. «Как в Steam» - регион, выбранный в настройках Steam. Если загрузка медленная, выберите ближайший город.", "Which Steam servers to download games from. \"As in Steam\" - the region chosen in Steam settings. If downloads are slow, choose the nearest city."), |ui| {
                    use steam::core::regions::{by_id, REGIONS};
                    let label = |c: u32| -> String {
                        match by_id(c) {
                            Some(r) => r.name(),
                            None if c == 0 => tr!("Автоматически", "Automatic").into(),
                            None => trf!("Регион №{c}", "Region No. {c}"),
                        }
                    };
                    egui::ComboBox::from_id_salt("download_region").width(260.0).selected_text(label(cur)).show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.settings.download_cell, 0, tr!("Автоматически", "Automatic"));
                        // Read from Steam's config.vdf only while the list is open.
                        if let Some(c) = self.steam.as_ref().and_then(|s| crate::local::steam_cell_override(&s.dir)) {
                            ui.selectable_value(&mut self.settings.download_cell, c, trf!("Как в Steam ({})", "As in Steam ({})", label(c)));
                        }
                        ui.separator();
                        for r in REGIONS {
                            ui.selectable_value(&mut self.settings.download_cell, r.id, r.name());
                        }
                    });
        });
        if self.settings.download_cell != cur {
            self.send_net_config();
        }
        let mut apply = false;
        item(ui, tr!("Ограничить скорость до", "Limit speed to"), tr!("Пусто или 0 - без ограничения. Действует сразу, даже на идущую загрузку. Только для загрузок \
                     через Vaporust (установка, откат); Steam при обновлении игр качает по своим настройкам.", "Empty or 0 - no limit. Applies right away, even to a running download. Only for downloads through Vaporust (install, rollback); Steam downloads game updates by its own settings."), |ui| {
            apply |= limit_field(ui, &mut self.limit_text, &mut self.settings.download_limit_kb);
        });
        item(ui, tr!("Обновление игр", "Game updates"), tr!("Без Steam - Vaporust сам скачивает обновления, файлы другого языка или беты (выбранных в \
                     «Свойствах»); Steam не запускается - легче для старого ПК. Настройки игры сохраняются. \
                     Через Steam - как раньше: скрытый Steam обновит игру и закроется.", "Without Steam - Vaporust downloads updates, files of another language or beta (chosen in \"Properties\") itself; Steam is not started - lighter for an old PC. Game settings are kept. Via Steam - as before: a hidden Steam updates the game and closes."), |ui| {
            segment(ui, &mut self.settings.update_via_steam, &[(false, tr!("Без Steam", "Without Steam")), (true, tr!("Через Steam", "Via Steam"))]);
        });
        on_off(ui, tr!("Продолжать прерванные загрузки", "Resume interrupted downloads"), tr!("Если Vaporust закрыли посреди загрузки, при следующем запуске она продолжится с того же \
                     места (без галочки - встанет в очередь на паузе). Загрузка, оборванная пропажей связи, \
                     продолжится, когда Steam снова будет доступен.", "If Vaporust was closed mid-download, it continues from the same place at the next start (unchecked - it is queued and paused). A download cut off by a lost connection continues when Steam is available again."), &mut self.settings.resume_downloads);
        on_off(ui, tr!("Качать новые игры, даже когда Steam открыт", "Download new games even while Steam is open"), tr!("Игра качается во временную папку VaporustStaging внутри библиотеки (Steam ее не видит) и переносится в библиотеку, когда докачается. Начатые раньше в самой библиотеке ждут закрытия Steam.", "The game downloads into a temporary VaporustStaging folder inside the library (Steam does not see it) and is moved to the library when finished. Downloads started earlier in the library itself wait for Steam to close."), &mut self.settings.download_with_steam);

        sub(ui, tr!("Расписание загрузок", "Download schedule"));
        item(ui, tr!("Часы", "Hours"), tr!("Например, с 01:00 до 07:00. «Качать только в эти часы»: в другое время очередь ждет, а начатая \
                     загрузка встает на паузу и сама продолжится в начале этих часов. «Скорость»: например, ночью \
                     без ограничения (пусто), а днем - по полю выше. Vaporust должен быть запущен (можно в трее). \
                     Если «с» и «до» совпадают - круглые сутки.", "For example, from 01:00 to 07:00. \"Download only during these hours\": at other times the queue waits, and a started download pauses and continues by itself when these hours begin. \"Speed\": for example, unlimited at night (empty) and by the field above during the day. Vaporust must be running (the tray is fine). If \"from\" and \"to\" are equal - all day."), |ui| {
                    ui.label(tr!("с", "from"));
                    apply |= hour_box(ui, "sched_from", &mut self.settings.sched_from);
                    ui.label(tr!("до", "to"));
                    apply |= hour_box(ui, "sched_to", &mut self.settings.sched_to);
                    if crate::schedule::window_now(&self.settings) {
                        ui.weak(tr!("(сейчас эти часы)", "(it is these hours now)"));
                    }
        });
        on_off(ui, tr!("Качать только в эти часы", "Download only during these hours"), "", &mut self.settings.sched_only);
        item(ui, tr!("Своя скорость в эти часы", "A separate speed during these hours"), "", |ui| {
            ui.add_enabled_ui(self.settings.sched_limit_on, |ui| {
                ui.horizontal(|ui| apply |= limit_field(ui, &mut self.sched_text, &mut self.settings.sched_limit_kb));
            });
            apply |= theme::toggle(ui, &mut self.settings.sched_limit_on).changed();
        });
        if apply {
            self.send_net_config();
        }

        sub(ui, tr!("Обслуживание", "Maintenance"));
        item(ui, tr!("Кэш загрузок Steam", "Steam download cache"), tr!("Помогает, если загрузки в Steam зависают. Игры и недокачанные загрузки не трогаются.", "Helps if downloads in Steam get stuck. Games and unfinished downloads are not touched."), |ui| {
                    let steam_open = self.steam_running();
                    if ui
                        .add_enabled(!steam_open && self.steam.is_some(), egui::Button::new(tr!("Очистить", "Clear")))
                        .on_hover_text(tr!("Помогает, если загрузки в Steam зависают. Игры и недокачанные загрузки не трогаются.", "Helps if downloads in Steam get stuck. Games and unfinished downloads are not touched."))
                        .on_disabled_hover_text(tr!("Сначала закройте Steam", "Close Steam first"))
                        .clicked()
                    {
                        if let Some(steam) = self.steam.clone() {
                            *self.launch_status.lock().unwrap() = match local::clear_download_cache(&steam.dir) {
                                Ok(freed) => trf!("Кэш загрузок Steam очищен, освобождено {}.", "Steam download cache cleared, {} freed.", net::fmt_bytes(freed)),
                                Err(e) => trf!("Не удалось очистить кэш загрузок: {e}", "Could not clear the download cache: {e}"),
                            };
                        }
                    }
        });
    }

    fn set_storage(&mut self, ui: &mut egui::Ui) {
        item(ui, tr!("Место на дисках", "Disk space"), tr!("Сколько места занимают игры на каждом диске и что осталось от удаленных игр", "How much space games take on each drive and what is left of removed games"), |ui| {
            if ui.button(tr!("Открыть", "Open")).clicked() {
                self.open_storage();
            }
        });
        item(ui, tr!("Устанавливать новые игры в", "Install new games to"), "", |ui| {
                    if self.libraries.is_empty() {
                        ui.weak(tr!("папки библиотек Steam не найдены", "Steam library folders not found"));
                        return;
                    }
                    let label = |p: &std::path::PathBuf| {
                        let free = local::free_space(p)
                            .map(|f| trf!("  (свободно {})", "  ({} free)", net::fmt_bytes(f)))
                            .unwrap_or_default();
                        format!("{}{free}", p.display())
                    };
                    let current = self.libraries.get(self.lib_idx).map(label).unwrap_or_default();
                    egui::ComboBox::from_id_salt("settings_library").selected_text(current).show_ui(ui, |ui| {
                        for (i, p) in self.libraries.iter().enumerate() {
                            ui.selectable_value(&mut self.lib_idx, i, label(p));
                        }
                    });
                    if let Some(p) = self.libraries.get(self.lib_idx) {
                        if ui.button(tr!("Открыть", "Open")).on_hover_text(tr!("Открыть папку в Проводнике", "Open the folder in Explorer")).clicked() {
                            local::open_folder(p);
                        }
                    }
        });
        item(ui, tr!("Папки библиотек", "Library folders"), tr!("Steam увидит новую папку при следующем запуске. Переносить игры между папками - в «Свойства» -> «Установленные файлы».", "Steam sees the new folder the next time it starts. Move games between folders in \"Properties\" -> \"Installed files\"."), |ui| {
                    let steam_open = self.steam_running();
                    if ui
                        .add_enabled(!steam_open && self.steam.is_some(), egui::Button::new(tr!("Добавить папку...", "Add folder...")))
                        .on_hover_text(tr!("Новая папка для игр, например на другом диске (как «Хранилище -> Добавить диск» в Steam)", "A new folder for games, for example on another drive (like \"Storage -> Add Drive\" in Steam)"))
                        .on_disabled_hover_text(tr!("Сначала закройте Steam", "Close Steam first"))
                        .clicked()
                    {
                        if let (Some(dir), Some(steam)) = (rfd::FileDialog::new().set_title(tr!("Папка для игр Steam", "Folder for Steam games")).pick_folder(), self.steam.clone()) {
                            let text = match local::add_library(&steam.dir, &dir) {
                                Ok(p) => {
                                    self.rescan();
                                    if let Some(i) = self.libraries.iter().position(|l| local::pretty_path(l) == local::pretty_path(&p)) {
                                        self.lib_idx = i;
                                    }
                                    trf!("Папка библиотеки добавлена: {}", "Library folder added: {}", local::pretty_path(&p))
                                }
                                Err(e) => trf!("Не удалось добавить папку библиотеки: {e}", "Could not add the library folder: {e}"),
                            };
                            *self.launch_status.lock().unwrap() = text;
                        }
                    }
        });
        let text = if self.duplicates.as_ref().is_some_and(|d| !d.is_empty()) { tr!("Игра лежит в двух библиотеках сразу - Steam из-за этого может без конца ее обновлять. Удалите лишнюю копию (папку steamapps\\common\\<игра> и файл appmanifest_<номер>.acf) при закрытом Steam.", "The game is in two libraries at once - because of this Steam may update it endlessly. Delete the extra copy (the steamapps\\common\\<game> folder and the appmanifest_<number>.acf file) while Steam is closed.") } else { tr!("Если на ПК несколько папок библиотек Steam (например, на дисках C: и D:), одна и та же игра \
                         могла оказаться установленной дважды и занимать место. Кнопка ищет такие копии; лишнюю \
                         можно удалить. Если библиотека одна, дублей не бывает.", "If the PC has several Steam library folders (for example on drives C: and D:), the same game may have been installed twice and take space. The button finds such copies; the extra one can be deleted. With a single library there are no duplicates.") };
        item(ui, tr!("Дубли установок", "Duplicate installs"), text, |ui| {
                    if ui.button(tr!("Найти", "Find")).clicked() {
                        self.duplicates = self.steam.as_ref().map(|s| local::find_duplicates(&s.dir));
                    }
                    match &self.duplicates {
                        Some(d) if d.is_empty() => {
                            ui.weak(tr!("дублей нет", "no duplicates"));
                        }
                        Some(d) => {
                            ui.colored_label(egui::Color32::from_rgb(240, 200, 80), trf!("найдено: {}", "found: {}", d.len()));
                        }
                        None => {}
                    }
        });
        if let Some(d) = self.duplicates.clone().filter(|d| !d.is_empty()) {
            free(ui, |ui| {
                for (_, name, libs) in d {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(format!("{name}:"));
                        for l in libs {
                            if ui.small_button(l.display().to_string()).on_hover_text(tr!("Открыть папку в Проводнике", "Open the folder in Explorer")).clicked() {
                                local::open_folder(&l.join("steamapps"));
                            }
                        }
                    });
                }
            });
        }
        let saves = crate::backup::root();
        item(ui, tr!("Копии сохранений", "Save backups"), tr!("Архивы сохранений игр. Сделать копию - «Свойства» игры -> «Облако Steam».", "Archives of game saves. To make one - the game's \"Properties\" -> \"Steam Cloud\"."), |ui| {
            if ui.add_enabled(saves.is_dir(), egui::Button::new(tr!("Открыть папку в Проводнике", "Open the folder in Explorer"))).clicked() {
                local::open_folder(&saves);
            }
        });
    }

    fn set_launch(&mut self, ui: &mut egui::Ui) {
        let idle = !self.launching.load(std::sync::atomic::Ordering::Relaxed);
        item(ui, tr!("Замораживать steamwebhelper", "Freeze steamwebhelper"), tr!("Через 20 с после старта игры или обновления приостанавливает встроенный браузер Steam \
                     и сбрасывает его память на диск, потом размораживает. Пока он заморожен, оверлей Steam (Shift+Tab), настройка геймпада через Steam Input и покупки внутри игры могут не открыться - тогда выключите.", "20 s after a game or update starts, it suspends the Steam built-in browser and moves its memory to disk, then unfreezes it afterwards. While it is frozen, the Steam overlay (Shift+Tab), gamepad setup via Steam Input and in-game purchases may not open - then turn this off."), |ui| {
            ui.add_enabled_ui(idle, |ui| theme::toggle(ui, &mut self.freeze_webhelper));
        });
        if self.freeze_webhelper {
            item(ui, tr!("Как замораживать", "How to freeze"), tr!("Полностью - браузер Steam приостановлен, память почти вся освобождается. Мягко - браузер работает \
                         с низким приоритетом и в режиме эффективности Windows, память выгружается раз в 10 с: оверлей \
                         Steam открывается, но памяти освобождается меньше (способ из NoSteamWebHelper-Reloaded).", "Fully - the Steam browser is suspended, almost all its memory is freed. Softly - the browser keeps working \
                         at low priority and in Windows efficiency mode, its memory is moved out every 10 s: the Steam overlay \
                         opens, but less memory is freed (the way NoSteamWebHelper-Reloaded does it)."), |ui| {
                ui.add_enabled_ui(idle, |ui| {
                    segment(ui, &mut self.settings.freeze_soft, &[(false, tr!("Полностью", "Fully")), (true, tr!("Мягко", "Softly"))]);
                });
            });
        }
        // What freezing really gave in the last game on this PC, not a promise.
        if let Some(r) = *local::LAST_FREEZE.lock().unwrap() {
            let mb = |b: u64| b as f64 / 1048576.0;
            item(ui, tr!("В последней игре", "In the last game"), &trf!(
                            "браузер Steam занимал {:.0} МБ, замороженный - {:.0} МБ ({}, процессов: {})",
                            "the Steam browser took {:.0} MB, frozen - {:.0} MB ({}, processes: {})",
                            mb(r.before),
                            mb(r.during),
                            if r.soft { tr!("мягко", "softly") } else { tr!("полностью", "fully") },
                            r.processes
                        ), |_| {});
        }
        self.steam_in_game(ui);
        item(ui, tr!("Флаги скрытого Steam", "Hidden Steam flags"), tr!("-silent - без окна; -no-browser и -cef-disable-gpu - облегченный встроенный браузер; \
                     -nofriendsui - без окна друзей Steam. Действует со следующего запуска Steam.", "-silent - no window; -no-browser and -cef-disable-gpu - a lighter built-in browser; -nofriendsui - no Steam friends window. Applies from the next Steam start."), |ui| {
                    ui.add(egui::TextEdit::singleline(&mut self.settings.steam_args).desired_width(330.0));
                    let is_default = self.settings.steam_args.trim() == local::DEFAULT_STEAM_ARGS;
                    if ui.add_enabled(!is_default, egui::Button::new(tr!("По умолчанию", "Default"))).clicked() {
                        self.settings.steam_args = local::DEFAULT_STEAM_ARGS.to_string();
                    }
        });
    }

    /// Steam's own page "In Game": the overlay and the frame counter. Steam keeps them in
    /// localconfig.vdf and rewrites the file on exit, so they change only while it is closed.
    fn steam_in_game(&mut self, ui: &mut egui::Ui) {
        use crate::launchopts::{self, read_key, write_key, SYSTEM};
        let Some(p) = self.steam.as_ref().and_then(|s| launchopts::find_localconfig(&s.dir)) else { return };
        // The file is read once per opening of the page and after a change, not every frame.
        type Read = (f64, Option<bool>, u8, u8);
        let id = egui::Id::new("steam_in_game");
        let now = ui.input(|i| i.time);
        let (_, mut overlay, mut corner, mut detail) = ui.data(|d| d.get_temp::<Read>(id)).filter(|r| now - r.0 < 5.0).unwrap_or_else(|| {
            let get = |k: &str| read_key(&p, &SYSTEM, k).ok().flatten();
            let n = |k: &str| get(k).and_then(|v| v.parse().ok()).unwrap_or(0);
            let r: Read = (now, Some(get("EnableGameOverlay").as_deref() != Some("0")), n("InGameOverlayShowFPSCorner"), n("InGameOverlayShowFPSDetailLevel"));
            ui.data_mut(|d| d.insert_temp(id, r));
            r
        });
        sub(ui, tr!("В игре", "In Game"));
        let closed = !local::steam_running();
        if !closed {
            ui.label(egui::RichText::new(tr!("Steam открыт: эти настройки можно менять, когда он закрыт.", "Steam is open: these settings can be changed while it is closed.")).size(12.0).color(crate::theme::WARN));
        }
        let mut save: Vec<(&str, String)> = Vec::new();
        ui.add_enabled_ui(closed, |ui| {
            let mut on = overlay.unwrap_or(true);
            if on_off(ui, tr!("Оверлей Steam в играх", "Steam Overlay while in-game"), tr!("Окно Steam поверх игры по Shift+Tab. Выключить для одной игры можно в ее свойствах.", "The Steam window over the game on Shift+Tab. It can be turned off for one game in its properties."), &mut on) {
                overlay = Some(on);
                save.push(("EnableGameOverlay", (on as u8).to_string()));
            }
            item(ui, tr!("Счетчик кадров", "In-game FPS counter"), tr!("Показывает оверлей Steam", "Shown by the Steam Overlay"), |ui| {
                let corners = [tr!("Выключен", "Off"), tr!("Слева вверху", "Top-left"), tr!("Справа вверху", "Top-right"), tr!("Справа внизу", "Bottom-right"), tr!("Слева внизу", "Bottom-left")];
                egui::ComboBox::from_id_salt("fps_corner").width(150.0).selected_text(corners[(corner as usize).min(4)]).show_ui(ui, |ui| {
                    for (i, n) in corners.iter().enumerate() {
                        if ui.selectable_value(&mut corner, i as u8, *n).clicked() {
                            save.push(("InGameOverlayShowFPSCorner", i.to_string()));
                        }
                    }
                });
            });
            if corner > 0 {
                item(ui, tr!("Подробность счетчика", "Counter details"), "", |ui| {
                    let levels = [tr!("Только кадры", "Single FPS value"), tr!("Подробно о кадрах", "FPS details"), tr!("Кадры, процессор и видеокарта", "FPS, CPU and GPU"), tr!("Все: кадры, процессор, видеокарта, память", "Full: FPS, CPU, GPU and RAM")];
                    let cur = (detail.max(1) as usize - 1).min(3);
                    egui::ComboBox::from_id_salt("fps_detail").width(230.0).truncate().selected_text(levels[cur]).show_ui(ui, |ui| {
                        for (i, n) in levels.iter().enumerate() {
                            if ui.selectable_label(cur == i, *n).clicked() {
                                detail = i as u8 + 1;
                                save.push(("InGameOverlayShowFPSDetailLevel", detail.to_string()));
                            }
                        }
                    });
                });
            }
        });
        for (k, v) in &save {
            if let Err(e) = write_key(&p, &SYSTEM, k, v) {
                crate::popup::push(crate::popup::Kind::Info, tr!("Настройки Steam", "Steam settings"), e);
            }
        }
        if !save.is_empty() {
            ui.data_mut(|d| d.remove::<Read>(id));
        }
    }

    fn set_performance(&mut self, ui: &mut egui::Ui) {
        if on_off(ui, tr!("Легкий режим", "Light mode"), tr!("Окно перерисовывается реже, статусы друзей обновляются раз в 15 с, связь со Steam проверяется \
                     раз в минуту, уведомления Steam - раз в 30 минут. Не загружаются полка «Что нового» и \
                     активность друзей на странице игры. Включение также выключает анимации и включает экономию памяти.", "The window repaints less often, friend statuses refresh every 15 s, the Steam connection is checked once a minute, Steam notifications every 30 minutes. The \"What's new\" shelf and friends activity on the game page are not loaded. Turning it on also turns animations off and memory saving on."), &mut self.settings.light_mode) && self.settings.light_mode {
            self.settings.animations = false;
            self.settings.economy = true;
            self.settings.trim_memory = true;
            ui.ctx().forget_all_images();
            self.covers.clear();
        }
        on_off(ui, tr!("Анимации", "Animations"), tr!("Аватары, рамки, стикеры, GIF, эффекты в чате, значки загрузки", "Avatars, frames, stickers, GIFs, chat effects, loading icons"), &mut self.settings.animations);
        on_off(ui, tr!("Видео в профилях", "Videos in profiles"), tr!("Живой фон профиля и мини-профиля при наведении на друга. Без анимаций выключено", "The moving background of a profile and of the mini profile over a friend. Off when animations are off"), &mut self.settings.profile_videos);
        if on_off(ui, tr!("Экономия памяти на картинках", "Save memory on images"), tr!("Картинки в магазине, Мастерской и профилях хранятся уменьшенными и чаще выгружаются из памяти.", "Images in the store, Workshop and profiles are kept smaller and unloaded from memory more often."), &mut self.settings.economy) {
            ui.ctx().forget_all_images();
            self.covers.clear();
        }
        on_off(ui, tr!("Отдавать память системе в трее и во время игры", "Give memory back to the system in the tray and during games"), tr!("Когда Vaporust свернут в трей или идет игра, он выгружает картинки и отдает свою память Windows: \
                     ее получит игра. При возврате в окно картинки загрузятся снова.", "When Vaporust is in the tray or a game runs, it unloads images and gives its memory back to Windows: the game gets it. When you return to the window, images load again."), &mut self.settings.trim_memory);

        sub(ui, tr!("Память сейчас", "Memory now"));
        let (ws, _) = crate::stats::memory();
        let now = trf!(
                        "Занято {:.0} МБ (как в Диспетчере задач), из них картинки {:.0} МБ", "Using {:.0} MB (as in Task Manager), images {:.0} MB of it",
                        ws as f64 / 1048576.0,
                        crate::imgload::cache_bytes(ui.ctx()) as f64 / 1048576.0
                    );
        item(ui, "Vaporust", &format!("{now}. {}", tr!("Часть памяти занимает сам драйвер видеокарты (на ПК с видеокартой NVIDIA до 30-40 МБ даже у пустого окна).", "Part of the memory is taken by the graphics driver itself (on PCs with an NVIDIA card up to 30-40 MB even for an empty window).")), |ui| {
            if ui.button(tr!("Освободить", "Free up")).on_hover_text(tr!("Выгрузить картинки и отдать память системе", "Unload images and give memory back to the system")).clicked() {
                ui.ctx().forget_all_images();
                self.covers.clear();
                crate::imgload::trim_working_set();
            }
        });
        if let Some(steam) = &self.steam {
            let mem = *STEAM_MEM.lock().unwrap();
            let text = match mem {
                None => tr!("Сложить память Vaporust и всех процессов Steam", "Add up the memory of Vaporust and all Steam processes").to_string(),
                Some(m) => {
                    let mb = |b: u64| b as f64 / 1048576.0;
                    let own = ws;
                    if m.steam == 0 && m.web.0 == 0 {
                        trf!("Steam не запущен. Vaporust: {:.0} МБ.", "Steam is not running. Vaporust: {:.0} MB.", mb(own))
                    } else {
                        trf!(
                                "Vaporust {:.0} МБ + steam.exe {:.0} МБ + браузер Steam {:.0} МБ (процессов: {}) + оверлей {:.0} МБ = {:.0} МБ.",
                                "Vaporust {:.0} MB + steam.exe {:.0} MB + Steam browser {:.0} MB ({} processes) + overlay {:.0} MB = {:.0} MB.",
                                mb(own),
                                mb(m.steam),
                                mb(m.web.1),
                                m.web.0,
                                mb(m.overlay),
                                mb(own + m.steam + m.web.1 + m.overlay)
                            )
                    }
                }
            };
            item(ui, tr!("Вместе со Steam", "Together with Steam"), &text, |ui| {
                if ui.button(tr!("Замерить", "Measure")).clicked() {
                    *STEAM_MEM.lock().unwrap() = Some(crate::local::steam_memory(&steam.dir));
                }
            });
        }
    }

    fn set_network(&mut self, ui: &mut egui::Ui) {
        let text = if self.proxy_note { tr!("Сохранено. Действует после перезапуска Vaporust.", "Saved. Applies after restarting Vaporust.") } else { tr!("Для запросов магазина, загрузок и сообщества. Пусто - без прокси. Подключение к самому \
                         Steam (вход, друзья, чат) через прокси не идет.", "For store, download and community requests. Empty - no proxy. The connection to Steam itself (login, friends, chat) does not go through the proxy.") };
        item(ui, tr!("Прокси", "Proxy"), text, |ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.settings.proxy)
                            .hint_text(tr!("http://хост:порт или socks5://хост:порт", "http://host:port or socks5://host:port"))
                            .desired_width(300.0),
                    );
                    if ui.button(tr!("Применить", "Apply")).clicked() {
                        self.send_net_config();
                        self.proxy_note = true;
                    }
        });
    }

    fn set_experimental(&mut self, ui: &mut egui::Ui) {
        on_off(ui, tr!("Экспериментальные функции", "Experimental features"), tr!("Продажа и обмены, закрепление и откат версии, комментарии, оценки, награды, группы, \
                         блокировка, правка профиля. Проверены мало, многие видны другим людям.", "Selling and trades, version pinning and rollback, comments, ratings, awards, groups, blocking, profile editing. Little tested, many are visible to other people."), &mut self.settings.experimental);
        if !crate::exp::on() {
            return;
        }
        on_off(ui, tr!("Свой steamclient", "Own steamclient"), tr!(
                            "Игра, запущенная без Steam, получает от Vaporust ваш аккаунт, купленные DLC, достижения и статистику (сохраняются в Steam), друзья видят, что вы играете, время в игре считается. Только 64-битные игры без античита и только при закрытом Steam. Сетевая игра, лобби и билеты входа пока не работают. Основано на SteamInRust.",
                            "A game started without Steam gets your account, owned DLC, achievements and stats from Vaporust (saved to Steam), friends see you playing, playtime is counted. Only 64-bit games without anti-cheat and only while Steam is closed. Online play, lobbies and auth tickets do not work yet. Based on SteamInRust."
                        ), &mut self.settings.own_steamclient);
        if self.settings.own_steamclient && crate::steamdll::dll_path().is_none() && !searching() {
            ui.colored_label(theme::WARN, trf!("Нет файла {} рядом с vaporust.exe.", "No {} next to vaporust.exe.", crate::steamdll::DLL_NAME));
        }
        let idle = !self.launching.load(std::sync::atomic::Ordering::Relaxed);
        item(ui, tr!("Закрывать Vaporust после заморозки (эксперимент)", "Close Vaporust after freezing (experimental)"), tr!(
                                "Когда steamwebhelper заморожен (примерно через 40 с после старта игры), Vaporust закрывается сам и \
                                 не занимает память. Но после игры никто не разморозит Steam и не закроет его: Steam останется \
                                 открытым с замороженным интерфейсом. Его окно, оверлей и значок в трее могут не отвечать. \
                                 Чтобы вернуть все как было, снова запустите Vaporust: он разморозит Steam, затем «Vaporust» -> \
                                 «Закрыть Steam». Время в игре, достижения и облачные сохранения считает сам steam.exe, но после \
                                 игры проверьте, что сохранения ушли в облако. Только режим «Полностью»; во время загрузки \
                                 Vaporust не закрывается. Друзья, чат и уведомления до следующего запуска не работают.",
                                "Once steamwebhelper is frozen (about 40 s after the game starts), Vaporust closes itself and takes \
                                 no memory. But after the game nobody unfreezes Steam or closes it: Steam stays open with a frozen \
                                 interface. Its window, overlay and tray icon may not respond. To put everything back, start \
                                 Vaporust again: it unfreezes Steam, then \"Vaporust\" -> \"Close Steam\". Playtime, achievements \
                                 and cloud saves are handled by steam.exe itself, but after the game check that the saves reached \
                                 the cloud. Only the \"Fully\" mode; Vaporust does not close during a download. Friends, chat and \
                                 notifications do not work until the next start."
                            ), |ui| {
            ui.add_enabled_ui(idle && self.freeze_webhelper && !self.settings.freeze_soft, |ui| theme::toggle(ui, &mut self.settings.freeze_exit));
        });
    }

    fn set_about(&mut self, ui: &mut egui::Ui, net: &NetState) {
        item(ui, concat!("Vaporust ", env!("CARGO_PKG_VERSION")), tr!("Неофициальный проект, не связан с Valve. Лицензия GPL-3.0-or-later. Основан на Aurelia (Drackrath).", "An unofficial project, not affiliated with Valve. License GPL-3.0-or-later. Based on Aurelia (Drackrath)."), |ui| {
            ui.weak(if cfg!(target_pointer_width = "64") { tr!("64 бит", "64-bit") } else { tr!("32 бит", "32-bit") });
            if ui.button("GitHub").clicked() {
                crate::util::open_url(ui.ctx(), GITHUB);
            }
        });
        let checking = matches!(*self.upd.lock().unwrap(), crate::updater::State::Checking);
        item(ui, tr!("Проверять обновления при запуске", "Check for updates at startup"), tr!("Новые версии берутся со страницы Releases на GitHub; установка - одной кнопкой с перезапуском. Если новая версия дважды не запустится, Vaporust сам вернет прошлую.", "New versions come from the Releases page on GitHub; installing is one button with a restart. If a new version fails to start twice, Vaporust puts the previous one back by itself."), |ui| {
            if checking {
                crate::spin::spinner(ui);
            }
            if ui.add_enabled(!checking, egui::Button::new(tr!("Проверить сейчас", "Check now"))).clicked() {
                self.check_updates_now(ui.ctx());
            }
            theme::toggle(ui, &mut self.settings.check_updates);
        });
        if crate::updater::previous_kept() {
            item(ui, tr!("Прошлая версия", "Previous version"), tr!("Хранится до следующего запуска после обновления. Vaporust перезапустится.", "Kept until the next start after an update. Vaporust restarts."), |ui| {
                if ui.button(tr!("Вернуть прошлую версию", "Go back to the previous version")).clicked() {
                            match crate::updater::restore_previous().and_then(|_| crate::portable::restart()) {
                                Ok(()) => {
                                    crate::tray::request_exit();
                                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                                }
                                Err(e) => crate::popup::push(crate::popup::Kind::Info, "Vaporust", e),
                            }
                }
            });
        }
        item(ui, tr!("Установка", "Installation"), "", |ui| {
                    if crate::install::is_installed_copy() {
                        ui.label(tr!("Установлен в систему. Удалить - «Параметры -> Приложения» Windows.", "Installed. To remove - Windows \"Settings -> Apps\"."));
                    } else if crate::portable::enabled() {
                        ui.weak(tr!("Переносная версия (portable.txt): не устанавливается.", "Portable copy (portable.txt): not installed."));
                    } else {
                        thread_local! {
                            static JOB: std::cell::RefCell<Option<crate::util::Later<Result<std::path::PathBuf, String>>>> = const { std::cell::RefCell::new(None) };
                        }
                        let running = JOB.with(|j| j.borrow().is_some());
                        let done = JOB.with(|j| {
                            let r = j.borrow().as_ref().and_then(|j| j.get().cloned());
                            if r.is_some() {
                                *j.borrow_mut() = None;
                            }
                            r
                        });
                        match done {
                            Some(Ok(exe)) => {
                                // Start the installed copy (it waits until this one has saved its settings).
                                if crate::http::command(&exe).arg("--wait-pid").arg(std::process::id().to_string()).env_remove("AURELIA_CONFIG_DIR").spawn().is_ok() {
                                    crate::portable::RESTARTING.store(true, std::sync::atomic::Ordering::Relaxed);
                                    crate::tray::request_exit();
                                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                                }
                            }
                            Some(Err(e)) => crate::popup::push(crate::popup::Kind::Info, tr!("Установка", "Installation"), e),
                            None => {}
                        }
                        if running {
                            crate::spin::spinner(ui);
                        } else if ui
                            .button(if crate::install::installed_exe().is_some() { tr!("Переустановить эту версию", "Reinstall this version") } else { tr!("Установить в систему", "Install") })
                            .on_hover_text(tr!(
                                "В %LOCALAPPDATA%\\Programs\\Vaporust, ярлык в меню «Пуск», удаление через «Параметры -> Приложения». Без прав администратора.",
                                "Into %LOCALAPPDATA%\\Programs\\Vaporust, a Start menu shortcut, removal through \"Settings -> Apps\". No administrator rights."
                            ))
                            .clicked()
                        {
                            // Copying and the shortcut take seconds: not on the window's thread.
                            JOB.with(|j| *j.borrow_mut() = Some(crate::util::Later::new(ui.ctx(), crate::install::install)));
                        }
                        ui.weak(tr!("Сейчас Vaporust запущен из папки архива.", "Vaporust now runs from the archive folder."));
                    }
        });

        sub(ui, tr!("Помощь", "Help"));
        item(ui, tr!("Папки библиотек", "Library folders"), "", |ui| {
                    if let Some(s) = &self.steam {
                        if ui.button("Steam").clicked() {
                            local::open_folder(&s.dir);
                        }
                    }
                    let dir = if portable::enabled() { portable::data_dir() } else { portable::normal_dir() };
                    if let Some(dir) = dir {
                        // Root folder (settings, cache, backups) and the program data folder.
                        if let Some(root) = dir.parent().filter(|r| r.ends_with("Vaporust")) {
                            if ui.button("Vaporust").on_hover_text(root.display().to_string()).clicked() {
                                local::open_folder(root);
                            }
                        }
                    }
        });
        item(ui, tr!("Журнал ошибок", "Error log"), tr!("Ошибки Vaporust (без логина и SteamID)", "Vaporust errors (without login and SteamID)"), |ui| {
            if let Some(p) = crate::errlog::path() {
                if ui.button(tr!("Журнал", "Log")) .clicked() {
                            if !p.exists() {
                                crate::errlog::write(tr!("журнал", "log"), tr!("журнал создан", "log created"));
                            }
                            let _ = crate::http::command(crate::util::system_exe("notepad.exe")).arg(&p).spawn();
                }
            }
        });
        item(ui, tr!("Сообщить об ошибке", "Report a bug"), tr!("Скопируйте диагностику и вставьте ее в сообщение на GitHub. В ней нет логина, SteamID и ключей.", "Copy the diagnostics and paste them into the GitHub report. They contain no login, SteamID or keys."), |ui| {
                    if ui
                        .button(tr!("Скопировать диагностику", "Copy diagnostics"))
                        .on_hover_text(tr!("Версия, Windows, размер окна и масштаб, память и последние записи журнала - для сообщения об ошибке. Без логина, SteamID и ключей входа.", "Version, Windows, window size and scale, memory and the last log entries - for a bug report. Without login, SteamID and login keys."))
                        .clicked()
                    {
                        let c = ui.ctx().clone();
                        let (screen, inner, ppp) = c.input(|i| (i.viewport().monitor_size, i.viewport().inner_rect, i.pixels_per_point()));
                        let size = |v: Option<egui::Vec2>| v.map(|v| format!("{:.0}x{:.0}", v.x * ppp, v.y * ppp)).unwrap_or_else(|| "?".into());
                        let (taskmgr, _) = crate::stats::memory();
                        let text = crate::errlog::diagnostics(&[
                            (tr!("Экран (пикс.)", "Screen (px)"), size(screen)),
                            (tr!("Окно (пикс.)", "Window (px)"), size(inner.map(|r| r.size()))),
                            (tr!("Масштаб интерфейса", "Interface scale"), trf!("{:.0}% (точек на пиксель {:.2})", "{:.0}% ({:.2} points per pixel)", self.settings.ui_scale * 100.0, ppp)),
                            (tr!("Рамка окон", "Window frame"), if self.settings.system_frame { "Windows" } else { tr!("своя", "own") }.into()),
                            (tr!("Память (Диспетчер задач)", "Memory (Task Manager)"), trf!("{:.0} МБ", "{:.0} MB", taskmgr as f64 / 1048576.0)),
                            (tr!("Портативный режим", "Portable mode"), crate::portable::enabled().to_string()),
                            (tr!("Вход зашифрован", "Login encrypted"), format!("{:?}", net.session_saved)),
                            (tr!("Нет связи со Steam", "No connection to Steam"), net.offline.to_string()),
                            (tr!("Игр с запуском без Steam", "Games launched without Steam"), self.settings.no_steam.len().to_string()),
                        ]);
                        c.copy_text(text);
                        crate::popup::push(crate::popup::Kind::Info, tr!("Диагностика", "Diagnostics"), tr!("Скопировано: вставьте в сообщение об ошибке (Ctrl+V).", "Copied: paste it into the bug report (Ctrl+V)."));
                    }
                    if ui
                        .button(tr!("Сообщить об ошибке", "Report a bug"))
                        .on_hover_text(tr!("Страница GitHub: опишите, что случилось, и приложите журнал", "GitHub page: describe what happened and attach the log"))
                        .clicked()
                    {
                        let title = tr!("Ошибка в Vaporust", "Bug in Vaporust");
                        let body = trf!(
                            "Версия: {} ({})%0A%0AЧто случилось:%0A%0AЧто делали перед этим:%0A%0A(вставьте диагностику: Настройки -> О программе -> Скопировать диагностику)", "Version: {} ({})%0A%0AWhat happened:%0A%0AWhat you did before:%0A%0A(paste the diagnostics: Settings -> About -> Copy diagnostics)",
                            env!("CARGO_PKG_VERSION"),
                            if cfg!(target_pointer_width = "64") { tr!("64 бит", "64-bit") } else { tr!("32 бит", "32-bit") }
                        );
                        let url = format!("{GITHUB}/issues/new?title={title}&body={body}").replace(' ', "%20");
                        crate::util::open_url(ui.ctx(), url);
                    }
        });
        self.restore_row(ui, net);

        sub(ui, tr!("Благодарности", "Credits"));
        free(ui, |ui| {
            ui.weak(tr!("Vaporust стал возможен благодаря работе этих людей и проектов. Спасибо!", "Vaporust is possible thanks to the work of these people and projects. Thank you!"));
            ui.add_space(4.0);
                let thanks: [(&str, &str, &str); 10] = [
                    ("Aurelia", "https://github.com/Drackrath/Aurelia", tr!("Drackrath: основа Vaporust - вход, загрузка игр, друзья, чат, достижения", "Drackrath: the base of Vaporust - login, game downloads, friends, chat, achievements")),
                    ("SteamFlow", "https://github.com/weter11/SteamFlow", tr!("weter11: проект, из которого выросла Aurelia", "weter11: the project Aurelia grew from")),
                    ("SteamInRust", "https://github.com/madonchik123/SteamInRust", tr!("madonchik123 и участники (MIT): подсказки магазина, подарки, история цен, наборы, кураторы, Big Picture, темы, ссылки-приглашения и многое другое повторено по их коду", "madonchik123 and contributors (MIT): store suggestions, gifts, price history, bundles, curators, Big Picture, themes, invite links and much more follow their code")),
                    ("steam-vent", "https://codeberg.org/steam-vent/steam-vent", tr!("разбор и реализация сетевого протокола Steam", "analysis and implementation of the Steam network protocol")),
                    ("OpenSteamClient", "https://github.com/OpenSteamClient/OpenSteamClient", tr!("Rosentti и участники: открытый клиент Steam, один из вдохновителей", "Rosentti and contributors: an open Steam client, one of the inspirations")),
                    ("SteamDatabase / Protobufs", "https://github.com/SteamDatabase/Protobufs", tr!("описания сообщений Steam", "Steam message definitions")),
                    ("SteamKit2", "https://github.com/SteamRE/SteamKit", tr!("исследования протокола Steam", "Steam protocol research")),
                    ("node-steamcommunity", "https://github.com/DoctorMcKay/node-steamcommunity", tr!("DoctorMcKay: как отправлять картинки и стикеры в чат", "DoctorMcKay: how to send images and stickers to the chat")),
                    ("egui / eframe", "https://github.com/emilk/egui", tr!("emilk: библиотека интерфейса", "emilk: the interface library")),
                    (tr!("Rust и библиотеки", "Rust and libraries"), tr!("https://github.com/felixsmtnk/Vaporust#использованные-проекты", "https://github.com/felixsmtnk/Vaporust#credits"), tr!("tokio, image, windows-rs и другие - полный список в README", "tokio, image, windows-rs and others - the full list is in the README")),
                ];
                for (name, url, what) in thanks {
                    ui.horizontal_wrapped(|ui| {
                        ui.hyperlink_to(name, url);
                        ui.weak(what);
                    });
                }
        });
    }
}

/// KB/s -> "1.5" (MB/s, without trailing zeros).
fn fmt_mb(kb: u64) -> String {
    let s = format!("{:.2}", kb as f64 / 1000.0);
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// Field text (MB/s, a comma is allowed) -> KB/s. Empty = 0. None - not a number.
fn parse_mb(text: &str) -> Option<u64> {
    let t = text.trim().replace(',', ".");
    if t.is_empty() {
        return Some(0);
    }
    let v: f64 = t.parse().ok()?;
    if !v.is_finite() || v < 0.0 {
        return None;
    }
    Some((v * 1000.0).round() as u64)
}

#[cfg(test)]
mod tests {
    #[test]
    fn mb_field() {
        assert_eq!(super::parse_mb(""), Some(0));
        assert_eq!(super::parse_mb("1,5"), Some(1500));
        assert_eq!(super::parse_mb(" 0.25 "), Some(250));
        assert_eq!(super::parse_mb("abc"), None);
        assert_eq!(super::parse_mb("-1"), None);
        assert_eq!(super::fmt_mb(1000), "1");
        assert_eq!(super::fmt_mb(1500), "1.5");
        assert_eq!(super::fmt_mb(250), "0.25");
    }
}

/// "__ MB/s" field + "Apply". Returns true when the value is applied.
fn limit_field(ui: &mut egui::Ui, buf: &mut Option<String>, value: &mut u64) -> bool {
    let kb = *value;
    let text = buf.get_or_insert_with(|| if kb == 0 { String::new() } else { fmt_mb(kb) });
    let resp = ui.add(egui::TextEdit::singleline(text).desired_width(70.0).hint_text(tr!("нет", "none")));
    ui.label(tr!("МБ/с", "MB/s"));
    let parsed = parse_mb(text);
    let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
    let changed = parsed.is_some_and(|v| v != kb);
    let mut applied = false;
    if ui.add_enabled(changed, egui::Button::new(tr!("Применить", "Apply"))).clicked() || (enter && changed) {
        *value = parsed.unwrap_or(0);
        applied = true;
    }
    if parsed.is_none() {
        ui.colored_label(egui::Color32::from_rgb(240, 120, 100), tr!("введите число, например 2 или 0.5", "enter a number, for example 2 or 0.5"));
    } else if *value == 0 {
        state_label(ui, tr!("сейчас без ограничения", "no limit now").to_string());
    } else {
        state_label(ui, trf!("сейчас до {} МБ/с", "now up to {} MB/s", fmt_mb(*value)));
    }
    applied
}

/// A short state after a control: in a full row it goes to the next line whole, not word by word.
fn state_label(ui: &mut egui::Ui, text: String) {
    let w = ui.painter().layout_no_wrap(text.clone(), egui::TextStyle::Body.resolve(ui.style()), crate::theme::WEAK).size().x;
    if w > ui.available_size_before_wrap().x {
        ui.end_row();
    }
    ui.weak(text);
}
/// Choosing an hour "01:00". Returns true on change.
fn hour_box(ui: &mut egui::Ui, id: &str, h: &mut u8) -> bool {
    let before = *h;
    egui::ComboBox::from_id_salt(id).width(64.0).selected_text(crate::schedule::hh(*h)).show_ui(ui, |ui| {
        for x in 0..24u8 {
            ui.selectable_value(h, x, crate::schedule::hh(x));
        }
    });
    *h != before
}

/// Interface scale steps (settings, wizard, Ctrl+plus/minus).
pub const SCALES: [f32; 7] = [0.75, 0.9, 1.0, 1.1, 1.25, 1.5, 2.0];

impl LauncherApp {
    /// The signed-in account changed (another login, "Sign in again" into another account): the
    /// interface forgets what it loaded or asked for the old one (purchase history, profile, badges,
    /// family, inventory, store pages...). A sign-in into the same account after a lost connection
    /// keeps everything.
    pub(crate) fn account_tick(&mut self, net: &crate::net::NetState) {
        let Some(id) = net.my_id else {
            // Logged out: the next login (even into the same account) must load everything again.
            if self.account_seen.is_some() {
                self.account_seen = Some(0);
                self.support = Default::default();
                crate::nav::reset_wallet_asked();
            }
            return;
        };
        let old = self.account_seen.replace(id);
        if old.is_none_or(|o| o == id) {
            return;
        }
        crate::looks::forget(None);
        self.own_profile_asked = false;
        self.security_asked = false;
        self.account_asked = false;
        self.licenses_asked = false;
        self.genre_asked = false;
        self.page_loaded = None;
        self.news_ui = Default::default();
        self.badges_ui = Default::default();
        self.points_ui = Default::default();
        self.family_ui = Default::default();
        self.group_ui = Default::default();
        self.edit_ui = Default::default();
        self.cart_ui = Default::default();
        self.activity_ui = Default::default();
        self.plugin_host.data = Default::default();
        self.stats_ui = Default::default();
        self.community_ui = Default::default();
        self.forums_ui = Default::default();
        self.hub_ui = Default::default();
        self.person_ui = Default::default();
        self.groups_ui = Default::default();
        self.social_ui = Default::default();
        self.shots_win = None;
        crate::shots::forget_dialogs();
        self.support = Default::default();
        self.storage_win = None;
        self.store_win = None;
        self.inv_win = None;
        self.accounts_noted = None;
        self.ws_ui = Default::default();
        self.lang_asked.clear();
        self.lang_pick = None;
        self.friends_page = Default::default();
        self.notifs_seen.clear();
        *self.chat.lock().unwrap() = None;
        crate::nav::reset_wallet_asked();
    }
}

/// A small grey explanation outside the settings layout (other pages).
pub fn small_note(ui: &mut egui::Ui, text: &str) {
    ui.label(egui::RichText::new(text).size(12.5).color(crate::theme::WEAK));
}

/// "Mozilla/5.0 (Windows NT 10.0; ...) Chrome/144..." -> "Chrome, Windows"; other names stay as they are.
fn device_name(name: &str) -> String {
    if !name.starts_with("Mozilla/") {
        return name.to_string();
    }
    let browser = [("Edg/", "Edge"), ("OPR/", "Opera"), ("YaBrowser", "Yandex"), ("Firefox/", "Firefox"), ("Chrome/", "Chrome"), ("Safari/", "Safari")]
        .iter()
        .find(|(k, _)| name.contains(k))
        .map_or(tr!("Браузер", "Browser"), |(_, n)| n);
    let os = [("Android", "Android"), ("iPhone", "iPhone"), ("iPad", "iPad"), ("Windows", "Windows"), ("Mac OS X", "macOS"), ("Linux", "Linux")]
        .iter()
        .find(|(k, _)| name.contains(k))
        .map_or("", |(_, n)| n);
    if os.is_empty() {
        browser.to_string()
    } else {
        format!("{browser}, {os}")
    }
}

#[cfg(test)]
mod device_tests {
    #[test]
    fn browser_name_is_short() {
        let ua = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/144.0.0.0 Safari/537.36";
        assert_eq!(super::device_name(ua), "Chrome, Windows");
        assert_eq!(super::device_name("HOME-PC"), "HOME-PC");
    }
}
