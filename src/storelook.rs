//! How the store looks: the navy bar with its drop-down panels, the storefront (carousel, shelves,
//! lists), the catalogue by tags, and the game page in two columns, as on store.steampowered.com.
//! The state and the lists live in storewin.rs (this is its child module).

use super::*;
use crate::theme::QuietImage;
use crate::nav::{drop_item, hover_panel, Go};

/// What the user asked for on a store page; carried out by LauncherApp after the page is drawn.
#[derive(Default)]
pub(super) struct Acts {
    pub cmds: Vec<Cmd>,
    pub page: Option<Page>,
    pub tab: Option<(Tab, Option<u8>)>,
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
pub(super) struct Mine<'a> {
    pub owned: &'a HashSet<u32>,
    pub installed: &'a HashSet<u32>,
    pub wish: &'a HashSet<u32>,
    /// appid -> minutes played.
    pub minutes: &'a std::collections::HashMap<u32, u32>,
    /// Friends: SteamID -> (name, avatar).
    pub people: &'a std::collections::HashMap<u64, (String, String)>,
}

/// The dark plate of store cards on the navy page.
pub(super) fn plate_bg(hover: bool) -> egui::Color32 {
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
pub(super) fn card(ui: &mut egui::Ui, id: u32, a: Option<&StoreAppInfo>, w: f32, m: &Mine) -> egui::Response {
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
    let c = if resp.hovered() { egui::Color32::WHITE } else { theme::TEXT2 };
    let mut job = egui::text::LayoutJob::simple_singleline(crate::richtext::fix(ui, &a.name), egui::FontId::proportional(12.5), c);
    job.wrap = egui::text::TextWrapping::truncate_at_width(w - 16.0);
    let g = ui.painter().layout_job(job);
    ui.painter().galley(egui::pos2(rect.left() + 8.0, img.bottom() + 13.5 - g.size().y / 2.0), g, c);
    resp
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

/// The title of a block on the game page: capitals over a line that fades to the right.
fn section(ui: &mut egui::Ui, title: &str) {
    ui.add_space(18.0);
    let job = theme::spaced(&title.to_uppercase(), theme::semibold(13.0), egui::Color32::WHITE, 0.6);
    ui.add(egui::Label::new(job).selectable(false));
    let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 2.0), egui::Sense::hover());
    theme::gradient_rect(ui.painter(), egui::Rect::from_min_size(r.min, egui::vec2(r.width(), 1.0)), egui::Color32::from_rgb(58, 150, 200), egui::Color32::TRANSPARENT);
    ui.add_space(6.0);
}

/// Store tags of the "Categories" panel (Steam numbers).
const GENRES: [u32; 24] = [
    19, 21, 122, 9, 599, 597, 492, 701, 699, 1667, 1664, 1625, 1774, 1662, 1695, 1716, 3799, 4085, 1743, 1742, 3810, 4328, 1666, 1628,
];

