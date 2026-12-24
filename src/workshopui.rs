//! Steam Workshop in the UI, as on the site: the list of all workshops, the home page of a game's
//! Workshop (the best of the week, categories, own items), the list with filters, and enabling or
//! disabling subscribed mods (in the "Workshop" tab of game properties).
//! Steam itself downloads and updates the mods when the game launches.

use crate::util::Locked as _;
use crate::net::{self, Cmd};
use crate::social::{SocialCmd, WorkshopState};
use crate::pagekit;
use crate::theme;
use crate::workshop::{self, Data, Key, Kind, WsCmd};
use steam::steam_client::WorkshopItem;
use eframe::egui;
use std::collections::HashSet;

/// State of the open Workshop.
#[derive(Default)]
pub struct WsUi {
    pub appid: u32,
    /// The list on the screen; None - the home page of the Workshop.
    pub list: Option<Key>,
    /// The search field.
    typed: String,
    /// Order of the list on the home page.
    home_sort: u32,
    subs_asked: bool,
    /// Open mod page and its state.
    pub item: Option<u64>,
    pub page: crate::modpage::ModUi,
    /// Pages the open one was reached from (a collection, a mod that needs this one).
    back: Vec<u64>,
    /// Favorites changed here.
    pub favorites: std::collections::HashMap<u64, bool>,
    pub items_asked: HashSet<u64>,
}

/// The page "All workshops".
pub struct ShopsUi {
    sort: &'static str,
    page: u32,
}

impl Default for ShopsUi {
    fn default() -> Self {
        ShopsUi { sort: "MostRecent", page: 1 }
    }
}

impl WsUi {
    /// For a new game - reset the state and request subscriptions once.
    pub fn ensure(&mut self, appid: u32, cmds: &mut Vec<Cmd>) {
        if self.appid != appid {
            *self = WsUi { appid, home_sort: workshop::TREND, ..Default::default() };
        }
        if !self.subs_asked {
            self.subs_asked = true;
            cmds.push(Cmd::Social(SocialCmd::WorkshopSubscribed(appid)));
        }
    }

    /// Open the page of a mod or a collection.
    pub fn open(&mut self, id: u64) {
        if let Some(from) = self.item.replace(id).filter(|f| *f != id) {
            self.back.push(from);
        }
        self.page = Default::default();
    }

    /// Back to the page this one was opened from, or to the list.
    fn step_back(&mut self) {
        self.item = self.back.pop();
        self.page = Default::default();
    }

    fn home(&mut self) {
        self.list = None;
        self.item = None;
        self.back.clear();
        self.typed.clear();
    }

    /// The list of everything with this tag.
    pub fn by_tag(&mut self, tag: &str) {
        self.show_list(Key { tags: vec![tag.to_string()], ..Key::new(self.appid, Kind::Items) });
    }

