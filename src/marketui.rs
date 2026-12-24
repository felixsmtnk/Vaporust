//! Pages of the Community Market, as in Steam: the home page (games, shelves of popular items, the
//! watchlist, recent sales), the search with filters, the watchlist, the page of an item (prices,
//! tables of listings and orders, two charts, single listings).

use crate::util::Locked as _;
use crate::invent::{money, wallet_currency, InvState};
use crate::market::{self, About, BrowseCmd, Facet, Find, Hit, Loaded};
use crate::trade::{MarketCmd, Spread};
use crate::tradeui::{MarketItem, MarketUi, MARKET_REQ};
use crate::theme::{self, QuietImage};
use eframe::egui;
use egui::{Color32, FontId, RichText};
use std::sync::Arc;

pub(crate) fn req(c: BrowseCmd) {
    MARKET_REQ.locked().push(MarketCmd::Browse(c));
}

/// Items of Steam itself: cards, backgrounds, emoticons.
const STEAM: u32 = 753;

/// State of the market pages.
#[derive(Default)]
pub struct Ui {
    /// The search on the screen; None - the home page.
    pub find: Option<Find>,
    typed: String,
    min: String,
    max: String,
    /// Text of the filter inside a category with many tags.
    tag_text: std::collections::HashMap<String, String>,
    game_text: String,
    /// What was already asked this session.
    asked: std::collections::HashSet<String>,
    more_text: bool,
    units_page: u32,
    /// Period of the price chart in days (0 - everything).
    period: i64,
}

impl Ui {
    pub fn search(&mut self, f: Find) {
        self.typed = f.text.clone();
        self.min = if f.min > 0 { plain(f.min) } else { String::new() };
        self.max = if f.max > 0 { plain(f.max) } else { String::new() };
        self.find = Some(f);
    }

    /// The page of an item starts from its top.
    pub fn item_opened(&mut self) {
        self.more_text = false;
        self.units_page = 0;
        if self.period == 0 {
            self.period = 30;
        }
    }

    /// Forget what was asked: "Refresh".
    pub fn refresh(&mut self) {
        self.asked.clear();
    }

    /// The loaded value; asks for it once.
    fn get<T>(&mut self, key: &str, have: Option<&Loaded<T>>, cmd: impl FnOnce() -> BrowseCmd) -> Loaded<T> {
        if self.asked.insert(key.to_string()) {
            req(cmd());
        }
        have.cloned().flatten()
    }
}

fn plain(cents: i64) -> String {
    if cents % 100 == 0 { (cents / 100).to_string() } else { format!("{}.{:02}", cents / 100, cents % 100) }
}

fn rgb(hex: &str) -> Option<Color32> {
    let v = u32::from_str_radix(hex, 16).ok().filter(|_| hex.len() == 6)?;
    Some(Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8))
}

/// The color of an item's name. Dark ones (Steam puts them on a card of their own color) get lighter:
/// the text stands on our dark page.
fn name_color(hex: &str) -> Color32 {
    let Some(c) = rgb(hex) else { return Color32::WHITE };
    let light = (u32::from(c.r()) * 3 + u32::from(c.g()) * 6 + u32::from(c.b())) / 10;
    let k = (150.0 - light as f32).max(0.0) / 255.0;
    let up = |v: u8| (f32::from(v) + (255.0 - f32::from(v)) * k) as u8;
    Color32::from_rgb(up(c.r()), up(c.g()), up(c.b()))
}

fn item_of(h: &Hit) -> MarketItem {
    MarketItem { appid: h.appid, hash: h.hash_name.clone(), name: h.name.clone(), icon: h.icon.clone(), about: if h.app_name.is_empty() { h.kind.clone() } else { h.app_name.clone() } }
}

fn picture(ui: &egui::Ui, r: egui::Rect, icon: Option<&str>, px: u32) {
    theme::vgradient_rect(ui.painter(), r, Color32::from_rgb(52, 60, 72), Color32::from_rgb(29, 34, 41));
    if let Some(u) = icon {
        egui::Image::new(format!("{u}/{px}fx{px}f")).paint_quiet(ui, r.shrink(r.height() * 0.06));
    }
}

fn line(ui: &egui::Ui, text: &str, font: FontId, color: Color32, width: f32) -> Arc<egui::Galley> {
    let mut j = egui::text::LayoutJob::simple_singleline(crate::richtext::fix(ui, text), font, color);
    j.wrap = egui::text::TextWrapping::truncate_at_width(width.max(20.0));
    ui.painter().layout_job(j)
}

/// The head of the market: the title, the search, the wallet, the menu. True - search was pressed.
pub fn head(ui: &mut egui::Ui, u: &mut Ui, st: &InvState, tabs: impl FnOnce(&mut egui::Ui)) -> bool {
    let mut go = false;
    egui::Frame::none().inner_margin(egui::Margin::symmetric(12.0, 10.0)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        let back = ui.painter().add(egui::Shape::Noop);
        let r = ui
            .horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 1.0;
                    ui.label(RichText::new(tr!("Торговая площадка Steam", "Steam Community Market")).font(theme::semibold(18.0)).color(Color32::WHITE));
                    ui.label(RichText::new(tr!("Предметы продают и покупают за деньги кошелька Steam.", "Buy and sell items with community members for Steam Wallet funds.")).size(12.0).color(theme::TEXT2));
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let w = (ui.available_width() - 40.0).clamp(120.0, 260.0);
                    let e = theme::search_field(ui, &mut u.typed, tr!("Поиск предметов", "Search for items"), w);
                    go = e.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if let (Some(Ok(wl)), false) = (&st.wallet, crate::demo::on()) {
                        ui.add_space(6.0);
                        ui.label(RichText::new(trf!("Кошелек: {}", "Wallet: {}", money(wl.balance_cents, wl.currency))).size(12.5).color(theme::TEXT2));
                    }
                });
            })
            .response
            .rect
            .expand2(egui::vec2(12.0, 10.0));
        // Green, as the head of the market in Steam.
        let mut m = egui::Mesh::default();
        for (p, c) in [(r.left_top(), Color32::from_rgb(45, 78, 38)), (r.right_top(), Color32::from_rgb(28, 40, 34)), (r.right_bottom(), Color32::from_rgb(24, 30, 34)), (r.left_bottom(), Color32::from_rgb(33, 55, 32))] {
            m.colored_vertex(p, c);
        }
        m.add_triangle(0, 1, 2);
        m.add_triangle(0, 2, 3);
        ui.painter().set(back, egui::Shape::mesh(m));
    });
    ui.horizontal_wrapped(tabs);
    ui.add_space(6.0);
    go
}

