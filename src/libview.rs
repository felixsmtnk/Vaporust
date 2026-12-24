//! Library drawing: compact list (as before) or a grid of covers.
//! Action buttons are shared by both views (`main_button`), so the code is not duplicated.

use crate::util::{Locked as _, Shared as _};
use crate::covers::{self, Cover, Covers};
use crate::theme::QuietImage;
use crate::settings::Sort;
use crate::{fmt_day, fmt_hours, net, theme, Row};
use eframe::egui;

/// What the user clicked on a game.
pub enum Action {
    Play(u32),
    Update(u32),
    Install(u32, String),
    Props(u32, String),
    Achievements(u32, String),
    /// Open the game page (in the library).
    Page(u32),
    /// Add (true) or remove a game from a collection.
    Collection { id: String, appid: u32, add: bool },
    /// Create a collection with this game.
    NewCollection { name: String, appid: u32 },
    /// Open the game's store page.
    Store(u32),
    /// Open the game's Workshop (separate window).
    Workshop(u32, String),
    /// Game discussions and guides.
    Community(u32, String),
    /// Screenshots of this game.
    Shots(u32),
    /// The game is already downloaded - point to the folder with the files.
    Import(u32, String),
    /// Open the game folder in Explorer.
    Folder(u32),
    /// Copy the game files to another folder.
    Backup(u32),
    /// Mark the game as private in the account, or not.
    Private(u32, bool),
    /// A section of the community hub (0 - discussions, 1 - guides).
    Hub(u32, String, u8),
    /// Ask for the community content of the game page.
    HubFeed(u32),
    Badges,
    Points,
    Market,
    /// Another order of the list.
    SortBy(Sort),
    /// A status about the game for the friends.
    Status(u32, String),
    /// Own note for the game (edit window).
    Note(u32, String),
    /// Own artwork for the game (cover, background, logo, icon).
    Art(u32, String),
    /// Desktop shortcut for the game.
    Shortcut(u32, String),
    /// Close the running game (like the window's close button).
    Stop(u32),
    /// Pause the game's running download.
    Pause(u32),
    /// Ask whether to install the game (double click on a non-installed one).
    AskInstall(u32, String),
    /// Only this collection in the list (its title).
    OnlyGroup(String),
    /// Uninstall the game from disk (with confirmation).
    Uninstall(u32, String),
    /// A change of the library home shelves.
    Shelf(ShelfEdit),
    /// A click on the "What's new" shelf.
    News(crate::newsfeed::WhatsNew),
    /// Write a review of the game.
    Review(u32, String),
}

/// State needed for the buttons (the same for all rows of a frame).
pub struct Ctx<'a> {
    /// Title of the shown list (collection, genre) for the grid header.
    pub list_title: String,
    /// The order of the list.
    pub sort: Sort,
    pub launching: bool,
    pub installing: bool,
    pub logged_in: bool,
    pub net: &'a net::NetState,
    /// Games in the download queue (not paused).
    pub queued: &'a std::collections::HashSet<u32>,
    /// Paused downloads ("RESUME" button).
    pub paused: &'a std::collections::HashSet<u32>,
    /// Steam collections (for the right-click menu).
    pub collections: &'a [crate::colls::Coll],
    /// Update via Steam (for the "Update" button hint).
    pub update_via_steam: bool,
    /// Which game is running now ("STOP" button instead of "PLAY").
    pub running: Option<u32>,
    /// Which game Vaporust is launching (or closing) now and what is happening to it.
    pub status_app: Option<u32>,
    /// Settings.cover_size.
    pub cover_size: u8,
    pub status: &'a str,
}

impl Ctx<'_> {
    fn needs_update(&self, r: &Row) -> bool {
        r.needs_update || self.net.updates.as_ref().is_some_and(|u| u.contains(&r.appid))
    }
    /// Whether "Play" works now: a download holds back Steam games only (their files may be written).
    fn can_play(&self, r: &Row) -> bool {
        r.ready && !self.launching && (!self.installing || crate::custom::is_custom(r.appid))
    }

    fn installing_now(&self, appid: u32) -> bool {
        self.net.install.as_ref().is_some_and(|i| i.active() && i.appid == appid)
    }
}

/// Why an installed game cannot start: not downloaded to the end, or the file of an own program is gone.
fn unready(r: &Row) -> &'static str {
    if crate::custom::is_custom(r.appid) {
        tr!("файла нет", "file is missing")
    } else {
        tr!("недокачана", "not finished")
    }
}

/// Compact view: game table (icon, name, state, hours, last played, size).
/// Click on a header - sort, click on a row - game page, double click - "Play",
/// right click - game menu. Rows have no buttons: all actions are on the game page and in the menu.
pub fn list(ui: &mut egui::Ui, rows: &[Row], c: &Ctx, covers: &Covers, sort: &mut Sort, icons: bool) -> Option<Action> {
    let mut out = None;
    let w = ui.available_width() - 14.0;
    // In a narrow window the other columns give way to the name.
    let narrow = w < 620.0;
    let (state_w, hours_w, last_w, size_w) = if narrow { (112.0, 62.0, 92.0, 76.0) } else { (130.0, 80.0, 128.0, 90.0) };
    let name_w = (w - state_w - hours_w - last_w - size_w).max(120.0);
    let xs = [0.0, name_w, name_w + state_w, name_w + state_w + hours_w, name_w + state_w + hours_w + last_w];
    let small = egui::FontId::proportional(12.5);

    // Header: clicking a sortable column sorts by it.
    let (head, _) = ui.allocate_exact_size(egui::vec2(w, 22.0), egui::Sense::hover());
    let heads: [(&str, Option<Sort>); 5] = [
        (tr!("НАЗВАНИЕ", "NAME"), Some(Sort::Name)),
        (tr!("СОСТОЯНИЕ", "STATUS"), None),
        (tr!("В ИГРЕ", "PLAYED"), Some(Sort::Playtime)),
        (if narrow { tr!("ЗАПУЩЕНА", "LAST PLAYED") } else { tr!("ПОСЛЕДНИЙ ЗАПУСК", "LAST PLAYED") }, Some(Sort::LastPlayed)),
        (tr!("НА ДИСКЕ", "ON DISK"), Some(Sort::Size)),
    ];
    for (i, (label, s)) in heads.iter().enumerate() {
        let x0 = head.left() + xs[i] + if i == 0 && icons { 30.0 } else { 6.0 };
        let r = egui::Rect::from_min_max(egui::pos2(x0, head.top()), egui::pos2(head.left() + xs.get(i + 1).copied().unwrap_or(w), head.bottom()));
        let resp = ui.interact(r, ui.id().with(("table_head", i)), if s.is_some() { egui::Sense::click() } else { egui::Sense::hover() });
        let on = s.is_some_and(|s| s == *sort);
        let color = if on { theme::ACCENT() } else if resp.hovered() && s.is_some() { egui::Color32::WHITE } else { theme::WEAK };
        // Text does not spill into the next column: draw only inside its own cell (with an 8 gap).
        let cell = egui::Rect::from_min_max(r.min, egui::pos2((r.right() - 8.0).max(r.left()), r.bottom()));
        ui.painter_at(cell).text(r.left_center(), egui::Align2::LEFT_CENTER, *label, egui::FontId::proportional(11.0), color);
        if let Some(s) = s {
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                *sort = *s;
            }
        }
    }
    ui.painter().hline(head.x_range(), head.bottom(), egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(50, 57, 69)));

    let row_h = 28.0;
    // No spacing between rows, set BEFORE show_rows: it counts row height together with the spacing,
    // while rows are drawn back to back - otherwise empty space piled up at the bottom when scrolling.
    ui.spacing_mut().item_spacing.y = 0.0;
    egui::ScrollArea::vertical().auto_shrink([false, false]).show_rows(ui, row_h, rows.len(), |ui, range| {
        ui.spacing_mut().item_spacing.y = 0.0;
        for r in &rows[range] {
            let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, row_h), egui::Sense::click());
            let p = ui.painter_at(rect);
            if resp.hovered() {
                p.rect_filled(rect, 2.0, egui::Color32::from_rgb(48, 55, 67));
            }
            let mut x = rect.left() + 6.0;
            if icons {
                let ir = egui::Rect::from_min_size(egui::pos2(rect.left() + 4.0, rect.top() + 4.0), egui::vec2(20.0, 20.0));
                match covers.icon(r.appid) {
                    Cover::Ready(t) => {
                        let tint = if r.installed { egui::Color32::WHITE } else { egui::Color32::from_gray(130) };
                        p.image(t.id(), ir, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), tint);
                    }
                    _ => {
                        p.rect_filled(ir, 2.0, egui::Color32::from_rgb(52, 60, 73));
                    }
                }
                x = ir.right() + 6.0;
            }
            let cell = |p: &egui::Painter, x: f32, max: f32, text: String, font: egui::FontId, color: egui::Color32| {
                let galley = ui.fonts(|f| {
                    let mut job = egui::text::LayoutJob::simple_singleline(text, font, color);
                    job.wrap = egui::text::TextWrapping::truncate_at_width(max);
                    f.layout_job(job)
                });
                p.galley(egui::pos2(x, rect.center().y - galley.size().y / 2.0), galley, color);
            };
            let name_color = if r.installed { theme::TEXT } else { theme::WEAK };
            let mut name = r.name.clone();
            if r.family {
                name.push_str(tr!("  (семья)", "  (family)"));
            }
            cell(&p, x, rect.left() + xs[1] - x - 8.0, name, egui::FontId::proportional(13.5), name_color);
            let (state, color) = if c.running == Some(r.appid) {
                (tr!("в игре", "playing"), theme::PLAY_TEXT)
            } else if c.installing_now(r.appid) {
                (tr!("загружается", "downloading"), theme::ACCENT())
            } else if c.queued.contains(&r.appid) {
                (tr!("в очереди", "queued"), theme::ACCENT())
            } else if r.ready && c.needs_update(r) {
                (tr!("есть обновление", "update available"), crate::theme::WARN)
            } else if r.ready {
                (tr!("установлена", "installed"), egui::Color32::from_rgb(120, 190, 80))
            } else if r.installed {
                (unready(r), theme::WEAK)
            } else {
                (tr!("не установлена", "not installed"), theme::WEAK)
            };
            cell(&p, rect.left() + xs[1] + 6.0, state_w - 10.0, state.into(), small.clone(), color);
            let hours = r.playtime_min.filter(|m| *m > 0).map(fmt_hours).unwrap_or_default();
            cell(&p, rect.left() + xs[2] + 6.0, hours_w - 10.0, hours, small.clone(), theme::WEAK);
            let last = if r.last_played > 0 { fmt_day(r.last_played) } else { String::new() };
            cell(&p, rect.left() + xs[3] + 6.0, last_w - 10.0, last, small.clone(), theme::WEAK);
            let size = if r.size > 0 { net::fmt_bytes(r.size) } else { String::new() };
            cell(&p, rect.left() + xs[4] + 6.0, size_w - 10.0, size, small.clone(), theme::WEAK);
            collections_menu(&resp, r, c, &mut out);
            let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
            if resp.double_clicked() && c.can_play(r) {
                out = Some(Action::Play(r.appid));
            } else if resp.double_clicked() && !r.ready && c.logged_in && !c.installing_now(r.appid) && !crate::custom::is_custom(r.appid) {
                // As in Steam: double click on a non-installed game - offer to install.
                out = Some(Action::AskInstall(r.appid, r.name.clone()));
            } else if resp.clicked() {
                // The page opens a moment later, so a second click can still make a double click
                // (otherwise the first click replaced the table with the page at once).
                let now = ui.input(|i| i.time);
                ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("table_pending_page"), (r.appid, now)));
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(320));
            }
            if resp.double_clicked() {
                ui.ctx().data_mut(|d| d.remove::<(u32, f64)>(egui::Id::new("table_pending_page")));
            }
        }
    });
    let pending: Option<(u32, f64)> = ui.ctx().data(|d| d.get_temp(egui::Id::new("table_pending_page")));
    if let Some((appid, at)) = pending {
        let dt = ui.input(|i| i.time) - at;
        if dt >= 0.3 {
            ui.ctx().data_mut(|d| d.remove::<(u32, f64)>(egui::Id::new("table_pending_page")));
            // A click left behind when the table was closed in those 0.3 s is dropped, not acted on later.
            if out.is_none() && dt < 1.5 {
                out = Some(Action::Page(appid));
            }
        } else {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(60));
        }
    }
    out
}