    fn show_list(&mut self, k: Key) {
        self.typed = k.text.clone();
        self.list = Some(k);
        self.item = None;
        self.back.clear();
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

fn item_info(ui: &mut egui::Ui, it: &WorkshopItem) {
    if ui.link(crate::richtext::fix(ui, &it.title)).on_hover_text(tr!("Страница мода", "Mod page")).clicked() {
        crate::route::open(format!("https://steamcommunity.com/sharedfiles/filedetails/?id={}", it.id));
    }
    if it.file_size > 0 {
        ui.weak(net::fmt_bytes(it.file_size));
    }
    if it.time_updated > 0 {
        ui.weak(trf!("обновлен {}", "updated {}", fmt_date(it.time_updated as u64)));
    }
}

/// The list for this key; asks for it the first time.
fn list_of(d: &mut Data, k: &Key, cmds: &mut Vec<Cmd>) -> Option<Result<std::sync::Arc<workshop::Page>, String>> {
    if let Some(r) = d.lists.get(k) {
        return r.clone();
    }
    // Lists are kept to go back to them without waiting, but not without end.
    if d.lists.len() > 60 {
        d.lists.retain(|_, r| r.is_none());
    }
    d.lists.insert(k.clone(), None);
    cmds.push(Cmd::Ws(WsCmd::List(k.clone())));
    None
}

fn sorts() -> [(u32, &'static str); 5] {
    [
        (workshop::TREND, tr!("Популярные", "Most popular")),
        (workshop::TOP, tr!("Лучшие за все время", "Top rated all time")),
        (workshop::NEW, tr!("Новые", "Most recent")),
        (workshop::UPDATED, tr!("Обновленные", "Last updated")),
        (workshop::SUBSCRIBED, tr!("По подпискам", "Most subscribed")),
    ]
}

fn periods() -> [(u32, &'static str); 7] {
    [
        (1, tr!("За сегодня", "Today")),
        (7, tr!("За неделю", "One week")),
        (30, tr!("За 30 дней", "Thirty days")),
        (90, tr!("За три месяца", "Three months")),
        (180, tr!("За полгода", "Six months")),
        (365, tr!("За год", "One year")),
        (0, tr!("За все время", "All time")),
    ]
}

fn specials() -> [(u32, &'static str); 6] {
    [
        (0, tr!("Без особого отбора", "No special filter")),
        (2, tr!("В избранном у друзей", "Friends' favorites")),
        (3, tr!("Сделаны друзьями", "Created by friends")),
        (4, tr!("От авторов, на которых вы подписаны", "Created by followed authors")),
        (6, tr!("Нужны другим модам", "Required by other items")),
        (7, tr!("Есть в коллекциях", "In collections")),
    ]
}

/// Own lists of the menu "Your items".
fn own() -> [(Kind, &'static str); 4] {
    [
        (Kind::Subscribed, tr!("Подписки", "Subscribed items")),
        (Kind::Favorites, tr!("Избранное", "Your favorites")),
        (Kind::Posted, tr!("Ваши работы", "Items you've posted")),
        (Kind::MyCollections, tr!("Ваши коллекции", "Your collections")),
    ]
}

/// The menu of a Workshop: Home, Browse, Your items, Discussions. True - "Discussions" was pressed.
fn menu(ui: &mut egui::Ui, w: &mut WsUi) -> bool {
    let mut talk = false;
    ui.horizontal_wrapped(|ui| {
        if theme::tab(ui, w.list.is_none() && w.item.is_none(), tr!("Главная", "Home")).clicked() {
            w.list = None;
            w.item = None;
            w.typed.clear();
        }
        let kind = w.list.as_ref().map(|k| k.kind);
        let app = w.appid;
        let mut drop = |ui: &mut egui::Ui, on: bool, title: &str, id: &str, groups: &[(Option<&str>, Vec<(Key, &str)>)]| {
            let r = theme::tab(ui, on, title);
            let id = ui.id().with(id);
            if r.clicked() {
                ui.memory_mut(|m| m.toggle_popup(id));
            }
            egui::popup::popup_below_widget(ui, id, &r, egui::PopupCloseBehavior::CloseOnClick, |ui| {
                ui.set_min_width(190.0);
                for (head, items) in groups {
                    if let Some(h) = head {
                        theme::caps_title(ui, h, None);
                    }
                    for (k, name) in items {
                        if theme::menu_item(ui, *name) {
                            w.show_list(k.clone());
                        }
                    }
                }
            });
        };
        let k = |kind, sort| Key { sort, ..Key::new(app, kind) };
        let of = |kind: Kind| sorts()[..4].iter().filter(|s| kind == Kind::Items || s.0 != workshop::UPDATED).map(|s| (k(kind, s.0), s.1)).collect::<Vec<_>>();
        drop(ui, matches!(kind, Some(Kind::Items | Kind::Collections)), tr!("Просмотр", "Browse"), "ws_browse", &[(Some(tr!("Моды", "Items")), of(Kind::Items)), (Some(tr!("Коллекции", "Collections")), of(Kind::Collections))]);
        drop(ui, kind.is_some_and(|k| !matches!(k, Kind::Items | Kind::Collections)), tr!("Ваши предметы", "Your items"), "ws_own", &[(None, own().iter().map(|(n, t)| (Key::new(app, *n), *t)).collect())]);
        talk = theme::tab(ui, false, tr!("Обсуждения", "Discussions")).clicked();
    });
    talk
}

/// The left column: search and categories. In a list "+" and "-" include and exclude a tag, on the
/// home page a click opens the list of the tag.
fn filters(ui: &mut egui::Ui, w: &mut WsUi, d: &Data) {
    let e = theme::search_field(ui, &mut w.typed, tr!("Поиск в Мастерской", "Search the Workshop"), ui.available_width());
    if e.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) || (e.changed() && w.typed.is_empty() && w.list.as_ref().is_some_and(|l| !l.text.is_empty())) {
        let k = w.list.clone().filter(|k| matches!(k.kind, Kind::Items | Kind::Collections)).unwrap_or(Key::new(w.appid, Kind::Items));
        w.list = Some(Key { text: w.typed.trim().to_string(), page: 1, ..k });
    }
    let own_list = w.list.as_ref().is_some_and(|k| !matches!(k.kind, Kind::Items | Kind::Collections));
    if own_list {
        return;
    }
    ui.add_space(8.0);
    if let Some(k) = &mut w.list {
        let mut s = k.special;
        egui::ComboBox::from_id_salt("ws_special").width(ui.available_width()).truncate().selected_text(specials().iter().find(|x| x.0 == s).map_or("", |x| x.1)).show_ui(ui, |ui| {
            for (n, name) in specials() {
                ui.selectable_value(&mut s, n, name);
            }
        });
        if s != k.special {
            *k = Key { special: s, page: 1, ..k.clone() };
        }
        ui.add_space(8.0);
    }
    let groups = match d.groups.get(&w.appid) {
        Some(Some(g)) => g.clone(),
        _ => {
            crate::spin::spinner(ui);
            return;
        }
    };
    for (title, tags) in groups.iter() {
        egui::CollapsingHeader::new(egui::RichText::new(crate::richtext::fix(ui, title)).size(12.5).color(theme::TEXT2)).id_salt(("ws_group", title)).default_open(true).show_unindented(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            for (t, n) in tags {
                let (r, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 21.0), egui::Sense::click());
                if !ui.is_rect_visible(r) {
                    continue;
                }
                let (on, off) = w.list.as_ref().map_or((false, false), |k| (k.tags.contains(t), k.not.contains(t)));
                let hot = resp.contains_pointer();
                if on || off || hot {
                    ui.painter().rect_filled(r, 2.0, if on || off { theme::SELECTED() } else { theme::BUTTON() });
                }
                let p = ui.painter().clone();
                let mut right = r.right() - 6.0;
                let mut act = resp.clicked().then_some(true);
                if w.list.is_some() && (hot || off) {
                    // "-": without this tag.
                    let b = egui::Rect::from_center_size(egui::pos2(right - 7.0, r.center().y), egui::vec2(16.0, 16.0));
                    let br = ui.interact(b, resp.id.with("not"), egui::Sense::click()).on_hover_text(tr!("Без этой метки", "Exclude this tag"));
                    p.rect_filled(b, 2.0, if off || br.hovered() { theme::ERROR } else { theme::CARD() });
                    p.hline(b.center().x - 4.0..=b.center().x + 4.0, b.center().y, egui::Stroke::new(1.6_f32, egui::Color32::WHITE));
                    if br.clicked() {
                        act = Some(false);
                    }
                    right = b.left() - 5.0;
                }
                let c = p.text(egui::pos2(right, r.center().y), egui::Align2::RIGHT_CENTER, crate::store::group_digits(*n), egui::FontId::proportional(11.0), theme::DIM);
                let color = if off { theme::ERROR } else if on || hot { egui::Color32::WHITE } else { theme::TEXT };
                let mut job = egui::text::LayoutJob::simple_singleline(crate::richtext::fix(ui, t), egui::FontId::proportional(12.5), color);
                job.wrap = egui::text::TextWrapping::truncate_at_width((c.left() - r.left() - 14.0).max(20.0));
                let g = p.layout_job(job);
                p.galley(egui::pos2(r.left() + 8.0, r.center().y - g.size().y / 2.0), g, color);
                resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                if let Some(plus) = act {
                    let mut k = w.list.clone().unwrap_or(Key::new(w.appid, Kind::Items));
                    k.page = 1;
                    k.tags.retain(|x| x != t);
                    k.not.retain(|x| x != t);
                    if plus && !on {
                        k.tags.push(t.clone());
                    } else if !plus && !off {
                        k.not.push(t.clone());
                    }
                    w.list = Some(k);
                }
            }
        });
        ui.add_space(4.0);
    }
}

fn kind_name(k: Kind) -> &'static str {
    match k {
        Kind::Items => tr!("Моды", "Items"),
        Kind::Collections => tr!("Коллекции", "Collections"),
        other => own().iter().find(|o| o.0 == other).map_or("", |o| o.1),
    }
}

/// "Browsing: Items", the number of entries, the chosen filters as plates (a click removes one), the order.
fn list_head(ui: &mut egui::Ui, w: &mut WsUi, d: &Data) {
    let Some(mut k) = w.list.clone() else { return };
    let search = matches!(k.kind, Kind::Items | Kind::Collections);
    ui.label(egui::RichText::new(trf!("Просмотр: {}", "Browsing: {}", kind_name(k.kind))).size(18.0).color(egui::Color32::WHITE));
    ui.horizontal_wrapped(|ui| {
        if let Some(Some(Ok(p))) = d.lists.get(&k) {
            ui.label(egui::RichText::new(trf!("Найдено: {}", "{} entries matching filters", crate::store::group_digits(p.total.into()))).size(12.0).color(theme::TEXT2));
        }
        if !search {
            return;
        }
        let chip = |ui: &mut egui::Ui, t: String, bad: bool| {
            let fill = if bad { egui::Color32::from_rgb(110, 45, 40) } else { theme::SELECTED() };
            ui.add(egui::Button::new(egui::RichText::new(format!("{t}  x")).size(12.0).color(egui::Color32::WHITE)).fill(fill)).on_hover_text(tr!("Убрать", "Remove")).clicked()
        };
        let mut off = None;
        for (i, t) in k.tags.iter().enumerate() {
            if chip(ui, crate::richtext::fix(ui, t), false) {
                off = Some((true, i));
            }
        }
        for (i, t) in k.not.iter().enumerate() {
            if chip(ui, trf!("без: {}", "not: {}", crate::richtext::fix(ui, t)), true) {
                off = Some((false, i));
            }
        }
        match off {
            Some((true, i)) => drop(k.tags.remove(i)),
            Some((false, i)) => drop(k.not.remove(i)),
            None => {}
        }
        if k.special > 0 && chip(ui, specials().iter().find(|s| s.0 == k.special).map_or("", |s| s.1).to_string(), false) {
            k.special = 0;
        }
        if !k.text.is_empty() && chip(ui, format!("\"{}\"", k.text), false) {
            k.text.clear();
            w.typed.clear();
        }
        if (!k.tags.is_empty() || !k.not.is_empty() || k.special > 0 || !k.text.is_empty())
            && theme::text_link(ui, tr!("Сбросить отбор", "Clear search")).clicked() {
                k = Key { sort: k.sort, days: k.days, ..Key::new(k.app, k.kind) };
                w.typed.clear();
            }
    });
    if search {
        ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), 24.0), egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if k.text.is_empty() {
                if k.sort == workshop::TREND {
                    pagekit::link_menu(ui, &mut k.days, &periods());
                }
                pagekit::link_menu(ui, &mut k.sort, &sorts());
            } else {
                // Steam orders the results of a text search itself.
                ui.label(egui::RichText::new(tr!("по совпадению", "by relevance")).size(12.0).color(theme::WEAK));
            }
        });
    }
    ui.add_space(6.0);
    if w.list.as_ref() != Some(&k) {
        k.page = 1;
        w.list = Some(k);
    }
}