/// Catalogue lists that are not tags: (name, search filter).
fn special() -> [(&'static str, &'static str); 8] {
    [
        (tr!("Бесплатные", "Free to play"), "maxprice=free"),
        (tr!("Для нескольких игроков", "Multiplayer"), "category2=1"),
        (tr!("Кооператив", "Co-op"), "category2=9"),
        (tr!("Общий экран", "Shared screen"), "category2=24"),
        (tr!("С геймпадом", "Full controller support"), "category2=28"),
        (tr!("Для VR", "VR games"), "category1=998&vrsupport=402"),
        (tr!("С карточками", "With trading cards"), "category2=29"),
        (tr!("С Мастерской", "With Workshop"), "category2=30"),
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
fn band_button(ui: &mut egui::Ui, icon: theme::Icon, text: &str, n: usize, short: bool, blue: bool, on: bool) -> egui::Response {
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
    let fill = match (blue, hot) {
        (true, false) => theme::ACCENT(),
        (true, true) => theme::ACCENT_HOVER(),
        (false, _) => egui::Color32::from_white_alpha(if hot || on { 34 } else { 16 }),
    };
    ui.painter().rect_filled(r, 2.0, fill);
    icon(ui.painter(), egui::Rect::from_center_size(egui::pos2(r.left() + 16.0, r.center().y), egui::vec2(13.0, 13.0)), egui::Color32::WHITE);
    ui.painter().galley(egui::pos2(r.left() + 29.0, r.center().y - g.size().y / 2.0), g, egui::Color32::WHITE);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(text)
}

/// What was chosen on the bar.
enum Pick {
    Page(Page),
    Tab(Tab, Option<u8>),
    Go(Go),
    Search(String),
}

impl LauncherApp {
    /// The bar of the store on every store page: Browse, Recommendations, Categories with their
    /// panels, the search with suggestions, Wishlist and Cart.
    pub(crate) fn store_band(&mut self, ui: &mut egui::Ui, net: &NetState) {
        self.cart_count_tick(net);
        let shared = net.store.clone();
        let st = shared.lock().unwrap();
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
        let on_list = matches!(&page, Some(Page::List(_, q)) if q.starts_with("tags=") || q.starts_with("category")) || matches!(page, Some(Page::Tags));
        let on_rec = in_store && page.is_none() && matches!(w.tab, Tab::Discovery | Tab::Curators) || matches!(page, Some(Page::Curator(_)));
        let on_browse = in_store && !on_list && !on_rec && page.is_none() && !matches!(w.tab, Tab::Wishlist | Tab::FriendWishlist);

        let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 40.0), egui::Sense::hover());
        let (top, low) = theme::store_navy();
        theme::vgradient_rect(ui.painter(), rect, theme::lerp_color(top, egui::Color32::WHITE, 0.05), low);
        let narrow = rect.width() < 860.0;
        let mut left = ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(egui::Layout::left_to_right(egui::Align::Center)));
        left.spacing_mut().item_spacing.x = 0.0;
        let ui = &mut left;
        ui.add_space(4.0);

        // ----- Browse -----
        let it = band_item(ui, tr!("Обзор", "Browse"), on_browse);
        hover_panel(ui, egui::Id::new("store_browse"), &it, true, |ui| {
            let tab = w.tab;
            let home = on_browse && matches!(tab, Tab::Home | Tab::Search);
            let chart = |n: u8| on_browse && tab == Tab::Charts && w.chart == n;
            // (text, open now, what it opens); the empty lines are separators.
            let rows = [
                Some((tr!("Главная магазина", "Store home"), home, Pick::Tab(Tab::Home, None))),
                Some((tr!("Скидки и акции", "Specials"), on_browse && matches!(tab, Tab::Deals | Tab::Events), Pick::Tab(Tab::Deals, None))),
                Some((tr!("Популярные новинки", "Popular new releases"), page == Some(new_releases()), Pick::Page(new_releases()))),
                Some((tr!("Скоро выйдут", "Popular upcoming"), page == Some(upcoming()), Pick::Page(upcoming()))),
                None,
                Some((tr!("Лидеры продаж", "Top sellers"), chart(0), Pick::Tab(Tab::Charts, Some(0)))),
                Some((tr!("Больше всего игроков", "Most played"), chart(1), Pick::Tab(Tab::Charts, Some(1)))),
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
                grid(ui, tr!("Особые разделы", "Special sections"), special().iter().map(|(n, q)| (n.to_string(), q.to_string())).collect());
                ui.add_space(4.0);
            });
            theme::menu_sep(ui);
            if drop_item(ui, tr!("Все метки", "All tags"), page == Some(Page::Tags)).clicked() {
                pick = Some(Pick::Page(Page::Tags));
            }
            pick.is_some()
        });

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
                        w.set_tab(Tab::Search);
                        let _ = self.tx.send(Cmd::Store(StoreCmd::Search(q)));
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
pub(super) fn home(ui: &mut egui::Ui, w: &mut StoreWin, st: &store::StoreState, m: &Mine, because: &[(u32, String)], acts: &mut Acts) {
    // Request the lists once.
    if !w.deals_asked && st.deals.is_none() {
        w.deals_asked = true;
        acts.cmds.push(Cmd::Store(StoreCmd::Deals));
    }
    if w.charts_asked.insert(0) && !st.charts.contains_key(&0) {
        acts.cmds.push(Cmd::Store(StoreCmd::Charts(0)));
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
    let top: Ids = st.charts.get(&0).map(|r| r.clone().map(|v| v.iter().map(|e| e.0).collect()));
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

#[allow(clippy::too_many_arguments)]
/// A shelf of capsules, `rows` lines of them. True - "See all".
fn shelf(ui: &mut egui::Ui, title: &str, ids: &Ids, rows: usize, see_all: bool, st: &store::StoreState, m: &Mine, acts: &mut Acts) -> bool {
    const GAP: f32 = 10.0;
    let all = shelf_head(ui, title, see_all);
    let width = ui.available_width();
    let n = (((width + GAP) / (214.0 + GAP)).floor() as usize).max(2);
    let cw = (width + GAP) / n as f32 - GAP;
    match ids {
        None => {
            crate::spin::spinner(ui);
        }
        Some(Err(e)) => {
            ui.label(egui::RichText::new(trf!("Не удалось загрузить: {e}", "Could not load: {e}")).color(theme::WEAK));
        }
        Some(Ok(v)) => {
            for line in v[..v.len().min(n * rows)].chunks(n) {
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
    }
    all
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
                None if tab == 1 => acts.tab = Some((Tab::Charts, Some(0))),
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

/// A list of the store catalogue (a tag, a developer, "free"...): order, "on sale", capsules; the
/// next pages load while scrolling.
pub(super) fn list_page(ui: &mut egui::Ui, title: &str, query: &str, w: &mut StoreWin, st: &store::StoreState, m: &Mine, acts: &mut Acts) {
    let sorts = [
        ("", tr!("По популярности", "Relevance")),
        ("&sort_by=Released_DESC", tr!("Сначала новые", "Release date")),
        ("&sort_by=Reviews_DESC", tr!("По отзывам", "User reviews")),
        ("&sort_by=Price_ASC", tr!("Сначала дешевые", "Lowest price")),
        ("&sort_by=Price_DESC", tr!("Сначала дорогие", "Highest price")),
        ("&sort_by=Name_ASC", tr!("По названию", "Name")),
    ];
    let key = egui::Id::new(("browse_opts", query));
    let (mut sort, mut sale): (usize, bool) = ui.data(|d| d.get_temp(key)).unwrap_or((0, false));
    let q = format!("{query}{}{}", sorts[sort].0, if sale { "&specials=1" } else { "" });
    if !st.browse.contains_key(&q) && st.first_ask(format!("browse {q}")) {
        acts.cmds.push(Cmd::Store(StoreCmd::Browse { query: q.clone(), start: 0 }));
    }
    let b = st.browse.get(&q).cloned().unwrap_or(store::Browse { loading: true, ..Default::default() });
    let ids: Vec<u32> = b.ids.iter().copied().filter(|id| !w.hide_owned || !m.owned.contains(id)).collect();
    egui::ScrollArea::vertical().id_salt(("browse", &q)).auto_shrink([false, false]).show(ui, |ui| {
        theme::centered(ui, 1100.0, |ui| {
            theme::page_head(ui, None, title, |_| {});
            ui.horizontal_wrapped(|ui| {
                egui::ComboBox::from_id_salt("browse_sort").selected_text(sorts[sort].1).width(170.0).show_ui(ui, |ui| {
                    for (i, s) in sorts.iter().enumerate() {
                        ui.selectable_value(&mut sort, i, s.1);
                    }
                });
                ui.add_space(8.0);
                theme::switch(ui, true, &mut sale, tr!("Со скидкой", "On sale"));
                ui.add_space(8.0);
                theme::switch(ui, true, &mut w.hide_owned, tr!("Без купленных", "Hide owned"));
                if b.total > 0 {
                    ui.add_space(8.0);
                    ui.label(egui::RichText::new(trf!("Найдено: {}", "Found: {}", store::group_digits(b.total.into()))).size(12.5).color(theme::WEAK));
                }
            });
            ui.add_space(10.0);
            const GAP: f32 = 10.0;
            let width = ui.available_width();
            let n = (((width + GAP) / (214.0 + GAP)).floor() as usize).max(2);
            let cw = (width + GAP) / n as f32 - GAP;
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
            if b.loading {
                crate::spin::spinner(ui);
            } else if let Some(e) = &b.error {
                ui.label(egui::RichText::new(trf!("Не удалось загрузить: {e}", "Could not load: {e}")).color(theme::WARN));
                if ui.button(tr!("Повторить", "Try again")).clicked() {
                    acts.cmds.push(Cmd::Store(StoreCmd::Browse { query: q.clone(), start: b.ids.len() as u32 }));
                }
            } else if b.ids.is_empty() {
                theme::empty(ui, theme::icon_search, tr!("Ничего не найдено", "Nothing found"), tr!("Попробуйте другой раздел или уберите фильтры.", "Try another section or remove the filters."));
            } else if (b.ids.len() as u32) < b.total {
                // The end of the list is near the screen: the next 50 games.
                let (r, _) = ui.allocate_exact_size(egui::vec2(width, 30.0), egui::Sense::hover());
                if ui.is_rect_visible(r.expand(500.0)) && st.first_ask(format!("browse {q} {}", b.ids.len())) {
                    acts.cmds.push(Cmd::Store(StoreCmd::Browse { query: q.clone(), start: b.ids.len() as u32 }));
                }
            }
            ui.add_space(16.0);
        });
    });
    ui.data_mut(|d| d.insert_temp(key, (sort, sale)));
}

/// All popular tags of the store, with a filter by name.
pub(super) fn tags_page(ui: &mut egui::Ui, w: &mut StoreWin, st: &store::StoreState, acts: &mut Acts) {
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

// ---------- The game page ----------

/// A dark box of the right column.
fn side_box(ui: &mut egui::Ui, title: &str, add: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::none().fill(egui::Color32::from_black_alpha(80)).rounding(2.0).inner_margin(egui::Margin::symmetric(12.0, 10.0)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 5.0;
        if !title.is_empty() {
            ui.add(egui::Label::new(egui::RichText::new(title).size(12.5).color(theme::LINK)).selectable(false));
        }
        add(ui);
    });
    ui.add_space(8.0);
}

/// A line of the right column that leads somewhere: an icon, a text, a light plate.
fn side_link(ui: &mut egui::Ui, icon: theme::Icon, text: &str) -> bool {
    let (r, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 25.0), egui::Sense::click());
    let hot = resp.hovered();
    ui.painter().rect_filled(r, 2.0, if hot { theme::LINK } else { egui::Color32::from_rgba_unmultiplied(103, 193, 245, 26) });
    let c = if hot { egui::Color32::WHITE } else { theme::LINK };
    icon(ui.painter(), egui::Rect::from_center_size(egui::pos2(r.left() + 14.0, r.center().y), egui::vec2(12.0, 12.0)), c);
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_string(), egui::FontId::proportional(12.5), c);
    job.wrap = egui::text::TextWrapping::truncate_at_width(r.width() - 34.0);
    let g = ui.painter().layout_job(job);
    ui.painter().galley(egui::pos2(r.left() + 28.0, r.center().y - g.size().y / 2.0), g, c);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// The icon of a game feature by its Steam number.
fn feature_icon(id: u32) -> theme::Icon {
    match id {
        2 => theme::icon_person,
        1 | 9 | 20 | 24 | 27 | 36 | 37 | 38 | 39 | 44 | 47 | 48 | 49 => theme::icon_friends,
        22 => theme::icon_cup,
        23 => theme::icon_globe,
        28 | 18 | 55..=59 => theme::icon_play_circle,
        29 => theme::icon_picture,
        30 | 51 => theme::icon_box,
        41..=43 | 31 | 53 | 54 => theme::icon_monitor,
        62 => theme::icon_home,
        15 => theme::icon_chart,
        _ => theme::icon_check,
    }
}

/// The game page: media and the capsule, the purchase, then two columns, as on the Steam store.
#[allow(clippy::too_many_arguments)]
pub(super) fn game_page(ui: &mut egui::Ui, appid: u32, st: &store::StoreState, m: &Mine, acts: &mut Acts, pc: &mut PageCtx, back: bool) {
    let Some(a) = st.apps.get(&appid) else {
        crate::spin::spinner(ui);
        return;
    };
    let none = store::Extras::default();
    let ex = st.extras.get(&appid).unwrap_or(&none);
    let area = egui::ScrollArea::vertical().id_salt(("store_game", appid)).auto_shrink([false, false]);
    area.show(ui, |ui| {
        theme::centered(ui, 1060.0, |ui| {
            ui.add_space(8.0);
            // Breadcrumbs: All games > genre > the game.
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                if back && theme::text_link(ui, tr!("< Назад", "< Back")).clicked() {
                    acts.back = true;
                }
                if theme::text_link(ui, tr!("Все игры", "All Games")).clicked() {
                    acts.tab = Some((Tab::Home, None));
                }
                if let Some((id, name)) = a.tags.iter().find(|t| GENRES.contains(&t.id) && t.name.is_some()).or(a.tags.first()).and_then(|t| Some((t.id, t.name.clone()?))) {
                    ui.label(egui::RichText::new(">").size(12.0).color(theme::DIM));
                    if theme::text_link(ui, &name).clicked() {
                        acts.page = Some(Page::List(name.clone(), format!("tags={id}")));
                    }
                }
                ui.label(egui::RichText::new(">").size(12.0).color(theme::DIM));
                ui.label(egui::RichText::new(&a.name).size(12.5).color(theme::DIM));
            });
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button(tr!("Центр сообщества", "Community Hub")).clicked() {
                        ask(UiReq::Hub(appid, a.name.clone()));
                    }
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        ui.add(egui::Label::new(egui::RichText::new(crate::richtext::fix(ui, &a.name)).font(theme::semibold(24.0)).color(egui::Color32::WHITE)).truncate());
                    });
                });
            });
            ui.add_space(6.0);
            let w = ui.available_width();
            let two = w >= 720.0;
            let right_w = if two { (w * 0.34).clamp(250.0, 324.0) } else { w };
            let left_w = if two { w - right_w - 14.0 } else { w };
            columns(ui, two, left_w, right_w, |ui, right| {
                if right {
                    info(ui, right_w, a, ex, acts);
                } else {
                    media(ui, left_w, a, ex);
                }
            });
            ui.add_space(10.0);
            action_row(ui, a, st, m, acts);
            ui.add_space(12.0);
            columns(ui, two, left_w, right_w, |ui, right| {
                if right {
                    right_column(ui, a, ex, m, acts);
                } else {
                    left_column(ui, a, ex, st, m, acts, pc);
                }
            });
            ui.add_space(20.0);
        });
    });
}