/// Grid of covers. Only visible rows are drawn (and loaded).
/// `shelves` - the library home shelves above the grid; `kinds` - what a shelf can show (empty - no shelf editing).
pub fn grid(ui: &mut egui::Ui, rows: &[Row], c: &Ctx, covers: &Covers, shelves: &[Shelf], kinds: &[(String, String)], news: &[crate::newsfeed::FeedItem]) -> Option<Action> {
    let mut out = None;
    // How many covers at least 140 points wide fit, stretched to the full width -
    // no empty space is left on the right at any window size.
    let gap = 12.0;
    let avail = ui.available_width() - 16.0;
    // In a narrow window (the friends panel is open) the covers get smaller instead of one huge cover.
    let size = match c.cover_size {
        0 => 0.75,
        2 => 1.4,
        _ => 1.0,
    };
    let min_w = if avail < 440.0 { 100.0 } else { covers::W as f32 } * size;
    let cols = ((avail + gap) / (min_w + gap)).floor().max(1.0) as usize;
    let w = ((avail - gap * (cols as f32 - 1.0)) / cols as f32).clamp(60.0, 260.0);
    let tile = egui::vec2(w, w * 1.5);
    let row_h = tile.y + gap;
    // Shelves on top (the same cover size as the grid, one row each, with a caption), then the
    // "ALL GAMES (n)" header, as on the Steam library home. Rows differ in height, so visible rows
    // are computed manually (show_viewport). Empty shelves keep their header, so they can be changed.
    let label_h = 26.0;
    // The shelf of recent games has the date of the last launch over the covers and, when there is
    // room, a wide first card (two columns), as on the Steam library home.
    let is_recent = |s: &Shelf| s.kind == "recent" && !s.rows.is_empty();
    let shelf_height = |s: &Shelf| label_h + row_h + 8.0 + if is_recent(s) { DATE_H } else { 0.0 };
    let news_h = if news.is_empty() { 0.0 } else { crate::newsfeed::whats_new_height(avail) };
    let add_h = if kinds.is_empty() { 0.0 } else { label_h + 4.0 };
    let shelf_h = news_h + shelves.iter().map(shelf_height).sum::<f32>() + add_h + label_h + 2.0;
    let n_rows = rows.len().div_ceil(cols);
    // The screenshot tour (tour.rs) can ask to open the grid at row N (stored as N + 1;
    // a large number - to the very bottom, egui clamps scrolling to the end of the list).
    let tour_row = TOUR_GRID_ROW.swap(0, std::sync::atomic::Ordering::Relaxed);
    let mut area = egui::ScrollArea::vertical().auto_shrink([false, false]).id_salt("lib_grid");
    if tour_row >= 2000 {
        // 2000 + N: the bottom of row N at the bottom of the visible area.
        let bottom = shelf_h + (tour_row - 2000 + 1) as f32 * row_h;
        area = area.vertical_scroll_offset((bottom - ui.available_height()).max(0.0));
    } else if tour_row > 0 {
        area = area.vertical_scroll_offset(shelf_h + (tour_row - 1) as f32 * row_h);
    }
    area.show_viewport(ui, |ui, vp| {
        let total = shelf_h + n_rows as f32 * row_h;
        ui.set_min_height(total);
        let origin = ui.min_rect().min;
        let width = ui.available_width();
        let row_ui = |ui: &mut egui::Ui, y: f32, h: f32| {
            let rect = egui::Rect::from_min_size(egui::pos2(origin.x, origin.y + y), egui::vec2(width, h));
            ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(egui::Layout::left_to_right(egui::Align::Min)))
        };
        if !news.is_empty() && vp.min.y < news_h {
            let rect = egui::Rect::from_min_size(origin, egui::vec2(avail, news_h));
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(egui::Layout::top_down(egui::Align::Min)));
            if let Some(a) = crate::newsfeed::whats_new(&mut child, news, avail) {
                out = Some(Action::News(a));
            }
        }
        let mut next_top = news_h;
        for (i, shelf) in shelves.iter().enumerate() {
            let top = next_top;
            let one_shelf = shelf_height(shelf);
            next_top += one_shelf;
            if vp.min.y < top + one_shelf && vp.max.y > top {
                let mut lab = row_ui(ui, top, label_h);
                lab.set_width(width - 16.0);
                let recent = is_recent(shelf);
                // Pages of the shelf: the arrows turn them.
                let wide = recent && cols >= 3;
                let fit = if wide { cols - 1 } else { cols };
                let from_id = egui::Id::new(("shelf_from", &shelf.kind, i));
                let from = ui.data(|d| d.get_temp::<usize>(from_id)).unwrap_or(0).min(shelf.rows.len().saturating_sub(fit));
                let turn = shelf_header(&mut lab, i, shelves.len(), shelf, kinds, (from > 0, from + fit < shelf.rows.len()), &mut out);
                if turn != 0 {
                    let to = if turn < 0 { from.saturating_sub(fit) } else { (from + fit).min(shelf.rows.len().saturating_sub(fit)) };
                    ui.data_mut(|d| d.insert_temp(from_id, to));
                }
                let date_h = if recent { DATE_H } else { 0.0 };
                let mut child = row_ui(ui, top + label_h + date_h, row_h);
                child.spacing_mut().item_spacing.x = gap;
                if shelf.rows.is_empty() {
                    child.add_space(4.0);
                    child.label(egui::RichText::new(tr!("Здесь пока нет игр.", "No games here yet.")).size(12.5).color(theme::DIM));
                }
                for (k, r) in shelf.rows.iter().skip(from).take(fit).enumerate() {
                    let x = child.cursor().left();
                    if wide && k == 0 {
                        wide_card(&mut child, r, c, covers, egui::vec2(w * 2.0 + gap, tile.y), &mut out);
                    } else {
                        // Each shelf has its own hover animation id: one game can be on several shelves.
                        tile_ui(&mut child, r, c, covers, tile, 10u8.saturating_add(i as u8), &mut out);
                    }
                    if recent && r.last_played > 0 {
                        ui.painter().text(egui::pos2(x + 1.0, origin.y + top + label_h + 1.0), egui::Align2::LEFT_TOP, fmt_day(r.last_played).to_uppercase(), egui::FontId::proportional(11.0), theme::WEAK);
                    }
                }
            }
        }
        if vp.min.y < shelf_h {
            let line = egui::Stroke::new(1.0_f32, egui::Color32::from_rgba_unmultiplied(103, 112, 123, 70));
            let right = origin.x + width - 16.0;
            // "+ Add shelf" in the middle of a line of its own (only on the library home).
            if !kinds.is_empty() {
                let lab = row_ui(ui, shelf_h - label_h - 2.0 - add_h, add_h);
                let g = lab.painter().layout_no_wrap(tr!("+ Добавить полку", "+ Add shelf").to_string(), egui::FontId::proportional(12.5), theme::TEXT2);
                let mid = egui::pos2((origin.x + right) / 2.0, lab.max_rect().top() + 9.0);
                let r = egui::Rect::from_center_size(mid, egui::vec2(g.size().x + 16.0, 22.0));
                let resp = lab.interact(r, lab.id().with("add_shelf"), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                let col = if resp.hovered() { egui::Color32::WHITE } else { theme::TEXT2 };
                lab.painter().hline(origin.x..=r.left(), mid.y + 1.0, line);
                lab.painter().hline(r.right()..=right, mid.y + 1.0, line);
                lab.painter().galley_with_override_text_color(mid - g.size() / 2.0, g, col);
                let pid = lab.id().with("add_shelf_menu");
                if resp.clicked() {
                    lab.memory_mut(|m| m.toggle_popup(pid));
                }
                egui::popup::popup_below_widget(&lab, pid, &resp, egui::PopupCloseBehavior::CloseOnClick, |ui| {
                    theme::menu_style(ui);
                    for (k, t) in kinds {
                        if theme::menu_item(ui, t) {
                            out = Some(Action::Shelf(ShelfEdit::Add(k.clone())));
                        }
                    }
                });
            }
            // "ALL GAMES (n)" with the choice of the order at its right, as in Steam.
            let mut lab = row_ui(ui, shelf_h - label_h - 2.0, label_h);
            lab.set_width(width - 16.0);
            let mut job = theme::spaced(&c.list_title.to_uppercase(), theme::semibold(12.5), theme::SECTION, 1.0);
            job.append(&format!("  ({})", rows.len()), 0.0, egui::TextFormat { font_id: egui::FontId::proportional(12.0), color: theme::DIM, ..Default::default() });
            let resp = lab.add(egui::Label::new(job).selectable(false));
            let y = resp.rect.center().y + 1.0;
            let mut end = right;
            let by = lab.painter().layout_job(theme::spaced(&tr!("Сортировка", "Sort by").to_uppercase(), theme::semibold(11.0), theme::DIM, 0.6));
            let what = lab.painter().layout_no_wrap(c.sort.label().to_string(), egui::FontId::proportional(12.5), theme::TEXT);
            let w = by.size().x + what.size().x + 26.0;
            if resp.rect.right() + w + 20.0 < right {
                let r = egui::Rect::from_min_max(egui::pos2(right - w, y - 11.0), egui::pos2(right, y + 9.0));
                let s = lab.interact(r, lab.id().with("sort"), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                let col = if s.hovered() { egui::Color32::WHITE } else { theme::TEXT };
                let x = r.left() + by.size().x + 8.0;
                let what_w = what.size().x;
                lab.painter().galley(egui::pos2(r.left(), y - 1.0 - by.size().y / 2.0), by, theme::DIM);
                lab.painter().galley_with_override_text_color(egui::pos2(x, y - 1.0 - what.size().y / 2.0), what, col);
                theme::icon_caret(lab.painter(), egui::Rect::from_center_size(egui::pos2(x + what_w + 10.0, y), egui::vec2(9.0, 9.0)), col);
                let pid = lab.id().with("sort_menu");
                if s.clicked() {
                    lab.memory_mut(|m| m.toggle_popup(pid));
                }
                egui::popup::popup_below_widget(&lab, pid, &s, egui::PopupCloseBehavior::CloseOnClick, |ui| {
                    theme::menu_style(ui);
                    for s in Sort::ALL {
                        if theme::menu_check(ui, c.sort == s, s.label()) {
                            out = Some(Action::SortBy(s));
                        }
                    }
                });
                end = r.left() - 10.0;
            }
            if resp.rect.right() + 10.0 < end {
                lab.painter().hline(resp.rect.right() + 10.0..=end, y, line);
            }
        }
        let first = (((vp.min.y - shelf_h) / row_h).floor().max(0.0)) as usize;
        let last = ((((vp.max.y - shelf_h) / row_h).ceil().max(0.0)) as usize).min(n_rows);
        for row in first..last {
            let mut child = row_ui(ui, shelf_h + row as f32 * row_h, row_h);
            child.spacing_mut().item_spacing.x = gap;
            for r in rows.iter().skip(row * cols).take(cols) {
                tile_ui(&mut child, r, c, covers, tile, 1, &mut out);
            }
        }
    });
    out
}

/// Height of the dates over the covers of the recent shelf.
const DATE_H: f32 = 18.0;

/// The first game of the recent shelf: the wide background with the logo, below it the button and hours.
fn wide_card(ui: &mut egui::Ui, r: &Row, c: &Ctx, covers: &Covers, size: egui::Vec2, out: &mut Option<Action>) {
    let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::click());
    let p = ui.painter_at(rect);
    let bar_h = 58.0;
    let pic = egui::Rect::from_min_max(rect.min, egui::pos2(rect.right(), rect.bottom() - bar_h));
    match covers.hero(r.appid) {
        Cover::Ready(tex) => {
            // Fill the place, cutting off what does not fit.
            let s = tex.size_vec2();
            let (vx, vy) = if s.x / s.y > pic.width() / pic.height() { (pic.width() / pic.height() * s.y / s.x, 1.0) } else { (1.0, s.x / pic.width() * pic.height() / s.y) };
            let uv = egui::Rect::from_min_max(egui::pos2(0.5 - vx / 2.0, 0.5 - vy / 2.0), egui::pos2(0.5 + vx / 2.0, 0.5 + vy / 2.0));
            p.image(tex.id(), pic, uv, egui::Color32::WHITE);
        }
        _ => theme::vgradient_rect(&p, pic, egui::Color32::from_rgb(58, 72, 92), egui::Color32::from_rgb(34, 41, 52)),
    }
    match covers.logo(r.appid) {
        Cover::Ready(tex) => {
            let s = tex.size_vec2();
            let k = (pic.width() * 0.62 / s.x).min(pic.height() * 0.5 / s.y);
            p.image(tex.id(), egui::Rect::from_center_size(pic.center(), s * k), egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), egui::Color32::WHITE);
        }
        Cover::Loading => {}
        _ => placeholder(&p, pic, r, covers, theme::semibold(20.0), egui::Color32::WHITE),
    }
    let hot = resp.hovered();
    let bar = egui::Rect::from_min_max(egui::pos2(rect.left(), pic.bottom()), rect.max);
    p.rect_filled(bar, 0.0, if hot { theme::BUTTON() } else { theme::CARD() });
    collections_menu(&resp, r, c, out);
    let can = c.can_play(r);
    let b = egui::Rect::from_center_size(egui::pos2(bar.left() + 31.0, bar.center().y), egui::vec2(38.0, 38.0));
    let over = hot && ui.input(|i| i.pointer.hover_pos()).is_some_and(|q| b.contains(q));
    if can {
        p.rect_filled(b, 3.0, if over { egui::Color32::from_rgb(112, 200, 60) } else { theme::PLAY });
        theme::icon_play(&p, b.shrink(12.0), egui::Color32::WHITE);
    } else if !r.ready {
        p.rect_filled(b, 3.0, theme::ACCENT());
        theme::icon_download(&p, b.shrink(11.0), egui::Color32::WHITE);
    } else {
        p.rect_filled(b, 3.0, theme::BUTTON());
        theme::icon_play(&p, b.shrink(12.0), theme::WEAK);
    }
    let x = b.right() + 12.0;
    let line = |text: String, font: egui::FontId, color: egui::Color32, y: f32| {
        let mut job = egui::text::LayoutJob::simple_singleline(text, font, color);
        job.wrap = egui::text::TextWrapping::truncate_at_width(bar.right() - x - 10.0);
        let g = p.layout_job(job);
        p.galley(egui::pos2(x, y), g, color);
    };
    line(r.name.clone(), theme::semibold(14.0), egui::Color32::WHITE, bar.top() + 11.0);
    let hours = r.playtime_min.filter(|m| *m > 0).map(|m| trf!("Всего в игре: {}", "Total: {}", fmt_hours(m))).unwrap_or_else(|| tr!("Еще не запускалась", "Not played yet").into());
    line(hours, egui::FontId::proportional(12.0), theme::WEAK, bar.top() + 31.0);
    if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
        *out = Some(if over && can {
            Action::Play(r.appid)
        } else if over && !r.ready && !crate::custom::is_custom(r.appid) {
            Action::AskInstall(r.appid, r.name.clone())
        } else {
            Action::Page(r.appid)
        });
    }
}