/// The home page or a search.
pub fn market(ui: &mut egui::Ui, mk: &mut MarketUi, st: &InvState, go: bool) {
    if go {
        let f = mk.pages.find.clone().unwrap_or_default();
        let text = mk.pages.typed.trim().to_string();
        mk.pages.search(Find { text, page: 0, ..f });
    }
    // Prices come in the currency of the wallet: nothing is asked before it is known.
    if st.wallet.is_none() {
        crate::spin::spinner(ui);
        return;
    }
    let key = mk.pages.find.clone();
    egui::ScrollArea::vertical().id_salt(("market", &key)).auto_shrink([false, false]).show(ui, |ui| {
        theme::centered(ui, 1160.0, |ui| if key.is_some() { results(ui, mk, st) } else { home(ui, mk, st) });
    });
}

fn home(ui: &mut egui::Ui, mk: &mut MarketUi, st: &InvState) {
    let b = &st.trade.browse;
    let games = mk.pages.get("games", b.games.as_ref(), || BrowseCmd::Games);
    match &games {
        None => {
            crate::spin::spinner(ui);
        }
        Some(Err(e)) => {
            ui.label(RichText::new(trf!("Не удалось загрузить: {e}", "Could not load: {e}")).color(theme::WEAK));
        }
        Some(Ok(g)) => {
            ui.horizontal(|ui| {
                theme::caps_title(ui, tr!("Предметы одной игры", "Filter by game"), None);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if let Some(id) = game_menu(ui, &mut mk.pages, &g.0) {
                        mk.pages.search(Find { app: id, ..Default::default() });
                    }
                });
            });
            ui.add_space(4.0);
            let (gap, full) = (8.0, ui.available_width());
            let n = (((full + gap) / (112.0 + gap)) as usize).clamp(2, 10);
            let w = (full + gap) / n as f32 - gap;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for id in g.1.iter().take(n) {
                    let name = g.0.iter().find(|x| x.id == *id).map_or("", |x| x.name.as_str());
                    let (r, resp) = ui.allocate_exact_size(egui::vec2(w, w * 1.5), egui::Sense::click());
                    theme::game_pic(ui, r, &format!("https://shared.fastly.steamstatic.com/store_item_assets/steam/apps/{id}/library_600x900.jpg"), name);
                    if resp.hovered() {
                        ui.painter().rect_stroke(r, 2.0, egui::Stroke::new(2.0_f32, theme::ACCENT()));
                    }
                    if resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(name).clicked() {
                        mk.pages.search(Find { app: *id, ..Default::default() });
                    }
                }
            });
            ui.add_space(12.0);
        }
    }

    // "Sell an item", the inventory, the history and the own listings, as on the Steam page.
    ui.horizontal(|ui| {
        if theme::buy_button(ui, tr!("Продать предмет", "Sell an item")).clicked() {
            mk.go_tab = 1;
        }
        if ui.button(tr!("Мой инвентарь", "View My Inventory")).clicked() {
            mk.go_tab = 1;
        }
        if ui.button(tr!("История площадки", "View My Market History")).clicked() {
            mk.go_tab = 3;
        }
        if let Some(Ok(m)) = &st.listings {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let sum: i64 = m.lots.iter().map(|l| l.pay).sum();
                let text = if m.lots.is_empty() {
                    tr!("У вас нет лотов", "You have no active listings").to_string()
                } else {
                    trf!("Ваших лотов: {} на {}", "You have: {} active sell listings for {}", m.lots.len(), crate::invent::money(sum, m.lots[0].currency))
                };
                if theme::text_link(ui, &text).clicked() {
                    mk.go_tab = 2;
                }
            });
        }
    });
    ui.add_space(10.0);

    // How it works, in short.
    theme::block(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(tr!("Продать можно предметы из инвентаря, купить - за деньги кошелька. С каждой сделки Steam берет комиссию.", "Sell items from your inventory, buy with wallet funds. Steam takes a fee from every sale.")).size(12.5).color(theme::TEXT2));
            if theme::text_link(ui, tr!("Вопросы и ответы", "Market FAQ")).clicked() {
                crate::util::open_url(ui.ctx(), "https://steamcommunity.com/market/faq/");
            }
        });
    });
    ui.add_space(12.0);

    let watch = mk.pages.get("watch", b.watch.as_ref(), || BrowseCmd::Watch);
    if let Some(Ok(list)) = &watch {
        if !list.is_empty() {
            theme::caps_title(ui, tr!("Вы отслеживаете", "My watchlist"), None);
            ui.add_space(4.0);
            for x in list.iter().take(5) {
                watch_row(ui, mk, x);
            }
            ui.add_space(12.0);
        }
    }

    if let Some(Ok(g)) = &games {
        for id in g.1.iter().take(5) {
            let name = g.0.iter().find(|x| x.id == *id).map_or("", |x| x.name.as_str());
            shelf(ui, mk, st, name, Find { app: *id, ..Default::default() });
        }
    }
    let of = |classes: &[&str]| Find { app: STEAM, filters: classes.iter().map(|c| ("item_class".to_string(), c.to_string())).collect(), ..Default::default() };
    shelf(ui, mk, st, tr!("Для профиля: фоны и смайлики", "Profiles and emoticons"), of(&["item_class_3", "item_class_4"]));
    shelf(ui, mk, st, tr!("Коллекционные карточки и наборы", "Trading cards and booster packs"), of(&["item_class_2", "item_class_5"]));

    theme::caps_title(ui, tr!("Недавно продано", "Recently sold"), None);
    ui.add_space(4.0);
    match mk.pages.get("sales", b.sales.as_ref(), || BrowseCmd::Sales) {
        None => {
            crate::spin::spinner(ui);
        }
        Some(Err(e)) => {
            ui.label(RichText::new(trf!("Не удалось загрузить: {e}", "Could not load: {e}")).color(theme::WEAK));
        }
        Some(Ok(list)) => {
            let cols = if ui.available_width() > 720.0 { 2 } else { 1 };
            let w = (ui.available_width() + 8.0) / cols as f32 - 8.0;
            for l in list[..list.len().min(12)].chunks(cols) {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    for x in l {
                        let sub: &str = if x.hit.app_name.is_empty() { &x.hit.kind } else { &x.hit.app_name };
                        if row(ui, w, &x.hit, sub, &x.hit.price_text, &clock(x.time)) {
                            mk.open(item_of(&x.hit));
                        }
                    }
                });
            }
        }
    }
    ui.add_space(16.0);
}

