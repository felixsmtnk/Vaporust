//! "Steam Store" window (a separate Windows window): search, discounts, wishlist
//! and the game page (price, description, screenshots, news, reviews, similar games).
//! Purchase happens on the Steam page in a browser: the launcher does not process payments.

use crate::net::{Cmd, NetState};
use crate::store::{self, StoreCmd};
use crate::{theme, LauncherApp};
use aurelia::steam_client::StoreAppInfo;
use eframe::egui;
use std::collections::HashSet;

#[derive(PartialEq, Clone, Copy)]
pub enum Tab {
    /// Home: shelves of discounts, top sellers, new releases and recommendations.
    Home,
    Search,
    Deals,
    Events,
    Wishlist,
    /// A friend's wishlist (temporary tab).
    FriendWishlist,
    /// Steam charts (which one - StoreWin.chart).
    Charts,
    /// Discovery queue.
    Discovery,
    /// Curators: the ones you follow and the most followed.
    Curators,
}

/// Sorting of store lists.
#[derive(PartialEq, Clone, Copy)]
enum Sort {
    Default,
    Name,
    PriceAsc,
    PriceDesc,
    Discount,
    Reviews,
    Newest,
}

impl Sort {
    const ALL: [Sort; 7] = [Sort::Default, Sort::Name, Sort::PriceAsc, Sort::PriceDesc, Sort::Discount, Sort::Reviews, Sort::Newest];
    fn label(self) -> &'static str {
        match self {
            Sort::Default => tr!("как в Steam", "as in Steam"),
            Sort::Name => tr!("по названию", "by name"),
            Sort::PriceAsc => tr!("сначала дешевые", "cheapest first"),
            Sort::PriceDesc => tr!("сначала дорогие", "most expensive first"),
            Sort::Discount => tr!("по размеру скидки", "by discount"),
            Sort::Reviews => tr!("по отзывам", "by reviews"),
            Sort::Newest => tr!("сначала новые", "newest first"),
        }
    }
}

/// Percent of positive reviews from "Very Positive (83% positive, 4238 reviews)".
fn review_pct(a: &StoreAppInfo) -> i32 {
    a.review_summary
        .as_deref()
        .and_then(|s| s.split('(').nth(1))
        .and_then(|s| s.split('%').next())
        .and_then(|n| n.trim().parse().ok())
        .unwrap_or(-1)
}

/// Price for sorting: free - 0, without a price - at the end.
fn price_key(a: &StoreAppInfo) -> i64 {
    if a.is_free {
        0
    } else {
        a.price_cents.unwrap_or(i64::MAX)
    }
}

/// A page opened over the lists; "< Back" returns to the one below.
#[derive(Clone, Copy, PartialEq)]
enum Page {
    Game(u32),
    /// A bundle (true) or a package.
    Offer(bool, u32),
    /// A curator (clan number).
    Curator(u64),
}

pub struct StoreWin {
    sort: Sort,
    only_discount: bool,
    only_free: bool,
    hide_owned: bool,
    tab: Tab,
    query: String,
    /// Open pages (back - pop the last one).
    pages: Vec<Page>,
    /// Details were already requested (so we do not send a command every frame).
    asked: HashSet<u32>,
    deals_asked: bool,
    events_asked: bool,
    /// Which chart is open (index in store::CHARTS()) and which were already requested.
    chart: u8,
    charts_asked: HashSet<u8>,
    discovery_asked: bool,
    /// Search within the wishlist.
    wish_query: String,
    /// Search suggestions: what was typed, when, what was asked; the list is open.
    sug_typed: String,
    sug_since: f64,
    sug_sent: String,
    sug_open: bool,
    /// Adult-content pages the user chose to open in this session.
    mature_open: HashSet<u32>,
    /// "Gift": the chosen friend for the open game.
    gift_friend: Option<(u64, String)>,
    /// The IsThereAnyDeal key being typed.
    itad_edit: String,
}

const GREEN: egui::Color32 = egui::Color32::from_rgb(140, 200, 80);
const GRAY: egui::Color32 = egui::Color32::from_rgb(150, 150, 150);
const ROW_H: f32 = 88.0;

fn store_url(appid: u32) -> String {
    format!("https://store.steampowered.com/app/{appid}/")
}

/// "Overwhelmingly Positive (96% positive, 118575 reviews)" -> verdict, percent, number of reviews.
/// The verdict comes in the language the store was asked in, sometimes in English.
fn review_parts(s: &str) -> (String, Option<u32>, String) {
    let (verdict, rest) = s.split_once(" (").unwrap_or((s, ""));
    let verdict = match verdict.trim() {
        "Overwhelmingly Positive" => tr!("Крайне положительные", "Overwhelmingly Positive"),
        "Overwhelmingly Negative" => tr!("Крайне отрицательные", "Overwhelmingly Negative"),
        "Mostly Positive" => tr!("В основном положительные", "Mostly Positive"),
        "Mostly Negative" => tr!("В основном отрицательные", "Mostly Negative"),
        "Very Positive" => tr!("Очень положительные", "Very Positive"),
        "Very Negative" => tr!("Очень отрицательные", "Very Negative"),
        "Positive" => tr!("Положительные", "Positive"),
        "Negative" => tr!("Отрицательные", "Negative"),
        "Mixed" => tr!("Смешанные", "Mixed"),
        other => other,
    };
    let percent = rest.split_once('%').and_then(|(p, _)| p.trim().parse().ok());
    let count = rest.split_once(", ").map(|(_, r)| r.split(' ').next().unwrap_or("").to_string()).unwrap_or_default();
    (verdict.to_string(), percent, count)
}

/// The same line in the interface language.
fn review_text(s: &str) -> String {
    match review_parts(s) {
        (verdict, Some(p), n) if !n.is_empty() => trf!("{verdict} ({p}% положительных, {n} отзывов)", "{verdict} ({p}% positive, {n} reviews)"),
        (verdict, ..) => verdict,
    }
}

fn fmt_date(unix: u64) -> String {
    use chrono::{Local, TimeZone};
    Local
        .timestamp_opt(unix as i64, 0)
        .single()
        .map(|t| t.format("%d.%m.%Y").to_string())
        .unwrap_or_default()
}

/// Price considering the discount, free and "coming soon".
fn price_ui(ui: &mut egui::Ui, a: &StoreAppInfo) {
    if a.coming_soon {
        ui.weak(trf!("Скоро{}", "Coming soon{}", a.release_date.as_ref().map(|d| format!(": {}", ru_date(d))).unwrap_or_default()));
    } else if a.is_free {
        ui.label(tr!("Бесплатно", "Free"));
    } else if let Some(p) = &a.price {
        if a.discount_pct > 0 {
            ui.label(
                egui::RichText::new(format!("-{}%", a.discount_pct))
                    .color(egui::Color32::BLACK)
                    .background_color(GREEN),
            );
            if let Some(o) = &a.original_price {
                ui.label(egui::RichText::new(o).strikethrough().color(GRAY));
            }
            ui.strong(p);
        } else {
            ui.label(p);
        }
    } else if a.region_locked {
        ui.weak(tr!("недоступна в регионе", "not available in your region"));
    }
}

impl StoreWin {
    pub fn new() -> Self {
        Self {
            sort: Sort::Default,
            only_discount: false,
            only_free: false,
            hide_owned: false,
            tab: Tab::Home,
            query: String::new(),
            pages: Vec::new(),
            asked: HashSet::new(),
            deals_asked: false,
            events_asked: false,
            chart: 0,
            charts_asked: HashSet::new(),
            discovery_asked: false,
            wish_query: String::new(),
            sug_typed: String::new(),
            sug_since: 0.0,
            sug_sent: String::new(),
            sug_open: false,
            mature_open: HashSet::new(),
            gift_friend: None,
            itad_edit: String::new(),
        }
    }

    /// The store texts were dropped (language change): everything is asked again.
    pub(crate) fn forget_asked(&mut self) {
        self.asked.clear();
        self.deals_asked = false;
        self.events_asked = false;
        self.charts_asked.clear();
        self.discovery_asked = false;
    }
}

impl LauncherApp {
    /// Open the store: in the main window or (detached) in a separate one.
    /// The store on the "Wishlist: <friend>" tab.
    pub(crate) fn open_friend_wishlist(&mut self, id: u64, name: String) {
        self.open_store(None, false);
        self.net.lock().unwrap().store.lock().unwrap().friend_wishlist = Some((id, name, None));
        let _ = self.tx.send(Cmd::Store(StoreCmd::FriendWishlist(id)));
        if let Some(w) = self.store_win.as_mut() {
            w.tab = Tab::FriendWishlist;
            w.pages.clear();
        }
    }

    /// The store on the "Wishlist" tab (click on a discount notification).
    pub(crate) fn open_wishlist(&mut self) {
        self.open_store(None, false);
        if let Some(w) = self.store_win.as_mut() {
            w.tab = Tab::Wishlist;
            w.pages.clear();
        }
    }

    pub(crate) fn open_store(&mut self, page: Option<u32>, detached: bool) {
        if detached {
            self.store_detached = true;
        } else {
            self.store_detached = false;
            self.view = crate::View::Store;
        }
        let win = self.store_win.get_or_insert_with(StoreWin::new);
        if let Some(appid) = page {
            if win.pages.last() != Some(&Page::Game(appid)) {
                win.pages.push(Page::Game(appid));
                let _ = self.tx.send(Cmd::Store(StoreCmd::Page(appid)));
            }
        }
        // Own wishlist - to mark games as "wishlisted".
        let _ = self.tx.send(Cmd::Store(StoreCmd::Wishlist));
    }

    /// The store in a separate window (opened with Ctrl).
    pub(crate) fn store_window(&mut self, ctx: &egui::Context, net: &NetState) {
        if self.store_win.is_none() || !self.store_detached {
            return;
        }
        let closed = ctx.show_viewport_immediate(
            egui::ViewportId::from_hash_of("vaporust_store"),
            egui::ViewportBuilder::default()
                .with_title(tr!("Магазин Steam - Vaporust", "Steam Store - Vaporust"))
                .with_inner_size([900.0, 640.0])
                .with_min_inner_size([600.0, 400.0])
                .with_icon(crate::icons::icon(crate::icons::Kind::Launcher))
                .with_decorations(crate::winframe::system()),
            |ctx, _| {
                crate::winframe::title_bar_auto(ctx);
                egui::CentralPanel::default().frame(egui::Frame::none()).show(ctx, |ui| self.store_contents(ui, net));
                ctx.input(|i| i.viewport().close_requested())
            },
        );
        if closed {
            self.store_win = None;
            self.store_detached = false;
        }
    }

