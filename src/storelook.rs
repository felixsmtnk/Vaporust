//! How the store looks: the navy bar with its drop-down panels, the storefront (carousel, shelves,
//! lists), the catalogue by tags, and the game page in two columns, as on store.steampowered.com.
//! The state and the lists live in storewin.rs (this is its child module).

use super::*;
use crate::theme::QuietImage;
use crate::nav::{drop_item, hover_panel, Go};

#[path = "storegame.rs"]
mod game;
pub(super) use game::game_page;
pub(crate) use game::feature_icon;

/// What the user asked for on a store page; carried out by LauncherApp after the page is drawn.
#[derive(Default)]
pub(crate) struct Acts {
    pub cmds: Vec<Cmd>,
    pub page: Option<Page>,
    pub tab: Option<(Tab, Option<Chart>)>,
    pub play: Option<u32>,
    pub install: Option<(u32, String)>,
    /// "Back" on the page (a separate window has no arrows of its own).
    pub back: bool,
    /// Close the friend's wishlist.
    pub close_friend: bool,
    /// Games on the screen whose details are not loaded yet.
    pub missing: Vec<u32>,
}

/// What the pages need to know about the account.
pub(crate) struct Mine<'a> {
    pub owned: &'a HashSet<u32>,
    pub installed: &'a HashSet<u32>,
    pub wish: &'a HashSet<u32>,
    /// appid -> minutes played.
    pub minutes: &'a std::collections::HashMap<u32, u32>,
    /// Friends: SteamID -> (name, avatar).
    pub people: &'a std::collections::HashMap<u64, (String, String)>,
}

/// The dark plate of store cards on the navy page.
pub(crate) fn plate_bg(hover: bool) -> egui::Color32 {
    if hover {
        egui::Color32::from_rgb(44, 66, 92)
    } else {
        egui::Color32::from_black_alpha(80)
    }
}

/// The navy background of all store pages.
pub(crate) fn page_bg(ui: &egui::Ui) {
    let r = ui.max_rect().expand(8.0).intersect(ui.clip_rect());
    let (top, low) = theme::store_navy();
    let cut = egui::Rect::from_min_max(r.min, egui::pos2(r.right(), (r.top() + 260.0).min(r.bottom())));
    ui.painter().rect_filled(r, 0.0, low);
    theme::vgradient_rect(ui.painter(), cut, top, low);
}

/// (discount %, old price, price or "Free") of a store plate; empty price - nothing to show.
fn price_texts(a: &StoreAppInfo) -> (i32, String, String) {
    if a.coming_soon {
        (0, String::new(), tr!("Скоро", "Coming soon").into())
    } else if let Some(p) = a.price.as_ref().filter(|_| !a.is_free) {
        (a.discount_pct, a.original_price.clone().unwrap_or_default(), p.clone())
    } else if a.is_free {
        (0, String::new(), tr!("Бесплатно", "Free").into())
    } else {
        (0, String::new(), String::new())
    }
}

/// "IN LIBRARY" / "ON WISHLIST" flag in the corner of a game picture.
fn flag(ui: &egui::Ui, at: egui::Pos2, owned: bool, wished: bool) {
    let (text, bg, fg) = if owned {
        (tr!("В БИБЛИОТЕКЕ", "IN LIBRARY"), egui::Color32::from_rgb(79, 149, 189), egui::Color32::WHITE)
    } else if wished {
        (tr!("В ЖЕЛАЕМОМ", "ON WISHLIST"), egui::Color32::from_rgb(211, 222, 226), egui::Color32::from_rgb(17, 17, 17))
    } else {
        return;
    };
    let g = ui.painter().layout_no_wrap(text.to_string(), theme::semibold(9.5), fg);
    let r = egui::Rect::from_min_size(at, g.size() + egui::vec2(12.0, 5.0));
    ui.painter().rect_filled(r, 0.0, bg);
    ui.painter().galley(r.center() - g.size() / 2.0, g, fg);
}

/// A store capsule: the header picture, the flag, the price plate over its corner, the name below.
pub(crate) fn card(ui: &mut egui::Ui, id: u32, a: Option<&StoreAppInfo>, w: f32, m: &Mine) -> egui::Response {
    let img_h = w * 215.0 / 460.0;
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, img_h + 27.0), egui::Sense::click());
    if !ui.is_rect_visible(rect) {
        return resp;
    }
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    ui.painter().rect_filled(rect, 2.0, plate_bg(resp.hovered()));
    let img = egui::Rect::from_min_size(rect.min, egui::vec2(w, img_h));
    let name = a.map(|a| a.name.as_str()).unwrap_or("");
    theme::game_pic(ui, img, &capsule(ui, id, a), name);
    flag(ui, img.min + egui::vec2(0.0, 6.0), m.owned.contains(&id), m.wish.contains(&id));
    let Some(a) = a else {
        let mut c = ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink(6.0)));
        crate::spin::spinner(&mut c);
        return resp;
    };
    let (off, old, now) = price_texts(a);
    if !now.is_empty() && !m.owned.contains(&id) {
        theme::price_plate(ui.painter(), img.right_bottom(), off, &old, &now);
    }
    if resp.contains_pointer() {
        // The star: into the wishlist and out of it without opening the page.
        if !m.owned.contains(&id) {
            let s = egui::Rect::from_min_size(img.right_top() + egui::vec2(-28.0, 4.0), egui::vec2(24.0, 24.0));
            let star = ui.interact(s, resp.id.with("wish"), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            ui.painter().rect_filled(s, 2.0, egui::Color32::from_black_alpha(if star.hovered() { 230 } else { 170 }));
            let on = m.wish.contains(&id);
            theme::icon_star(ui.painter(), s.shrink(5.0), if on { theme::ACCENT() } else { egui::Color32::WHITE });
            let hint = if on { tr!("Убрать из желаемого", "Remove from your wishlist") } else { tr!("В желаемое", "Add to your wishlist") };
            if star.on_hover_text(hint).clicked() {
                ask(UiReq::Net(Cmd::Store(StoreCmd::WishlistSet(id, !on))));
            }
        }
        hover_card(ui, &resp, a);
    }
    let c = if resp.hovered() { egui::Color32::WHITE } else { theme::TEXT2 };
    let mut job = egui::text::LayoutJob::simple_singleline(crate::richtext::fix(ui, &a.name), egui::FontId::proportional(12.5), c);
    job.wrap = egui::text::TextWrapping::truncate_at_width(w - 16.0);
    let g = ui.painter().layout_job(job);
    ui.painter().galley(egui::pos2(rect.left() + 8.0, img.bottom() + 13.5 - g.size().y / 2.0), g, c);
    resp
}