/// A list and its pages.
fn list_page(ui: &mut egui::Ui, w: &mut WsUi, d: &mut Data, ws: &WorkshopState, cmds: &mut Vec<Cmd>) {
    let Some(k) = w.list.clone() else { return };
    let r = list_of(d, &k, cmds);
    let subs = ws.sub_ids.get(&w.appid).cloned().unwrap_or_default();
    let search = matches!(k.kind, Kind::Items | Kind::Collections);
    match r {
        None => {
            crate::spin::spinner(ui);
        }
        Some(Err(e)) => {
            theme::empty(ui, theme::icon_box, tr!("Не удалось загрузить", "Could not load"), &e);
            ui.vertical_centered(|ui| {
                if ui.button(tr!("Повторить", "Try again")).clicked() {
                    d.lists.remove(&k);
                }
            });
        }
        Some(Ok(p)) if p.items.is_empty() => {
            theme::empty(
                ui,
                theme::icon_box,
                tr!("Здесь пусто", "Nothing here"),
                if search { tr!("Уберите часть меток или попробуйте другие слова.", "Remove some of the tags or try other words.") } else { tr!("Работы этой игры, которые вы добавите, появятся здесь.", "Items of this game you add will show up here.") },
            );
        }
        Some(Ok(p)) => {
            rows(ui, w, &p.items, &subs, true, cmds);
            if let Some(n) = theme::pager(ui, egui::Align::Center, k.page - 1, p.total.div_ceil(workshop::PAGE)) {
                w.list = Some(Key { page: n + 1, ..k });
            }
        }
    }
}

/// The banner of a Workshop: its picture fades into the title and the text.
fn banner(ui: &mut egui::Ui, d: &Data, app: u32) {
    let Some(Some(b)) = d.banners.get(&app) else { return };
    if b.title.is_empty() && b.picture.is_empty() {
        return;
    }
    let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 104.0), egui::Sense::hover());
    let p = ui.painter_at(r);
    theme::gradient_rect(&p, r, pagekit::slate_color(0.0), egui::Color32::from_black_alpha(150));
    let mut x = r.left() + 16.0;
    if !b.picture.is_empty() {
        let w = (r.width() * 0.42).min(400.0);
        let img = egui::Image::new(b.picture.as_str());
        let pic = egui::Rect::from_min_size(r.min, egui::vec2(w, r.height()));
        // The whole height of the picture: its left part is the one with the logo.
        let own = img.load_and_calc_size(ui, egui::vec2(f32::INFINITY, r.height())).unwrap_or(pic.size());
        let show = egui::Rect::from_min_size(r.min, egui::vec2(own.x.min(w).max(1.0), r.height()));
        let uv = egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2((show.width() / own.x.max(1.0)).min(1.0), 1.0));
        theme::QuietImage::paint_quiet(&img.uv(uv), ui, show);
        let clear = pagekit::slate_color(0.35);
        theme::gradient_rect(&p, egui::Rect::from_min_max(egui::pos2(show.right() - 60.0, r.top()), show.max), clear.gamma_multiply(0.0), clear);
        x = show.right() + 16.0;
    }
    let room = (r.right() - x - 16.0).max(40.0);
    let g = theme::fit_line(ui, &b.title, theme::semibold(16.0), egui::Color32::WHITE, room);
    p.galley(egui::pos2(x, r.top() + 14.0), g, egui::Color32::WHITE);
    let mut job = egui::text::LayoutJob::simple(crate::richtext::fix(ui, &b.text), egui::FontId::proportional(12.5), theme::TEXT, room);
    job.wrap.max_rows = 2;
    p.galley(egui::pos2(x, r.top() + 37.0), ui.fonts(|f| f.layout_job(job)), theme::TEXT);
    if !b.link.is_empty() {
        let g = p.layout_no_wrap(tr!("Подробнее", "Learn More").to_string(), egui::FontId::proportional(12.5), egui::Color32::WHITE);
        let at = egui::Rect::from_min_size(egui::pos2(x, r.bottom() - 26.0), g.size());
        let resp = ui.interact(at.expand(3.0), ui.id().with("ws_more"), egui::Sense::click()).on_hover_text(&b.link).on_hover_cursor(egui::CursorIcon::PointingHand);
        let c = if resp.hovered() { egui::Color32::WHITE } else { theme::LINK };
        p.galley_with_override_text_color(at.min, g, c);
        p.hline(at.x_range(), at.bottom(), egui::Stroke::new(1.0_f32, c));
        if resp.clicked() {
            crate::route::open(b.link.clone());
        }
    }
}

/// The groups of tags and the banner of a Workshop, asked for once.
fn ask_groups(d: &mut Data, app: u32, cmds: &mut Vec<Cmd>) {
    if let std::collections::hash_map::Entry::Vacant(e) = d.groups.entry(app) {
        e.insert(None);
        cmds.push(Cmd::Ws(WsCmd::Groups(app)));
    }
}

