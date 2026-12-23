//! Steam Workshop in the UI, as on the site: the list of all workshops, the home page of a game's
//! Workshop (the best of the week, categories, own items), the list with filters, and enabling or
//! disabling subscribed mods (in the "Workshop" tab of game properties).
//! Steam itself downloads and updates the mods when the game launches.

use crate::net::{self, Cmd};
use crate::social::{SocialCmd, WorkshopState};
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
fn filters(ui: &mut egui::Ui, w: &mut WsUi, d: &mut Data, cmds: &mut Vec<Cmd>) {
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
        if !k.tags.is_empty() || !k.not.is_empty() || k.special > 0 || !k.text.is_empty() {
            ui.add_space(2.0);
            if theme::text_link(ui, tr!("Сбросить отбор", "Clear filters")).clicked() {
                *k = Key { sort: k.sort, days: k.days, ..Key::new(k.app, k.kind) };
                w.typed.clear();
            }
        }
        ui.add_space(8.0);
    }
    let groups = match d.groups.get(&w.appid) {
        None => {
            d.groups.insert(w.appid, None);
            cmds.push(Cmd::Ws(WsCmd::Groups(w.appid)));
            return;
        }
        Some(None) => {
            crate::spin::spinner(ui);
            return;
        }
        Some(Some(g)) => g.clone(),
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

/// A list with its order, period, pages.
fn list_page(ui: &mut egui::Ui, w: &mut WsUi, d: &mut Data, ws: &WorkshopState, cmds: &mut Vec<Cmd>) {
    let Some(mut k) = w.list.clone() else { return };
    let r = list_of(d, &k, cmds);
    let subs = ws.sub_ids.get(&w.appid).cloned().unwrap_or_default();
    let search = matches!(k.kind, Kind::Items | Kind::Collections);
    ui.horizontal(|ui| {
        let title = match k.kind {
            Kind::Items => tr!("Моды", "Items"),
            Kind::Collections => tr!("Коллекции", "Collections"),
            other => own().iter().find(|o| o.0 == other).map_or("", |o| o.1),
        };
        ui.label(egui::RichText::new(title).font(theme::semibold(16.0)).color(egui::Color32::WHITE));
        if let Some(Ok(p)) = &r {
            ui.label(egui::RichText::new(crate::store::group_digits(p.total.into())).size(12.5).color(theme::WEAK));
        }
        if !search {
            return;
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if !k.text.is_empty() {
                // Steam orders the results of a text search itself.
                ui.label(egui::RichText::new(tr!("по совпадению", "by relevance")).size(12.0).color(theme::WEAK));
                return;
            }
            let was = (k.sort, k.days);
            if k.sort == workshop::TREND {
                egui::ComboBox::from_id_salt("ws_days").width(130.0).selected_text(periods().iter().find(|s| s.0 == k.days).map_or("", |s| s.1)).show_ui(ui, |ui| {
                    for (v, l) in periods() {
                        ui.selectable_value(&mut k.days, v, l);
                    }
                });
            }
            egui::ComboBox::from_id_salt("ws_sort").width(160.0).selected_text(sorts().iter().find(|s| s.0 == k.sort).map_or("", |s| s.1)).show_ui(ui, |ui| {
                for (v, l) in sorts() {
                    ui.selectable_value(&mut k.sort, v, l);
                }
            });
            if was != (k.sort, k.days) {
                k.page = 1;
            }
        });
    });
    ui.add_space(6.0);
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
            if let Some(id) = grid(ui, w.appid, &p.items, &subs, cmds) {
                w.open(id);
            }
            if let Some(n) = theme::pager(ui, egui::Align::Center, k.page - 1, p.total.div_ceil(workshop::PAGE)) {
                k.page = n + 1;
            }
            ui.add_space(12.0);
        }
    }
    w.list = Some(k);
}