/// The card beside a game under the mouse, as in the Steam store: changing screenshots, name, date,
/// reviews, tags, systems. Appears after a short stop on the game.
pub(crate) fn hover_card(ui: &egui::Ui, resp: &egui::Response, a: &StoreAppInfo) {
    let ctx = ui.ctx();
    let key = egui::Id::new("store_hover");
    let now = ui.input(|i| i.time);
    let frame = ctx.cumulative_pass_nr();
    let (who, since, last): (egui::Id, f64, u64) = ctx.data(|d| d.get_temp(key)).unwrap_or((egui::Id::NULL, 0.0, 0));
    // Another game, or the mouse was away for a while: count from now.
    let since = if who == resp.id && frame <= last + 2 { since } else { now };
    ctx.data_mut(|d| d.insert_temp(key, (resp.id, since, frame)));
    const WAIT: f64 = 0.45;
    let shown = now - since - WAIT;
    if shown < 0.0 {
        ctx.request_repaint_after(std::time::Duration::from_secs_f64(-shown));
        return;
    }
    const W: f32 = 268.0;
    let (at, screen) = (resp.rect, ctx.screen_rect());
    let x = if at.right() + W + 8.0 <= screen.right() { at.right() + 8.0 } else { at.left() - W - 8.0 };
    if x < screen.left() {
        return;
    }
    let hkey = key.with("h");
    let h: f32 = ctx.data(|d| d.get_temp(hkey)).unwrap_or(270.0);
    let y = at.top().min(screen.bottom() - h - 6.0).max(screen.top() + 4.0);
    let r = egui::Area::new(key.with("area")).order(egui::Order::Tooltip).interactable(false).fixed_pos(egui::pos2(x, y)).show(ctx, |ui| {
        let (dark, soft) = (egui::Color32::from_rgb(38, 54, 72), egui::Color32::from_rgb(72, 92, 112));
        egui::Frame::none().fill(egui::Color32::from_rgb(222, 230, 238)).rounding(3.0).inner_margin(egui::Margin::same(10.0)).shadow(ctx.style().visuals.popup_shadow).show(ui, |ui| {
            ui.set_width(W - 20.0);
            ui.spacing_mut().item_spacing.y = 4.0;
            let name = crate::richtext::fix(ui, &a.name);
            ui.add(egui::Label::new(egui::RichText::new(name).font(theme::semibold(14.5)).color(dark)).wrap());
            if let Some(d) = &a.release_date {
                let d = ru_date(d);
                ui.label(egui::RichText::new(if a.coming_soon { trf!("Выйдет: {d}", "Coming: {d}") } else { trf!("Дата выхода: {d}", "Released: {d}") }).size(11.0).color(soft));
            }
            if !a.screenshots.is_empty() {
                let n = a.screenshots.len().min(5);
                let moving = crate::imgload::animations() && n > 1;
                let i = if moving { (shown / 1.6) as usize % n } else { 0 };
                let (q, _) = ui.allocate_exact_size(egui::vec2(W - 20.0, (W - 20.0) * 9.0 / 16.0), egui::Sense::hover());
                ui.painter().rect_filled(q, 0.0, soft);
                let url = |i: usize| crate::imgload::sized(&store::screenshot_thumb(&a.screenshots[i]), 340);
                crate::newsfeed::cover_image(ui, q, &url(i));
                if moving {
                    // The next one is loaded before its turn.
                    let _ = ui.ctx().try_load_texture(&url((i + 1) % n), egui::TextureOptions::LINEAR, egui::SizeHint::default());
                    ctx.request_repaint_after(std::time::Duration::from_millis(400));
                }
            }
            if let Some(s) = &a.review_summary {
                ui.add(egui::Label::new(egui::RichText::new(trf!("Обзоры: {}", "Reviews: {}", review_text(s))).size(11.5).color(dark)).wrap());
            }
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(3.0, 3.0);
                for t in a.tags.iter().filter_map(|t| t.name.as_deref()).take(5) {
                    let g = ui.painter().layout_no_wrap(t.to_string(), egui::FontId::proportional(11.0), egui::Color32::WHITE);
                    let (r, _) = ui.allocate_exact_size(g.size() + egui::vec2(10.0, 4.0), egui::Sense::hover());
                    ui.painter().rect_filled(r, 2.0, egui::Color32::from_rgb(92, 116, 140));
                    ui.painter().galley(r.center() - g.size() / 2.0, g, egui::Color32::WHITE);
                }
            });
            let on = |k: &str| a.platforms.iter().any(|p| p.to_lowercase().contains(k));
            theme::os_signs(ui, [on("win"), on("mac"), on("linux")], soft);
        });
    });
    ctx.data_mut(|d| d.insert_temp(hkey, r.response.rect.height()));
}

/// A heading of a store shelf: capitals, "See all" on the right. True - "See all" clicked.
fn shelf_head(ui: &mut egui::Ui, title: &str, all: bool) -> bool {
    let mut hit = false;
    ui.add_space(18.0);
    ui.horizontal(|ui| {
        let job = theme::spaced(&title.to_uppercase(), theme::semibold(13.0), egui::Color32::WHITE, 0.6);
        ui.add(egui::Label::new(job).selectable(false));
        if all {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let g = ui.painter().layout_no_wrap(tr!("Показать все", "See all").to_string(), egui::FontId::proportional(12.0), egui::Color32::WHITE);
                let (r, resp) = ui.allocate_exact_size(g.size() + egui::vec2(16.0, 6.0), egui::Sense::click());
                let c = if resp.hovered() { egui::Color32::WHITE } else { theme::LINK };
                ui.painter().rect_stroke(r.shrink(0.5), 2.0, egui::Stroke::new(1.0_f32, c.gamma_multiply(0.55)));
                ui.painter().galley_with_override_text_color(r.center() - g.size() / 2.0, g, c);
                hit = resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked();
            });
        }
    });
    ui.add_space(5.0);
    hit
}

/// Steam's light blue laid thinly over the dark page: buttons, plates, chips.
pub(crate) fn blue(alpha: u8) -> egui::Color32 {
    let k = |c: u32| (c * alpha as u32 / 255) as u8;
    egui::Color32::from_rgba_premultiplied(k(103), k(193), k(245), alpha)
}