    /// Store contents: both in the main window and in the separate one.
    pub(crate) fn store_contents(&mut self, ui: &mut egui::Ui, net: &NetState) {
        self.cart_count_tick(net);
        let shared = net.store.clone();
        let mut st = shared.lock().unwrap();
        // Price region: saved in settings, otherwise the one Steam determined by IP.
        if st.country.is_empty() {
            if let Some(cc) = self.settings.store_country.clone() {
                st.country = cc;
            }
        }
        let owned: HashSet<u32> = net.owned.iter().map(|g| g.app_id).collect();
        let installed: HashSet<u32> = self.games.iter().filter(|g| g.ready).map(|g| g.appid).collect();
        let wish: HashSet<u32> = match &st.wishlist {
            Some(Ok(l)) => l.iter().copied().collect(),
            _ => HashSet::new(),
        };
        // Friends for "Gift" (people only, by name).
        let mut friends: Vec<(u64, String)> = net
            .roster
            .read()
            .unwrap()
            .values()
            .filter(|f| f.relationship == 3 && (f.steam_id >> 52) & 0xF == 1)
            .map(|f| (f.steam_id, f.nickname.clone().or_else(|| f.persona_name.clone()).unwrap_or_else(crate::social::unknown_name)))
            .collect();
        friends.sort_by_key(|f| f.1.to_lowercase());
        let mut cmds: Vec<Cmd> = Vec::new();
        let mut open_page: Option<u32> = None;
        let mut open_other: Option<Page> = None;
        let mut play: Option<u32> = None;
        let mut close_friend_wish = false;
        let mut install: Option<(u32, String)> = None;
        let Some(w) = self.store_win.as_mut() else { return };
        let cart_n = net.cart.as_ref().and_then(|c| c.as_ref().ok()).map_or(0, |c| c.lines.len());
        let wish_n = wish.len();
        let mut want_cart = false;
        let mut go_other: Option<crate::nav::Go> = None;
        egui::TopBottomPanel::top("store_top").show_separator_line(false).frame(egui::Frame::none().fill(theme::BG()).inner_margin(egui::Margin { left: 0.0, right: 0.0, top: 4.0, bottom: 6.0 })).show_inside(ui, |ui| {
            // The Steam store bar: a blue band with the store sections, the search and Wishlist / Cart.
            let band = ui.painter().add(egui::Shape::Noop);
            // The right part of the band: the search with its button, Wishlist and Cart.
            let narrow = ui.available_width() < if w.pages.is_empty() { 900.0 } else { 1000.0 };
            macro_rules! store_tools {
                ($ui:expr) => {{
                    let ui: &mut egui::Ui = $ui;
                    ui.spacing_mut().item_spacing.x = 6.0;
                    ui.add_space(4.0);
                    // Cart: the blue Steam button, lighter on hover; Wishlist: a band item.
                    let cart = store_bar_button(ui, &trf!("Корзина ({cart_n})", "Cart ({cart_n})"), true);
                    if cart.clicked() {
                        want_cart = true;
                    }
                    if store_bar_button(ui, &trf!("Желаемое ({wish_n})", "Wishlist ({wish_n})"), false).clicked() {
                        w.tab = Tab::Wishlist;
                        w.pages.clear();
                    }
                    // Search: a dark field with a blue magnifier button, as on the Steam store.
                    let (b, _) = ui.allocate_exact_size(egui::vec2(28.0, 26.0), egui::Sense::hover());
                    let go = ui.interact(b, ui.id().with("store_search_go"), egui::Sense::click());
                    ui.painter().rect_filled(b, 2.0, if go.hovered() { theme::ACCENT_HOVER() } else { theme::ACCENT() });
                    theme::icon_search(ui.painter(), b.shrink(6.0), egui::Color32::WHITE);
                    let field = egui::TextEdit::singleline(&mut w.query)
                        .hint_text(search_hint(ui))
                        .desired_width((ui.available_width() * 0.45).clamp(120.0, 260.0))
                        .margin(egui::vec2(8.0, 4.0));
                    let edit = ui.add(field);
                    // Suggestions while typing (after a short pause), as the Steam store search box.
                    let q = w.query.trim().to_string();
                    let now = ui.input(|i| i.time);
                    if edit.changed() {
                        w.sug_open = true;
                    }
                    if w.sug_typed != q {
                        w.sug_typed = q.clone();
                        w.sug_since = now;
                    }
                    if q.chars().count() >= 2 && w.sug_sent != q {
                        if now - w.sug_since >= 0.3 {
                            w.sug_sent = q.clone();
                            cmds.push(Cmd::Store(StoreCmd::Suggest(q.clone())));
                        } else {
                            ui.ctx().request_repaint_after(std::time::Duration::from_millis(320));
                        }
                    }
                    if w.sug_open && q.chars().count() >= 2 {
                        if let Some((_, list)) = st.suggest.as_ref() {
                            let (picked, rect) = suggestion_popup(ui.ctx(), edit.rect, list);
                            if let Some(id) = picked {
                                open_page = Some(id);
                                w.sug_open = false;
                            }
                            // A press anywhere else closes the list.
                            let outside = ui.input(|i| i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|p| !rect.contains(p) && !edit.rect.contains(p)));
                            if outside {
                                w.sug_open = false;
                            }
                        }
                    }
                    if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                        w.sug_open = false;
                    }
                    let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if (enter || go.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()) && !w.query.trim().is_empty() {
                        cmds.push(Cmd::Store(StoreCmd::Search(w.query.trim().to_string())));
                        w.sug_open = false;
                        w.tab = Tab::Search;
                        w.pages.clear();
                    }
                    if st.searching {
                        crate::spin::spinner(ui);
                    }
                }};
            }
            let row = ui.horizontal(|ui| {
                ui.set_height(32.0);
                ui.spacing_mut().item_spacing.x = 2.0;
                ui.add_space(6.0);
                let in_deals = matches!(w.tab, Tab::Deals | Tab::Events);
                for (tab, label) in [
                    (Tab::Home, tr!("Главная", "Home")),
                    (Tab::Deals, tr!("Скидки", "Specials")),
                    (Tab::Charts, tr!("Чарты", "Charts")),
                    (Tab::Discovery, tr!("Рекомендации", "Recommendations")),
                    (Tab::Curators, tr!("Кураторы", "Curators")),
                ] {
                    let on = w.pages.is_empty() && if tab == Tab::Deals { in_deals } else if tab == Tab::Home { matches!(w.tab, Tab::Home | Tab::Search) } else { w.tab == tab };
                    if store_bar_item(ui, label, on).clicked() {
                        if !(tab == Tab::Deals && in_deals) {
                            w.tab = tab;
                        }
                        w.pages.clear();
                    }
                }
                if store_bar_item(ui, tr!("Магазин очков", "Points Shop"), false).clicked() {
                    go_other = Some(crate::nav::Go::Points);
                }
                if store_bar_item(ui, tr!("Новости", "News"), false).clicked() {
                    go_other = Some(crate::nav::Go::News);
                }
                if let Some((_, name, _)) = st.friend_wishlist.clone() {
                    if store_bar_item(ui, &trf!("Желаемое: {name}", "Wishlist: {name}"), w.tab == Tab::FriendWishlist && w.pages.is_empty()).clicked() {
                        w.tab = Tab::FriendWishlist;
                        w.pages.clear();
                    }
                    if ui.small_button("✖").on_hover_text(tr!("Закрыть", "Close")).clicked() {
                        close_friend_wish = true;
                    }
                }
                if !narrow {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| { store_tools!(ui) });
                }
            });
            // A narrow window: the search, Wishlist and Cart go to a second row of the band.
            let row = if narrow {
                let second = ui.horizontal(|ui| {
                    ui.set_height(32.0);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| { store_tools!(ui) });
                });
                let mut r = row; r.response.rect = r.response.rect.union(second.response.rect); r
            } else {
                row
            };
            paint_band(ui, band, row.response.rect);
            // Row 2 (lists only): subsection on the left, region, order and filters on the right.
            // Nothing to choose on the storefront itself: no second row there (the region is in the band).
            if w.pages.is_empty() && !matches!(w.tab, Tab::Home | Tab::Curators) {
                macro_rules! right_group {
                    ($ui:expr) => {{
                        let ui: &mut egui::Ui = $ui;
                        if !matches!(w.tab, Tab::Home) {
                            let active = [w.only_discount, w.only_free, w.hide_owned].iter().filter(|b| **b).count();
                            let label = if active > 0 { trf!("Фильтры ({active})", "Filters ({active})") } else { tr!("Фильтры", "Filters").to_string() };
                            ui.menu_button(label, |ui| {
                                crate::theme::switch(ui, true, &mut w.only_discount, tr!("Только со скидкой", "Discounted only"));
                                crate::theme::switch(ui, true, &mut w.only_free, tr!("Только бесплатные", "Free only"));
                                crate::theme::switch(ui, true, &mut w.hide_owned, tr!("Скрыть купленные", "Hide owned"));
                            });
                            egui::ComboBox::from_id_salt("store_sort").selected_text(w.sort.label()).show_ui(ui, |ui| {
                                for s in Sort::ALL {
                                    ui.selectable_value(&mut w.sort, s, s.label());
                                }
                            });
                            ui.weak(tr!("Порядок:", "Order:"));
                        }
                    }};
                }
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    match w.tab {
                        Tab::Search => {
                            if crate::theme::text_link(ui, tr!("< К витрине", "< Back to the storefront")).clicked() {
                                w.tab = Tab::Home;
                            }
                        }
                        Tab::Wishlist | Tab::FriendWishlist => {
                            theme::search_field(ui, &mut w.wish_query, tr!("Поиск в списке", "Search the list"), 240.0);
                        }
                        Tab::Deals | Tab::Events => {
                            crate::theme::tab_value(ui, &mut w.tab, Tab::Deals, tr!("Популярное со скидкой", "Popular discounted"))
                                .on_hover_text(tr!("Самые продаваемые игры в вашем регионе, на которые сейчас есть скидка", "The best-selling games in your region that are on sale now"));
                            crate::theme::tab_value(ui, &mut w.tab, Tab::Events, tr!("Акции Steam", "Steam events"))
                                .on_hover_text(tr!("Скидка дня, скидки недели и выходных, бесплатные выходные, новинки", "Daily deal, weekly and weekend deals, free weekends, new releases"));
                        }
                        Tab::Charts => {
                            for (i, (name, hint)) in store::CHARTS().iter().enumerate() {
                                crate::theme::tab_value(ui, &mut w.chart, i as u8, *name).on_hover_text(*hint);
                            }
                        }
                        Tab::Discovery => {
                            let current: Vec<u32> = st.discovery.as_ref().and_then(|r| r.as_ref().ok()).cloned().unwrap_or_default();
                            if ui
                                .button(tr!("Другие игры", "Other games"))
                                .on_hover_text(tr!("Отметить эти игры просмотренными (как «Далее» в Steam) и подобрать новые", "Mark these games as viewed (like \"Next\" in Steam) and pick new ones"))
                                .clicked()
                            {
                                cmds.push(Cmd::Store(StoreCmd::Discovery { rebuild: false, skip: current }));
                            }
                        }
                        Tab::Home | Tab::Curators => {}
                    }
                    if !narrow {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| right_group!(ui));
                    }
                });
                // A narrow window: region, filters and order on their own row (otherwise they overlap).
                if narrow {
                    ui.horizontal(|ui| ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| right_group!(ui)));
                }
            }
            if let Some(e) = &st.error {
                ui.colored_label(crate::theme::ERROR, e);
            }
        });

        egui::CentralPanel::default().frame(egui::Frame::none().inner_margin(egui::Margin { left: 0.0, right: 0.0, top: 4.0, bottom: 0.0 })).show_inside(ui, |ui| {
            match w.pages.last() {
                Some(&Page::Curator(id)) => {
                    if curator_view(ui, id, &st, &mut cmds, &mut open_page) {
                        w.pages.pop();
                    }
                    return;
                }
                Some(&Page::Offer(bundle, id)) => {
                    if offer_view(ui, (bundle, id), &st, &owned, &mut cmds, &mut open_page) {
                        w.pages.pop();
                    }
                    return;
                }
                _ => {}
            }
            if let Some(&Page::Game(appid)) = w.pages.last() {
                if theme::text_link(ui, tr!("< Назад", "< Back")).clicked() {
                    w.pages.pop();
                    return;
                }
                // Adult content: ask first, as the Steam store does ("View page" / "Don't ask again").
                if let Some(a) = st.apps.get(&appid) {
                    if !self.settings.mature_ok && !w.mature_open.contains(&appid) && crate::storeextra::is_mature(a) {
                        match mature_gate(ui, &a.name) {
                            Some(true) => {
                                w.mature_open.insert(appid);
                            }
                            Some(false) => {
                                w.pages.pop();
                            }
                            None => {}
                        }
                        if ui.ctx().data_mut(|d| d.remove_temp::<bool>(egui::Id::new("mature_never")).is_some()) {
                            self.settings.mature_ok = true;
                        }
                        return;
                    }
                }
                let mut pc = PageCtx {
                    itad_key: &mut self.settings.itad_key,
                    itad_edit: &mut w.itad_edit,
                    gift_friend: &mut w.gift_friend,
                    friends: &friends,
                    open: &mut open_other,
                };
                game_page(ui, appid, &st, &owned, &installed, &wish, &mut cmds, &mut open_page, &mut play, &mut install, &mut pc);
                return;
            }
            if w.tab == Tab::Curators {
                if st.first_ask("curators") {
                    cmds.push(Cmd::Store(StoreCmd::TopCurators));
                    cmds.push(Cmd::Store(StoreCmd::IgnoredList));
                }
                open_other = curators_view(ui, &st).map(Page::Curator);
                return;
            }
            if w.tab == Tab::Home {
                let mut goto = None;
                let mut missing = Vec::new();
                home_view(ui, w, &st, &owned, &wish, &mut cmds, &mut open_page, &mut goto, &mut missing);
                if !missing.is_empty() {
                    w.asked.extend(missing.iter().copied());
                    cmds.push(Cmd::Store(StoreCmd::Details(missing)));
                }
                if let Some((tab, chart)) = goto {
                    w.tab = tab;
                    if let Some(c) = chart {
                        w.chart = c;
                    }
                }
                return;
            }
            let hint = match w.tab {
                Tab::Deals => Some(tr!("Самые продаваемые игры в вашем регионе, на которые сейчас есть скидка.", "The best-selling games in your region that are on sale now.")),
                Tab::Charts => Some(store::CHARTS()[w.chart as usize].1),
                Tab::Discovery => Some(tr!("Игры, которые Steam подобрал для вас по вашим играм и списку желаемого.", "Games Steam picked for you based on your games and wishlist.")),
                Tab::Events => Some(
                    tr!("Что Steam сейчас продвигает на главной странице: скидка дня, скидки середины недели и \
                     выходных, бесплатные выходные, новинки и обновления. Желтым - вид акции и до какого числа.", "What Steam promotes on its home page now: daily deal, midweek and weekend deals, free weekends, new releases and updates. In yellow - the kind of event and its end date."),
                ),
                _ => None,
            };
            if let Some(h) = hint {
                ui.weak(h);
                ui.add_space(4.0);
            }
            // Labels in the "Steam events" list: what event and until what date.
            let chart_badges: Option<std::collections::HashMap<u32, String>> = match w.tab {
                Tab::Charts => st.charts.get(&w.chart).and_then(|r| r.as_ref().ok()).map(|v| v.iter().cloned().collect()),
                _ => None,
            };
            let badges: std::collections::HashMap<u32, String> = match (&w.tab, &st.events) {
                _ if chart_badges.is_some() => chart_badges.unwrap(),
                (Tab::Events, Some(Ok(v))) => v
                    .iter()
                    .map(|(id, kind, end)| {
                        use chrono::TimeZone;
                        let until = chrono::Local
                            .timestamp_opt(*end as i64, 0)
                            .single()
                            .map(|t| trf!(" · до {}", " · until {}", t.format("%d.%m")))
                            .unwrap_or_default();
                        (*id, format!("{kind}{until}"))
                    })
                    .collect(),
                _ => Default::default(),
            };
            let ids: Option<Result<Vec<u32>, String>> = match w.tab {
                Tab::Home => None,
                Tab::Search => st.search.as_ref().map(|(_, r)| r.clone()),
                Tab::Deals => {
                    if !w.deals_asked && st.deals.is_none() {
                        w.deals_asked = true;
                        cmds.push(Cmd::Store(StoreCmd::Deals));
                    }
                    st.deals.clone()
                }
                Tab::Events => {
                    if !w.events_asked && st.events.is_none() {
                        w.events_asked = true;
                        cmds.push(Cmd::Store(StoreCmd::Events));
                    }
                    st.events.as_ref().map(|r| r.clone().map(|v| v.iter().map(|e| e.0).collect()))
                }
                Tab::Wishlist => st.wishlist.clone(),
                Tab::FriendWishlist => st.friend_wishlist.as_ref().and_then(|f| f.2.clone()),
                Tab::Charts => {
                    if w.charts_asked.insert(w.chart) && !st.charts.contains_key(&w.chart) {
                        cmds.push(Cmd::Store(StoreCmd::Charts(w.chart)));
                    }
                    st.charts.get(&w.chart).map(|r| r.clone().map(|v| v.iter().map(|e| e.0).collect()))
                }
                Tab::Discovery => {
                    if !w.discovery_asked && st.discovery.is_none() {
                        w.discovery_asked = true;
                        cmds.push(Cmd::Store(StoreCmd::Discovery { rebuild: false, skip: Vec::new() }));
                    }
                    st.discovery.clone()
                }
                Tab::Curators => None,
            };
            match ids {
                None if w.tab == Tab::Search => {
                    ui.weak(tr!("Введите название игры и нажмите Enter.", "Enter a game name and press Enter."));
                }
                None => {
                    crate::spin::spinner(ui);
                }
                Some(Err(e)) => {
                    ui.label(trf!("Не удалось загрузить: {e}", "Could not load: {e}"));
                }
                Some(Ok(ids)) if ids.is_empty() => {
                    ui.weak(if st.searching { tr!("Ищу...", "Searching...") } else { tr!("Ничего не найдено.", "Nothing found.") });
                }
                Some(Ok(all)) => {
                    let mut missing = Vec::new();
                    // Filters and sorting need details of all games in the list:
                    // missing ones are loaded, and until they arrive the games are not shown.
                    let q = w.wish_query.trim().to_lowercase();
                    let wish_filter = matches!(w.tab, Tab::Wishlist | Tab::FriendWishlist) && !q.is_empty();
                    let filtering = w.sort != Sort::Default || w.only_discount || w.only_free || w.hide_owned || wish_filter;
                    let ids: Vec<u32> = if filtering {
                        let unknown: Vec<u32> =
                            all.iter().copied().filter(|id| !st.apps.contains_key(id) && !w.asked.contains(id)).collect();
                        missing.extend(unknown);
                        let mut v: Vec<&StoreAppInfo> = all
                            .iter()
                            .filter_map(|id| st.apps.get(id))
                            .filter(|a| !w.only_discount || a.discount_pct > 0)
                            .filter(|a| !w.only_free || a.is_free)
                            .filter(|a| !w.hide_owned || !owned.contains(&a.app_id))
                            .filter(|a| !wish_filter || a.name.to_lowercase().contains(&q))
                            .collect();
                        match w.sort {
                            Sort::Default => {}
                            Sort::Name => v.sort_by_key(|a| a.name.to_lowercase()),
                            Sort::PriceAsc => v.sort_by_key(|a| price_key(a)),
                            Sort::PriceDesc => v.sort_by_key(|a| std::cmp::Reverse(if price_key(a) == i64::MAX { -1 } else { price_key(a) })),
                            Sort::Discount => v.sort_by_key(|a| std::cmp::Reverse(a.discount_pct)),
                            Sort::Reviews => v.sort_by_key(|a| std::cmp::Reverse(review_pct(a))),
                            Sort::Newest => v.sort_by(|a, b| b.release_date.cmp(&a.release_date)),
                        }
                        v.into_iter().map(|a| a.app_id).collect()
                    } else {
                        all.clone()
                    };
                    let loaded = all.iter().filter(|id| st.apps.contains_key(id)).count();
                    ui.horizontal(|ui| {
                        if w.tab == Tab::Wishlist {
                            ui.weak(trf!("Игр в списке желаемого: {}", "Games in the wishlist: {}", all.len()));
                        }
                        if filtering {
                            ui.weak(trf!("Показано: {}", "Shown: {}", ids.len()));
                            if loaded < all.len() {
                                crate::spin::spinner(ui);
                                ui.weak(trf!("загружаю данные об играх: {loaded} из {}", "loading game details: {loaded} of {}", all.len()));
                            }
                        }
                    });
                    // Own wishlist without filters: the order changes by right click (like dragging in Steam).
                    let reorder = w.tab == Tab::Wishlist && !filtering;
                    let mut moved: Option<(usize, usize)> = None;
                    egui::ScrollArea::vertical().auto_shrink([false, false]).show_rows(ui, ROW_H, ids.len(), |ui, range| {
                        for &id in &ids[range] {
                            match st.apps.get(&id) {
                                Some(a) => {
                                    let row = list_row(ui, a, owned.contains(&id), wish.contains(&id), badges.get(&id).map(String::as_str));
                                    if row.clicked() {
                                        open_page = Some(id);
                                    }
                                    if reorder && crate::exp::on() {
                                        {
                                            let pos = all.iter().position(|x| *x == id).unwrap_or(0);
                                            row.context_menu(|ui| {
                                                ui.weak(trf!("Место в списке: {}", "Place in the list: {}", pos + 1));
                                                for (label, to) in [
                                                    (tr!("В начало", "To the top"), 0usize),
                                                    (tr!("Выше", "Up"), pos.saturating_sub(1)),
                                                    (tr!("Ниже", "Down"), (pos + 1).min(all.len() - 1)),
                                                    (tr!("В конец", "To the bottom"), all.len() - 1),
                                                ] {
                                                    if ui.add_enabled(to != pos, egui::Button::new(label)).clicked() {
                                                        moved = Some((pos, to));
                                                        ui.close_menu();
                                                    }
                                                }
                                            });
                                        }
                                    }
                                }
                                None => {
                                    if !w.asked.contains(&id) {
                                        missing.push(id);
                                    }
                                    ui.allocate_ui(egui::vec2(ui.available_width(), ROW_H), |ui| {
                                        ui.horizontal(|ui| {
                                            crate::spin::spinner(ui);
                                            ui.weak(trf!("игра {id}", "game {id}"));
                                        });
                                    });
                                }
                            }
                        }
                    });
                    if !missing.is_empty() {
                        w.asked.extend(missing.iter().copied());
                        cmds.push(Cmd::Store(StoreCmd::Details(missing)));
                    }
                    if let Some((from, to)) = moved {
                        let mut order = all.clone();
                        let id = order.remove(from);
                        order.insert(to, id);
                        let upto = from.max(to);
                        let updates: Vec<(u32, u32)> = order.iter().take(upto + 1).enumerate().map(|(i, a)| (*a, i as u32 + 1)).collect();
                        cmds.push(Cmd::WishlistReorder(updates));
                        st.wishlist = Some(Ok(order));
                    }
                }
            }
        });
        drop(st);
        if close_friend_wish {
            shared.lock().unwrap().friend_wishlist = None;
            if w.tab == Tab::FriendWishlist {
                w.tab = Tab::Wishlist;
            }
        }

        if let Some(id) = open_page {
            w.pages.push(Page::Game(id));
            cmds.push(Cmd::Store(StoreCmd::Page(id)));
        } else if let Some(p) = open_other {
            w.pages.push(p);
        }
        for c in cmds {
            let _ = self.tx.send(c);
        }
        if let Some(id) = play {
            let ctx = ui.ctx().clone();
            self.start(id, &ctx);
        }
        if let Some((id, name)) = install {
            self.enqueue(id, name, net);
        }
        self.drain_ui_req();
        if want_cart {
            self.open_cart();
        }
        if let Some(g) = go_other {
            self.go(g, net, false);
        }
    }
}