/// A game without a cover: its icon in the middle and the name under it.
fn placeholder(p: &egui::Painter, rect: egui::Rect, r: &Row, covers: &Covers, font: egui::FontId, color: egui::Color32) {
    let mut job = egui::text::LayoutJob::simple(r.name.clone(), font, color, rect.width() - 16.0);
    job.halign = egui::Align::Center;
    job.wrap.max_rows = 4;
    job.wrap.break_anywhere = false;
    let g = p.layout_job(job);
    let icon = match covers.icon(r.appid) {
        Cover::Ready(t) => Some(t),
        _ => None,
    };
    let ih = if icon.is_some() { 44.0 } else { 0.0 };
    let top = rect.center().y - (g.size().y + ih) / 2.0;
    if let Some(t) = icon {
        p.image(t.id(), egui::Rect::from_center_size(egui::pos2(rect.center().x, top + 16.0), egui::vec2(32.0, 32.0)), egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), egui::Color32::WHITE);
    }
    p.galley(egui::pos2(rect.center().x, top + ih), g, color);
}

/// `section` - where the tile is (1 the grid, 10 + n the shelf n): one game can be in both, and
/// each has its own hover animation - otherwise both were highlighted.
fn tile_ui(ui: &mut egui::Ui, r: &Row, c: &Ctx, covers: &Covers, tile: egui::Vec2, section: u8, out: &mut Option<Action>) {
    // The grid slot is normal size, but clicks and hover are caught on an enlarged area: otherwise
    // at the edge of an enlarged tile (and its button) the pointer "fell out" of hover and the button vanished.
    let (base, _) = ui.allocate_exact_size(tile, egui::Sense::hover());
    let resp = ui.interact(base.expand2(base.size() * 0.03), egui::Id::new(("tile", section, r.appid)), egui::Sense::click());
    // On hover the whole tile smoothly grows a little (as in Steam) together with the button. It is the same
    // image, just bigger; repainting happens only during the animation (0.15 s).
    let t = ui.ctx().animate_bool_with_time(egui::Id::new(("tile_zoom", section, r.appid)), resp.hovered(), 0.15);
    let rect = base.expand2(base.size() * 0.03 * t);
    let painter = ui.painter().clone();
    match covers.get(r.appid) {
        Cover::Ready(tex) => {
            let tint = if r.installed { egui::Color32::WHITE } else { egui::Color32::from_gray(110 + (40.0 * t) as u8) };
            painter.image(tex.id(), rect, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), tint);
        }
        cover => {
            // While loading - a dark card; without a cover - the game icon and its name.
            theme::vgradient_rect(&painter, rect, egui::Color32::from_rgb(56, 68, 86), egui::Color32::from_rgb(33, 40, 51));
            if !matches!(cover, Cover::Loading) {
                placeholder(&painter, rect, r, covers, theme::semibold(13.5), theme::TEXT);
            }
        }
    }
    if c.installing_now(r.appid) {
        painter.rect_filled(rect, 0.0, egui::Color32::from_black_alpha(120));
        painter.text(rect.center(), egui::Align2::CENTER_CENTER, tr!("загрузка…", "loading…"), egui::FontId::proportional(14.0), egui::Color32::WHITE);
    }
    collections_menu(&resp, r, c, out);
    // As in Steam: nothing under the cover; on hover a button in the corner: green "Play" for
    // installed games, blue "Install" for non-installed ones. Clicking the button - the action,
    // clicking the rest of the cover - the game page.
    let hover = resp.hovered();
    let mut button_hit: Option<Action> = None;
    let can_play = c.can_play(r);
    let can_install = !r.installed && c.logged_in && !c.installing_now(r.appid) && !crate::custom::is_custom(r.appid);
    if hover && (can_play || can_install) {
        let s = 34.0 * (1.0 + 0.03 * t);
        let b = egui::Rect::from_min_size(egui::pos2(rect.left() + 8.0, rect.bottom() - 8.0 - s), egui::vec2(s, s));
        let over = ui.input(|i| i.pointer.hover_pos()).is_some_and(|p| b.contains(p));
        let (cx, cy) = (b.center().x, b.center().y);
        if can_play {
            painter.rect_filled(b, 4.0, if over { egui::Color32::from_rgb(112, 190, 38) } else { theme::PLAY });
            painter.add(egui::Shape::convex_polygon(
                vec![egui::pos2(cx - 4.0, cy - 8.0), egui::pos2(cx + 10.0, cy), egui::pos2(cx - 4.0, cy + 8.0)],
                egui::Color32::WHITE,
                egui::Stroke::NONE,
            ));
            if over {
                button_hit = Some(Action::Play(r.appid));
            }
        } else {
            // Blue button with a down arrow (download), like "Install" in Steam.
            painter.rect_filled(b, 4.0, if over { egui::Color32::from_rgb(71, 160, 240) } else { theme::ACCENT() });
            let st = egui::Stroke::new(2.5_f32, egui::Color32::WHITE);
            painter.line_segment([egui::pos2(cx, cy - 9.0), egui::pos2(cx, cy + 5.0)], st);
            painter.line_segment([egui::pos2(cx - 6.0, cy - 1.0), egui::pos2(cx, cy + 5.0)], st);
            painter.line_segment([egui::pos2(cx + 6.0, cy - 1.0), egui::pos2(cx, cy + 5.0)], st);
            painter.line_segment([egui::pos2(cx - 8.0, cy + 10.0), egui::pos2(cx + 8.0, cy + 10.0)], st);
            if over {
                button_hit = Some(Action::AskInstall(r.appid, r.name.clone()));
            }
        }
    }
    if resp
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(format!(
            "{}{}{}",
            r.name,
            r.playtime_min.filter(|m| *m > 0).map(|m| format!("\n{}", fmt_hours(m))).unwrap_or_default(),
            if r.family { format!("\n{}", family_text(r, c)) } else { String::new() }
        ))
        .clicked()
    {
        *out = Some(button_hit.unwrap_or(Action::Page(r.appid)));
    }
}

/// Right-click menu, ordered as in Steam: the green "PLAY", favorites, "Add to", "Manage", and
/// "Properties" at the end; "Go to" holds the pages of the game.
fn collections_menu(resp: &egui::Response, r: &Row, c: &Ctx, out: &mut Option<Action>) {
    // The selected action goes through a RefCell: both buttons and nested submenus use it.
    let pick: std::cell::RefCell<Option<Action>> = std::cell::RefCell::new(None);
    resp.context_menu(|ui| {
        theme::menu_style(ui);
        let custom = crate::custom::is_custom(r.appid);
        if c.running == Some(r.appid) {
            if theme::menu_play(ui, true, tr!("Остановить", "Stop"), theme::icon_stop, true) {
                *pick.borrow_mut() = Some(Action::Stop(r.appid));
            }
        } else if c.installing_now(r.appid) {
            if theme::menu_play(ui, true, tr!("Пауза", "Pause"), theme::icon_pause, true) {
                *pick.borrow_mut() = Some(Action::Pause(r.appid));
            }
        } else if r.ready && c.needs_update(r) {
            // As in Steam: a game with an update waiting offers the update first.
            if theme::menu_play(ui, !c.launching, tr!("Обновить", "Update"), theme::icon_download, true) {
                *pick.borrow_mut() = Some(Action::Update(r.appid));
            }
            if theme::menu_item_on(ui, c.can_play(r), tr!("Играть", "Play")) {
                *pick.borrow_mut() = Some(Action::Play(r.appid));
            }
        } else if r.ready || custom {
            if theme::menu_play(ui, c.can_play(r), tr!("Играть", "Play"), theme::icon_play, false) {
                *pick.borrow_mut() = Some(Action::Play(r.appid));
            }
        } else if c.logged_in {
            let text = if r.installed { tr!("Продолжить", "Resume") } else { tr!("Установить", "Install") };
            if theme::menu_play(ui, !c.installing_now(r.appid), text, theme::icon_download, true) {
                *pick.borrow_mut() = Some(Action::Install(r.appid, r.name.clone()));
            }
        }
        menu_items(ui, r, c, &pick, false);
    });
    if let Some(a) = pick.into_inner() {
        *out = Some(a);
    }
}

/// What can be done with a game besides playing it: collections, files, pages, properties.
/// `page` - on the page of the game, where the pages have links of their own.
fn menu_items(ui: &mut egui::Ui, r: &Row, c: &Ctx, pick: &std::cell::RefCell<Option<Action>>, page: bool) {
    let item = |ui: &mut egui::Ui, enabled: bool, text: &str, act: Action| {
        if theme::menu_item_on(ui, enabled, text) {
            *pick.borrow_mut() = Some(act);
        }
    };
    let custom = crate::custom::is_custom(r.appid);
    {
        let holds = |id: &str| c.collections.iter().any(|k| k.id == id && k.apps.contains(&r.appid));
        if !custom && c.logged_in {
            let fav = holds("favorite");
            let text = if fav { tr!("Убрать из избранного", "Remove from Favorites") } else { tr!("Добавить в избранное", "Add to Favorites") };
            item(ui, true, text, Action::Collection { id: "favorite".into(), appid: r.appid, add: !fav });
            ui.menu_button(tr!("Добавить в", "Add to"), |ui| {
                theme::menu_style(ui);
                for coll in c.collections.iter().filter(|k| k.id != "favorite" && k.id != "hidden") {
                    let inside = coll.apps.contains(&r.appid);
                    if coll.dynamic {
                        ui.add_enabled(false, egui::Button::new(&coll.name))
                            .on_disabled_hover_text(tr!("Динамическая коллекция (по фильтру) - меняется только в Steam", "Dynamic collection (by filter) - changes only in Steam"));
                    } else if theme::menu_check(ui, inside, &coll.name) {
                        *pick.borrow_mut() = Some(Action::Collection { id: coll.id.clone(), appid: r.appid, add: !inside });
                    }
                }
                if c.collections.iter().any(|k| k.id != "favorite" && k.id != "hidden") {
                    theme::menu_sep(ui);
                }
                // The new collection name field lives in egui's temporary memory.
                let id = egui::Id::new("game_menu_new_collection");
                let mut name = ui.data_mut(|d| d.get_temp::<String>(id)).unwrap_or_default();
                ui.horizontal(|ui| {
                    ui.add_space(10.0);
                    let f = ui.add(egui::TextEdit::singleline(&mut name).hint_text(tr!("Новая коллекция", "New collection")).desired_width(130.0));
                    let enter = f.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if (ui.add_enabled(!name.trim().is_empty(), egui::Button::new(tr!("Создать", "Create"))).clicked() || enter) && !name.trim().is_empty() {
                        *pick.borrow_mut() = Some(Action::NewCollection { name: name.trim().to_string(), appid: r.appid });
                        name.clear();
                        ui.close_menu();
                    }
                });
                ui.data_mut(|d| d.insert_temp(id, name));
            });
        }
        ui.menu_button(tr!("Управление", "Manage"), |ui| {
            theme::menu_style(ui);
            if r.ready || custom {
                item(ui, true, tr!("Ярлык на рабочий стол", "Add desktop shortcut"), Action::Shortcut(r.appid, r.name.clone()));
            }
            if r.installed {
                item(ui, true, tr!("Открыть папку игры", "Browse local files"), Action::Folder(r.appid));
            }
            if r.ready && !custom {
                item(ui, !c.installing && c.running != Some(r.appid), tr!("Резервная копия файлов игры...", "Back up game files..."), Action::Backup(r.appid));
            }
            item(ui, true, tr!("Свои картинки...", "Set custom artwork..."), Action::Art(r.appid, r.name.clone()));
            item(ui, true, tr!("Заметка...", "Note..."), Action::Note(r.appid, r.name.clone()));
            if !custom && c.logged_in && !r.family {
                let private = c.net.prefs.private.contains(&r.appid);
                let text = if private { tr!("Больше не личная", "Remove private mark") } else { tr!("Отметить как личную", "Mark as private") };
                item(ui, true, text, Action::Private(r.appid, !private));
            }
            if !custom && c.logged_in {
                let hidden = holds("hidden");
                let text = if hidden { tr!("Больше не скрывать", "Remove from hidden") } else { tr!("Скрыть эту игру", "Hide this game") };
                item(ui, true, text, Action::Collection { id: "hidden".into(), appid: r.appid, add: !hidden });
            }
            if theme::menu_item(ui, tr!("Копировать название", "Copy game title")) {
                ui.ctx().copy_text(r.name.clone());
            }
            if r.installed || custom {
                theme::menu_sep(ui);
                let (text, enabled) = if custom {
                    (tr!("Убрать из библиотеки...", "Remove from library..."), c.running != Some(r.appid))
                } else {
                    (tr!("Удалить...", "Uninstall..."), !c.installing_now(r.appid) && c.running != Some(r.appid))
                };
                item(ui, enabled, text, Action::Uninstall(r.appid, r.name.clone()));
            }
        });
        if !custom && !page {
            ui.menu_button(tr!("Перейти", "Go to"), |ui| {
                theme::menu_style(ui);
                item(ui, true, tr!("Страница игры", "Game page"), Action::Page(r.appid));
                item(ui, true, tr!("Страница в магазине", "Store page"), Action::Store(r.appid));
                item(ui, c.logged_in, tr!("Центр сообщества", "Community Hub"), Action::Community(r.appid, r.name.clone()));
                item(ui, c.logged_in, tr!("Мастерская", "Workshop"), Action::Workshop(r.appid, r.name.clone()));
                item(ui, c.logged_in, tr!("Достижения", "Achievements"), Action::Achievements(r.appid, r.name.clone()));
                item(ui, true, tr!("Скриншоты", "Screenshots"), Action::Shots(r.appid));
            });
        }
        if r.installed || custom {
            theme::menu_sep(ui);
            item(ui, true, tr!("Свойства...", "Properties..."), Action::Props(r.appid, r.name.clone()));
        }
    }
}

