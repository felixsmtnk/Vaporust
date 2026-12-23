//! Navigation as in the Steam client: a row of text menus, then back / forward and the four sections
//! (STORE, LIBRARY, COMMUNITY, profile) with their pages in a drop-down on hover.

use crate::net::NetState;
use crate::theme::QuietImage;
use crate::settingsui::Sect;
use crate::storewin::Tab;
use crate::{theme, LauncherApp, View};
use eframe::egui;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Section {
    Store,
    Library,
    Community,
    Profile,
}

pub fn section_of(v: View) -> Option<Section> {
    Some(match v {
        View::Store | View::News | View::Points | View::Cart => Section::Store,
        View::Library | View::Screenshots | View::Stats | View::Storage | View::Downloads | View::Achievements | View::Music => Section::Library,
        View::Hub | View::Forums | View::Activity | View::Groups | View::Group | View::Community | View::Workshop => Section::Community,
        View::Inventory | View::Badges | View::Family | View::Profile | View::Person | View::Friends | View::ProfileEdit => Section::Profile,
        View::Settings | View::History | View::Support | View::Help | View::Servers | View::Plugin => return None,
    })
}

/// A section of the top bar (STORE, LIBRARY...): Steam's capital semibold text, white on hover,
/// blue with a blue underline when selected. Compact: 16 px instead of Steam's 18 px.
pub(crate) fn top_item(ui: &mut egui::Ui, on: bool, text: &str) -> egui::Response {
    let galley = ui.painter().layout_no_wrap(text.to_uppercase(), theme::semibold(16.0), egui::Color32::WHITE);
    let pad = egui::vec2(7.0, 6.0);
    let (rect, resp) = ui.allocate_exact_size(galley.size() + pad * 2.0, egui::Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let t = ui.ctx().animate_bool_with_time(resp.id, resp.hovered(), 0.12);
    let color = if on { theme::ACCENT() } else { theme::lerp_color(theme::TEXT, egui::Color32::WHITE, t) };
    ui.painter().galley_with_override_text_color(rect.min + pad, galley, color);
    if on {
        let y = rect.bottom() - 3.0;
        ui.painter().rect_filled(
            egui::Rect::from_min_max(egui::pos2(rect.left() + pad.x, y), egui::pos2(rect.right() - pad.x, y + 3.0)),
            1.5,
            theme::ACCENT(),
        );
    }
    resp
}

/// A text menu of the first row ("Vaporust", "View", "Friends"...), as in the Steam title bar.
fn menu_title(ui: &mut egui::Ui, text: &str, add: impl FnOnce(&mut egui::Ui)) {
    let galley = ui.painter().layout_no_wrap(text.to_string(), egui::FontId::proportional(12.5), egui::Color32::WHITE);
    let b = egui::Button::new("").frame(false).min_size(egui::vec2(galley.size().x + 12.0, 22.0));
    let r = egui::menu::menu_custom_button(ui, b, |ui| {
        theme::menu_style(ui);
        add(ui);
    });
    if r.inner.is_some() {
        MENU_OPEN.with(|m| m.set(true));
    }
    let resp = r.response;
    let color = if resp.hovered() { egui::Color32::WHITE } else { theme::TEXT2 };
    ui.painter().galley_with_override_text_color(resp.rect.center() - galley.size() / 2.0, galley, color);
}

thread_local! {
    /// A menu of the title rows (Vaporust, View, the account, notifications) is open in this frame:
    /// the section drop-downs must not pop up over it.
    pub(crate) static MENU_OPEN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// An item of a hover drop-down under a top section, as in Steam: only the text on a narrow list
/// (a pale plate and dark text under the mouse); the open page is blue.
pub(crate) fn drop_item(ui: &mut egui::Ui, text: &str, on: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 27.0), egui::Sense::click());
    let hover = resp.hovered();
    if hover {
        ui.painter().rect_filled(rect, 0.0, theme::MENU_HOVER);
    }
    let color = if hover { theme::MENU_HOVER_TEXT } else if on { theme::ACCENT_HOVER() } else { theme::TEXT };
    ui.painter().text(rect.left_center() + egui::vec2(DROP_PAD, 0.0), egui::Align2::LEFT_CENTER, text, drop_font(), color);
    resp
}

const DROP_PAD: f32 = 14.0;

fn drop_font() -> egui::FontId {
    egui::FontId::proportional(13.0)
}

/// Make a hover drop-down exactly as wide as its longest line.
pub(crate) fn drop_fit<'a>(ui: &mut egui::Ui, lines: impl Iterator<Item = &'a str>) {
    let w = lines.map(|t| ui.painter().layout_no_wrap(t.to_string(), drop_font(), theme::TEXT).size().x).fold(60.0, f32::max);
    ui.set_width(w.ceil() + DROP_PAD * 2.0);
}

/// What a drop-down item does.
#[derive(Clone, Copy)]
pub(crate) enum Go {
    StoreTab(Tab),
    News,
    Points,
    Cart,
    LibHome,
    Collections,
    Downloads,
    Screenshots,
    Stats,
    Storage,
    Music,
    Hub,
    Forums,
    Workshops,
    Market,
    Activity,
    Groups,
    Discussions,
    Workshop,
    Profile,
    Friends,
    Inventory,
    Badges,
    Family,
}