/// Game page actions that need the whole LauncherApp (award, review, cart windows).
pub enum UiReq {
    Award(u32, String, String),
    Review(u32, String),
    Cart(u32),
    /// "Gift": add to the cart as a gift for this friend (SteamID, name).
    CartGift(u32, u64, String),
}

pub static UI_REQ: std::sync::Mutex<Vec<UiReq>> = std::sync::Mutex::new(Vec::new());

/// Curators who reviewed the game (like the "Curators" block on the Steam game page).
fn curators_block(ui: &mut egui::Ui, appid: u32, st: &store::StoreState, cmds: &mut Vec<Cmd>, open: &mut Option<Page>) {
    if !st.curators.contains_key(&appid) && st.first_ask(format!("curators {appid}")) {
        cmds.push(Cmd::Curators(appid));
    }
    // "Recommended by curators you follow", as on the Steam game page.
    if let Some(who) = st.curations.get(&appid) {
        let names: Vec<&str> = who.iter().filter_map(|id| st.followed_names.get(id).map(String::as_str)).filter(|n| !n.is_empty()).collect();
        if !names.is_empty() {
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(egui::RichText::new(tr!("Рекомендуют кураторы, на которых вы подписаны:", "Recommended by curators you follow:")).color(theme::TEXT2));
                for (i, id) in who.iter().enumerate() {
                    if let Some(n) = st.followed_names.get(id) {
                        if ui.link(crate::richtext::fix(ui, n)).clicked() {
                            *open = Some(Page::Curator(*id));
                        }
                        if i + 1 < who.len() {
                            ui.label(",");
                        }
                    }
                }
            });
        }
    }
    let Some(Ok(list)) = st.curators.get(&appid) else { return };
    if list.is_empty() {
        return;
    }
    ui.add_space(10.0);
    crate::theme::caps_title(ui, tr!("Кураторы", "Curators"), None);
    // Three first, the rest by a button (like "All curators" in Steam).
    let key = egui::Id::new(("curators_all", appid));
    let all: bool = ui.data(|d| d.get_temp(key)).unwrap_or(false);
    for c in list.iter().take(if all { 10 } else { 3 }) {
        egui::Frame::none().fill(crate::theme::CARD()).rounding(3.0).inner_margin(egui::Margin::same(6.0)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_top(|ui| {
                if !c.avatar.is_empty() {
                    ui.add(egui::Image::new(c.avatar.as_str()).fit_to_exact_size(egui::vec2(32.0, 32.0)).rounding(2.0));
                }
                ui.vertical(|ui| {
                    ui.horizontal(|ui| {
                        if ui.link(egui::RichText::new(crate::richtext::fix(ui, &c.name)).strong()).clicked() {
                            if c.clan_id != 0 {
                                *open = Some(Page::Curator(c.clan_id));
                            } else if !c.link.is_empty() {
                                crate::util::open_url(ui.ctx(), c.link.clone());
                            }
                        }
                        let (t, col) = match c.state {
                            0 => (tr!("рекомендует", "recommends"), crate::theme::LINK),
                            1 => (tr!("не рекомендует", "does not recommend"), egui::Color32::from_rgb(200, 90, 70)),
                            _ => (tr!("информационный обзор", "informational review"), egui::Color32::from_rgb(190, 160, 90)),
                        };
                        ui.label(egui::RichText::new(t).color(col).small());
                        ui.weak(egui::RichText::new(trf!("{} подписчиков", "{} followers", crate::store::group_digits(c.followers))).small());
                    });
                    if !c.blurb.is_empty() {
                        ui.label(crate::richtext::fix(ui, &c.blurb));
                    }
                    ui.horizontal(|ui| {
                    if !c.review_url.is_empty() && ui.small_button(tr!("Полный обзор", "Full review")).clicked() {
                        crate::util::open_url(ui.ctx(), c.review_url.clone());
                    }
                    // Follow, as the button on a Steam curator page (experimental: not checked live yet).
                    if c.clan_id != 0 {
                        let on = st.followed.contains(&c.clan_id);
                        let label = if on { tr!("Вы подписаны - отписаться", "Following - unfollow") } else { tr!("Подписаться", "Follow") };
                        if crate::exp::small_button(ui, label).clicked() {
                            cmds.push(Cmd::Store(store::StoreCmd::FollowCurator(c.clan_id, !on)));
                        }
                    }
                    });
                });
            });
        });
        ui.add_space(3.0);
    }
    if list.len() > 3 && ui.small_button(if all { tr!("Свернуть", "Collapse").to_string() } else { trf!("Все кураторы ({})", "All curators ({})", list.len()) }).clicked() {
        ui.data_mut(|d| d.insert_temp(key, !all));
    }
}

/// Store home: several shelves of cards, each with "All" - open the full list.
#[allow(clippy::too_many_arguments)]
fn home_view(
    ui: &mut egui::Ui,
    w: &mut StoreWin,
    st: &store::StoreState,
    owned: &HashSet<u32>,
    wish: &HashSet<u32>,
    cmds: &mut Vec<Cmd>,
    open_page: &mut Option<u32>,
    goto: &mut Option<(Tab, Option<u8>)>,
    missing: &mut Vec<u32>,
) {
    // Request the lists once.
    if !w.deals_asked && st.deals.is_none() {
        w.deals_asked = true;
        cmds.push(Cmd::Store(StoreCmd::Deals));
    }
    for c in [0u8, 2] {
        if w.charts_asked.insert(c) && !st.charts.contains_key(&c) {
            cmds.push(Cmd::Store(StoreCmd::Charts(c)));
        }
    }
    if !w.discovery_asked && st.discovery.is_none() {
        w.discovery_asked = true;
        cmds.push(Cmd::Store(StoreCmd::Discovery { rebuild: false, skip: Vec::new() }));
    }
    let chart = |c: u8| st.charts.get(&c).map(|r| r.clone().map(|v| v.iter().map(|e| e.0).collect::<Vec<u32>>()));
    // Discounts in own wishlist - only from already loaded details.
    let wish_sales: Option<Result<Vec<u32>, String>> = st.wishlist.as_ref().map(|r| {
        r.clone().map(|v| v.into_iter().filter(|id| st.apps.get(id).is_some_and(|a| a.discount_pct > 0)).collect())
    });
    let shelves: Vec<(&str, Option<Result<Vec<u32>, String>>, Tab, Option<u8>)> = vec![
        (tr!("ОСОБЫЕ ПРЕДЛОЖЕНИЯ", "SPECIAL OFFERS"), st.deals.clone(), Tab::Deals, None),
        (tr!("ЛИДЕРЫ ПРОДАЖ", "TOP SELLERS"), chart(0), Tab::Charts, Some(0)),
        (tr!("ПОПУЛЯРНЫЕ НОВИНКИ", "POPULAR NEW RELEASES"), chart(2), Tab::Charts, Some(2)),
        (tr!("РЕКОМЕНДУЕМ ВАМ", "RECOMMENDED FOR YOU"), st.discovery.clone(), Tab::Discovery, None),
        (tr!("СКИДКИ В ЖЕЛАЕМОМ", "WISHLIST DISCOUNTS"), wish_sales, Tab::Wishlist, None),
    ];
    const CARD_W: f32 = 230.0;
    const GAP: f32 = 10.0;
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        // As on the Steam store: the shelves keep a readable width in a wide window.
        theme::centered(ui, 1240.0, |ui| {
        for (title, ids, tab, chart_no) in shelves {
            // An empty wishlist discount shelf is not shown.
            if tab == Tab::Wishlist && ids.as_ref().map_or(true, |r| r.as_ref().map_or(true, |v| v.is_empty())) {
                continue;
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(title).size(14.0).color(egui::Color32::WHITE));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.link(tr!("Все", "All")).clicked() {
                        *goto = Some((tab, chart_no));
                    }
                });
            });
            ui.add_space(4.0);
            let width = ui.available_width();
            let n = (((width + GAP) / (CARD_W + GAP)).floor() as usize).max(1);
            let card_w = ((width + GAP) / n as f32 - GAP).max(120.0);
            match ids {
                None => {
                    crate::spin::spinner(ui);
                }
                Some(Err(e)) => {
                    ui.weak(trf!("Не удалось загрузить: {e}", "Could not load: {e}"));
                }
                Some(Ok(v)) if v.is_empty() => {
                    ui.weak(tr!("Пусто.", "Empty."));
                }
                Some(Ok(v)) => {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = GAP;
                        for &id in v.iter().take(n) {
                            if !st.apps.contains_key(&id) && !w.asked.contains(&id) {
                                missing.push(id);
                            }
                            if home_card(ui, id, st.apps.get(&id), card_w, owned.contains(&id), wish.contains(&id)) {
                                *open_page = Some(id);
                            }
                        }
                    });
                }
            }
        }
        ui.add_space(8.0);
        });
    });
}

