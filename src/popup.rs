//! Vaporust's own popup notifications, looking as in Steam: dark cards with a round gradient in the
//! bottom right corner of the screen (above the taskbar), on top of all windows, they do not take
//! focus. A card slides out from under the edge, lives 6 s (longer while hovered) and slides back.
//! Click - the action (chat with a friend, game page), cross - close. Each notification kind has its
//! own short sound (synthesized in memory, no files).
//!
//! Can be added from any thread (`push`), drawn by the main loop (`LauncherApp::popups_ui`).

use crate::util::{Locked as _, Shared as _};
use crate::LauncherApp;
use crate::theme::QuietImage;
use eframe::egui;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// What the notification is and what to do on click.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    /// New message (friend SteamID) - open the chat.
    Message(u64),
    /// A friend started a game - open the chat.
    FriendGame(u64),
    /// A friend came online - open the chat.
    FriendOnline(u64),
    /// Discount on a wishlisted game - store page (0 - several games: the wishlist).
    Sale(u32),
    /// A paid game is free to keep right now - store page.
    Free(u32),
    /// Game downloaded - game page in the library.
    Download(u32),
    /// Just a message (a test) - open Vaporust.
    Info,
    /// Message about a game (uninstalled, closed, launch error) - game page.
    Game(u32),
}

struct Popup {
    kind: Kind,
    title: String,
    body: String,
    /// Image on the right (emoticon or sticker from the message).
    image: Option<String>,
    /// Color of the stripe and name; None - by notification kind.
    accent: Option<egui::Color32>,
    /// When it was added; the start of its 6 seconds (moved while the card is hovered); when it began to leave.
    born: Instant,
    shown: Instant,
    leaving: Option<Instant>,
}

impl Popup {
    /// The visible part of the card, 0..1: it slides in and out in 0.3 s, as in Steam.
    fn share(&self) -> f32 {
        if !crate::imgload::animations() {
            return if self.leaving.is_some() { 0.0 } else { 1.0 };
        }
        let part = |t: Instant| (t.elapsed().as_secs_f32() / SLIDE).min(1.0);
        let ease = |x: f32| 1.0 - (1.0 - x).powi(3);
        ease(part(self.born)) * (1.0 - self.leaving.map_or(0.0, |t| ease(part(t))))
    }
}

const LIFE: Duration = Duration::from_secs(6);
const MAX: usize = 4;
const SLIDE: f32 = 0.3;
/// The size of Steam's own card. Cards are stacked back to back (a thin line between them).
const W: f32 = 280.0;
const H: f32 = 64.0;

static QUEUE: Mutex<Vec<Popup>> = Mutex::new(Vec::new());
static CTX: OnceLock<egui::Context> = OnceLock::new();

/// Draw the program again (from any thread).
pub fn wake() {
    if let Some(ctx) = CTX.get() {
        ctx.request_repaint();
    }
}
static SOUND: AtomicBool = AtomicBool::new(true);
static MUTE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
/// Clicks on cards - taken by the main loop.
static CLICKED: Mutex<Vec<Kind>> = Mutex::new(Vec::new());

pub fn init(ctx: &egui::Context) {
    let _ = CTX.set(ctx.clone());
}

pub fn set_mute(bits: u32) {
    MUTE.store(bits, Ordering::Relaxed);
}

pub fn set_sound(on: bool) {
    SOUND.store(on, Ordering::Relaxed);
}

/// Show a notification (from any thread). A repeat of the same kind (for example a second message
/// from the same friend) replaces the old card instead of adding a new one.
pub fn push(kind: Kind, title: impl Into<String>, body: impl Into<String>) {
    push_full(kind, title.into(), body.into(), None, None);
}

/// The same with an image and its own color (friend status: in game - green, online - blue).
pub fn push_full(kind: Kind, title: String, body: String, image: Option<String>, accent: Option<egui::Color32>) {
    add(Popup {
        kind,
        title,
        body,
        image,
        accent,
        born: Instant::now(),
        shown: Instant::now(),
        leaving: None,
    });
}