/// Game list in the left column, as in Steam: icon and name; click - game page,
/// double click - "Play", right click - game menu.
///
/// `groups` - headers of the list: (first row, title); a click on a header folds its group.
pub fn sidebar(ui: &mut egui::Ui, rows: &[Row], groups: &[(usize, String)], c: &Ctx, covers: &Covers, selected: Option<u32>, icons: bool) -> Option<Action> {
    let mut out = None;
    let row_h = 22.0;
    let key = egui::Id::new("lib_groups_closed");
    let mut closed: std::collections::BTreeSet<String> = ui.data(|d| d.get_temp(key)).unwrap_or_default();
    // Lines of the list: Err - a header, Ok - a game.
    let mut lines: Vec<Result<usize, usize>> = Vec::with_capacity(rows.len() + groups.len());
    for (g, (from, title)) in groups.iter().enumerate() {
        lines.push(Err(g));
        if !closed.contains(title) {
            let to = groups.get(g + 1).map_or(rows.len(), |n| n.0);
            lines.extend((*from..to).map(Ok));
        }
    }
    // No spacing between rows, set BEFORE show_rows: it counts row height together with the spacing,
    // while rows are drawn back to back - otherwise empty space piled up at the bottom when scrolling.
    ui.spacing_mut().item_spacing.y = 0.0;
    egui::ScrollArea::vertical().auto_shrink([false, false]).show_rows(ui, row_h, lines.len(), |ui, range| {
        ui.spacing_mut().item_spacing.y = 0.0;
        for line in &lines[range] {
            let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), row_h), egui::Sense::click());
            let r = match line {
                Ok(i) => &rows[*i],
                Err(g) => {
                    let (from, title) = &groups[*g];
                    let n = groups.get(g + 1).map_or(rows.len(), |n| n.0) - from;
                    let shut = closed.contains(title);
                    let color = if resp.hovered() { egui::Color32::WHITE } else { theme::TEXT2 };
                    let mut job = theme::spaced(&format!("{} {}", if shut { "+" } else { "-" }, title.to_uppercase()), theme::semibold(11.5), color, 0.8);
                    job.append(&format!("  ({n})"), 0.0, egui::TextFormat { font_id: egui::FontId::proportional(11.0), color: theme::DIM, ..Default::default() });
                    job.wrap = egui::text::TextWrapping::truncate_at_width(rect.width() - 16.0);
                    let galley = ui.painter().layout_job(job);
                    ui.painter().galley(egui::pos2(rect.left() + 8.0, rect.center().y - galley.size().y / 2.0), galley, color);
                    // Right click, as in Steam: only this collection, fold it or all of them.
                    resp.context_menu(|ui| {
                        theme::menu_style(ui);
                        if groups.len() > 1 && c.collections.iter().any(|k| k.name == *title) {
                            if theme::menu_item(ui, trf!("Показать только «{title}»", "View only \"{title}\"")) {
                                out = Some(Action::OnlyGroup(title.clone()));
                            }
                            theme::menu_sep(ui);
                        }
                        if theme::menu_item(ui, if shut { tr!("Развернуть", "Expand") } else { tr!("Свернуть", "Collapse") }) && !closed.remove(title) {
                            closed.insert(title.clone());
                        }
                        if groups.len() > 1 {
                            if theme::menu_item(ui, tr!("Развернуть все", "Expand all")) {
                                closed.clear();
                            }
                            if theme::menu_item(ui, tr!("Свернуть все", "Collapse all")) {
                                closed.extend(groups.iter().map(|g| g.1.clone()));
                            }
                        }
                    });
                    if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() && !closed.remove(title) {
                        closed.insert(title.clone());
                    }
                    continue;
                }
            };
            let sel = selected == Some(r.appid);
            let p = ui.painter_at(rect);
            if sel {
                p.rect_filled(rect, 0.0, theme::SELECTED());
            } else if resp.hovered() {
                p.rect_filled(rect, 0.0, egui::Color32::from_rgb(52, 58, 69));
            }
            let mut x = rect.left() + 12.0;
            if icons {
                let ir = egui::Rect::from_min_size(egui::pos2(rect.left() + 12.0, rect.top() + 3.0), egui::vec2(16.0, 16.0));
                match covers.icon(r.appid) {
                    Cover::Ready(t) => {
                        let tint = if r.installed { egui::Color32::WHITE } else { egui::Color32::from_gray(130) };
                        p.image(t.id(), ir, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), tint);
                    }
                    _ => {
                        p.rect_filled(ir, 2.0, egui::Color32::from_rgb(52, 60, 73));
                    }
                }
                x = ir.right() + 7.0;
            }
            let (suffix, color) = if c.running == Some(r.appid) {
                (tr!(" - в игре", " - playing"), theme::PLAY_TEXT)
            } else if c.installing_now(r.appid) {
                (tr!(" - загрузка", " - downloading"), theme::ACCENT())
            } else if r.ready && c.needs_update(r) {
                (tr!(" - обновление", " - Update"), theme::LIGHT_BLUE)
            } else if r.installed && !r.ready {
                (if crate::custom::is_custom(r.appid) { tr!(" - файла нет", " - file is missing") } else { tr!(" - недокачана", " - not finished") }, theme::WEAK)
            } else if sel {
                ("", egui::Color32::WHITE)
            } else if r.installed {
                ("", theme::TEXT)
            } else {
                ("", theme::WEAK)
            };
            let name = format!("{}{suffix}", r.name);
            let galley = ui.fonts(|f| {
                let mut job = egui::text::LayoutJob::simple_singleline(name, egui::FontId::proportional(12.5), color);
                job.wrap = egui::text::TextWrapping::truncate_at_width(rect.right() - x - 4.0);
                f.layout_job(job)
            });
            // A cut-off name (narrow column, large scale): the full name on hover.
            let cut = galley.rows.first().is_some_and(|row| row.glyphs.len() < r.name.chars().count() || (row.glyphs.last().is_some_and(|g| g.chr == '…') && !r.name.ends_with('…')));
            p.galley(egui::pos2(x, rect.center().y - galley.size().y / 2.0), galley, color);
            collections_menu(&resp, r, c, &mut out);
            let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
            let resp = if cut { resp.on_hover_text(&r.name) } else { resp };
            if resp.double_clicked() && c.can_play(r) {
                out = Some(Action::Play(r.appid));
            } else if resp.double_clicked() && !r.ready && c.logged_in && !c.installing_now(r.appid) && !crate::custom::is_custom(r.appid) {
                // As in Steam: double click on a non-installed game - offer to install.
                out = Some(Action::AskInstall(r.appid, r.name.clone()));
            } else if resp.clicked() {
                out = Some(Action::Page(r.appid));
            }
        }
    });
    ui.data_mut(|d| d.insert_temp(key, closed));
    out
}

/// The big button of the game page, as in Steam: "PLAY" (green), "INSTALL" (blue), "UPDATE", "STOP".
pub(crate) fn big_main_button(ui: &mut egui::Ui, r: &Row, c: &Ctx, out: &mut Option<Action>) {
    let blue = (egui::Color32::from_rgb(71, 191, 255), egui::Color32::from_rgb(26, 68, 194));
    if c.running == Some(r.appid) {
        // While the game runs, "STOP" instead of "PLAY".
        let b = theme::action_button(ui, tr!("Остановить", "Stop"), blue.0, blue.1, None, true)
            .on_hover_text(tr!("Просит игру закрыться, как крестик окна или Alt+F4. Игра может спросить о сохранении.", "Asks the game to close, like the window's close button or Alt+F4. The game may ask about saving."));
        if b.clicked() {
            *out = Some(Action::Stop(r.appid));
        }
    } else if r.ready && c.launching && c.status_app == Some(r.appid) {
        theme::action_button(ui, tr!("Запуск...", "Starting..."), theme::PLAY, theme::PLAY_DARK, Some(theme::icon_play), false);
    } else if r.ready {
        let ok = c.can_play(r);
        let update = c.needs_update(r);
        if update {
            let u = theme::action_button(ui, tr!("Обновить", "Update"), blue.0, blue.1, Some(theme::icon_download), ok).on_hover_text(if c.update_via_steam {
                tr!("Есть обновление. Steam откроется незаметно, скачает его и закроется.", "An update is available. Steam opens unnoticed, downloads it and closes.")
            } else {
                tr!("Есть обновление. Vaporust скачает его сам, Steam не запускается.", "An update is available. Vaporust downloads it itself, Steam is not started.")
            });
            if u.clicked() {
                *out = Some(Action::Update(r.appid));
            }
            if ok && theme::icon_button(ui, theme::icon_play, false).on_hover_text(tr!("Играть, не дожидаясь обновления", "Play without waiting for the update")).clicked() {
                *out = Some(Action::Play(r.appid));
            }
        } else {
            let b = theme::action_button(ui, tr!("Играть", "Play"), theme::PLAY, theme::PLAY_DARK, Some(theme::icon_play), ok)
                .on_disabled_hover_text(tr!("Недоступно, пока идет запуск или установка", "Unavailable while a launch or installation is in progress"));
            if b.clicked() {
                *out = Some(Action::Play(r.appid));
            }
        }
    } else if c.installing_now(r.appid) {
        let b = theme::action_button(ui, tr!("Пауза", "Pause"), blue.0, blue.1, None, true)
            .on_hover_text(tr!("Поставить загрузку на паузу: скачанное сохранится", "Pause the download: what was downloaded is kept"));
        if b.clicked() {
            *out = Some(Action::Pause(r.appid));
        }
    } else {
        let queued = c.queued.contains(&r.appid);
        let text = if queued {
            tr!("В очереди", "Queued")
        } else if c.paused.contains(&r.appid) || r.installed {
            tr!("Продолжить", "Resume")
        } else {
            tr!("Установить", "Install")
        };
        let b = theme::action_button(ui, text, blue.0, blue.1, Some(theme::icon_download), c.logged_in && !c.launching && !queued)
            .on_hover_text(if c.installing { tr!("Сейчас идет другая загрузка - игра встанет в очередь", "Another download is running - the game will be queued") } else { tr!("Скачать игру", "Download the game") })
            .on_disabled_hover_text(tr!("Нужен вход в аккаунт; игра уже в очереди или качается", "An account login is needed; the game is already queued or downloading"));
        if b.clicked() {
            *out = Some(Action::Install(r.appid, r.name.clone()));
        }
    }
}

/// One number of the play bar: an icon, a capital label and the value under it; optionally a small bar.
struct Stat {
    icon: Option<theme::Icon>,
    label: &'static str,
    value: String,
    progress: Option<f32>,
}

/// The numbers of the play bar in one line, as in Steam: as many as fit, the most important first.
fn stats_line(ui: &mut egui::Ui, list: &[Stat], width: f32) {
    let gap = 20.0;
    let mut left = width;
    for s in list {
        // Painted in a plate of a fixed height: nested rows and columns put each stat at its own height.
        let head = ui.painter().layout_job(theme::spaced(&s.label.to_uppercase(), theme::semibold(11.0), theme::TEXT2, 0.5));
        let val = ui.painter().layout_no_wrap(s.value.clone(), egui::FontId::proportional(12.0), theme::WEAK);
        let icon_w = if s.icon.is_some() && width > 420.0 { 25.0 } else { 0.0 };
        let bar_w = if s.progress.is_some() && width > 300.0 { 64.0 } else { 0.0 };
        let w = icon_w + head.size().x.max(val.size().x + bar_w);
        if w > left {
            continue;
        }
        left -= w + gap;
        let (r, _) = ui.allocate_exact_size(egui::vec2(w, 36.0), egui::Sense::hover());
        ui.add_space(gap);
        let p = ui.painter();
        if let (Some(f), true) = (s.icon, icon_w > 0.0) {
            f(p, egui::Rect::from_center_size(egui::pos2(r.left() + 9.0, r.center().y), egui::vec2(18.0, 18.0)), theme::WEAK);
        }
        let x = r.left() + icon_w;
        let (hh, vh, vw) = (head.size().y, val.size().y, val.size().x);
        let top = r.center().y - (hh + vh + 1.0) / 2.0;
        p.galley(egui::pos2(x, top), head, theme::TEXT2);
        p.galley(egui::pos2(x, top + hh + 1.0), val, theme::WEAK);
        if let (Some(f), true) = (s.progress, bar_w > 0.0) {
            let bar = egui::Rect::from_min_size(egui::pos2(x + vw + 8.0, top + hh + vh / 2.0 - 1.0), egui::vec2(56.0, 4.0));
            p.rect_filled(bar, 2.0, theme::TRACK);
            p.rect_filled(bar.with_max_x(bar.left() + bar.width() * f.clamp(0.0, 1.0)), 2.0, theme::ACCENT());
        }
    }
}