/// Two columns side by side, or the right one under the left in a narrow window.
fn columns(ui: &mut egui::Ui, two: bool, left_w: f32, right_w: f32, mut add: impl FnMut(&mut egui::Ui, bool)) {
    if !two {
        add(ui, false);
        ui.add_space(10.0);
        add(ui, true);
        return;
    }
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.vertical(|ui| {
            ui.set_width(left_w);
            ui.spacing_mut().item_spacing.x = 8.0;
            add(ui, false);
        });
        ui.add_space(14.0);
        ui.vertical(|ui| {
            ui.set_width(right_w);
            ui.spacing_mut().item_spacing.x = 8.0;
            add(ui, true);
        });
    });
}

/// Trailers and screenshots: the big one, arrows on hover, a strip of small ones.
fn media(ui: &mut egui::Ui, w: f32, a: &StoreAppInfo, ex: &store::Extras) {
    let movies: Vec<&(String, String, String)> = ex.facts.movies.iter().take(6).collect();
    let n = movies.len() + a.screenshots.len();
    let size = egui::vec2(w, w * 9.0 / 16.0);
    if n == 0 {
        let (r, _) = ui.allocate_exact_size(size, egui::Sense::hover());
        theme::game_pic(ui, r, &capsule(ui, a.app_id, Some(a)), &a.name);
        return;
    }
    let key = egui::Id::new(("store_shot", a.app_id));
    let mut sel: usize = ui.data(|d| d.get_temp(key)).unwrap_or(0).min(n - 1);
    let small = |i: usize| match movies.get(i) {
        Some(mv) => mv.1.clone(),
        None => store::screenshot_thumb(&a.screenshots[i - movies.len()]),
    };
    let (r, resp) = ui.allocate_exact_size(size, egui::Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    crate::newsfeed::cover_image(ui, r, &small(sel));
    let movie = movies.get(sel).copied();
    if movie.is_some() {
        let c = egui::Rect::from_center_size(r.center(), egui::vec2(64.0, 64.0));
        ui.painter().circle_filled(c.center(), 32.0, egui::Color32::from_black_alpha(if resp.hovered() { 200 } else { 150 }));
        theme::icon_play(ui.painter(), c.shrink(20.0), egui::Color32::WHITE);
    }
    let mut step = 0i32;
    if n > 1 && ui.rect_contains_pointer(r) {
        for (d, icon, x) in [(-1i32, theme::icon_back as theme::Icon, r.left()), (1, theme::icon_forward as theme::Icon, r.right() - 34.0)] {
            let q = egui::Rect::from_min_size(egui::pos2(x, r.center().y - 34.0), egui::vec2(34.0, 68.0));
            let b = ui.interact(q, key.with(d), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            ui.painter().rect_filled(q, 0.0, egui::Color32::from_black_alpha(if b.hovered() { 200 } else { 120 }));
            icon(ui.painter(), egui::Rect::from_center_size(q.center(), egui::vec2(15.0, 15.0)), egui::Color32::WHITE);
            if b.clicked() {
                step = d;
            }
        }
    }
    if step != 0 {
        sel = (sel as i32 + step).rem_euclid(n as i32) as usize;
    } else if resp.clicked() {
        match movie {
            Some(mv) => crate::trailer::open(ui.ctx(), &mv.2, &a.name),
            None => {
                let list = a.screenshots.iter().map(|s| (s.split('?').next().unwrap_or(s).to_string(), String::new())).collect();
                crate::viewer::open(ui.ctx(), list, sel - movies.len());
            }
        }
    }
    ui.add_space(4.0);
    let mut strip = egui::ScrollArea::horizontal().id_salt(("shots", a.app_id));
    let fit = ((w + 4.0) / 120.0).round().max(2.0);
    let tw = (w - 4.0 * (fit - 1.0)) / fit;
    if step != 0 {
        strip = strip.horizontal_scroll_offset(((sel as f32 - 1.0) * (tw + 4.0)).max(0.0));
    }
    strip.show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            for i in 0..n {
                let (q, b) = ui.allocate_exact_size(egui::vec2(tw, tw * 9.0 / 16.0), egui::Sense::click());
                if ui.is_rect_visible(q) {
                    crate::newsfeed::cover_image(ui, q, &crate::imgload::sized(&small(i), 240));
                    if i < movies.len() {
                        ui.painter().circle_filled(q.center(), 11.0, egui::Color32::from_black_alpha(170));
                        theme::icon_play(ui.painter(), egui::Rect::from_center_size(q.center(), egui::vec2(9.0, 9.0)), egui::Color32::WHITE);
                    }
                    if i == sel {
                        ui.painter().rect_stroke(q.shrink(1.0), 0.0, egui::Stroke::new(2.0_f32, egui::Color32::WHITE));
                    }
                }
                if b.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    sel = i;
                }
            }
        });
        ui.add_space(8.0);
    });
    ui.data_mut(|d| d.insert_temp(key, sel));
}

