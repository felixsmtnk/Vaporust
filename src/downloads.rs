//! "Downloads", as in Steam: the middle of the bottom bar with the current download's progress, and a page:
//! on top the current game with its picture, a speed graph and the progress, below "Up next" (the queue),
//! "Not finished" and "Completed" (what was downloaded or failed during this session).

use crate::net::{self, NetState};
use crate::covers::{Cover, Covers};
use crate::{local, schedule, settings, theme, LauncherApp, View};
use eframe::egui;
use std::collections::VecDeque;
use std::sync::atomic::Ordering;
use std::sync::Mutex;

/// Game image for downloads (Steam store header).
fn header_url(appid: u32) -> String {
    format!("https://shared.steamstatic.com/store_item_assets/steam/apps/{appid}/header.jpg")
}

/// How many seconds of speed history the graph shows.
const GRAPH_SECS: usize = 240;

/// One second of the graph: bytes/s from the network and to the disk.
#[derive(Clone, Copy)]
struct Tick {
    net: f32,
    disk: f32,
}

/// Speed history of this session (once per second while something runs), as in Steam it does not start
/// over with the next game.
struct Graph {
    ticks: VecDeque<Tick>,
    peak: f32,
    /// When the last tick was taken and how much the program had written to the disk by then.
    last: Option<(std::time::Instant, u64)>,
}

static GRAPH: Mutex<Graph> = Mutex::new(Graph { ticks: VecDeque::new(), peak: 0.0, last: None });

/// A download completed during the session (or another operation on game files).
#[derive(Clone)]
struct Done {
    appid: u32,
    name: String,
    /// Ok - success text; Err - error or cancellation.
    result: Result<String, String>,
    /// This is an install (not a verify, move or uninstall).
    install: bool,
    /// How much was downloaded.
    size: u64,
    when: chrono::DateTime<chrono::Local>,
}

/// (last recorded operation, the "Completed" list - newest on top)
static DONE: Mutex<(usize, Vec<Done>)> = Mutex::new((0, Vec::new()));

fn op_id(i: &net::Install) -> usize {
    std::sync::Arc::as_ptr(&i.abort) as usize
}

/// Record the speed once per second; a finished operation goes to "Completed".
fn sample(net: &NetState) {
    let Some(i) = net.install.as_ref() else { return };
    let id = op_id(i);
    if i.result.is_none() {
        let mut g = GRAPH.lock().unwrap();
        let now = std::time::Instant::now();
        let secs = g.last.map(|(t, _)| now.duration_since(t).as_secs_f32());
        if secs.is_none_or(|s| s >= 1.0) {
            let written = crate::stats::bytes_written();
            // A long pause between two downloads is not one second of writing.
            let disk = match (g.last, secs) {
                (Some((_, before)), Some(s)) if s < 30.0 => written.saturating_sub(before) as f32 / s,
                _ => 0.0,
            };
            g.last = Some((now, written));
            let tick = Tick { net: i.speed.max(0.0) as f32, disk };
            g.peak = g.peak.max(tick.net);
            g.ticks.push_back(tick);
            while g.ticks.len() > GRAPH_SECS {
                g.ticks.pop_front();
            }
        }
        return;
    }
    let mut done = DONE.lock().unwrap();
    if done.0 == id {
        return;
    }
    done.0 = id;
    // Stopped ones (pause, cancel) are not "completed": they are in the queue or in "Not finished".
    if i.abort.load(Ordering::Relaxed) {
        return;
    }
    let result = match &i.result {
        Some(Ok(())) => Ok(i.done_text.clone()),
        Some(Err(e)) => Err(e.clone()),
        None => return,
    };
    // Result of a file operation (uninstall, verify, move) - also as a popup notification:
    // a downloaded game is announced by notices.rs.
    if !i.download {
        // The operation name starts with the action ("Удаление: игра"): only the game goes into the notification.
        let name = i.name.split_once(": ").map_or(i.name.as_str(), |x| x.1);
        let body = match &result {
            Ok(t) => trf!("«{name}» {t}", "\"{name}\" {t}"),
            Err(e) => trf!("«{name}»: {e}", "\"{name}\": {e}"),
        };
        crate::popup::push(crate::popup::Kind::Game(i.appid), "Vaporust", body);
    }
    done.1.retain(|d| d.appid != i.appid);
    done.1.insert(0, Done { appid: i.appid, name: i.name.clone(), result, install: i.download, size: i.total, when: chrono::Local::now() });
}

/// Section header, as in Steam: a title with a gray count, a line, and something at its end.
/// `link` - a small action beside the title; returns whether it was clicked.
fn section(ui: &mut egui::Ui, title: &str, count: usize, link: Option<&str>, add: impl FnOnce(&mut egui::Ui)) -> bool {
    let mut clicked = false;
    ui.add_space(14.0);
    ui.horizontal(|ui| {
        ui.set_min_height(30.0);
        ui.add_space(16.0);
        ui.label(egui::RichText::new(title).font(theme::semibold(17.0)).color(egui::Color32::WHITE));
        ui.label(egui::RichText::new(format!("({count})")).font(theme::semibold(14.0)).color(theme::WEAK));
        if let Some(text) = link {
            ui.add_space(6.0);
            clicked = theme::text_link(ui, text).clicked();
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add_space(16.0);
            add(ui);
            let r = ui.available_rect_before_wrap();
            if r.width() > 16.0 {
                ui.painter().hline(r.left() + 6.0..=r.right() - 6.0, r.center().y, egui::Stroke::new(1.0_f32, theme::BUTTON()));
            }
        });
    });
    ui.add_space(4.0);
    clicked
}