/// A plate with a row of mods and arrows, as "Items in the past week". Nothing if the list is empty.
fn shelf(ui: &mut egui::Ui, w: &mut WsUi, d: &mut Data, subs: &HashSet<u64>, (title, note): (&str, &str), k: Key, cmds: &mut Vec<Cmd>) {
    let r = list_of(d, &k, cmds);
    if matches!(&r, Some(Ok(p)) if p.items.is_empty()) || matches!(r, Some(Err(_))) {
        return;
    }
    let app = w.appid;
    pagekit::dark(ui, |ui| {
        let mut all = false;
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.label(egui::RichText::new(title).font(theme::semibold(15.0)).color(egui::Color32::WHITE));
                ui.label(egui::RichText::new(note).size(11.5).color(theme::TEXT2));
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                all = ui.button(tr!("Показать все", "View All")).clicked();
            });
        });
        ui.add_space(6.0);
        match r {
            Some(Ok(p)) => {
                let edge = 24.0;
                let row = ui.available_width() - edge * 2.0;
                let cols = grid_cols(row).0;
                let pages = p.items.len().div_ceil(cols);
                let id = ui.id().with(("ws_shelf", &k));
                let mut page = ui.data(|m| m.get_temp::<usize>(id)).unwrap_or(0).min(pages - 1);
                let top = ui.cursor().min;
                let from = page * cols;
                let mut child = ui.new_child(egui::UiBuilder::new().max_rect(egui::Rect::from_min_size(top + egui::vec2(edge, 0.0), egui::vec2(row, f32::INFINITY))));
                if let Some(id) = grid(&mut child, app, &p.items[from..(from + cols).min(p.items.len())], subs, cmds) {
                    w.open(id);
                }
                let used = child.min_rect();
                ui.allocate_space(egui::vec2(row + edge * 2.0, (used.height() - 14.0).max(0.0)));
                for (left, on) in [(true, page > 0), (false, page + 1 < pages)] {
                    let x = if left { top.x } else { top.x + edge * 2.0 + row - 20.0 };
                    let b = egui::Rect::from_min_size(egui::pos2(x, top.y + (used.height() - 74.0) / 2.0 - 30.0), egui::vec2(20.0, 60.0));
                    let resp = ui.interact(b, id.with(left), egui::Sense::click());
                    let c = if !on { theme::DIM.gamma_multiply(0.5) } else if resp.hovered() { egui::Color32::WHITE } else { theme::TEXT2 };
                    let at = egui::Rect::from_center_size(b.center(), egui::vec2(15.0, 15.0));
                    if left { theme::icon_back(ui.painter(), at, c) } else { theme::icon_forward(ui.painter(), at, c) }
                    if on && resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        page = if left { page - 1 } else { page + 1 };
                        ui.data_mut(|m| m.insert_temp(id, page));
                    }
                }
            }
            _ => {
                crate::spin::spinner(ui);
                ui.add_space(170.0);
            }
        }
        if all {
            w.show_list(k);
        }
    });
    ui.add_space(12.0);
}

/// The home page under the shelf of the week: a list by the chosen order and two more shelves.
fn home(ui: &mut egui::Ui, w: &mut WsUi, d: &mut Data, ws: &WorkshopState, cmds: &mut Vec<Cmd>) {
    let app = w.appid;
    let subs = ws.sub_ids.get(&app).cloned().unwrap_or_default();
    let k = Key { sort: w.home_sort, ..Key::new(app, Kind::Items) };
    let note = match w.home_sort {
        workshop::TREND => tr!("Лучшие по оценкам за три месяца", "Best rated in the past three months"),
        workshop::SUBSCRIBED => tr!("Больше всего подписчиков за все время", "Most subscribers of all time"),
        workshop::UPDATED => tr!("Авторы обновили их недавно", "Recently updated by their creators"),
        workshop::PLAYTIME => tr!("Больше всего времени в игре", "Most time played"),
        _ => tr!("Опубликованы недавно", "Published recently"),
    };
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        for (s, name) in [
            (workshop::TREND, tr!("Популярные", "Most Popular")),
            (workshop::SUBSCRIBED, tr!("По подпискам", "Most Subscribed")),
            (workshop::UPDATED, tr!("Обновленные", "Last Updated")),
            (workshop::NEW, tr!("Новые", "New")),
        ] {
            theme::tab_value(ui, &mut w.home_sort, s, name);
        }
        if d.banners.get(&app).and_then(|b| b.as_ref()).is_some_and(|b| b.playtime) {
            theme::tab_value(ui, &mut w.home_sort, workshop::PLAYTIME, tr!("По времени в игре", "Most Playtime"));
        }
    });
    ui.label(egui::RichText::new(format!("  {note}")).size(11.5).color(theme::WEAK));
    ui.add_space(6.0);
    match list_of(d, &k, cmds) {
        None => {
            crate::spin::spinner(ui);
        }
        Some(Err(e)) => theme::empty(ui, theme::icon_box, tr!("Не удалось загрузить", "Could not load"), &e),
        Some(Ok(p)) if p.items.is_empty() => theme::empty(ui, theme::icon_box, tr!("Модов нет", "No mods"), tr!("У некоторых игр Мастерской нет вовсе.", "Some games have no Workshop at all.")),
        Some(Ok(p)) => {
            rows(ui, w, &p.items[..p.items.len().min(12)], &subs, false, cmds);
            ui.add_space(4.0);
            if ui.button(tr!("Показать все", "View all")).clicked() {
                w.show_list(k);
                return;
            }
        }
    }
    ui.add_space(14.0);
    for (t, k) in [
        ((tr!("Избранное друзей", "Friends' Favorites"), tr!("Моды, которые добавили в избранное ваши друзья", "Items marked as favorites by your friends")), Key { sort: workshop::TOP, special: 2, ..Key::new(app, Kind::Items) }),
        ((tr!("Чаще всего нужны другим модам", "Most Required by Other Items"), tr!("Без них не работают другие моды", "Most popular items that other items require in order to function properly")), Key { sort: workshop::SUBSCRIBED, special: 6, ..Key::new(app, Kind::Items) }),
        ((tr!("Коллекции", "Collections"), tr!("Подборки модов, собранные игроками", "Sets of items put together by players")), Key::new(app, Kind::Collections)),
    ] {
        shelf(ui, w, d, &subs, t, k, cmds);
    }
}

/// Mods as cards in two or three columns. `text` - with the beginning of the description instead of tags.
fn rows(ui: &mut egui::Ui, w: &mut WsUi, items: &[WorkshopItem], subs: &HashSet<u64>, text: bool, cmds: &mut Vec<Cmd>) {
    let gap = 8.0;
    let least = if text { 250.0 } else { 300.0 };
    let cols = ((ui.available_width() + gap) / (least + gap)).floor().clamp(1.0, if text { 3.0 } else { 2.0 }) as usize;
    let cw = (ui.available_width() + gap) / cols as f32 - gap;
    for l in items.chunks(cols) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for it in l {
                match row(ui, it, cw, subs.contains(&it.id), text) {
                    Some(TileAct::Open) => w.open(it.id),
                    Some(TileAct::Subscribe(on)) => cmds.push(Cmd::Social(SocialCmd::WorkshopSubscribe { appid: w.appid, id: it.id, on })),
                    None => {}
                }
            }
        });
    }
}