/// Shelf card: game header, name, price. true - clicked.
fn home_card(ui: &mut egui::Ui, appid: u32, a: Option<&StoreAppInfo>, w: f32, owned: bool, wished: bool) -> bool {
    let img_h = w * 215.0 / 460.0;
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, img_h + 46.0), egui::Sense::click());
    if !ui.is_rect_visible(rect) {
        return false;
    }
    let bg = if resp.hovered() { egui::Color32::from_rgb(52, 66, 86) } else { crate::theme::CARD() };
    ui.painter().rect_filled(rect, 3.0, bg);
    let img = egui::Rect::from_min_size(rect.min, egui::vec2(w, img_h));
    egui::Image::new(capsule(ui, appid, a)).rounding(egui::Rounding { nw: 3.0, ne: 3.0, sw: 0.0, se: 0.0 }).paint_at(ui, img);
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(egui::Rect::from_min_max(egui::pos2(rect.left() + 6.0, img.bottom() + 3.0), rect.max - egui::vec2(6.0, 2.0)))
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    match a {
        Some(a) => {
            child.add(egui::Label::new(egui::RichText::new(&a.name).size(13.0).color(egui::Color32::WHITE)).truncate());
            child.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                if owned {
                    ui.label(egui::RichText::new(tr!("в библиотеке", "in library")).small().color(GREEN));
                } else if a.coming_soon {
                    ui.weak(tr!("Скоро", "Coming soon"));
                } else if a.is_free {
                    ui.label(tr!("Бесплатно", "Free"));
                } else if let Some(p) = &a.price {
                    if a.discount_pct > 0 {
                        ui.label(
                            egui::RichText::new(format!(" -{}% ", a.discount_pct))
                                .strong()
                                .color(egui::Color32::from_rgb(190, 238, 17))
                                .background_color(egui::Color32::from_rgb(76, 107, 34)),
                        );
                        if let Some(o) = &a.original_price {
                            ui.label(egui::RichText::new(o).strikethrough().color(GRAY).small());
                        }
                    }
                    ui.label(egui::RichText::new(p).strong());
                } else if a.region_locked {
                    ui.weak(tr!("недоступна", "unavailable"));
                }
                if wished && !owned {
                    ui.label(egui::RichText::new(tr!("в желаемом", "wishlisted")).small().color(egui::Color32::from_rgb(110, 160, 230)));
                }
            });
        }
        None => {
            crate::spin::spinner(&mut child);
        }
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// Small game image (120x45); if the game does not have one (new games use other URLs) -
/// the header from store data.
fn capsule(_ui: &egui::Ui, appid: u32, a: Option<&StoreAppInfo>) -> String {
    // Every game has a "header"; the small capsule is often missing for new games.
    a.and_then(|a| a.assets.header.clone())
        .unwrap_or_else(|| format!("https://shared.fastly.steamstatic.com/store_item_assets/steam/apps/{appid}/header.jpg"))
}

/// Short review summary ("Очень положительные") and its color, as in Steam; the full text in a tooltip.
fn review_short(s: &str) -> (String, egui::Color32) {
    let (short, percent, _) = review_parts(s);
    let l = short.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| l.contains(w));
    // Steam's limits: 70% and more is positive, 40-69% mixed.
    let (bad, mixed) = match percent {
        // "No user reviews" comes as 0%: that is not a bad rating.
        Some(0) if has(&["нет ", "no user", "no review", "немає", "no hay", "sin "]) => return (short, crate::theme::WEAK),
        Some(p) => (p < 40, p < 70),
        None => (has(&["отрицат", "negativ", "негатив"]), has(&["смешан", "mixed", "змішан", "variad"])),
    };
    let color = if bad {
        egui::Color32::from_rgb(200, 90, 70)
    } else if mixed {
        egui::Color32::from_rgb(190, 160, 90)
    } else {
        crate::theme::LINK
    };
    (short, color)
}

/// Price block on the right: the discount as a big badge, the old price struck through, the new one large.
fn price_block(ui: &mut egui::Ui, a: &StoreAppInfo) {
    if a.coming_soon {
        ui.weak(tr!("Скоро", "Coming soon"));
    } else if a.is_free {
        ui.strong(tr!("Бесплатно", "Free"));
    } else if let Some(p) = &a.price {
        ui.label(egui::RichText::new(p).font(crate::theme::semibold(15.0)).color(egui::Color32::WHITE));
        if a.discount_pct > 0 {
            if let Some(o) = &a.original_price {
                ui.label(egui::RichText::new(o).strikethrough().color(GRAY).small());
            }
            ui.label(
                egui::RichText::new(format!(" -{}% ", a.discount_pct))
                    .size(15.0)
                    .strong()
                    .color(egui::Color32::from_rgb(190, 238, 17))
                    .background_color(egui::Color32::from_rgb(76, 107, 34)),
            );
        }
    } else if a.region_locked {
        ui.weak(tr!("недоступна", "unavailable"));
    }
}

/// List row: image, name, developer and date, reviews, price. true - clicked.
fn list_row(ui: &mut egui::Ui, a: &StoreAppInfo, owned: bool, wished: bool, badge: Option<&str>) -> egui::Response {
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, ROW_H - 6.0), egui::Sense::click());
    let bg = if resp.hovered() { egui::Color32::from_rgba_unmultiplied(255, 255, 255, 18) } else { ui.visuals().faint_bg_color };
    ui.painter().rect_filled(rect, 6.0, bg);
    let img = egui::Rect::from_min_size(rect.min + egui::vec2(6.0, 6.0), egui::vec2(150.0, 70.0));
    egui::Image::new(capsule(ui, a.app_id, Some(a))).rounding(4.0).paint_at(ui, img);
    let text_rect = egui::Rect::from_min_max(egui::pos2(img.right() + 12.0, rect.top() + 6.0), egui::pos2(rect.right() - 150.0, rect.bottom() - 4.0));
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(text_rect).layout(egui::Layout::top_down(egui::Align::Min)));
    child.horizontal(|ui| {
        ui.add(egui::Label::new(egui::RichText::new(&a.name).font(crate::theme::semibold(15.0)).color(egui::Color32::WHITE)).truncate());
    });
    let mut sub = Vec::new();
    if let Some(d) = a.developers.first() {
        sub.push(d.clone());
    }
    if let Some(r) = &a.release_date {
        sub.push(ru_date(r));
    }
    if !sub.is_empty() {
        child.add(egui::Label::new(egui::RichText::new(sub.join(" · ")).weak().small()).truncate());
    }
    child.horizontal(|ui| {
        if let Some(r) = &a.review_summary {
            let (short, color) = review_short(r);
            ui.label(egui::RichText::new(short).color(color).small()).on_hover_text(review_text(r));
        }
        if let Some(b) = badge {
            ui.label(egui::RichText::new(b).small().color(egui::Color32::from_rgb(240, 200, 80)));
        }
        if owned {
            ui.label(egui::RichText::new(tr!("в библиотеке", "in library")).small().color(GREEN));
        } else if wished {
            ui.label(egui::RichText::new(tr!("в желаемом", "wishlisted")).small().color(egui::Color32::from_rgb(110, 160, 230)));
        }
    });
    let price_rect = egui::Rect::from_min_max(egui::pos2(rect.right() - 140.0, rect.top() + 8.0), rect.max - egui::vec2(10.0, 4.0));
    let mut pr = ui.new_child(egui::UiBuilder::new().max_rect(price_rect).layout(egui::Layout::top_down(egui::Align::Max)));
    price_block(&mut pr, a);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