/// A box of the right column of the game page: a capital title and a plate.
fn side_box(ui: &mut egui::Ui, title: &str, add: impl FnOnce(&mut egui::Ui)) {
    theme::caps_title(ui, title, None);
    ui.add_space(4.0);
    egui::Frame::none().fill(theme::CARD()).rounding(2.0).inner_margin(egui::Margin::same(10.0)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        add(ui);
    });
    ui.add_space(14.0);
}

/// Width of a link of the band.
fn band_width(ui: &egui::Ui, text: &str) -> f32 {
    ui.painter().layout_no_wrap(text.to_string(), egui::FontId::proportional(12.5), egui::Color32::WHITE).size().x + 18.0
}

/// A link of the game page band ("Store Page", "Workshop"...).
fn band_link(ui: &mut egui::Ui, text: &str, hint: &str) -> egui::Response {
    let galley = ui.painter().layout_no_wrap(text.to_string(), egui::FontId::proportional(12.5), egui::Color32::WHITE);
    let (rect, resp) = ui.allocate_exact_size(galley.size() + egui::vec2(18.0, 14.0), egui::Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let color = if resp.hovered() { egui::Color32::WHITE } else { theme::TEXT2 };
    ui.painter().galley_with_override_text_color(rect.center() - galley.size() / 2.0, galley, color);
    if hint.is_empty() {
        resp
    } else {
        resp.on_hover_text(hint)
    }
}

/// Game page data that comes from the network.
pub struct PageData<'a> {
    pub achievements: Option<&'a Result<Vec<steam::steam_client::GameAchievement>, String>>,
    pub news: Option<&'a Vec<crate::newsfeed::FeedItem>>,
    pub players: Option<i32>,
    /// Store info (developer, publisher, release date).
    pub info: Option<&'a steam::steam_client::StoreAppInfo>,
    /// From the public store API: genres, trailer, support page.
    pub genres: &'a [String],
    /// "Single-player", "Steam Cloud"... with their Steam numbers.
    pub features: &'a [(u32, String)],
    pub trailer: Option<&'a str>,
    pub support: Option<&'a str>,
    /// Own note for the game.
    pub note: &'a str,
    /// Screenshots of the game on this PC, newest first.
    pub shots: &'a [crate::shots::LocalShot],
    /// Friends who have, play or want the game.
    pub friends: Option<&'a crate::store::FriendsPlay>,
}

/// Game page in the library, laid out as in Steam: the background with the game logo, the play bar
/// (button, stats, gear / info / favorite), the band of links, then two columns: news and DLC on the
/// left; friends, achievements, information, collections and the note on the right.
pub fn page(ui: &mut egui::Ui, r: &Row, c: &Ctx, covers: &Covers, d: &PageData, covers_on: bool) -> Option<Action> {
    let mut out = None;
    let steam_game = !crate::custom::is_custom(r.appid);
    let view = ui.available_rect_before_wrap();
    let mut bar_end = 0.0;
    let mut area = egui::ScrollArea::vertical().id_salt(("game_page", r.appid)).auto_shrink([false, false]);
    let up = egui::Id::new("game_page_up");
    if ui.data_mut(|d| d.remove_temp::<bool>(up)).is_some() {
        area = area.vertical_scroll_offset(0.0);
    }
    let shown = area.show(ui, |ui| {
        let page_top = ui.min_rect().top();
        ui.spacing_mut().item_spacing.y = 0.0;
        // ----- Background with the logo -----
        let w = ui.available_width();
        let hero = covers_on.then(|| covers.hero(r.appid));
        let plain = !steam_game && !matches!(hero, Some(Cover::Ready(_)));
        let h = if plain { 130.0 } else if covers_on { (w / 3.2).clamp(150.0, 300.0) } else { 70.0 };
        let (rect, _) = ui.allocate_exact_size(egui::vec2(w, h), egui::Sense::hover());
        let painter = ui.painter_at(rect);
        match hero {
            _ if plain => {}
            Some(Cover::Ready(tex)) => {
                let s = tex.size_vec2();
                let vis = (s.x / w * h / s.y).min(1.0);
                let uv = egui::Rect::from_min_max(egui::pos2(0.0, (1.0 - vis) / 2.0), egui::pos2(1.0, (1.0 + vis) / 2.0));
                painter.image(tex.id(), rect, uv, egui::Color32::WHITE);
            }
            _ => theme::vgradient_rect(&painter, rect, egui::Color32::from_rgb(42, 52, 66), theme::BG()),
        }
        // The logo in the lower left, as in Steam; without it - the name.
        let logo = if covers_on { covers.logo(r.appid) } else { Cover::Missing };
        match logo {
            Cover::Ready(tex) => {
                let s = tex.size_vec2();
                let max = egui::vec2((w * 0.36).min(380.0), h * 0.55);
                let k = (max.x / s.x).min(max.y / s.y);
                let size = s * k;
                let lr = egui::Rect::from_min_size(egui::pos2(rect.left() + 24.0, rect.bottom() - 18.0 - size.y), size);
                painter.image(tex.id(), lr, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), egui::Color32::WHITE);
            }
            _ if plain => {
                let mut j = egui::text::LayoutJob::simple_singleline(crate::richtext::fix(ui, &r.name), theme::light(44.0), egui::Color32::WHITE);
                j.wrap = egui::text::TextWrapping::truncate_at_width(w - 40.0);
                let g = painter.layout_job(j);
                painter.galley(egui::pos2(rect.left() + 16.0, rect.bottom() - 12.0 - g.size().y), g, egui::Color32::WHITE);
            }
            _ => {
                theme::vgradient_rect(
                    &painter,
                    egui::Rect::from_min_max(egui::pos2(rect.left(), rect.bottom() - 60.0f32.min(h)), rect.max),
                    egui::Color32::from_black_alpha(0),
                    egui::Color32::from_black_alpha(170),
                );
                painter.text(egui::pos2(rect.left() + 20.0, rect.bottom() - 14.0), egui::Align2::LEFT_BOTTOM, &r.name, theme::semibold(26.0), egui::Color32::WHITE);
            }
        }

        // "VR required", as on the Steam page of such games.
        let vr = d.features.iter().find_map(|f| match f.0 {
            54 => Some(tr!("Нужен шлем VR", "VR required")),
            53 | 31 => Some(tr!("Поддерживает VR", "VR supported")),
            _ => None,
        });
        if let Some(t) = vr {
            let g = painter.layout_no_wrap(t.into(), theme::semibold(12.0), egui::Color32::WHITE);
            let q = egui::Rect::from_min_size(egui::pos2(rect.right() - g.size().x - 34.0, rect.bottom() - 34.0), g.size() + egui::vec2(18.0, 8.0));
            painter.rect_filled(q, 2.0, egui::Color32::from_black_alpha(190));
            painter.galley(q.min + egui::vec2(9.0, 4.0), g, egui::Color32::WHITE);
        }

        // ----- Play bar -----
        let info_id = egui::Id::new("game_info_open");
        let info = steam_game && ui.data(|d| d.get_temp::<bool>(info_id)).unwrap_or(false);
        let bar = egui::Frame::none().fill(egui::Color32::from_rgb(29, 34, 41)).inner_margin(egui::Margin { left: 16.0, right: 16.0, top: 10.0, bottom: 10.0 });
        bar.show(ui, |ui| {
            ui.set_width(ui.available_width());
            let mut stats: Vec<Stat> = Vec::new();
            if r.last_played > 0 {
                stats.push(Stat { icon: None, label: tr!("Последний запуск", "Last played"), value: fmt_day(r.last_played), progress: None });
            }
            if let Some(m) = r.playtime_min.filter(|m| *m > 0) {
                stats.push(Stat { icon: Some(theme::icon_clock), label: tr!("Время в игре", "Play time"), value: fmt_hours(m), progress: None });
            }
            if let Some(Ok(list)) = d.achievements.filter(|a| a.as_ref().is_ok_and(|l| !l.is_empty())) {
                let done = list.iter().filter(|a| a.unlocked).count();
                stats.push(Stat { icon: None, label: tr!("Достижения", "Achievements"), value: format!("{done}/{}", list.len()), progress: Some(done as f32 / list.len() as f32) });
            }
            if r.size > 0 {
                stats.push(Stat { icon: None, label: tr!("На диске", "Disk space"), value: net::fmt_bytes(r.size), progress: None });
            }
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                ui.scope(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    big_main_button(ui, r, c, &mut out);
                });
                ui.add_space(20.0);
                let icons = if steam_game { 112.0 } else { 40.0 };
                stats_line(ui, &stats, ui.available_width() - icons);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    if steam_game {
                        let fav = c.collections.iter().find(|k| k.id == "favorite");
                        if let Some(f) = fav {
                            let on = f.apps.contains(&r.appid);
                            let hint = if on { tr!("Убрать из избранного", "Remove from favorites") } else { tr!("В избранное", "Add to favorites") };
                            if theme::icon_button(ui, theme::icon_heart, on).on_hover_text(hint).clicked() {
                                out = Some(Action::Collection { id: f.id.clone(), appid: r.appid, add: !on });
                            }
                        }
                        if theme::icon_button(ui, theme::icon_info, info).on_hover_text(tr!("Сведения об игре", "Game information")).clicked() {
                            ui.data_mut(|d| d.insert_temp(info_id, !info));
                        }
                    }
                    if (r.installed || !steam_game)
                        && theme::icon_button(ui, theme::icon_gear, false)
                            .on_hover_text(tr!("Свойства: параметры запуска, язык, беты, файлы, DLC, облако", "Properties: launch options, language, betas, files, DLC, cloud"))
                            .clicked()
                        {
                            out = Some(Action::Props(r.appid, r.name.clone()));
                        }
                });
            });
            if c.launching && c.status_app == Some(r.appid) && !c.status.is_empty() {
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if c.running != Some(r.appid) {
                        crate::spin::spinner(ui);
                    }
                    ui.label(egui::RichText::new(c.status).size(12.5).color(theme::WEAK));
                });
            } else if r.family {
                ui.add_space(6.0);
                ui.label(egui::RichText::new(family_text(r, c)).size(12.5).color(theme::WEAK));
            }
        });

        bar_end = ui.min_rect().bottom() - page_top;
        if info {
            info_panel(ui, r, c, d, covers);
        }

        // ----- Band of links -----
        let pad = 16.0;
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            ui.add_space(pad);
            egui::Frame::none().fill(egui::Color32::from_rgb(38, 45, 54)).rounding(2.0).inner_margin(egui::Margin::symmetric(6.0, 0.0)).show(ui, |ui| {
                ui.set_width(ui.available_width() - pad);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(4.0, 0.0);
                    let name = || r.name.clone();
                    let links = if steam_game {
                        vec![
                            (tr!("Страница в магазине", "Store Page"), Action::Store(r.appid)),
                            (tr!("Центр сообщества", "Community Hub"), Action::Community(r.appid, name())),
                            (tr!("Обсуждения", "Discussions"), Action::Hub(r.appid, name(), 0)),
                            (tr!("Руководства", "Guides"), Action::Hub(r.appid, name(), 1)),
                            (tr!("Мастерская", "Workshop"), Action::Workshop(r.appid, name())),
                            (tr!("Достижения", "Achievements"), Action::Achievements(r.appid, name())),
                            (tr!("Скриншоты", "Screenshots"), Action::Shots(r.appid)),
                        ]
                    } else {
                        vec![(tr!("Изменить или убрать...", "Edit or remove..."), Action::Props(r.appid, name()))]
                    };
                    // One line: what does not fit goes to the menu at its end.
                    let more = tr!("Еще...", "More...");
                    let mut left = ui.available_width() - band_width(ui, more);
                    let mut rest = Vec::new();
                    for (text, act) in links {
                        let w = band_width(ui, text) + 4.0;
                        if rest.is_empty() && w <= left {
                            left -= w;
                            if band_link(ui, text, "").clicked() {
                                out = Some(act);
                            }
                        } else {
                            rest.push((text, act));
                        }
                    }
                    ui.spacing_mut().button_padding = egui::vec2(9.0, 7.0);
                    let b = egui::Button::new(egui::RichText::new(more).size(12.5).color(theme::TEXT2)).frame(false);
                    egui::menu::menu_custom_button(ui, b, |ui| {
                        theme::menu_style(ui);
                        let pick = std::cell::RefCell::new(None);
                        for (text, act) in rest {
                            if theme::menu_item(ui, text) {
                                *pick.borrow_mut() = Some(act);
                            }
                        }
                        if steam_game {
                            if c.logged_in {
                                if theme::menu_item(ui, tr!("Магазин очков", "Points Shop")) {
                                    *pick.borrow_mut() = Some(Action::Points);
                                }
                                if theme::menu_item(ui, tr!("Торговая площадка", "Community Market")) {
                                    *pick.borrow_mut() = Some(Action::Market);
                                }
                            }
                            if theme::menu_item(ui, tr!("Поддержка", "Support")) {
                                crate::route::open(d.support.map(str::to_string).unwrap_or_else(|| format!("https://help.steampowered.com/wizard/HelpWithGame/?appid={}", r.appid)));
                            }
                            if let Some(t) = d.trailer {
                                if theme::menu_item(ui, tr!("Трейлер", "Trailer")) {
                                    crate::trailer::open(ui.ctx(), t, &r.name);
                                }
                            }
                            if !r.installed && c.logged_in && theme::menu_item(ui, tr!("Уже скачана...", "Already downloaded...")) {
                                *pick.borrow_mut() = Some(Action::Import(r.appid, name()));
                            }
                            theme::menu_sep(ui);
                        }
                        menu_items(ui, r, c, &pick, true);
                        if steam_game {
                            crate::pluginhost::game_menu(ui, r.appid);
                        }
                        if let Some(a) = pick.into_inner() {
                            out = Some(a);
                        }
                    });
                });
            });
        });
        ui.add_space(14.0);

        // ----- Two columns -----
        let total = ui.available_width() - pad * 2.0;
        let two = total >= 640.0;
        let right_w = if two { (total * 0.36).clamp(230.0, 380.0) } else { total };
        let left_w = if two { total - right_w - 18.0 } else { total };
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.add_space(pad);
            ui.vertical(|ui| {
                ui.set_width(left_w);
                ui.spacing_mut().item_spacing = egui::vec2(8.0, 4.0);
                if !two {
                    // One column: people and achievements first, then the feed, the rest after it.
                    people_and_achievements(ui, r, c, d, &mut out);
                }
                left_column(ui, r, c, d, &mut out);
                if !two {
                    ui.add_space(10.0);
                    right_column(ui, r, c, d, &mut out);
                }
            });
            if two {
                ui.add_space(18.0);
                ui.vertical(|ui| {
                    ui.set_width(right_w);
                    ui.spacing_mut().item_spacing = egui::vec2(8.0, 4.0);
                    people_and_achievements(ui, r, c, d, &mut out);
                    right_column(ui, r, c, d, &mut out);
                });
            }
        });
        if steam_game && c.logged_in && !crate::demo::on() {
            community_part(ui, r, c, pad, &mut out);
        }
        // "Scroll to top", as in Steam, when the page is long.
        if ui.min_rect().height() > view.height() * 1.6 {
            ui.add_space(6.0);
            ui.vertical_centered(|ui| {
                if ui.button(tr!("Наверх", "Scroll to top")).clicked() {
                    ui.data_mut(|d| d.insert_temp(up, true));
                }
            });
        }
        ui.add_space(16.0);
    });

    // The play bar stays on top when the page is scrolled past it: the icon, name, button.
    if shown.state.offset.y > bar_end - 6.0 {
        let bar = egui::Rect::from_min_size(view.min, egui::vec2(view.width() - 12.0, 48.0));
        ui.painter().rect_filled(bar, 0.0, egui::Color32::from_rgb(29, 34, 41));
        ui.painter().hline(bar.x_range(), bar.bottom(), egui::Stroke::new(1.0_f32, egui::Color32::from_black_alpha(120)));
        // Clicks on the bar do not reach the page under it.
        ui.interact(bar, ui.id().with("sticky_bar"), egui::Sense::click());
        let mut top = ui.new_child(egui::UiBuilder::new().max_rect(bar.shrink2(egui::vec2(16.0, 4.0))).layout(egui::Layout::left_to_right(egui::Align::Center)));
        top.spacing_mut().item_spacing.x = 8.0;
        big_main_button(&mut top, r, c, &mut out);
        top.add_space(6.0);
        if let Cover::Ready(t) = covers.icon(r.appid) {
            let (q, _) = top.allocate_exact_size(egui::vec2(20.0, 20.0), egui::Sense::hover());
            top.painter().image(t.id(), q, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), egui::Color32::WHITE);
        }
        top.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if (r.installed || !steam_game) && theme::icon_button(ui, theme::icon_gear, false).on_hover_text(tr!("Свойства", "Properties")).clicked() {
                out = Some(Action::Props(r.appid, r.name.clone()));
            }
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                ui.add(egui::Label::new(egui::RichText::new(&r.name).font(theme::semibold(15.0)).color(egui::Color32::WHITE)).truncate());
            });
        });
    }
    out
}