fn clock(t: i64) -> String {
    use chrono::TimeZone;
    chrono::Local.timestamp_opt(t, 0).single().map(|d| d.format("%H:%M:%S").to_string()).unwrap_or_default()
}

/// "All games...": a list with a search.
fn game_menu(ui: &mut egui::Ui, u: &mut Ui, games: &[market::Game]) -> Option<u32> {
    let mut chosen = None;
    let r = theme::text_link(ui, tr!("Все игры...", "View all games..."));
    let id = ui.id().with("market_games");
    if r.clicked() {
        u.game_text.clear();
        ui.memory_mut(|m| m.toggle_popup(id));
    }
    egui::popup::popup_below_widget(ui, id, &r, egui::PopupCloseBehavior::CloseOnClickOutside, |ui| {
        ui.set_width(270.0);
        theme::search_field(ui, &mut u.game_text, tr!("Название игры", "Game name"), 262.0).request_focus();
        ui.add_space(4.0);
        let q = u.game_text.trim().to_lowercase();
        let list: Vec<&market::Game> = games.iter().filter(|g| q.is_empty() || g.name.to_lowercase().contains(&q)).collect();
        egui::ScrollArea::vertical().max_height(320.0).show_rows(ui, 26.0, list.len(), |ui, rows| {
            for g in &list[rows] {
                let (r, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 26.0), egui::Sense::click());
                if resp.hovered() {
                    ui.painter().rect_filled(r, 2.0, theme::BUTTON());
                }
                let pic = egui::Rect::from_min_size(r.min + egui::vec2(4.0, 4.0), egui::vec2(18.0, 18.0));
                if !g.icon.is_empty() {
                    egui::Image::new(&g.icon).paint_quiet(ui, pic);
                }
                let t = line(ui, &g.name, FontId::proportional(13.0), theme::TEXT, r.width() - 34.0);
                ui.painter().galley(egui::pos2(pic.right() + 8.0, r.center().y - t.size().y / 2.0), t, theme::TEXT);
                if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    chosen = Some(g.id);
                }
            }
        });
        if chosen.is_some() {
            ui.memory_mut(|m| m.close_popup());
        }
    });
    chosen
}

/// Popular items of a game: one line of cards.
fn shelf(ui: &mut egui::Ui, mk: &mut MarketUi, st: &InvState, title: &str, f: Find) {
    // Not before the shelf is about to be seen: every one is a request.
    let near = ui.is_rect_visible(egui::Rect::from_min_size(ui.cursor().min, egui::vec2(10.0, 260.0)));
    let have = st.trade.browse.finds.get(&f);
    let r = if near || have.is_some() { mk.pages.get(&format!("{f:?}"), have, || BrowseCmd::Find(f.clone())) } else { None };
    if matches!(&r, Some(Ok(l)) if l.0.is_empty()) {
        return;
    }
    ui.horizontal(|ui| {
        theme::caps_title(ui, title, None);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if theme::text_link(ui, tr!("Показать все", "View all")).clicked() {
                mk.pages.search(f.clone());
            }
        });
    });
    ui.add_space(4.0);
    let (gap, full) = (10.0, ui.available_width());
    let n = (((full + gap) / (190.0 + gap)) as usize).clamp(2, 6);
    let w = (full + gap) / n as f32 - gap;
    match r {
        Some(Ok(l)) => {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for h in l.0.iter().take(n) {
                    if card(ui, w, h) {
                        mk.open(item_of(h));
                    }
                }
            });
        }
        Some(Err(e)) => {
            ui.label(RichText::new(e).size(12.5).color(theme::WEAK));
        }
        None => {
            let (r, _) = ui.allocate_exact_size(egui::vec2(full, CARD_H), egui::Sense::hover());
            ui.painter().rect_filled(r, 2.0, theme::CARD());
        }
    }
    ui.add_space(14.0);
}

const CARD_H: f32 = 208.0;

/// A card of an item: the kind, the name in its color, the picture, how many and from what price.
fn card(ui: &mut egui::Ui, w: f32, h: &Hit) -> bool {
    let (r, resp) = ui.allocate_exact_size(egui::vec2(w, CARD_H), egui::Sense::click());
    if !ui.is_rect_visible(r) {
        return false;
    }
    let p = ui.painter();
    p.rect_filled(r, 2.0, if resp.hovered() { theme::BUTTON() } else { theme::CARD() });
    if let Some(c) = rgb(&h.color) {
        p.rect_filled(egui::Rect::from_min_size(r.min, egui::vec2(w, 2.0)), 0.0, c);
    }
    let x = r.left() + 10.0;
    p.galley(egui::pos2(x, r.top() + 9.0), line(ui, &h.kind, FontId::proportional(11.0), theme::WEAK, w - 20.0), theme::WEAK);
    let c = name_color(&h.color);
    p.galley(egui::pos2(x, r.top() + 24.0), line(ui, &h.name, theme::semibold(13.5), c, w - 20.0), c);
    if let Some(u) = &h.icon {
        egui::Image::new(format!("{u}/192fx192f")).paint_quiet(ui, egui::Rect::from_center_size(egui::pos2(r.center().x, r.top() + 100.0), egui::vec2(104.0, 104.0)));
    }
    let y = r.bottom() - 22.0;
    let price = line(ui, &h.price_text, theme::semibold(13.0), Color32::WHITE, w * 0.55);
    let b = egui::Rect::from_min_max(egui::pos2(r.right() - price.size().x - 26.0, y - 12.0), egui::pos2(r.right() - 10.0, y + 12.0));
    p.rect_filled(b, 2.0, if resp.hovered() { theme::ACCENT() } else { theme::SELECTED() });
    p.galley(b.center() - price.size() / 2.0, price, Color32::WHITE);
    p.galley(egui::pos2(x, y - 7.0), line(ui, &trf!("{} шт.", "{} for sale", crate::store::group_digits(h.listings)), FontId::proportional(11.5), theme::WEAK, b.left() - x - 6.0), theme::WEAK);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(&h.name).clicked()
}