/// The name of a block with a line that fades to the right; a small button at its end.
pub(crate) fn heading(ui: &mut egui::Ui, title: &str, button: Option<&str>) -> bool {
    ui.add_space(20.0);
    let w = ui.available_width();
    let (r, _) = ui.allocate_exact_size(egui::vec2(w, 22.0), egui::Sense::hover());
    let p = ui.painter();
    let mut hit = false;
    let mut right = r.right();
    if let Some(b) = button {
        let g = p.layout_no_wrap(b.to_string(), egui::FontId::proportional(11.5), egui::Color32::WHITE);
        let q = egui::Rect::from_min_max(egui::pos2(r.right() - g.size().x - 16.0, r.top()), egui::pos2(r.right(), r.top() + 18.0));
        let resp = ui.interact(q, ui.id().with(("heading", title)), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        p.rect_filled(q, 2.0, blue(if resp.hovered() { 160 } else { 51 }));
        p.galley_with_override_text_color(q.center() - g.size() / 2.0, g, if resp.hovered() { egui::Color32::WHITE } else { theme::LINK });
        hit = resp.clicked();
        right = q.left() - 10.0;
    }
    let mut job = egui::text::LayoutJob::simple_singleline(title.to_string(), theme::semibold(14.0), egui::Color32::WHITE);
    job.wrap = egui::text::TextWrapping::truncate_at_width((right - r.left()).max(40.0));
    p.galley(r.min, p.layout_job(job), egui::Color32::WHITE);
    let line = egui::Rect::from_min_max(egui::pos2(r.left(), r.bottom() - 1.0), r.max);
    theme::gradient_rect(p, line, egui::Color32::from_rgb(47, 137, 188), egui::Color32::TRANSPARENT);
    ui.add_space(8.0);
    hit
}

/// Store tags of the "Categories" panel (Steam numbers).
const GENRES: [u32; 24] = [
    19, 21, 122, 9, 599, 597, 492, 701, 699, 1667, 1664, 1625, 1774, 1662, 1695, 1716, 3799, 4085, 1743, 1742, 3810, 4328, 1666, 1628,
];

/// Lists of the catalogue by the way of playing: (name, search filter).
fn ways() -> [(&'static str, &'static str); 14] {
    [
        (tr!("Для одного игрока", "Singleplayer"), "category2=2"),
        (tr!("Для нескольких игроков", "Multiplayer"), "category2=1"),
        (tr!("Кооператив", "Co-operative"), "category2=9"),
        (tr!("Кооператив по сети", "Online co-op"), "category2=38"),
        (tr!("Игрок против игрока", "Online competitive"), "category2=36"),
        (tr!("Массовые многопользовательские", "Massively multiplayer"), "category2=20"),
        (tr!("Общий экран и вечеринки", "Local multiplayer & party"), "category2=24"),
        (tr!("По локальной сети", "Local area network"), "category2=48"),
        (tr!("С геймпадом", "Controller-friendly"), "category2=28"),
        (tr!("Remote Play Together", "Remote Play Together"), "category2=44"),
        (tr!("Для VR", "VR titles"), "category1=998&vrsupport=402"),
        (tr!("Для Steam Deck", "Great on Deck"), "category1=998&deck_compatibility=3"),
        (tr!("Семейный доступ", "Family Sharing"), "category2=62"),
        (tr!("С достижениями", "With achievements"), "category2=22"),
    ]
}

/// Lists of the catalogue that are not games of one kind.
fn special() -> [(&'static str, &'static str); 10] {
    [
        (tr!("Бесплатные игры", "Free to play"), "maxprice=free&category1=998"),
        (tr!("Демоверсии", "Demos"), "category1=10"),
        (tr!("Ранний доступ", "Early Access"), "genre=Early%20Access"),
        (tr!("Дополнения (DLC)", "DLC"), "category1=21"),
        (tr!("Программы", "Software"), "category1=994"),
        (tr!("Саундтреки", "Soundtracks"), "category1=990"),
        (tr!("С карточками", "With trading cards"), "category2=29"),
        (tr!("С Мастерской", "With Workshop"), "category2=30"),
        (tr!("Для macOS", "macOS"), "os=mac"),
        (tr!("Для SteamOS и Linux", "SteamOS + Linux"), "os=linux"),
    ]
}

fn new_releases() -> Page {
    Page::List(tr!("Популярные новинки", "Popular new releases").into(), "filter=popularnew&sort_by=Released_DESC&os=win".into())
}

fn upcoming() -> Page {
    Page::List(tr!("Скоро выйдут", "Popular upcoming").into(), "filter=popularcomingsoon&os=win".into())
}

/// An item of the store bar with an arrow: its panel opens on hover or click.
fn band_item(ui: &mut egui::Ui, text: &str, on: bool) -> egui::Response {
    let g = ui.painter().layout_no_wrap(text.to_string(), theme::semibold(13.0), egui::Color32::WHITE);
    let (r, resp) = ui.allocate_exact_size(egui::vec2(g.size().x + 32.0, 40.0), egui::Sense::click());
    let hot = resp.hovered();
    if hot {
        ui.painter().rect_filled(r, 0.0, egui::Color32::from_white_alpha(14));
    }
    let c = if on || hot { egui::Color32::WHITE } else { theme::TEXT };
    ui.painter().galley_with_override_text_color(egui::pos2(r.left() + 10.0, r.center().y - g.size().y / 2.0), g, c);
    let a = egui::Rect::from_center_size(egui::pos2(r.right() - 13.0, r.center().y + 1.0), egui::vec2(8.0, 8.0));
    theme::icon_caret(ui.painter(), a, c);
    if on {
        ui.painter().rect_filled(egui::Rect::from_min_max(egui::pos2(r.left() + 8.0, r.bottom() - 3.0), r.right_bottom() - egui::vec2(8.0, 0.0)), 1.0, theme::ACCENT());
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Wishlist and Cart on the right of the bar: an icon, a word where there is room, a number.
fn band_button(ui: &mut egui::Ui, icon: theme::Icon, text: &str, n: usize, short: bool, bright: bool, on: bool) -> egui::Response {
    let label = match (short, n) {
        (true, 0) => String::new(),
        (true, n) => n.to_string(),
        (false, 0) => text.to_string(),
        (false, n) => format!("{text}  {n}"),
    };
    let g = ui.painter().layout_no_wrap(label, egui::FontId::proportional(12.5), egui::Color32::WHITE);
    let tw = if g.size().x > 0.0 { g.size().x + 6.0 } else { 0.0 };
    let (r, resp) = ui.allocate_exact_size(egui::vec2(tw + 32.0, 26.0), egui::Sense::click());
    let hot = resp.hovered();
    let fill = match (bright, hot) {
        (true, false) => theme::ACCENT(),
        (true, true) => theme::ACCENT_HOVER(),
        (false, _) => blue(if hot || on { 90 } else { 26 }),
    };
    ui.painter().rect_filled(r, 2.0, fill);
    icon(ui.painter(), egui::Rect::from_center_size(egui::pos2(r.left() + 16.0, r.center().y), egui::vec2(13.0, 13.0)), egui::Color32::WHITE);
    ui.painter().galley(egui::pos2(r.left() + 29.0, r.center().y - g.size().y / 2.0), g, egui::Color32::WHITE);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(text)
}

/// What was chosen on the bar.
/// The search results of the store.
pub(crate) fn search_page(q: &str) -> Page {
    Page::List(trf!("Поиск: {q}", "Search: {q}"), format!("term={}", crate::util::urlencode(q)))
}

enum Pick {
    Page(Page),
    Tab(Tab, Option<Chart>),
    Go(Go),
    Search(String),
}

impl LauncherApp {
    /// The bar of the store on every store page: Browse, Recommendations, Categories with their
    /// panels, the search with suggestions, Wishlist and Cart.
    pub(crate) fn store_band(&mut self, ui: &mut egui::Ui, net: &NetState) {
        self.cart_count_tick(net);
        let shared = net.store.clone();
        let st = shared.locked();
        let in_store = self.view == crate::View::Store || self.store_detached;
        let view = self.view;
        let owned: HashSet<u32> = net.owned.iter().map(|g| g.app_id).collect();
        let w = self.store_win.get_or_insert_with(StoreWin::new);
        let mut cmds: Vec<Cmd> = Vec::new();
        let mut pick: Option<Pick> = None;
        // Opened before the store itself: the wishlist is not loaded yet, "0" would be wrong.
        if st.wishlist.is_none() && net.account.is_some() && st.first_ask("band wishlist") {
            cmds.push(Cmd::Store(StoreCmd::Wishlist));
        }
        let wish_n = st.wishlist.as_ref().and_then(|r| r.as_ref().ok()).map_or(0, |l| l.len());
        let cart_n = net.cart.as_ref().and_then(|c| c.as_ref().ok()).map_or(0, |c| c.lines.len());
        let page = w.pages.last().cloned();
        let on_list = matches!(&page, Some(Page::List(_, q)) if q.starts_with("tags=")) || matches!(page, Some(Page::Tags));
        let among = |v: &[(&str, &str)]| matches!(&page, Some(Page::List(_, q)) if v.iter().any(|x| x.1 == q));
        let (on_ways, on_special) = (among(&ways()), among(&special()));
        let on_rec = in_store && page.is_none() && matches!(w.tab, Tab::Discovery | Tab::Curators) || matches!(page, Some(Page::Curator(_) | Page::Calendar));
        let on_browse = in_store && !on_list && !on_rec && page.is_none() && !matches!(w.tab, Tab::Wishlist | Tab::FriendWishlist);

        let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 40.0), egui::Sense::hover());
        let (top, low) = theme::store_navy();
        theme::vgradient_rect(ui.painter(), rect, theme::lerp_color(top, egui::Color32::WHITE, 0.05), low);
        let narrow = rect.width() < 980.0;
        let mut left = ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(egui::Layout::left_to_right(egui::Align::Center)));
        left.spacing_mut().item_spacing.x = 0.0;
        let ui = &mut left;
        ui.add_space(4.0);

        // ----- Browse -----
        let it = band_item(ui, tr!("Обзор", "Browse"), on_browse);
        hover_panel(ui, egui::Id::new("store_browse"), &it, true, |ui| {
            let tab = w.tab;
            let home = on_browse && tab == Tab::Home;
            // (text, open now, what it opens); the empty lines are separators.
            let rows = [
                Some((tr!("Главная магазина", "Store home"), home, Pick::Tab(Tab::Home, None))),
                Some((tr!("Скидки и акции", "Specials"), on_browse && matches!(tab, Tab::Deals | Tab::Events), Pick::Tab(Tab::Deals, None))),
                Some((tr!("Популярные новинки", "Popular new releases"), page == Some(new_releases()), Pick::Page(new_releases()))),
                Some((tr!("Скоро выйдут", "Popular upcoming"), page == Some(upcoming()), Pick::Page(upcoming()))),
                None,
                Some((tr!("Чарты", "Charts"), on_browse && tab == Tab::Charts, Pick::Tab(Tab::Charts, None))),
                Some((tr!("Распродажи издателей", "Publisher sales"), matches!(page, Some(Page::Sales | Page::Sale(_))), Pick::Page(Page::Sales))),
                None,
                Some((tr!("Магазин очков", "Points Shop"), view == crate::View::Points, Pick::Go(Go::Points))),
                Some((tr!("Новости", "News"), view == crate::View::News, Pick::Go(Go::News))),
            ];
            crate::nav::drop_fit(ui, rows.iter().flatten().map(|r| r.0));
            for r in rows {
                match r {
                    None => theme::menu_sep(ui),
                    Some((text, on, p)) => {
                        if drop_item(ui, text, on).clicked() {
                            pick = Some(p);
                        }
                    }
                }
            }
            pick.is_some()
        });

        // ----- Recommendations -----
        let it = band_item(ui, if narrow { tr!("Для вас", "For you") } else { tr!("Рекомендации", "Recommendations") }, on_rec);
        hover_panel(ui, egui::Id::new("store_recommend"), &it, true, |ui| {
            ui.set_width(430.0);
            if st.discovery.is_none() && !w.discovery_asked {
                w.discovery_asked = true;
                cmds.push(Cmd::Store(StoreCmd::Discovery { rebuild: false, skip: Vec::new() }));
            }
            if drop_item(ui, tr!("Подобрано для вас", "Picked for you"), false).clicked() {
                pick = Some(Pick::Tab(Tab::Discovery, None));
            }
            if drop_item(ui, tr!("Ваш календарь", "Personal calendar"), page == Some(Page::Calendar)).clicked() {
                pick = Some(Pick::Page(Page::Calendar));
            }
            if drop_item(ui, tr!("Кураторы Steam", "Steam Curators"), false).clicked() {
                pick = Some(Pick::Tab(Tab::Curators, None));
            }
            let ids: Vec<u32> = st.discovery.as_ref().and_then(|r| r.as_ref().ok()).map(|v| v.iter().take(4).copied().collect()).unwrap_or_default();
            if !ids.is_empty() {
                theme::menu_header(ui, tr!("Возможно, вам понравится", "You might like"));
                egui::Frame::none().inner_margin(egui::Margin::symmetric(10.0, 6.0)).show(ui, |ui| {
                    egui::Grid::new("band_rec").num_columns(2).spacing([8.0, 8.0]).show(ui, |ui| {
                        for (i, id) in ids.iter().enumerate() {
                            let m = Mine { owned: &owned, installed: &owned, wish: &HashSet::new(), minutes: &Default::default(), people: &Default::default() };
                            if card(ui, *id, st.apps.get(id), 200.0, &m).clicked() {
                                pick = Some(Pick::Page(Page::Game(*id)));
                            }
                            if i % 2 == 1 {
                                ui.end_row();
                            }
                        }
                    });
                });
            }
            pick.is_some()
        });

        // ----- Categories -----
        let it = band_item(ui, if narrow { tr!("Жанры", "Genres") } else { tr!("Категории", "Categories") }, on_list);
        hover_panel(ui, egui::Id::new("store_categories"), &it, true, |ui| {
            ui.set_width(576.0);
            if st.tags.is_empty() && st.first_ask("tags") {
                cmds.push(Cmd::Store(StoreCmd::Tags));
            }
            let name = |id: u32| st.tags.iter().find(|t| t.0 == id).map(|t| t.1.clone());
            let chosen = |q: &str| matches!(&page, Some(Page::List(_, x)) if x == q);
            egui::Frame::none().inner_margin(egui::Margin::symmetric(7.0, 2.0)).show(ui, |ui| {
                let mut grid = |ui: &mut egui::Ui, title: &str, items: Vec<(String, String)>| {
                    theme::menu_header(ui, title);
                    for line in items.chunks(4) {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 0.0;
                            for (text, q) in line {
                                let (r, resp) = ui.allocate_exact_size(egui::vec2(140.0, 25.0), egui::Sense::click());
                                let hot = resp.hovered();
                                if hot {
                                    ui.painter().rect_filled(r, 2.0, theme::MENU_HOVER);
                                }
                                let c = if hot { theme::MENU_HOVER_TEXT } else if chosen(q) { theme::ACCENT_HOVER() } else { theme::TEXT };
                                let mut job = egui::text::LayoutJob::simple_singleline(text.clone(), egui::FontId::proportional(12.5), c);
                                job.wrap = egui::text::TextWrapping::truncate_at_width(r.width() - 16.0);
                                let g = ui.painter().layout_job(job);
                                ui.painter().galley(egui::pos2(r.left() + 14.0, r.center().y - g.size().y / 2.0), g, c);
                                if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                    pick = Some(Pick::Page(Page::List(text.clone(), q.clone())));
                                }
                            }
                        });
                    }
                };
                if st.tags.is_empty() {
                    crate::spin::spinner(ui);
                } else {
                    grid(ui, tr!("Жанры", "Genres"), GENRES.iter().filter_map(|id| Some((name(*id)?, format!("tags={id}")))).collect());
                }
                ui.add_space(4.0);
            });
            theme::menu_sep(ui);
            if drop_item(ui, tr!("Все метки", "All tags"), page == Some(Page::Tags)).clicked() {
                pick = Some(Pick::Page(Page::Tags));
            }
            pick.is_some()
        });

        // ----- Ways to play, special sections: plain lists -----
        for (key, title, on, list) in [
            ("store_ways", if narrow { tr!("Режимы", "Play") } else { tr!("Способы игры", "Ways to Play") }, on_ways, &ways()[..]),
            ("store_special", if narrow { tr!("Разделы", "Special") } else { tr!("Особые разделы", "Special Sections") }, on_special, &special()[..]),
        ] {
            let it = band_item(ui, title, on);
            hover_panel(ui, egui::Id::new(key), &it, true, |ui| {
                crate::nav::drop_fit(ui, list.iter().map(|x| x.0));
                for (text, q) in list {
                    if drop_item(ui, text, matches!(&page, Some(Page::List(_, x)) if x == q)).clicked() {
                        pick = Some(Pick::Page(Page::List(text.to_string(), q.to_string())));
                    }
                }
                pick.is_some()
            });
        }

        // ----- Right side: Cart, Wishlist, a friend's wishlist; the search takes the rest -----
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            ui.add_space(8.0);
            if band_button(ui, theme::icon_cart, tr!("Корзина", "Cart"), cart_n, narrow, cart_n > 0, view == crate::View::Cart).clicked() {
                pick = Some(Pick::Go(Go::Cart));
            }
            if band_button(ui, theme::icon_star, tr!("Желаемое", "Wishlist"), wish_n, narrow, false, in_store && page.is_none() && w.tab == Tab::Wishlist).clicked() {
                pick = Some(Pick::Tab(Tab::Wishlist, None));
            }
            // Search: a dark field with a blue magnifier button, as on the Steam store.
            let (b, _) = ui.allocate_exact_size(egui::vec2(28.0, 26.0), egui::Sense::hover());
            let go = ui.interact(b, ui.id().with("store_search_go"), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            ui.painter().rect_filled(b, 2.0, if go.hovered() { theme::ACCENT_HOVER() } else { theme::ACCENT() });
            theme::icon_search(ui.painter(), b.shrink(6.5), egui::Color32::WHITE);
            ui.spacing_mut().item_spacing.x = 0.0;
            let width = (ui.available_width() - 14.0).clamp(60.0, 460.0);
            let field = egui::TextEdit::singleline(&mut w.query).hint_text(search_hint(ui)).desired_width(width - 16.0).margin(egui::Margin::symmetric(8.0, 4.0));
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
            if w.sug_open && q.chars().count() >= 2 && w.sug_sent != q {
                if now - w.sug_since >= 0.3 {
                    w.sug_sent = q.clone();
                    cmds.push(Cmd::Store(StoreCmd::Suggest(q.clone())));
                } else {
                    ui.ctx().request_repaint_after(std::time::Duration::from_millis(320));
                }
            }
            if w.sug_open && q.chars().count() >= 2 {
                if let Some((_, list)) = st.suggest.as_ref() {
                    let (picked, r) = suggestion_popup(ui.ctx(), edit.rect, list);
                    if let Some(id) = picked {
                        pick = Some(Pick::Page(Page::Game(id)));
                    }
                    // A press anywhere else closes the list.
                    let outside = ui.input(|i| i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|p| !r.contains(p) && !edit.rect.contains(p)));
                    if outside {
                        w.sug_open = false;
                    }
                }
            }
            if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                w.sug_open = false;
            }
            let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if (enter || go.clicked()) && !q.is_empty() {
                pick = Some(Pick::Search(q));
            }
        });
        drop(st);
        for c in cmds {
            let _ = self.tx.send(c);
        }
        let Some(p) = pick else { return };
        w.sug_open = false;
        let detached = self.store_detached;
        match p {
            Pick::Go(g) => {
                w.query.clear();
                self.go(g, net, false)
            }
            other => {
                self.open_store(None, detached);
                let Some(w) = self.store_win.as_mut() else { return };
                // The text of the last search does not stay in the field on another page.
                if !matches!(other, Pick::Search(_)) {
                    w.query.clear();
                }
                match other {
                    Pick::Page(p) => {
                        w.pages = vec![p];
                    }
                    Pick::Tab(t, chart) => {
                        w.set_tab(t);
                        if let Some(c) = chart {
                            w.chart = c;
                        }
                    }
                    Pick::Search(q) => {
                        w.pages = vec![search_page(&q)];
                    }
                    Pick::Go(_) => {}
                }
            }
        }
    }
}