/// One line of the activity feed of the game page.
enum Event<'a> {
    News(&'a crate::newsfeed::FeedItem),
    /// Own achievements unlocked on one day.
    Unlocked(Vec<&'a steam::steam_client::GameAchievement>),
}

/// The feed of the game page, as in Steam: news and own achievements by days.
fn activity(ui: &mut egui::Ui, r: &Row, items: &[crate::newsfeed::FeedItem], d: &PageData, out: &mut Option<Action>) {
    use chrono::{Local, TimeZone};
    let day = |t: u64| Local.timestamp_opt(t as i64, 0).single().map(|x| x.date_naive());
    let mut list: Vec<(u64, Event)> = items.iter().map(|n| (n.date, Event::News(n))).collect();
    if let Some(Ok(all)) = d.achievements {
        let mut mine: Vec<_> = all.iter().filter(|a| a.unlocked && a.unlock_time.is_some_and(|t| t > 0)).collect();
        mine.sort_by_key(|a| std::cmp::Reverse(a.unlock_time));
        let mut i = 0;
        while i < mine.len() {
            let first = day(mine[i].unlock_time.unwrap_or(0) as u64);
            let n = mine[i..].iter().take_while(|a| day(a.unlock_time.unwrap_or(0) as u64) == first).count();
            list.push((mine[i].unlock_time.unwrap_or(0) as u64, Event::Unlocked(mine[i..i + n].to_vec())));
            i += n;
        }
    }
    list.sort_by_key(|x| std::cmp::Reverse(x.0));
    let key = egui::Id::new(("activity_shown", r.appid));
    let shown: usize = ui.data(|m| m.get_temp(key)).unwrap_or(8);
    let mut last = None;
    for (t, e) in list.iter().take(shown) {
        let this = day(*t);
        if last != Some(this) {
            last = Some(this);
            ui.add_space(4.0);
            let g = ui.painter().layout_job(theme::spaced(&crate::fmt_day_long(*t).to_uppercase(), theme::semibold(11.5), theme::WEAK, 0.6));
            let (q, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 18.0), egui::Sense::hover());
            let end = q.left() + g.size().x + 10.0;
            ui.painter().galley(egui::pos2(q.left(), q.center().y - g.size().y / 2.0), g, theme::WEAK);
            ui.painter().hline(end..=q.right(), q.center().y + 1.0, egui::Stroke::new(1.0_f32, egui::Color32::from_rgba_unmultiplied(103, 112, 123, 70)));
        }
        match e {
            Event::News(n) => {
                if crate::newsfeed::activity_row(ui, n) == crate::newsfeed::CardClick::Read {
                    crate::storewin::UI_REQ.locked().push(crate::storewin::UiReq::News((*n).clone()));
                }
            }
            Event::Unlocked(got) => {
                egui::Frame::none().fill(theme::CARD()).rounding(3.0).inner_margin(egui::Margin::same(12.0)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    let head = if got.len() == 1 { tr!("Получено достижение", "Achievement unlocked").to_string() } else { trf!("Получено достижений: {}", "Achievements unlocked: {}", got.len()) };
                    ui.label(egui::RichText::new(head).size(12.0).color(theme::LIGHT_BLUE));
                    ui.add_space(2.0);
                    for a in got.iter().take(4) {
                        achievement_line(ui, a);
                    }
                    if got.len() > 4 && theme::text_link(ui, &trf!("Еще {}", "{} more", got.len() - 4)).clicked() {
                        *out = Some(Action::Achievements(r.appid, r.name.clone()));
                    }
                });
            }
        }
        ui.add_space(6.0);
    }
    if list.len() > shown {
        ui.vertical_centered(|ui| {
            if ui.button(tr!("Показать еще", "Load more activity")).clicked() {
                ui.data_mut(|m| m.insert_temp(key, shown + 10));
            }
        });
    } else if !list.is_empty() {
        ui.vertical_centered(|ui| ui.label(egui::RichText::new(tr!("Конец активности", "End of Activity")).size(12.0).color(theme::DIM)));
    }
}

/// An achievement in one line: the picture, name and description.
fn achievement_line(ui: &mut egui::Ui, a: &steam::steam_client::GameAchievement) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 40.0), egui::Sense::hover());
    if !ui.is_rect_visible(rect) {
        return;
    }
    let ir = egui::Rect::from_min_size(rect.min + egui::vec2(0.0, 2.0), egui::vec2(36.0, 36.0));
    ui.painter().rect_filled(ir, 2.0, theme::BUTTON());
    egui::Image::new(if a.unlocked { a.icon_unlocked.as_str() } else { a.icon_locked.as_str() }).rounding(2.0).paint_quiet(ui, ir);
    let line = |text: &str, font: egui::FontId, color: egui::Color32, y: f32| {
        let mut job = egui::text::LayoutJob::simple_singleline(crate::richtext::fix(ui, text), font, color);
        job.wrap = egui::text::TextWrapping::truncate_at_width(rect.right() - ir.right() - 12.0);
        let g = ui.painter().layout_job(job);
        ui.painter().galley(egui::pos2(ir.right() + 10.0, y), g, color);
    };
    line(&a.name, theme::semibold(13.0), theme::TEXT, rect.top() + 3.0);
    let about = if a.description.is_empty() { tr!("Скрытое достижение", "Hidden achievement") } else { &a.description };
    line(about, egui::FontId::proportional(12.0), theme::WEAK, rect.top() + 20.0);
}

/// Friends who play and the achievements: the first boxes beside the feed.
fn people_and_achievements(ui: &mut egui::Ui, r: &Row, c: &Ctx, d: &PageData, out: &mut Option<Action>) {
    // Screenshots for the README (tour, private): other people's names are not shown.
    let private = std::env::var_os("VAPORUST_TOUR_PRIVATE").is_some();
    if let Some(f) = d.friends.filter(|f| !private && !(f.now.is_empty() && f.recent.is_empty() && f.ever.is_empty() && f.wants.is_empty())) {
        side_box(ui, tr!("Друзья, которые играют", "Friends who play"), |ui| {
            let hours = |list: &[(u64, u32)], skip: &dyn Fn(u64) -> bool| -> Vec<(u64, String)> { list.iter().filter(|x| !skip(x.0)).map(|x| (x.0, fmt_hours(x.1))).collect() };
            let now: Vec<(u64, String)> = f.now.iter().map(|w| (*w, tr!("сейчас в игре", "in game now").to_string())).collect();
            faces(ui, c, trf!("Сейчас играют: {}", "Playing now: {}", now.len()), &now, theme::IN_GAME);
            let recent = hours(&f.recent, &|w| f.now.contains(&w));
            faces(ui, c, trf!("Играли недавно: {}", "Played recently: {}", recent.len()), &recent, theme::ONLINE);
            let ever = hours(&f.ever, &|w| f.now.contains(&w) || f.recent.iter().any(|x| x.0 == w));
            faces(ui, c, trf!("Играли раньше: {}", "Played previously: {}", ever.len()), &ever, theme::OFFLINE);
            let wants: Vec<(u64, String)> = f.wants.iter().map(|w| (*w, String::new())).collect();
            faces(ui, c, trf!("Хотят купить: {}", "Want this game: {}", wants.len()), &wants, theme::OFFLINE);
        });
    }

    if let Some(Ok(list)) = d.achievements.filter(|a| a.as_ref().is_ok_and(|l| !l.is_empty())) {
        let mut got: Vec<_> = list.iter().filter(|a| a.unlocked).collect();
        got.sort_by_key(|a| std::cmp::Reverse(a.unlock_time));
        let locked: Vec<_> = list.iter().filter(|a| !a.unlocked).collect();
        let pct = got.len() as f32 / list.len() as f32;
        side_box(ui, tr!("Достижения", "Achievements"), |ui| {
            ui.label(egui::RichText::new(trf!("Получено {}/{} ({:.0}%)", "You've unlocked {}/{} ({:.0}%)", got.len(), list.len(), pct * 100.0)).size(12.5).color(theme::TEXT));
            ui.add_space(4.0);
            theme::progress(ui, pct, ui.available_width(), None);
            ui.add_space(8.0);
            if let Some(last) = got.first() {
                achievement_line(ui, last);
                ui.add_space(6.0);
            }
            let icons = |ui: &mut egui::Ui, list: &[&steam::steam_client::GameAchievement]| {
                let (s, gap) = (34.0, 5.0);
                let fit = (((ui.available_width() + gap) / (s + gap)).floor() as usize).max(2);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    let more = list.len() > fit;
                    for a in list.iter().take(if more { fit - 1 } else { fit }) {
                        let (q, resp) = ui.allocate_exact_size(egui::vec2(s, s), egui::Sense::hover());
                        ui.painter().rect_filled(q, 2.0, theme::BUTTON());
                        egui::Image::new(if a.unlocked { a.icon_unlocked.as_str() } else { a.icon_locked.as_str() }).rounding(2.0).paint_quiet(ui, q);
                        resp.on_hover_text(if a.description.is_empty() { a.name.clone() } else { format!("{}\n{}", a.name, a.description) });
                    }
                    if more {
                        let (q, _) = ui.allocate_exact_size(egui::vec2(s, s), egui::Sense::hover());
                        ui.painter().rect_filled(q, 2.0, theme::BUTTON());
                        ui.painter().text(q.center(), egui::Align2::CENTER_CENTER, format!("+{}", list.len() - fit + 1), egui::FontId::proportional(12.0), theme::TEXT2);
                    }
                });
            };
            if got.len() > 1 {
                icons(ui, &got[1..]);
            }
            if !locked.is_empty() {
                ui.add_space(4.0);
                ui.label(egui::RichText::new(tr!("Еще не получены", "Locked achievements")).size(12.0).color(theme::WEAK));
                icons(ui, &locked);
            }
            ui.add_space(4.0);
            if theme::text_link(ui, tr!("Все достижения", "View my achievements")).clicked() {
                *out = Some(Action::Achievements(r.appid, r.name.clone()));
            }
        });
    }
}

