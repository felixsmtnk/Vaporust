//! "Steam Store" window (a separate Windows window): search, discounts, wishlist
//! and the game page (price, description, screenshots, news, reviews, similar games).
//! Purchase happens on the Steam page in a browser: the launcher does not process payments.

use crate::util::fmt_date;
use crate::util::{Locked as _, Shared as _};
use crate::net::{Cmd, NetState};
use crate::theme::QuietImage;
use crate::store::{self, StoreCmd};
use crate::storecharts::Kind as Chart;
use crate::{theme, LauncherApp};
use steam::steam_client::StoreAppInfo;
use eframe::egui;
use std::collections::HashSet;

#[path = "storelook.rs"]
pub(crate) mod look;
pub(crate) use look::page_bg;

#[derive(Debug, PartialEq, Clone, Copy)]
pub enum Tab {
    /// Home: shelves of discounts, top sellers, new releases and recommendations.
    Home,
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
    /// The order they were added to the wishlist.
    Added,
}

impl Sort {
    const ALL: [Sort; 8] = [Sort::Default, Sort::Name, Sort::PriceAsc, Sort::PriceDesc, Sort::Discount, Sort::Reviews, Sort::Newest, Sort::Added];
    fn label(self) -> &'static str {
        match self {
            Sort::Default => tr!("как в Steam", "as in Steam"),
            Sort::Name => tr!("по названию", "by name"),
            Sort::PriceAsc => tr!("сначала дешевые", "cheapest first"),
            Sort::PriceDesc => tr!("сначала дорогие", "most expensive first"),
            Sort::Discount => tr!("по размеру скидки", "by discount"),
            Sort::Reviews => tr!("по отзывам", "by reviews"),
            Sort::Newest => tr!("сначала новые", "newest first"),
            Sort::Added => tr!("по дате добавления", "by date added"),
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
#[derive(Clone, Debug, PartialEq)]
pub enum Page {
    Game(u32),
    /// A bundle (true) or a package.
    Offer(bool, u32),
    /// A curator (clan number).
    Curator(u64),
    /// A catalogue list: its title and the store search filter ("tags=19", "developer=Valve"...).
    List(String, String),
    /// All tags.
    Tags,
    /// The personal calendar of releases.
    Calendar,
    /// Sales of publishers; one of them ("<group>/<event>" or its address).
    Sales,
    Sale(String),
}

/// Where the store is open, for the back / forward history of the program.
#[derive(Clone, PartialEq)]
pub struct StorePlace {
    tab: Tab,
    chart: Chart,
    page: Option<Page>,
}

pub struct StoreWin {
    sort: Sort,
    only_discount: bool,
    only_free: bool,
    hide_owned: bool,
    /// The search page: filters and the look.
    pub(crate) search: crate::storesearch::Ui,
    tab: Tab,
    query: String,
    /// Open pages (back - pop the last one).
    pages: Vec<Page>,
    /// Details were already requested (so we do not send a command every frame).
    asked: HashSet<u32>,
    deals_asked: bool,
    events_asked: bool,
    pub(crate) chart: Chart,
    pub(crate) calendar: crate::storecal::Opts,
    /// The open tab of a sale page.
    sale_tab: u64,
    pub(crate) wish_opts: crate::storewish::Opts,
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
const ROW_H: f32 = 100.0;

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

impl StoreWin {
    pub fn new() -> Self {
        Self {
            sort: Sort::Default,
            only_discount: false,
            only_free: false,
            hide_owned: false,
            search: Default::default(),
            tab: Tab::Home,
            query: String::new(),
            pages: Vec::new(),
            asked: HashSet::new(),
            deals_asked: false,
            events_asked: false,
            chart: Chart::Top,
            calendar: Default::default(),
            sale_tab: 0,
            wish_opts: Default::default(),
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
        self.discovery_asked = false;
    }
}

impl LauncherApp {
    /// Open the store: in the main window or (detached) in a separate one.
    /// The store on the "Wishlist: <friend>" tab.
    pub(crate) fn open_friend_wishlist(&mut self, id: u64, name: String) {
        self.open_store(None, false);
        self.net.locked().store.locked().friend_wishlist = Some((id, name, None));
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
            }
        }
        // Own wishlist - to mark games as "wishlisted".
        let _ = self.tx.send(Cmd::Store(StoreCmd::Wishlist));
    }

    pub(crate) fn open_store_offer(&mut self, bundle: bool, id: u32) {
        self.open_store_page(Page::Offer(bundle, id));
    }

    pub(crate) fn open_store_page(&mut self, page: Page) {
        self.open_store(None, false);
        self.store_win.get_or_insert_with(StoreWin::new).pages.push(page);
    }

    pub(crate) fn open_curator(&mut self, id: u64) {
        self.open_store_page(Page::Curator(id));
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
        page_bg(ui);
        self.store_band(ui, net);
        // The bar may have moved to another section.
        if self.view != crate::View::Store && !self.store_detached {
            return;
        }
        let shared = net.store.clone();
        let mut st = shared.locked();
        let owned: HashSet<u32> = net.owned.iter().map(|g| g.app_id).collect();
        let installed: HashSet<u32> = self.games.iter().filter(|g| g.ready).map(|g| g.appid).collect();
        let wish: HashSet<u32> = match &st.wishlist {
            Some(Ok(l)) => l.iter().copied().collect(),
            _ => HashSet::new(),
        };
        let minutes = net.owned.iter().map(|g| (g.app_id, g.playtime_forever_minutes)).collect();
        // Friends (people only): names and faces.
        let mut friends: Vec<(u64, String)> = Vec::new();
        let mut people = std::collections::HashMap::new();
        for f in net.roster.reading().values().filter(|f| f.is_friend()) {
            let name = f.nickname.clone().or_else(|| f.persona_name.clone()).unwrap_or_else(crate::social::unknown_name);
            let face = f.avatar_hash.as_ref().map(|h| format!("https://avatars.fastly.steamstatic.com/{h}.jpg")).unwrap_or_default();
            friends.push((f.steam_id, name.clone()));
            people.insert(f.steam_id, (name, face));
        }
        friends.sort_by_key(|f| f.1.to_lowercase());
        // "Because you played...": the two own games played last.
        let mut last: Vec<(u64, u32)> = self.last_played.iter().filter(|(id, t)| **t > 0 && owned.contains(id)).map(|(id, t)| (*t, *id)).collect();
        last.sort_unstable_by(|a, b| b.cmp(a));
        let because: Vec<(u32, String)> = last.iter().take(2).filter_map(|(_, id)| Some((*id, net.owned.iter().find(|g| g.app_id == *id)?.name.clone()))).collect();
        let mine = look::Mine { owned: &owned, installed: &installed, wish: &wish, minutes: &minutes, people: &people };
        let mut acts = look::Acts::default();
        let mut back = false;
        let detached = self.store_detached;
        let Some(w) = self.store_win.as_mut() else { return };
        let frame = egui::Frame::none().inner_margin(egui::Margin { left: 10.0, right: 4.0, top: 0.0, bottom: 0.0 });
        egui::CentralPanel::default().frame(frame).show_inside(ui, |ui| {
            if let Some(e) = &st.error {
                ui.colored_label(theme::ERROR, e);
            }
            let mut open_game: Option<u32> = None;
            match w.pages.last().cloned() {
                Some(Page::Curator(id)) => {
                    back = curator_view(ui, id, &st, &mut acts.cmds, &mut open_game);
                }
                Some(Page::Offer(bundle, id)) => {
                    back = offer_view(ui, (bundle, id), &st, &owned, &mut acts.cmds, &mut open_game);
                }
                Some(Page::List(title, query)) => crate::storesearch::page(ui, &title, &query, w, &st, &mine, &mut acts),
                Some(Page::Tags) => look::tags_page(ui, w, &st, &mut acts),
                Some(Page::Calendar) => crate::storecal::page(ui, &mut w.calendar, &st, &mine, &mut acts),
                Some(Page::Sales) => crate::storesales::list_page(ui, &st, &mut acts),
                Some(Page::Sale(key)) => crate::storesales::sale_page(ui, &key, &mut w.sale_tab, &st, &mine, &mut acts),
                Some(Page::Game(appid)) => {
                    if !st.extras.contains_key(&appid) && st.first_ask(format!("page {appid}")) {
                        acts.cmds.push(Cmd::Store(StoreCmd::Page(appid)));
                    }
                    // Adult content: ask first, as the Steam store does ("View page" / "Don't ask again").
                    let hidden = |a: &StoreAppInfo| !self.settings.mature_ok && !w.mature_open.contains(&appid) && crate::storeextra::is_mature(a);
                    if let Some(a) = st.apps.get(&appid).filter(|a| hidden(a)) {
                        match mature_gate(ui, &a.name) {
                            Some(true) => {
                                w.mature_open.insert(appid);
                            }
                            Some(false) => back = true,
                            None => {}
                        }
                        if ui.ctx().data_mut(|d| d.remove_temp::<bool>(egui::Id::new("mature_never")).is_some()) {
                            self.settings.mature_ok = true;
                        }
                    } else {
                        let mut pc = PageCtx { itad_key: &mut self.settings.itad_key, itad_edit: &mut w.itad_edit, gift_friend: &mut w.gift_friend, friends: &friends };
                        look::game_page(ui, appid, &st, &mine, &mut acts, &mut pc, detached);
                    }
                }
                None if w.tab == Tab::Curators => {
                    if st.first_ask("curators") {
                        acts.cmds.push(Cmd::Store(StoreCmd::TopCurators));
                        acts.cmds.push(Cmd::Store(StoreCmd::IgnoredList));
                    }
                    acts.page = curators_view(ui, &st).map(Page::Curator);
                }
                None if w.tab == Tab::Charts => crate::storecharts::page(ui, w, &st, &mine, &mut acts),
                None if w.tab == Tab::Home => look::home(ui, w, &st, &mine, &because, &mut acts),
                None => list_tab(ui, w, &mut st, &mine, &mut acts),
            }
            if let Some(id) = open_game {
                acts.page = Some(Page::Game(id));
            }
        });
        if let Some((id, name)) = crate::storetags::window(ui.ctx(), &st, &mut acts.cmds) {
            acts.page = Some(Page::List(name, format!("tags={id}")));
        }
        // Details of the games on the screen, once each.
        let missing: Vec<u32> = acts.missing.iter().copied().filter(|id| w.asked.insert(*id)).collect();
        if !missing.is_empty() {
            acts.cmds.push(Cmd::Store(StoreCmd::Details(missing)));
        }
        drop(st);
        if acts.close_friend {
            shared.locked().friend_wishlist = None;
            if w.tab == Tab::FriendWishlist {
                w.tab = Tab::Wishlist;
            }
        }
        if let Some((tab, chart)) = acts.tab {
            w.set_tab(tab);
            if let Some(c) = chart {
                w.chart = c;
            }
        }
        if let Some(p) = acts.page {
            w.pages.push(p);
        } else if back || acts.back {
            if detached || self.nav_back.is_empty() {
                w.pages.pop();
            } else {
                self.step_back();
            }
        }
        for c in acts.cmds {
            let _ = self.tx.send(c);
        }
        if let Some(id) = acts.play {
            let ctx = ui.ctx().clone();
            self.start(id, &ctx);
        }
        if let Some((id, name)) = acts.install {
            self.ask_install(id, name);
        }
    }
}

/// The lists of the store: search results, specials, charts, recommendations, wishlists.
fn list_tab(ui: &mut egui::Ui, w: &mut StoreWin, st: &mut store::StoreState, m: &look::Mine, acts: &mut look::Acts) {
    let wide = |ui: &mut egui::Ui, add: &mut dyn FnMut(&mut egui::Ui)| {
        // The same column as the rows below (they also have a scroll bar on the right).
        ui.horizontal(|ui| {
            let all = ui.available_width() - 14.0;
            let cw = all.min(LIST_W);
            ui.add_space((all - cw) / 2.0);
            ui.vertical(|ui| {
                ui.set_width(cw);
                add(ui);
            });
        });
    };
    let friend = st.friend_wishlist.as_ref().map(|f| (f.0, f.1.clone()));
    let title = match w.tab {
        Tab::Deals | Tab::Events => tr!("Скидки и акции", "Specials").to_string(),
        Tab::Discovery => tr!("Подобрано для вас", "Picked for you").to_string(),
        Tab::FriendWishlist => trf!("Желаемое: {}", "{}'s wishlist", friend.as_ref().map(|f| f.1.as_str()).unwrap_or("")),
        _ => tr!("Список желаемого", "Your wishlist").to_string(),
    };
    let hint = match w.tab {
        Tab::Deals => Some(tr!("Самые продаваемые игры в вашем регионе, на которые сейчас есть скидка.", "The best-selling games in your region that are on sale now.")),
        Tab::Discovery => Some(tr!("Игры, которые Steam подобрал по вашим играм и списку желаемого.", "Games Steam picked by your games and wishlist.")),
        Tab::Events => Some(tr!("Скидка дня, скидки недели и выходных, бесплатные выходные, новинки и обновления.", "Daily, midweek and weekend deals, free weekends, new releases and updates.")),
        _ => None,
    };
    wide(ui, &mut |ui| {
        theme::page_head(ui, None, &title, |ui| {
            let wish = matches!(w.tab, Tab::Wishlist | Tab::FriendWishlist);
            if wish {
                let n = w.wish_opts.count();
                let label = if n > 0 { trf!("Параметры ({n})", "Options ({n})") } else { tr!("Параметры", "Options").to_string() };
                if theme::tab(ui, w.wish_opts.open, label).clicked() {
                    w.wish_opts.open = !w.wish_opts.open;
                }
            }
            let active = [w.only_discount, w.only_free, w.hide_owned].iter().filter(|b| **b).count();
            let label = if active > 0 { trf!("Фильтры ({active})", "Filters ({active})") } else { tr!("Фильтры", "Filters").to_string() };
            // A wishlist has its own panel instead.
            if !wish {
            ui.menu_button(label, |ui| {
                theme::menu_style(ui);
                theme::switch(ui, true, &mut w.only_discount, tr!("Только со скидкой", "Discounted only"));
                theme::switch(ui, true, &mut w.only_free, tr!("Только бесплатные", "Free only"));
                theme::switch(ui, true, &mut w.hide_owned, tr!("Скрыть купленные", "Hide owned"));
            });
            }
            egui::ComboBox::from_id_salt("store_sort").selected_text(w.sort.label()).width(150.0).show_ui(ui, |ui| {
                for s in Sort::ALL.into_iter().filter(|s| *s != Sort::Added || w.tab == Tab::Wishlist) {
                    ui.selectable_value(&mut w.sort, s, s.label());
                }
            });
            if wish {
                let room = (ui.available_width() - 310.0).clamp(90.0, 200.0);
                theme::search_field(ui, &mut w.wish_query, tr!("Поиск в списке", "Search the list"), room);
            }
        });
        let has_row = friend.is_some() || !matches!(w.tab, Tab::Wishlist | Tab::FriendWishlist);
        if has_row {
            ui.horizontal_wrapped(|ui| match w.tab {
            Tab::Deals | Tab::Events => {
                theme::segment(ui, &mut w.tab, &[(Tab::Deals, tr!("Популярное со скидкой", "Popular discounted")), (Tab::Events, tr!("Акции Steam", "Steam events"))]);
            }
            Tab::Discovery => {
                let current: Vec<u32> = st.discovery.as_ref().and_then(|r| r.as_ref().ok()).cloned().unwrap_or_default();
                if ui
                    .button(tr!("Показать другие игры", "Show other games"))
                    .on_hover_text(tr!("Отметить эти игры просмотренными (как «Далее» в Steam) и подобрать новые", "Mark these games as viewed (like \"Next\" in Steam) and pick new ones"))
                    .clicked()
                {
                    acts.cmds.push(Cmd::Store(StoreCmd::Discovery { rebuild: false, skip: current }));
                }
            }
            Tab::Wishlist | Tab::FriendWishlist if friend.is_some() => {
                // A friend's wishlist opened from the profile stays next to the own one.
                let f = friend.clone().unwrap_or_default();
                theme::segment(ui, &mut w.tab, &[(Tab::Wishlist, tr!("Мой список", "My wishlist")), (Tab::FriendWishlist, f.1.as_str())]);
                if theme::text_link(ui, tr!("Закрыть список друга", "Close the friend's list")).clicked() {
                    acts.close_friend = true;
                }
            }
            _ => {}
            });
        }
        if let Some(h) = hint {
            ui.label(egui::RichText::new(h).size(12.5).color(theme::WEAK));
        }
    });
    ui.add_space(6.0);
    // Labels: the place in a chart, what event and until what date.
    let badges: std::collections::HashMap<u32, String> = match (&w.tab, &st.events) {
        (Tab::Events, Some(Ok(v))) => v
            .iter()
            .map(|(id, kind, end)| {
                use chrono::TimeZone;
                let until = chrono::Local.timestamp_opt(*end as i64, 0).single().map(|t| trf!(" · до {}", " · until {}", t.format("%d.%m"))).unwrap_or_default();
                (*id, format!("{kind}{until}"))
            })
            .collect(),
        _ => Default::default(),
    };
    let ids: Option<Result<Vec<u32>, String>> = match w.tab {
        Tab::Home | Tab::Curators | Tab::Charts => None,
        Tab::Deals => {
            if !w.deals_asked && st.deals.is_none() {
                w.deals_asked = true;
                acts.cmds.push(Cmd::Store(StoreCmd::Deals));
            }
            st.deals.clone()
        }
        Tab::Events => {
            if !w.events_asked && st.events.is_none() {
                w.events_asked = true;
                acts.cmds.push(Cmd::Store(StoreCmd::Events));
            }
            st.events.as_ref().map(|r| r.clone().map(|v| v.iter().map(|e| e.0).collect()))
        }
        Tab::Wishlist => st.wishlist.clone(),
        Tab::FriendWishlist => st.friend_wishlist.as_ref().and_then(|f| f.2.clone()),
        Tab::Discovery => {
            if !w.discovery_asked && st.discovery.is_none() {
                w.discovery_asked = true;
                acts.cmds.push(Cmd::Store(StoreCmd::Discovery { rebuild: false, skip: Vec::new() }));
            }
            st.discovery.clone()
        }
    };
    let all = match ids {
        None => {
            ui.vertical_centered(crate::spin::spinner);
            return;
        }
        Some(Err(e)) => {
            theme::empty(ui, theme::icon_info, tr!("Не удалось загрузить", "Could not load"), &e);
            return;
        }
        Some(Ok(v)) if v.is_empty() => {
            if w.tab == Tab::Wishlist {
                theme::empty(ui, theme::icon_star, tr!("Список желаемого пуст", "Your wishlist is empty"), tr!("Откройте игру в магазине и нажмите «В список желаемого»: о скидке придет уведомление.", "Open a game in the store and press \"Add to your wishlist\": you will be notified about discounts."));
            } else {
                theme::empty(ui, theme::icon_search, tr!("Ничего не найдено", "Nothing found"), tr!("Попробуйте другое название.", "Try another name."));
            }
            return;
        }
        Some(Ok(v)) => v,
    };
    // Filters and sorting need details of all games in the list: missing ones are loaded, and
    // until they arrive the games are not shown.
    let q = w.wish_query.trim().to_lowercase();
    let is_wish = matches!(w.tab, Tab::Wishlist | Tab::FriendWishlist);
    if w.sort == Sort::Added && w.tab != Tab::Wishlist {
        w.sort = Sort::Default;
    }
    if is_wish && w.wish_opts.open {
        // The steps of the price need all the games.
        acts.missing.extend(all.iter().copied().filter(|id| !st.apps.contains_key(id)));
        let known: Vec<&StoreAppInfo> = all.iter().filter_map(|id| st.apps.get(id)).collect();
        wide(ui, &mut |ui| w.wish_opts.panel(ui, &known));
        ui.add_space(6.0);
    }
    if is_wish && w.wish_opts.needs_facts() {
        let ids: Vec<u32> = all.iter().copied().filter(|id| !st.facts.contains_key(id) && st.first_ask(format!("facts {id}"))).collect();
        if !ids.is_empty() {
            acts.cmds.push(Cmd::Store(StoreCmd::Facts(ids)));
        }
    }
    let wish_filter = is_wish && !q.is_empty();
    let narrowed = if is_wish { w.wish_opts.count() > 0 } else { w.only_discount || w.only_free || w.hide_owned };
    let filtering = w.sort != Sort::Default || narrowed || wish_filter;
    let ids: Vec<u32> = if filtering {
        acts.missing.extend(all.iter().copied().filter(|id| !st.apps.contains_key(id)));
        let mut v: Vec<&StoreAppInfo> = all
            .iter()
            .filter_map(|id| st.apps.get(id))
            .filter(|a| is_wish || (!w.only_discount || a.discount_pct > 0) && (!w.only_free || a.is_free) && (!w.hide_owned || !m.owned.contains(&a.app_id)))
            .filter(|a| !is_wish || w.wish_opts.fits(a, st.facts.get(&a.app_id)))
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
            Sort::Added => {
                let added = store::WISH_ADDED.locked();
                v.sort_by_key(|a| std::cmp::Reverse(added.get(&a.app_id).copied().unwrap_or(0)));
            }
        }
        v.into_iter().map(|a| a.app_id).collect()
    } else {
        all.clone()
    };
    let loaded = all.iter().filter(|id| st.apps.contains_key(id)).count();
    if filtering || is_wish {
        wide(ui, &mut |ui| {
            ui.horizontal(|ui| {
                let text = if filtering { trf!("Показано: {} из {}", "Shown: {} of {}", ids.len(), all.len()) } else { trf!("Игр в списке: {}", "Games in the list: {}", all.len()) };
                ui.label(egui::RichText::new(text).size(12.5).color(theme::WEAK));
                if filtering && loaded < all.len() {
                    crate::spin::spinner(ui);
                }
            });
        });
    }
    // Own wishlist without filters: the order changes by right click (like dragging in Steam).
    let ranked = is_wish && w.sort == Sort::Default;
    let reorder = w.tab == Tab::Wishlist && !filtering && crate::exp::on();
    let mut moved: Option<(usize, usize)> = None;
    let own_list = w.tab == Tab::Wishlist;
    let place: std::collections::HashMap<u32, usize> = if ranked { all.iter().enumerate().map(|(i, id)| (*id, i)).collect() } else { Default::default() };
    let row_h = if is_wish && w.wish_opts.compact { 60.0 } else { ROW_H };
    egui::ScrollArea::vertical().id_salt(("store_list", w.tab as u8)).auto_shrink([false, false]).show_rows(ui, row_h - ui.spacing().item_spacing.y, ids.len(), |ui, range| {
        theme::centered(ui, LIST_W, |ui| {
            for id in &ids[range] {
                let id = *id;
                let a = st.apps.get(&id);
                if a.is_none() {
                    acts.missing.push(id);
                }
                let row = look::big_row(ui, row_h - ui.spacing().item_spacing.y, id, a, place.get(&id).map(|p| p + 1), badges.get(&id).map(String::as_str), own_list, m, acts);
                if row.clicked() {
                    acts.page = Some(Page::Game(id));
                }
                if reorder {
                    let pos = all.iter().position(|x| *x == id).unwrap_or(0);
                    row.context_menu(|ui| {
                        theme::menu_style(ui);
                        theme::menu_header(ui, &trf!("Место в списке: {}", "Place in the list: {}", pos + 1));
                        for (label, to) in [
                            (tr!("В начало", "To the top"), 0usize),
                            (tr!("Выше", "Up"), pos.saturating_sub(1)),
                            (tr!("Ниже", "Down"), (pos + 1).min(all.len() - 1)),
                            (tr!("В конец", "To the bottom"), all.len() - 1),
                        ] {
                            if theme::menu_item_on(ui, to != pos, label) {
                                moved = Some((pos, to));
                                ui.close_menu();
                            }
                        }
                    });
                }
            }
        });
    });
    if let Some((from, to)) = moved {
        let mut order = all.clone();
        let id = order.remove(from);
        order.insert(to, id);
        let upto = from.max(to);
        let updates: Vec<(u32, u32)> = order.iter().take(upto + 1).enumerate().map(|(i, a)| (*a, i as u32 + 1)).collect();
        acts.cmds.push(Cmd::WishlistReorder(updates));
        st.wishlist = Some(Ok(order));
    }
}

/// Width of the column of store lists.
const LIST_W: f32 = 1000.0;

/// Game page actions that need the whole LauncherApp (award, review, cart windows).
pub enum UiReq {
    /// The game's community page (discussions, guides, screenshots).
    Hub(u32, String),
    Workshop(u32, String),
    /// The points shop on this kind of items.
    Points(u32),
    Achievements(u32, String),
    /// The game's page in the library.
    Library(u32),
    /// Join a game with a command of Steam: the game, the command.
    Join(u32, String),
    /// A menu with invitations is open: what does this account play.
    OwnGame,
    /// The game's page in the store.
    Store(u32),
    /// A command for the network thread.
    Net(Cmd),
    /// Any address: the program's own page for it, or the browser (route.rs).
    Link(String),
    /// Cards of a game in the badges of a person: whose, game, foil.
    Cards(u64, u32, bool),
    /// A page of a person whose short name was resolved.
    PersonPage(u64, Option<crate::person::Tab>),
    /// A "sharedfiles" page was looked at (None - its kind is unknown).
    Shared(u64, Option<crate::route::Shared>),
    /// A person's profile.
    Person(u64),
    /// A new group chat with this friend in it.
    GroupWith(u64),
    /// A news item to read.
    News(crate::newsfeed::FeedItem),
    /// The news section of a game hub.
    HubNews(u32, String),
    Award(u32, String, String),
    Review(u32, String),
    Cart(u32),
    /// "Gift": add to the cart as a gift for this friend (SteamID, name).
    CartGift(u32, u64, String),
}

pub static UI_REQ: std::sync::Mutex<Vec<UiReq>> = std::sync::Mutex::new(Vec::new());

/// Ask the main window to open something (from pages and threads without access to it).
pub fn ask(r: UiReq) {
    UI_REQ.locked().push(r);
}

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
    look::heading(ui, tr!("Что говорят кураторы", "What curators say"), None);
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
                                crate::route::open(c.link.clone());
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
                        crate::route::open(c.review_url.clone());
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

impl StoreWin {
    pub(crate) fn place(&self) -> StorePlace {
        StorePlace { tab: self.tab, chart: self.chart, page: self.pages.last().cloned() }
    }