/// A page of the program for the back / forward history.
#[derive(Clone, PartialEq)]
pub struct Place {
    view: View,
    game: Option<u32>,
    collections: bool,
    store: Option<crate::storewin::StorePlace>,
    person: Option<u64>,
    /// A section of a person (badges, reviews...) and the game hub that was open.
    section: Option<(u64, String, crate::person::Tab)>,
    hub: Option<(u32, String)>,
    news: Option<std::sync::Arc<crate::newsfeed::FeedItem>>,
}

impl Place {
    pub fn library() -> Self {
        Place { view: View::Library, game: None, collections: false, store: None, person: None, section: None, hub: None, news: None }
    }
}

/// A list that drops down from an item of a bar on hover, as in Steam. `click`: a click opens it at
/// once (an item without a page of its own); otherwise the click is the item's own and closes it.
/// `add` draws the contents and returns true when something was chosen.
pub(crate) fn hover_panel(ui: &egui::Ui, id: egui::Id, item: &egui::Response, click: bool, add: impl FnOnce(&mut egui::Ui) -> bool) {
    let ctx = ui.ctx().clone();
    let prev: Option<egui::Rect> = ctx.data(|d| d.get_temp(id));
    let pointer = ctx.pointer_hover_pos();
    let over = |r: egui::Rect| pointer.is_some_and(|p| r.contains(p));
    // A bridge between the item and the list, so moving the mouse down does not close it.
    let bridge = egui::Rect::from_min_max(item.rect.left_bottom() - egui::vec2(0.0, 2.0), item.rect.right_bottom() + egui::vec2(0.0, 4.0));
    // Open only after the mouse rested on the item a moment (passing over the bar opens nothing),
    // not right after a click on the item, and not while another menu is open.
    let (since_id, clicked_id) = (id.with("since"), id.with("clicked"));
    let now = ctx.input(|i| i.time);
    if item.clicked() && !click {
        ctx.data_mut(|d| d.insert_temp(clicked_id, true));
    }
    let hovering = item.hovered() || over(bridge);
    if !hovering {
        ctx.data_mut(|d| {
            d.remove::<f64>(since_id);
            d.remove::<bool>(clicked_id);
        });
    }
    let since: f64 = if hovering { ctx.data_mut(|d| *d.get_temp_mut_or_insert_with(since_id, || now)) } else { now };
    let suppressed = ctx.data(|d| d.get_temp::<bool>(clicked_id).unwrap_or(false)) || MENU_OPEN.with(|m| m.get()) || ctx.memory(|m| m.any_popup_open());
    let rested = now - since >= 0.25 || (click && item.clicked());
    if hovering && !rested && prev.is_none() {
        ctx.request_repaint_after(std::time::Duration::from_millis(260));
    }
    // The search field has the keyboard: the user types, the lists do not get in the way.
    let open = !suppressed && ((hovering && (rested || prev.is_some())) || prev.is_some_and(|r| over(r.expand(6.0))));
    if !open {
        if prev.is_some() {
            ctx.data_mut(|d| d.remove::<egui::Rect>(id));
        }
        return;
    }
    let mut chosen = false;
    let area = egui::Area::new(id.with("area"))
        .order(egui::Order::Foreground)
        .constrain(true)
        .fixed_pos(item.rect.left_bottom() + egui::vec2(0.0, 2.0))
        .show(&ctx, |ui| {
            egui::Frame::popup(ui.style()).fill(theme::MENU()).inner_margin(egui::Margin::symmetric(0.0, 5.0)).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                chosen = add(ui);
            });
        });
    ctx.data_mut(|d| {
        d.insert_temp(id, area.response.rect);
        if chosen {
            d.remove::<egui::Rect>(id);
            d.insert_temp(clicked_id, true);
        }
    });
}

impl Go {
    /// A line above this item: another kind of pages begins.
    fn group_start(self) -> bool {
        matches!(self, Go::News | Go::Screenshots | Go::Activity | Go::Discussions | Go::Inventory)
    }
}

impl LauncherApp {
    /// Profile name for the top bar: the Steam name (if already known), otherwise "PROFILE".
    fn profile_label(&mut self, ui: &egui::Ui, net: &NetState) -> String {
        let Some(me) = net.my_id else { return tr!("ПРОФИЛЬ", "PROFILE").into() };
        match net.profiles.get(&me) {
            Some(Ok(p)) => p.persona_name.clone().filter(|n| !n.trim().is_empty()).map(|n| crate::richtext::fix(ui, &n).to_uppercase()),
            Some(Err(_)) => None,
            None => {
                if !self.own_profile_asked {
                    self.own_profile_asked = true;
                    let _ = self.tx.send(crate::net::Cmd::Social(crate::social::SocialCmd::Profile(me)));
                }
                None
            }
        }
        .unwrap_or_else(|| tr!("ПРОФИЛЬ", "PROFILE").into())
    }