/// The capsule with the short description, reviews, dates, makers and tags.
fn info(ui: &mut egui::Ui, w: f32, a: &StoreAppInfo, ex: &store::Extras, acts: &mut Acts) {
    let (r, _) = ui.allocate_exact_size(egui::vec2(w, w * 215.0 / 460.0), egui::Sense::hover());
    theme::game_pic(ui, r, &capsule(ui, a.app_id, Some(a)), &a.name);
    ui.add_space(6.0);
    let short = store::plain_text(&a.short_description);
    if !short.is_empty() {
        ui.add(egui::Label::new(egui::RichText::new(crate::richtext::fix(ui, &short)).size(12.5).color(theme::TEXT)).wrap());
        ui.add_space(6.0);
    }
    let label_c = egui::Color32::from_rgb(110, 134, 152);
    let key_w = 100.0;
    let fact = |ui: &mut egui::Ui, k: &str, add: &mut dyn FnMut(&mut egui::Ui)| {
        ui.horizontal_top(|ui| {
            let (r, _) = ui.allocate_exact_size(egui::vec2(key_w, 16.0), egui::Sense::hover());
            ui.painter().text(r.left_center(), egui::Align2::LEFT_CENTER, k, egui::FontId::proportional(11.5), label_c);
            ui.vertical(|ui| {
                ui.set_width((w - key_w - 8.0).max(60.0));
                add(ui);
            });
        });
    };
    let text = |ui: &mut egui::Ui, t: String, c: egui::Color32| {
        ui.add(egui::Label::new(egui::RichText::new(t).size(12.0).color(c)).wrap());
    };
    if let Some(r) = &a.review_summary {
        let (_, color) = review_short(r);
        fact(ui, tr!("Отзывы:", "Reviews:"), &mut |ui| text(ui, review_text(r), color));
    }
    if let Some(d) = &a.release_date {
        fact(ui, tr!("Дата выхода:", "Release date:"), &mut |ui| text(ui, ru_date(d), theme::TEXT2));
    }
    for (k, list, param) in [(tr!("Разработчик:", "Developer:"), &a.developers, "developer"), (tr!("Издатель:", "Publisher:"), &a.publishers, "publisher")] {
        if !list.is_empty() {
            fact(ui, k, &mut |ui| {
                ui.horizontal_wrapped(|ui| {
                    for name in list.iter().take(3) {
                        let r = ui.add(egui::Label::new(egui::RichText::new(name).size(12.0).color(theme::LINK)).sense(egui::Sense::click()).selectable(false));
                        if r.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tr!("Все игры этого автора", "All games by them")).clicked() {
                            acts.page = Some(Page::List(name.clone(), format!("{param}={}", crate::util::urlencode(name))));
                        }
                    }
                });
            });
        }
    }
    if let Some(p) = ex.players {
        fact(ui, tr!("Сейчас играют:", "Playing now:"), &mut |ui| text(ui, store::group_digits(p.max(0) as u64), theme::TEXT2));
    }
    let tags: Vec<(u32, String)> = a.tags.iter().filter_map(|t| Some((t.id, t.name.clone()?))).collect();
    if !tags.is_empty() {
        ui.add_space(6.0);
        ui.label(egui::RichText::new(tr!("Популярные метки:", "Popular user-defined tags:")).size(11.5).color(label_c));
        let key = egui::Id::new(("all_tags", a.app_id));
        let open: bool = ui.data(|d| d.get_temp(key)).unwrap_or(false);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(3.0, 3.0);
            for (id, t) in tags.iter().take(if open { usize::MAX } else { 6 }) {
                if tag_chip(ui, t).on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tr!("Игры с этой меткой", "Games with this tag")).clicked() {
                    acts.page = Some(Page::List(t.clone(), format!("tags={id}")));
                }
            }
            if tags.len() > 6 && tag_chip(ui, if open { "-" } else { "+" }).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                ui.data_mut(|d| d.insert_temp(key, !open));
            }
        });
    }
}