fn add(p: Popup) {
    // A hidden tour shows its own steps only.
    if crate::tour::hidden() && std::env::var_os("VAPORUST_TEST_POPUPS").is_none() {
        return;
    }
    let kind = p.kind;
    {
        let mut q = QUEUE.locked();
        // As in Steam: each notification separately, new ones at the bottom, old ones move up.
        // Only an exact repeat is removed.
        q.retain(|x| !(x.kind == p.kind && x.title == p.title && x.body == p.body));
        q.push(p);
        let extra = q.len().saturating_sub(MAX);
        q.drain(..extra);
    }
    let bit = match kind {
        Kind::Message(_) => 0,
        Kind::FriendGame(_) => 1,
        Kind::FriendOnline(_) => 2,
        Kind::Sale(_) => 3,
        Kind::Download(_) => 4,
        Kind::Info | Kind::Game(_) => 5,
        Kind::Free(_) => 6,
    };
    if SOUND.load(Ordering::Relaxed) && MUTE.load(Ordering::Relaxed) & (1 << bit) == 0 {
        // The sound is made right here in memory: not in the thread that asks for the card.
        std::thread::spawn(move || sound::play(kind));
    }
    if let Some(ctx) = CTX.get() {
        ctx.request_repaint();
    }
}

/// Clicks on notifications from the previous frame.
pub fn take_clicks() -> Vec<Kind> {
    std::mem::take(&mut *CLICKED.locked())
}

/// Work area of the primary monitor (without the taskbar), physical pixels.
#[cfg(windows)]
fn work_area() -> Option<egui::Rect> {
    use windows_sys::Win32::Foundation::RECT;
    use windows_sys::Win32::UI::WindowsAndMessaging::{SystemParametersInfoW, SPI_GETWORKAREA};
    // SAFETY: the parameter fills exactly one RECT.
    unsafe {
        let mut r: RECT = std::mem::zeroed();
        if SystemParametersInfoW(SPI_GETWORKAREA, 0, &mut r as *mut _ as _, 0) == 0 {
            return None;
        }
        Some(egui::Rect::from_min_max(
            egui::pos2(r.left as f32, r.top as f32),
            egui::pos2(r.right as f32, r.bottom as f32),
        ))
    }
}

#[cfg(not(windows))]
fn work_area() -> Option<egui::Rect> {
    None
}

/// The popup window is moved and resized in one step: with two egui commands its lower edge jumps.
#[cfg(windows)]
fn place(p: egui::Pos2, size: egui::Vec2) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{FindWindowW, SetWindowPos, SWP_NOACTIVATE, SWP_NOZORDER};
    let title: Vec<u16> = window_title().encode_utf16().chain([0]).collect();
    // SAFETY: the title ends with a zero; the window is checked.
    unsafe {
        let h = FindWindowW(std::ptr::null(), title.as_ptr());
        if !h.is_null() {
            SetWindowPos(h, std::ptr::null_mut(), p.x as i32, p.y as i32, size.x as i32, size.y as i32, SWP_NOACTIVATE | SWP_NOZORDER);
        }
    }
}

#[cfg(not(windows))]
fn place(_p: egui::Pos2, _size: egui::Vec2) {}

/// The process id is in the title: a second Vaporust has its own window.
fn window_title() -> String {
    format!("{} {}", tr!("Vaporust: уведомления", "Vaporust: notifications"), std::process::id())
}

/// A round gradient from the top left corner, as on Steam's cards.
fn gradient(p: &egui::Painter, r: egui::Rect, from: egui::Color32, to: egui::Color32) {
    const N: u32 = 12;
    let mut m = egui::Mesh::default();
    for y in 0..=2u32 {
        for x in 0..=N {
            let (u, v) = (x as f32 / N as f32, y as f32 / 2.0);
            let t = ((u / 1.55).powi(2) + v * v).sqrt().min(1.0);
            m.colored_vertex(r.lerp_inside(egui::vec2(u, v)), crate::theme::lerp_color(from, to, t));
        }
    }
    for y in 0..2 {
        for x in 0..N {
            let i = y * (N + 1) + x;
            m.add_triangle(i, i + 1, i + N + 1);
            m.add_triangle(i + 1, i + N + 2, i + N + 1);
        }
    }
    p.add(m);
}