/// Faces of friends under a caption; a click opens the profile.
fn faces(ui: &mut egui::Ui, c: &Ctx, title: String, list: &[(u64, String)], edge: egui::Color32) {
    if list.is_empty() {
        return;
    }
    ui.label(egui::RichText::new(title).size(12.0).color(theme::TEXT2));
    let roster = c.net.roster.reading();
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(5.0, 5.0);
        for (who, what) in list.iter().take(14) {
            let f = roster.get(who);
            // A name not known yet: never the account number (a SteamID is private).
            let name = f.and_then(|f| f.persona_name.clone()).filter(|n| !n.trim().is_empty()).unwrap_or_else(crate::social::unknown_name);
            let (q, resp) = ui.allocate_exact_size(egui::vec2(32.0, 32.0), egui::Sense::click());
            let url = f.and_then(|f| f.avatar_hash.as_deref()).map(|h| format!("https://avatars.fastly.steamstatic.com/{h}.jpg")).unwrap_or_default();
            crate::looks::face(ui, q, *who, &url);
            ui.painter().rect_stroke(q, 1.0, egui::Stroke::new(if resp.hovered() { 2.0_f32 } else { 1.0_f32 }, edge));
            let tip = if what.is_empty() { name } else { format!("{name}: {what}") };
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tip).clicked() {
                crate::storewin::UI_REQ.locked().push(crate::storewin::UiReq::Person(*who));
            }
        }
    });
    ui.add_space(4.0);
}

/// Left column of the game page: the feed, the purchase date.
fn left_column(ui: &mut egui::Ui, r: &Row, c: &Ctx, d: &PageData, out: &mut Option<Action>) {
    if crate::custom::is_custom(r.appid) {
        // As in Steam: a dashed note instead of the activity.
        let text = trf!(
            "Подробных сведений об игре «{}» нет: это сторонняя игра или мод. Vaporust запускает ее и считает время.",
            "Some detailed information on {} is unavailable because it is a non-Steam game or mod. Vaporust still launches it and counts the time.",
            r.name
        );
        let f = egui::Frame::none().inner_margin(egui::Margin::symmetric(16.0, 14.0)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.add(egui::Label::new(egui::RichText::new(text).size(12.5).color(theme::WEAK)).wrap());
        });
        let q = f.response.rect.shrink(0.5);
        let pts = [q.left_top(), q.right_top(), q.right_bottom(), q.left_bottom(), q.left_top()];
        ui.painter().extend(egui::Shape::dashed_line(&pts, egui::Stroke::new(1.0_f32, theme::DIM), 5.0, 4.0));
        return;
    }
    theme::caps_title(ui, tr!("Активность", "Activity"), None);
    if c.logged_in && !crate::custom::is_custom(r.appid) {
        status_line(ui, r, out);
    }
    match d.news {
        None if !c.logged_in => {
            ui.label(egui::RichText::new(tr!("Новости игры видны после входа в аккаунт.", "Game news is shown after signing in.")).color(theme::WEAK));
        }
        None => {
            crate::spin::spinner(ui);
        }
        Some(items) if items.is_empty() => {
            ui.label(egui::RichText::new(tr!("Новостей нет.", "No news.")).color(theme::WEAK));
        }
        Some(items) => {
            activity(ui, r, items, d, out);
        }
    }
    ui.add_space(8.0);

    // Purchase date and a refund hint (Steam's terms: within 14 days and under 2 hours played).
    if let Some(lic) = c.net.licenses.as_ref().and_then(|l| crate::refund::find(&r.name, l)) {
        let when = chrono::DateTime::from_timestamp(lic.date, 0).map(|t| t.format("%d.%m.%Y").to_string()).unwrap_or_default();
        let how = match lic.method.as_str() {
            "Steam Store" => tr!("в магазине Steam", "in the Steam store"),
            "Complimentary" => tr!("бесплатно", "free"),
            "Gift/Guest Pass" => tr!("подарок", "gift"),
            "Retail" => tr!("ключом", "with a key"),
            other => other,
        };
        ui.label(egui::RichText::new(trf!("Получена {when} ({how})", "Acquired {when} ({how})")).size(12.0).color(theme::DIM));
        if let Some(h) = crate::refund::hint(lic, r.playtime_min.unwrap_or(0), chrono::Utc::now().timestamp()) {
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(crate::theme::WARN, h);
                if ui.small_button(tr!("Оформить возврат", "Request a refund")).on_hover_text(tr!("Страница поддержки Steam для этой игры", "Steam Support page for this game")).clicked() {
                    crate::route::open(format!("https://help.steampowered.com/wizard/HelpWithGame/?appid={}", r.appid));
                }
            });
        }
    }
}

/// "Say something about this game to your friends": a line that grows into a form.
fn status_line(ui: &mut egui::Ui, r: &Row, out: &mut Option<Action>) {
    let id = egui::Id::new(("game_status", r.appid));
    let mut text: String = ui.data(|d| d.get_temp(id)).unwrap_or_default();
    let rows = if text.is_empty() { 1 } else { 3 };
    ui.add(egui::TextEdit::multiline(&mut text).hint_text(tr!("Расскажите друзьям об этой игре", "Say something about this game to your friends")).margin(egui::Margin::symmetric(8.0, 7.0)).desired_rows(rows).desired_width(f32::INFINITY));
    if !text.trim().is_empty() && crate::exp::button(ui, tr!("Опубликовать", "Post status")).clicked() {
        *out = Some(Action::Status(r.appid, std::mem::take(&mut text).trim().to_string()));
    }
    ui.data_mut(|d| d.insert_temp(id, text));
    ui.add_space(8.0);
}

/// Trading cards of the game: which are there and how many still drop.
fn cards_box(ui: &mut egui::Ui, r: &Row, c: &Ctx, out: &mut Option<Action>) {
    let Some(Ok(all)) = &c.net.badges else { return };
    let Some(b) = all.list.iter().find(|b| b.appid == r.appid && !b.foil).filter(|b| !b.cards.is_empty()) else { return };
    side_box(ui, tr!("Коллекционные карточки", "Trading Cards"), |ui| {
        let text = if b.drops > 0 { trf!("Еще выпадет карточек: {}", "Card drops remaining: {}", b.drops) } else { tr!("Все карточки этой игры уже выпали", "No card drops remaining").to_string() };
        ui.label(egui::RichText::new(text).size(12.5).color(theme::TEXT2));
        ui.label(egui::RichText::new(trf!("Собрано {} из {}", "{} of {} cards collected", b.owned, b.total)).size(12.0).color(theme::WEAK));
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(5.0, 5.0);
            for (url, there) in &b.cards {
                let (q, _) = ui.allocate_exact_size(egui::vec2(38.0, 45.0), egui::Sense::hover());
                let tint = if *there { egui::Color32::WHITE } else { egui::Color32::from_gray(70) };
                egui::Image::new(crate::imgload::sized(url, 96)).tint(tint).paint_quiet(ui, q);
            }
        });
        ui.add_space(4.0);
        if b.ready {
            ui.label(egui::RichText::new(tr!("Набор собран: можно создать значок.", "The set is complete: a badge can be crafted.")).size(12.5).color(theme::GOOD));
        }
        if theme::text_link(ui, tr!("Все значки и карточки", "All badges and cards")).clicked() {
            *out = Some(Action::Badges);
        }
    });
}

/// "Community Content" at the end of the game page: loaded when it is scrolled into view.
fn community_part(ui: &mut egui::Ui, r: &Row, c: &Ctx, pad: f32, out: &mut Option<Action>) {
    ui.add_space(8.0);
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.add_space(pad);
        ui.vertical(|ui| {
            ui.set_width(ui.available_width() - pad);
            theme::caps_title(ui, tr!("Материалы сообщества", "Community content"), None);
            let feed = &c.net.hub;
            if feed.key.app != r.appid {
                let (q, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 60.0), egui::Sense::hover());
                if ui.is_rect_visible(q) {
                    *out = out.take().or(Some(Action::HubFeed(r.appid)));
                }
                return;
            }
            if feed.cards.is_empty() {
                if feed.busy {
                    crate::spin::spinner(ui);
                } else {
                    ui.label(egui::RichText::new(tr!("Здесь пока пусто", "Nothing here yet")).color(theme::WEAK));
                }
                return;
            }
            crate::hub::tiles(ui, feed);
            ui.add_space(6.0);
            if ui.button(tr!("Открыть центр сообщества", "View Community Hub")).clicked() {
                *out = Some(Action::Community(r.appid, r.name.clone()));
            }
        });
    });
}

/// DLC of the game: how many are owned and which.
fn dlc_box(ui: &mut egui::Ui, r: &Row, c: &Ctx, out: &mut Option<Action>) {
    if let Some(Ok(dlc)) = c.net.props.get(&r.appid).and_then(|p| p.dlc.as_ref()) {
        if !dlc.is_empty() {
            let owned = dlc.iter().filter(|d| d.owned).count();
            ui.horizontal(|ui| {
                theme::caps_title(ui, tr!("Дополнения", "DLC"), None);
                ui.label(egui::RichText::new(trf!("куплено {owned} из {}", "{owned} of {} owned", dlc.len())).size(12.0).color(theme::DIM));
                if r.installed
                    && ui
                        .add(egui::Button::new(egui::RichText::new(tr!("Управление", "Manage DLC")).size(12.0)).frame(false))
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .on_hover_text(tr!("Включить, выключить или установить DLC - в «Свойствах»", "Enable, disable or install DLC in \"Properties\""))
                        .clicked()
                {
                    *out = Some(Action::Props(r.appid, r.name.clone()));
                }
            });
            ui.add_space(2.0);
            let mut sorted: Vec<_> = dlc.iter().filter_map(|d| c.net.app_names.get(&d.app_id).map(|n| (d, n.clone()))).collect();
            let unnamed = dlc.len() - sorted.len();
            sorted.sort_by_key(|(d, _)| !d.owned);
            egui::Frame::none().fill(theme::CARD()).rounding(2.0).inner_margin(egui::Margin::symmetric(10.0, 6.0)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                for (d, name) in sorted.iter().take(8) {
                    ui.horizontal(|ui| {
                        let (state, color) = match (d.owned, d.installed) {
                            (true, true) => (tr!("установлено", "installed"), theme::PLAY_TEXT),
                            (true, false) => (tr!("куплено", "owned"), theme::TEXT2),
                            _ => (tr!("не куплено", "not owned"), theme::DIM),
                        };
                        ui.label(egui::RichText::new(name).size(12.5).color(theme::TEXT));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(egui::RichText::new(state).size(11.5).color(color));
                        });
                    });
                }
                let more = sorted.len().saturating_sub(8) + unnamed;
                if more > 0 {
                    ui.label(egui::RichText::new(trf!("и еще {more}", "and {more} more")).size(11.5).color(theme::DIM));
                }
            });
            ui.add_space(14.0);
        }
    }
}