/// Progress bar of the page: thin, on a gray track.
fn bar(p: &egui::Painter, r: egui::Rect, frac: f32, color: egui::Color32) {
    p.rect_filled(r, 1.5, theme::BUTTON());
    let mut d = r;
    d.set_width(r.width() * frac.clamp(0.0, 1.0));
    p.rect_filled(d, 1.5, color);
}

/// "NETWORK 12 MB/s" with its sign: blue bars for the network, a green line for the disk.
fn stat(p: &egui::Painter, at: egui::Pos2, line: bool, label: &str, value: f32) {
    if line {
        p.hline(at.x..=at.x + 11.0, at.y + 6.5, egui::Stroke::new(1.5_f32, theme::PLAY));
    } else {
        for (i, h) in [5.0, 10.0, 7.0].into_iter().enumerate() {
            let x = at.x + 1.0 + i as f32 * 4.0;
            p.rect_filled(egui::Rect::from_min_max(egui::pos2(x, at.y + 11.0 - h), egui::pos2(x + 2.0, at.y + 11.0)), 0.0, theme::ACCENT());
        }
    }
    let x = at.x + 17.0;
    p.text(egui::pos2(x, at.y), egui::Align2::LEFT_TOP, label, theme::semibold(10.0), theme::TEXT2);
    p.text(egui::pos2(x, at.y + 13.0), egui::Align2::LEFT_TOP, trf!("{}/с", "{}/s", net::fmt_bytes(value.max(0.0) as u64)), theme::semibold(12.5), egui::Color32::WHITE);
}

/// The game on top of the page: the one that runs, or the one the queue stands on.
struct Current<'a> {
    appid: u32,
    name: &'a str,
    /// What happens to it now ("Downloading data", "Paused").
    state: String,
    done: u64,
    total: u64,
    speed: f64,
    running: bool,
}

/// The button of the head: what it does and how it looks.
struct HeadButton {
    icon: theme::Icon,
    hint: &'static str,
    act: Act,
}