/// A line: the picture, the name, a caption; a price and a caption on the right.
fn row(ui: &mut egui::Ui, w: f32, h: &Hit, sub: &str, price: &str, right: &str) -> bool {
    let (r, resp) = ui.allocate_exact_size(egui::vec2(w, 50.0), egui::Sense::click());
    if !ui.is_rect_visible(r) {
        return false;
    }
    let p = ui.painter();
    p.rect_filled(r, 2.0, if resp.hovered() { theme::BUTTON() } else { theme::CARD() });
    let pic = egui::Rect::from_min_size(r.min + egui::vec2(4.0, 4.0), egui::vec2(42.0, 42.0));
    picture(ui, pic, h.icon.as_deref(), 96);
    if let Some(c) = rgb(&h.color) {
        p.rect_filled(egui::Rect::from_min_size(pic.left_top(), egui::vec2(2.0, 42.0)), 0.0, c);
    }
    let end = r.right() - 10.0;
    let a = p.text(egui::pos2(end, r.top() + 17.0), egui::Align2::RIGHT_CENTER, price, theme::semibold(13.5), Color32::WHITE);
    let b = p.text(egui::pos2(end, r.top() + 34.0), egui::Align2::RIGHT_CENTER, right, FontId::proportional(11.0), theme::WEAK);
    let x = pic.right() + 10.0;
    let room = a.left().min(b.left()) - x - 10.0;
    let c = name_color(&h.color);
    p.galley(egui::pos2(x, r.top() + 8.0), line(ui, &h.name, theme::semibold(13.5), c, room), c);
    p.galley(egui::pos2(x, r.top() + 27.0), line(ui, sub, FontId::proportional(11.5), theme::WEAK, room), theme::WEAK);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

fn results(ui: &mut egui::Ui, mk: &mut MarketUi, st: &InvState) {
    let Some(mut f) = mk.pages.find.clone() else { return };
    let was = f.clone();
    let full = ui.available_width();
    let side = 210.0;
    if full > 640.0 {
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 16.0;
            ui.vertical(|ui| {
                ui.set_width(side);
                ui.spacing_mut().item_spacing.x = 8.0;
                filters(ui, mk, st, &mut f);
            });
            ui.vertical(|ui| {
                ui.set_width(full - side - 16.0);
                ui.spacing_mut().item_spacing.x = 8.0;
                list(ui, mk, st, &mut f);
            });
        });
    } else {
        egui::CollapsingHeader::new(tr!("Фильтры", "Filters")).id_salt("market_filters").show(ui, |ui| filters(ui, mk, st, &mut f));
        ui.add_space(6.0);
        list(ui, mk, st, &mut f);
    }
    // "Home" was not pressed while drawing.
    if f != was && mk.pages.find.is_some() {
        if f.page == was.page {
            f.page = 0;
        }
        mk.pages.find = Some(f);
    }
}

fn sorts() -> [(u8, bool, &'static str); 7] {
    [
        (market::POPULAR, false, tr!("Популярные", "Popular")),
        (market::BY_PRICE, true, tr!("Сначала дешевые", "Lowest price")),
        (market::BY_PRICE, false, tr!("Сначала дорогие", "Highest price")),
        (market::BY_AMOUNT, false, tr!("Больше лотов", "Most listings")),
        (market::BY_AMOUNT, true, tr!("Меньше лотов", "Fewest listings")),
        (market::BY_NAME, true, tr!("По названию", "Name")),
        (market::BY_NAME, false, tr!("По названию, с конца", "Name, backwards")),
    ]
}

fn list(ui: &mut egui::Ui, mk: &mut MarketUi, st: &InvState, f: &mut Find) {
    let r = mk.pages.get(&format!("{f:?}"), st.trade.browse.finds.get(f), || BrowseCmd::Find(f.clone()));
    ui.horizontal(|ui| {
        let title = if f.text.is_empty() { tr!("Предметы", "Items").to_string() } else { trf!("Найдено по словам «{}»", "Results for \"{}\"", f.text) };
        let count = if let Some(Ok(l)) = &r { crate::store::group_digits(l.1.into()) } else { String::new() };
        let t = line(ui, &title, theme::semibold(16.0), Color32::WHITE, ui.available_width() - 260.0);
        ui.label(t);
        ui.label(RichText::new(count).size(12.5).color(theme::WEAK));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            egui::ComboBox::from_id_salt("market_sort").width(170.0).selected_text(sorts().iter().find(|s| (s.0, s.1) == (f.sort, f.asc)).map_or("", |s| s.2)).show_ui(ui, |ui| {
                for (s, asc, name) in sorts() {
                    if ui.selectable_label((s, asc) == (f.sort, f.asc), name).clicked() {
                        (f.sort, f.asc) = (s, asc);
                    }
                }
            });
        });
    });
    ui.add_space(6.0);
    match r {
        None => {
            crate::spin::spinner(ui);
        }
        Some(Err(e)) => {
            theme::empty(ui, theme::icon_tag, tr!("Не удалось загрузить", "Could not load"), &e);
            ui.vertical_centered(|ui| {
                if ui.button(tr!("Повторить", "Try again")).clicked() {
                    mk.pages.asked.remove(&format!("{f:?}"));
                }
            });
        }
        Some(Ok(l)) if l.0.is_empty() => theme::empty(
            ui,
            theme::icon_tag,
            tr!("Ничего не найдено", "Nothing found"),
            tr!("Здесь есть только то, что сейчас кто-то продает. Очень дорогие предметы (дороже предела площадки, около 2000 $) на ней не выставляют.", "Only what someone is selling right now is here. Very expensive items (above the market limit, about $2000) are not listed."),
        ),
        Some(Ok(l)) => {
            for h in &l.0 {
                let sub = if f.app == 0 { format!("{} · {}", h.app_name, h.kind) } else { h.kind.clone() };
                if row(ui, ui.available_width(), h, &sub, &h.price_text, &trf!("лотов: {}", "{} listings", crate::store::group_digits(h.listings))) {
                    mk.open(item_of(h));
                }
            }
            if let Some(n) = theme::pager(ui, egui::Align::Center, f.page, l.1.div_ceil(market::PAGE)) {
                f.page = n;
            }
            ui.add_space(12.0);
        }
    }
}

