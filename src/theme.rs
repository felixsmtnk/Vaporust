//! The look of the Steam desktop client, made compact: the same palette (taken from the Steam client's
//! own stylesheet), the same structure of panels and controls, smaller paddings and buttons.

use eframe::egui;
use egui::Color32;

// ---------- Palette (Steam client values) ----------

// The colors a theme changes (Settings -> Window -> Theme): backgrounds, buttons, the accent.
// Text colors stay the same in every theme (all themes are dark). After SteamInRust's themes (MIT).
use std::sync::atomic::{AtomicU32, Ordering};

const STEAM: [[u8; 3]; 10] = [
    [23, 29, 37],    // TOP: top bars, bottom bar, the head of the game list (Steam #171d25)
    [32, 36, 43],    // BG: main page background
    [35, 38, 46],    // SIDEBAR: game list on the left (Steam #23262e)
    [40, 47, 56],    // CARD: boxes on pages
    [61, 68, 80],    // BUTTON: secondary buttons and separators (Steam #3d4450)
    [82, 91, 106],   // BUTTON_HOVER
    [62, 78, 104],   // SELECTED: selected row of a list
    [26, 159, 255],  // ACCENT: Steam blue (links, selected section, progress) #1a9fff
    [71, 191, 255],  // ACCENT_HOVER
    [61, 68, 80],    // MENU: menus and pop-ups
];
/// An error, a warning, a good result, a link and the empty part of a progress bar: one color each
/// in the whole program.
pub const ERROR: Color32 = Color32::from_rgb(232, 110, 104);
pub const WARN: Color32 = Color32::from_rgb(230, 185, 85);
pub const GOOD: Color32 = Color32::from_rgb(110, 200, 110);
pub const LINK: Color32 = Color32::from_rgb(102, 192, 244);
pub const TRACK: Color32 = Color32::from_rgb(14, 20, 27);

/// Black backgrounds (OLED screens, night).
const OLED: [[u8; 3]; 7] = [[0, 0, 0], [6, 6, 8], [10, 10, 12], [20, 21, 24], [44, 46, 52], [64, 67, 74], [40, 52, 72]];
/// The classic Steam blue-grey (as the old client).
const CLASSIC: [[u8; 3]; 7] = [[27, 40, 56], [23, 26, 33], [32, 44, 61], [42, 63, 90], [58, 82, 112], [76, 107, 140], [50, 84, 125]];

static PAL: [AtomicU32; 10] = [const { AtomicU32::new(0) }; 10];
static SET: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn pack(c: [u8; 3]) -> u32 {
    (c[0] as u32) << 16 | (c[1] as u32) << 8 | c[2] as u32
}

fn pal(i: usize) -> Color32 {
    if !SET.load(Ordering::Relaxed) {
        let c = STEAM[i];
        return Color32::from_rgb(c[0], c[1], c[2]);
    }
    let v = PAL[i].load(Ordering::Relaxed);
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

/// The themes: (id, caption).
#[allow(non_snake_case)]
pub fn THEMES() -> [(&'static str, &'static str); 3] {
    [("steam", tr!("Steam", "Steam")), ("oled", tr!("Черная (OLED)", "Black (OLED)")), ("classic", tr!("Темно-синяя", "Dark blue"))]
}

/// Accent colors to choose from: (id, color).
pub const ACCENTS: [(&str, [u8; 3]); 6] =
    [("blue", [26, 159, 255]), ("green", [89, 191, 64]), ("orange", [240, 140, 40]), ("purple", [150, 110, 240]), ("pink", [230, 90, 150]), ("red", [220, 70, 70])];

/// Apply a theme and an accent (ids from THEMES / ACCENTS; unknown - Steam's).
pub fn set_palette(theme: &str, accent: &str) {
    let mut p = STEAM;
    let bg: Option<&[[u8; 3]; 7]> = match theme {
        "oled" => Some(&OLED),
        "classic" => Some(&CLASSIC),
        _ => None,
    };
    if let Some(bg) = bg {
        p[..7].copy_from_slice(bg);
        p[9] = bg[4];
    }
    if let Some((_, a)) = ACCENTS.iter().find(|(id, _)| *id == accent).filter(|(id, _)| *id != "blue") {
        p[7] = *a;
        // Lighter, the same hue.
        p[8] = a.map(|c| c + (255 - c) / 5);
    }
    for (i, c) in p.iter().enumerate() {
        PAL[i].store(pack(*c), Ordering::Relaxed);
    }
    SET.store(true, Ordering::Relaxed);
}

#[allow(non_snake_case)]
pub fn TOP() -> Color32 {
    pal(0)
}
#[allow(non_snake_case)]
pub fn BG() -> Color32 {
    pal(1)
}
#[allow(non_snake_case)]
pub fn SIDEBAR() -> Color32 {
    pal(2)
}
#[allow(non_snake_case)]
pub fn CARD() -> Color32 {
    pal(3)
}
#[allow(non_snake_case)]
pub fn BUTTON() -> Color32 {
    pal(4)
}
#[allow(non_snake_case)]
pub fn BUTTON_HOVER() -> Color32 {
    pal(5)
}
#[allow(non_snake_case)]
pub fn SELECTED() -> Color32 {
    pal(6)
}
#[allow(non_snake_case)]
pub fn ACCENT() -> Color32 {
    pal(7)
}
#[allow(non_snake_case)]
pub fn ACCENT_HOVER() -> Color32 {
    pal(8)
}
#[allow(non_snake_case)]
pub fn MENU() -> Color32 {
    pal(9)
}
/// The green "PLAY" button: Steam #59bf40 (gradient to PLAY_DARK).
pub const PLAY: Color32 = Color32::from_rgb(89, 191, 64);
pub const PLAY_DARK: Color32 = Color32::from_rgb(62, 160, 44);
/// Green "in game" text.
pub const PLAY_TEXT: Color32 = Color32::from_rgb(145, 194, 87);
/// Main text: Steam #dcdedf.
pub const TEXT: Color32 = Color32::from_rgb(220, 222, 223);
/// Secondary text: Steam #b8bcbf.
pub const TEXT2: Color32 = Color32::from_rgb(184, 188, 191);
/// Weak text: Steam #8b929a.
pub const WEAK: Color32 = Color32::from_rgb(139, 146, 154);
/// The dimmest text (labels of empty values): Steam #67707b.
pub const DIM: Color32 = Color32::from_rgb(103, 112, 123);
/// Section headers ("FRIENDS WHO PLAY", "Recent Games").
pub const SECTION: Color32 = Color32::from_rgb(156, 173, 183);
/// Light blue (an available update next to a game name, online friends): Steam #74d1ff / #6dcff6.
pub const LIGHT_BLUE: Color32 = Color32::from_rgb(116, 209, 255);
/// A friend online (Steam's blue) and in game (Steam's green).
pub const ONLINE: Color32 = Color32::from_rgb(109, 207, 246);
pub const IN_GAME: Color32 = Color32::from_rgb(144, 186, 60);
pub const OFFLINE: Color32 = Color32::from_rgb(137, 137, 137);

/// The semibold font (Segoe UI Semibold) for the top sections, titles and the "PLAY" button.
pub fn semibold(size: f32) -> egui::FontId {
    egui::FontId::new(size, egui::FontFamily::Name("semibold".into()))
}

/// The light font (Segoe UI Light) for large numbers and names, as on Steam's pages.
pub fn light(size: f32) -> egui::FontId {
    egui::FontId::new(size, egui::FontFamily::Name("light".into()))
}

pub fn apply(ctx: &egui::Context) {
    let mut v = egui::Visuals::dark();
    v.panel_fill = BG();
    v.window_fill = MENU();
    v.extreme_bg_color = TOP();
    v.faint_bg_color = CARD();
    v.code_bg_color = TOP();
    v.hyperlink_color = ACCENT();
    v.selection.bg_fill = lerp_color(BG(), ACCENT(), 0.55);
    // The text of a selected item: white (blue on a blue plate could hardly be read). No outline.
    v.selection.stroke = egui::Stroke::new(0.0_f32, Color32::WHITE);
    v.override_text_color = None;
    v.warn_fg_color = WARN;
    v.error_fg_color = ERROR;
    v.window_stroke = egui::Stroke::new(1.0_f32, Color32::from_rgb(28, 32, 38));
    v.window_rounding = egui::Rounding::same(3.0);
    v.menu_rounding = egui::Rounding::same(3.0);
    v.window_shadow = egui::epaint::Shadow { offset: egui::vec2(0.0, 6.0), blur: 16.0, spread: 0.0, color: Color32::from_black_alpha(140) };
    v.popup_shadow = egui::epaint::Shadow { offset: egui::vec2(0.0, 4.0), blur: 10.0, spread: 0.0, color: Color32::from_black_alpha(140) };
    let w = &mut v.widgets;
    w.noninteractive.bg_fill = BG();
    w.noninteractive.weak_bg_fill = BG();
    w.noninteractive.bg_stroke = egui::Stroke::new(1.0_f32, lerp_color(BG(), BUTTON(), 0.6));
    w.noninteractive.fg_stroke = egui::Stroke::new(1.0_f32, TEXT);
    // Buttons, as in Steam: a flat slate plate (#3d4450), lighter on hover, blue when pressed or open.
    w.inactive.bg_fill = BUTTON();
    w.inactive.weak_bg_fill = BUTTON();
    w.inactive.fg_stroke = egui::Stroke::new(1.0_f32, TEXT);
    w.hovered.bg_fill = BUTTON_HOVER();
    w.hovered.weak_bg_fill = BUTTON_HOVER();
    w.hovered.fg_stroke = egui::Stroke::new(1.0_f32, Color32::WHITE);
    w.active.bg_fill = ACCENT();
    w.active.weak_bg_fill = ACCENT();
    w.active.fg_stroke = egui::Stroke::new(1.0_f32, Color32::WHITE);
    w.open.bg_fill = BUTTON_HOVER();
    w.open.weak_bg_fill = BUTTON_HOVER();
    for s in [&mut w.inactive, &mut w.hovered, &mut w.active, &mut w.open] {
        s.rounding = egui::Rounding::same(2.0);
        s.bg_stroke = egui::Stroke::NONE;
        s.expansion = 0.0;
    }
    // The dark theme always: with ThemePreference::System and a light Windows theme egui switched to
    // its light style after the first frame, and our dark panels got dark text and white buttons.
    ctx.set_theme(egui::Theme::Dark);
    ctx.set_visuals(v);
    ctx.style_mut(|s| {
        use egui::{FontFamily::Proportional, FontId, TextStyle};
        s.text_styles = [
            (TextStyle::Small, FontId::new(11.0, Proportional)),
            (TextStyle::Body, FontId::new(13.0, Proportional)),
            (TextStyle::Button, FontId::new(13.0, Proportional)),
            (TextStyle::Heading, FontId::new(18.0, egui::FontFamily::Name("semibold".into()))),
            (TextStyle::Monospace, FontId::new(12.0, egui::FontFamily::Monospace)),
        ]
        .into();
        s.spacing.button_padding = egui::vec2(10.0, 3.0);
        s.spacing.interact_size.y = 22.0;
        s.spacing.item_spacing = egui::vec2(8.0, 5.0);
        s.spacing.menu_margin = egui::Margin::same(4.0);
        // Names on cards and buttons are not text to select: a label that can be selected takes the
        // mouse from the card under it. Texts to read turn it on themselves ([`readable`]).
        s.interaction.selectable_labels = false;
    });
}

/// The text of this part of the page can be selected and copied: articles, comments, guides.
pub fn readable(ui: &mut egui::Ui) {
    ui.style_mut().interaction.selectable_labels = true;
}

/// A column no wider than `max`, centered (like Steam pages on a large screen).
pub fn centered<R>(ui: &mut egui::Ui, max: f32, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let w = ui.available_width();
    if w <= max + 8.0 {
        return add(ui);
    }
    let pad = ((w - max) / 2.0).floor();
    ui.horizontal_top(|ui| {
        ui.add_space(pad);
        ui.vertical(|ui| {
            ui.set_width(max);
            add(ui)
        })
        .inner
    })
    .inner
}

/// A small icon drawn with lines (the font has no suitable symbols).
pub type Icon = fn(&egui::Painter, egui::Rect, Color32);

/// "+" icon (Add a game).
pub fn icon_plus(p: &egui::Painter, r: egui::Rect, c: Color32) {
    let s = egui::Stroke::new(1.8_f32, c);
    let (m, d) = (r.center(), r.width() * 0.36);
    p.line_segment([m - egui::vec2(d, 0.0), m + egui::vec2(d, 0.0)], s);
    p.line_segment([m - egui::vec2(0.0, d), m + egui::vec2(0.0, d)], s);
}

/// Two people icon (Friends and chat).
pub fn icon_friends(p: &egui::Painter, r: egui::Rect, c: Color32) {
    let s = egui::Stroke::new(1.5_f32, c);
    let m = r.center();
    // The front person.
    p.circle_stroke(m + egui::vec2(-2.0, -2.5), 2.6, s);
    let body: Vec<egui::Pos2> = (0..=10)
        .map(|i| {
            let a = std::f32::consts::PI * (1.0 + i as f32 / 10.0);
            m + egui::vec2(-2.0 + a.cos() * 4.6, 6.0 + a.sin() * 4.0)
        })
        .collect();
    p.add(egui::Shape::line(body, s));
    // The one behind, on the right.
    p.circle_stroke(m + egui::vec2(4.2, -3.5), 2.1, s);
    p.line_segment([m + egui::vec2(5.0, 0.6), m + egui::vec2(7.6, 3.6)], s);
}

/// A button of the bottom bar ("Add a Game", "Manage Downloads", "Friends & Chat"), as in Steam: a gray
/// icon and text the full height of the bar, no plate; under the mouse and while `lit` it turns white.
/// `side` - where on the bar it stands: at the left edge, in the middle or at the right edge (there the
/// icon goes after the text). All three share one line, whatever their text is.
pub fn bar_button(ui: &mut egui::Ui, bar: egui::Rect, side: egui::Align, text: &str, icon: Icon, lit: bool) -> egui::Response {
    const ICON: f32 = 15.0;
    const GAP: f32 = 8.0;
    const PAD: f32 = 14.0;
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_string(), egui::FontId::proportional(12.5), Color32::PLACEHOLDER);
    job.wrap = egui::text::TextWrapping::truncate_at_width((bar.width() * 0.4).max(60.0));
    let g = ui.painter().layout_job(job);
    let w = PAD * 2.0 + ICON + GAP + g.size().x;
    let (left, key) = match side {
        egui::Align::Min => (bar.left(), 0u8),
        egui::Align::Center => (bar.center().x - w / 2.0, 1),
        egui::Align::Max => (bar.right() - w, 2),
    };
    let rect = egui::Rect::from_min_size(egui::pos2(left.round(), bar.top()), egui::vec2(w, bar.height()));
    let resp = ui.interact(rect, ui.id().with(("bar_button", key)), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
    let t = ui.ctx().animate_bool_with_time(resp.id, resp.hovered(), 0.12);
    let color = lerp_color(if lit { TEXT } else { WEAK }, Color32::WHITE, t);
    let cy = rect.center().y.round();
    let (icon_x, text_x) = if key == 2 { (rect.right() - PAD - ICON, rect.left() + PAD) } else { (rect.left() + PAD, rect.left() + PAD + ICON + GAP) };
    icon(ui.painter(), egui::Rect::from_min_size(egui::pos2(icon_x, cy - ICON / 2.0), egui::vec2(ICON, ICON)), color);
    ui.painter().galley(egui::pos2(text_x, cy - g.size().y / 2.0), g, color);
    resp
}

/// The icons of the bottom bar, as in Steam: a filled square with a dark sign inside.
pub fn icon_add_box(p: &egui::Painter, r: egui::Rect, c: Color32) {
    p.rect_filled(r, 2.0, c);
    let s = egui::Stroke::new(2.0_f32, TOP());
    let m = r.center();
    p.line_segment([m - egui::vec2(3.5, 0.0), m + egui::vec2(3.5, 0.0)], s);
    p.line_segment([m - egui::vec2(0.0, 3.5), m + egui::vec2(0.0, 3.5)], s);
}

/// A square: "STOP".
pub fn icon_stop(p: &egui::Painter, r: egui::Rect, c: Color32) {
    p.rect_filled(r.shrink(0.5), 1.0, c);
}

pub fn icon_download_box(p: &egui::Painter, r: egui::Rect, c: Color32) {
    p.rect_filled(r, 2.0, c);
    let s = egui::Stroke::new(1.6_f32, TOP());
    let m = r.center();
    p.line_segment([m + egui::vec2(0.0, -4.5), m + egui::vec2(0.0, 1.0)], s);
    p.line_segment([m + egui::vec2(-2.8, -1.4), m + egui::vec2(0.0, 1.4)], s);
    p.line_segment([m + egui::vec2(2.8, -1.4), m + egui::vec2(0.0, 1.4)], s);
    p.line_segment([m + egui::vec2(-4.2, 4.2), m + egui::vec2(4.2, 4.2)], s);
}

pub fn icon_friends_box(p: &egui::Painter, r: egui::Rect, c: Color32) {
    p.rect_filled(r, 2.0, c);
    for (x, k) in [(-2.9_f32, 0.9_f32), (2.9, 0.9)] {
        let m = r.center() + egui::vec2(x, 0.0);
        p.circle_filled(m + egui::vec2(0.0, -2.2), 1.9 * k, TOP());
        p.rect_filled(egui::Rect::from_min_max(m + egui::vec2(-2.4, 0.8), m + egui::vec2(2.4, 4.4)), egui::Rounding { nw: 2.0, ne: 2.0, sw: 0.0, se: 0.0 }, TOP());
    }
}

/// Mix two colors: t = 0 - `a`, 1 - `b`.
pub fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    // Color32 keeps channels already multiplied by alpha: mixing them is mixing premultiplied
    // colors, so the result is premultiplied too (from_rgba_unmultiplied would multiply again).
    let t = t.clamp(0.0, 1.0);
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgba_premultiplied(m(a.r(), b.r()), m(a.g(), b.g()), m(a.b(), b.b()), m(a.a(), b.a()))
}