impl LauncherApp {
    /// Draw notifications (a separate frameless window in the screen corner).
    pub(crate) fn popups_ui(&mut self, ctx: &egui::Context) {
        let (height, moving, people) = {
            let mut q = QUEUE.locked();
            for p in q.iter_mut().filter(|p| p.leaving.is_none() && p.shown.elapsed() >= LIFE) {
                p.leaving = Some(Instant::now());
            }
            q.retain(|p| p.leaving.is_none() || p.share() > 0.0);
            if q.is_empty() {
                return;
            }
            let people: Vec<u64> = q
                .iter()
                .filter_map(|p| match p.kind {
                    Kind::Message(id) | Kind::FriendGame(id) | Kind::FriendOnline(id) => Some(id),
                    _ => None,
                })
                .collect();
            let moving = q.iter().any(|p| p.leaving.is_some() || p.share() < 1.0);
            (q.iter().map(|p| H * p.share()).sum::<f32>(), moving, people)
        };
        ctx.request_repaint_after(Duration::from_millis(if moving { 15 } else { 250 }));
        // Friend avatars in notifications - from the friend list.
        let avatars: std::collections::HashMap<u64, String> = {
            let net = self.net.locked();
            let roster = net.roster.reading();
            // Somebody who is not in the list (a stranger's request) may have an open profile.
            let profile = |id: &u64| net.profiles.get(id).and_then(|p| p.as_ref().ok()).and_then(|p| p.avatar_url.clone());
            people
                .iter()
                .filter_map(|id| {
                    let hash = roster.get(id).and_then(|f| f.avatar_hash.as_ref());
                    Some((*id, hash.map(|h| format!("https://avatars.fastly.steamstatic.com/{h}_medium.jpg")).or_else(|| profile(id))?))
                })
                .collect()
        };
        let covers = &self.covers;
        let ppp = ctx.pixels_per_point();
        // As in Steam: snug against the bottom right corner of the work area (above the taskbar clock).
        let corner = work_area().map(|wa| wa.max);
        let at = |h: f32| corner.map(|c| egui::pos2(c.x - (W * ppp).round(), c.y - (h * ppp).round()));
        let mut builder = egui::ViewportBuilder::default()
            .with_title(window_title())
            .with_decorations(false)
            .with_resizable(false)
            .with_always_on_top()
            .with_taskbar(false)
            .with_active(false)
            .with_inner_size([W, H]);
        if let Some(p) = at(H) {
            builder = builder.with_position(p / ppp);
        }
        ctx.show_viewport_immediate(egui::ViewportId::from_hash_of("vaporust_popups"), builder, |ctx, _| {
            let want = egui::vec2((W * ppp).round(), (height * ppp).round().max(1.0));
            if let Some(p) = at(height) {
                // Only when it changes: the same call again would wake the window for nothing.
                static LAST: Mutex<Option<(egui::Pos2, egui::Vec2)>> = Mutex::new(None);
                let mut last = LAST.locked();
                if ctx.cumulative_pass_nr() == 0 || *last != Some((p, want)) || (ctx.screen_rect().height() * ppp - want.y).abs() > 1.5 {
                    *last = Some((p, want));
                    place(p, want);
                }
            }
            egui::CentralPanel::default().frame(egui::Frame::none().fill(BACK)).show(ctx, |ui| {
                let mut q = QUEUE.locked();
                // The cards from the top: the one that slides in or out shows its upper part.
                let origin = ui.max_rect().min;
                let mut y = origin.y;
                for (i, p) in q.iter_mut().enumerate() {
                    let h = H * p.share();
                    let slot = egui::Rect::from_min_size(egui::pos2(origin.x, y), egui::vec2(W, h));
                    y += h;
                    let resp = ui.interact(slot, ui.id().with((i, "card")), egui::Sense::click());
                    if resp.hovered() {
                        p.shown = Instant::now(); // does not disappear while the card is hovered
                    }
                    let mut inside = ui.new_child(egui::UiBuilder::new().max_rect(egui::Rect::from_min_size(slot.min, egui::vec2(W, H))));
                    inside.set_clip_rect(slot.intersect(ui.clip_rect()));
                    let on_cross = card(&mut inside, p, avatars_of(p.kind, &avatars), resp.hovered(), i > 0, covers);
                    if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() && p.leaving.is_none() {
                        if !on_cross {
                            CLICKED.locked().push(p.kind);
                        }
                        p.leaving = Some(Instant::now());
                    }
                }
            });
        });
    }
}

const FROM: egui::Color32 = egui::Color32::from_rgb(0x23, 0x26, 0x2e);
const BACK: egui::Color32 = egui::Color32::from_rgb(0x0e, 0x14, 0x1b);

fn avatars_of(k: Kind, all: &std::collections::HashMap<u64, String>) -> Option<&str> {
    match k {
        Kind::Message(id) | Kind::FriendGame(id) | Kind::FriendOnline(id) => all.get(&id).map(|s| s.as_str()),
        _ => None,
    }
}