/// The left column of a search: the game, the price, the categories of the game with counts.
fn filters(ui: &mut egui::Ui, mk: &mut MarketUi, st: &InvState, f: &mut Find) {
    let b = &st.trade.browse;
    let games = mk.pages.get("games", b.games.as_ref(), || BrowseCmd::Games);
    ui.horizontal(|ui| {
        theme::caps_title(ui, tr!("Игра", "Game"), None);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if let Some(Ok(g)) = &games {
                if let Some(id) = game_menu(ui, &mut mk.pages, &g.0) {
                    *f = Find { app: id, text: f.text.clone(), sort: f.sort, asc: f.asc, ..Default::default() };
                }
            }
        });
    });
    if f.app != 0 {
        let name = games.as_ref().and_then(|g| g.as_ref().ok()).and_then(|g| g.0.iter().find(|x| x.id == f.app)).map(|g| g.name.clone()).unwrap_or_else(|| f.app.to_string());
        ui.horizontal(|ui| {
            ui.add(egui::Label::new(RichText::new(crate::richtext::fix(ui, &name)).color(Color32::WHITE)).truncate());
        });
    } else {
        ui.label(RichText::new(tr!("любая", "any")).color(theme::WEAK));
    }
    ui.add_space(8.0);
    theme::caps_title(ui, tr!("Цена", "Price"), None);
    ui.add_space(2.0);
    ui.horizontal(|ui| {
        let mut done = false;
        for (t, hint) in [(&mut mk.pages.min, tr!("от", "from")), (&mut mk.pages.max, tr!("до", "to"))] {
            let e = ui.add(egui::TextEdit::singleline(t).hint_text(hint).desired_width(70.0));
            done |= e.lost_focus();
        }
        if done {
            // A text that is not a price is no limit; the fields show what is in force.
            let v = |t: &str| crate::tradeui::parse_money(t).unwrap_or(0);
            (f.min, f.max) = (v(&mk.pages.min), v(&mk.pages.max));
            if f.max > 0 && f.max < f.min {
                std::mem::swap(&mut f.min, &mut f.max);
            }
            mk.pages.min = if f.min > 0 { plain(f.min) } else { String::new() };
            mk.pages.max = if f.max > 0 { plain(f.max) } else { String::new() };
        }
        let cur = wallet_currency(st);
        let sign: String = money(0, cur).chars().filter(|c| !c.is_ascii_digit() && !",. ".contains(*c)).collect();
        ui.label(RichText::new(sign.trim()).color(theme::WEAK));
    });
    if f.app != 0 || !f.filters.is_empty() || f.min > 0 || f.max > 0 || !f.text.is_empty() {
        ui.add_space(6.0);
        if theme::text_link(ui, tr!("Сбросить фильтры", "Reset filters")).clicked() {
            *f = Find { app: f.app, sort: f.sort, asc: f.asc, ..Default::default() };
            mk.pages.typed.clear();
            mk.pages.min.clear();
            mk.pages.max.clear();
        }
    }
    ui.add_space(8.0);
    if f.app == 0 {
        ui.label(RichText::new(tr!("Выберите игру, и здесь появятся ее категории.", "Choose a game to see its categories here.")).size(12.0).color(theme::DIM));
        return;
    }
    match mk.pages.get(&format!("facets {}", f.app), b.facets.get(&f.app), || BrowseCmd::Facets(f.app)) {
        None => {
            crate::spin::spinner(ui);
        }
        Some(Err(_)) => {
            ui.label(RichText::new(tr!("У этой игры нет категорий.", "This game has no categories.")).size(12.0).color(theme::DIM));
        }
        Some(Ok(list)) => {
            for (n, c) in list.iter().enumerate() {
                category(ui, mk, c, f, n < 4);
            }
        }
    }
}

fn category(ui: &mut egui::Ui, mk: &mut MarketUi, c: &Facet, f: &mut Find, open: bool) {
    /// Tags shown at once; the rest are found by typing.
    const SHOWN: usize = 12;
    let on = |f: &Find, id: &str| f.filters.iter().any(|x| x.0 == c.id && x.1 == id);
    egui::CollapsingHeader::new(RichText::new(crate::richtext::fix(ui, &c.name)).size(12.5).color(theme::TEXT2)).id_salt(("market_facet", &c.id)).default_open(open).show_unindented(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 1.0;
        let q = if c.tags.len() > SHOWN {
            let t = mk.pages.tag_text.entry(c.id.clone()).or_default();
            theme::search_field(ui, t, tr!("Найти", "Find"), ui.available_width());
            ui.add_space(2.0);
            t.trim().to_lowercase()
        } else {
            String::new()
        };
        let mut left = 0;
        let mut shown = 0;
        for (id, name, n, color) in &c.tags {
            let picked = on(f, id);
            if !picked && (shown >= SHOWN || !(q.is_empty() || name.to_lowercase().contains(&q))) {
                left += 1;
                continue;
            }
            shown += 1;
            let (r, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 21.0), egui::Sense::click());
            if !ui.is_rect_visible(r) {
                continue;
            }
            let p = ui.painter();
            if picked || resp.hovered() {
                p.rect_filled(r, 2.0, if picked { theme::SELECTED() } else { theme::BUTTON() });
            }
            let mut x = r.left() + 8.0;
            if let Some(col) = rgb(color) {
                p.rect_filled(egui::Rect::from_center_size(egui::pos2(x + 3.0, r.center().y), egui::vec2(6.0, 6.0)), 1.0, col);
                x += 12.0;
            }
            let k = p.text(egui::pos2(r.right() - 6.0, r.center().y), egui::Align2::RIGHT_CENTER, crate::store::group_digits(*n), FontId::proportional(11.0), theme::DIM);
            let col = if picked || resp.hovered() { Color32::WHITE } else { theme::TEXT };
            let g = line(ui, name, FontId::proportional(12.5), col, k.left() - x - 6.0);
            p.galley(egui::pos2(x, r.center().y - g.size().y / 2.0), g, col);
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                if picked {
                    f.filters.retain(|y| !(y.0 == c.id && y.1 == *id));
                } else {
                    f.filters.push((c.id.clone(), id.clone()));
                }
            }
        }
        if left > 0 && q.is_empty() {
            ui.label(RichText::new(trf!("и еще {left}", "and {left} more")).size(11.0).color(theme::DIM));
        }
    });
    ui.add_space(4.0);
}

/// The watchlist as a page.
pub fn watchlist(ui: &mut egui::Ui, mk: &mut MarketUi, st: &InvState) {
    egui::ScrollArea::vertical().id_salt("market_watch").auto_shrink([false, false]).show(ui, |ui| {
        theme::centered(ui, 1000.0, |ui| match mk.pages.get("watch", st.trade.browse.watch.as_ref(), || BrowseCmd::Watch) {
            None => {
                crate::spin::spinner(ui);
            }
            Some(Err(e)) => {
                theme::empty(ui, theme::icon_star, tr!("Не удалось загрузить", "Could not load"), &e);
            }
            Some(Ok(l)) if l.is_empty() => theme::empty(ui, theme::icon_star, tr!("Здесь пока пусто", "Nothing here yet"), tr!("Откройте страницу предмета и нажмите «Отслеживать»: он будет здесь и на площадке в самом Steam.", "Open the page of an item and press \"Add to watchlist\": it will be here and on the market in Steam itself.")),
            Some(Ok(l)) => {
                for x in l.iter() {
                    watch_row(ui, mk, x);
                }
            }
        });
    });
}