/// Magnifier icon.
pub fn icon_search(p: &egui::Painter, r: egui::Rect, c: Color32) {
    let m = r.center() + egui::vec2(-1.5, -1.5);
    p.circle_stroke(m, 4.6, egui::Stroke::new(1.5_f32, c));
    p.line_segment([m + egui::vec2(3.4, 3.4), m + egui::vec2(7.0, 7.0)], egui::Stroke::new(1.8_f32, c));
}

/// House icon (library "Home").
pub fn icon_home(p: &egui::Painter, r: egui::Rect, c: Color32) {
    let s = egui::Stroke::new(1.5_f32, c);
    let m = r.center();
    let roof = vec![m + egui::vec2(-6.5, 0.0), m + egui::vec2(0.0, -6.0), m + egui::vec2(6.5, 0.0)];
    p.add(egui::Shape::line(roof, s));
    let body = vec![m + egui::vec2(-4.5, -1.5), m + egui::vec2(-4.5, 5.5), m + egui::vec2(4.5, 5.5), m + egui::vec2(4.5, -1.5)];
    p.add(egui::Shape::line(body, s));
}

/// A search field: a dark plate with a magnifier, like the fields of the sign-in page.
pub fn search_field(ui: &mut egui::Ui, text: &mut String, hint: &str, width: f32) -> egui::Response {
    let mut out = None;
    egui::Frame::none().fill(TOP()).rounding(2.0).inner_margin(egui::Margin { left: 8.0, right: 8.0, top: 0.0, bottom: 0.0 }).show(ui, |ui| {
        ui.set_width(width - 16.0);
        ui.set_height(26.0);
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let (r, _) = ui.allocate_exact_size(egui::vec2(16.0, 16.0), egui::Sense::hover());
            icon_search(ui.painter(), r, WEAK);
            out = Some(ui.add(egui::TextEdit::singleline(text).frame(false).hint_text(hint).desired_width(ui.available_width())));
        });
    });
    out.expect("search field drawn")
}

/// An item of a side list (library "Home", settings sections): the selected one is a plate with a
/// blue marker on the left; on hover the background lights up smoothly.
pub fn side_item(ui: &mut egui::Ui, selected: bool, text: &str, icon: Option<Icon>) -> egui::Response {
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, 28.0), egui::Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let t = ui.ctx().animate_bool_with_time(resp.id, resp.hovered(), 0.12);
    // As in Steam settings: the selected item is a slate plate, the hovered one a fainter one.
    let fill = if selected { BUTTON() } else { lerp_color(Color32::TRANSPARENT, Color32::from_rgb(45, 51, 61), t) };
    ui.painter().rect_filled(rect, 2.0, fill);
    let color = if selected { Color32::WHITE } else { lerp_color(TEXT, Color32::WHITE, t) };
    let mut x = rect.left() + 12.0;
    if let Some(f) = icon {
        f(ui.painter(), egui::Rect::from_center_size(egui::pos2(x + 7.0, rect.center().y), egui::vec2(14.0, 14.0)), color);
        x += 22.0;
    }
    let font = egui::FontId::proportional(13.5);
    ui.painter().text(egui::pos2(x, rect.center().y), egui::Align2::LEFT_CENTER, text, font, color);
    resp
}