// ---------- The storefront ----------

/// Reads a list of games of the storefront.
type Ids = Option<Result<Vec<u32>, String>>;

/// The storefront: a carousel, shelves of capsules, categories, the list with tabs.
/// `because`: own games played lately, for "Because you played...".
pub(crate) fn home(ui: &mut egui::Ui, w: &mut StoreWin, st: &store::StoreState, m: &Mine, because: &[(u32, String)], acts: &mut Acts) {
    // Request the lists once.
    if !w.deals_asked && st.deals.is_none() {
        w.deals_asked = true;
        acts.cmds.push(Cmd::Store(StoreCmd::Deals));
    }
    if !st.charts.contains_key(&Chart::Top) && st.first_ask(format!("chart {:?}", Chart::Top)) {
        acts.cmds.push(Cmd::Store(StoreCmd::Charts(Chart::Top)));
    }
    if !w.discovery_asked && st.discovery.is_none() {
        w.discovery_asked = true;
        acts.cmds.push(Cmd::Store(StoreCmd::Discovery { rebuild: false, skip: Vec::new() }));
    }
    if st.tags.is_empty() && st.first_ask("tags") {
        acts.cmds.push(Cmd::Store(StoreCmd::Tags));
    }
    for (id, _) in because {
        if !st.similar.contains_key(id) && st.first_ask(format!("similar {id}")) {
            acts.cmds.push(Cmd::Store(StoreCmd::Similar(*id)));
        }
    }
    let top: Ids = st.charts.get(&Chart::Top).map(|r| r.clone().map(|v| v.iter().map(|e| e.appid).collect()));
    let wish_sales: Vec<u32> = match &st.wishlist {
        Some(Ok(v)) => v.iter().copied().filter(|id| st.apps.get(id).is_some_and(|a| a.discount_pct > 0)).collect(),
        _ => Vec::new(),
    };
    egui::ScrollArea::vertical().id_salt("store_home").auto_shrink([false, false]).show(ui, |ui| {
        theme::centered(ui, 1100.0, |ui| {
            let featured: Vec<u32> = match (&st.discovery, &top) {
                (Some(Ok(v)), _) if !v.is_empty() => v.iter().take(8).copied().collect(),
                (_, Some(Ok(v))) => v.iter().take(8).copied().collect(),
                _ => Vec::new(),
            };
            shelf_head(ui, tr!("Рекомендуем вам", "Featured & Recommended"), false);
            if featured.is_empty() {
                crate::spin::spinner(ui);
            } else {
                carousel(ui, &featured, st, m, acts);
            }
            if shelf(ui, tr!("Особые предложения", "Special offers"), &st.deals, 2, true, st, m, acts) {
                acts.tab = Some((Tab::Deals, None));
            }
            under_price(ui, st, m, acts);
            // Paid games given away right now.
            let gifts: Vec<u32> = st.free_now.iter().map(|s| s.appid).filter(|id| !m.owned.contains(id)).collect();
            if !gifts.is_empty() {
                shelf(ui, tr!("Раздают бесплатно", "Free to keep now"), &Some(Ok(gifts)), 1, false, st, m, acts);
            }
            if !wish_sales.is_empty() && shelf(ui, tr!("Скидки на желаемое", "Your wishlist on sale"), &Some(Ok(wish_sales)), 1, true, st, m, acts) {
                acts.tab = Some((Tab::Wishlist, None));
            }
            categories(ui, st, acts);
            for (id, name) in because {
                if let Some(v) = st.similar.get(id).filter(|v| !v.is_empty()) {
                    let fresh: Vec<u32> = v.iter().copied().filter(|x| !m.owned.contains(x)).collect();
                    if !fresh.is_empty() {
                        shelf(ui, &trf!("Потому что вы играли в {name}", "Because you played {name}"), &Some(Ok(fresh)), 1, false, st, m, acts);
                    }
                }
            }
            tab_list(ui, &top, st, m, acts);
            ui.add_space(20.0);
        });
    });
}