    /// The address of the open page in the web store.
    pub(crate) fn address(&self) -> String {
        const STORE: &str = "https://store.steampowered.com";
        match self.pages.last() {
            Some(Page::Game(id)) => format!("{STORE}/app/{id}/"),
            Some(Page::Offer(true, id)) => format!("{STORE}/bundle/{id}/"),
            Some(Page::Offer(false, id)) => format!("{STORE}/sub/{id}/"),
            Some(Page::Curator(id)) => format!("{STORE}/curator/{id}/"),
            Some(Page::List(_, filter)) => format!("{STORE}/search/?{filter}"),
            Some(Page::Tags) => format!("{STORE}/tag/browse/"),
            Some(Page::Calendar) => format!("{STORE}/personalcalendar/"),
            Some(Page::Sales) => format!("{STORE}/news/collection/sales/"),
            Some(Page::Sale(k)) if k.starts_with(STORE) => k.clone(),
            Some(Page::Sale(k)) => match k.split_once('/') {
                Some((clan, gid)) => format!("{STORE}/news/group/{clan}/view/{gid}"),
                None => format!("{STORE}/"),
            },
            None => match self.tab {
                Tab::Deals | Tab::Events => format!("{STORE}/specials/"),
                Tab::Charts => format!("{STORE}/charts/"),
                Tab::Discovery => format!("{STORE}/explore/"),
                Tab::Curators => format!("{STORE}/curators/"),
                Tab::Home | Tab::Wishlist | Tab::FriendWishlist => format!("{STORE}/"),
            },
        }
    }