/// A card: picture, name with the stars at the right, author, then tags with the ratings or a text.
fn row(ui: &mut egui::Ui, it: &WorkshopItem, w: f32, subscribed: bool, text: bool) -> Option<TileAct> {
    let (r, resp) = ui.allocate_exact_size(egui::vec2(w, 78.0), egui::Sense::click());
    if !ui.is_rect_visible(r) {
        return None;
    }
    let mut act = None;
    let hot = resp.contains_pointer();
    let (a, b) = if hot { (theme::BUTTON(), theme::CARD()) } else { (theme::CARD(), egui::Color32::from_black_alpha(90)) };
    theme::gradient_rect(ui.painter(), r, a, b);
    let pic = egui::Rect::from_min_size(r.min, egui::vec2(78.0, 78.0));
    picture(ui, pic, it, 160);
    let x = pic.right() + 10.0;
    let p = ui.painter_at(r);
    let end = r.right() - 8.0;
    let votes = it.votes_up as u64 + it.votes_down as u64;
    let mut name_end = end;
    if votes > 0 {
        stars(&p, egui::pos2(end - 58.0, r.top() + 14.0), it.votes_up as f32 / votes as f32);
        name_end = end - 72.0;
    }
    let g = theme::fit_line(ui, &it.title, theme::semibold(13.5), egui::Color32::WHITE, (name_end - x).max(20.0));
    p.galley(egui::pos2(x, r.top() + 5.0), g, egui::Color32::WHITE);
    if !it.creator_name.is_empty() {
        let g = theme::fit_line(ui, &trf!("от {}", "By {}", it.creator_name), egui::FontId::proportional(11.5), theme::TEXT2, end - x);
        p.galley(egui::pos2(x, r.top() + 24.0), g, theme::TEXT2);
    }
    // "+" to subscribe on hover, a check mark on what is subscribed already.
    let mut low = end;
    if (hot || subscribed) && it.kind == steam::steam_client::WorkshopItemKind::Item {
        let b = egui::Rect::from_min_size(egui::pos2(end - 20.0, r.bottom() - 24.0), egui::vec2(20.0, 20.0));
        if sub_button(ui, b, it.id, subscribed) {
            act = Some(TileAct::Subscribe(!subscribed));
        }
        low = b.left() - 6.0;
    }
    if text {
        let kids = it.children.len();
        let t = crate::util::excerpt(it.short_description.trim(), 240);
        let mut job = egui::text::LayoutJob::simple(crate::richtext::fix(ui, &t), egui::FontId::proportional(11.0), theme::WEAK, (low - x).max(20.0));
        job.wrap.max_rows = if kids > 0 && it.kind == steam::steam_client::WorkshopItemKind::Collection { 1 } else { 2 };
        let g = ui.fonts(|f| f.layout_job(job));
        p.galley(egui::pos2(x, r.top() + 42.0), g, theme::WEAK);
        if kids > 0 && it.kind == steam::steam_client::WorkshopItemKind::Collection {
            p.text(egui::pos2(x, r.bottom() - 11.0), egui::Align2::LEFT_CENTER, trf!("Работ внутри: {kids}", "Contains {kids} items"), egui::FontId::proportional(11.0), theme::TEXT2);
        }
    } else {
        if votes > 0 {
            p.text(egui::pos2(x, r.bottom() - 10.0), egui::Align2::LEFT_CENTER, trf!("оценок: {}", "{} ratings", crate::store::group_digits(votes)), egui::FontId::proportional(11.0), theme::WEAK);
        }
        let (mut tx, y) = (x, r.top() + 50.0);
        for t in it.tags.iter().filter(|t| !t.is_empty()) {
            let g = p.layout_no_wrap(crate::richtext::fix(ui, t), egui::FontId::proportional(10.5), theme::TEXT2);
            let b = egui::Rect::from_min_size(egui::pos2(tx, y - 7.5), egui::vec2(g.size().x + 10.0, 15.0));
            if b.right() > low {
                break;
            }
            p.rect_filled(b, 2.0, theme::SELECTED());
            p.galley(b.center() - g.size() / 2.0, g, theme::TEXT2);
            tx = b.right() + 4.0;
        }
    }
    if act.is_none() && hover(resp.on_hover_cursor(egui::CursorIcon::PointingHand), it).clicked() {
        act = Some(TileAct::Open);
    }
    act
}

/// The square button over a mod: a green check mark if subscribed, "+" otherwise. True - pressed.
fn sub_button(ui: &mut egui::Ui, b: egui::Rect, id: u64, subscribed: bool) -> bool {
    let br = ui.interact(b, ui.id().with(("ws_sub", id)), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
    let p = ui.painter();
    p.rect_filled(b, 2.0, if subscribed || br.hovered() { theme::PLAY } else { theme::PLAY_DARK });
    let (c, k) = (b.center(), b.width() / 28.0);
    let s = egui::Stroke::new(2.0_f32, egui::Color32::WHITE);
    let l = |a: (f32, f32), b: (f32, f32)| p.line_segment([c + egui::vec2(a.0, a.1) * k, c + egui::vec2(b.0, b.1) * k], s);
    if subscribed {
        l((-6.0, 0.0), (-2.0, 4.5));
        l((-2.0, 4.5), (6.5, -5.0));
    } else {
        l((-6.0, 0.0), (6.0, 0.0));
        l((0.0, -6.0), (0.0, 6.0));
    }
    br.on_hover_text(if subscribed { tr!("Отписаться", "Unsubscribe") } else { tr!("Подписаться (Steam скачает мод при запуске игры)", "Subscribe (Steam downloads the mod when the game starts)") }).clicked()
}

/// The preview of a mod: the whole picture in the square.
fn picture(ui: &mut egui::Ui, r: egui::Rect, it: &WorkshopItem, px: u32) {
    ui.painter().rect_filled(r, 2.0, egui::Color32::from_rgb(16, 20, 26));
    if !it.preview_url.is_empty() {
        let img = egui::Image::new(crate::richtext::ugc_small(&it.preview_url, px)).max_size(r.size()).maintain_aspect_ratio(true);
        // Drawn without moving the cursor: the rows stand side by side.
        let size = img.load_and_calc_size(ui, r.size()).unwrap_or(r.size());
        theme::QuietImage::paint_quiet(&img, ui, egui::Rect::from_center_size(r.center(), size));
    }
}

/// The card of a mod under the mouse: the beginning of its text, dates, tags.
fn hover(resp: egui::Response, it: &WorkshopItem) -> egui::Response {
    resp.on_hover_ui(|ui| {
        ui.set_max_width(300.0);
        ui.label(egui::RichText::new(crate::richtext::fix(ui, &it.title)).font(theme::semibold(13.5)).color(egui::Color32::WHITE));
        let text = crate::util::excerpt(it.short_description.trim(), 320);
        if !text.is_empty() {
            ui.label(egui::RichText::new(crate::richtext::fix(ui, &text)).size(12.0).color(theme::TEXT2));
        }
        if it.time_created > 0 {
            ui.label(egui::RichText::new(trf!("Опубликован: {}", "Posted: {}", fmt_date(it.time_created as u64))).size(11.5).color(theme::WEAK));
        }
        if it.time_updated > it.time_created {
            ui.label(egui::RichText::new(trf!("Обновлен: {}", "Updated: {}", fmt_date(it.time_updated as u64))).size(11.5).color(theme::WEAK));
        }
        let tags = it.tags.iter().filter(|t| !t.is_empty()).cloned().collect::<Vec<_>>().join(", ");
        if !tags.is_empty() {
            ui.label(egui::RichText::new(trf!("Метки: {tags}", "Tags: {tags}")).size(11.5).color(theme::WEAK));
        }
    })
}

/// Columns and the width of a tile.
fn grid_cols(width: f32) -> (usize, f32) {
    let (gap, avail) = (14.0, width - 4.0);
    let cols = (((avail + gap) / (170.0 + gap)).floor() as usize).max(1);
    (cols, ((avail - gap * (cols - 1) as f32) / cols as f32).min(230.0))
}

/// Mods as tiles, as in the Steam Workshop: the whole square image (on a dark background), under it
/// the name on two lines, the author and the stars; subscribing - a "+" on the image on hover.
/// Returns the mod that was clicked.
pub fn grid(ui: &mut egui::Ui, appid: u32, items: &[WorkshopItem], subs: &HashSet<u64>, cmds: &mut Vec<Cmd>) -> Option<u64> {
    let mut open = None;
    let gap = 14.0;
    let (cols, tile_w) = grid_cols(ui.available_width());
    for row in items.chunks(cols) {
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for it in row {
                match tile(ui, it, tile_w, subs.contains(&it.id)) {
                    Some(TileAct::Open) => open = Some(it.id),
                    Some(TileAct::Subscribe(on)) => cmds.push(Cmd::Social(SocialCmd::WorkshopSubscribe { appid, id: it.id, on })),
                    None => {}
                }
            }
        });
        ui.add_space(gap);
    }
    open
}

