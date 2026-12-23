//! Steam Workshop in the UI: search and subscribing (on the game page in the library),
//! enabling/disabling subscribed mods (in the "Workshop" tab of game properties).
//! Steam itself downloads and updates the mods when the game launches.

use crate::net::{self, Cmd};
use crate::theme;
use crate::social::{SocialCmd, WorkshopState};
use aurelia::core::models::WorkshopItem;
use eframe::egui;

/// Workshop search state for the open game.
#[derive(Default)]
pub struct WsUi {
    pub appid: u32,
    pub text: String,
    /// Steam query type: 0 best rated, 3 trending, 1 newest, 21 updated, 9 by subscriptions.
    pub sort: u32,
    pub loaded: bool,
    /// Open mod page and its state.
    pub item: Option<u64>,
    pub page: crate::modpage::ModUi,
    /// Pages the open one was reached from (a collection, a mod that needs this one).
    back: Vec<u64>,
    /// Chosen tags; tags met in the lists of this game; the length of the list they were taken from.
    tags: Vec<String>,
    known_tags: std::collections::BTreeSet<String>,
    tags_from: usize,
    /// Favorites changed here.
    pub favorites: std::collections::HashMap<u64, bool>,
    /// Show collections (not mods); requested collections and mods.
    pub collections: bool,
    pub coll_asked: std::collections::HashSet<(u32, String)>,
    pub items_asked: std::collections::HashSet<u64>,
}

impl WsUi {
    /// For a new game - reset the search and request subscriptions and popular items once.
    pub fn ensure(&mut self, appid: u32, cmds: &mut Vec<Cmd>) {
        if self.appid != appid {
            *self = WsUi { appid, sort: 3, ..Default::default() };
        }
        if !self.loaded {
            self.loaded = true;
            cmds.push(Cmd::Social(SocialCmd::WorkshopSubscribed(appid)));
            cmds.push(self.query(false));
        }
    }