#[allow(clippy::too_many_arguments)]
fn game_page(
    ui: &mut egui::Ui,
    appid: u32,
    st: &store::StoreState,
    owned: &HashSet<u32>,
    installed: &HashSet<u32>,
    wish: &HashSet<u32>,
    cmds: &mut Vec<Cmd>,
    open_page: &mut Option<u32>,
    play: &mut Option<u32>,
    install: &mut Option<(u32, String)>,
    pc: &mut PageCtx,
) {
    let Some(a) = st.apps.get(&appid) else {
        crate::spin::spinner(ui);
        return;
    };
    let ex = st.extras.get(&appid);
    let mut area = egui::ScrollArea::vertical().auto_shrink([false, false]);
    let off = TOUR_SCROLL.swap(0, std::sync::atomic::Ordering::Relaxed);
    if off > 0 {
        area = area.vertical_scroll_offset(off as f32);
    }
    area.show(ui, |ui| {
        // As on the Steam store: the page keeps its width and stays in the middle of a wide window.
        theme::centered(ui, 1060.0, |ui| {
        // Steam store page colors (the web store palette).
        let link = crate::theme::LINK;
        let label_c = egui::Color32::from_rgb(85, 105, 120);
        ui.add_space(4.0);
        ui.label(egui::RichText::new(&a.name).font(theme::semibold(24.0)).color(egui::Color32::WHITE));
        ui.add_space(8.0);
        // ----- Media on the left, the game's capsule on the right, as on the Steam store page -----
        let w = ui.available_width();
        let two = w >= 760.0;
        let right_w = if two { (w * 0.34).clamp(280.0, 340.0) } else { w };
        let left_w = if two { w - right_w - 14.0 } else { w };
        let sel_key = egui::Id::new(("store_shot", appid));
        let sel: usize = ui.data(|d| d.get_temp(sel_key)).unwrap_or(0).min(a.screenshots.len().saturating_sub(1));
        let media = |ui: &mut egui::Ui| {
            if let Some(s) = a.screenshots.get(sel) {
                let size = egui::vec2(left_w, left_w * 9.0 / 16.0);
                let r = ui
                    .add(egui::Image::new(store::screenshot_thumb(s)).fit_to_exact_size(size).sense(egui::Sense::click()))
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text(tr!("Открыть в полном размере в браузере", "Open full size in the browser"));
                if r.clicked() {
                    crate::util::open_url(ui.ctx(), s.split('?').next().unwrap_or(s));
                }
                ui.add_space(6.0);
                egui::ScrollArea::horizontal().id_salt(("shots", appid)).max_height(100.0).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        // Whole pictures only: as many as fit, exactly as wide as the big one.
                        let n = ((left_w + 4.0) / 120.0).round().max(1.0);
                        let tw = (left_w - 4.0 * (n - 1.0)) / n;
                        for (i, s) in a.screenshots.iter().take(16).enumerate() {
                            let r = ui.add(egui::Image::new(store::screenshot_thumb(s)).fit_to_exact_size(egui::vec2(tw, tw * 9.0 / 16.0)).sense(egui::Sense::click())).on_hover_cursor(egui::CursorIcon::PointingHand);
                            if i == sel {
                                ui.painter().rect_stroke(r.rect, 0.0, egui::Stroke::new(2.0_f32, egui::Color32::WHITE));
                            }
                            if r.clicked() {
                                ui.data_mut(|d| d.insert_temp(sel_key, i));
                            }
                        }
                    });
                });
            } else if let Some(h) = &a.assets.header {
                ui.add(egui::Image::new(h).fit_to_exact_size(egui::vec2(left_w, left_w * 215.0 / 460.0)));
            }
        };
        let info_box = |ui: &mut egui::Ui| {
            egui::Frame::none().fill(egui::Color32::from_black_alpha(60)).inner_margin(egui::Margin::same(0.0)).show(ui, |ui| {
                ui.set_width(right_w);
                if let Some(h) = &a.assets.header {
                    ui.add(egui::Image::new(h).fit_to_exact_size(egui::vec2(right_w, right_w * 215.0 / 460.0)));
                }
                egui::Frame::none().inner_margin(egui::Margin::same(10.0)).show(ui, |ui| {
                    ui.set_width(right_w - 20.0);
                    let short = store::plain_text(&a.short_description);
                    if !short.is_empty() {
                        ui.add(egui::Label::new(egui::RichText::new(short).size(12.5).color(theme::TEXT2)).wrap());
                        ui.add_space(8.0);
                    }
                    egui::Grid::new(("store_facts", appid)).num_columns(2).spacing([10.0, 4.0]).show(ui, |ui| {
                        let fact = |ui: &mut egui::Ui, k: &str, v: String, c: egui::Color32| {
                            ui.label(egui::RichText::new(k.to_uppercase()).size(10.5).color(label_c));
                            ui.add(egui::Label::new(egui::RichText::new(v).size(12.0).color(c)).wrap());
                            ui.end_row();
                        };
                        if let Some(r) = &a.review_summary {
                            fact(ui, tr!("Отзывы", "Reviews"), review_text(r), link);
                        }
                        if let Some(d) = &a.release_date {
                            fact(ui, tr!("Дата выхода", "Release date"), ru_date(d), theme::TEXT2);
                        }
                        if !a.developers.is_empty() {
                            fact(ui, tr!("Разработчик", "Developer"), a.developers.join(", "), link);
                        }
                        if !a.publishers.is_empty() {
                            fact(ui, tr!("Издатель", "Publisher"), a.publishers.join(", "), link);
                        }
                        if let Some(p) = ex.and_then(|e| e.players) {
                            fact(ui, tr!("Сейчас играют", "Playing now"), p.to_string(), theme::TEXT2);
                        }
                    });
                    // Tags: Steam's light blue plates; a click opens the tag in the Steam store.
                    let all_tags: Vec<String> = a.tags.iter().filter_map(|t| t.name.clone()).collect();
                    if !all_tags.is_empty() {
                        ui.add_space(8.0);
                        ui.label(egui::RichText::new(tr!("Популярные метки:", "Popular user-defined tags for this product:")).size(11.0).color(label_c));
                        let key = egui::Id::new(("all_tags", appid));
                        let open: bool = ui.data(|d| d.get_temp(key)).unwrap_or(false);
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = egui::vec2(3.0, 3.0);
                            for t in all_tags.iter().take(if open { usize::MAX } else { 8 }) {
                                let r = tag_chip(ui, t)
                                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                                    .on_hover_text(tr!("Игры с этой меткой в магазине Steam", "Games with this tag in the Steam store"));
                                if r.clicked() {
                                    crate::util::open_url(ui.ctx(), format!("https://store.steampowered.com/tags/{}/{}/", crate::lang::site(), crate::util::urlencode(t)));
                                }
                            }
                            if all_tags.len() > 8 && ui.small_button(if open { "-" } else { "+" }).clicked() {
                                ui.data_mut(|d| d.insert_temp(key, !open));
                            }
                        });
                    }
                });
            });
        };
        // ----- The row of small actions under the media (Wishlist, Ignore...) -----
        let mut actions = |ui: &mut egui::Ui| {
        ui.horizontal_wrapped(|ui| {
            if !owned.contains(&appid) {
                if wish.contains(&appid) {
                    if ui.button(tr!("В желаемом ✓", "On Wishlist ✓")).on_hover_text(tr!("Убрать из списка желаемого", "Remove from wishlist")).clicked() {
                        cmds.push(Cmd::Store(StoreCmd::WishlistSet(appid, false)));
                    }
                } else if ui.button(tr!("В список желаемого", "Add to your wishlist")).clicked() {
                    cmds.push(Cmd::Store(StoreCmd::WishlistSet(appid, true)));
                }
                if st.ignored.is_none() && st.first_ask("ignored") {
                    cmds.push(Cmd::Store(StoreCmd::IgnoredList));
                }
                let ignored = st.ignored.as_ref().is_some_and(|s| s.contains(&appid));
                let (text, hint) = if ignored {
                    (tr!("Интересует снова", "Interested again"), tr!("Вернуть игру в рекомендации магазина", "Bring the game back into store recommendations"))
                } else {
                    (tr!("Не интересует", "Ignore"), tr!("Скрыть игру из рекомендаций магазина (как в Steam)", "Hide the game from store recommendations (as in Steam)"))
                };
                if ui.button(text).on_hover_text(hint).clicked() {
                    cmds.push(Cmd::Store(StoreCmd::Ignore(appid, !ignored)));
                }
            } else if crate::exp::button(ui, tr!("Написать обзор", "Write a review")).on_hover_text(tr!("Свой обзор игры (или изменить уже написанный)", "Your own review of the game (or edit the one you wrote)")).clicked() {
                UI_REQ.lock().unwrap().push(UiReq::Review(appid, a.name.clone()));
            }
            if let Some(t) = ex.and_then(|e| e.trailer.as_deref()) {
                if ui.button(tr!("Трейлер", "Trailer")).clicked() {
                    crate::trailer::open(ui.ctx(), t, &a.name);
                }
            }
            if ui.button(tr!("Страница в браузере", "Page in browser")).clicked() {
                crate::util::open_url(ui.ctx(), store_url(appid));
            }
        });
        };
        if two {
            ui.horizontal_top(|ui| {
                ui.vertical(|ui| {
                    ui.set_width(left_w);
                    media(ui);
                    ui.add_space(10.0);
                    actions(ui);
                });
                ui.add_space(14.0);
                ui.vertical(|ui| {
                    ui.set_width(right_w);
                    info_box(ui);
                });
            });
        } else {
            media(ui);
            ui.add_space(8.0);
            info_box(ui);
            ui.add_space(10.0);
            actions(ui);
        }

        // ----- The purchase box, as in Steam: "Buy <name>" and the price with "Add to Cart" -----
        ui.add_space(12.0);
        let bx = egui::Frame::none().fill(egui::Color32::from_rgb(38, 54, 72)).rounding(3.0).inner_margin(egui::Margin { left: 14.0, right: 10.0, top: 12.0, bottom: 12.0 });
        bx.show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let title = if owned.contains(&appid) {
                    trf!("{} уже в вашей библиотеке", "{} is already in your Steam library", a.name)
                } else if a.is_free {
                    trf!("Играть в {}", "Play {}", a.name)
                } else {
                    trf!("Купить {}", "Buy {}", a.name)
                };
                ui.add(egui::Label::new(egui::RichText::new(title).font(theme::semibold(16.0)).color(egui::Color32::WHITE)).truncate());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let green = (egui::Color32::from_rgb(117, 176, 34), egui::Color32::from_rgb(88, 138, 27));
                    if owned.contains(&appid) {
                        if installed.contains(&appid) {
                            if theme::action_button(ui, tr!("Играть", "Play"), theme::PLAY, theme::PLAY_DARK, Some(theme::icon_play), true).clicked() {
                                *play = Some(appid);
                            }
                        } else if theme::action_button(ui, tr!("Установить", "Install"), egui::Color32::from_rgb(71, 191, 255), egui::Color32::from_rgb(26, 68, 194), Some(theme::icon_download), true).clicked() {
                            *install = Some((appid, a.name.clone()));
                        }
                    } else {
                        if !a.is_free && !a.coming_soon && a.price.is_some() {
                            if theme::action_button(ui, tr!("В корзину", "Add to Cart"), green.0, green.1, None, true)
                                .on_hover_text(tr!("Положить в корзину Steam (оплата - на сайте Steam)", "Add to the Steam cart (payment on the Steam website)"))
                                .clicked()
                            {
                                UI_REQ.lock().unwrap().push(UiReq::Cart(appid));
                            }
                        } else if theme::action_button(ui, tr!("Открыть в Steam", "View on Steam"), green.0, green.1, None, true)
                            .on_hover_text(tr!("Откроется страница игры в браузере: покупка проходит на сайте Steam.", "The game page opens in the browser: the purchase happens on the Steam website."))
                            .clicked()
                        {
                            crate::util::open_url(ui.ctx(), store_url(appid));
                        }
                        ui.add_space(8.0);
                        price_ui(ui, a);
                    }
                });
            });
            if a.discount_pct > 0 {
                if let Some(end) = a.discount_end {
                    ui.label(egui::RichText::new(trf!("Скидка до {}", "Discount ends {}", fmt_date(end))).size(11.5).color(link));
                }
            }
        });
        ui.add_space(10.0);
        purchase_options_block(ui, a, cmds, pc);
        if !a.is_free && !a.coming_soon && a.price.is_some() {
            gift_block(ui, appid, st, cmds, pc);
        }
        if !a.is_free {
            price_history_block(ui, appid, st, cmds, pc);
        }
        egui::CollapsingHeader::new(tr!("Описание", "Description")).id_salt(("desc", appid)).default_open(true).show(ui, |ui| {
            for b in store::description_blocks(&a.full_description) {
                match b {
                    store::Block::Heading(t) => {
                        ui.add_space(6.0);
                        ui.strong(t);
                    }
                    store::Block::Para(t) => {
                        ui.label(t);
                    }
                    store::Block::Bullet(t) => {
                        ui.horizontal_wrapped(|ui| {
                            ui.label("  •");
                            ui.label(t);
                        });
                    }
                }
            }
        });

        egui::CollapsingHeader::new(tr!("Новости", "News")).id_salt(("news", appid)).show(ui, |ui| match ex.and_then(|e| e.news.as_ref()) {
            None => {
                crate::spin::spinner(ui);
            }
            Some(Err(e)) => {
                ui.weak(trf!("Не удалось загрузить: {e}", "Could not load: {e}"));
            }
            Some(Ok(n)) if n.is_empty() => {
                ui.weak(tr!("Новостей нет.", "No news."));
            }
            Some(Ok(items)) => {
                for n in items {
                    ui.horizontal_wrapped(|ui| {
                        ui.weak(fmt_date(n.date));
                        ui.hyperlink_to(&n.title, &n.url);
                    });
                    let text = store::unglue(&store::plain_text(&n.contents));
                    if !text.is_empty() {
                        ui.weak(text.chars().take(300).collect::<String>());
                    }
                    ui.add_space(4.0);
                }
            }
        });

        if let Some((min, rec)) = ex.and_then(|e| e.requirements.as_ref()) {
            egui::CollapsingHeader::new(tr!("Системные требования", "System requirements")).id_salt(("req", appid)).show(ui, |ui| {
                if !min.is_empty() {
                    ui.label(min);
                }
                if !rec.is_empty() {
                    ui.add_space(4.0);
                    ui.label(rec);
                }
            });
        }

        egui::CollapsingHeader::new(tr!("Отзывы", "Reviews")).id_salt(("reviews", appid)).show(ui, |ui| {
            if let Some(r) = &a.review_summary {
                let (short, color) = review_short(r);
                ui.horizontal(|ui| {
                    ui.label(tr!("Итог:", "Summary:"));
                    ui.label(egui::RichText::new(short).color(color).strong());
                    ui.weak(review_text(r).split_once('(').map(|x| format!("({}", x.1)).unwrap_or_default());
                });
            } else {
                ui.weak(tr!("Отзывов пока мало.", "Not many reviews yet."));
            }
            let rv = ex.and_then(|e| e.reviews.as_ref());
            // Language is a Steam code: a language switch of the interface keeps the chosen reviews.
            let (sort, lang) = rv.map(|r| (r.sort, r.lang)).unwrap_or((0, crate::lang::steam()));
            let asked_key = egui::Id::new(("rev_asked", appid, crate::store::CACHE_GEN.load(std::sync::atomic::Ordering::Relaxed)));
            if rv.is_none() && !ui.data(|d| d.get_temp::<bool>(asked_key).unwrap_or(false)) {
                // The section was opened - the first page (most helpful of all time, in the
                // interface language), as on the site. Asked once: the answer comes a few frames later.
                ui.data_mut(|d| d.insert_temp(asked_key, true));
                cmds.push(Cmd::Store(StoreCmd::Reviews { appid, sort: 0, lang, page: 1 }));
            }
            // Type (all / positive / negative) - a filter over the already loaded ones.
            let type_key = egui::Id::new(("rev_type", appid));
            let mut kind: u8 = ui.data(|d| d.get_temp(type_key)).unwrap_or(0);
            ui.horizontal_wrapped(|ui| {
                let (mut r2, mut l2) = (sort, lang);
                egui::ComboBox::from_id_salt(("rev_sort", appid))
                    .selected_text(store::REVIEW_SORTS()[r2 as usize].1)
                    .show_ui(ui, |ui| {
                        for (i, (_, label)) in store::REVIEW_SORTS().iter().enumerate() {
                            ui.selectable_value(&mut r2, i as u8, *label);
                        }
                    });
                egui::ComboBox::from_id_salt(("rev_lang", appid))
                    .selected_text(store::REVIEW_LANGS().iter().find(|l| l.0 == l2).map_or(l2, |l| l.1))
                    .height(320.0)
                    .show_ui(ui, |ui| {
                        for (code, label) in store::REVIEW_LANGS() {
                            ui.selectable_value(&mut l2, code, label);
                        }
                    });
                if (r2, l2) != (sort, lang) {
                    cmds.push(Cmd::Store(StoreCmd::Reviews { appid, sort: r2, lang: l2, page: 1 }));
                }
                ui.separator();
                ui.selectable_value(&mut kind, 0, tr!("Все", "All"));
                ui.selectable_value(&mut kind, 1, tr!("Положительные", "Positive"));
                ui.selectable_value(&mut kind, 2, tr!("Отрицательные", "Negative"));
                ui.separator();
                ui.hyperlink_to(tr!("В браузере", "In browser"), format!("https://steamcommunity.com/app/{appid}/reviews/"));
            });
            ui.data_mut(|d| d.insert_temp(type_key, kind));
            let Some(rv) = rv else {
                crate::spin::spinner(ui);
                return;
            };
            if let Some(e) = &rv.error {
                ui.colored_label(crate::theme::ERROR, trf!("Не удалось загрузить отзывы: {e}", "Could not load reviews: {e}"));
            }
            let shown: Vec<&store::Review> =
                rv.list.iter().filter(|r| kind == 0 || (kind == 1) == r.positive).collect();
            // There are few negative ones among the first pages - load more ourselves (up to 10 pages).
            if kind != 0 && shown.len() < 6 && rv.more && !rv.loading && rv.error.is_none() && rv.pages < 10 {
                cmds.push(Cmd::Store(StoreCmd::Reviews { appid, sort, lang, page: rv.pages + 1 }));
            }
            if shown.is_empty() && !rv.loading && rv.error.is_none() {
                ui.weak(tr!("Отзывов с такими условиями нет.", "No reviews with these conditions."));
            }
            for r in shown {
                review_card(ui, r, st, cmds);
            }
            if rv.loading {
                crate::spin::spinner(ui);
            } else if rv.more && ui.button(tr!("Показать еще", "Show more")).clicked() {
                cmds.push(Cmd::Store(StoreCmd::Reviews { appid, sort, lang, page: rv.pages + 1 }));
            } else if sort == 0 && rv.list.len() >= 10 {
                ui.weak(tr!("За все время Steam показывает только первые 10 отзывов. Больше - выберите период (например, «за год») или «Новые».", "For all time Steam shows only the first 10 reviews. For more, choose a period (for example \"this year\") or \"Newest\"."));
            }
        });

        curators_block(ui, appid, st, cmds, pc.open);
        if let Some(sim) = ex.and_then(|e| e.similar.as_ref()) {
            if !sim.is_empty() {
                ui.add_space(8.0);
                crate::theme::caps_title(ui, tr!("Похожие игры", "Similar games"), None);
                egui::ScrollArea::horizontal().id_salt("similar").show(ui, |ui| {
                    ui.horizontal(|ui| {
                        for &id in sim {
                            let name = st.apps.get(&id).map(|a| a.name.clone()).unwrap_or_default();
                            let r = ui
                                .add(
                                    egui::Image::new(capsule(ui, id, st.apps.get(&id)))
                                        .fit_to_exact_size(egui::vec2(120.0, 45.0))
                                        .sense(egui::Sense::click()),
                                )
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                .on_hover_text(name);
                            if r.clicked() {
                                *open_page = Some(id);
                            }
                        }
                    });
                });
            }
        }
        });
    });
}