/// "Under ...": cheap games that sell best; the price comes from the steps of Steam's own slider, so it is
/// round in every currency.
fn under_price(ui: &mut egui::Ui, st: &store::StoreState, m: &Mine, acts: &mut Acts) {
    // Asked for when the page is scrolled near it.
    if st.filters.is_none() {
        if ui.cursor().top() < ui.clip_rect().bottom() + 300.0 && st.first_ask("search filters") {
            acts.cmds.push(Cmd::Store(StoreCmd::Filters));
        }
        return;
    }
    let steps = st.filters.iter().flatten().flat_map(|f| &f.prices).filter(|p| p.0.parse::<f64>().is_ok_and(|v| v > 0.0));
    let Some((value, label)) = steps.take(3).last() else { return };
    let query = format!("maxprice={value}&filter=topsellers&category1=998&os=win");
    let page = Page::List(label.clone(), query.clone());
    if !st.browse.contains_key(&query) && st.first_ask(format!("browse {query}")) {
        acts.cmds.push(Cmd::Store(StoreCmd::Browse { query: query.clone(), start: 0 }));
    }
    let ids: Ids = st.browse.get(&query).filter(|b| !b.ids.is_empty()).map(|b| Ok(b.ids.iter().copied().filter(|x| !m.owned.contains(x)).collect()));
    if ids.is_some() && shelf(ui, label, &ids, 1, true, st, m, acts) {
        acts.page = Some(page);
    }
}

#[allow(clippy::too_many_arguments)]
/// A shelf of capsules, `rows` lines of them. True - "See all".
pub(crate) fn shelf(ui: &mut egui::Ui, title: &str, ids: &Ids, rows: usize, see_all: bool, st: &store::StoreState, m: &Mine, acts: &mut Acts) -> bool {
    const GAP: f32 = 10.0;
    let all = shelf_head(ui, title, see_all);
    let width = ui.available_width();
    let n = (((width + GAP) / (214.0 + GAP)).floor() as usize).max(2);
    match ids {
        None => {
            crate::spin::spinner(ui);
        }
        Some(Err(e)) => {
            ui.label(egui::RichText::new(trf!("Не удалось загрузить: {e}", "Could not load: {e}")).color(theme::WEAK));
        }
        Some(Ok(v)) => {
            cards(ui, &v[..v.len().min(n * rows)], 214.0, st, m, acts);
        }
    }
    all
}

/// Capsules of these games in rows, as many in a row as fit.
pub(crate) fn cards(ui: &mut egui::Ui, ids: &[u32], width: f32, st: &store::StoreState, m: &Mine, acts: &mut Acts) {
    const GAP: f32 = 10.0;
    let w = ui.available_width();
    let n = (((w + GAP) / (width + GAP)).floor() as usize).max(2);
    let cw = (w + GAP) / n as f32 - GAP;
    for line in ids.chunks(n) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = GAP;
            for id in line {
                if !st.apps.contains_key(id) {
                    acts.missing.push(*id);
                }
                if card(ui, *id, st.apps.get(id), cw, m).clicked() {
                    acts.page = Some(Page::Game(*id));
                }
            }
        });
        ui.add_space(GAP - ui.spacing().item_spacing.y);
    }
}

/// The header picture of a game.
pub(crate) fn picture(ui: &egui::Ui, r: egui::Rect, id: u32, a: Option<&StoreAppInfo>) {
    theme::game_pic(ui, r, &capsule(ui, id, a), a.map_or("", |a| a.name.as_str()));
}

/// The price plate of a game; `at` - the middle of its right edge.
pub(crate) fn price_at(ui: &egui::Ui, at: egui::Pos2, a: &StoreAppInfo) {
    let (off, old, now) = price_texts(a);
    if !now.is_empty() {
        theme::price_plate(ui.painter(), at + egui::vec2(0.0, if off > 0 { 15.0 } else { 12.0 }), off, &old, &now);
    }
}