// ---------- Steam-like building blocks ----------

/// Text with extra space between the letters (Steam capital headers use letter-spacing).
pub fn spaced(text: &str, font: egui::FontId, color: Color32, spacing: f32) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    job.append(text, 0.0, egui::TextFormat { font_id: font, color, extra_letter_spacing: spacing, ..Default::default() });
    job
}

/// A section header in capitals ("FRIENDS WHO PLAY", "ACHIEVEMENTS"), with an optional count after it.
pub fn caps_title(ui: &mut egui::Ui, text: &str, count: Option<usize>) -> egui::Response {
    let mut job = spaced(&text.to_uppercase(), semibold(12.5), SECTION, 1.0);
    if let Some(n) = count {
        job.append(&format!("  ({n})"), 0.0, egui::TextFormat { font_id: egui::FontId::proportional(12.0), color: DIM, ..Default::default() });
    }
    ui.add(egui::Label::new(job).selectable(false))
}

/// The Steam on/off switch (settings).
pub fn toggle(ui: &mut egui::Ui, on: &mut bool) -> egui::Response {
    let size = egui::vec2(34.0, 18.0);
    let (rect, mut resp) = ui.allocate_exact_size(size, egui::Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    // A disabled switch is dimmed and shows no hand cursor.
    let enabled = ui.is_enabled();
    let resp = if enabled { resp.on_hover_cursor(egui::CursorIcon::PointingHand) } else { resp };
    let dim = if enabled { 1.0 } else { 0.4 };
    let t = ui.ctx().animate_bool_with_time(resp.id, *on, 0.12);
    let track = lerp_color(Color32::from_rgb(70, 77, 88), ACCENT(), t).gamma_multiply(dim);
    ui.painter().rect_filled(rect, 9.0, track);
    let x = egui::lerp(rect.left() + 9.0..=rect.right() - 9.0, t);
    let knob = if resp.hovered() && enabled { Color32::WHITE } else { Color32::from_rgb(236, 238, 240) }.gamma_multiply(dim);
    ui.painter().circle_filled(egui::pos2(x, rect.center().y), 6.5, knob);
    resp
}

/// A square icon button of the play bar (settings gear, info, favorite).
pub fn icon_button(ui: &mut egui::Ui, icon: Icon, on: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(28.0, 28.0), egui::Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let t = ui.ctx().animate_bool_with_time(resp.id, resp.hovered(), 0.1);
    ui.painter().rect_filled(rect, 2.0, lerp_color(BUTTON(), BUTTON_HOVER(), t));
    let c = if on { ACCENT() } else { lerp_color(TEXT2, Color32::WHITE, t) };
    icon(ui.painter(), rect.shrink(7.0), c);
    resp
}

/// The blue Steam button (the main action of a dialog).
pub fn accent_button(ui: &mut egui::Ui, text: &str) -> egui::Response {
    ui.add(egui::Button::new(egui::RichText::new(text).color(Color32::WHITE)).fill(ACCENT()))
}

/// The big Steam action button ("PLAY", "INSTALL", "UPDATE"): a gradient plate, an icon and capitals.
/// `fill` is the left color, `dark` the right one. Compact: 34 px high.
pub fn action_button(ui: &mut egui::Ui, text: &str, fill: Color32, dark: Color32, icon: Option<Icon>, enabled: bool) -> egui::Response {
    let galley = ui.painter().layout_job(spaced(&text.to_uppercase(), semibold(15.0), Color32::WHITE, 0.8));
    let icon_w = if icon.is_some() { 22.0 } else { 0.0 };
    let w = (galley.size().x + 40.0 + icon_w).max(128.0);
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, 34.0), if enabled { egui::Sense::click() } else { egui::Sense::hover() });
    let resp = if enabled { resp.on_hover_cursor(egui::CursorIcon::PointingHand) } else { resp };
    let t = if enabled { ui.ctx().animate_bool_with_time(resp.id, resp.hovered(), 0.1) } else { 0.0 };
    let (l, r) = if enabled { (lerp_color(fill, Color32::WHITE, t * 0.15), lerp_color(dark, fill, t * 0.6)) } else { (BUTTON(), BUTTON()) };
    gradient_rect(ui.painter(), rect, l, r);
    let x = rect.center().x - (galley.size().x + icon_w) / 2.0;
    if let Some(f) = icon {
        f(ui.painter(), egui::Rect::from_center_size(egui::pos2(x + 7.0, rect.center().y), egui::vec2(14.0, 14.0)), Color32::WHITE);
    }
    let color = if enabled { Color32::WHITE } else { WEAK };
    ui.painter().galley_with_override_text_color(egui::pos2(x + icon_w, rect.center().y - galley.size().y / 2.0), galley, color);
    resp
}

/// A horizontal gradient rectangle (left color to right color).
pub fn gradient_rect(p: &egui::Painter, rect: egui::Rect, left: Color32, right: Color32) {
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(rect.left_top(), left);
    mesh.colored_vertex(rect.right_top(), right);
    mesh.colored_vertex(rect.right_bottom(), right);
    mesh.colored_vertex(rect.left_bottom(), left);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    p.add(egui::Shape::mesh(mesh));
}

/// A vertical gradient (top color to bottom color).
pub fn vgradient_rect(p: &egui::Painter, rect: egui::Rect, top: Color32, bottom: Color32) {
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(rect.left_top(), top);
    mesh.colored_vertex(rect.right_top(), top);
    mesh.colored_vertex(rect.right_bottom(), bottom);
    mesh.colored_vertex(rect.left_bottom(), bottom);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    p.add(egui::Shape::mesh(mesh));
}

/// "Pause": two bars.
pub fn icon_pause(p: &egui::Painter, r: egui::Rect, c: Color32) {
    let (m, w, h) = (r.center(), r.width() * 0.13, r.height() * 0.42);
    for x in [-r.width() * 0.24, r.width() * 0.24] {
        p.rect_filled(egui::Rect::from_center_size(m + egui::vec2(x, 0.0), egui::vec2(w * 2.0, h * 2.0)), 0.0, c);
    }
}

/// A thumb up: likes.
pub fn icon_thumb(p: &egui::Painter, r: egui::Rect, c: Color32) {
    let at = |x: f32, y: f32| r.min + egui::vec2(x * r.width(), y * r.height());
    p.rect_filled(egui::Rect::from_min_max(at(0.04, 0.46), at(0.24, 0.96)), 0.0, c);
    p.add(egui::Shape::convex_polygon(vec![at(0.32, 0.48), at(0.52, 0.04), at(0.64, 0.06), at(0.66, 0.4), at(0.98, 0.42), at(0.86, 0.94), at(0.32, 0.92)], c, egui::Stroke::NONE));
}

/// A cross: remove, stop.
pub fn icon_cross(p: &egui::Painter, r: egui::Rect, c: Color32) {
    let s = egui::Stroke::new(1.6_f32, c);
    p.line_segment([r.left_top(), r.right_bottom()], s);
    p.line_segment([r.right_top(), r.left_bottom()], s);
}

/// "Play" triangle.
pub fn icon_play(p: &egui::Painter, r: egui::Rect, c: Color32) {
    let m = r.center();
    let s = r.height() * 0.42;
    p.add(egui::Shape::convex_polygon(vec![m + egui::vec2(-s * 0.7, -s), m + egui::vec2(s, 0.0), m + egui::vec2(-s * 0.7, s)], c, egui::Stroke::NONE));
}

/// Download arrow into a tray ("Install", "Manage downloads").
pub fn icon_download(p: &egui::Painter, r: egui::Rect, c: Color32) {
    let s = egui::Stroke::new(1.6_f32, c);
    let m = r.center();
    let h = r.height() * 0.5;
    p.line_segment([m + egui::vec2(0.0, -h), m + egui::vec2(0.0, h * 0.35)], s);
    p.add(egui::Shape::line(vec![m + egui::vec2(-h * 0.5, -h * 0.15), m + egui::vec2(0.0, h * 0.35), m + egui::vec2(h * 0.5, -h * 0.15)], s));
    p.add(egui::Shape::line(vec![m + egui::vec2(-h, h * 0.5), m + egui::vec2(-h, h), m + egui::vec2(h, h), m + egui::vec2(h, h * 0.5)], s));
}

/// Gear (game properties).
pub fn icon_gear(p: &egui::Painter, r: egui::Rect, c: Color32) {
    let m = r.center();
    let rad = r.height() * 0.32;
    for i in 0..8 {
        let a = i as f32 / 8.0 * std::f32::consts::TAU;
        let d = egui::vec2(a.cos(), a.sin());
        p.line_segment([m + d * rad, m + d * rad * 1.55], egui::Stroke::new(rad * 0.55, c));
    }
    p.circle_filled(m, rad * 1.1, c);
    p.circle_filled(m, rad * 0.45, BUTTON());
}

/// "i" in a circle (game information).
pub fn icon_info(p: &egui::Painter, r: egui::Rect, c: Color32) {
    let m = r.center();
    let rad = r.height() * 0.5;
    p.circle_filled(m, rad, c);
    p.circle_filled(m + egui::vec2(0.0, -rad * 0.45), rad * 0.16, BUTTON());
    p.line_segment([m + egui::vec2(0.0, -rad * 0.1), m + egui::vec2(0.0, rad * 0.55)], egui::Stroke::new(rad * 0.3, BUTTON()));
}

/// Heart (favorites).
pub fn icon_heart(p: &egui::Painter, r: egui::Rect, c: Color32) {
    let m = r.center();
    let s = r.height() * 0.26;
    p.circle_filled(m + egui::vec2(-s, -s * 0.3), s * 1.05, c);
    p.circle_filled(m + egui::vec2(s, -s * 0.3), s * 1.05, c);
    p.add(egui::Shape::convex_polygon(
        vec![m + egui::vec2(-s * 2.0, -s * 0.05), m + egui::vec2(s * 2.0, -s * 0.05), m + egui::vec2(0.0, s * 2.1)],
        c,
        egui::Stroke::NONE,
    ));
}

/// Four squares (library collections view).
pub fn icon_grid(p: &egui::Painter, r: egui::Rect, c: Color32) {
    let s = r.width() / 2.0 - 1.0;
    for (dx, dy) in [(0.0, 0.0), (s + 2.0, 0.0), (0.0, s + 2.0), (s + 2.0, s + 2.0)] {
        p.rect_filled(egui::Rect::from_min_size(r.min + egui::vec2(dx, dy), egui::vec2(s, s)), 1.0, c);
    }
}