/// Review card: who, whether they recommend, text (full - by a button), helpful/funny, awards
/// and own votes.
fn review_card(ui: &mut egui::Ui, r: &store::Review, st: &store::StoreState, cmds: &mut Vec<Cmd>) {
    let (color, verdict) = if r.positive {
        (crate::theme::LINK, tr!("Рекомендует", "Recommended"))
    } else {
        (egui::Color32::from_rgb(220, 100, 80), tr!("Не рекомендует", "Not recommended"))
    };
    egui::Frame::none()
        .fill(ui.visuals().faint_bg_color)
        .rounding(6.0)
        .inner_margin(egui::Margin::same(10.0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                if !r.avatar.is_empty() {
                    ui.add(egui::Image::new(r.avatar.as_str()).fit_to_exact_size(egui::vec2(32.0, 32.0)).rounding(4.0));
                }
                ui.vertical(|ui| {
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new(verdict).color(color).strong());
                        ui.label(egui::RichText::new(crate::richtext::fix(ui, &r.author)).strong());
                    });
                    // Hours at review time exist only on the review page - load it in the background, once.
                    let at = match st.review_full.get(&r.url) {
                        Some(Ok((_, _, at))) => at.clone(),
                        Some(Err(_)) => String::new(),
                        None => {
                            if !r.url.is_empty() && st.first_ask(format!("review {}", r.url)) {
                                cmds.push(Cmd::Store(StoreCmd::ReviewFull(r.url.clone())));
                            }
                            String::new()
                        }
                    };
                    let mut sub = vec![r.hours.clone(), at, r.date.clone()];
                    if !r.products.is_empty() {
                        sub.push(r.products.clone());
                    }
                    ui.weak(egui::RichText::new(sub.into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ")).small());
                });
            });
            ui.add_space(4.0);
            // The full text if already loaded; otherwise what came in the list.
            let full = st.review_full.get(&r.url);
            let text = match full {
                Some(Ok((t, _, _))) if !t.is_empty() => t.as_str(),
                _ => r.text.as_str(),
            };
            let cut = full.is_none() && (r.text.ends_with('…') || r.text.ends_with("...") || r.text.chars().count() > 900);
            let text = crate::richtext::fix(ui, text);
            ui.add(egui::Label::new(text).wrap());
            ui.add_space(4.0);
            // Own vote in this session is added to Steam's numbers (we do not reread Steam's list itself).
            let mine = st.review_mine.get(&r.url).copied();
            let helpful_n = r.helpful_n + u32::from(mine == Some(0));
            let funny_n = r.funny_n + u32::from(mine == Some(2));
            ui.horizontal_wrapped(|ui| {
                if helpful_n > 0 {
                    ui.label(egui::RichText::new(trf!("Полезно: {helpful_n}", "Helpful: {helpful_n}")).small().color(egui::Color32::from_rgb(150, 200, 120)));
                }
                if funny_n > 0 {
                    ui.label(egui::RichText::new(trf!("Забавно: {funny_n}", "Funny: {funny_n}")).small().color(crate::theme::WARN));
                }
                // Steam points awards (reactions) - icons with a count, as on the site.
                for (id, n) in r.awards.iter().take(8) {
                    let url = format!("https://store.fastly.steamstatic.com/public/images/loyalty/reactions/still/{id}.png");
                    ui.add(egui::Image::new(url).fit_to_exact_size(egui::vec2(18.0, 18.0)));
                    ui.label(egui::RichText::new(n.to_string()).small());
                }
            });
            if !r.url.is_empty() {
                ui.horizontal_wrapped(|ui| {
                    ui.weak(egui::RichText::new(tr!("Этот обзор:", "This review is:")).small());
                    for (kind, label) in [(0u8, tr!("Полезный", "Helpful")), (1, tr!("Бесполезный", "Not helpful")), (2, tr!("Забавный", "Funny"))] {
                        // The chosen vote is highlighted; "helpful" and "not helpful" are mutually exclusive.
                        let on = mine == Some(kind);
                        let text = if on { egui::RichText::new(label).small().strong() } else { egui::RichText::new(label).small() };
                        if ui.add_enabled(crate::exp::on(), egui::SelectableLabel::new(on, text)).on_disabled_hover_text(crate::exp::HINT()).clicked() && !on {
                            cmds.push(Cmd::Store(StoreCmd::ReviewVote { url: r.url.clone(), kind }));
                        }
                    }
                    if let Some(Ok((_, rid, _))) = full {
                        if *rid > 0 && crate::exp::small_button(ui, tr!("Наградить...", "Award...")).on_hover_text(tr!("Наградить обзор очками Steam", "Award the review with Steam Points")).clicked() {
                            UI_REQ.lock().unwrap().push(UiReq::Award(1, rid.to_string(), trf!("обзор {}", "review {}", r.author)));
                        }
                    }
                    if cut && ui.small_button(tr!("Читать полностью", "Read more")).clicked() {
                        cmds.push(Cmd::Store(StoreCmd::ReviewFull(r.url.clone())));
                    }
                    if let Some(m) = st.review_vote.get(&r.url).filter(|m| !m.is_empty()) {
                        ui.weak(egui::RichText::new(m).small());
                    }
                });
            }
        });
    ui.add_space(6.0);
}

/// Section tour (tour.rs): scroll the game page by this many pixels.
pub static TOUR_SCROLL: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

impl StoreWin {
    /// Section tour (tour.rs): switch the tab.
    pub(crate) fn tab(&self) -> Tab {
        self.tab
    }


    pub(crate) fn set_tab(&mut self, tab: Tab) {
        self.tab = tab;
        self.pages.clear();
    }
    /// Section tour (tour.rs): search text.
    pub(crate) fn tour_search(&mut self, q: &str) {
        self.query = q.to_string();
    }
}

/// "2011-04-19" -> "19.04.2011"; another date format - as is.
pub(crate) fn ru_date(d: &str) -> String {
    let p: Vec<&str> = d.split('-').collect();
    if p.len() == 3 && p[0].len() == 4 && p.iter().all(|x| x.chars().all(|c| c.is_ascii_digit())) {
        format!("{}.{}.{}", p[2], p[1], p[0])
    } else {
        d.to_string()
    }
}


/// A section of the Steam store bar: white text on the blue band, a lighter plate on hover / when open.
fn store_bar_item(ui: &mut egui::Ui, text: &str, on: bool) -> egui::Response {
    let galley = ui.painter().layout_no_wrap(text.to_string(), egui::FontId::proportional(13.0), egui::Color32::WHITE);
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(galley.size().x + 22.0, 28.0), egui::Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    // The open section: a dark plate (a white one made the white text unreadable), the hovered: a light one.
    if on {
        ui.painter().rect_filled(rect, 2.0, egui::Color32::from_black_alpha(110));
    } else if resp.hovered() {
        ui.painter().rect_filled(rect, 2.0, egui::Color32::from_white_alpha(10));
    }
    ui.painter().galley_with_override_text_color(rect.center() - galley.size() / 2.0, galley, egui::Color32::WHITE);
    resp
}

/// A clickable item on the right of the store band: Wishlist (plain) or Cart (the blue button).
fn store_bar_button(ui: &mut egui::Ui, text: &str, cart: bool) -> egui::Response {
    let galley = ui.painter().layout_no_wrap(text.to_string(), egui::FontId::proportional(13.0), egui::Color32::WHITE);
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(galley.size().x + 18.0, 26.0), egui::Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let fill = match (cart, resp.hovered()) {
        (true, false) => theme::ACCENT(),
        (true, true) => theme::ACCENT_HOVER(),
        (false, true) => egui::Color32::from_white_alpha(10),
        (false, false) => egui::Color32::TRANSPARENT,
    };
    ui.painter().rect_filled(rect, 2.0, fill);
    ui.painter().galley_with_override_text_color(rect.center() - galley.size() / 2.0, galley, egui::Color32::WHITE);
    resp
}

/// Paints the blue gradient of the store band under `rect` (into a placeholder shape added earlier).
pub(crate) fn paint_band(ui: &egui::Ui, shape: egui::layers::ShapeIdx, rect: egui::Rect) {
    let r = rect.expand2(egui::vec2(0.0, 1.0));
    let mut mesh = egui::Mesh::default();
    let (l, m, rr) = (egui::Color32::from_rgb(62, 103, 150), egui::Color32::from_rgb(58, 120, 177), egui::Color32::from_rgb(15, 33, 110));
    let xm = r.left() + r.width() * 0.25;
    for (x, c) in [(r.left(), l), (xm, m), (r.right(), rr)] {
        mesh.colored_vertex(egui::pos2(x, r.top()), c);
        mesh.colored_vertex(egui::pos2(x, r.bottom()), c);
    }
    for i in 0..2u32 {
        let b = i * 2;
        mesh.add_triangle(b, b + 1, b + 2);
        mesh.add_triangle(b + 1, b + 3, b + 2);
    }
    ui.painter().set(shape, egui::Shape::mesh(mesh));
}

impl LauncherApp {
    /// The store band on the store pages outside the store view itself (Cart, News, Points Shop):
    /// the same sections, Wishlist and Cart, so the store reads as one place, as in Steam.
    pub(crate) fn store_band(&mut self, ui: &mut egui::Ui, net: &NetState) {
        self.cart_count_tick(net);
        let cart_n = net.cart.as_ref().and_then(|c| c.as_ref().ok()).map_or(0, |c| c.lines.len());
        let wish_n = {
            let st = net.store.lock().unwrap();
            // Opened before the store itself: the wishlist is not loaded yet, "(0)" would be wrong.
            if st.wishlist.is_none() && net.account.is_some() && st.first_ask("band wishlist") {
                let _ = self.tx.send(Cmd::Store(StoreCmd::Wishlist));
            }
            match &st.wishlist {
                Some(Ok(l)) => l.len(),
                _ => 0,
            }
        };
        let mut go: Option<crate::nav::Go> = None;
        // The search box of the band: the store page itself keeps its own text.
        let qid = egui::Id::new("band_store_search");
        let mut query: String = ui.data(|d| d.get_temp(qid)).unwrap_or_default();
        let mut find = false;
        egui::Frame::none().inner_margin(egui::Margin { left: 0.0, right: 0.0, top: 4.0, bottom: 2.0 }).show(ui, |ui| {
            let band = ui.painter().add(egui::Shape::Noop);
            // The same two rows in a narrow window as on the store page: the band does not jump.
            let narrow = ui.available_width() < 900.0;
            let mut tools = |ui: &mut egui::Ui, go: &mut Option<crate::nav::Go>| {
                ui.spacing_mut().item_spacing.x = 6.0;
                ui.add_space(4.0);
                if store_bar_button(ui, &trf!("Корзина ({cart_n})", "Cart ({cart_n})"), true).clicked() {
                    *go = Some(crate::nav::Go::Cart);
                }
                if store_bar_button(ui, &trf!("Желаемое ({wish_n})", "Wishlist ({wish_n})"), false).clicked() {
                    *go = Some(crate::nav::Go::StoreTab(Tab::Wishlist));
                }
                let (b, _) = ui.allocate_exact_size(egui::vec2(28.0, 26.0), egui::Sense::hover());
                let press = ui.interact(b, ui.id().with("band_search_go"), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                ui.painter().rect_filled(b, 2.0, if press.hovered() { theme::ACCENT_HOVER() } else { theme::ACCENT() });
                theme::icon_search(ui.painter(), b.shrink(6.0), egui::Color32::WHITE);
                let width = (ui.available_width() * 0.45).clamp(120.0, 260.0);
                let edit = ui.add(egui::TextEdit::singleline(&mut query).hint_text(search_hint(ui)).desired_width(width).margin(egui::vec2(8.0, 4.0)));
                let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                find = (enter || press.clicked()) && !query.trim().is_empty();
            };
            let row = ui.horizontal(|ui| {
                ui.set_height(32.0);
                ui.spacing_mut().item_spacing.x = 2.0;
                ui.add_space(6.0);
                for (tab, label) in [
                    (Tab::Home, tr!("Главная", "Home")),
                    (Tab::Deals, tr!("Скидки", "Specials")),
                    (Tab::Charts, tr!("Чарты", "Charts")),
                    (Tab::Discovery, tr!("Рекомендации", "Recommendations")),
                    (Tab::Curators, tr!("Кураторы", "Curators")),
                ] {
                    if store_bar_item(ui, label, false).clicked() {
                        go = Some(crate::nav::Go::StoreTab(tab));
                    }
                }
                if store_bar_item(ui, tr!("Магазин очков", "Points Shop"), self.view == crate::View::Points).clicked() {
                    go = Some(crate::nav::Go::Points);
                }
                if store_bar_item(ui, tr!("Новости", "News"), self.view == crate::View::News).clicked() {
                    go = Some(crate::nav::Go::News);
                }
                if !narrow {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| tools(ui, &mut go));
                }
            });
            let mut rect = row.response.rect;
            if narrow {
                let second = ui.horizontal(|ui| {
                    ui.set_height(32.0);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| tools(ui, &mut go));
                });
                rect = rect.union(second.response.rect);
            }
            paint_band(ui, band, rect);
        });
        if find {
            let q = query.trim().to_string();
            query.clear();
            self.go(crate::nav::Go::StoreTab(Tab::Search), net, false);
            if let Some(w) = self.store_win.as_mut() {
                w.query = q.clone();
            }
            let _ = self.tx.send(Cmd::Store(StoreCmd::Search(q)));
        }
        ui.data_mut(|d| d.insert_temp(qid, query));
        if let Some(g) = go {
            self.go(g, net, ui.input(|i| i.modifiers.ctrl));
        }
    }

    /// The cart count on the band: the cart is loaded once when the store opens (not only on the
    /// cart page), otherwise the band showed "Cart (0)" with games in the cart.
    pub(crate) fn cart_count_tick(&mut self, net: &NetState) {
        if net.account.is_some() && net.cart.is_none() && !self.cart_ui.counted {
            self.cart_ui.counted = true;
            let _ = self.tx.send(Cmd::CartLoad);
        }
    }
}

/// The hint of the store's search box: one word where the box is short.
fn search_hint(ui: &egui::Ui) -> &'static str {
    if ui.available_width() < 220.0 {
        tr!("Поиск", "Search")
    } else {
        tr!("поиск в магазине", "search the store")
    }
}