    pub(crate) fn go_place(&mut self, p: StorePlace) {
        self.tab = p.tab;
        self.chart = p.chart;
        self.pages = p.page.into_iter().collect();
    }

    /// Section tour (tour.rs): open a catalogue list.
    pub(crate) fn tour_page(&mut self, title: &str, query: &str) {
        self.pages = vec![if query.is_empty() { Page::Tags } else { Page::List(title.into(), query.into()) }];
    }

    pub(crate) fn tab(&self) -> Tab {
        self.tab
    }

    pub(crate) fn set_tab(&mut self, tab: Tab) {
        // The text of the last search does not stay in the field on another page.
        self.query.clear();
        self.tab = tab;
        self.pages.clear();
    }
    /// Section tour (tour.rs): search text.
    pub(crate) fn tour_search(&mut self, q: &str) {
        self.query = q.to_string();
        self.pages = vec![look::search_page(q)];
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

impl LauncherApp {
    /// The cart count on the band: the cart is loaded once when the store opens (not only on the
    /// cart page), otherwise the band showed "Cart (0)" with games in the cart.
    pub(crate) fn cart_count_tick(&mut self, net: &NetState) {
        if net.account.is_some() && net.cart.is_none() && !self.cart_ui.counted {
            self.cart_ui.counted = true;
            let _ = self.tx.send(Cmd::CartLoad);
        }
    }
}

/// "Recommendations for you" under the cart: games like `first`, otherwise the discovery queue.
/// Returns the game to open.
pub(crate) fn recommended(ui: &mut egui::Ui, first: Option<u32>, st: &store::StoreState, net: &NetState, cmds: &mut Vec<Cmd>) -> Option<u32> {
    let owned: HashSet<u32> = net.owned.iter().map(|g| g.app_id).collect();
    let mut ids: Vec<u32> = Vec::new();
    if let Some(id) = first {
        if !st.similar.contains_key(&id) && st.first_ask(format!("similar {id}")) {
            cmds.push(Cmd::Store(StoreCmd::Similar(id)));
        }
        ids = st.similar.get(&id).cloned().unwrap_or_default();
    }
    if ids.is_empty() {
        if st.discovery.is_none() && st.first_ask("discovery") {
            cmds.push(Cmd::Store(StoreCmd::Discovery { rebuild: false, skip: Vec::new() }));
        }
        ids = st.discovery.as_ref().and_then(|r| r.as_ref().ok()).cloned().unwrap_or_default();
    }
    ids.retain(|id| !owned.contains(id));
    if ids.is_empty() {
        return None;
    }
    let wish: HashSet<u32> = st.wishlist.as_ref().and_then(|r| r.as_ref().ok()).map(|l| l.iter().copied().collect()).unwrap_or_default();
    let none = HashSet::new();
    let m = look::Mine { owned: &owned, installed: &none, wish: &wish, minutes: &Default::default(), people: &Default::default() };
    let mut acts = look::Acts::default();
    look::shelf(ui, tr!("Рекомендуем вам", "Recommendations for you"), &Some(Ok(ids)), 1, false, st, &m, &mut acts);
    acts.missing.retain(|id| st.first_ask(format!("details {id}")));
    if !acts.missing.is_empty() {
        cmds.push(Cmd::Store(StoreCmd::Details(acts.missing)));
    }
    cmds.append(&mut acts.cmds);
    match acts.page {
        Some(Page::Game(id)) => Some(id),
        _ => None,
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
pub(crate) fn tag_chip(ui: &mut egui::Ui, text: &str) -> egui::Response {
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
                        egui::Image::new(s.image.as_str()).paint_quiet(ui, img);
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
    let now = crate::util::unix_now();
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
                    UI_REQ.locked().push(UiReq::CartGift(appid, friend, name.clone()));
                }
            }
        }
    });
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
                    egui::Image::new(p.art.as_str()).paint_quiet(ui, egui::Rect::from_min_size(r.min + egui::vec2(4.0, 4.0), egui::vec2(94.0, 44.0)));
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

/// A curator card: avatar, name, followers. Returns the click.
fn curator_card(ui: &mut egui::Ui, w: f32, c: &crate::storeextra::CuratorInfo, followed: bool) -> bool {
    let (r, resp) = ui.allocate_exact_size(egui::vec2(w, 64.0), egui::Sense::click());
    if !ui.is_rect_visible(r) {
        return false;
    }
    ui.painter().rect_filled(r, 2.0, look::plate_bg(resp.hovered()));
    let face = egui::Rect::from_min_size(r.min + egui::vec2(8.0, 8.0), egui::vec2(48.0, 48.0));
    if c.avatar.is_empty() {
        ui.painter().rect_filled(face, 2.0, theme::BUTTON());
        theme::icon_person(ui.painter(), face.shrink(14.0), theme::WEAK);
    } else {
        egui::Image::new(c.avatar.as_str()).rounding(2.0).paint_quiet(ui, face);
    }
    let x = face.right() + 12.0;
    let line = |text: String, font: egui::FontId, color: egui::Color32, y: f32| {
        let mut job = egui::text::LayoutJob::simple_singleline(text, font, color);
        job.wrap = egui::text::TextWrapping::truncate_at_width(r.right() - x - 8.0);
        let g = ui.painter().layout_job(job);
        ui.painter().galley(egui::pos2(x, y), g, color);
    };
    line(crate::richtext::fix(ui, &c.name), theme::semibold(14.5), egui::Color32::WHITE, r.top() + 12.0);
    let mut sub = String::new();
    if c.followers > 0 {
        sub = trf!("{} подписчиков", "{} followers", crate::store::group_digits(c.followers));
    }
    if c.reviews > 0 {
        sub.push_str(&trf!(" · обзоров: {}", " · reviews: {}", c.reviews));
    }
    line(sub, egui::FontId::proportional(12.0), theme::WEAK, r.top() + 35.0);
    if followed {
        theme::icon_check(ui.painter(), egui::Rect::from_center_size(egui::pos2(r.right() - 16.0, r.top() + 16.0), egui::vec2(11.0, 11.0)), theme::PLAY_TEXT);
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// The "Curators" tab: the curators you follow, then the most followed ones.
fn curators_view(ui: &mut egui::Ui, st: &store::StoreState) -> Option<u64> {
    let mut open = None;
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        theme::centered(ui, LIST_W, |ui| {
            theme::page_head(ui, None, tr!("Кураторы Steam", "Steam Curators"), |_| {});
            let mut cards = |ui: &mut egui::Ui, list: &[crate::storeextra::CuratorInfo]| {
                let all = ui.available_width();
                let n = ((all / 300.0).floor() as usize).clamp(1, 3);
                let w = (all + 8.0) / n as f32 - 8.0;
                for line in list.chunks(n) {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        for c in line {
                            if curator_card(ui, w, c, st.followed.contains(&c.id) || st.followed_names.contains_key(&c.id)) {
                                open = Some(c.id);
                            }
                        }
                    });
                }
            };
            let top = st.top_curators.as_ref().and_then(|r| r.as_ref().ok());
            theme::caps_title(ui, tr!("Ваши подписки", "You follow"), Some(st.followed_names.len()));
            if st.followed_names.is_empty() {
                ui.label(egui::RichText::new(tr!("Вы ни на кого не подписаны. Подписаться можно на странице куратора: его советы будут видны на страницах игр.", "You do not follow anyone. Follow on a curator's page: their advice will be shown on game pages.")).color(theme::WEAK));
            }
            let mut mine: Vec<crate::storeextra::CuratorInfo> = st
                .followed_names
                .iter()
                .map(|(id, name)| {
                    let info = top.and_then(|l| l.iter().find(|c| c.id == *id).cloned());
                    info.unwrap_or(crate::storeextra::CuratorInfo { id: *id, name: name.clone(), ..Default::default() })
                })
                .collect();
            mine.sort_by_key(|c| c.name.to_lowercase());
            cards(ui, &mine);
            ui.add_space(14.0);
            theme::caps_title(ui, tr!("Популярные кураторы", "Top curators"), None);
            match &st.top_curators {
                None => {
                    crate::spin::spinner(ui);
                }
                Some(Err(e)) => {
                    ui.label(trf!("Не удалось загрузить: {e}", "Could not load: {e}"));
                }
                Some(Ok(list)) => cards(ui, list),
            }
            ui.add_space(14.0);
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
                    egui::Image::new(p.art.as_str()).paint_quiet(ui, egui::Rect::from_min_size(r.min + egui::vec2(4.0, 6.0), egui::vec2(141.0, 66.0)));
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