/// Clock (recent games first).
pub fn icon_clock(p: &egui::Painter, r: egui::Rect, c: Color32) {
    let m = r.center();
    let rad = r.height() * 0.45;
    p.circle_stroke(m, rad, egui::Stroke::new(1.4_f32, c));
    p.line_segment([m, m + egui::vec2(0.0, -rad * 0.6)], egui::Stroke::new(1.4_f32, c));
    p.line_segment([m, m + egui::vec2(rad * 0.45, rad * 0.2)], egui::Stroke::new(1.4_f32, c));
}

/// Play in a circle (ready-to-play filter).
pub fn icon_play_circle(p: &egui::Painter, r: egui::Rect, c: Color32) {
    let m = r.center();
    let rad = r.height() * 0.45;
    p.circle_stroke(m, rad, egui::Stroke::new(1.4_f32, c));
    icon_play(p, egui::Rect::from_center_size(m + egui::vec2(0.8, 0.0), egui::vec2(rad, rad)), c);
}

/// Filter lines (advanced filters).
pub fn icon_filter(p: &egui::Painter, r: egui::Rect, c: Color32) {
    let s = egui::Stroke::new(1.4_f32, c);
    let m = r.center();
    let w = r.width() * 0.5;
    for (i, k) in [1.0, 0.65, 0.3].iter().enumerate() {
        let y = m.y - 4.0 + i as f32 * 4.0;
        p.line_segment([egui::pos2(m.x - w * k, y), egui::pos2(m.x + w * k, y)], s);
    }
}

/// Arrow left (back).
pub fn icon_back(p: &egui::Painter, r: egui::Rect, c: Color32) {
    let s = egui::Stroke::new(1.8_f32, c);
    let m = r.center();
    let h = r.height() * 0.4;
    p.line_segment([m + egui::vec2(-h, 0.0), m + egui::vec2(h, 0.0)], s);
    p.add(egui::Shape::line(vec![m + egui::vec2(-h * 0.1, -h * 0.85), m + egui::vec2(-h, 0.0), m + egui::vec2(-h * 0.1, h * 0.85)], s));
}

/// Arrow right (forward).
pub fn icon_forward(p: &egui::Painter, r: egui::Rect, c: Color32) {
    let s = egui::Stroke::new(1.8_f32, c);
    let m = r.center();
    let h = r.height() * 0.4;
    p.line_segment([m + egui::vec2(-h, 0.0), m + egui::vec2(h, 0.0)], s);
    p.add(egui::Shape::line(vec![m + egui::vec2(h * 0.1, -h * 0.85), m + egui::vec2(h, 0.0), m + egui::vec2(h * 0.1, h * 0.85)], s));
}

/// Small down arrow (drop-down menus).
pub fn icon_caret(p: &egui::Painter, r: egui::Rect, c: Color32) {
    let m = r.center();
    let s = r.height() * 0.3;
    p.add(egui::Shape::convex_polygon(vec![m + egui::vec2(-s, -s * 0.5), m + egui::vec2(s, -s * 0.5), m + egui::vec2(0.0, s * 0.6)], c, egui::Stroke::NONE));
}

/// A clickable icon without a plate (title bar arrows, list header icons).
pub fn bare_icon(ui: &mut egui::Ui, icon: Icon, size: f32, enabled: bool, on: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(size, size), if enabled { egui::Sense::click() } else { egui::Sense::hover() });
    let t = if enabled { ui.ctx().animate_bool_with_time(resp.id, resp.hovered(), 0.1) } else { 0.0 };
    let c = if !enabled {
        BUTTON()
    } else if on {
        ACCENT()
    } else {
        lerp_color(WEAK, Color32::WHITE, t)
    };
    icon(ui.painter(), rect.shrink(size * 0.18), c);
    if enabled {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        resp
    }
}

/// A thin Steam progress bar (dark track, blue fill) with an optional caption to the right.
pub fn progress(ui: &mut egui::Ui, frac: f32, width: f32, text: Option<String>) -> egui::Response {
    ui.horizontal(|ui| {
        let (bar, resp) = ui.allocate_exact_size(egui::vec2(width.max(20.0), 6.0), egui::Sense::hover());
        ui.painter().rect_filled(bar, 3.0, TRACK);
        let mut f = bar;
        f.set_width(bar.width() * frac.clamp(0.0, 1.0));
        ui.painter().rect_filled(f, 3.0, ACCENT());
        if let Some(t) = text {
            ui.label(egui::RichText::new(t).size(12.0).color(TEXT2));
        }
        resp
    })
    .inner
}

/// A Steam switch with a caption that can be turned off (`enabled` false - greyed, not clickable).
/// The caption click switches too. Returns the switch response (`changed()` after a switch).
pub fn switch(ui: &mut egui::Ui, enabled: bool, on: &mut bool, text: impl Into<egui::WidgetText>) -> egui::Response {
    let text: egui::WidgetText = text.into();
    // In a wrapped row a switch that does not fit goes to the next line whole: a nested row does not
    // wrap by itself, it stretched the page past its right edge.
    if ui.layout().main_wrap() && ui.layout().is_horizontal() && ui.cursor().left() > ui.max_rect().left() + 1.0 {
        let need = 34.0 + ui.spacing().item_spacing.x + text.clone().into_galley(ui, Some(egui::TextWrapMode::Extend), f32::INFINITY, egui::TextStyle::Body).size().x;
        if need > ui.available_size_before_wrap().x {
            ui.end_row();
        }
    }
    ui.add_enabled_ui(enabled, |ui| {
        ui.horizontal(|ui| {
            let mut r = toggle(ui, on);
            let l = ui.add(egui::Label::new(text).selectable(false).sense(egui::Sense::click())).on_hover_cursor(egui::CursorIcon::PointingHand);
            if l.clicked() {
                *on = !*on;
                r.mark_changed();
            }
            r.union(l)
        })
        .inner
    })
    .inner
}

/// A page tab as in Steam (profile, community, inventory): text, white with a blue underline when
/// selected, lighter on hover. No plate.
pub fn tab(ui: &mut egui::Ui, on: bool, text: impl Into<egui::WidgetText>) -> egui::Response {
    let galley = text.into().into_galley(ui, Some(egui::TextWrapMode::Extend), f32::INFINITY, egui::FontSelection::FontId(egui::FontId::proportional(14.0)));
    let pad = egui::vec2(8.0, 5.0);
    let (rect, resp) = ui.allocate_exact_size(galley.size() + pad * 2.0, egui::Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let t = ui.ctx().animate_bool_with_time(resp.id, resp.hovered(), 0.1);
    let color = if on { Color32::WHITE } else { lerp_color(TEXT2, Color32::WHITE, t) };
    ui.painter().galley_with_override_text_color(rect.min + pad, galley, color);
    if on {
        ui.painter().rect_filled(egui::Rect::from_min_max(egui::pos2(rect.left() + pad.x, rect.bottom() - 2.0), egui::pos2(rect.right() - pad.x, rect.bottom())), 1.0, ACCENT());
    }
    resp
}

/// [`tab`] bound to a value, like `selectable_value`.
pub fn tab_value<V: PartialEq>(ui: &mut egui::Ui, current: &mut V, value: V, text: impl Into<egui::WidgetText>) -> egui::Response {
    let mut r = tab(ui, *current == value, text);
    if r.clicked() && *current != value {
        *current = value;
        r.mark_changed();
    }
    r
}

// ---------- Page building blocks (store, community, library subpages) ----------

/// The top of every page ("YOUR SHOPPING CART": light, large, capitals): an optional "< Back" link, the title, and the page's own controls on the
/// right (added right to left). A long title is cut, the controls always stay visible.
/// Returns true when "back" was clicked.
pub fn page_head(ui: &mut egui::Ui, back: Option<&str>, title: &str, right: impl FnOnce(&mut egui::Ui)) -> bool {
    ui.add_space(6.0);
    let mut clicked = false;
    ui.horizontal(|ui| {
        ui.set_min_height(32.0);
        if let Some(t) = back {
            clicked = text_link(ui, t).clicked();
            ui.add_space(4.0);
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            right(ui);
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                let job = spaced(&title.to_uppercase(), egui::FontId::proportional(24.0), Color32::WHITE, 1.2);
                ui.add(egui::Label::new(job).selectable(false).truncate());
            });
        });
    });
    ui.add_space(6.0);
    clicked
}

/// A game picture: until it loads and when the game has none (new games keep theirs at other
/// addresses) - a plate with the name instead of egui's red warning sign.
pub fn game_pic(ui: &egui::Ui, rect: egui::Rect, url: &str, name: &str) {
    let img = egui::Image::new(url).rounding(2.0);
    match img.load_for_size(ui.ctx(), rect.size()) {
        Ok(egui::load::TexturePoll::Ready { .. }) => img.paint_at(ui, rect),
        state => {
            ui.painter().rect_filled(rect, 2.0, CARD());
            if state.is_err() {
                let p = ui.painter_at(rect);
                let mut job = egui::text::LayoutJob::simple(name.to_string(), egui::FontId::proportional(12.0), TEXT2, rect.width() - 12.0);
                job.wrap.max_rows = 3;
                job.halign = egui::Align::Center;
                let g = p.layout_job(job);
                p.galley(egui::pos2(rect.center().x, rect.center().y - g.size().y / 2.0), g, TEXT2);
            }
        }
    }
}

/// In a wrapped row: go to the next line if a widget of this width does not fit (a drop-down list
/// does not wrap by itself and makes the page wider than the window).
pub fn wrap_for(ui: &mut egui::Ui, width: f32) {
    if ui.available_size_before_wrap().x < width {
        ui.end_row();
    }
}

/// A small tag plate (not clickable).
pub fn plate(ui: &mut egui::Ui, text: &str) {
    let g = ui.painter().layout_no_wrap(text.to_string(), egui::FontId::proportional(11.5), TEXT2);
    let (r, _) = ui.allocate_exact_size(g.size() + egui::vec2(14.0, 6.0), egui::Sense::hover());
    ui.painter().rect_filled(r, 2.0, CARD());
    ui.painter().galley(r.center() - g.size() / 2.0, g, TEXT2);
}

/// Draw a picture that may be missing: egui paints a red sign over the page when a download fails,
/// here the backing simply stays.
pub trait QuietImage {
    fn paint_quiet(&self, ui: &egui::Ui, rect: egui::Rect);
    /// The whole picture in its own proportions, in the middle of the place.
    fn paint_whole(&self, ui: &egui::Ui, rect: egui::Rect);
}

impl QuietImage for egui::Image<'_> {
    fn paint_quiet(&self, ui: &egui::Ui, rect: egui::Rect) {
        if self.load_for_size(ui.ctx(), rect.size()).is_ok() {
            self.paint_at(ui, rect);
        }
    }

    fn paint_whole(&self, ui: &egui::Ui, rect: egui::Rect) {
        let img = self.clone().max_size(rect.size()).maintain_aspect_ratio(true);
        if let Some(size) = img.load_and_calc_size(ui, rect.size()) {
            img.paint_at(ui, egui::Rect::from_center_size(rect.center(), size));
        }
    }
}