/// Wishlist, Ignore, "Write a review" - or, for an own game, the band with Play and the hours.
fn action_row(ui: &mut egui::Ui, a: &StoreAppInfo, st: &store::StoreState, m: &Mine, acts: &mut Acts) {
    let id = a.app_id;
    if m.owned.contains(&id) {
        let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 46.0), egui::Sense::hover());
        theme::gradient_rect(ui.painter(), r, egui::Color32::from_rgb(68, 98, 44), egui::Color32::from_rgb(33, 48, 40));
        let mut c = ui.new_child(egui::UiBuilder::new().max_rect(r.shrink2(egui::vec2(12.0, 0.0))).layout(egui::Layout::left_to_right(egui::Align::Center)));
        let ui = &mut c;
        ui.add(egui::Label::new(egui::RichText::new(tr!("В БИБЛИОТЕКЕ", "IN LIBRARY")).font(theme::semibold(12.0)).color(egui::Color32::from_rgb(164, 208, 7))).selectable(false));
        ui.add_space(8.0);
        if m.installed.contains(&id) {
            if theme::action_button(ui, tr!("Играть", "Play Now"), theme::PLAY, theme::PLAY_DARK, Some(theme::icon_play), true).clicked() {
                acts.play = Some(id);
            }
        } else if theme::action_button(ui, tr!("Установить", "Install"), egui::Color32::from_rgb(71, 191, 255), egui::Color32::from_rgb(26, 68, 194), Some(theme::icon_download), true).clicked() {
            acts.install = Some((id, a.name.clone()));
        }
        let min = m.minutes.get(&id).copied().unwrap_or(0);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.button(tr!("Страница в библиотеке", "Library page")).clicked() {
                ask(UiReq::Library(id));
            }
            if min > 0 {
                ui.add(egui::Label::new(egui::RichText::new(trf!("Вы играли {:.1} ч", "{:.1} hrs on record", min as f32 / 60.0)).size(12.5).color(theme::TEXT)).truncate());
            }
        });
        return;
    }
    if st.ignored.is_none() && st.first_ask("ignored") {
        acts.cmds.push(Cmd::Store(StoreCmd::IgnoredList));
    }
    ui.horizontal_wrapped(|ui| {
        let on = m.wish.contains(&id);
        let label = if on { tr!("В списке желаемого", "On Wishlist") } else { tr!("В список желаемого", "Add to your wishlist") };
        if state_button(ui, label, on).on_hover_text(if on { tr!("Нажмите, чтобы убрать", "Click to remove") } else { tr!("Придет уведомление, когда будет скидка", "You will be notified when it is on sale") }).clicked() {
            acts.cmds.push(Cmd::Store(StoreCmd::WishlistSet(id, !on)));
        }
        let hidden = st.ignored.as_ref().is_some_and(|s| s.contains(&id));
        let label = if hidden { tr!("Скрыта из рекомендаций", "Ignored") } else { tr!("Не интересует", "Ignore") };
        if state_button(ui, label, hidden).on_hover_text(tr!("Скрыть игру из рекомендаций магазина (или вернуть)", "Hide the game from store recommendations (or bring it back)")).clicked() {
            acts.cmds.push(Cmd::Store(StoreCmd::Ignore(id, !hidden)));
        }
    });
}