/// One card; returns whether the mouse is on the cross.
fn card(ui: &mut egui::Ui, p: &Popup, avatar: Option<&str>, hovered: bool, line: bool, covers: &crate::covers::Covers) -> bool {
    let rect = ui.max_rect();
    let painter = ui.painter().clone();
    let accent = p.accent.unwrap_or_else(|| color(p.kind));
    gradient(&painter, rect, FROM, BACK);
    // Blue light under the mouse, as in Steam.
    let lit = ui.ctx().animate_bool_with_time(ui.id().with(("lit", p.born)), hovered, 0.25);
    if lit > 0.0 {
        gradient(&painter, rect, egui::Color32::from_rgba_unmultiplied(0x1f, 0x2a, 0x39, (lit * 125.0) as u8), egui::Color32::from_rgba_unmultiplied(0x1a, 0xa0, 0xff, (lit * 42.0) as u8));
    }
    if line {
        painter.hline(rect.x_range(), rect.top() + 0.5, egui::Stroke::new(1.0_f32, egui::Color32::from_white_alpha(18)));
    }
    let game = match p.kind {
        Kind::Sale(a) | Kind::Free(a) | Kind::Download(a) | Kind::Game(a) => a,
        _ => 0,
    };
    let icon = egui::Rect::from_min_size(rect.min + egui::vec2(10.0, 10.0), egui::vec2(44.0, 44.0));
    painter.rect_filled(icon, 0.0, crate::theme::SIDEBAR());
    let person = matches!(p.kind, Kind::Message(_) | Kind::FriendGame(_) | Kind::FriendOnline(_));
    match p.kind {
        Kind::Message(id) | Kind::FriendGame(id) | Kind::FriendOnline(id) => {
            // Steam gives everybody a face; until it is known - a plain figure.
            crate::theme::vgradient_rect(&painter, icon, egui::Color32::from_rgb(0x5a, 0x62, 0x70), egui::Color32::from_rgb(0x38, 0x3e, 0x4a));
            crate::theme::icon_person(&painter, icon.shrink(11.0), egui::Color32::from_rgb(0xb8, 0xbc, 0xbf));
            if let Some(u) = avatar {
                crate::looks::face(ui, icon, id, u);
            }
        }
        // Discounts on several wishlisted games: the star of the wishlist.
        Kind::Sale(0) => {
            crate::theme::vgradient_rect(&painter, icon, egui::Color32::from_rgb(0x2d, 0x9c, 0xf0), egui::Color32::from_rgb(0x1b, 0x5f, 0xc4));
            crate::theme::icon_star(&painter, icon.shrink(9.0), egui::Color32::WHITE);
        }
        // The game's own square icon, whole, as in Steam.
        _ if game != 0 && !matches!(covers.icon(game), crate::covers::Cover::Missing) => {
            if let crate::covers::Cover::Ready(t) = covers.icon(game) {
                painter.image(t.id(), icon, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), egui::Color32::WHITE);
            }
        }
        _ => {
            // Vaporust itself: its mark.
            let id = egui::Id::new("popup_mark");
            let tex: egui::TextureHandle = ui.data(|d| d.get_temp(id)).unwrap_or_else(|| {
                let i = crate::icons::icon(crate::icons::Kind::Launcher);
                let img = egui::ColorImage::from_rgba_unmultiplied([i.width as usize, i.height as usize], &i.rgba);
                let t = ui.ctx().load_texture("popup_mark", img, egui::TextureOptions::LINEAR);
                ui.data_mut(|d| d.insert_temp(id, t.clone()));
                t
            });
            let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
            painter.image(tex.id(), icon.shrink(1.0), uv, egui::Color32::WHITE);
        }
    }
    // The strip of the status (or of the kind) right after the picture.
    painter.rect_filled(egui::Rect::from_min_size(icon.right_top(), egui::vec2(3.0, 44.0)), 0.0, accent);
    let x = icon.right() + 3.0 + 12.0;
    let mut text_w = rect.right() - x - if hovered { 26.0 } else { 10.0 };
    // Emoticon or sticker from the message on the right.
    if let Some(url) = &p.image {
        let r = egui::Rect::from_center_size(egui::pos2(rect.right() - 32.0, rect.center().y), egui::vec2(40.0, 40.0));
        egui::Image::new(url.as_str()).paint_quiet(ui, r);
        text_w = r.left() - x - 6.0;
    }
    let title_color = match p.kind {
        Kind::FriendOnline(_) => crate::theme::ONLINE,
        _ if person && accent == crate::theme::IN_GAME => egui::Color32::from_rgb(0xe3, 0xff, 0xc2),
        _ => egui::Color32::WHITE,
    };
    let own = p.title == "Vaporust" && matches!(p.kind, Kind::Game(_) | Kind::Info);
    let title = text(ui, if own { kind_label(p.kind) } else { &p.title }, 13.0, title_color, text_w, 1);
    let body = text(ui, &p.body, 12.0, crate::theme::TEXT2, text_w, 2);
    let y = rect.center().y - (title.size().y + 1.0 + body.size().y) / 2.0;
    let below = y + title.size().y + 1.0;
    painter.galley(egui::pos2(x, y), title, title_color);
    painter.galley(egui::pos2(x, below), body, crate::theme::TEXT2);
    if !hovered {
        return false;
    }
    let xr = egui::Rect::from_center_size(rect.right_top() + egui::vec2(-13.0, 13.0), egui::vec2(20.0, 20.0));
    let over = ui.input(|i| i.pointer.hover_pos()).is_some_and(|h| xr.contains(h));
    crate::theme::icon_cross(&painter, xr.shrink(6.0), if over { egui::Color32::WHITE } else { crate::theme::WEAK });
    over
}