/// The same as a widget of its own: a clickable game picture.
pub fn game_tile(ui: &mut egui::Ui, size: egui::Vec2, url: &str, name: &str) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::click());
    if ui.is_rect_visible(rect) {
        game_pic(ui, rect, url, name);
    }
    resp
}

/// A dark block of a page (the Steam "panel"): slightly lighter than the page, square corners.
pub fn block<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    egui::Frame::none()
        .fill(Color32::from_rgba_unmultiplied(0, 0, 0, 60))
        .rounding(3.0)
        .inner_margin(egui::Margin::same(12.0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner
}

/// Page numbers, as in Steam: "< 1 2 3 4 5 6 ... 11 >". `current` counts from 0; returns the chosen page.
pub fn pager(ui: &mut egui::Ui, side: egui::Align, current: u32, pages: u32) -> Option<u32> {
    if pages <= 1 {
        return None;
    }
    // The first page, the last one and five around the current (the first six near the beginning).
    let (from, to) = if current < 5 { (0, 6.min(pages)) } else { (current - 2, (current + 3).min(pages)) };
    let mut list: Vec<(String, Option<u32>)> = vec![("<".into(), current.checked_sub(1))];
    if from > 0 {
        list.push(("1".into(), Some(0)));
        list.push(("...".into(), None));
    }
    list.extend((from..to).map(|n| ((n + 1).to_string(), Some(n))));
    if to < pages {
        if to + 1 < pages {
            list.push(("...".into(), None));
        }
        list.push((pages.to_string(), Some(pages - 1)));
    }
    list.push((">".into(), Some(current + 1).filter(|n| *n < pages)));
    let font = egui::FontId::proportional(14.5);
    let cells: Vec<_> = list.into_iter().map(|(t, n)| (ui.painter().layout_no_wrap(t, font.clone(), Color32::PLACEHOLDER), n)).collect();
    // The arrows stand in boxes of their own, as in Steam.
    let end = cells.len() - 1;
    let width = |i: usize, g: &std::sync::Arc<egui::Galley>| if i == 0 || i == end { 42.0 } else { g.size().x + 7.0 };
    let side_gap = |i: usize| if i == 0 || i + 1 == end { 12.0 } else { 0.0 };
    let total: f32 = cells.iter().enumerate().map(|(i, c)| width(i, &c.0) + side_gap(i)).sum();
    let (row, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 24.0), egui::Sense::hover());
    let mut x = match side {
        egui::Align::Min => row.left(),
        egui::Align::Center => row.center().x - total / 2.0,
        egui::Align::Max => row.right() - total,
    }
    .max(row.left());
    let mut out = None;
    for (i, (g, n)) in cells.into_iter().enumerate() {
        let r = egui::Rect::from_min_size(egui::pos2(x, row.top()), egui::vec2(width(i, &g), row.height()));
        x = r.right() + side_gap(i);
        let here = n == Some(current);
        // The page being read is dim, the others lead somewhere.
        let mut c = if here || n.is_none() { WEAK } else { Color32::WHITE };
        let arrow = i == 0 || i == end;
        let mut fill = Color32::from_white_alpha(if n.is_some() { 32 } else { 10 });
        if let Some(n) = n.filter(|_| !here) {
            let resp = ui.interact(r, ui.id().with(("pager", row.top() as i32, i)), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            if resp.hovered() {
                fill = Color32::from_white_alpha(60);
                c = Color32::WHITE;
                if !arrow {
                    let y = r.center().y + g.size().y / 2.0;
                    ui.painter().line_segment([egui::pos2(r.left() + 3.5, y), egui::pos2(r.right() - 3.5, y)], egui::Stroke::new(1.0_f32, c));
                }
            }
            if resp.clicked() {
                out = Some(n);
            }
        }
        if arrow {
            ui.painter().rect_filled(egui::Rect::from_center_size(r.center(), egui::vec2(42.0, 16.0)), 3.0, fill);
        }
        ui.painter().galley_with_override_text_color(r.center() - g.size() / 2.0, g, c);
    }
    out
}

/// A plain text link (Steam's "Remove", "View all"): grey, white and underlined on hover.
pub fn text_link(ui: &mut egui::Ui, text: &str) -> egui::Response {
    let galley = ui.painter().layout_no_wrap(text.to_string(), egui::FontId::proportional(12.5), WEAK);
    let (rect, resp) = ui.allocate_exact_size(galley.size(), egui::Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let c = if resp.hovered() { Color32::WHITE } else { WEAK };
    if resp.hovered() {
        ui.painter().line_segment([rect.left_bottom(), rect.right_bottom()], egui::Stroke::new(1.0_f32, c));
    }
    ui.painter().galley_with_override_text_color(rect.min, galley, c);
    resp
}

/// The green Steam purchase button ("Continue to payment", "Add to Cart").
pub fn buy_button(ui: &mut egui::Ui, text: &str) -> egui::Response {
    action_button(ui, text, Color32::from_rgb(117, 183, 44), Color32::from_rgb(88, 141, 33), None, true)
}

/// Esc was pressed this frame: dialogs close on it, as "Cancel".
pub fn esc(ctx: &egui::Context) -> bool {
    !crate::trailer::on_top() && ctx.input(|i| i.key_pressed(egui::Key::Escape))
}

// ---------- Menus (as in the Steam client) ----------

/// Steam menus light up the item under the mouse: a pale plate and dark text.
pub const MENU_HOVER: Color32 = Color32::from_rgb(220, 222, 223);
pub const MENU_HOVER_TEXT: Color32 = Color32::from_rgb(45, 51, 61);

/// The look of a menu: 26 px rows without gaps, the item under the mouse is a pale plate with dark
/// text. Called first thing in every menu, so plain `ui.button` items look the same everywhere.
pub fn menu_style(ui: &mut egui::Ui) {
    // A menu is as wide as its longest item, as in Steam.
    ui.set_min_width(110.0);
    let s = ui.style_mut();
    s.spacing.button_padding = egui::vec2(14.0, 4.5);
    s.spacing.item_spacing = egui::vec2(6.0, 0.0);
    s.spacing.interact_size.y = 26.0;
    s.wrap_mode = Some(egui::TextWrapMode::Extend);
    let w = &mut s.visuals.widgets;
    w.inactive.weak_bg_fill = Color32::TRANSPARENT;
    w.noninteractive.bg_stroke = egui::Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 22));
    for h in [&mut w.hovered, &mut w.active, &mut w.open] {
        h.weak_bg_fill = MENU_HOVER;
        h.bg_fill = MENU_HOVER;
        h.fg_stroke = egui::Stroke::new(1.0_f32, MENU_HOVER_TEXT);
        h.rounding = egui::Rounding::ZERO;
    }
}

/// The name of what the menu is about (a game, a friend) above its items.
pub fn menu_header(ui: &mut egui::Ui, text: &str) {
    const PAD: f32 = 14.0;
    let mut job = egui::text::LayoutJob::simple_singleline(crate::richtext::fix(ui, text), semibold(13.0), Color32::WHITE);
    job.wrap = egui::text::TextWrapping::truncate_at_width(260.0);
    let g = ui.painter().layout_job(job);
    let (r, _) = ui.allocate_exact_size(egui::vec2(menu_width(ui, g.size().x + PAD * 2.0), 24.0), egui::Sense::hover());
    ui.painter().galley(egui::pos2(r.left() + PAD, r.center().y - g.size().y / 2.0), g, Color32::WHITE);
    menu_sep(ui);
}

/// How wide a full-width part of a menu is. On the first (measuring) pass egui offers a menu 400
/// points: taking them all would make every menu that wide, so then it is just what the part needs.
pub(crate) fn menu_width(ui: &egui::Ui, need: f32) -> f32 {
    if ui.is_sizing_pass() {
        need
    } else {
        ui.available_width().max(need)
    }
}

/// The line between groups of menu items.
pub fn menu_sep(ui: &mut egui::Ui) {
    let (r, _) = ui.allocate_exact_size(egui::vec2(menu_width(ui, 10.0), 9.0), egui::Sense::hover());
    ui.painter().hline(r.x_range(), r.center().y, egui::Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 28)));
}

/// A menu item; true when clicked (the menu closes itself).
pub fn menu_item(ui: &mut egui::Ui, text: impl Into<egui::WidgetText>) -> bool {
    menu_item_on(ui, true, text)
}

/// [`menu_item`] that can be off.
pub fn menu_item_on(ui: &mut egui::Ui, enabled: bool, text: impl Into<egui::WidgetText>) -> bool {
    let hit = ui.add_enabled(enabled, egui::Button::new(text)).clicked();
    if hit {
        ui.close_menu();
    }
    hit
}