/// The large rotating capsule with four screenshots on the right, arrows at the sides, dots below.
fn carousel(ui: &mut egui::Ui, ids: &[u32], st: &store::StoreState, m: &Mine, acts: &mut Acts) {
    let key = egui::Id::new("store_carousel");
    let now = ui.input(|i| i.time);
    let (mut at, mut since): (usize, f64) = ui.data(|d| d.get_temp(key)).unwrap_or((0, now));
    let n = ids.len();
    at = at.min(n - 1);
    for id in ids {
        if !st.apps.contains_key(id) {
            acts.missing.push(*id);
        }
    }
    let w = ui.available_width();
    let arrow = 30.0;
    let body_w = w - arrow * 2.0;
    let left = (body_w * 0.64).round();
    let h = (left * 353.0 / 616.0).round();
    let (rect, _) = ui.allocate_exact_size(egui::vec2(w, h), egui::Sense::hover());
    let body = egui::Rect::from_min_size(rect.min + egui::vec2(arrow, 0.0), egui::vec2(body_w, h));
    let resp = ui.interact(body, key.with("body"), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
    let over = ui.rect_contains_pointer(rect);
    // Turns by itself every 8 seconds; not while the mouse is over it and not in the light mode.
    if over || crate::lite::on() || crate::notify::in_tray() {
        since = now;
    } else if ui.is_rect_visible(rect) {
        if now - since >= 8.0 {
            at = (at + 1) % n;
            since = now;
        }
        ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64((8.0 - (now - since)).max(0.2)));
    }
    let id = ids[at];
    let a = st.apps.get(&id);
    ui.painter().rect_filled(body, 2.0, egui::Color32::from_rgb(15, 25, 34));
    let pic = egui::Rect::from_min_size(body.min, egui::vec2(left, h));
    let big = a.and_then(|a| a.assets.main_capsule.clone()).unwrap_or_else(|| capsule(ui, id, a));
    crate::newsfeed::cover_image(ui, pic, &big);
    flag(ui, pic.min + egui::vec2(0.0, 8.0), m.owned.contains(&id), m.wish.contains(&id));
    let side = egui::Rect::from_min_max(egui::pos2(pic.right() + 14.0, body.top() + 10.0), body.max - egui::vec2(12.0, 10.0));
    let mut c = ui.new_child(egui::UiBuilder::new().max_rect(side).layout(egui::Layout::top_down(egui::Align::Min)));
    c.set_clip_rect(side.expand(2.0).intersect(ui.clip_rect()));
    c.spacing_mut().item_spacing.y = 4.0;
    match a {
        None => {
            crate::spin::spinner(&mut c);
        }
        Some(a) => {
            let name = crate::richtext::fix(&c, &a.name);
            c.add(egui::Label::new(egui::RichText::new(name).font(theme::semibold(18.0)).color(egui::Color32::WHITE)).truncate().selectable(false));
            c.add_space(2.0);
            // Four small screenshots: the hovered one replaces the big picture.
            let gap = 6.0;
            let sw = (side.width() - gap) / 2.0;
            let sh = sw * 9.0 / 16.0;
            let rows = (((side.height() - 96.0) / (sh + gap)).floor() as usize).clamp(1, 2);
            let mut hover = None;
            for (i, s) in a.screenshots.iter().take(rows * 2).enumerate() {
                let r = egui::Rect::from_min_size(
                    egui::pos2(side.left() + (i % 2) as f32 * (sw + gap), c.cursor().top() + (i / 2) as f32 * (sh + gap)),
                    egui::vec2(sw, sh),
                );
                crate::newsfeed::cover_image(&c, r, &crate::imgload::sized(&store::screenshot_thumb(s), 340));
                if c.rect_contains_pointer(r) {
                    hover = Some(s.clone());
                } else {
                    c.painter().rect_filled(r, 2.0, egui::Color32::from_black_alpha(50));
                }
            }
            if let Some(s) = hover {
                crate::newsfeed::cover_image(ui, pic, &store::screenshot_thumb(&s));
            }
            let used = rows.min(a.screenshots.len().div_ceil(2)) as f32 * (sh + gap);
            c.add_space(used + 4.0);
            if let Some(r) = &a.review_summary {
                let (short, color) = review_short(r);
                c.label(egui::RichText::new(short).size(12.5).color(color));
            }
            c.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(3.0, 3.0);
                for t in a.tags.iter().filter_map(|t| t.name.as_deref()).take(3) {
                    theme::plate(ui, t);
                }
            });
            let (off, old, now) = price_texts(a);
            if !now.is_empty() && !m.owned.contains(&id) {
                theme::price_plate(ui.painter(), side.right_bottom(), off, &old, &now);
            }
        }
    }
    let mut step = 0i32;
    for (d, icon, x) in [(-1i32, theme::icon_back as theme::Icon, rect.left()), (1, theme::icon_forward as theme::Icon, rect.right() - arrow + 2.0)] {
        let r = egui::Rect::from_min_size(egui::pos2(x, rect.top()), egui::vec2(arrow - 2.0, h));
        let q = ui.interact(r, key.with(("arrow", d)), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        if q.hovered() {
            ui.painter().rect_filled(r, 2.0, egui::Color32::from_white_alpha(16));
        }
        icon(ui.painter(), egui::Rect::from_center_size(r.center(), egui::vec2(16.0, 16.0)), if q.hovered() { egui::Color32::WHITE } else { theme::WEAK });
        if q.clicked() {
            step = d;
        }
    }
    let (dots, _) = ui.allocate_exact_size(egui::vec2(w, 18.0), egui::Sense::hover());
    let x0 = dots.center().x - n as f32 * 22.0 / 2.0;
    for i in 0..n {
        let r = egui::Rect::from_min_size(egui::pos2(x0 + i as f32 * 22.0, dots.top()), egui::vec2(22.0, 18.0));
        let q = ui.interact(r, key.with(("dot", i)), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        let c = if i == at { theme::TEXT } else if q.hovered() { theme::WEAK } else { egui::Color32::from_white_alpha(40) };
        ui.painter().rect_filled(egui::Rect::from_center_size(r.center(), egui::vec2(15.0, 8.0)), 2.0, c);
        if q.clicked() {
            at = i;
            since = now;
        }
    }
    if step != 0 {
        at = (at as i32 + step).rem_euclid(n as i32) as usize;
        since = now;
    } else if resp.clicked() {
        acts.page = Some(Page::Game(id));
    }
    ui.data_mut(|d| d.insert_temp(key, (at, since)));
}

/// Colored tiles of the main genres.
fn categories(ui: &mut egui::Ui, st: &store::StoreState, acts: &mut Acts) {
    if st.tags.is_empty() {
        return;
    }
    if shelf_head(ui, tr!("По категориям", "Browse by category"), true) {
        acts.page = Some(Page::Tags);
    }
    let picks: [(u32, [u8; 3]); 12] = [
        (19, [150, 52, 48]),
        (122, [96, 62, 140]),
        (9, [44, 96, 120]),
        (1662, [70, 104, 52]),
        (1667, [66, 40, 52]),
        (599, [40, 92, 104]),
        (21, [140, 92, 40]),
        (597, [148, 72, 110]),
        (699, [52, 74, 140]),
        (701, [48, 110, 78]),
        (1664, [110, 100, 44]),
        (4085, [130, 60, 92]),
    ];
    let gap = 10.0;
    let width = ui.available_width();
    let n = (((width + gap) / (150.0 + gap)).floor() as usize).clamp(2, 6);
    let tw = (width + gap) / n as f32 - gap;
    let tiles: Vec<(u32, [u8; 3], String)> =
        picks.iter().filter_map(|(id, c)| Some((*id, *c, st.tags.iter().find(|t| t.0 == *id)?.1.clone()))).take(n * 2).collect();
    for line in tiles.chunks(n) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for (id, c, name) in line {
                let (r, resp) = ui.allocate_exact_size(egui::vec2(tw, 62.0), egui::Sense::click());
                let base = egui::Color32::from_rgb(c[0], c[1], c[2]);
                let hot = resp.hovered();
                theme::vgradient_rect(ui.painter(), r, if hot { theme::lerp_color(base, egui::Color32::WHITE, 0.18) } else { base }, theme::lerp_color(base, egui::Color32::BLACK, 0.55));
                let g = ui.painter().layout(name.to_uppercase(), theme::semibold(12.5), egui::Color32::WHITE, tw - 16.0);
                ui.painter().galley(r.center() - g.size() / 2.0, g, egui::Color32::WHITE);
                if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    acts.page = Some(Page::List(name.clone(), format!("tags={id}")));
                }
            }
        });
        ui.add_space(gap - ui.spacing().item_spacing.y);
    }
}