/// The home page: the best of the week, then a list by the chosen order, own items on top of it.
fn home(ui: &mut egui::Ui, w: &mut WsUi, d: &mut Data, ws: &WorkshopState, cmds: &mut Vec<Cmd>) {
    let app = w.appid;
    let subs = ws.sub_ids.get(&app).cloned().unwrap_or_default();
    let mut go = None;
    let mut shelf = |ui: &mut egui::Ui, w: &mut WsUi, d: &mut Data, title: &str, k: Key| {
        let r = list_of(d, &k, cmds);
        if matches!(&r, Some(Ok(p)) if p.items.is_empty()) || matches!(r, Some(Err(_))) {
            return;
        }
        ui.horizontal(|ui| {
            theme::caps_title(ui, title, None);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if theme::text_link(ui, tr!("Показать все", "View all")).clicked() {
                    go = Some(k.clone());
                }
            });
        });
        ui.add_space(4.0);
        match r {
            Some(Ok(p)) => {
                let cols = grid_cols(ui.available_width()).0;
                if let Some(id) = grid(ui, app, &p.items[..p.items.len().min(cols)], &subs, cmds) {
                    w.open(id);
                }
            }
            _ => {
                crate::spin::spinner(ui);
                ui.add_space(120.0);
            }
        }
    };
    shelf(ui, w, d, tr!("Моды за последнюю неделю", "Items in the past week"), Key { days: 7, ..Key::new(app, Kind::Items) });
    ui.horizontal_wrapped(|ui| {
        for (s, name) in sorts().into_iter().filter(|s| s.0 != workshop::TOP) {
            theme::tab_value(ui, &mut w.home_sort, s, name);
        }
    });
    ui.add_space(6.0);
    let k = Key { sort: w.home_sort, ..Key::new(app, Kind::Items) };
    match list_of(d, &k, cmds) {
        None => {
            crate::spin::spinner(ui);
        }
        Some(Err(e)) => theme::empty(ui, theme::icon_box, tr!("Не удалось загрузить", "Could not load"), &e),
        Some(Ok(p)) if p.items.is_empty() => theme::empty(ui, theme::icon_box, tr!("Модов нет", "No mods"), tr!("У некоторых игр Мастерской нет вовсе.", "Some games have no Workshop at all.")),
        Some(Ok(p)) => {
            let cols = if ui.available_width() > 620.0 { 2 } else { 1 };
            let gap = 8.0;
            let cw = (ui.available_width() + gap) / cols as f32 - gap;
            for l in p.items[..p.items.len().min(10)].chunks(cols) {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    for it in l {
                        if row(ui, it, cw, subs.contains(&it.id)) {
                            w.open(it.id);
                        }
                    }
                });
            }
            ui.add_space(4.0);
            if ui.button(tr!("Показать все", "View all")).clicked() {
                go = Some(k);
            }
        }
    }
    ui.add_space(12.0);
    let mut shelf = |ui: &mut egui::Ui, w: &mut WsUi, d: &mut Data, title: &str, k: Key| {
        let r = list_of(d, &k, cmds);
        let Some(Ok(p)) = r else { return };
        if p.items.is_empty() {
            return;
        }
        ui.horizontal(|ui| {
            theme::caps_title(ui, title, None);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if theme::text_link(ui, tr!("Показать все", "View all")).clicked() {
                    go = Some(k.clone());
                }
            });
        });
        ui.add_space(4.0);
        let cols = grid_cols(ui.available_width()).0;
        if let Some(id) = grid(ui, app, &p.items[..p.items.len().min(cols)], &subs, cmds) {
            w.open(id);
        }
    };
    shelf(ui, w, d, tr!("Избранное друзей", "Friends' favorites"), Key { sort: workshop::TOP, special: 2, ..Key::new(app, Kind::Items) });
    shelf(ui, w, d, tr!("Чаще всего нужны другим модам", "Most required by other items"), Key { sort: workshop::SUBSCRIBED, special: 6, ..Key::new(app, Kind::Items) });
    shelf(ui, w, d, tr!("Коллекции", "Collections"), Key::new(app, Kind::Collections));
    if let Some(k) = go {
        w.show_list(k);
    }
}