/// The green "PLAY" (or another main action) that opens a game menu, as in Steam. True when clicked.
pub fn menu_play(ui: &mut egui::Ui, enabled: bool, text: &str, icon: Icon, blue: bool) -> bool {
    let g = ui.painter().layout_job(spaced(&text.to_uppercase(), semibold(12.0), Color32::PLACEHOLDER, 0.8));
    let (r, resp) = ui.allocate_exact_size(egui::vec2(menu_width(ui, g.size().x + 60.0), 28.0), egui::Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let (a, b) = match (enabled, blue) {
        (false, _) => (BUTTON(), BUTTON()),
        (true, false) => (PLAY, PLAY_DARK),
        (true, true) => (Color32::from_rgb(71, 191, 255), Color32::from_rgb(26, 68, 194)),
    };
    let up = if resp.hovered() && enabled { 0.18 } else { 0.0 };
    gradient_rect(ui.painter(), r, lerp_color(a, Color32::WHITE, up), lerp_color(b, Color32::WHITE, up));
    let c = if enabled { Color32::WHITE } else { WEAK };
    icon(ui.painter(), egui::Rect::from_center_size(egui::pos2(r.left() + 20.0, r.center().y), egui::vec2(10.0, 10.0)), c);
    ui.painter().galley_with_override_text_color(egui::pos2(r.left() + 34.0, r.center().y - g.size().y / 2.0), g, c);
    ui.add_space(3.0);
    let hit = enabled && resp.clicked();
    if hit {
        ui.close_menu();
    }
    hit
}

/// A menu item with a check mark on the left when `on` (the status, view modes). True when clicked.
pub fn menu_check(ui: &mut egui::Ui, on: bool, text: &str) -> bool {
    let g = ui.painter().layout_no_wrap(text.to_string(), egui::FontId::proportional(13.0), TEXT);
    let w = menu_width(ui, g.size().x + 44.0);
    let (r, resp) = ui.allocate_exact_size(egui::vec2(w, 26.0), egui::Sense::click());
    let hover = resp.hovered();
    let c = if hover { MENU_HOVER_TEXT } else { TEXT };
    if hover {
        ui.painter().rect_filled(r, 0.0, MENU_HOVER);
    }
    if on {
        icon_check(ui.painter(), egui::Rect::from_center_size(egui::pos2(r.left() + 16.0, r.center().y), egui::vec2(12.0, 12.0)), c);
    }
    ui.painter().galley_with_override_text_color(egui::pos2(r.left() + 30.0, r.center().y - g.size().y / 2.0), g, c);
    let hit = resp.clicked();
    if hit {
        ui.close_menu();
    }
    hit
}

// ---------- Choices, settings rows, empty pages ----------

/// One of several options side by side (Steam settings: "Small / Medium / Large"). True on change.
pub fn segment<V: PartialEq + Clone>(ui: &mut egui::Ui, cur: &mut V, options: &[(V, &str)]) -> bool {
    let font = egui::FontId::proportional(12.5);
    let galleys: Vec<_> = options.iter().map(|(_, t)| ui.painter().layout_no_wrap(t.to_string(), font.clone(), TEXT)).collect();
    let pad = 12.0;
    let w: f32 = galleys.iter().map(|g| g.size().x + pad * 2.0).sum();
    let (rect, _) = ui.allocate_exact_size(egui::vec2(w, 26.0), egui::Sense::hover());
    ui.painter().rect_filled(rect, 3.0, TOP());
    let mut x = rect.left();
    let mut changed = false;
    let enabled = ui.is_enabled();
    for (i, g) in galleys.into_iter().enumerate() {
        let r = egui::Rect::from_min_size(egui::pos2(x, rect.top()), egui::vec2(g.size().x + pad * 2.0, rect.height()));
        x = r.right();
        let resp = ui.interact(r, ui.id().with(("segment", rect.min.x as i32, rect.min.y as i32, i)), egui::Sense::click());
        let on = *cur == options[i].0;
        if on {
            ui.painter().rect_filled(r.shrink(2.0), 2.0, if enabled { BUTTON_HOVER() } else { BUTTON() });
        }
        let c = if !enabled { DIM } else if on || resp.hovered() { Color32::WHITE } else { TEXT2 };
        ui.painter().galley_with_override_text_color(r.center() - g.size() / 2.0, g, c);
        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() && !on && enabled {
            *cur = options[i].0.clone();
            changed = true;
        }
    }
    changed
}

/// An empty page or list: a dim icon, what it is and what to do, in the middle of the free space.
pub fn empty(ui: &mut egui::Ui, icon: Icon, title: &str, text: &str) {
    let h = ui.available_height();
    ui.add_space(if h.is_finite() && h > 260.0 && h < 4000.0 { h.min(700.0) * 0.22 } else { 34.0 });
    ui.vertical_centered(|ui| {
        let (r, _) = ui.allocate_exact_size(egui::vec2(54.0, 54.0), egui::Sense::hover());
        ui.painter().circle_filled(r.center(), 27.0, CARD());
        icon(ui.painter(), egui::Rect::from_center_size(r.center(), egui::vec2(22.0, 22.0)), WEAK);
        ui.add_space(8.0);
        ui.label(egui::RichText::new(title).font(semibold(16.0)).color(TEXT));
        if !text.is_empty() {
            ui.scope(|ui| {
                ui.set_max_width(440.0);
                ui.add(egui::Label::new(egui::RichText::new(text).size(13.0).color(WEAK)).wrap());
            });
        }
        ui.add_space(8.0);
    });
}

/// Something did not load: why, and "Try again" (true - pressed).
pub fn failed(ui: &mut egui::Ui, why: &str) -> bool {
    empty(ui, icon_info, tr!("Не удалось загрузить", "Could not load"), why);
    ui.vertical_centered(|ui| text_link(ui, tr!("Повторить", "Try again")).clicked()).inner
}

/// The dark navy of the store and community pages (Steam #1b2838) and its lighter top.
pub fn store_navy() -> (Color32, Color32) {
    (lerp_color(BG(), Color32::from_rgb(36, 58, 82), 0.75), lerp_color(BG(), Color32::from_rgb(27, 40, 56), 0.75))
}

/// A price plate as in the Steam store: the discount on lime green, the old price crossed out above
/// the new one, on black. `old` and `off` are empty without a discount.
pub fn price_plate(p: &egui::Painter, right_bottom: egui::Pos2, off: i32, old: &str, now: &str) -> egui::Rect {
    let now_g = p.layout_no_wrap(now.to_string(), semibold(12.5), if off > 0 { LIME } else { TEXT });
    let h = if off > 0 { 30.0 } else { 24.0 };
    let old_g = (off > 0 && !old.is_empty()).then(|| p.layout_no_wrap(old.to_string(), egui::FontId::proportional(10.5), WEAK));
    let off_g = (off > 0).then(|| p.layout_no_wrap(format!("-{off}%"), semibold(15.0), LIME));
    let off_w = off_g.as_ref().map_or(0.0, |g| g.size().x + 12.0);
    let price_w = now_g.size().x.max(old_g.as_ref().map_or(0.0, |g| g.size().x)) + 14.0;
    let r = egui::Rect::from_min_size(right_bottom - egui::vec2(off_w + price_w, h), egui::vec2(off_w + price_w, h));
    p.rect_filled(r, 1.0, Color32::from_rgba_unmultiplied(10, 14, 20, 235));
    if let Some(g) = off_g {
        let o = egui::Rect::from_min_size(r.min, egui::vec2(off_w, h));
        p.rect_filled(o, 1.0, LIME_PLATE);
        p.galley(o.center() - g.size() / 2.0, g, LIME);
    }
    let right = r.right() - 7.0;
    match old_g {
        Some(o) => {
            let y = r.top() + 2.0;
            let x = right - o.size().x;
            p.line_segment([egui::pos2(x, y + o.size().y / 2.0), egui::pos2(right, y + o.size().y / 2.0)], egui::Stroke::new(1.0_f32, WEAK));
            p.galley(egui::pos2(x, y), o, WEAK);
            p.galley(egui::pos2(right - now_g.size().x, r.bottom() - now_g.size().y - 1.0), now_g, LIME);
        }
        None => {
            let y = r.center().y - now_g.size().y / 2.0;
            p.galley(egui::pos2(right - now_g.size().x, y), now_g, TEXT);
        }
    }
    r
}

/// The discount green of the Steam store: text #beee11 on #4c6b22.
pub const LIME: Color32 = Color32::from_rgb(190, 238, 17);
pub const LIME_PLATE: Color32 = Color32::from_rgb(76, 107, 34);

// ---------- More line icons (settings sections, menus, empty pages) ----------

/// Check mark.
pub fn icon_trash(p: &egui::Painter, r: egui::Rect, c: Color32) {
    let s = egui::Stroke::new(1.5_f32, c);
    let at = |x: f32, y: f32| r.min + egui::vec2(r.width() * x, r.height() * y);
    p.line_segment([at(0.08, 0.2), at(0.92, 0.2)], s);
    p.add(egui::Shape::line(vec![at(0.35, 0.2), at(0.35, 0.05), at(0.65, 0.05), at(0.65, 0.2)], s));
    p.add(egui::Shape::line(vec![at(0.18, 0.2), at(0.25, 0.97), at(0.75, 0.97), at(0.82, 0.2)], s));
    for x in [0.41, 0.59] {
        p.line_segment([at(x, 0.38), at(x, 0.8)], egui::Stroke::new(1.2_f32, c));
    }
}

/// An arrow out of a tray: share.
pub fn icon_share(p: &egui::Painter, r: egui::Rect, c: Color32) {
    let s = egui::Stroke::new(1.5_f32, c);
    let at = |x: f32, y: f32| r.min + egui::vec2(r.width() * x, r.height() * y);
    p.line_segment([at(0.5, 0.05), at(0.5, 0.62)], s);
    p.add(egui::Shape::line(vec![at(0.27, 0.27), at(0.5, 0.05), at(0.73, 0.27)], s));
    p.add(egui::Shape::line(vec![at(0.3, 0.42), at(0.12, 0.42), at(0.12, 0.95), at(0.88, 0.95), at(0.88, 0.42), at(0.7, 0.42)], s));
}

pub fn icon_folder(p: &egui::Painter, r: egui::Rect, c: Color32) {
    let at = |x: f32, y: f32| r.min + egui::vec2(r.width() * x, r.height() * y);
    p.add(egui::Shape::closed_line(vec![at(0.03, 0.15), at(0.38, 0.15), at(0.48, 0.29), at(0.97, 0.29), at(0.97, 0.87), at(0.03, 0.87)], egui::Stroke::new(1.5_f32, c)));
}

pub fn icon_check(p: &egui::Painter, r: egui::Rect, c: Color32) {
    let (m, k) = (r.center(), r.height() / 2.0);
    p.add(egui::Shape::line(vec![m + egui::vec2(-k * 0.8, 0.0), m + egui::vec2(-k * 0.2, k * 0.6), m + egui::vec2(k * 0.85, -k * 0.6)], egui::Stroke::new(1.8_f32, c)));
}

/// A spanner and a screwdriver crossed (small updates of a game).
pub fn icon_tools(p: &egui::Painter, r: egui::Rect, c: Color32) {
    let at = |x: f32, y: f32| r.min + egui::vec2(r.width() * x, r.height() * y);
    let w = r.width();
    // The spanner: a handle with an open ring.
    p.line_segment([at(0.16, 0.86), at(0.66, 0.34)], egui::Stroke::new(w * 0.15, c));
    p.add(egui::Shape::line(
        (0..=10).map(|i| { let a = -0.2 + i as f32 * 0.46; at(0.76, 0.24) + egui::vec2(a.cos(), a.sin()) * w * 0.17 }).collect(),
        egui::Stroke::new(w * 0.12, c),
    ));
    // The screwdriver: a thin blade and a thick grip.
    p.line_segment([at(0.12, 0.12), at(0.52, 0.52)], egui::Stroke::new(w * 0.08, c));
    p.line_segment([at(0.58, 0.58), at(0.86, 0.86)], egui::Stroke::new(w * 0.2, c));
}

/// One person (account).
pub fn icon_person(p: &egui::Painter, r: egui::Rect, c: Color32) {
    let (m, k) = (r.center(), r.height() / 2.0);
    let s = egui::Stroke::new(1.5_f32, c);
    p.circle_stroke(m + egui::vec2(0.0, -k * 0.45), k * 0.42, s);
    let body: Vec<egui::Pos2> = (0..=12).map(|i| {
        let a = std::f32::consts::PI * (1.0 + i as f32 / 12.0);
        m + egui::vec2(a.cos() * k * 0.85, k * 0.9 + a.sin() * k * 0.72)
    }).collect();
    p.add(egui::Shape::line(body, s));
}

/// Shield (security).
pub fn icon_shield(p: &egui::Painter, r: egui::Rect, c: Color32) {
    let (m, k) = (r.center(), r.height() / 2.0);
    let v = |x: f32, y: f32| m + egui::vec2(x * k, y * k);
    p.add(egui::Shape::closed_line(vec![v(0.0, -1.0), v(0.8, -0.65), v(0.75, 0.2), v(0.0, 1.0), v(-0.75, 0.2), v(-0.8, -0.65)], egui::Stroke::new(1.5_f32, c)));
    p.add(egui::Shape::line(vec![v(-0.35, 0.0), v(-0.05, 0.3), v(0.4, -0.3)], egui::Stroke::new(1.4_f32, c)));
}

/// Speech bubble (friends and chat, comments).
pub fn icon_chat(p: &egui::Painter, r: egui::Rect, c: Color32) {
    let (m, k) = (r.center(), r.height() / 2.0);
    let s = egui::Stroke::new(1.5_f32, c);
    let b = egui::Rect::from_min_max(m + egui::vec2(-k, -k * 0.85), m + egui::vec2(k, k * 0.45));
    p.rect_stroke(b, 2.5, s);
    p.add(egui::Shape::line(vec![m + egui::vec2(-k * 0.5, k * 0.45), m + egui::vec2(-k * 0.5, k), m + egui::vec2(k * 0.05, k * 0.45)], s));
}

/// Bell (notifications).
pub fn icon_bell(p: &egui::Painter, r: egui::Rect, c: Color32) {
    let (m, k) = (r.center(), r.height() / 2.0);
    let s = egui::Stroke::new(1.5_f32, c);
    let v = |x: f32, y: f32| m + egui::vec2(x * k, y * k);
    p.add(egui::Shape::closed_line(vec![v(-0.85, 0.5), v(-0.6, 0.15), v(-0.55, -0.45), v(-0.25, -0.85), v(0.25, -0.85), v(0.55, -0.45), v(0.6, 0.15), v(0.85, 0.5)], s));
    p.line_segment([v(-0.22, 0.85), v(0.22, 0.85)], egui::Stroke::new(1.8_f32, c));
}

/// Monitor (interface).
pub fn icon_monitor(p: &egui::Painter, r: egui::Rect, c: Color32) {
    let (m, k) = (r.center(), r.height() / 2.0);
    let s = egui::Stroke::new(1.5_f32, c);
    p.rect_stroke(egui::Rect::from_min_max(m + egui::vec2(-k, -k * 0.8), m + egui::vec2(k, k * 0.4)), 1.5, s);
    p.line_segment([m + egui::vec2(-k * 0.45, k * 0.85), m + egui::vec2(k * 0.45, k * 0.85)], s);
    p.line_segment([m + egui::vec2(0.0, k * 0.4), m + egui::vec2(0.0, k * 0.85)], s);
}

/// Price tag (store).
pub fn icon_tag(p: &egui::Painter, r: egui::Rect, c: Color32) {
    let (m, k) = (r.center(), r.height() / 2.0);
    let v = |x: f32, y: f32| m + egui::vec2(x * k, y * k);
    p.add(egui::Shape::closed_line(vec![v(-0.9, -0.9), v(0.1, -0.9), v(0.95, 0.0), v(0.05, 0.9), v(-0.9, 0.0)], egui::Stroke::new(1.5_f32, c)));
    p.circle_filled(v(-0.45, -0.45), k * 0.17, c);
}

/// Cart.
pub fn icon_cart(p: &egui::Painter, r: egui::Rect, c: Color32) {
    let (m, k) = (r.center(), r.height() / 2.0);
    let v = |x: f32, y: f32| m + egui::vec2(x * k, y * k);
    let s = egui::Stroke::new(1.5_f32, c);
    p.add(egui::Shape::line(vec![v(-1.0, -0.8), v(-0.65, -0.8), v(-0.35, 0.35), v(0.7, 0.35), v(0.95, -0.45), v(-0.55, -0.45)], s));
    p.circle_filled(v(-0.2, 0.75), k * 0.17, c);
    p.circle_filled(v(0.55, 0.75), k * 0.17, c);
}

/// Disk (storage).
pub fn icon_disk(p: &egui::Painter, r: egui::Rect, c: Color32) {
    let (m, k) = (r.center(), r.height() / 2.0);
    let s = egui::Stroke::new(1.5_f32, c);
    p.rect_stroke(egui::Rect::from_min_max(m + egui::vec2(-k, -k * 0.65), m + egui::vec2(k, k * 0.65)), 2.0, s);
    p.line_segment([m + egui::vec2(-k, k * 0.1), m + egui::vec2(k, k * 0.1)], s);
    p.circle_filled(m + egui::vec2(k * 0.6, k * 0.38), k * 0.13, c);
}

/// Speedometer (performance).
pub fn icon_speed(p: &egui::Painter, r: egui::Rect, c: Color32) {
    let (m, k) = (r.center() + egui::vec2(0.0, r.height() * 0.15), r.height() / 2.0);
    let s = egui::Stroke::new(1.5_f32, c);
    let arc: Vec<egui::Pos2> = (0..=14).map(|i| {
        let a = std::f32::consts::PI * (0.9 + 1.2 * i as f32 / 14.0);
        m + egui::vec2(a.cos(), a.sin()) * k
    }).collect();
    p.add(egui::Shape::line(arc, s));
    p.line_segment([m, m + egui::vec2(k * 0.45, -k * 0.5)], s);
    p.circle_filled(m, k * 0.16, c);
}

/// Globe (network).
pub fn icon_globe(p: &egui::Painter, r: egui::Rect, c: Color32) {
    let (m, k) = (r.center(), r.height() / 2.0);
    let s = egui::Stroke::new(1.3_f32, c);
    p.circle_stroke(m, k * 0.95, s);
    p.line_segment([m - egui::vec2(k * 0.95, 0.0), m + egui::vec2(k * 0.95, 0.0)], s);
    let oval: Vec<egui::Pos2> = (0..20).map(|i| {
        let a = i as f32 / 20.0 * std::f32::consts::TAU;
        m + egui::vec2(a.cos() * k * 0.42, a.sin() * k * 0.95)
    }).collect();
    p.add(egui::Shape::closed_line(oval, s));
}

/// Puzzle-like block with a knob (plugins).
pub fn icon_plugin(p: &egui::Painter, r: egui::Rect, c: Color32) {
    let (m, k) = (r.center(), r.height() / 2.0);
    let s = egui::Stroke::new(1.5_f32, c);
    p.rect_stroke(egui::Rect::from_min_max(m + egui::vec2(-k * 0.95, -k * 0.45), m + egui::vec2(k * 0.55, k * 0.95)), 1.5, s);
    p.circle_stroke(m + egui::vec2(-k * 0.2, -k * 0.7), k * 0.25, s);
    p.circle_stroke(m + egui::vec2(k * 0.78, k * 0.25), k * 0.25, s);
}

/// Flask (experimental features).
pub fn icon_flask(p: &egui::Painter, r: egui::Rect, c: Color32) {
    let (m, k) = (r.center(), r.height() / 2.0);
    let v = |x: f32, y: f32| m + egui::vec2(x * k, y * k);
    let s = egui::Stroke::new(1.5_f32, c);
    p.add(egui::Shape::closed_line(vec![v(-0.25, -0.9), v(-0.25, -0.2), v(-0.85, 0.9), v(0.85, 0.9), v(0.25, -0.2), v(0.25, -0.9)], s));
    p.line_segment([v(-0.45, -0.9), v(0.45, -0.9)], s);
    p.line_segment([v(-0.55, 0.35), v(0.55, 0.35)], s);
}

/// Picture (screenshots, artwork).
pub fn icon_picture(p: &egui::Painter, r: egui::Rect, c: Color32) {
    let (m, k) = (r.center(), r.height() / 2.0);
    let v = |x: f32, y: f32| m + egui::vec2(x * k, y * k);
    let s = egui::Stroke::new(1.5_f32, c);
    p.rect_stroke(egui::Rect::from_min_max(v(-1.0, -0.8), v(1.0, 0.8)), 1.5, s);
    p.circle_filled(v(0.45, -0.3), k * 0.17, c);
    p.add(egui::Shape::line(vec![v(-0.9, 0.6), v(-0.3, -0.15), v(0.15, 0.35), v(0.45, 0.1), v(0.9, 0.6)], s));
}

/// Cup (achievements).
pub fn icon_cup(p: &egui::Painter, r: egui::Rect, c: Color32) {
    let (m, k) = (r.center(), r.height() / 2.0);
    let v = |x: f32, y: f32| m + egui::vec2(x * k, y * k);
    let s = egui::Stroke::new(1.5_f32, c);
    p.add(egui::Shape::closed_line(vec![v(-0.55, -0.9), v(0.55, -0.9), v(0.45, 0.0), v(0.0, 0.35), v(-0.45, 0.0)], s));
    p.add(egui::Shape::line(vec![v(-0.55, -0.65), v(-0.95, -0.6), v(-0.8, -0.1), v(-0.45, 0.0)], s));
    p.add(egui::Shape::line(vec![v(0.55, -0.65), v(0.95, -0.6), v(0.8, -0.1), v(0.45, 0.0)], s));
    p.line_segment([v(0.0, 0.35), v(0.0, 0.8)], s);
    p.line_segment([v(-0.45, 0.9), v(0.45, 0.9)], s);
}

/// Box (inventory, workshop).
pub fn icon_box(p: &egui::Painter, r: egui::Rect, c: Color32) {
    let (m, k) = (r.center(), r.height() / 2.0);
    let v = |x: f32, y: f32| m + egui::vec2(x * k, y * k);
    let s = egui::Stroke::new(1.5_f32, c);
    p.add(egui::Shape::closed_line(vec![v(0.0, -0.95), v(0.85, -0.45), v(0.85, 0.5), v(0.0, 0.95), v(-0.85, 0.5), v(-0.85, -0.45)], s));
    p.add(egui::Shape::line(vec![v(-0.85, -0.45), v(0.0, 0.05), v(0.85, -0.45)], s));
    p.line_segment([v(0.0, 0.05), v(0.0, 0.95)], s);
}

/// Newspaper lines (news, activity).
pub fn icon_news(p: &egui::Painter, r: egui::Rect, c: Color32) {
    let (m, k) = (r.center(), r.height() / 2.0);
    let v = |x: f32, y: f32| m + egui::vec2(x * k, y * k);
    let s = egui::Stroke::new(1.5_f32, c);
    p.rect_stroke(egui::Rect::from_min_max(v(-0.95, -0.85), v(0.95, 0.85)), 1.5, s);
    p.line_segment([v(-0.55, -0.35), v(0.55, -0.35)], egui::Stroke::new(2.0_f32, c));
    p.line_segment([v(-0.55, 0.1), v(0.55, 0.1)], s);
    p.line_segment([v(-0.55, 0.45), v(0.2, 0.45)], s);
}

/// Note (soundtracks).
pub fn icon_note(p: &egui::Painter, r: egui::Rect, c: Color32) {
    let (m, k) = (r.center(), r.height() / 2.0);
    let v = |x: f32, y: f32| m + egui::vec2(x * k, y * k);
    let s = egui::Stroke::new(1.6_f32, c);
    p.circle_filled(v(-0.45, 0.65), k * 0.28, c);
    p.circle_filled(v(0.55, 0.45), k * 0.28, c);
    p.add(egui::Shape::line(vec![v(-0.2, 0.6), v(-0.2, -0.65), v(0.8, -0.9), v(0.8, 0.4)], s));
}

/// Star (favorites, wishlist, points).
pub fn icon_star(p: &egui::Painter, r: egui::Rect, c: Color32) {
    let (m, k) = (r.center(), r.height() / 2.0);
    let pt = |i: usize, rad: f32| {
        let a = -std::f32::consts::FRAC_PI_2 + i as f32 * std::f32::consts::TAU / 10.0;
        m + egui::vec2(a.cos(), a.sin()) * rad
    };
    // A star is not convex: five kites from the center.
    for i in 0..5 {
        let o = i * 2;
        p.add(egui::Shape::convex_polygon(vec![m, pt(o + 9, k * 0.42), pt(o, k), pt(o + 1, k * 0.42)], c, egui::Stroke::NONE));
    }
}

/// Bars (charts, statistics).
pub fn icon_chart(p: &egui::Painter, r: egui::Rect, c: Color32) {
    let w = r.width() / 4.0;
    for (i, h) in [0.45, 0.75, 1.0].iter().enumerate() {
        let x = r.left() + i as f32 * (w + r.width() / 8.0);
        p.rect_filled(egui::Rect::from_min_max(egui::pos2(x, r.bottom() - r.height() * h), egui::pos2(x + w, r.bottom())), 0.5, c);
    }
}

// ---------- Dialogs ----------

/// A dialog as in the Steam client: the page behind is darkened, in the middle a panel with a blue
/// line on top, a title and the content. Close it with your own buttons or [`esc`].
pub fn dialog<R>(ctx: &egui::Context, id: &str, title: &str, width: f32, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let screen = ctx.screen_rect();
    let dim = egui::Id::new((id, "dim"));
    egui::Area::new(dim).order(egui::Order::Middle).fixed_pos(screen.min).show(ctx, |ui| {
        // Takes the clicks: nothing behind the dialog is pressed by accident.
        ui.allocate_rect(screen, egui::Sense::click_and_drag());
        ui.painter().rect_filled(screen, 0.0, Color32::from_black_alpha(140));
    });
    let r = egui::Area::new(egui::Id::new(id))
        .order(egui::Order::Foreground)
        .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
        .show(ctx, |ui| {
            egui::Frame::none().fill(SIDEBAR()).rounding(2.0).inner_margin(egui::Margin { left: 20.0, right: 20.0, top: 16.0, bottom: 16.0 }).shadow(ctx.style().visuals.window_shadow).show(ui, |ui| {
                ui.set_width(width.min(screen.width() - 80.0));
                ui.set_max_height(screen.height() - 90.0);
                ui.label(egui::RichText::new(title).font(semibold(19.0)).color(Color32::WHITE));
                ui.add_space(6.0);
                add(ui)
            })
        });
    let rect = r.response.rect;
    let line = egui::Rect::from_min_max(rect.min, egui::pos2(rect.right(), rect.top() + 2.0));
    ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::new(id))).rect_filled(line, 0.0, ACCENT());
    r.inner.inner
}