/// Text no wider than `width` and at most `rows` lines (the rest is cut with an ellipsis).
fn text(ui: &egui::Ui, s: &str, size: f32, color: egui::Color32, width: f32, rows: usize) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple(s.to_string(), egui::FontId::proportional(size), color, width);
    job.wrap.max_rows = rows;
    ui.fonts(|f| f.layout_job(job))
}

/// The title of a card that is about Vaporust itself.
fn kind_label(k: Kind) -> &'static str {
    match k {
        Kind::Game(_) => tr!("Библиотека", "Library"),
        _ => "Vaporust",
    }
}

fn color(k: Kind) -> egui::Color32 {
    match k {
        Kind::Message(_) => egui::Color32::from_rgb(90, 160, 240),
        Kind::FriendGame(_) => crate::theme::IN_GAME,
        Kind::FriendOnline(_) => egui::Color32::from_rgb(90, 190, 220),
        Kind::Sale(_) | Kind::Free(_) => egui::Color32::from_rgb(240, 180, 60),
        Kind::Download(_) => egui::Color32::from_rgb(120, 210, 140),
        Kind::Info => egui::Color32::from_gray(150),
        Kind::Game(_) => egui::Color32::from_gray(150),
    }
}

/// Short sounds made in memory (a stereo WAV): a set chosen in the settings, one tune per kind of
/// notification. The manner is that of Steam's desktop sounds - two or three quick clean notes that
/// fade in a quarter of a second - but the notes, their direction and the colour are our own, so that
/// nobody takes them for Steam's when both programs are open.
pub mod sound {
    use crate::util::Locked as _;
    use super::Kind;
    use std::f32::consts::PI;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Mutex;

    const RATE: usize = 44_100;
    /// Loudness of the loudest 50 ms: the same for every set and kind.
    const LEVEL: f32 = 0.085;

    /// How a set sounds. The tunes are in semitones from `base`.
    struct Voice {
        base: f32,
        /// Between the notes, ms.
        step: usize,
        /// Overtones: (times the pitch, level, fading per second).
        tone: &'static [(f32, f32, f32)],
        attack: f32,
        /// How far below its pitch a note starts, in semitones, and how fast it arrives.
        glide: (f32, f32),
        /// A knock at the beginning of each note.
        knock: f32,
        /// A breath of steam under the first note.
        breath: f32,
        /// A quiet echo.
        room: f32,
        /// Tunes: message, friend in game, friend online, discount, downloaded, other.
        tunes: [&'static [i32]; 6],
    }

    /// Sets of the settings, in this order.
    pub fn names() -> [&'static str; 6] {
        [
            tr!("Клапан", "Valve"),
            tr!("Искра", "Spark"),
            tr!("Капля", "Drop"),
            tr!("Стекло", "Glass"),
            tr!("Дерево", "Wood"),
            tr!("Пар", "Steam puff"),
        ]
    }