fn watch_row(ui: &mut egui::Ui, mk: &mut MarketUi, x: &market::Watch) {
    ui.horizontal(|ui| {
        let w = ui.available_width() - 36.0;
        let h = Hit { name: x.name.clone(), ..x.hit.clone() };
        let sub: &str = if x.find.is_some() { tr!("сохраненный поиск", "saved search") } else if h.kind.is_empty() { &h.app_name } else { &h.kind };
        if row(ui, w, &h, sub, &h.price_text, "") {
            match &x.find {
                Some(f) => {
                    mk.pages.search(f.clone());
                    mk.to_search = true;
                }
                None => mk.open(item_of(&h)),
            }
        }
        if theme::icon_button(ui, theme::icon_cross, false).on_hover_text(tr!("Больше не отслеживать", "Remove from the watchlist")).clicked() {
            req(BrowseCmd::WatchRemove(x.id.clone()));
        }
    });
}

/// The page of an item.
pub fn item_page(ui: &mut egui::Ui, mk: &mut MarketUi, st: &InvState) {
    let Some(it) = mk.item.clone() else { return };
    let key = (it.appid, it.hash.clone());
    if st.wallet.is_some() && mk.asked.insert(key.clone()) {
        let mut q = MARKET_REQ.locked();
        q.push(MarketCmd::Spread { appid: it.appid, hash: it.hash.clone() });
        q.push(MarketCmd::History { appid: it.appid, hash: it.hash.clone() });
    }
    let b = &st.trade.browse;
    let about = mk.pages.get(&format!("about {key:?}"), b.about.get(&key), || BrowseCmd::About { appid: it.appid, hash: it.hash.clone() });
    let info: Option<Arc<About>> = about.and_then(Result::ok);
    let watch = mk.pages.get("watch", b.watch.as_ref(), || BrowseCmd::Watch).and_then(Result::ok);
    let game = b.games.as_ref().and_then(|g| g.as_ref()?.as_ref().ok()?.0.iter().find(|g| g.id == it.appid).map(|g| g.name.clone()));

    // Market > Game > Item.
    let mut close = false;
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        if theme::text_link(ui, tr!("< Назад", "< Back")).clicked() {
            close = true;
        }
        ui.add_space(6.0);
        if theme::text_link(ui, tr!("Торговая площадка", "Community Market")).clicked() {
            mk.pages.find = None;
            mk.to_search = true;
            close = true;
        }
        if let Some(g) = &game {
            ui.label(RichText::new(">").color(theme::DIM));
            if theme::text_link(ui, g).clicked() {
                mk.pages.search(Find { app: it.appid, ..Default::default() });
                mk.to_search = true;
                close = true;
            }
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if theme::text_link(ui, tr!("Обновить", "Refresh")).clicked() {
                mk.asked.remove(&key);
                mk.pages.refresh();
            }
            ui.add_space(8.0);
            if theme::text_link(ui, tr!("На сайте", "On the website")).clicked() {
                crate::util::open_url(ui.ctx(), crate::invent::listing_url(it.appid, &it.hash));
            }
        });
    });
    ui.add_space(8.0);

    let hit = info.as_ref().map(|a| a.hit.clone()).unwrap_or_default();
    let name = if hit.name.is_empty() { it.name.clone() } else { hit.name.clone() };
    let icon = hit.icon.clone().or_else(|| it.icon.clone());
    theme::block(ui, |ui| {
        ui.horizontal_top(|ui| {
            let side = (ui.available_width() * 0.3).clamp(120.0, 220.0);
            let (r, _) = ui.allocate_exact_size(egui::vec2(side, side), egui::Sense::hover());
            picture(ui, r, icon.as_deref(), 330);
            if let Some(c) = rgb(&hit.color) {
                ui.painter().rect_filled(egui::Rect::from_min_max(egui::pos2(r.left(), r.bottom() - 3.0), r.max), 0.0, c);
            }
            ui.add_space(8.0);
            ui.vertical(|ui| {
                ui.add(egui::Label::new(RichText::new(crate::richtext::fix(ui, &name)).font(theme::semibold(20.0)).color(name_color(&hit.color))).wrap());
                let sub = [game.as_deref().unwrap_or(&it.about), &hit.kind].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join(" · ");
                ui.label(RichText::new(crate::richtext::fix(ui, &sub)).size(12.5).color(theme::WEAK));
                ui.add_space(6.0);
                if let Some(a) = info.as_ref().filter(|a| !a.text.is_empty()) {
                    const SHORT: usize = 420;
                    let long = a.text.chars().count() > SHORT;
                    let text = if long && !mk.pages.more_text { crate::util::excerpt(&a.text, SHORT) } else { a.text.clone() };
                    ui.add(egui::Label::new(RichText::new(crate::richtext::fix(ui, &text)).size(12.5).color(theme::TEXT2)).wrap());
                    if long && theme::text_link(ui, if mk.pages.more_text { tr!("Свернуть", "Show less") } else { tr!("Показать полностью", "Show more") }).clicked() {
                        mk.pages.more_text = !mk.pages.more_text;
                    }
                }
                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    if let Some(w) = &watch {
                        match w.iter().find(|x| x.find.is_none() && x.hit.appid == it.appid && x.hit.hash_name == it.hash) {
                            Some(x) => {
                                if ui.button(tr!("Не отслеживать", "Remove from watchlist")).clicked() {
                                    req(BrowseCmd::WatchRemove(x.id.clone()));
                                }
                            }
                            None => {
                                if ui.button(tr!("Отслеживать", "Add to watchlist")).clicked() {
                                    req(BrowseCmd::WatchAdd { appid: it.appid, hash: it.hash.clone() });
                                }
                            }
                        }
                    }
                    // Own copies are sold from the inventory: the price, the fee, the confirmation are there.
                    let mine: usize = st.items.iter().filter(|(k, _)| k.0 == it.appid).filter_map(|(_, r)| r.as_ref().ok()).flatten().filter(|i| i.market_hash_name == it.hash && i.marketable).count();
                    if mine > 0 && ui.button(trf!("Продать (у вас {mine})", "Sell (you have {mine})")).clicked() {
                        mk.sell_from = Some((it.appid, it.hash.clone()));
                    }
                });
            });
        });
    });
    ui.add_space(12.0);

    if info.as_ref().is_some_and(|a| a.commodity) {
        ui.label(RichText::new(tr!("Все экземпляры одинаковы, поэтому отдельных лотов нет: купить можно по лучшей цене или заявкой.", "All units are the same, so there are no single listings: buy at the best price or place an order.")).size(12.0).color(theme::WEAK));
        ui.add_space(6.0);
    }
    match st.trade.spread.get(&key) {
        None => {
            crate::spin::spinner(ui);
        }
        Some(Err(e)) => {
            ui.label(RichText::new(e).color(theme::WEAK));
        }
        Some(Ok(sp)) => {
            let cur = wallet_currency(st);
            let full = ui.available_width();
            let two = full > 560.0;
            let w = if two { (full - 12.0) / 2.0 } else { full };
            let mut act = 0;
            let mut both = |ui: &mut egui::Ui| {
                act = act.max(book(ui, w, sp, true, cur));
                act = act.max(book(ui, w, sp, false, cur));
            };
            if two {
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 12.0;
                    both(ui);
                });
            } else {
                both(ui);
            }
            match act {
                1 => mk.econ.ask_buy(st, it.appid, &it.hash, &name),
                2 => mk.econ.ask_order(st, it.appid, &it.hash, &name, sp.highest_buy),
                _ => {}
            }
        }
    }
    ui.add_space(14.0);

    let cur = wallet_currency(st);
    let full = ui.available_width();
    ui.horizontal(|ui| {
        theme::caps_title(ui, tr!("Средняя цена продаж", "Median sale prices"), None);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            theme::segment(ui, &mut mk.pages.period, &[(7, tr!("Неделя", "Week")), (30, tr!("Месяц", "Month")), (365, tr!("Год", "Year")), (-1, tr!("Все время", "Lifetime"))]);
        });
    });
    ui.add_space(6.0);
    match st.trade.history.get(&key) {
        None => {
            crate::spin::spinner(ui);
        }
        Some(Err(e)) => {
            ui.label(RichText::new(e).color(theme::WEAK));
        }
        Some(Ok(h)) => crate::tradeui::price_chart(ui, h, cur, egui::vec2(full, 210.0), mk.pages.period, true),
    }
    if let Some(Ok(sp)) = st.trade.spread.get(&key) {
        if sp.buy.len() + sp.sell.len() > 2 {
            ui.add_space(14.0);
            theme::caps_title(ui, tr!("Заявки и лоты с накоплением", "Buy and sell orders (cumulative)"), None);
            ui.add_space(6.0);
            depth_chart(ui, sp, cur, egui::vec2(full, 180.0));
        }
    }
    if info.as_ref().is_some_and(|a| !a.commodity) {
        ui.add_space(14.0);
        units(ui, mk, st, &it);
    }
    ui.add_space(16.0);
    if close {
        mk.item = None;
    }
}