/// The button row at the end of a dialog, at the right edge; the main button comes first in `add`
/// and is drawn leftmost, as in Steam ("OK", "Cancel").
pub fn dialog_buttons(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    ui.add_space(14.0);
    let id = ui.id().with("dialog_buttons");
    let w = ui.data(|d| d.get_temp::<f32>(id)).unwrap_or(180.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().button_padding = egui::vec2(18.0, 5.0);
        ui.add_space((ui.available_width() - w).max(0.0));
        let x = ui.cursor().left();
        add(ui);
        let used = ui.min_rect().right() - x;
        if (used - w).abs() > 0.6 {
            ui.data_mut(|d| d.insert_temp(id, used));
            ui.ctx().request_repaint();
        }
    });
}

/// A dialog to build in one chain: `theme::win(title, width).show(ctx, |ui| ...)`.
pub struct Win {
    title: String,
    width: f32,
}

pub fn win(title: impl Into<String>, width: f32) -> Win {
    Win { title: title.into(), width }
}

impl Win {
    pub fn show<R>(self, ctx: &egui::Context, add: impl FnOnce(&mut egui::Ui) -> R) -> Option<R> {
        // Only one dialog is open at a time, but texts in the title change: the id is the title.
        Some(dialog(ctx, &format!("dialog {}", self.title), &self.title, self.width, add))
    }
}

