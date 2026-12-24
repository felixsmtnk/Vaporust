//! Game trailers inside Vaporust: the player of crates/video with its buttons, drawn right on the store
//! page, as in Steam. No browser and no extra programs. If the system has no decoder (Windows N
//! without the Media Feature Pack), a click opens the browser.
//!
//! One trailer plays at a time: on the page, over the whole window ("theater") or on the full screen.

use crate::util::Locked as _;
use crate::theme;
use eframe::egui::{self, Color32};
use std::cell::RefCell;
use std::sync::Mutex;

/// What the user chose; kept in the settings (see `tick`).
#[derive(Clone, Copy, PartialEq)]
struct Prefs {
    /// Play in the program (off - in the browser).
    in_app: bool,
    /// "Autoplay videos": the trailer starts when the page opens.
    autoplay: bool,
    muted: bool,
    volume: f32,
}

static PREFS: Mutex<Prefs> = Mutex::new(Prefs { in_app: true, autoplay: true, muted: true, volume: 0.7 });

fn prefs() -> Prefs {
    *PREFS.locked()
}

/// The longest time between the clicks of a double one, in seconds. Shorter than in Windows: a pause and a
/// start again, one after the other, must not open the full screen.
const DOUBLE: f64 = 0.25;

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Page,
    Theater,
    Full,
}

struct Live {
    player: video::Player,
    url: String,
    title: String,
    mode: Mode,
    /// Where to return from the theater and the full screen (opened from the library - nowhere).
    from_page: bool,
    /// The slider is being dragged: the position it shows (seek on release).
    drag: Option<f64>,
    /// The failure or the missing sound is already in the log.
    logged: bool,
    /// The pass it was last drawn in: a page that is gone stops its trailer.
    seen: u64,
    /// Paused because it was scrolled out of view.
    hidden: bool,
    /// When the picture was last clicked (for the double click).
    clicked: f64,
    /// The window was told to cover the monitor.
    covers: bool,
    /// A live broadcast (no line to move along, no end) and its page on the site.
    stream: Option<String>,
}

thread_local! {
    static LIVE: RefCell<Option<Live>> = const { RefCell::new(None) };
}

fn start(ctx: &egui::Context, url: &str, title: &str, mode: Mode, muted: bool, width: u32, stream: Option<&str>) {
    let opts = video::Options { autoplay: true, sound: true, muted, volume: prefs().volume, looping: false, width };
    let live = Live {
        player: video::Player::new(ctx, fetch(), if stream.is_some() { video::Source::Live(url.to_string()) } else { source(url) }, &opts),
        url: url.to_string(),
        title: title.to_string(),
        mode,
        from_page: mode == Mode::Page,
        drag: None,
        logged: false,
        seen: ctx.cumulative_pass_nr(),
        hidden: false,
        clicked: f64::NEG_INFINITY,
        covers: false,
        stream: stream.map(str::to_string),
    };
    // Dropping the previous player stops its download, decoders and sound.
    LIVE.with(|l| *l.borrow_mut() = Some(live));
    ctx.request_repaint();
}

/// Play over the whole window (the "Trailer" item of a library page), or in the browser.
pub fn open(ctx: &egui::Context, url: &str, title: &str) {
    if prefs().in_app && playable(url) {
        start(ctx, url, title, Mode::Theater, false, 1280, None);
    } else {
        crate::util::open_url(ctx, url);
    }
}

/// What the player understands: Steam's HLS playlists and plain MP4 files.
fn playable(url: &str) -> bool {
    let path = url.split(['?', '#']).next().unwrap_or("");
    url.starts_with("https://") && (path.ends_with(".m3u8") || path.ends_with(".mp4"))
}

fn source(url: &str) -> video::Source {
    let path = url.split(['?', '#']).next().unwrap_or("");
    if path.ends_with(".mp4") {
        video::Source::Mp4(url.to_string())
    } else {
        video::Source::Hls(url.to_string())
    }
}