    /// The page that is open now.
    pub(crate) fn place(&self) -> Place {
        Place {
            view: self.view,
            game: self.lib_page,
            collections: self.collections_page,
            store: self.store_win.as_ref().filter(|_| self.view == View::Store).map(|w| w.place()),
            person: self.social_ui.profile.filter(|_| self.view == View::Profile),
            section: self.person_ui.who.clone().filter(|_| self.view == View::Person),
            hub: self.community_ui.appid.clone().filter(|_| self.view == View::Community),
            news: self.news_ui.reader.clone().filter(|_| self.view == View::News),
        }
    }

    /// Back / forward history, as in Steam: every change of the page is remembered (store pages too).
    pub(crate) fn nav_history_tick(&mut self) {
        let cur = self.place();
        if cur != self.nav_last {
            let old = std::mem::replace(&mut self.nav_last, cur);
            self.nav_back.push(old);
            if self.nav_back.len() > 50 {
                self.nav_back.remove(0);
            }
            self.nav_fwd.clear();
        }
    }

    /// The arrow "back" (also "< Back" links on the pages); the library when there is nowhere to go.
    pub(crate) fn step_back(&mut self) {
        self.nav_history_tick();
        let to = self.nav_back.pop().unwrap_or_else(Place::library);
        self.nav_fwd.push(self.nav_last.clone());
        self.nav_go(to);
    }

    fn step_forward(&mut self) {
        if let Some(to) = self.nav_fwd.pop() {
            self.nav_back.push(self.nav_last.clone());
            self.nav_go(to);
        }
    }

    fn nav_go(&mut self, to: Place) {
        self.view = to.view;
        self.lib_page = to.game;
        self.collections_page = to.collections;
        self.news_ui.reader = to.news;
        if let Some(p) = to.store {
            self.store_win.get_or_insert_with(crate::storewin::StoreWin::new).go_place(p);
        }
        if to.person.is_some() {
            self.social_ui.profile = to.person;
        }
        if let Some((id, name, tab)) = to.section {
            self.open_person(id, name, tab);
        }
        if let Some((app, name)) = to.hub.filter(|h| self.community_ui.appid.as_ref() != Some(h)) {
            self.open_community(app, name);
        }
        // A page whose own state was already closed is opened again, or (when it cannot be:
        // achievements, a group, discussions of a game) the library is shown instead of an empty page.
        match to.view {
            View::Screenshots if self.shots_win.is_none() => self.open_shots(None),
            View::Storage if self.storage_win.is_none() => self.open_storage(),
            View::Achievements if self.ach_open.is_none() => self.view = View::Library,
            View::Group if self.group_ui.url.is_none() => self.view = View::Library,
            View::Community if self.community_ui.appid.is_none() => self.view = View::Library,
            _ => {}
        }
        self.nav_last = self.place();
    }