/// A Steam store tag: light blue text on a dim blue plate, lighter on hover.
fn tag_chip(ui: &mut egui::Ui, text: &str) -> egui::Response {
    let galley = ui.painter().layout_no_wrap(text.to_string(), egui::FontId::proportional(11.5), egui::Color32::WHITE);
    let (rect, resp) = ui.allocate_exact_size(galley.size() + egui::vec2(14.0, 6.0), egui::Sense::click());
    let (bg, fg) = if resp.hovered() {
        (crate::theme::LINK, egui::Color32::WHITE)
    } else {
        (egui::Color32::from_rgb(31, 53, 72), crate::theme::LINK)
    };
    ui.painter().rect_filled(rect, 2.0, bg);
    ui.painter().galley_with_override_text_color(rect.center() - galley.size() / 2.0, galley, fg);
    resp
}

/// The list of suggested games under the store search field: picture, name, price.
/// Returns the game that was clicked.
fn suggestion_popup(ctx: &egui::Context, field: egui::Rect, list: &[crate::storeextra::Suggestion]) -> (Option<u32>, egui::Rect) {
    if list.is_empty() {
        return (None, egui::Rect::NOTHING);
    }
    let mut picked = None;
    let width = field.width().max(320.0);
    let area = egui::Area::new(egui::Id::new("store_suggest"))
        .order(egui::Order::Foreground)
        .fixed_pos(egui::pos2(field.right() - width, field.bottom() + 2.0))
        .show(ctx, |ui| {
            egui::Frame::popup(ui.style()).fill(theme::MENU()).inner_margin(egui::Margin::same(4.0)).show(ui, |ui| {
                ui.set_width(width - 8.0);
                for s in list {
                    let (r, resp) = ui.allocate_exact_size(egui::vec2(width - 8.0, 40.0), egui::Sense::click());
                    if resp.hovered() {
                        ui.painter().rect_filled(r, 2.0, theme::SELECTED());
                    }
                    let img = egui::Rect::from_min_size(r.min + egui::vec2(4.0, 4.0), egui::vec2(85.0, 32.0));
                    if !s.image.is_empty() {
                        egui::Image::new(s.image.as_str()).paint_at(ui, img);
                    }
                    let font = egui::FontId::proportional(13.5);
                    let name = crate::richtext::fix(ui, &s.name);
                    let price_w = if s.price.is_empty() { 0.0 } else { 90.0 };
                    let galley = ui.painter().layout(name, font.clone(), egui::Color32::WHITE, r.width() - 100.0 - price_w);
                    ui.painter().galley(egui::pos2(img.right() + 8.0, r.center().y - galley.size().y / 2.0), galley, egui::Color32::WHITE);
                    if !s.price.is_empty() {
                        ui.painter().text(egui::pos2(r.right() - 6.0, r.center().y), egui::Align2::RIGHT_CENTER, &s.price, font, theme::TEXT2);
                    }
                    if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        picked = Some(s.appid);
                    }
                }
            });
        });
    (picked, area.response.rect)
}

/// What the game page needs from outside the store window: the IsThereAnyDeal key (settings),
/// the friend chosen for a gift and the friends list.
pub(crate) struct PageCtx<'a> {
    pub itad_key: &'a mut String,
    pub itad_edit: &'a mut String,
    pub gift_friend: &'a mut Option<(u64, String)>,
    pub friends: &'a [(u64, String)],
    /// A bundle's or curator's page to open.
    open: &'a mut Option<Page>,
}

/// The adult content warning in place of the page. Some(true) - show the page, Some(false) - back.
/// "Don't ask again" leaves a flag in egui memory for the caller.
fn mature_gate(ui: &mut egui::Ui, name: &str) -> Option<bool> {
    let mut out = None;
    ui.add_space(40.0);
    theme::centered(ui, 560.0, |ui| {
        theme::block(ui, |ui| {
            ui.label(egui::RichText::new(tr!("Предупреждение о содержимом", "Content warning")).font(theme::semibold(18.0)).color(egui::Color32::WHITE));
            ui.add_space(6.0);
            ui.label(trf!(
                "Страница «{name}» может содержать материалы, не подходящие для всех возрастов или для просмотра на работе.",
                "The page for \"{name}\" may contain content that is not appropriate for all ages or for viewing at work."
            ));
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                if theme::buy_button(ui, tr!("Открыть страницу", "View page")).clicked() {
                    out = Some(true);
                }
                if ui.button(tr!("Назад", "Back")).clicked() {
                    out = Some(false);
                }
                if ui
                    .button(tr!("Больше не спрашивать", "Don't ask again"))
                    .on_hover_text(tr!("Вернуть вопрос можно в «Настройки -> Магазин»", "You can turn the question back on in Settings -> Store"))
                    .clicked()
                {
                    ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("mature_never"), true));
                    out = Some(true);
                }
            });
        });
    });
    out
}

/// Price history from IsThereAnyDeal: the lowest Steam price, a small chart, a link to the site.
/// Without a key: where to get one (a free account on isthereanydeal.com).
fn price_history_block(ui: &mut egui::Ui, appid: u32, st: &store::StoreState, cmds: &mut Vec<Cmd>, pc: &mut PageCtx) {
    egui::CollapsingHeader::new(tr!("История цен", "Price history")).id_salt(("price_hist", appid)).show(ui, |ui| {
        if pc.itad_key.is_empty() {
            ui.label(tr!(
                "История цен берется с IsThereAnyDeal. Нужен свой бесплатный ключ: войдите на isthereanydeal.com, откройте «My Apps», создайте приложение и скопируйте API key.",
                "Price history comes from IsThereAnyDeal. It needs your own free key: sign in on isthereanydeal.com, open \"My Apps\", create an app and copy its API key."
            ));
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(pc.itad_edit).hint_text("API key").desired_width(260.0));
                if ui.button(tr!("Сохранить", "Save")).clicked() && !pc.itad_edit.trim().is_empty() {
                    *pc.itad_key = pc.itad_edit.trim().to_string();
                    pc.itad_edit.clear();
                }
                if theme::text_link(ui, "isthereanydeal.com").clicked() {
                    crate::util::open_url(ui.ctx(), "https://isthereanydeal.com/apps/my/");
                }
            });
            return;
        }
        let key = pc.itad_key.trim().to_string();
        // Another key gets its own try, also after a refusal of the previous one.
        if !matches!(st.price_hist.get(&appid), Some(Ok(_))) && st.first_ask(format!("prices {appid} {key}")) {
            cmds.push(Cmd::Store(StoreCmd::PriceHistory { appid, key }));
        }
        match st.price_hist.get(&appid) {
            None => {
                crate::spin::spinner(ui);
            }
            Some(Err(e)) => {
                ui.label(trf!("Не удалось получить историю цен: {e}", "Could not get the price history: {e}"));
                if theme::text_link(ui, tr!("Сменить ключ", "Change the key")).clicked() {
                    pc.itad_key.clear();
                }
            }
            Some(Ok(h)) if h.points.is_empty() => {
                ui.label(tr!("Для этой игры истории цен нет.", "There is no price history for this game."));
            }
            Some(Ok(h)) => {
                if let Some((low, when)) = h.low {
                    ui.label(trf!("Самая низкая цена в Steam: {low:.2} {} ({})", "Lowest Steam price: {low:.2} {} ({})", h.currency, fmt_date(when)));
                }
                price_chart(ui, h);
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new(tr!("Данные: IsThereAnyDeal", "Data: IsThereAnyDeal")).size(11.5).color(theme::DIM));
                    if let Some(u) = &h.url {
                        if theme::text_link(ui, tr!("Подробнее", "More")).clicked() {
                            crate::util::open_url(ui.ctx(), u);
                        }
                    }
                    if theme::text_link(ui, tr!("Сменить ключ", "Change the key")).clicked() {
                        pc.itad_key.clear();
                    }
                });
            }
        }
    });
}

/// A step chart of the price over time (each point holds until the next one).
fn price_chart(ui: &mut egui::Ui, h: &crate::storeextra::PriceHistory) {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width().min(700.0), 140.0), egui::Sense::hover());
    let p = ui.painter_at(rect);
    p.rect_filled(rect, 2.0, egui::Color32::from_black_alpha(60));
    let now = chrono::Utc::now().timestamp().max(0) as u64;
    let t0 = h.points.first().map_or(0, |x| x.time);
    let t1 = now.max(h.points.last().map_or(0, |x| x.time) + 1);
    let max = h.points.iter().map(|x| x.regular.max(x.price)).fold(0.0_f64, f64::max).max(0.01);
    let inner = rect.shrink2(egui::vec2(8.0, 14.0));
    let span = (t1 - t0).max(1) as f32;
    let x = |t: u64| inner.left() + t.saturating_sub(t0) as f32 / span * inner.width();
    let y = |v: f64| inner.bottom() - (v / max) as f32 * inner.height();
    let mut line = Vec::new();
    for (i, pt) in h.points.iter().enumerate() {
        let next = h.points.get(i + 1).map_or(t1, |n| n.time);
        line.push(egui::pos2(x(pt.time), y(pt.price)));
        line.push(egui::pos2(x(next), y(pt.price)));
    }
    p.add(egui::Shape::line(line, egui::Stroke::new(1.5_f32, theme::ACCENT())));
    let font = egui::FontId::proportional(10.5);
    p.text(rect.left_top() + egui::vec2(4.0, 1.0), egui::Align2::LEFT_TOP, format!("{max:.2} {}", h.currency), font.clone(), theme::DIM);
    p.text(rect.left_bottom() + egui::vec2(4.0, -1.0), egui::Align2::LEFT_BOTTOM, fmt_date(t0), font.clone(), theme::DIM);
    p.text(rect.right_bottom() + egui::vec2(-4.0, -1.0), egui::Align2::RIGHT_BOTTOM, fmt_date(t1), font, theme::DIM);
    // The price under the pointer.
    if let Some(pos) = resp.hover_pos() {
        let t = t0 + ((pos.x - inner.left()).max(0.0) / inner.width() * span) as u64;
        if let Some(pt) = h.points.iter().rev().find(|pt| pt.time <= t) {
            p.vline(pos.x, rect.y_range(), egui::Stroke::new(1.0_f32, theme::DIM));
            let cut = if pt.cut > 0 { format!(" (-{}%)", pt.cut) } else { String::new() };
            resp.on_hover_text(format!("{}: {:.2} {}{cut}", fmt_date(pt.time), pt.price, h.currency));
        }
    }
}

/// "Gift to a friend": pick a friend, check their region price (Steam refuses a gift that is much
/// cheaper there), then add the copy to the cart as a gift for them.
fn gift_block(ui: &mut egui::Ui, appid: u32, st: &store::StoreState, cmds: &mut Vec<Cmd>, pc: &mut PageCtx) {
    egui::CollapsingHeader::new(tr!("Подарить другу", "Gift to a friend")).id_salt(("gift", appid)).show(ui, |ui| {
        if pc.friends.is_empty() {
            ui.label(tr!("Список друзей еще не загружен.", "The friends list is not loaded yet."));
            return;
        }
        let shown = pc.gift_friend.as_ref().map_or_else(|| tr!("Выберите друга", "Choose a friend").to_string(), |f| f.1.clone());
        egui::ComboBox::from_id_salt(("gift_friend", appid)).selected_text(shown).width(240.0).show_ui(ui, |ui| {
            for (id, name) in pc.friends {
                if ui.selectable_label(pc.gift_friend.as_ref().is_some_and(|f| f.0 == *id), name).clicked() {
                    *pc.gift_friend = Some((*id, name.clone()));
                }
            }
        });
        let Some((friend, name)) = pc.gift_friend.clone() else { return };
        // The friend stays chosen on the next game's page: checked for each game.
        if !st.gift.contains_key(&(appid, friend)) && st.first_ask(format!("gift {appid} {friend}")) {
            cmds.push(Cmd::Store(StoreCmd::GiftCheck { appid, friend }));
        }
        use crate::storeextra::Verdict;
        match st.gift.get(&(appid, friend)) {
            None => {
                crate::spin::spinner(ui);
            }
            Some(Err(e)) => {
                ui.label(trf!("Не удалось проверить регион друга: {e}", "Could not check the friend's region: {e}"));
            }
            Some(Ok(c)) => {
                let diff = c.difference.map(|d| format!(" ({d:+.0}%)")).unwrap_or_default();
                let cc = c.country.as_deref().map(|x| format!(" ({x})")).unwrap_or_default();
                match &c.verdict {
                    Verdict::Ok => ui.colored_label(
                        theme::PLAY_TEXT,
                        trf!(
                            "Подарок, скорее всего, дойдет: цена в регионе друга{cc} не сильно ниже вашей{diff}.",
                            "The gift should go through: the price in the friend's region{cc} is not much lower than yours{diff}."
                        ),
                    ),
                    Verdict::Blocked => ui.colored_label(
                        ui.visuals().error_fg_color,
                        trf!(
                            "Steam, скорее всего, откажет: в регионе друга{cc} игра заметно дешевле{diff}.",
                            "Steam will most likely refuse: the game is much cheaper in the friend's region{cc}{diff}."
                        ),
                    ),
                    Verdict::Unknown(why) => ui.label(trf!("Проверить не удалось: {why}. Steam решит при оплате.", "Could not check: {why}. Steam decides at checkout.")),
                };
                ui.label(
                    egui::RichText::new(tr!("Это оценка по ценам регионов; окончательно решает Steam при оплате.", "This is an estimate from regional prices; Steam decides at checkout."))
                        .size(11.5)
                        .color(theme::DIM),
                );
                if ui.button(trf!("В корзину как подарок для {name}", "Add to cart as a gift for {name}")).clicked() {
                    UI_REQ.lock().unwrap().push(UiReq::CartGift(appid, friend, name.clone()));
                }
            }
        }
    });
}