    /// The search of the list; `more` - the next part of the same one.
    fn query(&self, more: bool) -> Cmd {
        Cmd::Social(SocialCmd::WorkshopQuery { appid: self.appid, text: self.text.clone(), sort: self.sort, tags: self.tags.clone(), more })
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

/// Workshop search with "Subscribe" / "Unsubscribe" buttons (game page).
pub fn browse(ui: &mut egui::Ui, w: &mut WsUi, ws: &WorkshopState, cmds: &mut Vec<Cmd>) {
    let appid = w.appid;
    let subs = ws.sub_ids.get(&appid).cloned().unwrap_or_default();
    ui.add_space(4.0);
    if let Some(e) = &ws.error {
        ui.colored_label(theme::ERROR, e);
    }
    let before = (w.sort, w.tags.clone());
    let mut again = false;
    ui.horizontal_wrapped(|ui| {
        let edit = theme::search_field(ui, &mut w.text, tr!("Поиск модов", "Search mods"), 220.0);
        again |= edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        let sorts = [(3u32, tr!("Популярные", "Most popular")), (0, tr!("С лучшей оценкой", "Top rated")), (1, tr!("Новые", "Most recent")), (21, tr!("Обновленные", "Last updated")), (9, tr!("По подпискам", "Most subscribed"))];
        egui::ComboBox::from_id_salt("ws_sort").selected_text(sorts.iter().find(|s| s.0 == w.sort).map_or("", |s| s.1)).show_ui(ui, |ui| {
            for (v, l) in sorts {
                ui.selectable_value(&mut w.sort, v, l);
            }
        });
        if !w.known_tags.is_empty() {
            let name = if w.tags.is_empty() { tr!("Все метки", "All tags").to_string() } else { w.tags.join(", ") };
            egui::ComboBox::from_id_salt("ws_tags").selected_text(crate::util::excerpt(&name, 28)).width(170.0).height(360.0).show_ui(ui, |ui| {
                if !w.tags.is_empty() && theme::text_link(ui, tr!("Сбросить", "Clear")).clicked() {
                    w.tags.clear();
                }
                for t in &w.known_tags {
                    let on = w.tags.contains(t);
                    if theme::menu_check(ui, on, t) {
                        if !on {
                            w.tags.push(t.clone());
                        } else {
                            w.tags.retain(|x| x != t);
                        }
                    }
                }
            });
        }
        if let Some(t) = ws.total.get(&appid).filter(|_| matches!(ws.results.get(&appid), Some(Ok(_)))) {
            ui.label(egui::RichText::new(trf!("Найдено: {}", "Found: {}", crate::store::group_digits((*t).into()))).size(12.0).color(theme::WEAK));
        }
        if ws.searching.contains(&appid) {
            crate::spin::spinner(ui);
        }
    });
    if again || before != (w.sort, w.tags.clone()) {
        cmds.push(w.query(false));
    }
    ui.add_space(6.0);
    match ws.results.get(&appid) {
        None => {}
        Some(Err(_)) => {
            ui.weak(tr!("У этой игры нет Мастерской.", "This game has no Workshop."));
        }
        Some(Ok(items)) if items.is_empty() => {
            theme::empty(ui, theme::icon_box, tr!("Модов не найдено", "No mods found"), tr!("Другое название или порядок. У некоторых игр Мастерской нет вовсе.", "Try another name or order. Some games have no Workshop at all."));
        }
        Some(Ok(items)) => {
            // Tags of the game: from the mods seen so far (Steam has no list of them for programs).
            if w.tags_from != items.len() {
                w.tags_from = items.len();
                w.known_tags.extend(items.iter().flat_map(|i| &i.tags).filter(|t| !t.is_empty()).cloned());
            }
            if let Some(id) = grid(ui, appid, items, &subs, cmds) {
                w.open(id);
            }
            let more = ws.next.get(&appid).is_some_and(|n| !n.is_empty()) && items.len() < ws.total.get(&appid).copied().unwrap_or(0) as usize;
            if more {
                ui.vertical_centered(|ui| {
                    if ws.searching.contains(&appid) {
                        crate::spin::spinner(ui);
                    } else if ui.button(tr!("Показать еще", "Show more")).clicked() {
                        cmds.push(w.query(true));
                    }
                });
                ui.add_space(12.0);
            }
        }
    }
}

/// Mods as tiles, as in the Steam Workshop: the whole square image (on a dark background), under it
/// the name on two lines, the author and the stars; subscribing - a "+" on the image on hover.
/// Returns the mod that was clicked.
pub fn grid(ui: &mut egui::Ui, appid: u32, items: &[WorkshopItem], subs: &std::collections::HashSet<u64>, cmds: &mut Vec<Cmd>) -> Option<u64> {
    let mut open = None;
    let gap = 14.0;
    let avail = ui.available_width() - 4.0;
    let cols = (((avail + gap) / (170.0 + gap)).floor() as usize).max(1);
    let tile_w = ((avail - gap * (cols - 1) as f32) / cols as f32).min(230.0);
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
    p.rect_filled(img_rect, 3.0, egui::Color32::from_rgb(16, 20, 26));
    if !it.preview_url.is_empty() {
        // The whole image, centered in the square (not cropped).
        let url = crate::richtext::ugc_small(&it.preview_url, 400);
        let img = egui::Image::new(url).max_size(img_rect.size()).maintain_aspect_ratio(true);
        ui.put(img_rect, img);
    }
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
    if act.is_none() && resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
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
        self.ws_open = Some((appid, name));
        self.ws_detached = detached;
        if !detached {
            self.view = crate::View::Workshop;
        }
    }

    /// Workshop mod search (both in the main window and in the separate one).
    pub(crate) fn workshop_contents(&mut self, ui: &mut egui::Ui, net: &net::NetState) {
        let Some((appid, name)) = self.ws_open.clone() else { return };
        let mut cmds = Vec::new();
        self.ws_ui.ensure(appid, &mut cmds);
        let in_item = self.ws_ui.item.is_some();
        let back = if in_item {
            Some(if self.ws_ui.back.is_empty() { tr!("< Все моды", "< All mods") } else { tr!("< Назад", "< Back") })
        } else if !self.ws_detached {
            Some(tr!("< К игре", "< Back to game"))
        } else {
            None
        };
        if theme::page_head(ui, back, &trf!("Мастерская: {name}", "Workshop: {name}"), |_| {}) {
            if in_item {
                self.ws_ui.step_back();
            } else {
                self.view = crate::View::Library;
            }
        }
        if !in_item {
            ui.horizontal(|ui| {
                if theme::tab(ui, !self.ws_ui.collections, tr!("Моды", "Mods")).clicked() {
                    self.ws_ui.collections = false;
                }
                if theme::tab(ui, self.ws_ui.collections, tr!("Коллекции", "Collections")).on_hover_text(tr!("Наборы модов, собранные игроками", "Mod sets collected by players")).clicked() {
                    self.ws_ui.collections = true;
                }
            });
        }
        ui.add_space(4.0);
        egui::ScrollArea::vertical().id_salt(("ws", self.ws_ui.item)).auto_shrink([false, false]).show(ui, |ui| {
            let ws = net.workshop.lock().unwrap();
            if let Some(id) = self.ws_ui.item {
                theme::centered(ui, 1060.0, |ui| crate::modpage::page(ui, id, &mut self.ws_ui, &ws, net, &mut cmds));
            } else if self.ws_ui.collections {
                collections_view(ui, &mut self.ws_ui, net, &mut cmds);
            } else {
                browse(ui, &mut self.ws_ui, &ws, &mut cmds);
            }
        });
        for c in cmds {
            let _ = self.tx.send(c);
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

#[cfg(test)]
mod live {
    /// Preview URLs of popular L4D2 mods (read only): cargo test ws_previews_live -- --ignored
    #[test]
    #[ignore]
    fn ws_previews_live() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let mut c = aurelia::steam_client::SteamClient::new().unwrap();
            c.restore_session().await.unwrap();
            let p = c.query_workshop_files(550, None, 0, "*", 8, &[]).await.unwrap();
            for it in p.items.iter().take(8) {
                println!("{} | {}", it.title, it.preview_url);
            }
        });
    }
}

/// Workshop collections of a game: the list; a click opens the page of the collection.
fn collections_view(ui: &mut egui::Ui, w: &mut WsUi, net: &net::NetState, cmds: &mut Vec<Cmd>) {
    let appid = w.appid;
    let key = (appid, w.text.trim().to_string());
    ui.horizontal(|ui| {
        let edit = theme::search_field(ui, &mut w.text, tr!("Поиск коллекций", "Search collections"), 220.0);
        if (edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))) || ui.button(tr!("Искать", "Search")).clicked() {
            w.coll_asked.remove(&(appid, w.text.trim().to_string()));
        }
    });
    if w.coll_asked.insert(key.clone()) {
        cmds.push(Cmd::WsCollections { appid, text: key.1.clone() });
    }
    match net.ws_collections.get(&key) {
        None => {
            crate::spin::spinner(ui);
        }
        Some(Err(e)) => {
            ui.label(trf!("Не удалось загрузить: {e}", "Could not load: {e}"));
        }
        Some(Ok(list)) if list.is_empty() => {
            ui.weak(tr!("Коллекций нет.", "No collections."));
        }
        Some(Ok(list)) => {
            for c in list {
                let r = egui::Frame::none().fill(theme::CARD()).rounding(3.0).inner_margin(egui::Margin::same(6.0)).show(ui, |ui| {
                    ui.set_width(ui.available_width().min(900.0));
                    ui.horizontal(|ui| {
                        if !c.preview.is_empty() {
                            ui.add(egui::Image::new(crate::richtext::ugc_small(&c.preview, 128)).fit_to_exact_size(egui::vec2(64.0, 64.0)).rounding(2.0));
                        }
                        ui.vertical(|ui| {
                            ui.label(egui::RichText::new(crate::richtext::fix(ui, &c.title)).size(15.0).color(egui::Color32::WHITE));
                            ui.weak(trf!("модов: {} · следят: {}", "mods: {} · followers: {}", c.items, crate::store::group_digits(c.subscriptions)));
                        });
                    });
                });
                if r.response.interact(egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    w.open(c.id);
                }
                ui.add_space(3.0);
            }
        }
    }
}