    const VOICES: [Voice; 6] = [
        // Quick clean notes that go down and come back: the mirror of Steam's rising ones.
        Voice {
            base: 587.33,
            step: 62,
            tone: &[(1.0, 1.0, 17.0), (2.0, 0.17, 24.0), (3.0, 0.04, 34.0)],
            attack: 0.004,
            glide: (0.0, 0.0),
            knock: 0.10,
            breath: 0.0,
            room: 0.05,
            tunes: [&[7, 0], &[7, 2, 10], &[2], &[12, 7, 10], &[7, 0, 5, 12], &[5]],
        },
        // The same speed, upwards, in open fifths and fourths; a little brighter.
        Voice {
            base: 523.25,
            step: 55,
            tone: &[(1.0, 1.0, 16.0), (2.0, 0.26, 22.0), (4.0, 0.05, 40.0)],
            attack: 0.003,
            glide: (0.0, 0.0),
            knock: 0.0,
            breath: 0.0,
            room: 0.10,
            tunes: [&[0, 7], &[0, 5, 12], &[7], &[7, 12, 19], &[0, 7, 12, 14], &[5]],
        },
        // Drops: every note slides up into its pitch.
        Voice {
            base: 659.26,
            step: 80,
            tone: &[(1.0, 1.0, 20.0), (2.0, 0.08, 30.0)],
            attack: 0.003,
            glide: (7.0, 55.0),
            knock: 0.0,
            breath: 0.0,
            room: 0.14,
            tunes: [&[0, 5], &[0, 3, 8], &[5], &[5, 8, 12], &[0, 5, 3, 12], &[0]],
        },
        // High and thin, with the uneven overtones of glass.
        Voice {
            base: 880.0,
            step: 68,
            tone: &[(1.0, 1.0, 11.0), (2.76, 0.16, 20.0), (5.4, 0.05, 38.0)],
            attack: 0.002,
            glide: (0.0, 0.0),
            knock: 0.0,
            breath: 0.0,
            room: 0.12,
            tunes: [&[4, 0], &[0, 7, 4], &[0], &[7, 4, 12], &[4, 0, 7, 12], &[0]],
        },
        // Low wooden bars.
        Voice {
            base: 392.0,
            step: 75,
            tone: &[(1.0, 1.0, 15.0), (3.93, 0.22, 42.0), (9.5, 0.05, 90.0)],
            attack: 0.002,
            glide: (0.0, 0.0),
            knock: 0.12,
            breath: 0.0,
            room: 0.08,
            tunes: [&[7, 12], &[0, 7, 4], &[7], &[12, 7, 16], &[0, 4, 7, 12], &[4]],
        },
        // One soft puff and a clean note out of it.
        Voice {
            base: 493.88,
            step: 70,
            tone: &[(1.0, 1.0, 14.0), (2.0, 0.12, 20.0)],
            attack: 0.012,
            glide: (2.0, 40.0),
            knock: 0.0,
            breath: 0.55,
            room: 0.10,
            tunes: [&[5, 12], &[0, 8, 5], &[5], &[12, 8, 15], &[0, 5, 8, 12], &[0]],
        },
    ];

    static SET: AtomicUsize = AtomicUsize::new(1);

    pub fn choose(set: usize) {
        SET.store(set.min(VOICES.len() - 1), Ordering::Relaxed);
    }

    fn slot(k: Kind) -> usize {
        match k {
            Kind::Message(_) => 0,
            Kind::FriendGame(_) => 1,
            Kind::FriendOnline(_) => 2,
            Kind::Sale(_) | Kind::Free(_) => 3,
            Kind::Download(_) => 4,
            Kind::Info | Kind::Game(_) => 5,
        }
    }