/// The list under the shelves with its tabs (new, top sellers, upcoming, specials); the game under
/// the mouse is shown on the right, as on the Steam storefront.
fn tab_list(ui: &mut egui::Ui, top: &Ids, st: &store::StoreState, m: &Mine, acts: &mut Acts) {
    ui.add_space(22.0);
    let key = egui::Id::new("store_tablist");
    let mut tab: u8 = ui.data(|d| d.get_temp(key)).unwrap_or(0);
    let names = [
        tr!("Популярные новинки", "New & Trending"),
        tr!("Лидеры продаж", "Top Sellers"),
        tr!("Скоро выйдут", "Popular Upcoming"),
        tr!("Скидки", "Specials"),
    ];
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 3.0;
        for (i, t) in names.iter().enumerate() {
            let on = tab == i as u8;
            let g = ui.painter().layout_no_wrap(t.to_string(), egui::FontId::proportional(13.0), egui::Color32::WHITE);
            let (r, resp) = ui.allocate_exact_size(g.size() + egui::vec2(22.0, 12.0), egui::Sense::click());
            let fill = if on { egui::Color32::from_rgb(47, 76, 107) } else { plate_bg(resp.hovered()) };
            ui.painter().rect_filled(r, egui::Rounding { nw: 3.0, ne: 3.0, sw: 0.0, se: 0.0 }, fill);
            ui.painter().galley_with_override_text_color(r.center() - g.size() / 2.0, g, if on { egui::Color32::WHITE } else { theme::LINK });
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                tab = i as u8;
            }
        }
    });
    ui.data_mut(|d| d.insert_temp(key, tab));
    let page = match tab {
        0 => Some(new_releases()),
        2 => Some(upcoming()),
        _ => None,
    };
    let ids: Ids = match &page {
        Some(Page::List(_, q)) => {
            if !st.browse.contains_key(q) && st.first_ask(format!("browse {q}")) {
                acts.cmds.push(Cmd::Store(StoreCmd::Browse { query: q.clone(), start: 0 }));
            }
            st.browse.get(q).filter(|b| !b.ids.is_empty() || b.error.is_some()).map(|b| match &b.error {
                Some(e) if b.ids.is_empty() => Err(e.clone()),
                _ => Ok(b.ids.clone()),
            })
        }
        _ if tab == 1 => top.clone(),
        _ => st.deals.clone(),
    };
    let ids = match ids {
        None => {
            ui.add_space(8.0);
            crate::spin::spinner(ui);
            return;
        }
        Some(Err(e)) => {
            ui.label(egui::RichText::new(trf!("Не удалось загрузить: {e}", "Could not load: {e}")).color(theme::WEAK));
            return;
        }
        Some(Ok(v)) => v,
    };
    let w = ui.available_width();
    let side_w = if w >= 720.0 { (w * 0.32).min(320.0) } else { 0.0 };
    let list_w = w - side_w;
    let sel_key = key.with("sel");
    let mut sel: u32 = ui.data(|d| d.get_temp(sel_key)).unwrap_or(0);
    let shown: Vec<u32> = ids.iter().take(10).copied().collect();
    if !shown.contains(&sel) {
        sel = shown.first().copied().unwrap_or(0);
    }
    let row_h = 62.0;
    let top_y = ui.cursor().top();
    for id in &shown {
        let a = st.apps.get(id);
        if a.is_none() {
            acts.missing.push(*id);
        }
        let (r, resp) = ui.allocate_exact_size(egui::vec2(list_w, row_h), egui::Sense::click());
        if ui.is_rect_visible(r) {
            if resp.hovered() {
                sel = *id;
            }
            row(ui, r.shrink2(egui::vec2(0.0, 1.5)), *id, a, m, resp.hovered(), side_w > 0.0 && sel == *id);
        }
        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            acts.page = Some(Page::Game(*id));
        }
    }
    let end_y = ui.cursor().top();
    if side_w > 0.0 {
        let r = egui::Rect::from_min_max(egui::pos2(ui.min_rect().left() + list_w, top_y + 1.5), egui::pos2(ui.min_rect().left() + w, end_y - 1.5));
        ui.painter().rect_filled(r, 0.0, egui::Color32::from_rgb(149, 188, 211));
        if let Some(a) = st.apps.get(&sel) {
            let dark = egui::Color32::from_rgb(38, 54, 72);
            let mut c = ui.new_child(egui::UiBuilder::new().max_rect(r.shrink(12.0)).layout(egui::Layout::top_down(egui::Align::Min)));
            c.set_clip_rect(r.intersect(ui.clip_rect()));
            let ui = &mut c;
            let name = crate::richtext::fix(ui, &a.name);
            ui.add(egui::Label::new(egui::RichText::new(name).font(theme::semibold(16.0)).color(dark)).wrap().selectable(false));
            if let Some(s) = &a.review_summary {
                ui.add(egui::Label::new(egui::RichText::new(review_text(s)).size(12.0).color(dark)).wrap().selectable(false));
            }
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(3.0, 3.0);
                for t in a.tags.iter().filter_map(|t| t.name.as_deref()).take(5) {
                    let g = ui.painter().layout_no_wrap(t.to_string(), egui::FontId::proportional(11.0), egui::Color32::WHITE);
                    let (r, _) = ui.allocate_exact_size(g.size() + egui::vec2(12.0, 5.0), egui::Sense::hover());
                    ui.painter().rect_filled(r, 2.0, egui::Color32::from_rgb(56, 84, 108));
                    ui.painter().galley(r.center() - g.size() / 2.0, g, egui::Color32::WHITE);
                }
            });
            ui.add_space(4.0);
            let sw = ui.available_width();
            for s in a.screenshots.iter().take(4) {
                let sh = sw * 9.0 / 16.0;
                if ui.cursor().top() + sh > r.bottom() - 8.0 {
                    break;
                }
                let (q, _) = ui.allocate_exact_size(egui::vec2(sw, sh), egui::Sense::hover());
                crate::newsfeed::cover_image(ui, q, &crate::imgload::sized(&store::screenshot_thumb(s), 340));
            }
        }
    }
    ui.data_mut(|d| d.insert_temp(sel_key, sel));
    ui.add_space(6.0);
    ui.with_layout(egui::Layout::top_down(egui::Align::Max), |ui| {
        if ui.button(tr!("Показать больше", "See more")).clicked() {
            match page {
                Some(p) => acts.page = Some(p),
                None if tab == 1 => acts.tab = Some((Tab::Charts, Some(Chart::Top))),
                None => acts.tab = Some((Tab::Deals, None)),
            }
        }
    });
}

/// A thin row of a list: picture, name, tags, price.
fn row(ui: &egui::Ui, r: egui::Rect, id: u32, a: Option<&StoreAppInfo>, m: &Mine, hot: bool, sel: bool) {
    let light = sel || hot;
    ui.painter().rect_filled(r, 0.0, if sel { egui::Color32::from_rgb(149, 188, 211) } else { plate_bg(hot) });
    let ih = r.height();
    let img = egui::Rect::from_min_size(r.min, egui::vec2(ih * 460.0 / 215.0, ih));
    theme::game_pic(ui, img, &capsule(ui, id, a), a.map_or("", |a| a.name.as_str()));
    let Some(a) = a else { return };
    flag(ui, img.min + egui::vec2(0.0, 4.0), m.owned.contains(&id), m.wish.contains(&id));
    let (off, old, now) = price_texts(a);
    let mut right = r.right() - 10.0;
    if !now.is_empty() && !m.owned.contains(&id) {
        let h = if off > 0 { 30.0 } else { 24.0 };
        right = theme::price_plate(ui.painter(), egui::pos2(right, r.center().y + h / 2.0), off, &old, &now).left() - 8.0;
    }
    let x = img.right() + 12.0;
    let (c1, c2) = if sel { (egui::Color32::from_rgb(16, 24, 34), egui::Color32::from_rgb(56, 84, 108)) } else { (if light { egui::Color32::WHITE } else { theme::TEXT }, theme::WEAK) };
    let line = |text: String, font: egui::FontId, c: egui::Color32, y: f32| {
        let mut job = egui::text::LayoutJob::simple_singleline(text, font, c);
        job.wrap = egui::text::TextWrapping::truncate_at_width((right - x).max(20.0));
        let g = ui.painter().layout_job(job);
        ui.painter().galley(egui::pos2(x, y - g.size().y / 2.0), g, c);
    };
    line(crate::richtext::fix(ui, &a.name), egui::FontId::proportional(14.0), c1, r.center().y - 9.0);
    let tags: Vec<&str> = a.tags.iter().filter_map(|t| t.name.as_deref()).take(4).collect();
    let sub = if a.coming_soon { a.release_date.as_deref().map(ru_date).unwrap_or_else(|| tags.join(", ")) } else { tags.join(", ") };
    line(sub, egui::FontId::proportional(11.5), c2, r.center().y + 11.0);
}