/// A line of the home page: picture, name, author, tags, rating.
fn row(ui: &mut egui::Ui, it: &WorkshopItem, w: f32, subscribed: bool) -> bool {
    let (r, resp) = ui.allocate_exact_size(egui::vec2(w, 76.0), egui::Sense::click());
    if !ui.is_rect_visible(r) {
        return false;
    }
    ui.painter().rect_filled(r, 2.0, if resp.hovered() { theme::BUTTON() } else { theme::CARD() });
    let pic = egui::Rect::from_min_size(r.min + egui::vec2(4.0, 4.0), egui::vec2(68.0, 68.0));
    picture(ui, pic, it, 160);
    let x = pic.right() + 10.0;
    let p = ui.painter_at(r.shrink(4.0));
    let line = |t: &str, f: egui::FontId, c: egui::Color32, w: f32| {
        let mut j = egui::text::LayoutJob::simple_singleline(crate::richtext::fix(ui, t), f, c);
        j.wrap = egui::text::TextWrapping::truncate_at_width(w.max(20.0));
        p.layout_job(j)
    };
    let room = r.right() - x - 10.0;
    p.galley(egui::pos2(x, r.top() + 7.0), line(&it.title, theme::semibold(13.5), egui::Color32::WHITE, room), egui::Color32::WHITE);
    if !it.creator_name.is_empty() {
        p.galley(egui::pos2(x, r.top() + 27.0), line(&trf!("от {}", "by {}", it.creator_name), egui::FontId::proportional(11.5), theme::WEAK, room), theme::WEAK);
    }
    let y = r.bottom() - 15.0;
    let votes = it.votes_up + it.votes_down;
    let mut tx = x;
    if votes > 0 {
        stars(&p, egui::pos2(x + 6.0, y), it.votes_up as f32 / votes as f32);
        tx = p.text(egui::pos2(x + 72.0, y), egui::Align2::LEFT_CENTER, crate::store::group_digits(votes.into()), egui::FontId::proportional(11.0), theme::DIM).right() + 10.0;
    }
    let end = if subscribed { p.text(egui::pos2(r.right() - 8.0, y), egui::Align2::RIGHT_CENTER, tr!("вы подписаны", "subscribed"), egui::FontId::proportional(11.0), theme::PLAY_TEXT).left() - 8.0 } else { r.right() - 8.0 };
    for t in it.tags.iter().filter(|t| !t.is_empty()) {
        let g = p.layout_no_wrap(crate::richtext::fix(ui, t), egui::FontId::proportional(10.5), theme::TEXT2);
        let b = egui::Rect::from_min_size(egui::pos2(tx, y - 8.0), egui::vec2(g.size().x + 10.0, 16.0));
        if b.right() > end {
            break;
        }
        p.rect_filled(b, 2.0, theme::SELECTED());
        p.galley(b.center() - g.size() / 2.0, g, theme::TEXT2);
        tx = b.right() + 4.0;
    }
    hover(resp.on_hover_cursor(egui::CursorIcon::PointingHand), it).clicked()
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
    // Subscription: a green check mark if subscribed; "+" on hover.
    if subscribed || hovered {
        let b = egui::Rect::from_min_size(egui::pos2(img_rect.right() - 34.0, img_rect.top() + 6.0), egui::vec2(28.0, 28.0));
        let br = ui.interact(b, ui.id().with(("ws_sub", it.id)), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        let fill = if subscribed { theme::PLAY } else if br.hovered() { theme::ACCENT() } else { egui::Color32::from_rgba_unmultiplied(20, 26, 34, 220) };
        p.rect_filled(b, 4.0, fill);
        let c = b.center();
        let s = egui::Stroke::new(2.2_f32, egui::Color32::WHITE);
        if subscribed {
            p.line_segment([c + egui::vec2(-6.0, 0.0), c + egui::vec2(-2.0, 4.5)], s);
            p.line_segment([c + egui::vec2(-2.0, 4.5), c + egui::vec2(6.5, -5.0)], s);
        } else {
            p.line_segment([c + egui::vec2(-6.0, 0.0), c + egui::vec2(6.0, 0.0)], s);
            p.line_segment([c + egui::vec2(0.0, -6.0), c + egui::vec2(0.0, 6.0)], s);
        }
        let br = br.on_hover_text(if subscribed { tr!("Отписаться", "Unsubscribe") } else { tr!("Подписаться (Steam скачает мод при запуске игры)", "Subscribe (Steam downloads the mod when the game starts)") });
        if br.clicked() {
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
        let col = if i < filled { egui::Color32::from_rgb(230, 190, 70) } else { egui::Color32::from_rgb(70, 78, 92) };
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
        let back = if !self.ws_ui.back.is_empty() {
            Some(tr!("< Назад", "< Back"))
        } else if self.ws_ui.item.is_some() {
            Some(tr!("< К списку", "< Back to the list"))
        } else if !self.ws_detached {
            Some(tr!("< Мастерские", "< Workshops"))
        } else {
            None
        };
        let mut to_game = false;
        if theme::page_head(ui, back, &trf!("Мастерская: {name}", "Workshop: {name}"), |ui| {
            to_game = !self.ws_detached && self.owned_or_installed(appid) && theme::text_link(ui, tr!("Игра в библиотеке", "Game in the library")).clicked();
        }) {
            if self.ws_ui.item.is_some() {
                self.ws_ui.step_back();
            } else {
                self.open_workshops();
            }
        }
        let talk = menu(ui, &mut self.ws_ui);
        ui.add_space(6.0);
        if let Some(e) = &net.workshop.lock().unwrap().error {
            ui.colored_label(theme::ERROR, e);
        }
        let key = (self.ws_ui.item, self.ws_ui.list.clone());
        egui::ScrollArea::vertical().id_salt(("ws", &key)).auto_shrink([false, false]).show(ui, |ui| {
            let ws = net.workshop.lock().unwrap();
            let w = &mut self.ws_ui;
            theme::centered(ui, 1160.0, |ui| {
                if let Some(id) = w.item {
                    theme::centered(ui, 1060.0, |ui| crate::modpage::page(ui, id, w, &ws, net, &mut cmds));
                    return;
                }
                let d = &mut *net.ws.lock().unwrap();
                let full = ui.available_width();
                let side = 210.0;
                let main = |ui: &mut egui::Ui, w: &mut WsUi, d: &mut Data, cmds: &mut Vec<Cmd>| {
                    if w.list.is_some() { list_page(ui, w, d, &ws, cmds) } else { home(ui, w, d, &ws, cmds) }
                };
                if full > 680.0 {
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = 16.0;
                        ui.vertical(|ui| {
                            ui.set_width(side);
                            ui.spacing_mut().item_spacing.x = 8.0;
                            filters(ui, w, d, &mut cmds);
                        });
                        ui.vertical(|ui| {
                            ui.set_width(full - side - 16.0);
                            ui.spacing_mut().item_spacing.x = 8.0;
                            main(ui, w, d, &mut cmds);
                        });
                    });
                } else {
                    egui::CollapsingHeader::new(tr!("Поиск и метки", "Search and tags")).id_salt("ws_filters").show(ui, |ui| filters(ui, w, d, &mut cmds));
                    ui.add_space(6.0);
                    main(ui, w, d, &mut cmds);
                }
            });
        });
        for c in cmds {
            let _ = self.tx.send(c);
        }
        if talk {
            self.open_community(appid, name);
            self.community_ui.tab = 0;
        } else if to_game {
            self.view = crate::View::Library;
            self.lib_page = Some(appid);
        }
    }

    fn owned_or_installed(&self, appid: u32) -> bool {
        self.games.iter().any(|g| g.appid == appid)
    }

    /// "Create, discover, and download content for your game": all workshops of Steam.
    fn workshops_contents(&mut self, ui: &mut egui::Ui, net: &net::NetState) {
        let mut open = None;
        egui::ScrollArea::vertical().id_salt("workshops").auto_shrink([false, false]).show(ui, |ui| {
            theme::centered(ui, 1100.0, |ui| {
                theme::page_head(ui, None, tr!("Мастерская", "Workshop"), |_| {});
                ui.label(egui::RichText::new(tr!("Моды, карты и предметы, сделанные игроками, для ваших игр.", "Create, discover, and download player-created content for your game.")).size(12.5).color(theme::WEAK));
                ui.add_space(10.0);
                // Own games first: their workshops are the ones needed most.
                self.hub_shortcuts(ui, net, crate::community::WORKSHOP);
                ui.add_space(14.0);
                let u = &mut self.shops_ui;
                theme::caps_title(ui, tr!("Все мастерские", "Browse all workshops"), None);
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    let before = u.sort;
                    for (s, name) in [
                        ("MostRecent", tr!("Обновленные", "Most recent")),
                        ("Alphabetical", tr!("По алфавиту", "Alphabetical")),
                        ("MyRecentPlaytime", tr!("Недавно запущенные", "Recently played")),
                        ("Owned", tr!("Ваши игры", "Your games")),
                        ("RecentlyVisited", tr!("Недавно просмотренные", "Recently visited")),
                    ] {
                        theme::tab_value(ui, &mut u.sort, s, name);
                    }
                    if before != u.sort {
                        u.page = 1;
                    }
                });
                ui.add_space(6.0);
                let key = (u.sort.to_string(), u.page);
                let mut d = net.ws.lock().unwrap();
                match d.shops.get(&key) {
                    None => {
                        if net.account.is_some() {
                            let _ = self.tx.send(Cmd::Ws(WsCmd::Shops(key.0.clone(), key.1)));
                            d.shops.insert(key, None);
                        }
                    }
                    Some(None) => {
                        crate::spin::spinner(ui);
                    }
                    Some(Some(Err(e))) => {
                        ui.label(trf!("Не удалось загрузить: {e}", "Could not load: {e}"));
                    }
                    Some(Some(Ok((list, total)))) => {
                        if list.is_empty() {
                            theme::empty(ui, theme::icon_box, tr!("Здесь пусто", "Nothing here"), tr!("Попробуйте другой порядок.", "Try another order."));
                        }
                        let gap = 10.0;
                        let cols = ((ui.available_width() + gap) / (220.0 + gap)).floor().clamp(1.0, 4.0) as usize;
                        let w = (ui.available_width() + gap) / cols as f32 - gap;
                        for l in list.chunks(cols) {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = gap;
                                for s in l {
                                    let ph = w * 69.0 / 184.0;
                                    let (r, resp) = ui.allocate_exact_size(egui::vec2(w, ph + 28.0), egui::Sense::click());
                                    ui.painter().rect_filled(r, 2.0, if resp.hovered() { theme::BUTTON() } else { theme::CARD() });
                                    theme::game_pic(ui, egui::Rect::from_min_size(r.min, egui::vec2(w, ph)), &s.picture, &s.name);
                                    let y = r.bottom() - 14.0;
                                    ui.painter().text(egui::pos2(r.left() + 9.0, y), egui::Align2::LEFT_CENTER, trf!("Работ: {}", "{} items", crate::store::group_digits(s.items)), egui::FontId::proportional(12.0), theme::TEXT2);
                                    if s.new {
                                        ui.painter().text(egui::pos2(r.right() - 9.0, y), egui::Align2::RIGHT_CENTER, tr!("новая", "new"), egui::FontId::proportional(12.0), theme::ACCENT());
                                    }
                                    if resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(&s.name).clicked() {
                                        open = Some((s.app, s.name.clone()));
                                    }
                                }
                            });
                            ui.add_space(4.0);
                        }
                        let pages = total.div_ceil(workshop::SHOPS_PAGE);
                        if let Some(n) = theme::pager(ui, egui::Align::Center, u.page - 1, pages) {
                            u.page = n + 1;
                        }
                    }
                }
                ui.add_space(16.0);
            });
        });
        if let Some((id, name)) = open {
            self.open_workshop(id, name, false);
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