enum TileAct {
    Open,
    Subscribe(bool),
}

/// Mod tile: the whole image, name, stars and subscribers. Click - the mod page.
fn tile(ui: &mut egui::Ui, it: &WorkshopItem, w: f32, subscribed: bool) -> Option<TileAct> {
    let mut act = None;
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, w + 74.0), egui::Sense::click());
    if !ui.is_rect_visible(rect) {
        return None;
    }
    let hovered = resp.hovered();
    let img_rect = egui::Rect::from_min_size(rect.min, egui::vec2(w, w));
    let p = ui.painter_at(rect);
    picture(ui, img_rect, it, 400);
    if hovered {
        p.rect_stroke(img_rect, 3.0, egui::Stroke::new(2.0_f32, theme::ACCENT()));
    }
    if subscribed || hovered || resp.contains_pointer() {
        let b = egui::Rect::from_min_size(egui::pos2(img_rect.right() - 32.0, img_rect.top() + 6.0), egui::vec2(26.0, 26.0));
        if sub_button(ui, b, it.id, subscribed) {
            act = Some(TileAct::Subscribe(!subscribed));
        }
    }
    // Name (up to two lines).
    let title = crate::richtext::fix(ui, &it.title);
    let mut job = egui::text::LayoutJob::simple(title, egui::FontId::proportional(13.5), egui::Color32::WHITE, w);
    job.wrap.max_rows = 2;
    let galley = ui.fonts(|f| f.layout_job(job));
    let ty = img_rect.bottom() + 5.0;
    let th = galley.size().y;
    p.galley(egui::pos2(rect.left(), ty), galley, egui::Color32::WHITE);
    // Star rating and subscribers.
    let votes = it.votes_up + it.votes_down;
    let by = if it.creator_name.is_empty() { String::new() } else { trf!("от {}", "by {}", crate::richtext::fix(ui, &it.creator_name)) };
    p.text(egui::pos2(rect.left(), ty + th.max(17.0) + 9.0), egui::Align2::LEFT_CENTER, by, egui::FontId::proportional(11.5), theme::WEAK);
    let sy = ty + th.max(17.0) + 25.0;
    if votes > 0 {
        let share = it.votes_up as f32 / votes as f32;
        stars(&p, egui::pos2(rect.left() + 6.0, sy), share);
    }
    if it.subscriptions > 0 {
        p.text(
            egui::pos2(rect.right(), sy),
            egui::Align2::RIGHT_CENTER,
            crate::store::group_digits(it.subscriptions as u64),
            egui::FontId::proportional(11.5),
            theme::WEAK,
        );
    }
    if act.is_none() && hover(resp.on_hover_cursor(egui::CursorIcon::PointingHand), it).clicked() {
        act = Some(TileAct::Open);
    }
    act
}

/// Five stars filled by the share of positive votes (like the Steam Workshop rating).
pub fn stars(p: &egui::Painter, left_center: egui::Pos2, share: f32) {
    let filled = (share * 5.0).round() as usize;
    for i in 0..5 {
        let c = left_center + egui::vec2(i as f32 * 13.0, 0.0);
        let pts: Vec<egui::Pos2> = (0..10)
            .map(|k| {
                let a = std::f32::consts::PI * (k as f32) / 5.0 - std::f32::consts::FRAC_PI_2;
                let r = if k % 2 == 0 { 5.5 } else { 2.4 };
                c + egui::vec2(a.cos() * r, a.sin() * r)
            })
            .collect();
        let col = if i < filled { theme::ACCENT() } else { theme::BUTTON() };
        // A star is not convex: draw it as a fan of triangles from the center.
        let mut mesh = egui::Mesh::default();
        mesh.colored_vertex(c, col);
        for pt in &pts {
            mesh.colored_vertex(*pt, col);
        }
        for k in 0..10u32 {
            mesh.add_triangle(0, 1 + k, 1 + (k + 1) % 10);
        }
        p.add(egui::Shape::mesh(mesh));
    }
}

/// A game with a Workshop: one of its mods, the game's picture over it, the number of items.
fn shop_tile(ui: &mut egui::Ui, s: &workshop::Shop, w: f32) -> bool {
    let (ph, gh) = (w * 0.62, w * 0.78 * 69.0 / 184.0);
    let (r, resp) = ui.allocate_exact_size(egui::vec2(w, ph + gh * 0.5 + 24.0), egui::Sense::click());
    if !ui.is_rect_visible(r) {
        return false;
    }
    let hot = resp.hovered();
    ui.painter().rect_filled(r, 2.0, egui::Color32::from_black_alpha(if hot { 150 } else { 90 }));
    let pic = egui::Rect::from_min_size(r.min + egui::vec2(5.0, 5.0), egui::vec2(w - 10.0, ph - 5.0));
    if s.item.is_empty() {
        ui.painter().rect_filled(pic, 0.0, theme::TRACK);
    } else {
        // The middle of the picture fills the frame.
        let img = egui::Image::new(s.item.as_str());
        let own = img.load_and_calc_size(ui, egui::vec2(f32::INFINITY, f32::INFINITY)).unwrap_or(pic.size());
        let k = (own.x / pic.width()).min(own.y / pic.height()).max(0.01);
        let part = egui::vec2(pic.width() * k / own.x.max(1.0), pic.height() * k / own.y.max(1.0));
        let uv = egui::Rect::from_center_size(egui::pos2(0.5, 0.5), part.min(egui::vec2(1.0, 1.0)));
        theme::QuietImage::paint_quiet(&img.uv(uv), ui, pic);
    }
    let logo = egui::Rect::from_min_size(egui::pos2(r.center().x - w * 0.39, pic.bottom() - gh * 0.5), egui::vec2(w * 0.78, gh));
    ui.painter().rect_filled(logo.expand(2.0), 1.0, egui::Color32::from_black_alpha(170));
    theme::game_pic(ui, logo, &s.picture, &s.name);
    if s.new {
        let b = egui::Rect::from_min_size(pic.min, egui::vec2(48.0, 17.0));
        ui.painter().rect_filled(b, 0.0, theme::ACCENT());
        ui.painter().text(b.center(), egui::Align2::CENTER_CENTER, tr!("НОВАЯ", "NEW"), theme::semibold(10.5), egui::Color32::WHITE);
    }
    let t = trf!("Работ: {}", "{} items", crate::store::group_digits(s.items));
    ui.painter().text(egui::pos2(r.center().x, r.bottom() - 11.0), egui::Align2::CENTER_CENTER, t, egui::FontId::proportional(12.0), if hot { egui::Color32::WHITE } else { theme::TEXT2 });
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(&s.name).clicked()
}