/// A half of the order book: what is for sale (`sell`) or asked for. Returns the pressed button:
/// 1 - buy, 2 - place an order.
fn book(ui: &mut egui::Ui, w: f32, sp: &Spread, sell: bool, cur: u32) -> u8 {
    let mut act = 0;
    ui.allocate_ui_with_layout(egui::vec2(w, 10.0), egui::Layout::top_down(egui::Align::Min), |ui| {
        ui.set_width(w);
        theme::block(ui, |ui| {
            ui.set_width(w - 24.0);
            let (n, best, rows) = if sell { (sp.sell_count, sp.lowest_sell, &sp.sell) } else { (sp.buy_count, sp.highest_buy, &sp.buy) };
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 1.0;
                    let count = crate::store::group_digits(n);
                    let title = if sell { trf!("Продается: {count}", "{count} for sale") } else { trf!("Хотят купить: {count}", "{count} requests to buy") };
                    ui.label(RichText::new(title).size(12.5).color(theme::TEXT2));
                    let price = if best > 0 { money(best, cur) } else { "-".into() };
                    ui.label(RichText::new(if sell { trf!("от {price}", "from {price}") } else { trf!("по {price} и дешевле", "at {price} or lower") }).font(theme::semibold(16.0)).color(Color32::WHITE));
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if sell && best > 0 && crate::exp::button(ui, tr!("Купить...", "Buy...")).clicked() {
                        act = 1;
                    }
                    if !sell && crate::exp::button(ui, tr!("Заявка...", "Place order...")).clicked() {
                        act = 2;
                    }
                });
            });
            ui.add_space(6.0);
            let line = |ui: &mut egui::Ui, a: &str, b: &str, c: Color32, odd: bool| {
                let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 21.0), egui::Sense::hover());
                if odd {
                    ui.painter().rect_filled(r, 0.0, theme::CARD());
                }
                ui.painter().text(egui::pos2(r.left() + 8.0, r.center().y), egui::Align2::LEFT_CENTER, a, FontId::proportional(12.5), c);
                ui.painter().text(egui::pos2(r.right() - 8.0, r.center().y), egui::Align2::RIGHT_CENTER, b, FontId::proportional(12.5), c);
            };
            ui.spacing_mut().item_spacing.y = 0.0;
            line(ui, tr!("Цена", "Price"), tr!("Сколько", "Quantity"), theme::WEAK, false);
            // Five prices, the rest in one line, as in Steam.
            const ROWS: usize = 5;
            for (i, (p, q)) in rows.iter().take(ROWS).enumerate() {
                line(ui, &money(*p, cur), &crate::store::group_digits(*q), theme::TEXT, i % 2 == 0);
            }
            if let Some(next) = rows.get(ROWS) {
                let rest: u64 = n.saturating_sub(rows.iter().take(ROWS).map(|r| r.1).sum());
                let p = money(next.0, cur);
                line(ui, &if sell { trf!("{p} и дороже", "{p} or more") } else { trf!("{p} и дешевле", "{p} or less") }, &crate::store::group_digits(rest), theme::TEXT, ROWS.is_multiple_of(2));
            }
        });
    });
    act
}