/// A gray-blue store button that stays "pressed" with a check mark while it is on.
fn state_button(ui: &mut egui::Ui, text: &str, on: bool) -> egui::Response {
    let g = ui.painter().layout_no_wrap(text.to_string(), egui::FontId::proportional(13.0), egui::Color32::WHITE);
    let extra = if on { 18.0 } else { 0.0 };
    let (r, resp) = ui.allocate_exact_size(egui::vec2(g.size().x + 24.0 + extra, 30.0), egui::Sense::click());
    let hot = resp.hovered();
    ui.painter().rect_filled(r, 2.0, if hot { theme::LINK } else { egui::Color32::from_rgba_unmultiplied(103, 193, 245, 50) });
    let c = if hot { egui::Color32::WHITE } else { theme::LINK };
    if on {
        theme::icon_check(ui.painter(), egui::Rect::from_center_size(egui::pos2(r.left() + 17.0, r.center().y), egui::vec2(11.0, 11.0)), c);
    }
    ui.painter().galley_with_override_text_color(egui::pos2(r.left() + 12.0 + extra, r.center().y - g.size().y / 2.0), g, c);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A purchase box: "Buy X", an optional line under it, the price plate and the green button.
fn buy_box(ui: &mut egui::Ui, title: &str, note: &str, off: i32, old: &str, now: &str, button: &str) -> (bool, bool) {
    let w = ui.available_width();
    let h = if note.is_empty() { 58.0 } else { 74.0 };
    let (r, _) = ui.allocate_exact_size(egui::vec2(w, h + 16.0), egui::Sense::hover());
    let bx = egui::Rect::from_min_size(r.min, egui::vec2(w, h));
    theme::gradient_rect(ui.painter(), bx, egui::Color32::from_rgb(62, 78, 96), egui::Color32::from_rgb(42, 56, 74));
    let p = ui.painter_at(bx.expand2(egui::vec2(0.0, 16.0)));
    let mut job = egui::text::LayoutJob::simple(crate::richtext::fix(ui, title), theme::semibold(17.0), egui::Color32::WHITE, w - 28.0);
    job.wrap.max_rows = 1;
    p.galley(bx.min + egui::vec2(14.0, 11.0), p.layout_job(job), egui::Color32::WHITE);
    let mut note_hit = false;
    if !note.is_empty() {
        let g = p.layout_no_wrap(note.to_string(), egui::FontId::proportional(12.0), theme::LINK);
        let nr = egui::Rect::from_min_size(bx.min + egui::vec2(14.0, 37.0), g.size());
        note_hit = ui.interact(nr, ui.id().with(("note", title)), egui::Sense::click()).clicked();
        p.galley(nr.min, g, theme::LINK);
    }
    // The dark strip at the lower right, half out of the box: price and button.
    let bg = p.layout_no_wrap(button.to_string(), egui::FontId::proportional(13.5), egui::Color32::WHITE);
    let bw = bg.size().x + 26.0;
    let right = bx.right() - 14.0;
    let bottom = bx.bottom() + 14.0;
    let br = egui::Rect::from_min_max(egui::pos2(right - bw - 2.0, bottom - 32.0), egui::pos2(right - 2.0, bottom - 2.0));
    let mut strip = br.expand(2.0);
    if !now.is_empty() {
        let pr = theme::price_plate(&p, egui::pos2(br.left() - 2.0, bottom - if off > 0 { 2.0 } else { 5.0 }), off, old, now);
        strip = strip.union(egui::Rect::from_min_max(egui::pos2(pr.left() - 2.0, strip.top()), pr.max));
        p.rect_filled(strip, 2.0, egui::Color32::BLACK);
        theme::price_plate(&p, egui::pos2(br.left() - 2.0, bottom - if off > 0 { 2.0 } else { 5.0 }), off, old, now);
    } else {
        p.rect_filled(strip, 2.0, egui::Color32::BLACK);
    }
    let resp = ui.interact(br, ui.id().with(("buy", title)), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
    let hot = resp.hovered();
    theme::vgradient_rect(&p, br, if hot { egui::Color32::from_rgb(140, 210, 40) } else { egui::Color32::from_rgb(117, 176, 34) }, if hot { egui::Color32::from_rgb(110, 165, 34) } else { egui::Color32::from_rgb(88, 138, 27) });
    p.galley(br.center() - bg.size() / 2.0, bg, egui::Color32::WHITE);
    (resp.clicked(), note_hit)
}

fn left_column(ui: &mut egui::Ui, a: &StoreAppInfo, ex: &store::Extras, st: &store::StoreState, m: &Mine, acts: &mut Acts, pc: &mut PageCtx) {
    let id = a.app_id;
    let owned = m.owned.contains(&id);
    // ----- Purchase -----
    let name = &a.name;
    if a.coming_soon {
        side_box(ui, "", |ui| {
            ui.label(egui::RichText::new(tr!("Игра еще не вышла", "This game is not yet available on Steam")).font(theme::semibold(16.0)).color(egui::Color32::WHITE));
            if let Some(d) = &a.release_date {
                ui.label(egui::RichText::new(trf!("Планируемая дата выхода: {}", "Planned release date: {}", ru_date(d))).color(theme::LINK));
            }
        });
    } else if !owned {
        if a.is_free {
            if buy_box(ui, &trf!("Играть в {name}", "Play {name}"), "", 0, "", tr!("Бесплатно", "Free to Play"), tr!("Установить", "Install Game")).0 {
                acts.cmds.push(Cmd::AddFree(id, name.clone(), true));
            }
        } else if a.discount_pct == 100 {
            let note = a.discount_end.map(|end| trf!("Раздача до {}: игра останется у вас навсегда", "Free until {}: the game stays yours forever", fmt_date(end))).unwrap_or_default();
            if buy_box(ui, &trf!("Забрать {name}", "Get {name}"), &note, 100, a.original_price.as_deref().unwrap_or(""), tr!("Бесплатно", "Free"), tr!("В библиотеку", "Add to Account")).0 {
                acts.cmds.push(Cmd::AddFree(id, name.clone(), false));
            }
        } else if let Some(p) = &a.price {
            let note = match (a.discount_pct > 0, a.discount_end) {
                (true, Some(end)) => trf!("Скидка до {}", "Special promotion! Offer ends {}", fmt_date(end)),
                _ => String::new(),
            };
            if buy_box(ui, &trf!("Купить {name}", "Buy {name}"), &note, a.discount_pct, a.original_price.as_deref().unwrap_or(""), p, tr!("В корзину", "Add to Cart")).0 {
                ask(UiReq::Cart(id));
            }
        } else if a.region_locked {
            side_box(ui, "", |ui| {
                ui.label(tr!("Игра недоступна для покупки в вашем регионе.", "This item is currently unavailable in your region."));
            });
        }
    }
    // Editions and bundles; the first option is the game itself.
    for o in a.purchase_options.iter().skip(1).filter(|o| !o.name.is_empty()).take(10) {
        let bundle = o.kind == "bundle";
        let title = if bundle { trf!("Купить набор «{}»", "Buy {} bundle", o.name) } else { trf!("Купить {}", "Buy {}", o.name) };
        let mut note = String::new();
        if bundle {
            note = trf!("Что входит: товаров - {}", "What is in it: {} items", o.included_games);
            if o.bundle_discount_pct > 0 {
                note.push_str(&trf!(" · скидка за набор {}%", " · bundle discount {}%", o.bundle_discount_pct));
            }
        }
        let Some(p) = &o.price else { continue };
        let (buy, what) = buy_box(ui, &title, &note, o.discount_pct, o.original_price.as_deref().unwrap_or(""), p, tr!("В корзину", "Add to Cart"));
        if buy {
            acts.cmds.push(Cmd::CartAdd { pkg: o.id, gift_to: None, bundle });
        }
        if what {
            acts.page = Some(Page::Offer(true, o.id));
        }
    }
    if !a.is_free && !a.coming_soon && a.price.is_some() {
        gift_block(ui, id, st, &mut acts.cmds, pc);
    }
    if !a.is_free {
        price_history_block(ui, id, st, &mut acts.cmds, pc);
    }
    // ----- DLC -----
    if !ex.facts.dlc.is_empty() {
        section(ui, &trf!("Контент для этой игры ({})", "Content for this game ({})", ex.facts.dlc.len()));
        let key = egui::Id::new(("dlc_all", id));
        let all: bool = ui.data(|d| d.get_temp(key)).unwrap_or(false);
        let known: Vec<&StoreAppInfo> = ex.facts.dlc.iter().filter_map(|x| st.apps.get(x)).collect();
        if known.is_empty() {
            crate::spin::spinner(ui);
        }
        for d in known.iter().take(if all { usize::MAX } else { 5 }) {
            let (r, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 28.0), egui::Sense::click());
            let q = r.shrink2(egui::vec2(0.0, 1.0));
            ui.painter().rect_filled(q, 1.0, plate_bg(resp.hovered()));
            let (off, old, now) = price_texts(d);
            let now = if m.owned.contains(&d.app_id) { tr!("В библиотеке", "In library").to_string() } else { now };
            let mut right = q.right() - 8.0;
            if off > 0 && !m.owned.contains(&d.app_id) {
                right = theme::price_plate(ui.painter(), q.right_bottom(), off, &old, &now).left() - 8.0;
            } else {
                let g = ui.painter().layout_no_wrap(now, egui::FontId::proportional(12.5), theme::TEXT2);
                right -= g.size().x;
                ui.painter().galley(egui::pos2(right, q.center().y - g.size().y / 2.0), g, theme::TEXT2);
            }
            let mut job = egui::text::LayoutJob::simple_singleline(crate::richtext::fix(ui, &d.name), egui::FontId::proportional(13.0), theme::TEXT);
            job.wrap = egui::text::TextWrapping::truncate_at_width((right - q.left() - 18.0).max(20.0));
            let g = ui.painter().layout_job(job);
            ui.painter().galley(egui::pos2(q.left() + 8.0, q.center().y - g.size().y / 2.0), g, theme::TEXT);
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                acts.page = Some(Page::Game(d.app_id));
            }
        }
        if known.len() > 5 && theme::text_link(ui, &if all { tr!("Свернуть", "Collapse").to_string() } else { trf!("Показать все ({})", "See all ({})", known.len()) }).clicked() {
            ui.data_mut(|d| d.insert_temp(key, !all));
        }
    }
    // ----- Events -----
    match &ex.feed {
        None => {}
        Some(v) if v.is_empty() => {}
        Some(v) => {
            section(ui, tr!("События и новости", "Recent events & announcements"));
            for n in v.iter().take(3) {
                if crate::newsfeed::news_card(ui, n, false, true) == crate::newsfeed::CardClick::Read {
                    ask(UiReq::News(n.clone()));
                }
                ui.add_space(4.0);
            }
        }
    }
    // ----- About -----
    let blocks = store::description_blocks(&a.full_description);
    if !blocks.is_empty() {
        section(ui, tr!("Об этой игре", "About this game"));
        let key = egui::Id::new(("about_all", id));
        let all: bool = ui.data(|d| d.get_temp(key)).unwrap_or(false);
        const FEW: usize = 14;
        crate::richtext::show_blocks(ui, if all { &blocks } else { &blocks[..blocks.len().min(FEW)] });
        if blocks.len() > FEW && ui.button(if all { tr!("Свернуть", "Read less") } else { tr!("Читать дальше", "Read more") }).clicked() {
            ui.data_mut(|d| d.insert_temp(key, !all));
        }
    }
    if !ex.facts.note.is_empty() {
        section(ui, tr!("Описание содержимого для взрослых", "Mature content description"));
        ui.add(egui::Label::new(egui::RichText::new(&ex.facts.note).color(theme::TEXT2)).wrap());
    }
    if let Some((min, rec)) = &ex.requirements {
        section(ui, tr!("Системные требования", "System requirements"));
        let half = (ui.available_width() - 20.0) / 2.0;
        let both = !min.is_empty() && !rec.is_empty() && half > 190.0;
        ui.horizontal_top(|ui| {
            for t in [min, rec].into_iter().filter(|t| !t.is_empty()) {
                ui.vertical(|ui| {
                    ui.set_width(if both { half } else { ui.available_width() });
                    requirements(ui, t);
                });
            }
        });
    }
    section(ui, tr!("Обзоры покупателей", "Customer reviews"));
    if owned {
        ui.horizontal(|ui| {
            if crate::exp::button(ui, tr!("Написать обзор", "Write a review")).on_hover_text(tr!("Свой обзор игры (или изменить уже написанный)", "Your review of the game (or edit the one already written)")).clicked() {
                ask(UiReq::Review(id, a.name.clone()));
            }
        });
        ui.add_space(4.0);
    }
    reviews_block(ui, id, a, st, &mut acts.cmds);
    curators_block(ui, id, st, &mut acts.cmds, &mut acts.page);
    if let Some(sim) = ex.similar.as_ref().filter(|s| !s.is_empty()) {
        section(ui, tr!("Похожие игры", "More like this"));
        const GAP: f32 = 8.0;
        let w = ui.available_width();
        let n = (((w + GAP) / (170.0 + GAP)).floor() as usize).max(2);
        let cw = (w + GAP) / n as f32 - GAP;
        for line in sim.chunks(n) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = GAP;
                for x in line {
                    if card(ui, *x, st.apps.get(x), cw, m).clicked() {
                        acts.page = Some(Page::Game(*x));
                    }
                }
            });
        }
    }
}