    pub fn wav(set: usize, k: Kind) -> Vec<u8> {
        let v = &VOICES[set.min(VOICES.len() - 1)];
        let tune = v.tunes[slot(k)];
        let ring = RATE * 45 / 100;
        let len = (tune.len() - 1) * v.step * RATE / 1000 + ring + RATE / 5;
        let (mut l, mut r) = (vec![0f32; len], vec![0f32; len]);
        let noise = |seed: &mut u32| {
            *seed ^= *seed << 13;
            *seed ^= *seed >> 17;
            *seed ^= *seed << 5;
            *seed as f32 / 2_147_483_648.0 - 1.0
        };
        let mut seed = 0x2545_F491u32;
        for (n, semi) in tune.iter().enumerate() {
            let at = n * v.step * RATE / 1000;
            let f = v.base * 2f32.powf(*semi as f32 / 12.0);
            // The last note is the main one; the notes walk a little from left to right.
            let vol = if n + 1 == tune.len() { 1.0 } else { 0.72 };
            let pan = if tune.len() > 1 { (n as f32 / (tune.len() - 1) as f32 - 0.5) * 0.36 } else { 0.0 };
            let (gl, gr) = (((1.0 - pan) / 2.0).sqrt() * vol, ((1.0 + pan) / 2.0).sqrt() * vol);
            let (mut turn, mut low) = (0f32, 0f32);
            for i in 0..ring {
                let t = i as f32 / RATE as f32;
                turn += 2.0 * PI * f * 2f32.powf(-v.glide.0 / 12.0 * (-t * v.glide.1).exp()) / RATE as f32;
                let mut s: f32 = v.tone.iter().map(|(times, a, d)| a * (-t * d).exp() * (turn * times).sin()).sum();
                if t < v.attack {
                    s *= 0.5 - 0.5 * (PI * t / v.attack).cos();
                }
                if v.knock > 0.0 && t < 0.02 {
                    low += (noise(&mut seed) - low) * 0.22;
                    s += low * v.knock * 4.0 * (-t * 260.0).exp();
                }
                s *= ((ring - i) as f32 / 400.0).min(1.0);
                l[at + i] += s * gl;
                r[at + i] += s * gr;
            }
        }
        if v.breath > 0.0 {
            // Noise in a band that slides up from 1.2 to 4.5 kHz, 160 ms.
            let n = RATE * 16 / 100;
            let (mut low, mut band) = (0f32, 0f32);
            for i in 0..n {
                let t = i as f32 / n as f32;
                let f = 2.0 * (PI * (1200.0 + 3300.0 * t) / RATE as f32).sin();
                low += f * band;
                band += f * (noise(&mut seed) - low - 0.9 * band);
                let s = band * v.breath * (PI * t.powf(0.5)).sin().powi(2);
                l[i] += s;
                r[i] += s * 0.85;
            }
        }
        // Two short echoes, softer each time and crossed between the sides.
        for (ms, k) in [(43, 1.0), (71, 0.55)] {
            let d = ms * RATE / 1000;
            for i in (d..len).rev() {
                let (a, b) = (l[i - d], r[i - d]);
                l[i] += b * v.room * k;
                r[i] += a * v.room * k;
            }
        }
        let peak = l.iter().chain(&r).fold(1e-6f32, |m, v| m.max(v.abs()));
        let part = RATE / 20;
        let loud = l.chunks(part).zip(r.chunks(part)).map(|(a, b)| a.iter().chain(b).map(|v| v * v).sum::<f32>() / (part * 2) as f32).fold(1e-9f32, f32::max).sqrt();
        let gain = (LEVEL / loud).min(0.8 / peak) * i16::MAX as f32;
        let bytes = (len * 4) as u32;
        let mut out = Vec::with_capacity(44 + len * 4);
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&(36 + bytes).to_le_bytes());
        out.extend_from_slice(b"WAVEfmt ");
        out.extend_from_slice(&16u32.to_le_bytes());
        for v in [1u16, 2] {
            out.extend_from_slice(&v.to_le_bytes()); // PCM, stereo
        }
        out.extend_from_slice(&(RATE as u32).to_le_bytes());
        out.extend_from_slice(&(RATE as u32 * 4).to_le_bytes());
        for v in [4u16, 16] {
            out.extend_from_slice(&v.to_le_bytes());
        }
        out.extend_from_slice(b"data");
        out.extend_from_slice(&bytes.to_le_bytes());
        for (i, (a, b)) in l.iter().zip(&r).enumerate() {
            let end = ((len - i) as f32 / 2000.0).min(1.0);
            out.extend_from_slice(&((a * gain * end) as i16).to_le_bytes());
            out.extend_from_slice(&((b * gain * end) as i16).to_le_bytes());
        }
        out
    }

    /// The sound being played: Windows reads it from this memory until the next one starts.
    #[cfg(windows)]
    pub fn play(k: Kind) {
        use windows_sys::Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_MEMORY, SND_NODEFAULT};
        if crate::tour::hidden() {
            return;
        }
        static NOW: Mutex<Vec<u8>> = Mutex::new(Vec::new());
        let new = wav(SET.load(Ordering::Relaxed), k);
        let mut now = NOW.locked();
        // SAFETY: the sound plays from `NOW`, which changes only after the old one was stopped.
        unsafe {
            // The old sound stops before its memory goes away.
            PlaySoundW(std::ptr::null(), std::ptr::null_mut(), 0);
            *now = new;
            PlaySoundW(now.as_ptr() as _, std::ptr::null_mut(), SND_MEMORY | SND_ASYNC | SND_NODEFAULT);
        }
    }

    #[cfg(not(windows))]
    pub fn play(_k: Kind) {}
}

#[cfg(test)]
mod tests {
    use super::sound;
    use super::Kind;

    const KINDS: [Kind; 5] = [Kind::Message(1), Kind::FriendGame(1), Kind::FriendOnline(1), Kind::Sale(1), Kind::Download(1)];