/// Other ways to buy the game, as on the Steam page: editions (packages) and bundles with their prices.
/// A bundle opens its own page (what is in it, what you already own).
fn purchase_options_block(ui: &mut egui::Ui, a: &StoreAppInfo, cmds: &mut Vec<Cmd>, pc: &mut PageCtx) {
    // The first option is the game itself (the box above): show the rest.
    let rest: Vec<_> = a.purchase_options.iter().skip(1).filter(|o| !o.name.is_empty()).collect();
    if rest.is_empty() {
        return;
    }
    ui.add_space(6.0);
    for o in rest.into_iter().take(12) {
        let bundle = o.kind == "bundle";
        let bx = egui::Frame::none().fill(egui::Color32::from_rgb(38, 54, 72)).rounding(3.0).inner_margin(egui::Margin { left: 14.0, right: 10.0, top: 10.0, bottom: 10.0 });
        bx.show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    let title = if bundle { trf!("Купить набор «{}»", "Buy {} bundle", o.name) } else { trf!("Купить {}", "Buy {}", o.name) };
                    ui.add(egui::Label::new(egui::RichText::new(crate::richtext::fix(ui, &title)).font(theme::semibold(14.5)).color(egui::Color32::WHITE)).truncate());
                    if bundle {
                        let mut line = trf!("Игр в наборе: {}", "Games in the bundle: {}", o.included_games);
                        if o.bundle_discount_pct > 0 {
                            line.push_str(&trf!(" · скидка за набор {}%", " · bundle discount {}%", o.bundle_discount_pct));
                        }
                        ui.label(egui::RichText::new(line).size(12.0).color(theme::TEXT2));
                        if theme::text_link(ui, tr!("Что входит в набор", "What is in the bundle")).clicked() {
                            *pc.open = Some(Page::Offer(true, o.id));
                        }
                    }
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let green = (egui::Color32::from_rgb(117, 176, 34), egui::Color32::from_rgb(88, 138, 27));
                    if o.price.is_some() && theme::action_button(ui, tr!("В корзину", "Add to Cart"), green.0, green.1, None, true).clicked() {
                        cmds.push(Cmd::CartAdd { pkg: o.id, gift_to: None, bundle });
                    }
                    ui.add_space(8.0);
                    if let Some(p) = &o.price {
                        ui.strong(p);
                    }
                    if o.discount_pct > 0 {
                        if let Some(orig) = &o.original_price {
                            ui.label(egui::RichText::new(orig).strikethrough().color(GRAY));
                        }
                        ui.label(egui::RichText::new(format!("-{}%", o.discount_pct)).color(egui::Color32::BLACK).background_color(GREEN));
                    }
                });
            });
        });
        ui.add_space(6.0);
    }
}

/// A bundle's or package's page: art, price, the games in it (owned ones marked), "Add to cart".
fn offer_view(ui: &mut egui::Ui, key: (bool, u32), st: &store::StoreState, owned: &HashSet<u32>, cmds: &mut Vec<Cmd>, open_page: &mut Option<u32>) -> bool {
    let mut back = false;
    if !st.offers.contains_key(&key) && st.first_ask(format!("offer {key:?}")) {
        cmds.push(Cmd::Store(StoreCmd::Offer { bundle: key.0, id: key.1 }));
    }
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        theme::centered(ui, 940.0, |ui| {
            ui.add_space(6.0);
            if theme::text_link(ui, tr!("< К игре", "< Back to the game")).clicked() {
                back = true;
            }
            let o = match st.offers.get(&key) {
                None => {
                    crate::spin::spinner(ui);
                    return;
                }
                Some(Err(e)) => {
                    ui.label(e);
                    return;
                }
                Some(Ok(o)) => o,
            };
            ui.add_space(6.0);
            ui.horizontal_top(|ui| {
                ui.add(egui::Image::new(o.art.as_str()).fit_to_exact_size(egui::vec2(368.0, 172.0)));
                ui.add_space(12.0);
                ui.vertical(|ui| {
                    ui.label(egui::RichText::new(crate::richtext::fix(ui, &o.name)).font(theme::semibold(22.0)).color(egui::Color32::WHITE));
                    ui.label(egui::RichText::new(if o.bundle { trf!("Набор · товаров: {}", "Bundle · items: {}", o.parts.len()) } else { trf!("Издание · игр: {}", "Package · games: {}", o.parts.len()) }).color(theme::TEXT2));
                    let have = o.parts.iter().filter(|p| !p.apps.is_empty() && p.apps.iter().all(|a| owned.contains(a))).count();
                    if have > 0 {
                        let note = if have == o.parts.len() {
                            tr!("У вас уже есть все из этого набора.", "You already own everything in this bundle.").to_string()
                        } else if o.as_set {
                            trf!("У вас уже есть {have}; этот набор продается только целиком.", "You already own {have}; this bundle is only sold as a whole.")
                        } else {
                            trf!("У вас уже есть {have}: Steam посчитает в корзине цену только за недостающее («Дополните коллекцию»).", "You already own {have}: the Steam cart charges only for the missing items (\"Complete your collection\").")
                        };
                        ui.label(egui::RichText::new(note).color(theme::ACCENT()));
                    }
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if o.discount_pct > 0 {
                            ui.label(egui::RichText::new(format!("-{}%", o.discount_pct)).color(egui::Color32::BLACK).background_color(GREEN));
                            if !o.before.is_empty() {
                                ui.label(egui::RichText::new(&o.before).strikethrough().color(GRAY));
                            }
                        }
                        ui.strong(&o.price);
                        if !o.price.is_empty() && theme::buy_button(ui, tr!("В корзину", "Add to Cart")).clicked() {
                            cmds.push(Cmd::CartAdd { pkg: o.id, gift_to: None, bundle: o.bundle });
                        }
                    });
                });
            });
            ui.add_space(12.0);
            theme::caps_title(ui, tr!("Что входит", "Items included"), None);
            for p in &o.parts {
                let (r, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 52.0), egui::Sense::click());
                if resp.hovered() {
                    ui.painter().rect_filled(r, 2.0, theme::SELECTED());
                }
                if !p.art.is_empty() {
                    egui::Image::new(p.art.as_str()).paint_at(ui, egui::Rect::from_min_size(r.min + egui::vec2(4.0, 4.0), egui::vec2(94.0, 44.0)));
                }
                ui.painter().text(egui::pos2(r.left() + 108.0, r.center().y), egui::Align2::LEFT_CENTER, crate::richtext::fix(ui, &p.name), egui::FontId::proportional(14.0), egui::Color32::WHITE);
                let mine = !p.apps.is_empty() && p.apps.iter().all(|a| owned.contains(a));
                let right = if mine { tr!("В библиотеке", "In library").to_string() } else { p.price.clone() };
                ui.painter().text(egui::pos2(r.right() - 8.0, r.center().y), egui::Align2::RIGHT_CENTER, right, egui::FontId::proportional(13.0), if mine { theme::PLAY_TEXT } else { theme::TEXT2 });
                if let Some(a) = p.apps.first() {
                    if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        *open_page = Some(*a);
                    }
                }
            }
            if let Some(m) = &st.error {
                ui.label(m);
            }
        });
    });
    back
}

/// One curator row: avatar, name, followers. Returns the click.
fn curator_row(ui: &mut egui::Ui, c: &crate::storeextra::CuratorInfo, followed: bool) -> bool {
    let (r, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 56.0), egui::Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(r, 2.0, theme::SELECTED());
    }
    if !c.avatar.is_empty() {
        egui::Image::new(c.avatar.as_str()).rounding(2.0).paint_at(ui, egui::Rect::from_min_size(r.min + egui::vec2(6.0, 6.0), egui::vec2(44.0, 44.0)));
    }
    let x = r.left() + 60.0;
    ui.painter().text(egui::pos2(x, r.top() + 10.0), egui::Align2::LEFT_TOP, crate::richtext::fix(ui, &c.name), egui::FontId::proportional(14.5), egui::Color32::WHITE);
    let mut sub = trf!("{} подписчиков", "{} followers", crate::store::group_digits(c.followers));
    if c.reviews > 0 {
        sub.push_str(&trf!(" · обзоров: {}", " · reviews: {}", c.reviews));
    }
    if followed {
        sub.push_str(tr!(" · вы подписаны", " · following"));
    }
    ui.painter().text(egui::pos2(x, r.top() + 31.0), egui::Align2::LEFT_TOP, sub, egui::FontId::proportional(12.0), theme::TEXT2);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// The "Curators" tab: the curators you follow, then the most followed ones.
fn curators_view(ui: &mut egui::Ui, st: &store::StoreState) -> Option<u64> {
    let mut open = None;
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        theme::centered(ui, 900.0, |ui| {
            theme::caps_title(ui, tr!("Кураторы, на которых вы подписаны", "Curators you follow"), Some(st.followed_names.len()));
            if st.followed_names.is_empty() {
                ui.weak(tr!("Вы ни на кого не подписаны. Подписаться можно на странице куратора.", "You do not follow anyone. You can follow on a curator's page."));
            }
            let mut mine: Vec<(&u64, &String)> = st.followed_names.iter().collect();
            mine.sort_by_key(|(_, n)| n.to_lowercase());
            for (id, name) in mine {
                let info = st.top_curators.as_ref().and_then(|r| r.as_ref().ok()).and_then(|l| l.iter().find(|c| c.id == *id).cloned());
                let c = info.unwrap_or(crate::storeextra::CuratorInfo { id: *id, name: name.clone(), ..Default::default() });
                if curator_row(ui, &c, true) {
                    open = Some(*id);
                }
            }
            ui.add_space(12.0);
            theme::caps_title(ui, tr!("Популярные кураторы", "Top curators"), None);
            match &st.top_curators {
                None => {
                    crate::spin::spinner(ui);
                }
                Some(Err(e)) => {
                    ui.label(trf!("Не удалось загрузить: {e}", "Could not load: {e}"));
                }
                Some(Ok(list)) => {
                    for c in list {
                        if curator_row(ui, c, st.followed.contains(&c.id)) {
                            open = Some(c.id);
                        }
                    }
                }
            }
        });
    });
    open
}

/// A curator's page: who it is, follow, its reviews (newest first, "Show more").
fn curator_view(ui: &mut egui::Ui, id: u64, st: &store::StoreState, cmds: &mut Vec<Cmd>, open_page: &mut Option<u32>) -> bool {
    if !st.curator_info.contains_key(&id) && st.first_ask(format!("curator {id}")) {
        cmds.push(Cmd::Store(StoreCmd::Curator(id)));
    }
    let mut back = false;
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        theme::centered(ui, 940.0, |ui| {
            ui.add_space(6.0);
            if theme::text_link(ui, tr!("< Назад", "< Back")).clicked() {
                back = true;
            }
            let info = match st.curator_info.get(&id) {
                None => {
                    crate::spin::spinner(ui);
                    return;
                }
                Some(Err(e)) => {
                    ui.label(e);
                    return;
                }
                Some(Ok(i)) => i,
            };
            ui.add_space(6.0);
            ui.horizontal_top(|ui| {
                if !info.avatar.is_empty() {
                    ui.add(egui::Image::new(info.avatar.as_str()).fit_to_exact_size(egui::vec2(96.0, 96.0)).rounding(3.0));
                }
                ui.add_space(10.0);
                ui.vertical(|ui| {
                    ui.label(egui::RichText::new(crate::richtext::fix(ui, &info.name)).font(theme::semibold(22.0)).color(egui::Color32::WHITE));
                    ui.label(egui::RichText::new(trf!("{} подписчиков · обзоров: {}", "{} followers · reviews: {}", crate::store::group_digits(info.followers), info.reviews)).color(theme::TEXT2));
                    if !info.description.is_empty() {
                        ui.add(egui::Label::new(crate::richtext::fix(ui, &info.description)).wrap());
                    }
                    ui.horizontal(|ui| {
                        let on = st.followed.contains(&id);
                        let label = if on { tr!("Вы подписаны - отписаться", "Following - unfollow") } else { tr!("Подписаться", "Follow") };
                        if crate::exp::button(ui, label).clicked() {
                            cmds.push(Cmd::Store(StoreCmd::FollowCurator(id, !on)));
                        }
                        if theme::text_link(ui, tr!("Открыть в Steam", "Open in Steam")).clicked() {
                            crate::util::open_url(ui.ctx(), format!("https://store.steampowered.com/curator/{id}/"));
                        }
                    });
                });
            });
            ui.add_space(12.0);
            let (picks, total, loading) = st.curator_picks.get(&id).cloned().unwrap_or_default();
            theme::caps_title(ui, tr!("Обзоры куратора", "Curator reviews"), Some(total as usize));
            for p in &picks {
                let (r, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 78.0), egui::Sense::click());
                if resp.hovered() {
                    ui.painter().rect_filled(r, 2.0, theme::SELECTED());
                }
                if !p.art.is_empty() {
                    egui::Image::new(p.art.as_str()).paint_at(ui, egui::Rect::from_min_size(r.min + egui::vec2(4.0, 6.0), egui::vec2(141.0, 66.0)));
                }
                let x = r.left() + 156.0;
                let (t, col) = match p.verdict {
                    0 => (tr!("Рекомендует", "Recommended"), crate::theme::LINK),
                    1 => (tr!("Не рекомендует", "Not recommended"), egui::Color32::from_rgb(200, 90, 70)),
                    _ => (tr!("Информационный обзор", "Informational"), egui::Color32::from_rgb(190, 160, 90)),
                };
                let painter = ui.painter();
                painter.text(egui::pos2(x, r.top() + 6.0), egui::Align2::LEFT_TOP, crate::richtext::fix(ui, &p.name), egui::FontId::proportional(14.0), egui::Color32::WHITE);
                painter.text(egui::pos2(x, r.top() + 25.0), egui::Align2::LEFT_TOP, format!("{t}  {}", p.date), egui::FontId::proportional(12.0), col);
                let blurb = ui.painter().layout(crate::richtext::fix(ui, &p.blurb), egui::FontId::proportional(12.5), theme::TEXT2, r.right() - x - 100.0);
                ui.painter().galley(egui::pos2(x, r.top() + 42.0), blurb, theme::TEXT2);
                if !p.price.is_empty() {
                    ui.painter().text(egui::pos2(r.right() - 8.0, r.top() + 8.0), egui::Align2::RIGHT_TOP, &p.price, egui::FontId::proportional(13.0), egui::Color32::WHITE);
                }
                if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    *open_page = Some(p.appid);
                }
            }
            if loading {
                crate::spin::spinner(ui);
            } else if (picks.len() as u64) < total && ui.button(tr!("Показать еще", "Show more")).clicked() {
                cmds.push(Cmd::Store(StoreCmd::CuratorPicks { id, start: picks.len() as u32 }));
            }
        });
    });
    back
}