// ---------- The catalogue ----------

/// All popular tags of the store, with a filter by name.
pub(crate) fn tags_page(ui: &mut egui::Ui, w: &mut StoreWin, st: &store::StoreState, acts: &mut Acts) {
    if st.tags.is_empty() && st.first_ask("tags") {
        acts.cmds.push(Cmd::Store(StoreCmd::Tags));
    }
    egui::ScrollArea::vertical().id_salt("store_tags").auto_shrink([false, false]).show(ui, |ui| {
        theme::centered(ui, 1000.0, |ui| {
            theme::page_head(ui, None, tr!("Популярные метки", "Popular tags"), |ui| {
                theme::search_field(ui, &mut w.wish_query, tr!("Найти метку", "Find a tag"), 200.0);
            });
            if st.tags.is_empty() {
                crate::spin::spinner(ui);
                return;
            }
            let q = w.wish_query.trim().to_lowercase();
            let mut list: Vec<&(u32, String)> = st.tags.iter().filter(|t| q.is_empty() || t.1.to_lowercase().contains(&q)).collect();
            list.sort_by_key(|t| t.1.to_lowercase());
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
                for (id, name) in list {
                    if tag_chip(ui, name).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        acts.page = Some(Page::List(name.clone(), format!("tags={id}")));
                    }
                }
            });
            ui.add_space(16.0);
        });
    });
}

/// A large row of a store list (wishlist, charts, specials, search): the place, the picture, the
/// name, reviews, date, tags, the price and a button.
#[allow(clippy::too_many_arguments)]
pub(crate) fn big_row(ui: &mut egui::Ui, h: f32, id: u32, a: Option<&StoreAppInfo>, place: Option<usize>, badge: Option<&str>, own_list: bool, m: &Mine, acts: &mut Acts) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), h), egui::Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    if !ui.is_rect_visible(rect) {
        return resp;
    }
    let r = rect.shrink2(egui::vec2(0.0, 1.0));
    ui.painter().rect_filled(r, 2.0, plate_bg(resp.hovered()));
    let mut x = r.left() + 8.0;
    if let Some(n) = place {
        ui.painter().text(egui::pos2(x + 17.0, r.center().y), egui::Align2::CENTER_CENTER, n.to_string(), theme::semibold(if n > 99 { 13.0 } else { 17.0 }), theme::WEAK);
        x += 38.0;
    }
    let ph = r.height() - 14.0;
    let pw = (ph * 460.0 / 215.0).min(r.width() * 0.32);
    let img = egui::Rect::from_min_size(egui::pos2(x, r.center().y - pw * 215.0 / 460.0 / 2.0), egui::vec2(pw, pw * 215.0 / 460.0));
    theme::game_pic(ui, img, &capsule(ui, id, a), a.map_or("", |a| a.name.as_str()));
    let owned = m.owned.contains(&id);
    flag(ui, img.min + egui::vec2(0.0, 5.0), owned, !own_list && m.wish.contains(&id));
    let Some(a) = a else {
        let c = egui::Rect::from_center_size(egui::pos2(img.right() + 26.0, r.center().y), egui::vec2(18.0, 18.0));
        crate::spin::spinner(&mut ui.new_child(egui::UiBuilder::new().max_rect(c)));
        return resp;
    };
    // The right side: the button, the price over it.
    let (off, old, now) = price_texts(a);
    let label = if owned {
        if m.installed.contains(&id) { tr!("Играть", "Play") } else { tr!("Установить", "Install") }
    } else if a.coming_soon {
        ""
    } else if a.is_free {
        tr!("Установить", "Install")
    } else if a.price.is_some() {
        tr!("В корзину", "Add to Cart")
    } else {
        ""
    };
    let mut right = r.right() - 10.0;
    let (mut left_of_right, mut button_left) = (right, right);
    let mut price_y = r.center().y + 13.0;
    if !label.is_empty() && r.width() > 420.0 {
        let g = ui.painter().layout_no_wrap(label.to_string(), egui::FontId::proportional(12.5), egui::Color32::WHITE);
        let b = egui::Rect::from_min_size(egui::pos2(right - g.size().x - 22.0, r.bottom() - 36.0), egui::vec2(g.size().x + 22.0, 27.0));
        let br = ui.interact(b, ui.id().with(("row_btn", id)), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        let (c1, c2) = if br.hovered() { (egui::Color32::from_rgb(140, 210, 40), egui::Color32::from_rgb(110, 165, 34)) } else { (egui::Color32::from_rgb(117, 176, 34), egui::Color32::from_rgb(88, 138, 27)) };
        theme::vgradient_rect(ui.painter(), b, c1, c2);
        ui.painter().galley(b.center() - g.size() / 2.0, g, egui::Color32::WHITE);
        if br.clicked() {
            if !owned && !a.is_free {
                ask(UiReq::Cart(id));
            } else if m.installed.contains(&id) {
                acts.play = Some(id);
            } else {
                acts.install = Some((id, a.name.clone()));
            }
        }
        button_left = b.left();
        left_of_right = b.left() - if own_list { 60.0 } else { 0.0 };
        price_y = b.top() - 6.0;
        if h < 70.0 {
            // A low row: the price stands beside the button, not over it.
            right = left_of_right - 10.0;
            price_y = r.center().y + 13.0;
        }
    }
    if !now.is_empty() && !owned {
        let p = theme::price_plate(ui.painter(), egui::pos2(right, price_y), off, &old, &now);
        left_of_right = left_of_right.min(p.left());
    }
    // The text in the middle.
    let tx = img.right() + 14.0;
    let area = egui::Rect::from_min_max(egui::pos2(tx, r.top() + if h < 70.0 { 6.0 } else { 9.0 }), egui::pos2((left_of_right - 12.0).max(tx + 30.0), r.bottom() - 6.0));
    let mut c = ui.new_child(egui::UiBuilder::new().max_rect(area).layout(egui::Layout::top_down(egui::Align::Min)));
    c.set_clip_rect(area.intersect(ui.clip_rect()));
    c.spacing_mut().item_spacing.y = 3.0;
    let name = crate::richtext::fix(&c, &a.name);
    c.add(egui::Label::new(egui::RichText::new(name).font(theme::semibold(16.0)).color(egui::Color32::WHITE)).truncate().selectable(false));
    let mut job = egui::text::LayoutJob::default();
    let small = egui::FontId::proportional(12.0);
    if let Some(b) = badge {
        job.append(b, 0.0, egui::TextFormat::simple(small.clone(), theme::WARN));
    }
    if let Some(rv) = &a.review_summary {
        let (short, color) = review_short(rv);
        job.append(&short, if job.is_empty() { 0.0 } else { 12.0 }, egui::TextFormat::simple(small.clone(), color));
    }
    if let Some(d) = &a.release_date {
        job.append(&ru_date(d), if job.is_empty() { 0.0 } else { 12.0 }, egui::TextFormat::simple(small, theme::WEAK));
    }
    if !job.is_empty() {
        c.add(egui::Label::new(job).truncate().selectable(false));
    }
    // A low row has no place for them.
    let tags = if h < 70.0 { 0 } else { 5 };
    c.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 3.0;
        for t in a.tags.iter().filter(|t| t.name.is_some()).take(tags) {
            let name = t.name.as_deref().unwrap_or("");
            // A tag that does not fit is not drawn half.
            let need = ui.painter().layout_no_wrap(name.to_string(), egui::FontId::proportional(11.5), theme::TEXT2).size().x + 14.0;
            if need > ui.available_width() {
                break;
            }
            if tag_chip(ui, name).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                acts.page = Some(Page::List(name.to_string(), format!("tags={}", t.id)));
            }
        }
    });
    if own_list {
        // Left of the green button, under the price.
        let w = ui.painter().layout_no_wrap(tr!("Убрать", "Remove").to_string(), egui::FontId::proportional(12.5), theme::WEAK).size().x;
        let x = if label.is_empty() { r.right() - 10.0 } else { button_left - 12.0 };
        let q = egui::Rect::from_min_size(egui::pos2(x - w, r.bottom() - 30.0), egui::vec2(w + 2.0, 16.0));
        let mut c = ui.new_child(egui::UiBuilder::new().max_rect(q));
        if theme::text_link(&mut c, tr!("Убрать", "Remove")).clicked() {
            acts.cmds.push(Cmd::Store(StoreCmd::WishlistSet(id, false)));
        }
    }
    resp
}