    #[test]
    fn wav_of_every_set() {
        for set in 0..sound::names().len() {
            for k in KINDS {
                let w = sound::wav(set, k);
                assert_eq!((&w[..4], &w[8..16]), (&b"RIFF"[..], &b"WAVEfmt "[..]));
                // Heard, but not cut at the top.
                let top = w[44..].chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]]).unsigned_abs()).max().unwrap();
                assert!((2000..27000).contains(&top), "{set}: {top}");
            }
        }
    }

    /// VAPORUST_DUMP=<folder> cargo test sounds_to_files -- --ignored: a file per set with all kinds in turn.
    #[test]
    #[ignore]
    fn sounds_to_files() {
        let dir = std::path::PathBuf::from(std::env::var("VAPORUST_DUMP").unwrap());
        for (set, name) in sound::names().into_iter().enumerate() {
            let mut data = Vec::new();
            for k in KINDS {
                let mut one = sound::wav(set, k)[44..].to_vec();
                one.resize(44_100 * 4 * 11 / 10, 0);
                data.extend(one);
            }
            let mut out = sound::wav(set, KINDS[0])[..44].to_vec();
            out[4..8].copy_from_slice(&(36 + data.len() as u32).to_le_bytes());
            out[40..44].copy_from_slice(&(data.len() as u32).to_le_bytes());
            out.extend(data);
            std::fs::write(dir.join(format!("{}_{name}.wav", set + 1)), out).unwrap();
        }
    }
}

impl LauncherApp {
    /// Click on a notification: show Vaporust and open what is needed.
    pub(crate) fn popup_clicks(&mut self, ctx: &egui::Context, net: &crate::net::NetState) {
        for k in take_clicks() {
            crate::tray::show_main();
            match k {
                Kind::Message(id) | Kind::FriendGame(id) | Kind::FriendOnline(id) => {
                    let name = net
                        .roster
                        .read()
                        .ok()
                        .and_then(|r| r.get(&id).and_then(|f| f.persona_name.clone()))
                        .unwrap_or_else(crate::social::unknown_name);
                    self.open_chat(ctx, id, name, net);
                }
                Kind::Sale(0) => self.open_wishlist(),
                Kind::Sale(appid) | Kind::Free(appid) => self.open_store(Some(appid), false),
                Kind::Download(appid) | Kind::Game(appid) => {
                    self.close_extras(crate::View::Library);
                    self.view = crate::View::Library;
                    self.lib_page = Some(appid);
                    if !crate::custom::is_custom(appid) {
                        let _ = self.tx.send(crate::net::Cmd::Store(crate::store::StoreCmd::Page(appid)));
                    }
                }
                Kind::Info => {}
            }
        }
    }
}

/// Friend status color, as in the friend list: in game - green, online - blue, away - slate blue.
pub fn status_color(state: Option<u32>, in_game: bool) -> Option<egui::Color32> {
    Some(match (state.unwrap_or(0), in_game) {
        (_, true) => crate::theme::IN_GAME,
        (0, _) => return None,
        (2, _) => crate::theme::ERROR,
        (3 | 4, _) => egui::Color32::from_rgb(110, 140, 170),
        _ => crate::theme::ONLINE,
    })
}

/// For development: VAPORUST_TEST_POPUPS=N - show N test notifications at startup
/// (checking the stack position above the taskbar).
pub fn test_from_env() {
    let n: usize = std::env::var("VAPORUST_TEST_POPUPS").ok().and_then(|v| v.parse().ok()).unwrap_or(0);
    if n == 0 {
        return;
    }
    // VAPORUST_TEST_FRIEND=<SteamID>: a friend with a face.
    let friend = std::env::var("VAPORUST_TEST_FRIEND").ok().and_then(|v| v.parse().ok()).unwrap_or(1);
    // One per second - the way real messages arrive.
    std::thread::spawn(move || {
        for i in 0..n {
            match i % 5 {
                4 => push(Kind::Sale(0), trf!("Скидки в желаемом: {k}", "Wishlist discounts: {k}", k = 21), "DOOM + DOOM II (-60%), Hades II (-40%)"),
                0 => push(Kind::Info, "Vaporust", trf!("Пробное уведомление {}", "Test notification {}", i + 1)),
                1 => push(Kind::Sale(1145360), trf!("Скидка -{}%: {}", "-{}% off: {}", 60, "Hades"), trf!("Из вашего списка желаемого. Сейчас {}.", "From your wishlist. Now {}.", "176₴")),
                2 => push_full(Kind::FriendGame(friend), "Alex".into(), trf!("играет в {t}", "is playing {t}", t = "Portal 2"), None, Some(crate::theme::IN_GAME)),
                _ => push(Kind::Download(620), tr!("Игра скачана", "Game downloaded"), "Portal 2"),
            }
            std::thread::sleep(std::time::Duration::from_secs(1));
        }
    });
}