/// The head of the page, as in Steam: a dark band with the game's picture and logo on the left, the graph
/// in the middle, the numbers, the progress and the button on the right.
fn head(ui: &mut egui::Ui, covers: Option<&Covers>, cur: Option<&Current>, button: Option<HeadButton>, free: Option<u64>, acts: &mut Vec<Act>) -> egui::Response {
    let (r, whole) = ui.allocate_exact_size(egui::vec2(ui.available_width(), HEAD_H), egui::Sense::click());
    let p = ui.painter_at(r);
    let dark = egui::Color32::from_rgb(14, 20, 27);
    p.rect_filled(r, 0.0, dark);
    let art = egui::Rect::from_min_size(r.min, egui::vec2((r.width() * 0.5).min(HEAD_H * 3.0), HEAD_H));
    let hero = match (covers, cur) {
        (Some(c), Some(g)) => match c.hero(g.appid) {
            Cover::Ready(t) => Some(t),
            _ => None,
        },
        _ => None,
    };
    match &hero {
        Some(t) => faded(&p, art, t),
        None => theme::gradient_rect(&p, egui::Rect::from_min_size(r.min, egui::vec2(r.width() * 0.3, HEAD_H)), egui::Color32::from_rgb(13, 40, 92), dark),
    }
    if let Some(g) = cur {
        let logo = match covers.map(|c| c.logo(g.appid)) {
            Some(Cover::Ready(t)) => Some(t),
            _ => None,
        };
        let room = egui::vec2(art.width() * 0.5, HEAD_H * 0.6);
        match logo {
            Some(t) => {
                let s = t.size_vec2();
                let size = s * (room.x / s.x).min(room.y / s.y);
                let at = egui::Rect::from_min_size(egui::pos2(r.left() + 20.0, r.center().y - size.y / 2.0), size);
                p.image(t.id(), at, FULL_UV, egui::Color32::WHITE);
            }
            None => {
                let mut job = egui::text::LayoutJob::simple(crate::richtext::fix(ui, g.name), theme::semibold(20.0), egui::Color32::WHITE, art.width() * 0.8);
                job.wrap.max_rows = 3;
                let t = p.layout_job(job);
                p.galley(egui::pos2(r.left() + 20.0, r.center().y - t.size().y / 2.0), t, egui::Color32::WHITE);
            }
        }
    }

    // ----- The right part: numbers, progress, the button -----
    let w = (r.width() * 0.36).clamp(268.0, 420.0);
    let (x0, x1) = (r.right() - 16.0 - w, r.right() - 16.0);
    graph(&p, egui::Rect::from_min_max(egui::pos2(r.left() + r.width() * 0.3, r.top() + 34.0), egui::pos2(x0 - 14.0, r.bottom())));
    let (peak, disk) = {
        let g = GRAPH.lock().unwrap();
        (g.peak, g.ticks.back().map_or(0.0, |t| t.disk))
    };
    let running = cur.is_some_and(|c| c.running);
    let step = (w - 34.0) / 3.0;
    let y = r.top() + 14.0;
    stat(&p, egui::pos2(x0, y), false, tr!("СЕТЬ", "NETWORK"), cur.map_or(0.0, |c| c.speed as f32));
    stat(&p, egui::pos2(x0 + step, y), false, tr!("ПИК", "PEAK"), peak);
    let disk_at = egui::pos2(x0 + step * 2.0, y);
    stat(&p, disk_at, true, tr!("ДИСК", "DISK USAGE"), if running { disk } else { 0.0 });
    if let Some(f) = free {
        ui.interact(egui::Rect::from_min_size(disk_at, egui::vec2(step, 28.0)), whole.id.with("disk"), egui::Sense::hover())
            .on_hover_text(trf!("Свободно на диске: {}", "Free on the disk: {}", net::fmt_bytes(f)));
    }
    let place = |ui: &mut egui::Ui, at: egui::Rect| ui.new_child(egui::UiBuilder::new().max_rect(at));
    let gear = egui::Rect::from_min_size(egui::pos2(x1 - 28.0, y), egui::vec2(28.0, 28.0));
    if theme::icon_button(&mut place(ui, gear), theme::icon_gear, false).on_hover_text(tr!("Настройки загрузок", "Download settings")).clicked() {
        acts.push(Act::Settings);
    }
    if let Some(g) = cur {
        let frac = if g.total > 0 { (g.done as f64 / g.total as f64) as f32 } else { 0.0 };
        let y = r.top() + 60.0;
        let numbers = if g.total == 0 {
            None
        } else if g.running {
            Some((net::fmt_bytes(g.done), format!(" / {}", net::fmt_bytes(g.total))))
        } else {
            Some((format!("{:.0}%", frac * 100.0), String::new()))
        };
        let mut right = x1;
        for (text, color) in numbers.iter().flat_map(|(a, b)| [(b, theme::WEAK), (a, egui::Color32::WHITE)]) {
            right = p.text(egui::pos2(right, y), egui::Align2::RIGHT_TOP, text, theme::semibold(12.0), color).left();
        }
        let mut job = egui::text::LayoutJob::simple_singleline(g.state.clone(), egui::FontId::proportional(12.5), theme::TEXT);
        job.wrap = egui::text::TextWrapping::truncate_at_width((right - x0 - 10.0).max(40.0));
        p.galley(egui::pos2(x0, y - 0.5), p.layout_job(job), theme::TEXT);
        bar(&p, egui::Rect::from_min_max(egui::pos2(x0, y + 20.0), egui::pos2(x1, y + 23.0)), frac, if g.running { theme::ACCENT() } else { theme::WEAK });
        if g.running && g.speed > 1.0 && g.total > g.done {
            let left = (g.total - g.done) as f64 / g.speed;
            p.text(egui::pos2(x0, y + 47.0), egui::Align2::LEFT_CENTER, trf!("Осталось примерно {}", "Estimated {} remaining", crate::fmt_eta(left as u64)), egui::FontId::proportional(12.5), theme::WEAK);
        }
        if let Some(b) = button {
            let at = egui::Rect::from_min_size(egui::pos2(x1 - 30.0, y + 32.0), egui::vec2(30.0, 30.0));
            let resp = ui.interact(at, whole.id.with("main"), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            ui.painter().rect_filled(at, 2.0, if resp.hovered() { theme::ACCENT_HOVER() } else { theme::ACCENT() });
            (b.icon)(ui.painter(), at.shrink(8.0), egui::Color32::WHITE);
            if resp.on_hover_text(b.hint).clicked() {
                acts.push(b.act);
            }
        }
    }
    whole
}

const HEAD_H: f32 = 156.0;
const FULL_UV: egui::Rect = egui::Rect { min: egui::pos2(0.0, 0.0), max: egui::pos2(1.0, 1.0) };

/// A picture that fills the area and dissolves towards its right side.
fn faded(p: &egui::Painter, r: egui::Rect, t: &egui::TextureHandle) {
    let s = t.size_vec2();
    let k = (r.width() / s.x).max(r.height() / s.y);
    let part = egui::vec2(r.width() / (s.x * k), r.height() / (s.y * k));
    let uv = egui::Rect::from_center_size(egui::pos2(0.5, 0.5), part);
    let mut m = egui::Mesh::with_texture(t.id());
    for (i, (at, alpha)) in [(0.0, 255), (0.55, 255), (0.8, 90), (1.0, 0)].into_iter().enumerate() {
        let c = egui::Color32::from_white_alpha(alpha);
        for (y, v) in [(r.top(), uv.top()), (r.bottom(), uv.bottom())] {
            m.vertices.push(egui::epaint::Vertex { pos: egui::pos2(r.left() + r.width() * at, y), uv: egui::pos2(uv.left() + uv.width() * at, v), color: c });
        }
        if i > 0 {
            let b = i as u32 * 2;
            m.add_triangle(b - 2, b - 1, b);
            m.add_triangle(b - 1, b, b + 1);
        }
    }
    p.add(egui::Shape::mesh(m));
}

/// The graph of Steam: a blue bar for every second of the network and a green line of the disk,
/// the newest on the right.
fn graph(p: &egui::Painter, r: egui::Rect) {
    const STEP: f32 = 5.0;
    let g = GRAPH.lock().unwrap();
    let n = g.ticks.len().min((r.width().max(0.0) / STEP) as usize);
    let shown: Vec<Tick> = g.ticks.iter().skip(g.ticks.len() - n).copied().collect();
    let max = shown.iter().fold(1.0_f32, |m, t| m.max(t.net).max(t.disk)) * 1.05;
    let x = |i: usize| r.right() - STEP * (n - i) as f32;
    let y = |v: f32| r.bottom() - r.height() * (v / max);
    for (i, t) in shown.iter().enumerate().filter(|(_, t)| t.net > 0.0) {
        p.rect_filled(egui::Rect::from_min_max(egui::pos2(x(i), y(t.net)), egui::pos2(x(i) + 3.0, r.bottom())), 0.0, theme::ACCENT().gamma_multiply(0.6));
    }
    if shown.iter().any(|t| t.disk > 0.0) {
        let pts = shown.iter().enumerate().map(|(i, t)| egui::pos2(x(i) + 1.5, y(t.disk))).collect();
        p.add(egui::Shape::line(pts, egui::Stroke::new(1.5_f32, theme::PLAY)));
    }
}

impl LauncherApp {
    /// Pause this running download: it goes first in the queue, paused. Only a download: a language
    /// switch, a rollback or a check would come back as a plain install of the latest version.
    pub(crate) fn pause_download(&mut self, appid: u32, net: &NetState) {
        if let Some(inst) = net.install.as_ref().filter(|i| i.active() && i.appid == appid && i.download) {
            inst.abort.store(true, Ordering::Relaxed);
            self.settings.downloads.retain(|q| q.appid != appid);
            self.settings.downloads.insert(0, settings::QueueItem { done: inst.done, total: inst.total, ..settings::QueueItem::new(appid, inst.name.clone(), true) });
        }
    }

    /// How much of a queued game is on the disk and its whole size (0 - not known yet).
    fn queue_size(&self, q: &settings::QueueItem) -> (u64, u64) {
        let on_disk = self.games.iter().find(|g| g.appid == q.appid && !g.ready).map_or(0, partial_size);
        (if q.done > 0 { q.done } else { on_disk }, q.total)
    }

    /// Right-click menu of a queued game.
    fn queue_menu(&self, ui: &mut egui::Ui, i: usize, q: &settings::QueueItem, acts: &mut Vec<Act>) {
        let on_disk = self.games.iter().any(|g| g.appid == q.appid && !g.ready);
        menu_common(ui, q.appid, &q.name, on_disk, acts);
        theme::menu_sep(ui);
        if i > 0 && theme::menu_item(ui, tr!("Выше", "Up")) {
            acts.push(Act::Move(i, i - 1));
        }
        if i + 1 < self.settings.downloads.len() && theme::menu_item(ui, tr!("Ниже", "Down")) {
            acts.push(Act::Move(i, i + 1));
        }
        if theme::menu_item(ui, if q.paused { tr!("Продолжить", "Resume") } else { tr!("Пауза", "Pause") }) {
            acts.push(Act::SetPaused(i, !q.paused));
        }
        if theme::menu_item(ui, tr!("Убрать из очереди", "Remove from queue")) {
            acts.push(Act::Unqueue(i));
        }
        if on_disk && theme::menu_item(ui, tr!("Удалить скачанное...", "Delete downloaded files...")) {
            acts.push(Act::Uninstall(q.appid, q.name.clone()));
        }
    }

    /// "Downloads" button label, as in Steam.
    pub(crate) fn downloads_label(&self, net: &NetState) -> String {
        let queue = &self.settings.downloads;
        if let Some(i) = net.install.as_ref().filter(|i| i.result.is_none()) {
            if !i.download {
                return i.name.clone();
            }
            return trf!("Загрузка 1 из {}", "Downloading 1 of {}", 1 + queue.iter().filter(|q| !q.paused).count());
        }
        match queue.len() {
            0 => tr!("Управление загрузками", "Manage Downloads").into(),
            n if self.settings.queue_paused || queue.iter().all(|q| q.paused) => trf!("Загрузки на паузе - {n} в очереди", "Downloads Paused - {n} Items Queued"),
            n => trf!("Загрузки ({n} в очереди)", "Downloads ({n} queued)"),
        }
    }

    /// Middle of the bottom bar: "Manage downloads"; while something runs, as in Steam - the game's icon,
    /// what is going on, the percent and a progress line under them.
    pub(crate) fn downloads_button(&mut self, ui: &mut egui::Ui, bottom: egui::Rect, net: &NetState) {
        sample(net);
        let label = self.downloads_label(net);
        let on = self.view == View::Downloads;
        let resp = if let Some(i) = net.install.as_ref().filter(|i| i.result.is_none() && i.total > 0) {
            let frac = (i.done as f64 / i.total as f64) as f32;
            let r = egui::Rect::from_center_size(bottom.center(), egui::vec2((bottom.width() * 0.32).clamp(180.0, 320.0), bottom.height()));
            let resp = ui.interact(r, ui.id().with("downloads_run"), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            let color = if resp.hovered() || on { egui::Color32::WHITE } else { theme::TEXT2 };
            let p = ui.painter();
            let pic = egui::Rect::from_min_size(egui::pos2(r.left(), r.center().y - 10.0), egui::vec2(20.0, 20.0));
            match self.covers.icon(i.appid) {
                Cover::Ready(t) => {
                    p.image(t.id(), pic, FULL_UV, egui::Color32::WHITE);
                }
                _ => theme::icon_download_box(p, pic.shrink(2.0), color),
            }
            let left = pic.right() + 8.0;
            let y = r.center().y - 3.0;
            let pct = p.text(egui::pos2(r.right(), y), egui::Align2::RIGHT_CENTER, format!("{:.0}%", frac * 100.0), egui::FontId::proportional(12.0), color);
            let mut job = egui::text::LayoutJob::simple_singleline(label, egui::FontId::proportional(12.0), color);
            job.wrap = egui::text::TextWrapping::truncate_at_width((pct.left() - left - 8.0).max(20.0));
            let g = p.layout_job(job);
            p.galley(egui::pos2(left, y - g.size().y / 2.0), g, color);
            bar(p, egui::Rect::from_min_max(egui::pos2(left, r.center().y + 8.0), egui::pos2(r.right(), r.center().y + 10.5)), frac, theme::ACCENT());
            resp.on_hover_text(&i.name)
        } else {
            theme::bar_button(ui, bottom, egui::Align::Center, &label, theme::icon_download_box, on)
        };
        if resp.clicked() {
            self.close_extras(View::Downloads);
            self.view = View::Downloads;
        }
    }

    pub(crate) fn downloads_contents(&mut self, ui: &mut egui::Ui, net: &NetState) {
        sample(net);
        // The page goes from edge to edge, without the margins of the panel.
        let full = ui.max_rect().expand(8.0).intersect(ui.clip_rect());
        let ui = &mut ui.new_child(egui::UiBuilder::new().max_rect(full));
        let steam_open = self.steam_running();
        let ctx = ui.ctx().clone();
        let mut acts: Vec<Act> = Vec::new();
        let active = net.install.as_ref().filter(|i| i.result.is_none());
        let queue_paused = self.settings.queue_paused;
        let covers = self.settings.covers.then_some(&self.covers);
        // Nothing runs: on top stands the game the queue will go on with (or the first paused one).
        let queue = &self.settings.downloads;
        let first = queue.iter().position(|q| !q.paused).unwrap_or(0);
        let waiting = queue.get(first).filter(|_| active.is_none());
        let state_of = |q: &settings::QueueItem| {
            let partial = self.games.iter().any(|g| g.appid == q.appid && !g.ready);
            if q.paused {
                tr!("На паузе", "Paused")
            } else if steam_open && (!self.settings.download_with_steam || (partial && !self.settings.staged.contains_key(&q.appid) && self.movable_partial(q.appid).is_none())) {
                tr!("Ждет закрытия Steam", "Waiting for Steam to close")
            } else if queue_paused {
                tr!("Очередь на паузе", "The queue is paused")
            } else if !schedule::may_download(&self.settings) {
                tr!("Ждет расписания", "Waiting for the schedule")
            } else {
                tr!("В очереди", "Queued")
            }
        };
        let cur = match (active, waiting) {
            (Some(i), _) => Some(Current {
                appid: i.appid,
                name: &i.name,
                state: if i.download && i.speed > 0.0 { tr!("Загрузка данных", "Downloading data").into() } else { i.stage.clone() },
                done: i.done,
                total: i.total,
                speed: i.speed,
                running: true,
            }),
            (None, Some(q)) => {
                let (done, total) = self.queue_size(q);
                Some(Current { appid: q.appid, name: &q.name, state: state_of(q).into(), done, total, speed: 0.0, running: false })
            }
            _ => None,
        };
        let button = match (active, waiting) {
            (Some(i), _) if i.download => Some(HeadButton { icon: theme::icon_pause, hint: tr!("Поставить на паузу: скачанное сохранится", "Pause: what was downloaded is kept"), act: Act::Stop(true) }),
            // Checking, moving and uninstalling cannot be paused.
            (Some(_), _) => Some(HeadButton { icon: theme::icon_cross, hint: tr!("Остановить", "Stop"), act: Act::Stop(false) }),
            (None, Some(q)) if q.paused => Some(HeadButton { icon: theme::icon_play, hint: tr!("Продолжить загрузку", "Resume download"), act: Act::SetPaused(first, false) }),
            (None, Some(_)) if queue_paused => Some(HeadButton { icon: theme::icon_play, hint: tr!("Продолжить очередь", "Resume queue"), act: Act::ToggleQueue }),
            (None, Some(_)) => Some(HeadButton { icon: theme::icon_pause, hint: tr!("Поставить на паузу: скачанное сохранится", "Pause: what was downloaded is kept"), act: Act::SetPaused(first, true) }),
            _ => None,
        };
        let library = cur
            .as_ref()
            .and_then(|c| self.games.iter().find(|g| g.appid == c.appid).and_then(|g| g.dir.parent()?.parent()?.parent().map(|p| p.to_path_buf())))
            .or_else(|| self.library_for(cur.as_ref().map_or(0, |c| c.appid)));
        let free = library.as_deref().and_then(local::free_space);
        let top_id = cur.as_ref().map(|c| c.appid);
        ui.spacing_mut().item_spacing.y = 0.0;
        let whole = head(ui, covers, cur.as_ref(), button, free, &mut acts);
        if let Some(i) = active {
            let on_disk = self.games.iter().any(|g| g.appid == i.appid);
            whole.context_menu(|ui| {
                theme::menu_style(ui);
                menu_common(ui, i.appid, &i.name, on_disk, &mut acts);
                theme::menu_sep(ui);
                if i.download && theme::menu_item(ui, tr!("Пауза", "Pause")) {
                    acts.push(Act::Stop(true));
                }
                if theme::menu_item(ui, tr!("Отмена", "Cancel")) {
                    acts.push(Act::Stop(false));
                }
            });
        } else if let Some(q) = waiting {
            whole.context_menu(|ui| {
                theme::menu_style(ui);
                self.queue_menu(ui, first, q, &mut acts);
            });
        }

        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let note = |ui: &mut egui::Ui, text: &str| {
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    ui.add_space(16.0);
                    ui.colored_label(theme::WARN, text);
                });
            };
            if !self.install_note.is_empty() {
                note(ui, &self.install_note);
            }

            // Up next: the queue (without the game that stands on top).
            let next: Vec<(usize, &settings::QueueItem)> = queue.iter().enumerate().filter(|(_, q)| Some(q.appid) != top_id).collect();
            section(ui, tr!("Далее", "Up Next"), next.len(), None, |ui| {
                if !queue.is_empty() {
                    let (label, hint) = if queue_paused {
                        (tr!("Продолжить очередь", "Resume queue"), tr!("Снова качать игры из очереди по порядку.", "Download the queued games in order again."))
                    } else {
                        (tr!("Пауза очереди", "Pause queue"), tr!("Не начинать следующие игры из очереди (текущая загрузка продолжится).", "Do not start the next queued games (the current download continues)."))
                    };
                    if theme::text_link(ui, label).on_hover_text(hint).clicked() {
                        acts.push(Act::ToggleQueue);
                    }
                }
                if self.settings.sched_only {
                    let (from, to) = (schedule::hh(self.settings.sched_from), schedule::hh(self.settings.sched_to));
                    ui.label(egui::RichText::new(trf!("По расписанию с {from} до {to}", "By schedule from {from} to {to}")).size(12.5).color(theme::WEAK));
                }
            });
            if next.is_empty() {
                ui.horizontal(|ui| {
                    ui.add_space(26.0);
                    ui.label(egui::RichText::new(tr!("В очереди нет загрузок", "There are no downloads in the queue")).size(13.5).color(theme::TEXT2))
                        .on_hover_text(tr!("Игры встают сюда, если нажать «Установить», пока качается другая.", "Games go here if you press \"Install\" while another one is downloading."));
                });
                ui.add_space(14.0);
            }
            for (at, (i, q)) in next.into_iter().enumerate() {
                let (done, total) = self.queue_size(q);
                let follows = at == 0 && !q.paused && !queue_paused && active.is_some();
                row(
                    ui,
                    Row {
                        key: egui::Id::new(("q", q.appid)),
                        appid: q.appid,
                        name: &q.name,
                        size: Some((done, total)),
                        top: if follows { tr!("СЛЕДУЮЩАЯ", "NEXT").into() } else { state_of(q).to_uppercase() },
                        error: false,
                        remove: Some((Act::Unqueue(i), tr!("Убрать из очереди (скачанное останется на диске)", "Remove from the queue (the downloaded files stay on disk)"))),
                    },
                    &mut acts,
                    |ui, acts| {
                        if theme::icon_button(ui, theme::icon_download, false).on_hover_text(tr!("Скачать сейчас", "Download now")).clicked() {
                            acts.push(Act::Now(i));
                        }
                    },
                    |ui, acts| self.queue_menu(ui, i, q, acts),
                );
            }

            // Not finished: started downloads outside the queue (stopped, removed from the queue).
            let partials: Vec<&local::Game> =
                self.games.iter().filter(|g| !g.ready && Some(g.appid) != top_id && !queue.iter().any(|q| q.appid == g.appid)).collect();
            if !partials.is_empty() {
                section(ui, tr!("Не докачаны", "Not finished"), partials.len(), None, |_| {});
                for g in partials {
                    row(
                        ui,
                        Row {
                            key: egui::Id::new(("p", g.appid)),
                            appid: g.appid,
                            name: &g.name,
                            size: Some((partial_size(g), g.size)),
                            top: tr!("ОСТАНОВЛЕНА", "STOPPED").into(),
                            error: false,
                            remove: Some((Act::Uninstall(g.appid, g.name.clone()), tr!("Удалить скачанные файлы", "Delete the downloaded files"))),
                        },
                        &mut acts,
                        |ui, acts| {
                            if theme::icon_button(ui, theme::icon_download, false).on_hover_text(tr!("Докачать с того места, где остановилась", "Continue from where it stopped")).clicked() {
                                acts.push(Act::Resume(g.appid, g.name.clone()));
                            }
                        },
                        |ui, acts| {
                            menu_common(ui, g.appid, &g.name, true, acts);
                            theme::menu_sep(ui);
                            if theme::menu_item(ui, tr!("Продолжить загрузку", "Resume download")) {
                                acts.push(Act::Resume(g.appid, g.name.clone()));
                            }
                            if theme::menu_item(ui, tr!("Удалить скачанное...", "Delete downloaded files...")) {
                                acts.push(Act::Uninstall(g.appid, g.name.clone()));
                            }
                        },
                    );
                }
            }

            // Completed during this session.
            let done = DONE.lock().unwrap().1.clone();
            if !done.is_empty() {
                // "Clear" stands by the title, far from the "Play" buttons at the right.
                if section(ui, tr!("Завершено", "Completed"), done.len(), Some(tr!("Очистить список", "Clear the list")), |_| {}) {
                    acts.push(Act::ClearDone);
                }
                let installed: std::collections::HashSet<u32> = self.games.iter().filter(|g| g.ready).map(|g| g.appid).collect();
                let today = chrono::Local::now().date_naive();
                for d in &done {
                    let time = d.when.format("%H:%M");
                    let day = if d.when.date_naive() == today { trf!("СЕГОДНЯ {time}", "TODAY {time}") } else { d.when.format("%d.%m %H:%M").to_string() };
                    let top = match &d.result {
                        Ok(_) if d.install => trf!("ЗАВЕРШЕНО: {day}", "COMPLETED: {day}"),
                        Ok(t) => format!("{t} {day}"),
                        Err(e) => e.clone(),
                    };
                    let on_disk = installed.contains(&d.appid);
                    let can_play = d.result.is_ok() && d.install && on_disk;
                    row(
                        ui,
                        Row {
                            key: egui::Id::new(("d", d.appid)),
                            appid: d.appid,
                            name: &d.name,
                            size: (d.install && d.size > 0 && d.result.is_ok()).then_some((d.size, d.size)),
                            top,
                            error: d.result.is_err(),
                            remove: Some((Act::Forget(d.appid), tr!("Убрать из этого списка", "Remove from this list"))),
                        },
                        &mut acts,
                        |ui, acts| {
                            if can_play && theme::action_button(ui, tr!("Играть", "Play"), theme::PLAY, theme::PLAY_DARK, Some(theme::icon_play), true).clicked() {
                                acts.push(Act::Play(d.appid));
                            }
                        },
                        |ui, acts| {
                            menu_common(ui, d.appid, &d.name, on_disk, acts);
                            theme::menu_sep(ui);
                            if can_play && theme::menu_item(ui, tr!("Играть", "Play")) {
                                acts.push(Act::Play(d.appid));
                            }
                            if theme::menu_item(ui, tr!("Убрать из списка", "Remove from list")) {
                                acts.push(Act::Forget(d.appid));
                            }
                        },
                    );
                }
            }
            ui.add_space(14.0);
        });

        for a in acts {
            match a {
                Act::Stop(pause) => {
                    if let Some(inst) = net.install.as_ref().filter(|i| i.active()) {
                        inst.abort.store(true, Ordering::Relaxed);
                        if pause {
                            self.pause_download(inst.appid, net);
                        }
                    }
                }
                Act::Now(i) => {
                    if i < self.settings.downloads.len() {
                        let mut q = self.settings.downloads.remove(i);
                        q.paused = false;
                        // The game that runs gives way and goes on right after this one, as in Steam.
                        if let Some(inst) = net.install.as_ref().filter(|i| i.active() && i.download) {
                            self.pause_download(inst.appid, net);
                            if let Some(first) = self.settings.downloads.first_mut() {
                                first.paused = false;
                            }
                        }
                        self.settings.downloads.insert(0, q);
                        self.settings.queue_paused = false;
                    }
                }
                Act::ToggleQueue => self.settings.queue_paused = !self.settings.queue_paused,
                Act::SetPaused(i, p) => {
                    if let Some(q) = self.settings.downloads.get_mut(i) {
                        q.paused = p;
                    }
                }
                Act::Move(from, to) => {
                    if from < self.settings.downloads.len() && to < self.settings.downloads.len() {
                        let q = self.settings.downloads.remove(from);
                        self.settings.downloads.insert(to, q);
                    }
                }
                Act::Unqueue(i) => {
                    if i < self.settings.downloads.len() {
                        self.settings.downloads.remove(i);
                    }
                }
                Act::Resume(appid, name) => {
                    let snap = net.clone();
                    self.enqueue(appid, name, &snap);
                }
                Act::Uninstall(appid, name) => self.ask_uninstall(appid, name),
                Act::Page(appid) => {
                    self.close_extras(View::Library);
                    self.view = View::Library;
                    self.lib_page = Some(appid);
                }
                Act::Folder(appid) => {
                    if let Some(g) = self.games.iter().find(|g| g.appid == appid) {
                        local::open_folder(&g.dir);
                    }
                }
                Act::Play(appid) => self.start(appid, &ctx),
                Act::Forget(appid) => DONE.lock().unwrap().1.retain(|d| d.appid != appid),
                Act::Settings => self.open_settings(crate::settingsui::Sect::Downloads),
                Act::ClearDone => DONE.lock().unwrap().1.clear(),
            }
        }
    }
}