/// The band of the Workshop home page: a drawing on blue squared paper.
fn blueprint(ui: &egui::Ui, r: egui::Rect) {
    let p = ui.painter_at(r);
    theme::gradient_rect(&p, r, pagekit::slate_color(1.0), theme::lerp_color(theme::BG(), egui::Color32::from_rgb(52, 98, 160), 0.8));
    let s = egui::Stroke::new(1.0_f32, egui::Color32::from_white_alpha(10));
    let mut x = r.left();
    while x < r.right() {
        p.vline(x, r.y_range(), s);
        x += 14.5;
    }
    let mut y = r.top();
    while y < r.bottom() {
        p.hline(r.x_range(), y, s);
        y += 14.5;
    }
    let ink = egui::Stroke::new(1.5_f32, egui::Color32::from_rgba_unmultiplied(170, 205, 245, 70));
    for (dx, rad) in [(80.0, 44.0), (80.0, 30.0), (80.0, 9.0), (170.0, 20.0), (170.0, 6.0)] {
        p.circle_stroke(egui::pos2(r.right() - dx, r.center().y + 8.0), rad, ink);
    }
    p.line_segment([egui::pos2(r.right() - 80.0, r.center().y - 1.0), egui::pos2(r.right() - 170.0, r.center().y + 2.0)], ink);
    p.line_segment([egui::pos2(r.right() - 80.0, r.center().y + 17.0), egui::pos2(r.right() - 170.0, r.center().y + 14.0)], ink);
    let left = r.left() + ((r.width() - 1060.0) / 2.0).max(14.0);
    theme::icon_box(&p, egui::Rect::from_center_size(egui::pos2(left + 13.0, r.center().y), egui::vec2(24.0, 24.0)), egui::Color32::WHITE);
    p.text(egui::pos2(left + 36.0, r.center().y), egui::Align2::LEFT_CENTER, tr!("МАСТЕРСКАЯ", "WORKSHOP"), theme::semibold(22.0), egui::Color32::WHITE);
}

impl crate::LauncherApp {
    /// Open the game's Workshop: in the main window or (detached) in a separate one.
    pub(crate) fn open_workshop(&mut self, appid: u32, name: String, detached: bool) {
        // Opened again - from its home page.
        self.ws_ui.list = None;
        self.ws_ui.item = None;
        self.ws_ui.back.clear();
        self.ws_open = Some((appid, name));
        self.ws_detached = detached;
        if !detached {
            self.view = crate::View::Workshop;
        }
    }

    /// The list of all workshops.
    pub(crate) fn open_workshops(&mut self) {
        self.close_extras(crate::View::Workshop);
        self.ws_open = None;
        self.ws_detached = false;
        self.view = crate::View::Workshop;
    }