/// Videos are downloaded as all pictures: through the proxy of the settings, from public addresses only.
pub(crate) fn fetch() -> video::Fetch {
    std::sync::Arc::new(|url, max, needed| crate::http::get(url, max, needed).map(|r| r.0))
}

/// A live broadcast on its page. True - it stopped (the page says what to do).
pub fn stream(ui: &mut egui::Ui, r: egui::Rect, url: &str, page: &str, title: &str) -> bool {
    if !LIVE.with(|l| l.borrow().as_ref().is_some_and(|l| l.url == url)) {
        // Opened by the user to watch: with the sound, whatever was chosen for trailers.
        let quiet = std::env::var_os("VAPORUST_TOUR").is_some();
        start(ui.ctx(), url, title, Mode::Page, quiet, 1280, Some(page));
    }
    let Some(mut live) = LIVE.with(|l| l.borrow_mut().take()) else { return false };
    live.seen = ui.ctx().cumulative_pass_nr();
    if live.mode == Mode::Page {
        live.player.poll(ui.ctx());
        surface(ui, r, &mut live, None);
    } else {
        ui.painter().rect_filled(r, 0.0, Color32::BLACK);
    }
    let over = live.player.status() == video::Status::Failed;
    LIVE.with(|l| *l.borrow_mut() = Some(live));
    over
}

/// The picture of a trailer in full size: the shop gives the address of a small one.
fn sharp(poster: &str) -> String {
    match poster.rsplit_once('/') {
        Some((path, file)) if file.starts_with("movie") => format!("{path}/movie_full.jpg"),
        _ => poster.to_string(),
    }
}

/// The picture under a trailer that does not play yet. The small one is stretched over the whole place
/// only if there is no other.
fn paint_poster(ui: &egui::Ui, r: egui::Rect, poster: &str) {
    let full = sharp(poster);
    let img = egui::Image::new(crate::imgload::still(&full));
    match img.load_for_size(ui.ctx(), r.size()) {
        Err(_) => crate::newsfeed::cover_image(ui, r, poster),
        Ok(_) => crate::newsfeed::cover_image(ui, r, &full),
    }
}

/// The main window over the whole monitor it stands on (and back).
fn full_screen(ctx: &egui::Context, on: bool) {
    crate::winframe::FULL.store(on, std::sync::atomic::Ordering::Relaxed);
    ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(on));
}

fn clock(t: f64) -> String {
    let s = t.max(0.0) as u64;
    format!("{}:{:02}", s / 60, s % 60)
}