/// What was clicked on the downloads page (handled after drawing).
enum Act {
    /// Stop the current download: true - pause (to the front of the queue), false - cancel.
    Stop(bool),
    ToggleQueue,
    /// Download this one of the queue now.
    Now(usize),
    SetPaused(usize, bool),
    Move(usize, usize),
    Unqueue(usize),
    Resume(u32, String),
    Uninstall(u32, String),
    Page(u32),
    Folder(u32),
    Play(u32),
    Forget(u32),
    ClearDone,
    Settings,
}

/// Common row menu items: game page and folder.
fn menu_common(ui: &mut egui::Ui, appid: u32, name: &str, on_disk: bool, acts: &mut Vec<Act>) {
    theme::menu_header(ui, name);
    if ui.button(tr!("Страница игры", "Game page")).clicked() {
        acts.push(Act::Page(appid));
        ui.close_menu();
    }
    if on_disk && ui.button(tr!("Открыть папку игры", "Open game folder")).clicked() {
        acts.push(Act::Folder(appid));
        ui.close_menu();
    }
}

/// How much of an unfinished game is downloaded (folder size; recomputed at most every 10 s).
/// Counted in a background thread: walking a large game folder on a hard disk took long enough
/// to freeze the window. Until the first count is ready - 0.
pub fn partial_size(g: &local::Game) -> u64 {
    // appid -> (size, when counted, counting now)
    static CACHE: Mutex<Vec<(u32, u64, Option<std::time::Instant>, bool)>> = Mutex::new(Vec::new());
    let mut c = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    let i = match c.iter().position(|e| e.0 == g.appid) {
        Some(i) => i,
        None => {
            c.push((g.appid, 0, None, false));
            c.len() - 1
        }
    };
    let stale = c[i].2.is_none_or(|t| t.elapsed() >= std::time::Duration::from_secs(10));
    if stale && !c[i].3 {
        c[i].3 = true;
        let (appid, dir) = (g.appid, g.dir.clone());
        std::thread::spawn(move || {
            let size = local::dir_size(&dir);
            let mut c = CACHE.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(e) = c.iter_mut().find(|e| e.0 == appid) {
                *e = (appid, size, Some(std::time::Instant::now()), false);
            }
        });
    }
    c[i].1
}