    /// The page of a Workshop (both in the main window and in the separate one).
    pub(crate) fn workshop_contents(&mut self, ui: &mut egui::Ui, net: &net::NetState) {
        let Some((appid, name)) = self.ws_open.clone() else {
            self.workshops_contents(ui, net);
            return;
        };
        let mut cmds = Vec::new();
        self.ws_ui.ensure(appid, &mut cmds);
        let mut go = None;
        let mut talk = false;
        theme::centered(ui, 1160.0, |ui| {
            go = pagekit::hub_head(ui, &name, crate::community::WORKSHOP);
            // The tab of the open Workshop leads to its home page.
            if matches!(go, Some(pagekit::HubGo::Tab(crate::community::WORKSHOP))) {
                go = None;
                self.ws_ui.home();
            }
            if let Some(e) = &net.workshop.locked().error {
                ui.colored_label(theme::ERROR, e);
            }
        });
        let key = (self.ws_ui.item, self.ws_ui.list.clone());
        egui::ScrollArea::vertical().id_salt(("ws", &key)).auto_shrink([false, false]).show(ui, |ui| {
            let ws = net.workshop.locked();
            let w = &mut self.ws_ui;
            let d = &mut *net.ws.locked();
            ask_groups(d, appid, &mut cmds);
            theme::centered(ui, if w.item.is_some() { 1060.0 } else { 1160.0 }, |ui| {
                if let Some(id) = w.item {
                    let list = w.list.as_ref().map_or("", |k| kind_name(k.kind));
                    let title = ws.details.get(&id).and_then(|r| r.as_ref().ok()).map_or(String::new(), |i| i.item.title.clone());
                    let mut parts = vec![tr!("Мастерская", "Workshop")];
                    parts.extend(w.back.last().map(|_| tr!("Назад", "Back")).or((!list.is_empty()).then_some(list)));
                    parts.push(&title);
                    match pagekit::crumbs(ui, &parts) {
                        Some(0) => w.home(),
                        Some(_) => w.step_back(),
                        None => {}
                    }
                    let groups = d.groups.get(&appid).and_then(|g| g.as_deref());
                    crate::modpage::page(ui, id, w, &ws, groups, net, &mut cmds);
                    return;
                }
                banner(ui, d, appid);
                egui::Frame::none().fill(egui::Color32::from_black_alpha(120)).inner_margin(egui::Margin::symmetric(8.0, 3.0)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    talk = menu(ui, w);
                });
                ui.add_space(10.0);
                let subs = ws.sub_ids.get(&appid).cloned().unwrap_or_default();
                if w.list.is_none() {
                    shelf(ui, w, d, &subs, (tr!("Моды", "Items"), tr!("За последнюю неделю", "In the past week")), Key { days: 7, ..Key::new(appid, Kind::Items) }, &mut cmds);
                }
                if w.list.is_some() {
                    list_head(ui, w, d);
                }
                let full = ui.available_width();
                let side = 200.0;
                let main = |ui: &mut egui::Ui, w: &mut WsUi, d: &mut Data, cmds: &mut Vec<Cmd>| {
                    if w.list.is_some() { list_page(ui, w, d, &ws, cmds) } else { home(ui, w, d, &ws, cmds) }
                };
                let own = w.list.as_ref().is_some_and(|k| !matches!(k.kind, Kind::Items | Kind::Collections));
                if own {
                    main(ui, w, d, &mut cmds);
                } else if full > 680.0 {
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = 16.0;
                        ui.vertical(|ui| {
                            ui.set_width(side);
                            ui.spacing_mut().item_spacing.x = 8.0;
                            filters(ui, w, d);
                        });
                        ui.vertical(|ui| {
                            ui.set_width(full - side - 16.0);
                            ui.spacing_mut().item_spacing.x = 8.0;
                            main(ui, w, d, &mut cmds);
                        });
                    });
                } else {
                    egui::CollapsingHeader::new(tr!("Поиск и метки", "Search and tags")).id_salt("ws_filters").show(ui, |ui| filters(ui, w, d));
                    ui.add_space(6.0);
                    main(ui, w, d, &mut cmds);
                }
                ui.add_space(16.0);
            });
        });
        for c in cmds {
            let _ = self.tx.send(c);
        }
        if talk {
            go = Some(pagekit::HubGo::Tab(0));
        }
        if let Some(g) = go {
            self.hub_go(appid, name, g);
        }
    }

    /// "Create, discover, and download content for your game": all workshops of Steam.
    fn workshops_contents(&mut self, ui: &mut egui::Ui, net: &net::NetState) {
        let mut open = None;
        egui::ScrollArea::vertical().id_salt("workshops").auto_shrink([false, false]).show(ui, |ui| {
            // The blueprint band across the page.
            let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 58.0), egui::Sense::hover());
            blueprint(ui, r);
            theme::centered(ui, 1060.0, |ui| {
                ui.add_space(12.0);
                ui.label(egui::RichText::new(tr!("Создавайте, находите и скачивайте моды для своих игр", "Create, discover, and download content for your game")).size(21.0).color(egui::Color32::WHITE));
                ui.label(egui::RichText::new(tr!("Моды, карты и предметы, сделанные игроками.", "Start browsing below to find player-created content for your games.")).size(12.5).color(theme::WEAK));
                ui.add_space(10.0);
                pagekit::slate(ui, |ui| {
                    self.hub_shortcuts(ui, net, crate::community::WORKSHOP);
                    self.shops(ui, net, &mut open);
                });
                ui.add_space(16.0);
            });
        });
        if let Some((id, name)) = open {
            self.open_workshop(id, name, false);
        }
    }

    /// The block "Browse All Workshops": tiles, the orders on the right.
    fn shops(&mut self, ui: &mut egui::Ui, net: &net::NetState, open: &mut Option<(u32, String)>) {
        let u = &mut self.shops_ui;
        ui.label(egui::RichText::new(tr!("Все мастерские", "Browse All Workshops")).size(17.0).color(egui::Color32::WHITE));
        ui.add_space(6.0);
        let orders = [
            ("MostRecent", tr!("Недавние", "Most Recent")),
            ("Alphabetical", tr!("По алфавиту", "Alphabetical")),
            ("MyRecentPlaytime", tr!("Недавно запущенные", "Recently Played")),
            ("Owned", tr!("Ваши игры", "Your Games")),
            ("RecentlyVisited", tr!("Недавно просмотренные", "Recently Visited")),
        ];
        let before = u.sort;
        let side = if ui.available_width() > 620.0 { 180.0 } else { 0.0 };
        let main = ui.available_width() - side - if side > 0.0 { 12.0 } else { 0.0 };
        if side == 0.0 {
            ui.horizontal_wrapped(|ui| {
                for (s, name) in orders {
                    theme::tab_value(ui, &mut u.sort, s, name);
                }
            });
        }
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            ui.vertical(|ui| {
                ui.set_width(main);
                ui.spacing_mut().item_spacing.x = 8.0;
                let key = (u.sort.to_string(), u.page);
                let mut d = net.ws.locked();
                match d.shops.get(&key) {
                    None => {
                        if net.account.is_some() {
                            let _ = self.tx.send(Cmd::Ws(WsCmd::Shops(key.0.clone(), key.1)));
                            d.shops.insert(key, None);
                        }
                    }
                    Some(None) => {
                        crate::spin::spinner(ui);
                        ui.add_space(200.0);
                    }
                    Some(Some(Err(e))) => {
                        ui.label(trf!("Не удалось загрузить: {e}", "Could not load: {e}"));
                    }
                    Some(Some(Ok((list, total)))) => {
                        if list.is_empty() {
                            theme::empty(ui, theme::icon_box, tr!("Здесь пусто", "Nothing here"), tr!("Попробуйте другой порядок.", "Try another order."));
                        }
                        let gap = 10.0;
                        let cols = if ui.available_width() > 560.0 { 4 } else { 2 };
                        let w = (ui.available_width() + gap) / cols as f32 - gap;
                        for l in list.chunks(cols) {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = gap;
                                for s in l {
                                    if shop_tile(ui, s, w) {
                                        *open = Some((s.app, s.name.clone()));
                                    }
                                }
                            });
                            ui.add_space(4.0);
                        }
                        let first = (u.page - 1) * workshop::SHOPS_PAGE;
                        ui.label(egui::RichText::new(trf!("{}-{} из {}", "Showing {}-{} of {}", first + 1, first + list.len() as u32, crate::store::group_digits((*total).into()))).size(11.5).color(theme::TEXT2));
                        if let Some(n) = theme::pager(ui, egui::Align::Center, u.page - 1, total.div_ceil(workshop::SHOPS_PAGE)) {
                            u.page = n + 1;
                        }
                    }
                }
            });
            if side > 0.0 {
                ui.vertical(|ui| {
                    ui.set_width(side);
                    pagekit::side_title(ui, tr!("Порядок", "Sort workshops"));
                    ui.spacing_mut().item_spacing.y = 2.0;
                    for (s, name) in orders {
                        if pagekit::side_row(ui, u.sort == s, name, "").clicked() {
                            u.sort = s;
                        }
                    }
                });
            }
        });
        if before != u.sort {
            u.page = 1;
        }
    }

    /// The Workshop in a separate window (opened with Ctrl).
    pub(crate) fn workshop_window(&mut self, ctx: &egui::Context, net: &net::NetState) {
        if !self.ws_detached {
            return;
        }
        let Some((_, name)) = self.ws_open.clone() else { return };
        let closed = ctx.show_viewport_immediate(
            egui::ViewportId::from_hash_of("vaporust_workshop"),
            egui::ViewportBuilder::default()
                .with_title(trf!("Мастерская: {name} - Vaporust", "Workshop: {name} - Vaporust"))
                .with_inner_size([720.0, 560.0])
                .with_min_inner_size([480.0, 320.0])
                .with_icon(crate::icons::icon(crate::icons::Kind::Launcher))
                .with_decorations(crate::winframe::system()),
            |ctx, _| {
                crate::winframe::title_bar_auto(ctx);
                egui::CentralPanel::default().show(ctx, |ui| self.workshop_contents(ui, net));
                ctx.input(|i| i.viewport().close_requested())
            },
        );
        if closed {
            self.ws_open = None;
            self.ws_detached = false;
        }
    }
}

/// Subscribed mods with "enabled" checkboxes (properties tab). An unchecked box = unsubscribe;
/// the mod stays in the list while the window is open so it can be turned back on.
pub fn subscriptions(ui: &mut egui::Ui, appid: u32, ws: &WorkshopState, cmds: &mut Vec<Cmd>) {
    let subs = ws.sub_ids.get(&appid).cloned().unwrap_or_default();
    ui.weak(tr!("Включенные моды Steam скачает и обновит при следующем запуске игры. Найти новые - на странице игры в библиотеке.", "Steam downloads and updates the enabled mods the next time the game starts. Find new ones on the game page in the library."));
    if let Some(e) = &ws.error {
        ui.colored_label(theme::ERROR, e);
    }
    match ws.subscribed.get(&appid) {
        None => {
            crate::spin::spinner(ui);
        }
        Some(Err(_)) => {
            ui.weak(tr!("У этой игры нет Мастерской.", "This game has no Workshop."));
        }
        Some(Ok(list)) if list.is_empty() => {
            ui.weak(tr!("Подписанных модов нет.", "No subscribed mods."));
        }
        Some(Ok(list)) => {
            ui.label(trf!("Включено модов: {} из {}", "Mods enabled: {} of {}", list.iter().filter(|i| subs.contains(&i.id)).count(), list.len()));
            ui.separator();
            for it in list {
                ui.horizontal_wrapped(|ui| {
                    let mut on = subs.contains(&it.id);
                    if theme::switch(ui, true, &mut on, "").changed() {
                        cmds.push(Cmd::Social(SocialCmd::WorkshopSubscribe { appid, id: it.id, on }));
                    }
                    item_info(ui, it);
                });
            }
        }
    }
}