/// The trailer on a store page: the picture until it plays, then the video in its place.
/// `fresh` - the page has just opened or the trailer was just chosen. Returns true when the video
/// came to its end (the page then shows the next picture).
pub fn show(ui: &mut egui::Ui, r: egui::Rect, url: &str, poster: &str, title: &str, fresh: bool) -> bool {
    let p = prefs();
    let here = LIVE.with(|l| l.borrow().as_ref().is_some_and(|l| l.url == url));
    let can = p.in_app && playable(url);
    if !here {
        let resp = ui.interact(r, ui.id().with("trailer_poster"), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        paint_poster(ui, r, poster);
        ui.painter().circle_filled(r.center(), 32.0, Color32::from_black_alpha(if resp.hovered() { 200 } else { 150 }));
        theme::icon_play(ui.painter(), egui::Rect::from_center_size(r.center(), egui::vec2(24.0, 24.0)), Color32::WHITE);
        if can && ui.rect_contains_pointer(r) {
            autoplay_box(ui, r);
        }
        let auto = can && fresh && prefs().autoplay && !crate::lite::on() && !crate::notify::in_tray() && ui.is_rect_visible(r);
        if auto || (can && resp.clicked()) {
            let px = (r.width() * ui.ctx().pixels_per_point()) as u32;
            // As in Steam: a trailer that starts by itself is silent until the sound is turned on once.
            start(ui.ctx(), url, title, Mode::Page, p.muted, px.max(480), None);
        } else if resp.clicked() {
            crate::util::open_url(ui.ctx(), url);
        }
        return false;
    }
    let Some(mut live) = LIVE.with(|l| l.borrow_mut().take()) else { return false };
    live.seen = ui.ctx().cumulative_pass_nr();
    let mut ended = false;
    if live.mode == Mode::Page {
        let visible = ui.is_rect_visible(r) && !crate::notify::in_tray();
        if !visible && !live.player.is_paused() {
            live.player.pause();
            live.hidden = true;
        } else if visible && std::mem::take(&mut live.hidden) {
            live.player.play();
        }
        live.player.poll(ui.ctx());
        ended = live.player.take_ended();
        surface(ui, r, &mut live, Some(poster));
    } else {
        ui.painter().rect_filled(r, 0.0, Color32::BLACK);
    }
    LIVE.with(|l| *l.borrow_mut() = Some(live));
    ended && p.autoplay
}

/// Settings in and out, the theater and the full screen (every frame of the main window).
pub fn tick(ctx: &egui::Context, s: &mut crate::settings::Settings) {
    static LAST: Mutex<Option<Prefs>> = Mutex::new(None);
    let mut last = LAST.locked();
    let now = prefs();
    if last.is_some_and(|l| l != now) {
        // Changed on the player itself.
        (s.trailer_autoplay, s.trailer_muted, s.trailer_volume) = (now.autoplay, now.muted, now.volume);
    }
    let set = Prefs { in_app: s.trailer_in_app, autoplay: s.trailer_autoplay, muted: s.trailer_muted, volume: s.trailer_volume };
    *PREFS.locked() = set;
    *last = Some(set);
    drop(last);

    let Some(mut live) = LIVE.with(|l| l.borrow_mut().take()) else { return };
    // The page is gone (another section, another game): the trailer stops with it.
    if live.from_page && ctx.cumulative_pass_nr() > live.seen + 2 {
        if live.covers {
            full_screen(ctx, false);
        }
        return;
    }
    let mut close = false;
    match live.mode {
        Mode::Page => {}
        Mode::Theater => {
            live.player.poll(ctx);
            let screen = ctx.screen_rect();
            egui::Area::new("trailer_theater".into()).order(egui::Order::Foreground).fixed_pos(screen.min).show(ctx, |ui| {
                let back = ui.allocate_rect(screen, egui::Sense::click());
                ui.painter().rect_filled(screen, 0.0, Color32::from_black_alpha(225));
                let room = screen.shrink2(egui::vec2(24.0, 40.0));
                let w = room.width().min(room.height() * 16.0 / 9.0);
                let r = egui::Rect::from_center_size(room.center(), egui::vec2(w, w * 9.0 / 16.0));
                surface(ui, r, &mut live, None);
                let x = egui::Rect::from_center_size(egui::pos2(screen.right() - 24.0, screen.top() + 22.0), egui::vec2(28.0, 28.0));
                let q = ui.interact(x, ui.id().with("close"), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                theme::icon_cross(ui.painter(), x.shrink(8.0), if q.hovered() { Color32::WHITE } else { theme::TEXT2 });
                ui.painter().text(egui::pos2(room.left(), screen.top() + 22.0), egui::Align2::LEFT_CENTER, crate::richtext::fix(ui, &live.title), theme::semibold(15.0), Color32::WHITE);
                close = q.clicked() || (back.clicked() && ui.input(|i| i.pointer.interact_pos()).is_some_and(|p| !r.contains(p)));
            });
            close |= ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        }
        Mode::Full => {
            // The main window itself takes the whole monitor: a second window opened on another one.
            live.player.poll(ctx);
            let screen = ctx.screen_rect();
            egui::Area::new("trailer_full".into()).order(egui::Order::Foreground).fixed_pos(screen.min).constrain(false).show(ctx, |ui| {
                ui.allocate_rect(screen, egui::Sense::click());
                surface(ui, screen, &mut live, None);
            });
            close = ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape) || i.consume_key(egui::Modifiers::NONE, egui::Key::F11));
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
    }
    if close {
        if !live.from_page && live.mode == Mode::Theater {
            return;
        }
        live.mode = if live.from_page { Mode::Page } else { Mode::Theater };
    }
    if (live.mode == Mode::Full) != live.covers {
        live.covers = !live.covers;
        full_screen(ctx, live.covers);
    }
    LIVE.with(|l| *l.borrow_mut() = Some(live));
}

/// "Autoplay videos" in the corner of the video, as in Steam.
fn autoplay_box(ui: &mut egui::Ui, r: egui::Rect) {
    let text = tr!("Автовоспроизведение", "Autoplay videos");
    let g = ui.painter().layout_no_wrap(text.to_string(), egui::FontId::proportional(12.0), Color32::WHITE);
    let b = egui::Rect::from_min_size(r.min + egui::vec2(8.0, 8.0), g.size() + egui::vec2(32.0, 10.0));
    let q = ui.interact(b, ui.id().with("trailer_auto"), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
    let p = ui.painter();
    p.rect_filled(b, 3.0, Color32::from_black_alpha(if q.hovered() { 215 } else { 170 }));
    let c = egui::Rect::from_center_size(egui::pos2(b.left() + 14.0, b.center().y), egui::vec2(14.0, 14.0));
    let mut set = PREFS.locked();
    p.rect_filled(c, 2.0, if set.autoplay { theme::ACCENT() } else { Color32::from_white_alpha(40) });
    if set.autoplay {
        theme::icon_check(p, c.shrink(3.0), Color32::WHITE);
    }
    p.galley(egui::pos2(c.right() + 7.0, b.center().y - g.size().y / 2.0), g, Color32::WHITE);
    if q.clicked() {
        set.autoplay = !set.autoplay;
    }
}

fn icon_speaker(p: &egui::Painter, r: egui::Rect, c: Color32, on: bool) {
    let at = |x: f32, y: f32| r.min + egui::vec2(r.width() * x, r.height() * y);
    p.rect_filled(egui::Rect::from_two_pos(at(0.0, 0.34), at(0.2, 0.66)), 0.0, c);
    p.add(egui::Shape::convex_polygon(vec![at(0.16, 0.34), at(0.46, 0.08), at(0.46, 0.92), at(0.16, 0.66)], c, egui::Stroke::NONE));
    let s = egui::Stroke::new(1.6_f32, c);
    if on {
        for (x, h) in [(0.62, 0.18), (0.8, 0.32)] {
            p.add(egui::Shape::line(vec![at(x, 0.5 - h), at(x + 0.1, 0.5), at(x, 0.5 + h)], s));
        }
    } else {
        p.line_segment([at(0.62, 0.32), at(0.96, 0.68)], s);
        p.line_segment([at(0.96, 0.32), at(0.62, 0.68)], s);
    }
}

fn icon_full(p: &egui::Painter, r: egui::Rect, c: Color32) {
    let s = egui::Stroke::new(1.8_f32, c);
    let d = r.width() * 0.32;
    for (corner, x, y) in [(r.left_top(), 1.0, 1.0), (r.right_top(), -1.0, 1.0), (r.left_bottom(), 1.0, -1.0), (r.right_bottom(), -1.0, -1.0)] {
        p.add(egui::Shape::line(vec![corner + egui::vec2(d * x, 0.0), corner, corner + egui::vec2(0.0, d * y)], s));
    }
}

fn icon_theater(p: &egui::Painter, r: egui::Rect, c: Color32) {
    p.rect_stroke(r.shrink2(egui::vec2(0.0, r.height() * 0.2)), 1.0, egui::Stroke::new(1.8_f32, c));
}

/// The video with its controls inside `r`.
fn surface(ui: &mut egui::Ui, r: egui::Rect, w: &mut Live, poster: Option<&str>) {
    let resp = ui.interact(r, ui.id().with("trailer_video"), egui::Sense::click());
    ui.painter().rect_filled(r, 0.0, Color32::BLACK);
    let status = w.player.status();
    w.player.set_width((r.width() * ui.ctx().pixels_per_point()) as u32);
    if !w.logged {
        if let Some(why) = w.player.error().or_else(|| w.player.silent()) {
            w.logged = true;
            crate::errlog::write(tr!("трейлер", "trailer"), &why);
        }
    }
    if status == video::Status::Failed && w.stream.is_some() {
        return;
    }
    if status == video::Status::Failed {
        if let Some(u) = poster {
            paint_poster(ui, r, u);
            ui.painter().rect_filled(r, 0.0, Color32::from_black_alpha(170));
        }
        let p = ui.painter();
        p.text(r.center() - egui::vec2(0.0, 12.0), egui::Align2::CENTER_CENTER, tr!("Видео не воспроизводится", "The video does not play"), theme::semibold(16.0), Color32::WHITE);
        p.text(r.center() + egui::vec2(0.0, 10.0), egui::Align2::CENTER_CENTER, tr!("Щелкните, чтобы открыть его в браузере", "Click to open it in the browser"), egui::FontId::proportional(12.5), theme::TEXT2);
        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            crate::util::open_url(ui.ctx(), &w.url);
        }
        return;
    }
    match w.player.texture().filter(|(_, s)| s.x > 0.0 && s.y > 0.0) {
        // The picture keeps its proportions.
        Some((tex, size)) => {
            let k = (r.width() / size.x).min(r.height() / size.y);
            let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
            ui.painter().image(tex, egui::Rect::from_center_size(r.center(), size * k), uv, Color32::WHITE);
        }
        None => {
            if let Some(u) = poster {
                paint_poster(ui, r, u);
            }
        }
    }
    let playing = !w.player.is_paused() && status != video::Status::Ended;
    if matches!(status, video::Status::Loading | video::Status::Buffering) {
        crate::spin::at(ui, egui::Rect::from_center_size(r.center(), egui::vec2(36.0, 36.0)));
    }
    // On the page the bar is there while the mouse is over the video, as in Steam; on the whole screen
    // it goes away when the mouse rests.
    let gear = ui.id().with("trailer_gear_menu");
    let menu = ui.memory(|m| m.is_popup_open(gear));
    let over = ui.input(|i| i.pointer.hover_pos()).is_some_and(|p| r.contains(p));
    let rest = ui.input(|i| i.pointer.time_since_last_movement());
    let bar = !playing || menu || w.drag.is_some() || (over && (w.mode == Mode::Page || rest < 2.5));
    if !bar && w.mode == Mode::Full {
        ui.ctx().set_cursor_icon(egui::CursorIcon::None);
    }
    let toggle = |w: &mut Live| {
        if w.player.status() == video::Status::Ended {
            w.player.seek(0.0);
            w.player.play();
        } else {
            w.player.toggle();
        }
    };
    if bar {
        if w.mode == Mode::Page && w.stream.is_none() {
            autoplay_box(ui, r);
        }
        controls(ui, r, w, playing, gear, &toggle);
    }
    let space = w.mode != Mode::Page && ui.input(|i| i.key_pressed(egui::Key::Space));
    // The second click of a double one: soon after the first, both on the picture. Two clicks that came in
    // one frame (the computer was busy) say nothing about the time between them.
    let double = resp.clicked() && {
        let (now, clicks) = ui.input(|i| (i.time, i.events.iter().filter(|e| matches!(e, egui::Event::PointerButton { button: egui::PointerButton::Primary, pressed: false, .. })).count()));
        let double = clicks == 1 && now - w.clicked < DOUBLE;
        w.clicked = if double { f64::NEG_INFINITY } else { now };
        double
    };
    if double {
        // The first click paused or started it: back as it was.
        toggle(w);
        w.mode = if w.mode == Mode::Full { if w.from_page { Mode::Page } else { Mode::Theater } } else { Mode::Full };
    } else if space || resp.clicked() {
        toggle(w);
    }
}

fn controls(ui: &mut egui::Ui, r: egui::Rect, w: &mut Live, playing: bool, gear: egui::Id, toggle: &dyn Fn(&mut Live)) {
    let shade = egui::Rect::from_min_max(egui::pos2(r.left(), r.bottom() - 76.0), r.max);
    theme::vgradient_rect(ui.painter(), shade, Color32::TRANSPARENT, Color32::from_black_alpha(205));
    let stream = w.stream.is_some();
    let (dur, pos) = (w.player.duration(), w.drag.unwrap_or_else(|| w.player.position()));
    // The line of the video: played, loaded, the rest; a click or a drag moves along it.
    if !stream {
    let line = egui::Rect::from_min_size(egui::pos2(r.left() + 10.0, r.bottom() - 44.0), egui::vec2(r.width() - 20.0, 8.0));
    let q = ui.interact(line.expand2(egui::vec2(0.0, 5.0)), ui.id().with("trailer_line"), egui::Sense::click_and_drag()).on_hover_cursor(egui::CursorIcon::PointingHand);
    let part = |t: f64| line.with_max_x(line.left() + line.width() * if dur > 0.0 { (t / dur).clamp(0.0, 1.0) as f32 } else { 0.0 });
    let tall = |a: egui::Rect| if q.hovered() || q.dragged() { a } else { a.shrink2(egui::vec2(0.0, 1.5)) };
    ui.painter().rect_filled(tall(line), 1.0, Color32::from_white_alpha(50));
    ui.painter().rect_filled(tall(part(w.player.buffered())), 1.0, Color32::from_white_alpha(60));
    ui.painter().rect_filled(tall(part(pos)), 1.0, theme::ACCENT());
    if dur > 0.0 {
        let to = q.interact_pointer_pos().map(|p| ((p.x - line.left()) / line.width()).clamp(0.0, 1.0) as f64 * dur);
        if q.dragged() {
            w.drag = to;
        }
        if q.drag_stopped() || q.clicked() {
            if let Some(t) = to.or(w.drag) {
                w.player.seek(t);
            }
            w.drag = None;
        }
    }
    }
    let y = r.bottom() - 18.0;
    let hit = |ui: &mut egui::Ui, x: f32, name: &'static str, tip: &str| {
        let b = egui::Rect::from_center_size(egui::pos2(x, y), egui::vec2(28.0, 28.0));
        let q = ui.interact(b, ui.id().with(("trailer", name)), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        let c = if q.hovered() { Color32::WHITE } else { theme::TEXT2 };
        (b.shrink(6.5), q.on_hover_text(tip), c)
    };
    let mut x = r.left() + 24.0;
    let (b, q, c) = hit(ui, x, "play", if playing { tr!("Приостановить", "Pause") } else { tr!("Воспроизвести", "Play") });
    if playing { theme::icon_pause(ui.painter(), b, c) } else { theme::icon_play(ui.painter(), b, c) }
    if q.clicked() {
        toggle(w);
    }
    x += 32.0;
    if w.player.has_audio() {
        let muted = w.player.muted();
        let (b, q, c) = hit(ui, x, "sound", if muted { tr!("Включить звук", "Unmute") } else { tr!("Выключить звук", "Mute") });
        icon_speaker(ui.painter(), b, c, !muted);
        if q.clicked() {
            w.player.set_muted(!muted);
            PREFS.locked().muted = !muted;
        }
        x += 20.0;
        let v = egui::Rect::from_min_size(egui::pos2(x, y - 2.0), egui::vec2(54.0, 4.0));
        let q = ui.interact(v.expand2(egui::vec2(3.0, 9.0)), ui.id().with("trailer_volume"), egui::Sense::click_and_drag()).on_hover_cursor(egui::CursorIcon::PointingHand);
        let level = if muted { 0.0 } else { w.player.volume() };
        ui.painter().rect_filled(v, 2.0, Color32::from_white_alpha(60));
        ui.painter().rect_filled(v.with_max_x(v.left() + v.width() * level), 2.0, Color32::WHITE);
        if let Some(p) = q.interact_pointer_pos() {
            let level = ((p.x - v.left()) / v.width()).clamp(0.0, 1.0);
            w.player.set_volume(level);
            w.player.set_muted(level == 0.0);
            let mut set = PREFS.locked();
            (set.volume, set.muted) = (level.max(0.05), level == 0.0);
        }
        x += 66.0;
    }
    if stream {
        ui.painter().circle_filled(egui::pos2(x + 4.0, y), 4.0, if playing { Color32::from_rgb(230, 60, 60) } else { theme::DIM });
        ui.painter().text(egui::pos2(x + 13.0, y), egui::Align2::LEFT_CENTER, tr!("В ЭФИРЕ", "LIVE"), theme::semibold(12.0), Color32::WHITE);
    } else {
    ui.painter().text(egui::pos2(x, y), egui::Align2::LEFT_CENTER, format!("{} / {}", clock(pos), clock(dur)), egui::FontId::proportional(12.5), Color32::WHITE);
    }
    let mut x = r.right() - 24.0;
    let full = w.mode == Mode::Full;
    let (b, q, c) = hit(ui, x, "full", if full { tr!("Выйти из полноэкранного режима", "Exit full screen") } else { tr!("Полноэкранный режим", "Full screen") });
    icon_full(ui.painter(), b, c);
    if q.clicked() {
        w.mode = if !full { Mode::Full } else if w.from_page { Mode::Page } else { Mode::Theater };
    }
    if !full {
        x -= 34.0;
        let on = w.mode == Mode::Theater;
        let (b, q, c) = hit(ui, x, "theater", if on { tr!("Выйти из режима кинотеатра", "Exit theater mode") } else { tr!("Режим кинотеатра", "Theater mode") });
        icon_theater(ui.painter(), b, c);
        if q.clicked() && (w.from_page || !on) {
            w.mode = if on { Mode::Page } else { Mode::Theater };
        }
    }
    let list = w.player.qualities();
    if list.len() > 1 {
        x -= 34.0;
        let (b, q, c) = hit(ui, x, "gear", tr!("Качество", "Quality"));
        theme::icon_gear(ui.painter(), b, c);
        if q.clicked() {
            ui.memory_mut(|m| m.toggle_popup(gear));
        }
        egui::popup_above_or_below_widget(ui, gear, &q, egui::AboveOrBelow::Above, egui::PopupCloseBehavior::CloseOnClick, |ui| {
            theme::menu_style(ui);
            ui.set_min_width(90.0);
            let (cur, auto) = w.player.quality();
            if ui.selectable_label(auto, tr!("Авто", "Auto")).clicked() {
                w.player.set_quality(None);
            }
            for (i, height) in list.iter().enumerate() {
                if ui.selectable_label(!auto && cur == i, format!("{height}p")).clicked() {
                    w.player.set_quality(Some(i));
                }
            }
            if ui.selectable_label(false, tr!("В браузере", "In the browser")).clicked() {
                crate::util::open_url(ui.ctx(), w.stream.as_ref().unwrap_or(&w.url));
            }
        });
    }
}

/// A trailer is on the screen over the page: other Esc handlers wait.
pub fn on_top() -> bool {
    LIVE.with(|l| l.borrow().as_ref().is_some_and(|l| l.mode != Mode::Page))
}

#[cfg(test)]
mod tests {
    #[test]
    fn posters() {
        let base = "https://shared.akamai.steamstatic.com/store_item_assets/steam/apps/1";
        for small in ["movie.293x165.jpg?t=1", "movie_600x337.jpg?t=2", "movie.jpg"] {
            assert_eq!(super::sharp(&format!("{base}/{small}")), format!("{base}/movie_full.jpg"));
        }
        assert_eq!(super::sharp("https://x/header.jpg?t=1"), "https://x/header.jpg?t=1");
    }

    #[test]
    fn what_plays() {
        assert!(super::playable("https://video.akamai.steamstatic.com/a/hls_264_master.m3u8?t=1"));
        assert!(super::playable("https://x/movie_max.mp4"));
        assert!(!super::playable("https://x/dash_h264.mpd?t=1"));
        assert!(!super::playable("http://x/a.m3u8"));
        assert!(matches!(super::source("https://x/movie.mp4?t=2"), video::Source::Mp4(_)));
    }
}

#[cfg(test)]
mod live {
    use eframe::egui;
    use std::time::{Duration, Instant};
    use video::Status;

    const TRAILERS: &str = "https://video.akamai.steamstatic.com/store_trailers/";

    fn player(ctx: &egui::Context, url: &str, sound: bool, looping: bool) -> video::Player {
        let opts = video::Options { autoplay: true, sound, muted: true, volume: 0.0, looping, width: 640 };
        video::Player::new(ctx, super::fetch(), super::source(&format!("{TRAILERS}{url}")), &opts)
    }

    /// Draw for `secs` or until `done`; how many different pictures there were.
    fn watch(ctx: &egui::Context, p: &mut video::Player, secs: u64, done: impl Fn(&video::Player) -> bool) -> usize {
        let started = Instant::now();
        let (mut frames, mut last) = (0, -1.0);
        while started.elapsed() < Duration::from_secs(secs) && !done(p) {
            let _ = ctx.run(Default::default(), |ctx| p.poll(ctx));
            if p.texture().is_some() && p.position() != last {
                frames += 1;
                last = p.position();
            }
            std::thread::sleep(Duration::from_millis(15));
        }
        println!("{:?} {:?} silent {:?}: {:.2} of {:.1}, loaded to {:.1}, frames {frames}, quality {:?} of {:?}, picture {:?}", p.status(), p.error(), p.silent(), p.position(), p.duration(), p.buffered(), p.quality(), p.qualities(), p.texture().map(|t| t.1));
        frames
    }

    /// Live: a real Steam trailer (Hades), muted: plays, stands still on pause, seeks, changes the quality, ends.
    #[test]
    #[ignore]
    fn trailer_plays_live() {
        let ctx = egui::Context::default();
        let mut p = player(&ctx, "1145360/312686/b0312c49135823cc34946e98148abfb8da71f0fb/1750627549/hls_264_master.m3u8?t=1600353465", true, false);
        assert!(watch(&ctx, &mut p, 8, |_| false) > 100);
        assert!(p.has_audio() && p.silent().is_none() && p.position() > 4.0);
        p.pause();
        watch(&ctx, &mut p, 1, |_| false);
        let at = p.position();
        watch(&ctx, &mut p, 1, |_| false);
        assert_eq!((p.position(), p.status()), (at, Status::Paused));
        p.seek(50.0);
        p.play();
        watch(&ctx, &mut p, 6, |p| p.position() > 52.0);
        assert!((52.0..53.0).contains(&p.position()));
        p.set_quality(Some(3));
        watch(&ctx, &mut p, 8, |p| p.position() > 55.0 && p.texture().is_some_and(|t| t.1.y == 1080.0));
        assert!(p.texture().unwrap().1.y == 1080.0 && p.status() == Status::Playing && p.position() < 60.0);
        p.seek(p.duration() - 1.5);
        watch(&ctx, &mut p, 8, |p| p.status() == Status::Ended);
        assert!(p.take_ended() && !p.take_ended());
        p.toggle();
        watch(&ctx, &mut p, 5, |p| p.status() == Status::Playing && p.position() > 0.5);
        assert!(p.position() < 3.0);
    }

    /// Live: one MP4 file, silent and looped, as the moving backgrounds of profiles.
    #[test]
    #[ignore]
    fn background_plays_live() {
        let ctx = egui::Context::default();
        let mut p = player(&ctx, "256801252/microtrailer.mp4", false, true);
        watch(&ctx, &mut p, 6, |p| p.position() > 1.0);
        assert!(!p.has_audio() && p.duration() > 1.0);
        let end = p.duration();
        assert!(watch(&ctx, &mut p, 12, |p| p.position() > end - 0.3) > 50);
        watch(&ctx, &mut p, 3, |p| p.position() < 1.0);
        assert!(p.position() < 1.0 && p.status() != Status::Ended, "starts again");
        // An MP4 with sound.
        let mut p = player(&ctx, "256801252/movie480.mp4", true, false);
        watch(&ctx, &mut p, 12, |p| p.position() > 3.0);
        assert!(p.has_audio() && p.position() > 3.0);
    }
}