    /// The whole top of the window, as in Steam: a row of text menus (window buttons, notifications
    /// and the account on the right), then back / forward and the sections.
    pub(crate) fn title_rows(&mut self, ui: &mut egui::Ui, net: &NetState) {
        self.nav_history_tick();
        MENU_OPEN.with(|m| m.set(false));
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            // ----- Row 1: menus -----
            ui.horizontal(|ui| {
                ui.set_height(28.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    crate::winframe::window_buttons(ui, 28.0);
                    if net.account.is_some() {
                        ui.add_space(6.0);
                        self.account_chip(ui, net);
                        ui.add_space(4.0);
                        self.steam_notifs_button(ui, net);
                    }
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 0.0;
                        self.menu_bar(ui, net);
                    });
                });
            });
            // ----- Row 2: back / forward and the sections -----
            ui.horizontal(|ui| {
                ui.set_height(36.0);
                ui.spacing_mut().item_spacing.x = 2.0;
                let back = theme::bare_icon(ui, theme::icon_back, 22.0, !self.nav_back.is_empty(), false).on_hover_text(tr!("Назад", "Back"));
                // The side buttons of the mouse and Alt+arrows work as in a browser.
                let (mb, mf) = ui.input(|i| {
                    (
                        i.pointer.button_clicked(egui::PointerButton::Extra1) || (i.modifiers.alt && i.key_pressed(egui::Key::ArrowLeft)),
                        i.pointer.button_clicked(egui::PointerButton::Extra2) || (i.modifiers.alt && i.key_pressed(egui::Key::ArrowRight)),
                    )
                });
                if (back.clicked() || mb) && !self.nav_back.is_empty() {
                    self.step_back();
                }
                let fwd = theme::bare_icon(ui, theme::icon_forward, 22.0, !self.nav_fwd.is_empty(), false).on_hover_text(tr!("Вперед", "Forward"));
                if fwd.clicked() || mf {
                    self.step_forward();
                }
                ui.add_space(8.0);
                if net.account.is_some() {
                    self.sections(ui, net);
                } else {
                    self.account_panel(ui, net);
                }
            });
        });
    }

    /// STORE, LIBRARY, COMMUNITY, profile name - each with a drop-down of its pages on hover (as in Steam).
    fn sections(&mut self, ui: &mut egui::Ui, net: &NetState) {
        let ctrl = ui.input(|i| i.modifiers.ctrl);
        let market = self.view == View::Inventory && self.inv_on_market();
        let section = if market { Some(Section::Community) } else { section_of(self.view) };
        let full = !self.settings.games_only;
        if full {
            let r = top_item(ui, section == Some(Section::Store), tr!("Магазин", "Store"));
            if r.clicked() {
                self.open_store(None, ctrl);
            }
            self.drop_down(ui, &r, Section::Store, net);
        }
        let r = top_item(ui, section == Some(Section::Library), tr!("Библиотека", "Library"));
        if r.clicked() {
            self.close_extras(View::Library);
            self.view = View::Library;
            self.lib_page = None;
            self.collections_page = false;
        }
        self.drop_down(ui, &r, Section::Library, net);
        if full {
            let r = top_item(ui, section == Some(Section::Community), tr!("Сообщество", "Community"));
            if r.clicked() {
                self.open_hub();
            }
            self.drop_down(ui, &r, Section::Community, net);
            let name = self.profile_label(ui, net);
            let r = top_item(ui, section == Some(Section::Profile), &name);
            if r.clicked() {
                if let Some(me) = net.my_id {
                    self.open_profile(me, net);
                }
            }
            self.drop_down(ui, &r, Section::Profile, net);
        }
    }

    /// The pages of a section in a drop-down that opens on hover and stays while the mouse is over it.
    pub(crate) fn drop_down(&mut self, ui: &mut egui::Ui, item: &egui::Response, s: Section, net: &NetState) {
        let mut go: Option<Go> = None;
        let items = self.drop_items(s, net);
        hover_panel(ui, egui::Id::new(("nav_drop", s as u8)), item, false, |ui| {
            drop_fit(ui, items.iter().map(|i| i.0.as_str()));
            for (label, g, on) in items {
                if g.group_start() {
                    theme::menu_sep(ui);
                }
                if drop_item(ui, &label, on).clicked() {
                    go = Some(g);
                }
            }
            go.is_some()
        });
        if let Some(g) = go {
            self.go(g, net, ui.input(|i| i.modifiers.ctrl));
        }
    }

    /// The address on Steam's sites of what is open now, to send it to somebody.
    pub(crate) fn page_address(&self, net: &NetState) -> Option<String> {
        const COMMUNITY: &str = "https://steamcommunity.com";
        match self.view {
            View::Store => Some(self.store_win.as_ref()?.address()),
            View::Library => self.lib_page.filter(|a| !crate::custom::is_custom(*a)).map(|a| format!("https://store.steampowered.com/app/{a}/")),
            View::Profile => self.social_ui.profile.or(net.my_id).map(|id| format!("{COMMUNITY}/profiles/{id}/")),
            View::Person => self.person_ui.who.as_ref().map(|(id, _, tab)| tab.link(*id)),
            View::Community => {
                let (app, _) = self.community_ui.appid.as_ref()?;
                if let Some(Ok(t)) = net.comm_topic.as_ref() {
                    return Some(t.url.clone());
                }
                if let Some(Ok(g)) = net.comm_guide.as_ref() {
                    return Some(format!("{COMMUNITY}/sharedfiles/filedetails/?id={}", g.id));
                }
                Some(format!("{COMMUNITY}/app/{app}/"))
            }
            View::Workshop => match (self.ws_ui.item, self.ws_open.as_ref()) {
                (Some(id), _) => Some(crate::modpage::page_url(id)),
                (None, Some((app, _))) => Some(format!("{COMMUNITY}/app/{app}/workshop/")),
                (None, None) => Some(format!("{COMMUNITY}/workshop/")),
            },
            View::Group => match net.comm_topic.as_ref() {
                Some(Ok(t)) => Some(t.url.clone()),
                _ => self.group_ui.url.clone(),
            },
            View::News => self.news_ui.reader.as_ref().map(|n| n.url.clone()),
            View::Hub => Some(format!("{COMMUNITY}/")),
            View::Forums => match (net.comm_topic.as_ref(), &self.forums_ui.open) {
                (Some(Ok(t)), _) => Some(t.url.clone()),
                (_, Some(f)) => Some(f.key.url.clone()),
                _ => Some(crate::forum::HOME.into()),
            },
            View::Inventory if self.inv_on_market() => Some(format!("{COMMUNITY}/market/")),
            View::Points => Some("https://store.steampowered.com/points/shop/".into()),
            _ => None,
        }
        .filter(|a| a.starts_with("https://"))
    }

    fn drop_items(&self, s: Section, net: &NetState) -> Vec<(String, Go, bool)> {
        let v = self.view;
        let tab = self.store_win.as_ref().map(|w| w.tab());
        let in_store = v == View::Store && !self.store_detached;
        match s {
            Section::Store => vec![
                (tr!("Главная", "Home").to_string(), Go::StoreTab(Tab::Home), in_store && tab == Some(Tab::Home)),
                (tr!("Скидки", "Specials").to_string(), Go::StoreTab(Tab::Deals), in_store && matches!(tab, Some(Tab::Deals) | Some(Tab::Events))),
                (tr!("Чарты", "Charts").to_string(), Go::StoreTab(Tab::Charts), in_store && tab == Some(Tab::Charts)),
                (tr!("Рекомендации", "Recommendations").to_string(), Go::StoreTab(Tab::Discovery), in_store && tab == Some(Tab::Discovery)),
                (tr!("Список желаемого", "Wishlist").to_string(), Go::StoreTab(Tab::Wishlist), in_store && tab == Some(Tab::Wishlist)),
                (tr!("Новости", "News").to_string(), Go::News, v == View::News),
                (tr!("Магазин очков", "Points Shop").to_string(), Go::Points, v == View::Points),
                (tr!("Корзина", "Cart").to_string(), Go::Cart, v == View::Cart),
            ],
            Section::Library => vec![
                (tr!("Главная", "Home").to_string(), Go::LibHome, v == View::Library && self.lib_page.is_none() && !self.collections_page),
                (tr!("Коллекции", "Collections").to_string(), Go::Collections, v == View::Library && self.collections_page),
                (tr!("Загрузки", "Downloads").to_string(), Go::Downloads, v == View::Downloads),
                (tr!("Скриншоты", "Screenshots").to_string(), Go::Screenshots, v == View::Screenshots),
                (tr!("Статистика", "Statistics").to_string(), Go::Stats, v == View::Stats),
                (tr!("Хранилище", "Storage").to_string(), Go::Storage, v == View::Storage),
                (tr!("Саундтреки", "Soundtracks").to_string(), Go::Music, v == View::Music),
            ],
            Section::Community => {
                let mut l = vec![
                    (tr!("Главная", "Home").to_string(), Go::Hub, v == View::Hub),
                    (tr!("Обсуждения", "Discussions").to_string(), Go::Forums, v == View::Forums),
                    (tr!("Мастерская", "Workshop").to_string(), Go::Workshops, v == View::Workshop && self.ws_open.is_none()),
                    (tr!("Торговая площадка", "Market").to_string(), Go::Market, v == View::Inventory && self.inv_on_market()),
                    (tr!("Активность друзей", "Friends activity").to_string(), Go::Activity, v == View::Activity),
                    (tr!("Групповые чаты", "Group chats").to_string(), Go::Groups, v == View::Groups),
                ];
                if let Some((_, name)) = &self.community_ui.appid {
                    l.push((format!("{}: {name}", tr!("Сообщество", "Community")), Go::Discussions, v == View::Community));
                }
                if let Some((_, name)) = self.ws_open.as_ref().filter(|_| !self.ws_detached) {
                    l.push((format!("{}: {name}", tr!("Мастерская", "Workshop")), Go::Workshop, v == View::Workshop));
                }
                l
            }
            Section::Profile => vec![
                (tr!("Профиль", "Profile").to_string(), Go::Profile, v == View::Profile && self.social_ui.profile == net.my_id),
                (tr!("Друзья", "Friends").to_string(), Go::Friends, v == View::Friends),
                (tr!("Инвентарь", "Inventory").to_string(), Go::Inventory, v == View::Inventory && !self.inv_on_market()),
                (tr!("Значки и карточки", "Badges").to_string(), Go::Badges, v == View::Badges),
                (tr!("Семья Steam", "Steam Family").to_string(), Go::Family, v == View::Family),
            ],
        }
    }

    pub(crate) fn go(&mut self, g: Go, net: &NetState, ctrl: bool) {
        match g {
            Go::StoreTab(t) => {
                self.open_store(None, ctrl);
                if let Some(w) = self.store_win.as_mut() {
                    w.set_tab(t);
                }
            }
            Go::News => {
                self.close_extras(View::News);
                self.view = View::News;
            }
            Go::Points => self.open_points(),
            Go::Cart => self.open_cart(),
            Go::LibHome => {
                self.close_extras(View::Library);
                self.view = View::Library;
                self.lib_page = None;
                self.collections_page = false;
            }
            Go::Collections => {
                self.close_extras(View::Library);
                self.view = View::Library;
                self.lib_page = None;
                self.collections_page = true;
            }
            Go::Downloads => {
                self.close_extras(View::Downloads);
                self.view = View::Downloads;
            }
            Go::Screenshots => self.open_shots(None),
            Go::Stats => self.open_stats(),
            Go::Storage => self.open_storage(),
            Go::Music => self.open_music(),
            Go::Hub => self.open_hub(),
            Go::Forums => self.open_forums(None),
            Go::Market => self.open_market(),
            Go::Activity => self.open_activity(),
            Go::Groups => self.open_groups(),
            Go::Discussions => self.view = View::Community,
            Go::Workshop => self.view = View::Workshop,
            Go::Workshops => self.open_workshops(),
            Go::Profile => {
                if let Some(me) = net.my_id {
                    self.open_profile(me, net);
                }
            }
            Go::Friends => self.open_friends_page(0),
            Go::Inventory => self.open_inventory(ctrl),
            Go::Badges => self.open_badges(),
            Go::Family => self.open_family(),
        }
    }

    /// The account on the right of the first row: avatar, name and wallet, with a menu (as in Steam).
    fn account_chip(&mut self, ui: &mut egui::Ui, net: &NetState) {
        let me = net.my_id.and_then(|m| net.profiles.get(&m)).and_then(|p| p.as_ref().ok());
        let name = me.and_then(|p| p.persona_name.clone()).filter(|n| !n.trim().is_empty()).unwrap_or_else(|| net.account.clone().unwrap_or_default());
        // Demo mode (screenshots): no real name and no wallet.
        let name = if crate::demo::on() { "Vaporust".to_string() } else { crate::richtext::fix(ui, &name) };
        let wallet = net
            .inv
            .lock()
            .unwrap()
            .wallet
            .as_ref()
            .and_then(|w| w.as_ref().ok())
            .map(|w| crate::invent::money(w.balance_cents, w.currency))
            .filter(|_| !crate::demo::on());
        // The wallet is loaded once per account right away, as Steam shows it next to the name.
        if wallet.is_none() && net.my_id.is_some() {
            let mut asked = WALLET_ASKED.lock().unwrap();
            if *asked != net.my_id {
                *asked = net.my_id;
                let _ = self.tx.send(crate::net::Cmd::Inv(crate::invent::InvCmd::Wallet));
            }
        }
        let wallet_text = wallet.clone();
        let galley = ui.painter().layout_no_wrap(name.clone(), egui::FontId::proportional(12.5), egui::Color32::WHITE);
        let wallet_g = wallet.map(|w| ui.painter().layout_no_wrap(w, egui::FontId::proportional(12.0), egui::Color32::WHITE));
        let w = 22.0 + 6.0 + galley.size().x + 14.0 + wallet_g.as_ref().map_or(0.0, |g| g.size().x + 8.0) + 8.0;
        let b = egui::Button::new("").frame(false).min_size(egui::vec2(w, 24.0));
        let mut action: Option<u8> = None;
        let r = egui::menu::menu_custom_button(ui, b, |ui| {
            theme::menu_style(ui);
            if theme::menu_item(ui, tr!("Открыть профиль", "View my profile")) {
                action = Some(0);
            }
            if theme::menu_item(ui, tr!("Об аккаунте", "Account details")) {
                action = Some(1);
            }
            if let Some(w) = &wallet_text {
                if theme::menu_item(ui, trf!("Мой кошелек: {w}", "My wallet: {w}")) {
                    action = Some(5);
                }
            }
            if theme::menu_item(ui, tr!("История покупок", "Purchase History")) {
                action = Some(5);
            }
            if theme::menu_item(ui, tr!("Предпочтения магазина", "Store preferences")) {
                action = Some(6);
            }
            if theme::menu_item(ui, tr!("Редактировать профиль", "Edit profile")) {
                action = Some(2);
            }
            theme::menu_sep(ui);
            if theme::menu_item(ui, tr!("Сменить аккаунт...", "Change account...")) {
                action = Some(3);
            }
            if theme::menu_item_on(ui, !net.busy, tr!("Выйти из аккаунта", "Sign out")) {
                action = Some(4);
            }
        });
        if r.inner.is_some() {
            MENU_OPEN.with(|m| m.set(true));
        }
        let rect = r.response.rect;
        let hovered = r.response.hovered();
        // As in Steam: the account sits on its own dark plate, lighter under the mouse.
        ui.painter().rect_filled(rect, 2.0, if hovered { theme::BUTTON_HOVER() } else { theme::lerp_color(theme::TOP(), theme::BUTTON(), 0.55) });
        let p = ui.painter();
        let av = egui::Rect::from_min_size(egui::pos2(rect.left() + 3.0, rect.center().y - 10.0), egui::vec2(20.0, 20.0));
        p.rect_filled(av, 2.0, theme::BUTTON());
        if let Some(url) = me.and_then(|p| p.avatar_url.clone()) {
            crate::looks::face(ui, av, net.my_id.unwrap_or(0), &url);
        }
        let mut x = av.right() + 6.0;
        let color = if hovered { egui::Color32::WHITE } else { theme::ONLINE };
        let gw = galley.size().x;
        ui.painter().galley_with_override_text_color(egui::pos2(x, rect.center().y - galley.size().y / 2.0), galley, color);
        x += gw + 2.0;
        theme::icon_caret(ui.painter(), egui::Rect::from_center_size(egui::pos2(x + 5.0, rect.center().y + 1.0), egui::vec2(10.0, 10.0)), theme::WEAK);
        x += 14.0;
        if let Some(g) = wallet_g {
            ui.painter().galley_with_override_text_color(egui::pos2(x, rect.center().y - g.size().y / 2.0), g, theme::WEAK);
        }
        match action {
            Some(0) => {
                if let Some(me) = net.my_id {
                    self.open_profile(me, net);
                }
            }
            Some(1) => self.open_settings(Sect::Account),
            Some(2) => self.open_profile_edit(),
            Some(3) => self.accounts_open = true,
            Some(4) => {
                let _ = self.tx.send(crate::net::Cmd::Logout);
            }
            Some(5) => self.open_history(),
            Some(6) => self.open_settings(Sect::Store),
            _ => {}
        }
    }

    /// The text menus of the first row: Vaporust, View, Friends, Games, Help (like Steam, View, Friends, Games, Help).
    fn menu_bar(&mut self, ui: &mut egui::Ui, net: &NetState) {
        let launching = self.launching.load(std::sync::atomic::Ordering::Relaxed);
        let closing = self.closing.load(std::sync::atomic::Ordering::Relaxed);
        let steam_running = !closing && self.steam_running();
        let running = crate::local::RUNNING.lock().unwrap().clone().filter(|_| launching && !closing);
        let force_ok = running.as_ref().is_some_and(|(a, _, _)| {
            self.stop_asked.is_some_and(|(id, t)| id == *a && t.elapsed() >= std::time::Duration::from_secs(10))
        });
        let logged_in = net.account.is_some();
        let ctrl = ui.input(|i| i.modifiers.ctrl);
        // The program icon, as the Steam logo at the start of the row.
        let (r, _) = ui.allocate_exact_size(egui::vec2(22.0, 22.0), egui::Sense::hover());
        egui::Image::new(egui::include_image!("../assets/logo.png")).paint_quiet(ui, r.shrink(3.0));
        menu_title(ui, "Vaporust", |ui| {
            // What runs now comes first: closing the game or Steam is what this menu is opened for then.
            if let Some((appid, name, _)) = &running {
                if theme::menu_item(ui, trf!("Закрыть «{name}»", "Close \"{name}\"")) {
                    self.stop_running(*appid, false);
                }
                if force_ok && theme::menu_item(ui, tr!("Закрыть игру принудительно", "Force-close the game")) {
                    self.stop_running(*appid, true);
                }
            }
            if launching && !running.as_ref().is_some_and(|r| crate::custom::is_custom(r.0)) {
                let b = ui
                    .button(tr!("Перестать следить за игрой", "Stop following the game"))
                    .on_hover_text(tr!("Запасной выход, если Vaporust не заметил закрытия игры.\nSteam остается открытым.", "A fallback if Vaporust did not notice the game closing.\nSteam stays open."));
                if b.clicked() {
                    self.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
                    ui.close_menu();
                }
            }
            if steam_running && theme::menu_item(ui, tr!("Закрыть Steam", "Close Steam")) {
                self.close_steam(ui.ctx());
            }
            if running.is_some() || launching || steam_running {
                theme::menu_sep(ui);
            }
            if theme::menu_item(ui, tr!("Сменить аккаунт...", "Change account...")) {
                self.accounts_open = true;
            }
            if logged_in && theme::menu_item_on(ui, !net.busy, tr!("Выйти из аккаунта", "Sign out")) {
                let _ = self.tx.send(crate::net::Cmd::Logout);
            }
            if logged_in && theme::menu_item_on(ui, !net.busy, tr!("Перейти в автономный режим", "Go offline")) {
                self.close_extras(View::Library);
                self.view = View::Library;
                let _ = self.tx.send(crate::net::Cmd::GoOffline);
            }
            if net.offline && net.stay_offline && theme::menu_item_on(ui, !net.busy, tr!("Выйти в сеть", "Go online")) {
                self.go_online();
            }
            theme::menu_sep(ui);
            self.plugin_pages_menu(ui);
            if theme::menu_item(ui, tr!("Резервные копии игр...", "Backup and Restore Games...")) {
                self.backup_ui.open = true;
            }
            if theme::menu_item(ui, tr!("Проверить обновления", "Check for updates")) {
                self.check_updates_now(ui.ctx());
            }
            if theme::menu_item(ui, tr!("Настройки", "Settings")) {
                self.close_extras(View::Settings);
                self.view = View::Settings;
            }
            theme::menu_sep(ui);
            if theme::menu_item(ui, tr!("Выход", "Exit")) {
                crate::tray::request_exit();
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
            }
        });
        let social = logged_in && !self.settings.games_only;
        menu_title(ui, tr!("Вид", "View"), |ui| {
            let mut to: Option<Go> = None;
            for (text, g) in [
                (tr!("Библиотека", "Library"), Go::LibHome),
                (tr!("Коллекции", "Collections"), Go::Collections),
                (tr!("Саундтреки", "Soundtracks"), Go::Music),
                (tr!("Загрузки", "Downloads"), Go::Downloads),
            ] {
                if theme::menu_item(ui, text) {
                    to = Some(g);
                }
            }
            if logged_in && theme::menu_item(ui, tr!("Скрытые игры", "Hidden games")) {
                self.collection = Some("hidden".into());
                to = Some(Go::LibHome);
            }
            theme::menu_sep(ui);
            // How the library looks: covers or a table (also in "Settings -> Library").
            use crate::settings::View as LibLook;
            for (look, text) in [(LibLook::Grid, tr!("Библиотека плиткой", "Library as covers")), (LibLook::List, tr!("Библиотека таблицей", "Library as a table"))] {
                if theme::menu_check(ui, self.settings.view == look, text) {
                    self.settings.view = look;
                    to = Some(Go::LibHome);
                }
            }
            theme::menu_sep(ui);
            if social && theme::menu_check(ui, self.show_friends, tr!("Друзья и чат", "Friends & Chat")) {
                self.show_friends = !self.show_friends;
            }
            if theme::menu_check(ui, false, "Big Picture") {
                let ctx = ui.ctx().clone();
                self.big_picture_toggle(&ctx, true);
            }
            if theme::menu_check(ui, false, tr!("Малый режим", "Small Mode")) {
                let ctx = ui.ctx().clone();
                self.small_on(&ctx);
            }
            if logged_in && theme::menu_item(ui, tr!("Игровые серверы", "Game Servers")) {
                self.open_servers();
            }
            if social {
                theme::menu_sep(ui);
                for (text, g) in [
                    (tr!("Инвентарь", "Inventory"), Go::Inventory),
                    (tr!("Скриншоты", "Screenshots"), Go::Screenshots),
                    (tr!("Новости", "News"), Go::News),
                ] {
                    if theme::menu_item(ui, text) {
                        to = Some(g);
                    }
                }
            }
            theme::menu_sep(ui);
            let address = self.page_address(net);
            if theme::menu_item_on(ui, address.is_some(), tr!("Копировать ссылку на страницу", "Copy page URL")) {
                if let Some(a) = address {
                    ui.ctx().copy_text(a);
                }
            }
            if let Some(g) = to {
                self.go(g, net, ctrl);
            }
        });
        if social {
            menu_title(ui, tr!("Друзья", "Friends"), |ui| {
                let online = net.roster.read().map(|r| r.values().filter(|f| f.relationship == 3 && f.persona_state.unwrap_or(0) != 0).count()).unwrap_or(0);
                if theme::menu_item(ui, trf!("Список друзей (в сети: {online})", "Friends list ({online} online)")) {
                    self.show_friends = true;
                }
                if theme::menu_item(ui, tr!("Недавние игроки", "Recent players")) {
                    self.open_friends_page(3);
                }
                theme::menu_sep(ui);
                if theme::menu_item(ui, tr!("Добавить друга...", "Add friend...")) {
                    self.social_ui.add_open = true;
                }
                if theme::menu_item(ui, tr!("Изменить имя и аватар...", "Edit profile name and avatar...")) {
                    self.open_profile_edit();
                }
                theme::menu_sep(ui);
                for (state, label) in crate::settings::PERSONAS() {
                    if theme::menu_check(ui, self.settings.persona == state, label) && self.settings.persona != state {
                        self.settings.persona = state;
                        let _ = self.tx.send(crate::net::Cmd::SetPersona(state));
                    }
                }
            });
        }
        menu_title(ui, tr!("Игры", "Games"), |ui| {
            if theme::menu_item(ui, tr!("Библиотека игр", "View games library")) {
                self.go(Go::LibHome, net, false);
            }
            theme::menu_sep(ui);
            if logged_in && theme::menu_item(ui, tr!("Активировать в Steam...", "Activate on Steam...")) {
                self.key_input = Some(String::new());
                self.key_refreshed = false;
                self.net.lock().unwrap().key_result = None;
            }
            if logged_in && theme::menu_item(ui, tr!("Активировать код кошелька...", "Redeem a Steam Wallet Code...")) {
                self.wallet_input = Some(String::new());
                self.net.lock().unwrap().wallet_result = None;
            }
            if logged_in && theme::menu_item(ui, tr!("История покупок", "Purchase History")) {
                self.open_history();
            }
            if logged_in && theme::menu_item(ui, tr!("Подарки и гостевые пропуска...", "Manage Gifts and Guest Passes...")) {
                self.open_inventory_tab(4);
            }
            theme::menu_sep(ui);
            if theme::menu_item(ui, tr!("Добавить стороннюю игру...", "Add a non-Steam game...")) {
                self.custom_edit = Some(crate::custom::Edit { to_steam: self.settings.custom_to_steam, ..Default::default() });
            }
            if theme::menu_item(ui, tr!("Взять сторонние игры из Steam", "Import non-Steam games from Steam")) {
                self.import_steam_shortcuts();
            }
        });
        menu_title(ui, tr!("Справка", "Help"), |ui| {
            if logged_in && theme::menu_item(ui, tr!("Поддержка Steam", "Steam Support")) {
                self.close_extras(View::Support);
                self.view = View::Support;
            }
            if theme::menu_item(ui, tr!("Сведения о системе", "System Information")) {
                self.open_help(crate::helpdocs::SYSTEM);
            }
            theme::menu_sep(ui);
            for (i, d) in crate::helpdocs::DOCS().iter().enumerate() {
                if theme::menu_item(ui, d.0) {
                    self.open_help(i);
                }
            }
            theme::menu_sep(ui);
            if theme::menu_item(ui, tr!("Сообщить об ошибке...", "Report a problem...")) {
                self.open_settings(Sect::About);
            }
            if theme::menu_item(ui, tr!("Vaporust на GitHub", "Vaporust on GitHub")) {
                crate::util::open_url(ui.ctx(), "https://github.com/felixsmtnk/Vaporust");
            }
            theme::menu_sep(ui);
            if theme::menu_item(ui, tr!("О программе", "About")) {
                self.open_settings(Sect::About);
            }
        });
    }
}

/// Which account the wallet was asked for (once per login).
static WALLET_ASKED: std::sync::Mutex<Option<u64>> = std::sync::Mutex::new(None);

/// After a logout or an account change the wallet is asked again.
pub(crate) fn reset_wallet_asked() {
    *WALLET_ASKED.lock().unwrap() = None;
}