/// The panel under the play bar, opened by its "i": what the game is and who made it.
fn info_panel(ui: &mut egui::Ui, r: &Row, c: &Ctx, d: &PageData, covers: &Covers) {
    egui::Frame::none().fill(egui::Color32::from_rgb(35, 41, 50)).inner_margin(egui::Margin { left: 16.0, right: 16.0, top: 14.0, bottom: 16.0 }).show(ui, |ui| {
        ui.set_width(ui.available_width());
        let mut rows: Vec<(&str, String)> = Vec::new();
        if let Some(i) = d.info {
            if !i.developers.is_empty() {
                rows.push((tr!("Разработчик", "Developer"), i.developers.join(", ")));
            }
            if !i.publishers.is_empty() && i.publishers != i.developers {
                rows.push((tr!("Издатель", "Publisher"), i.publishers.join(", ")));
            }
            if !i.franchises.is_empty() {
                rows.push((tr!("Серия", "Franchise"), i.franchises.join(", ")));
            }
            if let Some(date) = i.release_date.as_deref().filter(|s| !s.is_empty()) {
                rows.push((tr!("Дата выхода", "Release date"), crate::storewin::ru_date(date)));
            }
        }
        if !d.genres.is_empty() {
            rows.push((tr!("Жанры", "Genres"), d.genres.join(", ")));
        }
        if let Some(s) = d.info.and_then(|i| i.review_summary.clone()) {
            rows.push((tr!("Обзоры", "Reviews"), s));
        }
        if let Some(p) = d.players {
            rows.push((tr!("Сейчас играют", "Playing now"), crate::store::group_digits(p.max(0) as u64)));
        }
        if r.size > 0 {
            rows.push((tr!("На диске", "On disk"), net::fmt_bytes(r.size)));
        }
        let state = if r.ready {
            if c.needs_update(r) { tr!("установлена, есть обновление", "installed, update available") } else { tr!("установлена", "installed") }
        } else if r.installed {
            unready(r)
        } else {
            tr!("не установлена", "not installed")
        };
        rows.push((tr!("Состояние", "Status"), state.to_string()));
        let about = d.info.map(|i| i.short_description.trim()).unwrap_or_default();
        let two = ui.available_width() >= 600.0 && !about.is_empty();
        let table = |ui: &mut egui::Ui| {
            egui::Grid::new(("game_info", r.appid)).num_columns(2).spacing([16.0, 5.0]).show(ui, |ui| {
                for (k, v) in &rows {
                    ui.label(egui::RichText::new(*k).size(12.5).color(theme::WEAK));
                    ui.add(egui::Label::new(egui::RichText::new(crate::richtext::fix(ui, v)).size(12.5).color(theme::TEXT)).wrap());
                    ui.end_row();
                }
            });
        };
        let text = |ui: &mut egui::Ui| ui.add(egui::Label::new(egui::RichText::new(crate::richtext::fix(ui, about)).size(13.0).color(theme::TEXT)).wrap());
        // What the game can do, with small icons, as on the right of Steam's panel.
        let features = |ui: &mut egui::Ui| {
            for (n, t) in d.features.iter().take(9) {
                ui.horizontal(|ui| {
                    let (q, _) = ui.allocate_exact_size(egui::vec2(18.0, 16.0), egui::Sense::hover());
                    crate::storewin::look::feature_icon(*n)(ui.painter(), egui::Rect::from_center_size(q.center(), egui::vec2(12.0, 12.0)), theme::TEXT2);
                    ui.add(egui::Label::new(egui::RichText::new(crate::richtext::fix(ui, t)).size(12.0).color(theme::TEXT2)).truncate());
                });
            }
        };
        if two {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 22.0;
                let w = ui.available_width();
                let cover = matches!(covers.get(r.appid), Cover::Ready(_)) && w >= 700.0;
                if let (true, Cover::Ready(t)) = (cover, covers.get(r.appid)) {
                    let (q, _) = ui.allocate_exact_size(egui::vec2(88.0, 132.0), egui::Sense::hover());
                    ui.painter().image(t.id(), q, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), egui::Color32::WHITE);
                }
                let side = if d.features.is_empty() || w < 860.0 { 0.0 } else { 180.0 };
                let rest = w - if cover { 110.0 } else { 0.0 } - if side > 0.0 { side + 22.0 } else { 0.0 };
                ui.vertical(|ui| {
                    ui.set_width((rest * 0.47).floor());
                    text(ui);
                });
                ui.vertical(|ui| {
                    ui.set_width((rest * 0.53 - 24.0).floor());
                    table(ui);
                });
                if side > 0.0 {
                    ui.vertical(|ui| {
                        ui.set_width(side);
                        ui.spacing_mut().item_spacing = egui::vec2(6.0, 3.0);
                        features(ui);
                    });
                }
            });
        } else {
            if !about.is_empty() {
                text(ui);
                ui.add_space(10.0);
            }
            table(ui);
        }
    });
}

/// Right column of the game page: DLC, cards, own review, screenshots, note.
fn right_column(ui: &mut egui::Ui, r: &Row, c: &Ctx, d: &PageData, out: &mut Option<Action>) {
    dlc_box(ui, r, c, out);
    cards_box(ui, r, c, out);

    // "Would you recommend this game?", as in Steam: opens the review form.
    if !crate::custom::is_custom(r.appid) && c.logged_in && r.playtime_min.is_some_and(|m| m >= 5) {
        side_box(ui, tr!("Ваш обзор", "Your review"), |ui| {
            ui.add(egui::Label::new(egui::RichText::new(tr!("Порекомендуете эту игру другим?", "Would you recommend this game to other players?")).size(12.5).color(theme::TEXT2)).wrap());
            ui.add_space(2.0);
            if ui.button(tr!("Написать или изменить обзор", "Write or edit a review")).clicked() {
                *out = Some(Action::Review(r.appid, r.name.clone()));
            }
        });
    }

    if d.shots.is_empty() {
        side_box(ui, tr!("Записи и скриншоты", "Recordings and Screenshots"), |ui| {
            ui.add(egui::Label::new(egui::RichText::new(tr!("Скриншотов этой игры на компьютере нет.", "You have not taken any screenshots yet.")).size(12.5).color(theme::WEAK)).wrap());
            if c.logged_in && theme::text_link(ui, tr!("Все скриншоты", "Manage my screenshots")).clicked() {
                *out = Some(Action::Shots(r.appid));
            }
        });
    } else {
        side_box(ui, tr!("Записи и скриншоты", "Recordings and Screenshots"), |ui| {
            // The newest one large, three small under it.
            let w = ui.available_width();
            let shot = |ui: &mut egui::Ui, s: &crate::shots::LocalShot, w: f32| {
                let (q, resp) = ui.allocate_exact_size(egui::vec2(w, (w * 9.0 / 16.0).round()), egui::Sense::click());
                ui.painter().rect_filled(q, 0.0, theme::BUTTON());
                let file = s.thumb.as_ref().filter(|_| w < 160.0).unwrap_or(&s.path);
                egui::Image::new(crate::imgload::sized(&crate::shots::file_uri(file), 640)).paint_quiet(ui, q);
                resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
            };
            let mut open = shot(ui, &d.shots[0], w);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                for s in d.shots.iter().skip(1).take(3) {
                    open |= shot(ui, s, ((w - 8.0) / 3.0).floor());
                }
            });
            open |= theme::text_link(ui, &trf!("Все скриншоты: {}", "All screenshots: {}", d.shots.len())).clicked();
            if open {
                *out = Some(Action::Shots(r.appid));
            }
        });
    }

    side_box(ui, tr!("Заметки", "Notes"), |ui| {
        let empty = d.note.trim().is_empty();
        if !empty {
            ui.add(egui::Label::new(egui::RichText::new(d.note).size(12.5).color(theme::TEXT2)).wrap());
        }
        if theme::text_link(ui, if empty { tr!("Новая заметка", "New note") } else { tr!("Изменить", "Edit") }).clicked() {
            *out = Some(Action::Note(r.appid, r.name.clone()));
        }
    });
}

/// "Family library (owner: name)" - the name is taken from the friend list if the owner is there.
fn family_text(r: &Row, c: &Ctx) -> String {
    let name = r.owner.and_then(|id| {
        let roster = c.net.roster.read().ok()?;
        roster.get(&id).and_then(|f| f.persona_name.clone())
    });
    let text = match name {
        Some(n) => trf!("Семейная библиотека (владелец: {n})", "Family library (owner: {n})"),
        None => tr!("Семейная библиотека Steam", "Steam Family library").to_string(),
    };
    match crate::family_busy(c.net, r.appid) {
        Some(ids) => {
            let who = crate::member_names(c.net, &ids);
            format!("{text}\n{}", trf!("Копия занята: играет {who}", "The copy is in use: {who} is playing"))
        }
        None => text,
    }
}

/// For the screenshot tour: open the grid at row N (value N + 1, 0 - leave as is).
pub static TOUR_GRID_ROW: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// One library home shelf: its kind (settings), title and games.
pub struct Shelf {
    pub kind: String,
    pub title: String,
    pub rows: Vec<Row>,
}

/// What the user did with the shelves.
pub enum ShelfEdit {
    Add(String),
    /// Show another kind on shelf N.
    Set(usize, String),
    Remove(usize),
    /// Move shelf N up (true) or down.
    Move(usize, bool),
}

/// A shelf caption as in Steam: the title with a caret opens the choice of what the shelf shows,
/// the menu also moves and removes it; the "x" on the right removes the shelf.
///
/// `turns` - whether there are games before and after the shown ones; -1 or 1 - which arrow was clicked.
fn shelf_header(ui: &mut egui::Ui, i: usize, n: usize, shelf: &Shelf, kinds: &[(String, String)], turns: (bool, bool), out: &mut Option<Action>) -> i32 {
    let mut turn = 0;
    // The same small capitals as "ALL GAMES" under the shelves.
    let g = ui.painter().layout_job(theme::spaced(&shelf.title.to_uppercase(), theme::semibold(12.5), theme::SECTION, 1.0));
    let top = ui.max_rect().top();
    let left = ui.max_rect().left();
    let right = ui.max_rect().right();
    let title_r = egui::Rect::from_min_size(egui::pos2(left, top + 2.0), egui::vec2(g.size().x + 22.0, 22.0));
    let resp = ui.interact(title_r, ui.id().with(("shelf_title", i)), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
    let col = if resp.hovered() { egui::Color32::WHITE } else { theme::SECTION };
    ui.painter().galley_with_override_text_color(egui::pos2(left, title_r.center().y - g.size().y / 2.0), g.clone(), col);
    theme::icon_caret(ui.painter(), egui::Rect::from_center_size(egui::pos2(left + g.size().x + 11.0, title_r.center().y + 1.0), egui::vec2(9.0, 9.0)), col);
    // The removal cross: visible while the pointer is over the shelf caption.
    let row = egui::Rect::from_min_max(egui::pos2(left, top), egui::pos2(right, top + 26.0));
    let hover = ui.rect_contains_pointer(row);
    let x_r = egui::Rect::from_center_size(egui::pos2(right - 9.0, title_r.center().y), egui::vec2(18.0, 18.0));
    let mut line_end = right;
    if hover {
        let x = ui.interact(x_r, ui.id().with(("shelf_x", i)), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tr!("Убрать полку", "Remove the shelf"));
        let c = if x.hovered() { egui::Color32::WHITE } else { theme::TEXT2 };
        let r = x_r.shrink(5.0);
        let st = egui::Stroke::new(1.5_f32, c);
        ui.painter().line_segment([r.left_top(), r.right_bottom()], st);
        ui.painter().line_segment([r.right_top(), r.left_bottom()], st);
        if x.clicked() {
            *out = Some(Action::Shelf(ShelfEdit::Remove(i)));
        }
        line_end = x_r.left() - 6.0;
    }
    if turns.0 || turns.1 {
        // They keep their place whether the cross is there or not.
        for (k, on, icon, step) in [(0.0, turns.1, theme::icon_forward as theme::Icon, 1), (1.0, turns.0, theme::icon_back, -1)] {
            let q = egui::Rect::from_center_size(egui::pos2(x_r.left() - 14.0 - k * 24.0, title_r.center().y), egui::vec2(22.0, 20.0));
            let a = ui.interact(q, ui.id().with(("shelf_turn", i, step)), if on { egui::Sense::click() } else { egui::Sense::hover() });
            let c = if !on { theme::DIM.gamma_multiply(0.6) } else if a.hovered() { egui::Color32::WHITE } else { theme::TEXT2 };
            icon(ui.painter(), q.shrink2(egui::vec2(5.0, 4.0)), c);
            if on && a.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                turn = step;
            }
            line_end = q.left() - 6.0;
        }
    }
    let y = title_r.center().y + 1.0;
    if title_r.right() + 8.0 < line_end {
        ui.painter().hline(title_r.right() + 8.0..=line_end, y, egui::Stroke::new(1.0_f32, egui::Color32::from_rgba_unmultiplied(103, 112, 123, 70)));
    }
    let pid = ui.id().with(("shelf_menu", i));
    if resp.clicked() {
        ui.memory_mut(|m| m.toggle_popup(pid));
    }
    egui::popup::popup_below_widget(ui, pid, &resp, egui::PopupCloseBehavior::CloseOnClick, |ui| {
        theme::menu_style(ui);
        for (k, t) in kinds {
            if theme::menu_check(ui, *k == shelf.kind, t) && *k != shelf.kind {
                *out = Some(Action::Shelf(ShelfEdit::Set(i, k.clone())));
            }
        }
        theme::menu_sep(ui);
        if i > 0 && ui.button(tr!("Выше", "Move up")).clicked() {
            *out = Some(Action::Shelf(ShelfEdit::Move(i, true)));
        }
        if i + 1 < n && ui.button(tr!("Ниже", "Move down")).clicked() {
            *out = Some(Action::Shelf(ShelfEdit::Move(i, false)));
        }
        if ui.button(tr!("Убрать полку", "Remove the shelf")).clicked() {
            *out = Some(Action::Shelf(ShelfEdit::Remove(i)));
        }
    });
    turn
}