/// How many units are for sale up to a price and asked for from a price.
fn depth_chart(ui: &mut egui::Ui, sp: &Spread, cur: u32, size: egui::Vec2) {
    let mid = if sp.lowest_sell > 0 && sp.highest_buy > 0 { (sp.lowest_sell + sp.highest_buy) / 2 } else { sp.lowest_sell.max(sp.highest_buy) };
    if mid <= 0 {
        return;
    }
    // Around the best price: single crazy listings far away would press everything into a line.
    let (lo, hi) = ((mid as f64 * 0.5) as i64, (mid as f64 * 1.6) as i64);
    let sum = |rows: &[(i64, u64)]| {
        let mut n = 0;
        rows.iter()
            .filter(|r| (lo..=hi).contains(&r.0))
            .map(|r| {
                n += r.1;
                (r.0, n)
            })
            .collect::<Vec<_>>()
    };
    let (buy, sell) = (sum(&sp.buy), sum(&sp.sell));
    let top = buy.last().map_or(0, |x| x.1).max(sell.last().map_or(0, |x| x.1)).max(1) as f32;
    let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, 3.0, Color32::from_rgb(20, 26, 34));
    let plot = egui::Rect::from_min_max(rect.min + egui::vec2(8.0, 14.0), rect.max - egui::vec2(8.0, 20.0));
    let x = |v: i64| plot.left() + (v - lo) as f32 / (hi - lo).max(1) as f32 * plot.width();
    let y = |n: u64| plot.bottom() - n as f32 / top * plot.height();
    for (rows, c, edge) in [(&buy, Color32::from_rgb(79, 143, 186), lo), (&sell, Color32::from_rgb(110, 160, 60), hi)] {
        let mut m = egui::Mesh::default();
        let mut pts = Vec::new();
        let fill = c.gamma_multiply(0.35);
        for (i, (v, n)) in rows.iter().enumerate() {
            // A step up to the next price.
            let to = rows.get(i + 1).map_or(edge, |r| r.0);
            let (a, b) = (x(*v), x(to));
            m.add_colored_rect(egui::Rect::from_x_y_ranges(a.min(b)..=a.max(b), y(*n)..=plot.bottom()), fill);
            pts.extend([egui::pos2(a, y(*n)), egui::pos2(b, y(*n))]);
        }
        p.add(egui::Shape::mesh(m));
        p.add(egui::Shape::line(pts, egui::Stroke::new(1.5_f32, c)));
    }
    let small = FontId::proportional(10.5);
    for i in 0..=4 {
        let v = lo + (hi - lo) * i / 4;
        let a = [egui::Align2::LEFT_BOTTOM, egui::Align2::CENTER_BOTTOM, egui::Align2::CENTER_BOTTOM, egui::Align2::CENTER_BOTTOM, egui::Align2::RIGHT_BOTTOM][i as usize];
        p.text(egui::pos2(x(v), rect.bottom() - 3.0), a, money(v, cur), small.clone(), theme::WEAK);
    }
    p.text(rect.left_top() + egui::vec2(8.0, 3.0), egui::Align2::LEFT_TOP, crate::store::group_digits(top as u64), small, theme::WEAK);
    if let Some(pos) = resp.hover_pos().filter(|q| plot.x_range().contains(q.x)) {
        let v = lo + ((pos.x - plot.left()) / plot.width() * (hi - lo) as f32) as i64;
        p.vline(pos.x, plot.y_range(), egui::Stroke::new(1.0_f32, theme::DIM));
        let n = |rows: &[(i64, u64)], ok: &dyn Fn(i64) -> bool| rows.iter().rfind(|r| ok(r.0)).map_or(0, |r| r.1);
        let (b, s) = (n(&buy, &|c| c >= v), n(&sell, &|c| c <= v));
        let v = money(v, cur);
        resp.on_hover_text(if b >= s { trf!("Хотят купить по {v} и дороже: {}", "Requests to buy at {v} or more: {}", crate::store::group_digits(b)) } else { trf!("Продается по {v} и дешевле: {}", "For sale at {v} or less: {}", crate::store::group_digits(s)) });
    }
}

/// Single listings of an item that differs from copy to copy.
fn units(ui: &mut egui::Ui, mk: &mut MarketUi, st: &InvState, it: &MarketItem) {
    let page = mk.pages.units_page;
    let key = (it.appid, it.hash.clone(), page);
    let r = mk.pages.get(&format!("units {key:?}"), st.trade.browse.units.get(&key), || BrowseCmd::Units { appid: it.appid, hash: it.hash.clone(), page });
    theme::caps_title(ui, tr!("Лоты", "Listings"), None);
    ui.add_space(6.0);
    match r {
        None => {
            crate::spin::spinner(ui);
        }
        Some(Err(e)) => {
            ui.label(RichText::new(e).color(theme::WEAK));
        }
        Some(Ok(l)) => {
            for u in &l.0 {
                let w = ui.available_width();
                let (r, _) = ui.allocate_exact_size(egui::vec2(w, 54.0), egui::Sense::hover());
                if !ui.is_rect_visible(r) {
                    continue;
                }
                ui.painter().rect_filled(r, 2.0, theme::CARD());
                let pic = egui::Rect::from_min_size(r.min + egui::vec2(4.0, 4.0), egui::vec2(60.0, 46.0));
                picture(ui, pic, u.icon.as_deref(), 96);
                let mut right = ui.new_child(egui::UiBuilder::new().max_rect(r.shrink2(egui::vec2(10.0, 0.0))).layout(egui::Layout::right_to_left(egui::Align::Center)));
                if u.mine {
                    right.label(RichText::new(tr!("ваш лот", "yours")).size(12.0).color(theme::PLAY_TEXT));
                } else if crate::exp::small_button(&mut right, tr!("Купить...", "Buy...")).clicked() {
                    mk.econ.ask_buy_unit(st, &u.lot);
                }
                right.label(RichText::new(&u.price_text).font(theme::semibold(14.0)).color(Color32::WHITE));
                let mut x = right.min_rect().left() - 10.0;
                for (icon, name) in u.extras.iter().rev().take(6) {
                    let b = egui::Rect::from_center_size(egui::pos2(x - 17.0, r.center().y), egui::vec2(34.0, 34.0));
                    if let Some(i) = icon {
                        egui::Image::new(format!("{i}/62fx62f")).paint_quiet(ui, b);
                    }
                    ui.interact(b, ui.id().with(("extra", u.lot.listing_id, x as i32)), egui::Sense::hover()).on_hover_text(name);
                    x = b.left() - 4.0;
                }
                let left = pic.right() + 10.0;
                let two = u.wear.is_some() || u.pattern.is_some();
                let t = line(ui, &u.lot.name, theme::semibold(13.0), theme::TEXT, x - left - 8.0);
                ui.painter().galley(egui::pos2(left, if two { r.top() + 10.0 } else { r.center().y - t.size().y / 2.0 }), t, theme::TEXT);
                if two {
                    let mut s = Vec::new();
                    if let Some(f) = u.wear {
                        s.push(trf!("износ {}", "wear {}", format!("{f:.6}")));
                    }
                    if let Some(n) = u.pattern {
                        s.push(trf!("узор {n}", "pattern {n}"));
                    }
                    ui.painter().galley(egui::pos2(left, r.top() + 29.0), line(ui, &s.join(" · "), FontId::proportional(11.5), theme::WEAK, x - left - 8.0), theme::WEAK);
                }
            }
            if let Some(n) = theme::pager(ui, egui::Align::Center, page, l.1.div_ceil(market::UNITS)) {
                mk.pages.units_page = n;
            }
        }
    }
}