/// "Minimum: OS: Windows 10 • Processor: ..." line by line.
fn requirements(ui: &mut egui::Ui, text: &str) {
    ui.spacing_mut().item_spacing.y = 4.0;
    for (i, line) in text.split('•').map(str::trim).filter(|l| !l.is_empty()).enumerate() {
        let c = if i == 0 { theme::WEAK } else { theme::TEXT2 };
        let mut job = egui::text::LayoutJob::default();
        let (k, v) = match line.split_once(':') {
            Some((k, v)) if k.chars().count() < 40 => (format!("{k}:"), v.to_string()),
            _ => (String::new(), line.to_string()),
        };
        job.append(&k, 0.0, egui::TextFormat::simple(egui::FontId::proportional(12.5), theme::WEAK));
        job.append(&v, 0.0, egui::TextFormat::simple(egui::FontId::proportional(12.5), c));
        ui.add(egui::Label::new(job).wrap());
    }
}

fn right_column(ui: &mut egui::Ui, a: &StoreAppInfo, ex: &store::Extras, m: &Mine, acts: &mut Acts) {
    let id = a.app_id;
    let f = &ex.facts;
    // ----- Is it for you: friends, own hours -----
    if let Some(fr) = &ex.friends {
        let mut have: Vec<(u64, String)> = Vec::new();
        for (who, min) in &fr.ever {
            have.push((*who, trf!("{:.1} ч в игре", "{:.1} hrs on record", *min as f32 / 60.0)));
        }
        for who in &fr.owns {
            if !have.iter().any(|h| h.0 == *who) {
                have.push((*who, tr!("есть в библиотеке", "owns the game").into()));
            }
        }
        if !have.is_empty() || !fr.wants.is_empty() {
            side_box(ui, tr!("Друзья и эта игра", "Friends and this game"), |ui| {
                let faces = |ui: &mut egui::Ui, title: String, list: &[(u64, String)], acts: &mut Acts| {
                    if list.is_empty() {
                        return;
                    }
                    let _ = &acts;
                    ui.label(egui::RichText::new(title).size(12.0).color(theme::TEXT2));
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = egui::vec2(4.0, 4.0);
                        for (who, what) in list.iter().take(12) {
                            let (name, face) = m.people.get(who).cloned().unwrap_or_else(|| (crate::social::unknown_name(), String::new()));
                            let (r, resp) = ui.allocate_exact_size(egui::vec2(32.0, 32.0), egui::Sense::click());
                            ui.painter().rect_filled(r, 1.0, theme::BUTTON());
                            if !face.is_empty() {
                                egui::Image::new(face.as_str()).paint_quiet(ui, r);
                            }
                            ui.painter().rect_stroke(r, 1.0, egui::Stroke::new(1.0_f32, if resp.hovered() { theme::ONLINE } else { theme::OFFLINE }));
                            let tip = if what.is_empty() { name } else { format!("{name}: {what}") };
                            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tip).clicked() {
                                ask(UiReq::Person(*who));
                            }
                        }
                    });
                };
                faces(ui, trf!("Есть у друзей: {}", "Friends who have it: {}", have.len()), &have, acts);
                let wants: Vec<(u64, String)> = fr.wants.iter().map(|w| (*w, String::new())).collect();
                faces(ui, trf!("Хотят купить: {}", "Friends who want it: {}", wants.len()), &wants, acts);
            });
        }
    }
    if !f.features.is_empty() {
        side_box(ui, tr!("Возможности", "Features"), |ui| {
            let key = egui::Id::new(("features_all", id));
            let all: bool = ui.data(|d| d.get_temp(key)).unwrap_or(false);
            for (n, t) in f.features.iter().take(if all { usize::MAX } else { 9 }) {
                let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 22.0), egui::Sense::hover());
                let b = egui::Rect::from_min_size(r.min, egui::vec2(26.0, 22.0));
                ui.painter().rect_filled(b, 1.0, egui::Color32::from_rgba_unmultiplied(103, 193, 245, 26));
                ui.painter().rect_filled(egui::Rect::from_min_max(egui::pos2(b.right() + 1.0, r.top()), r.max), 1.0, egui::Color32::from_rgba_unmultiplied(103, 193, 245, 14));
                feature_icon(*n)(ui.painter(), egui::Rect::from_center_size(b.center(), egui::vec2(12.0, 12.0)), theme::LINK);
                let mut job = egui::text::LayoutJob::simple_singleline(t.clone(), egui::FontId::proportional(12.0), theme::LINK);
                job.wrap = egui::text::TextWrapping::truncate_at_width(r.width() - 38.0);
                let g = ui.painter().layout_job(job);
                ui.painter().galley(egui::pos2(b.right() + 8.0, r.center().y - g.size().y / 2.0), g, theme::LINK);
            }
            if f.features.len() > 9 && theme::text_link(ui, &if all { tr!("Свернуть", "Collapse").to_string() } else { trf!("Еще {}", "{} more", f.features.len() - 9) }).clicked() {
                ui.data_mut(|d| d.insert_temp(key, !all));
            }
        });
    }
    if !f.languages.is_empty() {
        side_box(ui, tr!("Языки", "Languages"), |ui| {
            let key = egui::Id::new(("langs_all", id));
            let all: bool = ui.data(|d| d.get_temp(key)).unwrap_or(false);
            let w = ui.available_width();
            let (r, _) = ui.allocate_exact_size(egui::vec2(w, 14.0), egui::Sense::hover());
            let small = egui::FontId::proportional(10.5);
            let (c1, c2) = (w - 112.0, w - 36.0);
            ui.painter().text(egui::pos2(r.left() + c1, r.center().y), egui::Align2::CENTER_CENTER, tr!("Интерфейс", "Interface"), small.clone(), theme::WEAK);
            ui.painter().text(egui::pos2(r.left() + c2, r.center().y), egui::Align2::CENTER_CENTER, tr!("Озвучка", "Full audio"), small, theme::WEAK);
            // Own language first, then as Steam lists them.
            let mut list: Vec<&(String, bool)> = f.languages.iter().collect();
            let mine = crate::lang::site_language_name();
            list.sort_by_key(|l| !l.0.to_lowercase().starts_with(mine));
            for (l, audio) in list.into_iter().take(if all { usize::MAX } else { 6 }) {
                let (r, _) = ui.allocate_exact_size(egui::vec2(w, 18.0), egui::Sense::hover());
                let mut job = egui::text::LayoutJob::simple_singleline(l.clone(), egui::FontId::proportional(12.0), theme::TEXT2);
                job.wrap = egui::text::TextWrapping::truncate_at_width(c1 - 34.0);
                let g = ui.painter().layout_job(job);
                ui.painter().galley(egui::pos2(r.left(), r.center().y - g.size().y / 2.0), g, theme::TEXT2);
                for (x, on) in [(c1, true), (c2, *audio)] {
                    if on {
                        theme::icon_check(ui.painter(), egui::Rect::from_center_size(egui::pos2(r.left() + x, r.center().y), egui::vec2(9.0, 9.0)), theme::LINK);
                    }
                }
            }
            if f.languages.len() > 6 && theme::text_link(ui, &if all { tr!("Свернуть", "Collapse").to_string() } else { trf!("Все языки: {}", "See all {} languages", f.languages.len()) }).clicked() {
                ui.data_mut(|d| d.insert_temp(key, !all));
            }
        });
    }
    if f.achievements > 0 {
        side_box(ui, &trf!("Достижений в Steam: {}", "Includes {} Steam Achievements", f.achievements), |ui| {
            let n = (((ui.available_width() + 4.0) / 56.0).floor() as usize).max(1);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                for (name, url) in f.ach_icons.iter().take(n) {
                    let (r, resp) = ui.allocate_exact_size(egui::vec2(50.0, 50.0), egui::Sense::hover());
                    egui::Image::new(url.as_str()).paint_quiet(ui, r);
                    resp.on_hover_text(name);
                }
            });
            if side_link(ui, theme::icon_cup, tr!("Все достижения", "View all achievements")) {
                ask(UiReq::Achievements(id, a.name.clone()));
            }
        });
    }
    side_box(ui, "", |ui| {
        let line = |ui: &mut egui::Ui, k: &str, v: String| {
            let mut job = egui::text::LayoutJob::default();
            job.append(&format!("{k} "), 0.0, egui::TextFormat::simple(egui::FontId::proportional(12.0), theme::WEAK));
            job.append(&v, 0.0, egui::TextFormat::simple(egui::FontId::proportional(12.0), theme::TEXT2));
            ui.add(egui::Label::new(job).wrap());
        };
        line(ui, tr!("Название:", "Title:"), a.name.clone());
        if !ex.genres.is_empty() {
            line(ui, tr!("Жанр:", "Genre:"), ex.genres.join(", "));
        }
        if let Some(fr) = a.franchises.first() {
            line(ui, tr!("Серия:", "Franchise:"), fr.clone());
        }
        if !f.controller.is_empty() {
            line(ui, tr!("Геймпад:", "Controller:"), if f.controller == "full" { tr!("полная поддержка", "full support").into() } else { tr!("частичная поддержка", "partial support").into() });
        }
        if f.age > 0 {
            line(ui, tr!("Возраст:", "Age:"), format!("{}+", f.age));
        }
        if let Some(s) = f.metacritic {
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(egui::vec2(30.0, 26.0), egui::Sense::hover());
                let c = if s >= 75 { egui::Color32::from_rgb(102, 204, 51) } else if s >= 50 { egui::Color32::from_rgb(220, 180, 50) } else { egui::Color32::from_rgb(210, 70, 60) };
                ui.painter().rect_filled(r, 2.0, c);
                ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, s.to_string(), theme::semibold(14.0), egui::Color32::WHITE);
                ui.label(egui::RichText::new("Metacritic").size(12.5).color(theme::TEXT2));
            });
        }
        ui.add_space(2.0);
        if side_link(ui, theme::icon_chat, tr!("Обсуждения и руководства", "Discussions and guides")) {
            ask(UiReq::Hub(id, a.name.clone()));
        }
        if f.features.iter().any(|x| x.0 == 30 || x.0 == 51) && side_link(ui, theme::icon_box, tr!("Мастерская", "Workshop")) {
            ask(UiReq::Workshop(id, a.name.clone()));
        }
        if let Some(fr) = a.franchises.first() {
            if side_link(ui, theme::icon_grid, tr!("Все игры серии", "View the franchise")) {
                acts.page = Some(Page::List(fr.clone(), format!("franchise={}", crate::util::urlencode(fr))));
            }
        }
        // The maker's own site is not Steam: it opens in the browser.
        if let Some(u) = &f.website {
            if side_link(ui, theme::icon_globe, &trf!("Сайт игры ({})", "Game website ({})", crate::chatfmt::host_of(u))) {
                crate::util::open_url(ui.ctx(), u.clone());
            }
        }
    });
}