/// A line of the page.
struct Row<'a> {
    key: egui::Id,
    appid: u32,
    name: &'a str,
    /// (downloaded, whole size); a whole size that is not known is 0.
    size: Option<(u64, u64)>,
    /// The state on the right.
    top: String,
    error: bool,
    /// The cross at the end, seen under the mouse.
    remove: Option<(Act, &'static str)>,
}

/// List row, as in Steam: the picture, the name with the size under it, the state with a small progress
/// bar, a button; the whole row is lit under the mouse and has a right-click menu.
fn row(ui: &mut egui::Ui, d: Row, acts: &mut Vec<Act>, button: impl FnOnce(&mut egui::Ui, &mut Vec<Act>), menu: impl FnOnce(&mut egui::Ui, &mut Vec<Act>)) {
    const H: f32 = 64.0;
    let (space, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), H), egui::Sense::hover());
    let r = space.shrink2(egui::vec2(8.0, 1.0));
    // Registered before the button and the cross, so they stay clickable on top of it.
    let whole = ui.interact(r, d.key, egui::Sense::click());
    let hot = ui.rect_contains_pointer(r);
    if hot {
        ui.painter().rect_filled(r, 2.0, theme::BUTTON().gamma_multiply(0.7));
    }
    let mut left = r.left() + 8.0;
    if !crate::custom::is_custom(d.appid) {
        let pic = egui::Rect::from_min_size(egui::pos2(left, r.center().y - 25.0), egui::vec2(107.0, 50.0));
        theme::game_pic(ui, pic, &header_url(d.appid), d.name);
        left = pic.right() + 14.0;
    }
    // From the right: the cross, the button, the state.
    let cross = egui::Rect::from_center_size(egui::pos2(r.right() - 16.0, r.center().y), egui::vec2(22.0, 22.0));
    if let Some((act, hint)) = d.remove.filter(|_| hot) {
        let resp = ui.interact(cross, d.key.with("x"), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(hint);
        ui.painter().rect_filled(cross, 2.0, if resp.hovered() { theme::WEAK } else { theme::DIM });
        theme::icon_cross(ui.painter(), cross.shrink(6.0), egui::Color32::WHITE);
        if resp.clicked() {
            acts.push(act);
        }
    }
    let area = egui::Rect::from_min_max(egui::pos2(left, r.top()), egui::pos2(cross.left() - 8.0, r.bottom()));
    let mut c = ui.new_child(egui::UiBuilder::new().max_rect(area).layout(egui::Layout::right_to_left(egui::Align::Center)));
    button(&mut c, acts);
    let used = c.min_rect();
    let right = if used.width() > 1.0 { used.left() - 14.0 } else { area.right() };
    let room = ((right - left) * 0.5).clamp(60.0, 340.0);
    let mut job = egui::text::LayoutJob::simple_singleline(d.top.clone(), theme::semibold(11.0), if d.error { theme::ERROR } else { theme::WEAK });
    job.wrap = egui::text::TextWrapping::truncate_at_width(room);
    let g = ui.painter().layout_job(job);
    let frac = d.size.filter(|(done, total)| *total > 0 && done < total).map(|(done, total)| (done as f64 / total as f64) as f32);
    let state = egui::Rect::from_min_size(egui::pos2(right - g.size().x, r.center().y - if frac.is_some() { 21.0 } else { g.size().y / 2.0 }), g.size());
    let cut = g.elided;
    ui.painter().galley(state.min, g, theme::WEAK);
    if cut {
        ui.interact(state, d.key.with("state"), egui::Sense::hover()).on_hover_text(&d.top);
    }
    let mut text_end = state.left();
    if let Some(f) = frac {
        let w = 130.0_f32.min(room);
        ui.painter().text(egui::pos2(right, r.center().y - 5.0), egui::Align2::RIGHT_TOP, trf!("ГОТОВО {:.0}%", "{:.0}% COMPLETE", f * 100.0), theme::semibold(11.5), egui::Color32::WHITE);
        bar(ui.painter(), egui::Rect::from_min_max(egui::pos2(right - w, r.center().y + 15.0), egui::pos2(right, r.center().y + 18.0)), f, theme::WEAK);
        text_end = text_end.min(right - w);
    }
    // The name and how much is on the disk.
    let wide = (text_end - left - 14.0).max(30.0);
    let line = |job: egui::text::LayoutJob| {
        let mut job = job;
        job.wrap = egui::text::TextWrapping::truncate_at_width(wide);
        ui.painter().layout_job(job)
    };
    let name = line(egui::text::LayoutJob::simple_singleline(crate::richtext::fix(ui, d.name), egui::FontId::proportional(15.0), egui::Color32::WHITE));
    let size = d.size.map(|(done, total)| {
        let mut job = egui::text::LayoutJob::default();
        let f = |c| egui::TextFormat { font_id: theme::semibold(10.5), color: c, ..Default::default() };
        job.append(&net::fmt_bytes(done), 0.0, f(theme::TEXT));
        let rest = if total > 0 { trf!(" / {} СКАЧАНО", " / {} DOWNLOADED", net::fmt_bytes(total)) } else { tr!(" СКАЧАНО", " DOWNLOADED").into() };
        job.append(&rest, 0.0, f(theme::WEAK));
        line(job)
    });
    let h = name.size().y + size.as_ref().map_or(0.0, |s| s.size().y + 1.0);
    let y = r.center().y - h / 2.0;
    let below = y + name.size().y + 1.0;
    ui.painter().galley(egui::pos2(left, y), name, egui::Color32::WHITE);
    if let Some(s) = size {
        ui.painter().galley(egui::pos2(left, below), s, theme::WEAK);
    }
    whole.context_menu(|ui| {
        theme::menu_style(ui);
        menu(ui, acts);
    });
}

/// For the section tour: a graph and a finished game, as if something had been downloaded.
pub(crate) fn tour_fill(finished: Option<(u32, String)>) {
    let mut g = GRAPH.lock().unwrap();
    for i in 0..60 {
        let wave = ((i as f32 * 0.35).sin() * 0.25 + 0.75) * 5.0e7;
        g.ticks.push_back(if i < 8 { Tick { net: 0.0, disk: 0.0 } } else { Tick { net: wave, disk: wave * 1.1 } });
    }
    g.peak = 5.0e7;
    drop(g);
    if let Some((appid, name)) = finished {
        DONE.lock().unwrap().1.push(Done { appid, name, result: Ok(String::new()), install: true, size: 398 * 1024 * 1024, when: chrono::Local::now() });
    }
}