/// The systems a game runs on: Windows, macOS, Linux (as the small signs in the store).
pub fn os_signs(ui: &mut egui::Ui, os: [bool; 3], c: Color32) {
    let icons: [(Icon, &str); 3] = [(icon_windows, "Windows"), (icon_mac, "macOS"), (icon_linux, "SteamOS + Linux")];
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 5.0;
        for (_, (icon, name)) in os.iter().zip(icons).filter(|(on, _)| **on) {
            let (r, resp) = ui.allocate_exact_size(egui::vec2(12.0, 12.0), egui::Sense::hover());
            icon(ui.painter(), r, c);
            resp.on_hover_text(name);
        }
    });
}

pub fn icon_windows(p: &egui::Painter, r: egui::Rect, c: Color32) {
    let k = r.width() * 0.45;
    for (x, y) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)] {
        p.rect_filled(egui::Rect::from_min_size(r.min + egui::vec2(x, y) * (r.width() - k), egui::vec2(k, k)), 0.0, c);
    }
}

pub fn icon_mac(p: &egui::Painter, r: egui::Rect, c: Color32) {
    let (m, k) = (r.center(), r.width() / 2.0);
    p.circle_filled(m + egui::vec2(-k * 0.3, k * 0.25), k * 0.62, c);
    p.circle_filled(m + egui::vec2(k * 0.3, k * 0.25), k * 0.62, c);
    p.line_segment([m + egui::vec2(0.0, -k * 0.45), m + egui::vec2(k * 0.35, -k)], egui::Stroke::new(1.6_f32, c));
}

pub fn icon_linux(p: &egui::Painter, r: egui::Rect, c: Color32) {
    let k = r.width() / 2.0;
    p.circle_stroke(r.center(), k - 0.8, egui::Stroke::new(1.3_f32, c));
    p.circle_filled(r.center() + egui::vec2(k * 0.25, -k * 0.2), k * 0.38, c);
}

/// One line of text cut to a width, for the painter.
pub fn fit_line(ui: &egui::Ui, text: &str, font: egui::FontId, color: Color32, width: f32) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_string(), font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(width);
    ui.painter().layout_job(job)
}

/// The blue main button of a dialog as a widget (for `add_enabled`).
pub fn main_button(text: &str) -> egui::Button<'static> {
    egui::Button::new(egui::RichText::new(text).color(Color32::WHITE)).fill(ACCENT())
}

/// A game with a measure (hours, size): its picture, the name over a bar, the number on the right.
pub fn game_bar(ui: &mut egui::Ui, appid: u32, name: &str, value: &str, frac: f32) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 42.0), egui::Sense::click());
    if !ui.is_rect_visible(r) {
        return resp;
    }
    let p = ui.painter_at(r);
    p.rect_filled(r, 2.0, if resp.hovered() { BUTTON() } else { CARD() });
    let pic = egui::Rect::from_min_size(r.min + egui::vec2(5.0, 5.0), egui::vec2(85.0, 32.0));
    if crate::custom::is_custom(appid) || appid == 0 {
        p.rect_filled(pic, 1.0, BUTTON());
        icon_play_circle(&p, egui::Rect::from_center_size(pic.center(), egui::vec2(16.0, 16.0)), WEAK);
    } else {
        game_pic(ui, pic, &format!("https://cdn.akamai.steamstatic.com/steam/apps/{appid}/capsule_184x69.jpg"), "");
    }
    let v = p.layout_no_wrap(value.to_string(), semibold(13.0), Color32::WHITE);
    let vx = r.right() - 12.0 - v.size().x;
    p.galley(egui::pos2(vx, r.center().y - v.size().y / 2.0), v, Color32::WHITE);
    let x = pic.right() + 12.0;
    let right = r.right() - 96.0;
    let mut job = egui::text::LayoutJob::simple_singleline(crate::richtext::fix(ui, name), semibold(13.0), TEXT);
    job.wrap = egui::text::TextWrapping::truncate_at_width((right - x).max(20.0));
    let g = p.layout_job(job);
    p.galley(egui::pos2(x, r.top() + 6.0), g, TEXT);
    let track = egui::Rect::from_min_max(egui::pos2(x, r.bottom() - 13.0), egui::pos2(right.max(x + 20.0), r.bottom() - 8.0));
    p.rect_filled(track, 2.5, TRACK);
    p.rect_filled(track.with_max_x(track.left() + (track.width() * frac.clamp(0.0, 1.0)).max(4.0)), 2.5, ACCENT());
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Big numbers with captions, in equal plates over the whole width.
pub fn number_plates(ui: &mut egui::Ui, list: &[(String, &str)]) {
    let gap = 8.0;
    let all = ui.available_width();
    let cols = (((all + gap) / (150.0 + gap)).floor() as usize).clamp(1, list.len().max(1));
    let w = (all + gap) / cols as f32 - gap;
    for line in list.chunks(cols) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for (value, label) in line {
                let (r, _) = ui.allocate_exact_size(egui::vec2(w, 62.0), egui::Sense::hover());
                let p = ui.painter_at(r);
                p.rect_filled(r, 3.0, CARD());
                p.text(r.left_top() + egui::vec2(14.0, 8.0), egui::Align2::LEFT_TOP, value, semibold(21.0), Color32::WHITE);
                p.text(r.left_bottom() + egui::vec2(14.0, -9.0), egui::Align2::LEFT_BOTTOM, label.to_uppercase(), egui::FontId::proportional(10.5), WEAK);
            }
        });
    }
}