/// A large row of a store list (wishlist, charts, specials, search): the place, the picture, the
/// name, reviews, date, tags, the price and a button.
#[allow(clippy::too_many_arguments)]
pub(super) fn big_row(ui: &mut egui::Ui, h: f32, id: u32, a: Option<&StoreAppInfo>, place: Option<usize>, badge: Option<&str>, own_list: bool, m: &Mine, acts: &mut Acts) -> egui::Response {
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
    let right = r.right() - 10.0;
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
    }
    if !now.is_empty() && !owned {
        let p = theme::price_plate(ui.painter(), egui::pos2(right, price_y), off, &old, &now);
        left_of_right = left_of_right.min(p.left());
    }
    // The text in the middle.
    let tx = img.right() + 14.0;
    let area = egui::Rect::from_min_max(egui::pos2(tx, r.top() + 9.0), egui::pos2((left_of_right - 12.0).max(tx + 30.0), r.bottom() - 6.0));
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
    c.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 3.0;
        for t in a.tags.iter().filter(|t| t.name.is_some()).take(5) {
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
        let x = if label.is_empty() { right } else { button_left - 12.0 };
        let q = egui::Rect::from_min_size(egui::pos2(x - w, r.bottom() - 30.0), egui::vec2(w + 2.0, 16.0));
        let mut c = ui.new_child(egui::UiBuilder::new().max_rect(q));
        if theme::text_link(&mut c, tr!("Убрать", "Remove")).clicked() {
            acts.cmds.push(Cmd::Store(StoreCmd::WishlistSet(id, false)));
        }
    }
    resp
}
