//! A person's profile page, as on Steam: their background behind the page, their colour theme,
//! showcases, recent activity with achievements, comments; status, counters and friends on the right.
//! The sizes are those of the profile page of Steam in a window 1280 points wide.

use crate::net::{Cmd, NetState};
use crate::profile_extra::{Badge, Kind, PageInfo, Pic, ProfileExtra, Progress, Showcase};
use crate::profile_themes::{Theme, THEMES};
use crate::social::{self, SocialCmd};
use crate::storewin::UiReq;
use crate::theme::{self, QuietImage};
use crate::LauncherApp;
use eframe::egui::{self, Color32};

/// Width of the page and of its right column.
const PAGE: f32 = 976.0;
const RIGHT: f32 = 288.0;
const GAP: f32 = 12.0;
/// Captions under large numbers and other second-rate words.
const DULL: Color32 = Color32::from_rgb(155, 155, 155);
const BLUE: Color32 = Color32::from_rgb(98, 167, 227);
const GOLD: Color32 = Color32::from_rgb(213, 175, 68);

/// Colours of a profile theme.
#[derive(Clone, Copy)]
struct Look {
    top_left: Color32,
    top_right: Color32,
    back: Color32,
    low_left: Color32,
    low_right: Color32,
    head_left: Color32,
    head: Color32,
    button: Color32,
    hover: Color32,
}

/// Black over a page, as strong as Steam's "rgba(0, 0, 0, .3)".
const SHADE: Color32 = Color32::from_black_alpha(77);

fn look(name: &str) -> Look {
    let t: &Theme = &THEMES.iter().find(|t| t.0 == name).unwrap_or(&THEMES[0]).1;
    // The browser multiplies by alpha as is; egui's own conversion makes faint tints far too bright.
    let c = |i: usize| {
        let [r, g, b, a] = t[i];
        let m = |x: u8| (x as u32 * a as u32 / 255) as u8;
        Color32::from_rgba_premultiplied(m(r), m(g), m(b), a)
    };
    Look { top_left: c(0), top_right: c(1), back: c(2), low_left: c(3), low_right: c(4), head_left: c(5), head: c(6), button: c(7), hover: c(8) }
}

/// A tint fading from a corner: a quarter of an ellipse reaching as far as `to`.
fn corner(at: egui::Pos2, to: egui::Vec2, c: Color32) -> egui::Shape {
    let mut m = egui::Mesh::default();
    m.colored_vertex(at, c);
    const N: u32 = 24;
    for i in 0..=N {
        let a = i as f32 / N as f32 * std::f32::consts::FRAC_PI_2;
        m.colored_vertex(at + egui::vec2(to.x * a.cos(), to.y * a.sin()), Color32::TRANSPARENT);
        if i > 0 {
            m.add_triangle(0, i, i + 1);
        }
    }
    egui::Shape::mesh(m)
}

/// The panel under the page: the head and the part below it have tints of their own.
fn panel(head: egui::Rect, body: egui::Rect, l: &Look) -> egui::Shape {
    let to = |r: egui::Rect, x: f32| egui::vec2(x, x * r.height() / r.width().max(1.0));
    let (h5, h6, b5, b6) = (to(head, 500.0), to(head, 600.0), to(body, 500.0), to(body, 600.0));
    egui::Shape::Vec(vec![
        egui::Shape::rect_filled(head, 0.0, l.back),
        corner(head.right_bottom(), egui::vec2(-h5.x, -h5.y), l.top_right),
        corner(head.left_bottom(), egui::vec2(h6.x, -h6.y), l.top_left),
        egui::Shape::rect_filled(body, 0.0, l.back),
        corner(body.right_top(), egui::vec2(-b5.x, b5.y), l.top_right),
        corner(body.left_top(), b6, l.top_left),
        corner(body.right_bottom(), egui::vec2(-b5.x, -b5.y), l.low_right),
        corner(body.left_bottom(), egui::vec2(b6.x, -b6.y), l.low_left),
    ])
}

/// A small picture of a profile theme for choosing it.
pub fn theme_sample(ui: &egui::Ui, r: egui::Rect, name: &str) {
    let l = look(name);
    let p = ui.painter().with_clip_rect(r.intersect(ui.clip_rect()));
    p.rect_filled(r, 1.0, theme::BG());
    let k = r.width() / PAGE;
    p.rect_filled(r, 1.0, l.back);
    let to = |x: f32| egui::vec2(x * k, x * k * r.height() / r.width());
    p.add(corner(r.right_top(), egui::vec2(-to(500.0).x, to(500.0).y), l.top_right));
    p.add(corner(r.left_top(), to(600.0), l.top_left));
    let y = r.top() + r.height() * 0.42;
    p.rect_filled(egui::Rect::from_min_size(r.min + egui::vec2(8.0, 8.0), egui::vec2(20.0, 20.0)), 1.0, l.button);
    theme::gradient_rect(&p, egui::Rect::from_min_max(egui::pos2(r.left() + 8.0, y), egui::pos2(r.left() + r.width() * 0.64, y + 9.0)), l.head_left, l.head);
    for k in 0..2 {
        let t = y + 14.0 + k as f32 * 13.0;
        p.rect_filled(egui::Rect::from_min_max(egui::pos2(r.left() + 8.0, t), egui::pos2(r.left() + r.width() * 0.64, t + 9.0)), 0.0, SHADE);
        p.rect_filled(egui::Rect::from_min_max(egui::pos2(r.left() + r.width() * 0.7, t), egui::pos2(r.right() - 8.0, t + 4.0)), 0.0, l.button);
    }
}

enum Act {
    Chat,
    Wishlist,
    /// Own recently played games (library).
    Recent,
    Edit,
    /// A Steam address: opened by its own page of the program when there is one.
    Link(String),
    /// Copies the address of the profile or the friend code.
    Copy(String),
    Person(u64),
    /// A counter of the profile: its address.
    Count(String),
    Award,
    Block(bool),
    AddFriend,
    /// Another page of this person: badges, reviews, artwork...
    Section(crate::person::Tab),
}

/// Section of a profile counter by its address (.../id/<name>/badges/ -> "badges"): the caption
/// depends on the language, the address does not.
fn count_section(href: &str) -> &str {
    let mut parts = href.split(['?', '#']).next().unwrap_or("").trim_end_matches('/').split('/').skip_while(|p| *p != "id" && *p != "profiles").skip(2);
    parts.next().unwrap_or("")
}

/// One line of text cut with "..." at `w`.
fn cut(ui: &egui::Ui, text: &str, font: egui::FontId, c: Color32, w: f32) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(crate::richtext::fix(ui, text), font, c);
    job.wrap = egui::text::TextWrapping::truncate_at_width(w.max(20.0));
    ui.painter().layout_job(job)
}

fn plain(size: f32) -> egui::FontId {
    egui::FontId::proportional(size)
}

/// Words that lead somewhere: white, underlined under the mouse.
fn link(ui: &mut egui::Ui, text: &str, size: f32) -> bool {
    let g = cut(ui, text, plain(size), Color32::from_rgb(235, 235, 235), ui.available_width());
    let (r, resp) = ui.allocate_exact_size(g.size(), egui::Sense::click());
    if resp.hovered() {
        ui.painter().line_segment([r.left_bottom(), r.right_bottom()], egui::Stroke::new(1.0_f32, Color32::WHITE));
    }
    ui.painter().galley(r.min, g, Color32::WHITE);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// The bar of a block, `h` points high; the place for the words is given back.
fn bar(ui: &mut egui::Ui, l: &Look, h: f32) -> egui::Rect {
    let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), h), egui::Sense::hover());
    // Steam's gradient ends at nine tenths of the width.
    let mid = r.left() + r.width() * 0.9;
    theme::gradient_rect(ui.painter(), r.with_max_x(mid), l.head_left, l.head);
    ui.painter().rect_filled(r.with_min_x(mid), 0.0, l.head);
    r
}

/// A block of the page: the title over the theme's bar, the content on a dark backing under it.
fn section(ui: &mut egui::Ui, l: &Look, title: Option<&str>, right: &str, add: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::none().fill(SHADE).rounding(3.0).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 0.0;
        if let Some(title) = title {
            let r = bar(ui, l, 40.0);
            let right = ui.painter().layout_no_wrap(right.to_string(), plain(13.0), Color32::from_rgb(196, 196, 196));
            let g = cut(ui, title, plain(16.0), Color32::WHITE, r.width() - right.size().x - 36.0);
            ui.painter().galley(egui::pos2(r.left() + 10.0, r.center().y - g.size().y / 2.0), g, Color32::WHITE);
            ui.painter().galley(egui::pos2(r.right() - 10.0 - right.size().x, r.center().y - right.size().y / 2.0), right, Color32::WHITE);
        }
        let top = if title.is_some() { 20.0 } else { 15.0 };
        egui::Frame::none().inner_margin(egui::Margin { left: 10.0, right: 10.0, top, bottom: 11.0 }).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 6.0;
            add(ui);
        });
    });
    ui.add_space(GAP);
}

/// The darker box inside a block.
fn inner(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::none().fill(SHADE).rounding(5.0).inner_margin(egui::Margin::same(8.0)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 6.0;
        add(ui);
    });
}

/// Large numbers with captions ("148 / Games") in a row, going on under it when they do not fit.
/// `group` - the numbers of a group: playing ones are green, online ones blue, the chat has a box.
fn stats(ui: &mut egui::Ui, l: &Look, list: &[(String, String)], group: bool) {
    let (size, under, gap) = if group { (21.0, 15.0, 26.0) } else { (30.0, 16.0, 42.0) };
    let w = ui.available_width();
    let (mut x, mut y, mut row_h) = (0.0f32, 0.0f32, 0.0f32);
    let mut cells = Vec::new();
    for (i, (value, label)) in list.iter().enumerate() {
        let c = match i {
            1 if group => Color32::from_rgb(142, 194, 62),
            2 if group => BLUE,
            _ => Color32::WHITE,
        };
        let v = ui.painter().layout_no_wrap(value.clone(), theme::light(size), c);
        let t = cut(ui, label, plain(under), DULL, w);
        let boxed = group && i == 3;
        let pad = if boxed { 12.0 } else { 0.0 };
        let cell = egui::vec2(v.size().x.max(t.size().x) + pad * 2.0, v.size().y + t.size().y);
        if x > 0.0 && x + cell.x > w {
            x = 0.0;
            y += row_h + 10.0;
            row_h = 0.0;
        }
        cells.push((egui::vec2(x, y), cell, v, t, boxed));
        x += cell.x + gap;
        row_h = row_h.max(cell.y);
    }
    if cells.is_empty() {
        return;
    }
    let (r, _) = ui.allocate_exact_size(egui::vec2(w, y + row_h), egui::Sense::hover());
    for (at, cell, v, t, boxed) in cells {
        let p = r.min + at;
        let pad = if boxed { 12.0 } else { 0.0 };
        if boxed {
            ui.painter().rect_filled(egui::Rect::from_min_size(p, cell).expand2(egui::vec2(0.0, 4.0)), 3.0, l.head);
        }
        let h = v.size().y;
        ui.painter().galley(p + egui::vec2(pad, 0.0), v, Color32::WHITE);
        ui.painter().galley(p + egui::vec2(pad, h), t, DULL);
    }
}

/// The cup of a game with all its achievements: blue, grey while some are missing.
fn cup(p: &egui::Painter, r: egui::Rect, c: Color32) {
    let k = r.width() / 16.0;
    let at = |x: f32, y: f32| r.min + egui::vec2(x * k, y * k);
    let m = at(7.8, 7.9);
    p.circle_stroke(m, 4.7 * k, egui::Stroke::new(2.8 * k, c));
    for i in 0..8 {
        let a = i as f32 * std::f32::consts::FRAC_PI_4;
        let far = if i % 2 == 0 { 7.8 } else { 7.85 };
        let on = |a: f32, d: f32| m + egui::vec2(a.cos(), a.sin()) * d * k;
        p.add(egui::Shape::convex_polygon(vec![on(a, far), on(a + 0.42, 5.6), on(a - 0.42, 5.6)], c, egui::Stroke::NONE));
    }
    p.add(egui::Shape::convex_polygon(vec![at(2.7, 16.1), at(4.8, 16.1), at(6.5, 17.4), at(6.5, 21.2), at(4.7, 21.2)], c, egui::Stroke::NONE));
    p.add(egui::Shape::convex_polygon(vec![at(13.0, 16.1), at(11.3, 16.1), at(9.2, 17.4), at(9.2, 21.2), at(11.0, 21.2)], c, egui::Stroke::NONE));
    p.rect_filled(egui::Rect::from_min_max(at(3.1, 22.4), at(12.6, 23.9)), 0.0, c);
}

/// Pictures of achievements and "+49".
fn achievements(ui: &mut egui::Ui, g: &Progress) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        // As many as fit; the rest join the "+N".
        let more: u32 = g.more.trim_start_matches('+').trim().parse().unwrap_or(0);
        let fit = ((ui.available_width() + 8.0) / 40.0).floor().max(1.0) as usize;
        let all = g.icons.len() + usize::from(more > 0);
        let shown = if all > fit { fit.saturating_sub(1).min(g.icons.len()) } else { g.icons.len() };
        for (url, name) in &g.icons[..shown] {
            let (r, resp) = ui.allocate_exact_size(egui::vec2(32.0, 32.0), egui::Sense::hover());
            egui::Image::new(url.as_str()).paint_quiet(ui, r);
            if !name.is_empty() {
                resp.on_hover_text(name);
            }
        }
        let more = more + (g.icons.len() - shown) as u32;
        if more > 0 {
            let (r, _) = ui.allocate_exact_size(egui::vec2(32.0, 32.0), egui::Sense::hover());
            ui.painter().rect_filled(r, 0.0, Color32::from_rgb(34, 34, 35));
            ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, format!("+{more}"), theme::semibold(12.5), Color32::WHITE);
        }
    });
}

/// "Achievements: 54 of 60", the rare ones and the bar, with the cup before them.
fn progress_line(ui: &mut egui::Ui, g: &Progress, w: f32) {
    let (r, _) = ui.allocate_exact_size(egui::vec2(w, 36.0), egui::Sense::hover());
    let done = g.total > 0 && g.done >= g.total;
    cup(ui.painter(), egui::Rect::from_min_size(r.min + egui::vec2(0.0, 1.0), egui::vec2(22.0, 33.0)), if done { Color32::from_rgb(28, 122, 190) } else { Color32::from_rgb(82, 82, 84) });
    let left = r.left() + 34.0;
    let rare = ui.painter().layout_no_wrap(g.rare.clone(), plain(13.0), GOLD);
    let text = cut(ui, &g.text, plain(13.0), Color32::from_rgb(235, 235, 235), r.right() - left - rare.size().x - 8.0);
    ui.painter().galley(egui::pos2(left, r.top()), text, Color32::WHITE);
    ui.painter().galley(egui::pos2(r.right() - rare.size().x, r.top()), rare, GOLD);
    let b = egui::Rect::from_min_max(egui::pos2(left, r.top() + 21.0), egui::pos2(r.right(), r.top() + 33.0));
    ui.painter().rect_filled(b, 6.0, Color32::from_black_alpha(130));
    ui.painter().rect_stroke(b.shrink(0.5), 6.0, egui::Stroke::new(1.0_f32, Color32::from_white_alpha(18)));
    let b = b.shrink(2.0);
    let k = (g.done as f32 / g.total.max(1) as f32).min(1.0);
    if k > 0.0 {
        ui.painter().rect_filled(b.with_max_x(b.left() + (b.width() * k).max(8.0)), 4.0, Color32::from_rgb(20, 82, 128));
        ui.painter().rect_filled(b.with_max_x(b.left() + (b.width() * k).max(8.0)).with_max_y(b.top() + 3.0), 3.0, Color32::from_rgb(38, 100, 146));
    }
}

/// What a person has in a game: its badge, achievements, reviews and screenshots.
fn game_box(ui: &mut egui::Ui, l: &Look, badge: Option<&Badge>, progress: Option<&Progress>, files: &[(String, String)], act: &mut Option<Act>) {
    if badge.is_none() && progress.is_none() && files.is_empty() {
        return;
    }
    egui::Frame::none().fill(l.back).rounding(3.0).inner_margin(egui::Margin { left: 11.0, right: 11.0, top: 9.0, bottom: 10.0 }).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 8.0;
        let w = ui.available_width();
        let half = if badge.is_some() && progress.is_some() { if w > 460.0 { ((w - 24.0) * 0.49).floor() } else { w } } else { 284.0f32.min(w) };
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 24.0;
            if let Some((icon, name, xp)) = badge {
                let tall = progress.is_some_and(|p| !p.icons.is_empty()) && w > 460.0;
                let (r, _) = ui.allocate_exact_size(egui::vec2(half, if tall { 76.0 } else { 50.0 }), egui::Sense::hover());
                ui.painter().rect_filled(r, 2.0, SHADE);
                ui.painter().rect_stroke(r.shrink(0.5), 2.0, egui::Stroke::new(1.0_f32, Color32::from_white_alpha(20)));
                let i = egui::Rect::from_center_size(egui::pos2(r.left() + 26.0, r.center().y), egui::vec2(36.0, 36.0));
                egui::Image::new(icon.as_str()).paint_quiet(ui, i);
                let (a, b) = (cut(ui, name, plain(13.0), Color32::from_rgb(235, 235, 235), r.width() - 68.0), cut(ui, xp, plain(12.0), DULL, r.width() - 68.0));
                let y = r.center().y - (a.size().y + b.size().y) / 2.0;
                let low = y + a.size().y;
                ui.painter().galley(egui::pos2(r.left() + 59.0, y), a, Color32::WHITE);
                ui.painter().galley(egui::pos2(r.left() + 59.0, low), b, DULL);
            }
            if let Some(p) = progress.filter(|_| badge.is_none() || w > 460.0) {
                if badge.is_some() {
                    ui.vertical(|ui| {
                        ui.set_width(ui.available_width());
                        progress_line(ui, p, ui.available_width());
                        if !p.icons.is_empty() {
                            achievements(ui, p);
                        }
                    });
                } else {
                    // Alone they stand in one row.
                    ui.spacing_mut().item_spacing.x = 12.0;
                    let n = p.icons.len() + usize::from(!p.more.is_empty());
                    let icons = if n == 0 { 0.0 } else { (n as f32 * 40.0 - 8.0).min((w - 232.0).max(72.0)) };
                    progress_line(ui, p, w - icons - if n == 0 { 0.0 } else { 12.0 });
                    if n > 0 {
                        ui.vertical(|ui| achievements(ui, p));
                    }
                }
            }
        });
        if let Some(p) = progress.filter(|_| badge.is_some() && w <= 460.0) {
            progress_line(ui, p, w);
            if !p.icons.is_empty() {
                achievements(ui, p);
            }
        }
        if !files.is_empty() {
            if badge.is_some() || progress.is_some() {
                let (r, _) = ui.allocate_exact_size(egui::vec2(w, 1.0), egui::Sense::hover());
                ui.painter().rect_filled(r, 0.0, Color32::from_white_alpha(28));
            }
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                for (text, href) in files {
                    // Pictures of the site in one strip, 19 points each.
                    let i = ["myworkshopfiles", "videos", "screenshots", "guides", "recommended", "images"].iter().position(|s| href.contains(s)).unwrap_or(0) as f32;
                    let (r, _) = ui.allocate_exact_size(egui::vec2(19.0, 19.0), egui::Sense::hover());
                    egui::Image::new("https://community.fastly.steamstatic.com/public/images/profile/icons_content.png?v=2")
                        .uv(egui::Rect::from_min_max(egui::pos2(i * 19.0 / 113.0, 0.0), egui::pos2(((i + 1.0) * 19.0 / 113.0).min(1.0), 1.0)))
                        .paint_quiet(ui, r);
                    if link(ui, text, 13.0) {
                        *act = Some(Act::Link(href.clone()));
                    }
                    ui.add_space(10.0);
                }
            });
        }
    });
}

/// A picture that opens what it points to; a light edge on hover.
fn picture(ui: &mut egui::Ui, size: egui::Vec2, pic: &Pic, act: &mut Option<Act>) -> egui::Rect {
    let (r, mut resp) = ui.allocate_exact_size(size, egui::Sense::click());
    ui.painter().rect_filled(r, 0.0, Color32::from_black_alpha(80));
    egui::Image::new(pic.url.as_str()).paint_quiet(ui, r);
    if !pic.tip.is_empty() {
        resp = resp.on_hover_text(&pic.tip);
    }
    if let Some(h) = &pic.href {
        if resp.hovered() {
            ui.painter().rect_stroke(r, 0.0, egui::Stroke::new(1.0_f32, theme::LIGHT_BLUE));
        }
        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            *act = Some(Act::Link(h.clone()));
        }
    }
    r
}

/// Artwork and screenshots: one large picture and small ones beside it, "+19" under them.
fn art(ui: &mut egui::Ui, s: &Showcase, act: &mut Option<Act>) {
    // The address without the size asked for: the viewer shows the picture in full.
    let full: Vec<(String, String)> = s.images.iter().map(|p| (p.url.split('?').next().unwrap_or(&p.url).to_string(), p.caption.clone())).collect();
    let mut open = None;
    let ppp = ui.ctx().pixels_per_point();
    // Pictures keep their own shape, so nothing is cut.
    let tile = |ui: &mut egui::Ui, w: f32, i: usize, open: &mut Option<usize>| {
        let [iw, ih] = s.images[i].size.unwrap_or([16.0, 9.0]);
        let (r, resp) = ui.allocate_exact_size(egui::vec2(w, (w * ih / iw).round().max(20.0)), egui::Sense::click());
        ui.painter().rect_filled(r, 0.0, Color32::from_black_alpha(80));
        let px = (w * ppp).ceil() as u32;
        let url = if full[i].0.contains("steamusercontent.com") { format!("{}?imw={px}&imh={}&ima=fit&impolicy=Letterbox&letterbox=false", full[i].0, (px as f32 * ih / iw).ceil()) } else { full[i].0.clone() };
        egui::Image::new(url).paint_quiet(ui, r);
        ui.painter().rect_stroke(r, 0.0, egui::Stroke::new(1.0_f32, if resp.hovered() { theme::LIGHT_BLUE } else { Color32::BLACK }));
        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            *open = Some(i);
        }
    };
    let small = s.images.len().saturating_sub(1).min(4);
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(8.0, 11.0);
        let w = ui.available_width();
        let side = if small > 0 || s.more.is_some() { (w * 0.16).clamp(64.0, 102.0).floor() } else { 0.0 };
        let big = if side > 0.0 { w - side - 8.0 } else { w };
        tile(ui, big, 0, &mut open);
        if side > 0.0 {
            ui.vertical(|ui| {
                for i in 1..=small {
                    tile(ui, side, i, &mut open);
                }
                if let Some((more, href)) = &s.more {
                    let (r, resp) = ui.allocate_exact_size(egui::vec2(side, side * 0.56), egui::Sense::click());
                    ui.painter().rect_filled(r, 0.0, if resp.hovered() { theme::BUTTON() } else { Color32::from_rgb(34, 34, 35) });
                    ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, more, theme::semibold(13.0), Color32::WHITE);
                    if !href.is_empty() && resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        *act = Some(Act::Count(href.clone()));
                    }
                }
            });
        }
    });
    if let Some(c) = s.images.first().map(|p| p.caption.as_str()).filter(|c| c.chars().any(|c| c.is_alphanumeric())) {
        ui.label(egui::RichText::new(crate::richtext::fix(ui, c)).size(13.0).color(Color32::from_rgb(150, 150, 150)));
    }
    if s.marks.iter().any(|m| !m.is_empty()) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 5.0;
            let icons: [(theme::Icon, Color32); 3] = [(crate::theme::icon_thumb, Color32::from_rgb(120, 180, 230)), (theme::icon_chat, DULL), (theme::icon_star, Color32::from_rgb(65, 130, 200))];
            for (n, (icon, c)) in s.marks.iter().zip(icons).filter(|m| !m.0.is_empty()) {
                let (r, _) = ui.allocate_exact_size(egui::vec2(14.0, 14.0), egui::Sense::hover());
                icon(ui.painter(), r, c);
                ui.label(egui::RichText::new(n).size(13.0).color(Color32::from_rgb(150, 150, 150)));
                ui.add_space(12.0);
            }
        });
    }
    if let Some(i) = open {
        crate::viewer::open(ui.ctx(), full, i);
    }
}

fn showcase(ui: &mut egui::Ui, l: &Look, s: &Showcase, act: &mut Option<Act>) {
    section(ui, l, (!s.bare).then_some(s.title.as_str()), "", |ui| match s.kind {
        Kind::Group => {
            let Some(g) = &s.group else { return };
            inner(ui, |ui| {
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 9.0;
                    let size = (ui.available_width() * 0.26).clamp(72.0, 157.0).floor();
                    if let Some(p) = s.images.first() {
                        picture(ui, egui::vec2(size, size), p, act);
                    }
                    ui.vertical(|ui| {
                        ui.set_width(ui.available_width());
                        ui.spacing_mut().item_spacing.y = 2.0;
                        let w = ui.available_width();
                        let kind = ui.painter().layout_no_wrap(if g.kind.is_empty() { String::new() } else { format!(" - {}", g.kind) }, plain(15.0), DULL);
                        let name = cut(ui, &g.name, theme::light(23.0), Color32::WHITE, (w - kind.size().x).max(w * 0.6));
                        let (r, resp) = ui.allocate_exact_size(egui::vec2(w, 32.0), egui::Sense::click());
                        let x = r.left() + name.size().x;
                        ui.painter().galley(egui::pos2(r.left(), r.center().y - name.size().y / 2.0), name, Color32::WHITE);
                        ui.painter_at(r).galley(egui::pos2(x, r.center().y - kind.size().y / 2.0 + 2.0), kind, DULL);
                        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() && !g.url.is_empty() {
                            *act = Some(Act::Link(g.url.clone()));
                        }
                        if !g.about.is_empty() {
                            ui.add(egui::Label::new(egui::RichText::new(crate::richtext::fix(ui, &g.about)).size(13.0).color(Color32::from_rgb(150, 150, 150))).truncate());
                        }
                        // The numbers stand at the bottom of the picture.
                        let used = ui.min_rect().height();
                        ui.add_space((size - used - 56.0).max(10.0));
                        stats(ui, l, &s.stats, true);
                    });
                });
            });
        }
        Kind::Favorite => {
            inner(ui, |ui| {
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 16.0;
                    if let Some(p) = s.images.first() {
                        let r = picture(ui, egui::vec2(184.0, 69.0), p, act);
                        // Games taken off sale have no picture any more.
                        theme::game_pic(ui, r, &p.url, &s.game);
                    }
                    ui.vertical(|ui| {
                        ui.add_space(7.0);
                        ui.add(egui::Label::new(egui::RichText::new(crate::richtext::fix(ui, &s.game)).font(theme::light(23.0)).color(Color32::WHITE)).wrap());
                    });
                });
                ui.add_space(16.0);
                stats(ui, l, &s.stats, false);
            });
            ui.add_space(3.0);
            game_box(ui, l, s.badge.as_ref(), s.progress.as_ref(), &s.files, act);
        }
        Kind::Games => {
            // "Perfectionist": two in a row with a bar of achievements; "Game collector": four small ones.
            let large = s.images.iter().any(|p| !p.caption.is_empty());
            let grid = |ui: &mut egui::Ui, act: &mut Option<Act>| {
                let gap = if large { 8.0 } else { 7.0 };
                let cols = if large { 2.0 } else { ((ui.available_width() + gap) / (118.0 + gap)).floor().clamp(2.0, 4.0) };
                let w = ((ui.available_width() + gap) / cols - gap).floor();
                for line in s.images.chunks(cols as usize) {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = gap;
                        for p in line {
                            let pic_h = (w * if large { 142.0 / 304.0 } else { 56.0 / 148.0 }).round();
                            let (r, resp) = ui.allocate_exact_size(egui::vec2(w, pic_h + if large { 40.0 } else { 0.0 }), egui::Sense::click());
                            let pr = r.with_max_y(r.top() + pic_h);
                            ui.painter().rect_filled(r, 0.0, Color32::from_black_alpha(90));
                            egui::Image::new(p.url.as_str()).paint_quiet(ui, pr);
                            if large {
                                let b = r.with_min_y(pr.bottom());
                                ui.painter().rect_filled(b, 0.0, l.head);
                                cup(ui.painter(), egui::Rect::from_min_size(b.min + egui::vec2(8.0, 4.0), egui::vec2(21.0, 32.0)), theme::ACCENT());
                                let g = cut(ui, &p.caption, theme::semibold(13.5), Color32::WHITE, b.width() - 50.0);
                                ui.painter().galley(egui::pos2(b.right() - 9.0 - g.size().x, b.center().y - g.size().y / 2.0), g, Color32::WHITE);
                            }
                            if resp.hovered() {
                                ui.painter().rect_stroke(r, 0.0, egui::Stroke::new(1.0_f32, theme::LIGHT_BLUE));
                            }
                            if let Some(h) = p.href.as_ref().filter(|_| resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()) {
                                *act = Some(Act::Link(h.clone()));
                            }
                        }
                    });
                }
            };
            if large {
                inner(ui, |ui| grid(ui, act));
                inner(ui, |ui| stats(ui, l, &s.stats, false));
            } else {
                inner(ui, |ui| stats(ui, l, &s.stats, false));
                if !s.images.is_empty() {
                    ui.label(egui::RichText::new(tr!("Любимые игры", "Featured Games")).size(13.0).color(Color32::from_rgb(137, 137, 137)));
                    grid(ui, act);
                }
            }
        }
        Kind::Items => {
            // Six in a row; the numbers go on after the last item.
            let w = ui.available_width();
            let gap = 5.0;
            let cols = ((w + gap) / (98.0 + gap)).floor().max(3.0);
            let side = 98.0f32.min((w + gap) / cols - gap);
            let shown: Vec<&Pic> = s.images.iter().collect();
            let mut place = None;
            ui.spacing_mut().item_spacing.y = gap;
            for (n, line) in shown.chunks(cols as usize).enumerate() {
                let last = (n + 1) * cols as usize >= shown.len();
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    for p in line {
                        let (r, resp) = ui.allocate_exact_size(egui::vec2(side, side), egui::Sense::click());
                        let rgb = |c: [u8; 3]| Color32::from_rgb(c[0], c[1], c[2]);
                        ui.painter().rect_filled(r, 0.0, p.back.map_or(Color32::from_black_alpha(51), rgb));
                        egui::Image::new(p.url.as_str()).paint_quiet(ui, r.shrink(1.0));
                        let edge = if resp.hovered() { Some(Color32::WHITE) } else { p.color.map(rgb) };
                        if let Some(c) = edge {
                            ui.painter().rect_stroke(r.shrink(0.5), 0.0, egui::Stroke::new(1.0_f32, c));
                        }
                        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                            *act = Some(Act::Section(crate::person::Tab::Inventory));
                        }
                    }
                    if last && ui.available_width() > 150.0 && !s.stats.is_empty() {
                        place = Some(());
                        ui.vertical(|ui| {
                            ui.add_space(18.0);
                            ui.horizontal(|ui| {
                                ui.add_space(8.0);
                                ui.vertical(|ui| stats(ui, l, &s.stats, false));
                            });
                        });
                    }
                });
            }
            if place.is_none() && !s.stats.is_empty() {
                ui.add_space(8.0);
                stats(ui, l, &s.stats, false);
            }
        }
        Kind::Art if !s.images.is_empty() => {
            art(ui, s, act);
            stats(ui, l, &s.stats, false);
        }
        Kind::Awards => {
            inner(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(0.0, 0.0);
                    for p in &s.images {
                        let (r, resp) = ui.allocate_exact_size(egui::vec2(87.0, 108.0), egui::Sense::hover());
                        let i = egui::Rect::from_min_size(r.min + egui::vec2(6.0, 6.0), egui::vec2(75.0, 75.0));
                        egui::Image::new(p.url.as_str()).paint_quiet(ui, i);
                        ui.painter().text(egui::pos2(r.center().x, i.bottom() + 5.0), egui::Align2::CENTER_TOP, &p.caption, plain(13.0), Color32::from_rgb(196, 196, 196));
                        if !p.tip.is_empty() {
                            resp.on_hover_text(&p.tip);
                        }
                    }
                });
            });
            inner(ui, |ui| stats(ui, l, &s.stats, false));
        }
        Kind::Text => inner(ui, |ui| crate::webtext::show(ui, &s.note, 13.0, Color32::from_rgb(196, 196, 196))),
        _ => {
            if !s.images.is_empty() || !s.text.is_empty() {
                inner(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
                        for p in &s.images {
                            // Badges, achievements and avatars are square, game pictures are wide.
                            let wide = p.url.contains("steam/apps/") || p.url.contains("steamusercontent");
                            let small = Pic { url: crate::richtext::ugc_small(&p.url, 400), ..p.clone() };
                            picture(ui, if wide { egui::vec2(184.0, 86.0) } else { egui::vec2(64.0, 64.0) }, &small, act);
                        }
                    });
                    if !s.text.is_empty() {
                        ui.add(egui::Label::new(egui::RichText::new(crate::richtext::fix(ui, &s.text)).size(13.0).color(Color32::from_rgb(196, 196, 196))).wrap());
                    }
                });
            }
            if !s.stats.is_empty() {
                inner(ui, |ui| stats(ui, l, &s.stats, false));
            }
        }
    });
}

/// Recent activity: the picture of the game, hours and last played, the badge, achievements.
fn recent(ui: &mut egui::Ui, l: &Look, page: &PageInfo, is_me: bool, act: &mut Option<Act>) {
    if page.recent.is_empty() {
        return;
    }
    section(ui, l, Some(tr!("Недавняя активность", "Recent Activity")), &page.recent_total, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        for g in &page.recent {
            egui::Frame::none().fill(SHADE).inner_margin(egui::Margin { left: 10.0, right: 10.0, top: 8.0, bottom: 8.0 }).show(ui, |ui| {
                ui.set_width(ui.available_width());
                let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 69.0), egui::Sense::hover());
                let pic = r.with_max_x(r.left() + 184.0f32.min(r.width() * 0.45));
                let pic = pic.with_max_y(pic.top() + pic.width() * 69.0 / 184.0);
                let resp = ui.interact(pic, ui.id().with(("recent", g.appid)), egui::Sense::click());
                let url = if g.capsule.is_empty() { format!("https://shared.fastly.steamstatic.com/store_item_assets/steam/apps/{}/capsule_184x69.jpg", g.appid) } else { g.capsule.clone() };
                theme::game_pic(ui, pic, &url, &g.name);
                if resp.hovered() {
                    ui.painter().rect_stroke(pic, 0.0, egui::Stroke::new(1.0_f32, theme::LIGHT_BLUE));
                }
                if g.appid != 0 && resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    crate::storewin::ask(UiReq::Store(g.appid));
                }
                let mut y = r.bottom();
                for d in g.details.iter().rev() {
                    let t = cut(ui, d, plain(13.0), Color32::from_rgb(150, 150, 150), r.right() - pic.right() - 10.0);
                    y -= t.size().y + 1.0;
                    ui.painter().galley(egui::pos2(r.right() - t.size().x, y), t, Color32::WHITE);
                }
                let name = cut(ui, &g.name, plain(14.5), Color32::from_rgb(235, 235, 235), r.right() - pic.right() - 10.0);
                ui.painter().galley(egui::pos2(pic.right() + 8.0, r.top() + 9.0), name, Color32::WHITE);
                ui.add_space(9.0);
                game_box(ui, l, g.badge.as_ref(), g.progress.as_ref(), &g.files, act);
            });
            ui.add_space(21.0);
        }
        // The row gets a height of its own: a right-to-left layout takes all the height left on the page.
        ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), 20.0), egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if link(ui, tr!("Все недавно запущенные", "View All Recently Played"), 13.0) {
                *act = Some(if is_me { Act::Recent } else { Act::Count("x/id/x/games".into()) });
            }
        });
    });
}

/// A row of counters: the words and a large light number.
fn counter(ui: &mut egui::Ui, label: &str, total: &str, href: &str, act: &mut Option<Act>) {
    let (r, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 34.0), egui::Sense::click());
    let c = if resp.hovered() { Color32::WHITE } else { Color32::from_rgb(230, 230, 230) };
    let g = ui.painter().layout_no_wrap(label.to_string(), plain(14.0), c);
    let n = ui.painter().layout_no_wrap(total.to_string(), theme::light(24.0), DULL);
    // Both stand on one line of writing.
    let base = r.top() + 26.0;
    let w = g.size().x;
    if resp.hovered() {
        ui.painter().line_segment([egui::pos2(r.left(), base + 2.0), egui::pos2(r.left() + w, base + 2.0)], egui::Stroke::new(1.0_f32, c));
    }
    ui.painter().galley(egui::pos2(r.left(), base - g.size().y * 0.78), g, c);
    ui.painter().galley(egui::pos2(r.left() + w + 9.0, base - n.size().y * 0.79), n, DULL);
    if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
        *act = Some(Act::Count(href.to_string()));
    }
}

/// The right column: status, bans, awards and badges with their pictures, counters, groups, friends.
fn right_column(ui: &mut egui::Ui, p: &steam::steam_client::UserProfile, x: Option<&ProfileExtra>, page: &PageInfo, act: &mut Option<Act>) {
    let (status, color, game) = status_of(p);
    let r = ui.label(egui::RichText::new(status).font(theme::light(20.0)).color(color));
    if let Some(c) = p.created {
        r.on_hover_text(trf!("В Steam с {}", "On Steam since {}", crate::socialwin::fmt_date(c)));
    }
    if !game.is_empty() {
        ui.add(egui::Label::new(egui::RichText::new(crate::richtext::fix(ui, &game)).size(15.0).color(color)).wrap());
    }
    if !page.bans.is_empty() {
        ui.add_space(8.0);
        ui.add(egui::Label::new(egui::RichText::new(&page.bans).size(13.0).color(Color32::from_rgb(169, 72, 71))).wrap());
    }
    ui.add_space(26.0);
    let Some(x) = x else { return };
    let mut plain_rows = false;
    for (label, total, href) in x.counts.iter().filter(|(_, t, href)| !t.is_empty() || count_section(href) == "inventory") {
        let section = count_section(href);
        if matches!(section, "groups" | "friends") && plain_rows {
            ui.add_space(26.0);
        }
        counter(ui, label, total, href, act);
        // Pictures under a counter: awards and badges.
        let icons: &[String] = match section {
            "awards" => &page.awards,
            "badges" => &page.badges,
            _ => &[],
        };
        plain_rows = icons.is_empty();
        if !icons.is_empty() {
            let size = ((ui.available_width() + 16.0) / 4.0 - 16.0).min(54.0).floor();
            let (r, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), size + 6.0), egui::Sense::click());
            for (n, i) in icons.iter().take(4).enumerate() {
                egui::Image::new(i.as_str()).paint_quiet(ui, egui::Rect::from_min_size(r.min + egui::vec2(n as f32 * (size + 16.0), 3.0), egui::vec2(size, size)));
            }
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                *act = Some(Act::Count(href.clone()));
            }
            if section == "badges" {
                ui.add_space(26.0);
            }
        }
        // The first groups and friends under their counters, as in Steam.
        if section == "groups" {
            for (n, g) in x.groups.iter().filter(|g| !g.name.is_empty()).take(3).enumerate() {
                group_row(ui, g, n == 0, act);
            }
            plain_rows = true;
        }
        if section == "friends" {
            ui.add_space(4.0);
            for f in &page.friends {
                friend_row(ui, f, act);
            }
        }
    }
    if !x.counts.iter().any(|c| count_section(&c.2) == "friends") {
        for f in &page.friends {
            friend_row(ui, f, act);
        }
    }
    ui.add_space(24.0);
}

fn status_of(p: &steam::steam_client::UserProfile) -> (&'static str, Color32, String) {
    match (p.persona_state, &p.game_name) {
        (_, Some(g)) if !g.is_empty() => (tr!("В игре", "Currently In-Game"), theme::IN_GAME, g.clone()),
        (Some(0) | None, _) => (tr!("Не в сети", "Currently Offline"), theme::OFFLINE, String::new()),
        _ => (tr!("В сети", "Currently Online"), theme::ONLINE, String::new()),
    }
}

/// A group under the "Groups" counter: its avatar, the name, the number of members.
fn group_row(ui: &mut egui::Ui, g: &crate::profile_extra::Group, main: bool, act: &mut Option<Act>) {
    let (size, gap) = if main { (64.0, 16.0) } else { (32.0, 10.0) };
    let (r, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), if main { 82.0 } else { 37.0 }), egui::Sense::click());
    let a = egui::Rect::from_min_size(r.min, egui::vec2(size, size));
    ui.painter().rect_filled(a, 0.0, Color32::from_black_alpha(80));
    if !g.avatar.is_empty() {
        let url = if main { g.avatar.replace("_medium.", "_full.") } else { g.avatar.clone() };
        egui::Image::new(url).paint_quiet(ui, a);
    }
    let left = a.right() + gap;
    let name = cut(ui, &g.name, plain(13.5), if resp.hovered() { Color32::WHITE } else { Color32::from_rgb(230, 230, 230) }, r.right() - left);
    let members = cut(ui, &trf!("Участников: {}", "{} members", crate::store::group_digits(g.members)), plain(13.0), DULL, r.right() - left);
    let y = a.center().y - (name.size().y + members.size().y) / 2.0;
    let below = y + name.size().y;
    ui.painter().galley(egui::pos2(left, y), name, Color32::WHITE);
    if g.members > 0 {
        ui.painter().galley(egui::pos2(left, below), members, DULL);
    }
    if !g.url.is_empty() && resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
        *act = Some(Act::Link(g.url.clone()));
    }
}

fn friend_row(ui: &mut egui::Ui, f: &crate::profile_extra::PageFriend, act: &mut Option<Act>) {
    let (r, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 48.0), egui::Sense::click());
    let row = r.with_max_y(r.bottom() - 4.0);
    if resp.hovered() {
        ui.painter().rect_filled(row, 2.0, Color32::from_white_alpha(20));
    }
    let c = if f.in_game { theme::IN_GAME } else if f.online { theme::ONLINE } else { theme::OFFLINE };
    let a = egui::Rect::from_min_size(row.min + egui::vec2(4.0, 4.0), egui::vec2(36.0, 36.0));
    ui.painter().rect_filled(a, 0.0, c);
    if !f.avatar.is_empty() {
        let pic = a.shrink(2.0);
        crate::looks::face(ui, pic, f.steamid, &f.avatar);
        crate::looks::frame(ui, pic, f.steamid);
    }
    let mut right = row.right() - 8.0;
    if let Some(l) = f.level {
        right -= 38.0;
        crate::levels::paint(ui, egui::Rect::from_center_size(egui::pos2(row.right() - 26.0, row.center().y), egui::vec2(32.0, 32.0)), l);
    }
    let left = a.right() + 7.0;
    ui.painter().galley(egui::pos2(left, a.top() + 1.0), cut(ui, &f.name, plain(12.5), c, right - left), c);
    ui.painter().galley(egui::pos2(left, a.top() + 18.0), cut(ui, &f.status, plain(11.5), c, right - left), c);
    if f.steamid != 0 && resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
        *act = Some(Act::Person(f.steamid));
    }
}

/// A button in the colours of the profile's theme.
fn themed(ui: &mut egui::Ui, l: &Look) {
    let w = &mut ui.visuals_mut().widgets;
    for (s, fill) in [(&mut w.inactive, l.button), (&mut w.hovered, l.hover), (&mut w.active, l.hover), (&mut w.open, l.hover)] {
        s.weak_bg_fill = fill;
        s.bg_fill = fill;
        s.bg_stroke = egui::Stroke::NONE;
        s.fg_stroke.color = if fill == l.hover { Color32::WHITE } else { Color32::LIGHT_GRAY };
        s.rounding = 2.0.into();
        s.expansion = 0.0;
    }
    ui.spacing_mut().button_padding = egui::vec2(11.0, 6.0);
    ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
}

/// The background at its own size (1920 points wide) at the top of the page, moving with it; black under it.
fn background(ui: &egui::Ui, view: egui::Rect, top: f32, x: &ProfileExtra) {
    let Some(still) = &x.background else { return };
    let w = view.width().max(1920.0);
    let place = |h: f32| egui::Rect::from_min_size(egui::pos2(view.center().x - w / 2.0, top), egui::vec2(w, h));
    // Videos are 1920 by 1080.
    let mut r = place(w * 9.0 / 16.0);
    if !(ui.is_rect_visible(r) && crate::looks::video(ui, "profile", r, x.background_movie.as_deref().unwrap_or_default())) {
        let img = egui::Image::new(crate::imgload::sized(still, 1920));
        let Some(s) = img.load_for_size(ui.ctx(), r.size()).ok().and_then(|p| p.size()).filter(|s| s.x > 0.0 && s.y > 0.0) else { return };
        r = place(w * s.y / s.x);
        img.paint_quiet(ui, r);
    }
    theme::vgradient_rect(ui.painter(), r.with_min_y(r.bottom() - 160.0).expand2(egui::vec2(0.0, 1.0)), Color32::TRANSPARENT, Color32::BLACK);
}

impl LauncherApp {
    pub(crate) fn profile_contents(&mut self, ui: &mut egui::Ui, net: &NetState) {
        let Some(id) = self.social_ui.profile else {
            if let Some(me) = net.my_id {
                self.open_profile(me, net);
            }
            return;
        };
        let ctx = ui.ctx().clone();
        let p = match net.profiles.get(&id) {
            None => {
                crate::spin::spinner(ui);
                return;
            }
            Some(Err(e)) => {
                theme::empty(ui, theme::icon_person, tr!("Профиль не загрузился", "The profile did not load"), e);
                return;
            }
            Some(Ok(p)) => p.clone(),
        };
        let is_friend = net.roster.read().unwrap().get(&id).is_some_and(|f| f.relationship == 3);
        let is_me = net.my_id == Some(id);
        let mut act: Option<Act> = None;
        let extra = net.profile_extra.get(&id).and_then(|r| r.as_ref().ok()).cloned();
        let name = p.persona_name.clone().unwrap_or_else(crate::social::unknown_name);
        let page = extra.as_ref().map(|x| x.page.clone()).unwrap_or_default();
        let l = look(&page.theme);

        let view = ui.available_rect_before_wrap();
        // Without a background of their own the page is the usual dark one of Steam.
        ui.painter().rect_filled(view, 0.0, if extra.as_ref().is_some_and(|x| x.background.is_some()) { Color32::BLACK } else { Color32::from_rgb(27, 40, 56) });
        egui::ScrollArea::vertical().id_salt(("profile", id)).auto_shrink([false, false]).show(ui, |ui| {
            if let Some(x) = &extra {
                background(ui, view, ui.cursor().min.y, x);
            }
            let narrow = ui.available_width() < 700.0;
            theme::centered(ui, ui.available_width().min(PAGE), |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                let w = ui.available_width();
                let right_w = if w >= PAGE - 60.0 { RIGHT } else { (w * 0.3).clamp(178.0, RIGHT).floor() };
                let start = ui.cursor().min;
                let area = egui::Rect::from_min_size(egui::pos2(start.x, view.top()), egui::vec2(w, view.height()));
                let painter = ui.painter().with_clip_rect(area.intersect(ui.clip_rect()));
                let back = painter.add(egui::Shape::Noop);
                egui::Frame::none().inner_margin(egui::Margin { left: if narrow { GAP } else { 24.0 }, right: GAP, top: 24.0, bottom: 22.0 }).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    self.profile_head(ui, net, &l, &p, extra.as_ref(), &page, &name, (id, is_me, is_friend, narrow, right_w), &mut act);
                });
                let low = ui.cursor().min.y;
                egui::Frame::none().inner_margin(egui::Margin { left: GAP, right: GAP, top: 16.0, bottom: 64.0 }).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = GAP;
                        let left_w = ui.available_width() - right_w - GAP;
                        ui.vertical(|ui| {
                            ui.set_width(left_w);
                            ui.spacing_mut().item_spacing.x = 8.0;
                            if !p.is_public && !is_me && page.recent.is_empty() && extra.as_ref().is_some_and(|x| x.showcases.is_empty()) {
                                section(ui, &l, Some(tr!("Профиль скрыт", "This profile is private")), "", |ui| {
                                    ui.label(egui::RichText::new(tr!("Профиль скрыт настройками приватности.", "The profile is hidden by privacy settings.")).color(theme::TEXT2));
                                });
                            }
                            match &extra {
                                Some(x) => {
                                    for s in &x.showcases {
                                        showcase(ui, &l, s, &mut act);
                                    }
                                    recent(ui, &l, &page, is_me, &mut act);
                                    self.profile_comments(ui, &l, net, id, is_friend || is_me || p.is_public);
                                }
                                None if !net.profile_extra.contains_key(&id) => {
                                    crate::spin::spinner(ui);
                                }
                                None => {}
                            }
                        });
                        ui.vertical(|ui| {
                            ui.set_width(right_w);
                            egui::Frame::none().fill(SHADE).rounding(3.0).inner_margin(egui::Margin::same(10.0)).show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.spacing_mut().item_spacing = egui::vec2(8.0, 0.0);
                                right_column(ui, &p, extra.as_ref(), &page, &mut act);
                            });
                        });
                    });
                });
                // The panel of the theme's colours reaches at least the bottom of the window.
                let bottom = ui.cursor().min.y.max(view.bottom());
                let head = egui::Rect::from_min_max(start, egui::pos2(start.x + w, low));
                let body = egui::Rect::from_min_max(egui::pos2(start.x, low), egui::pos2(start.x + w, bottom));
                painter.set(back, panel(head, body, &l));
            });
        });
        if let Some(a) = act {
            self.profile_act(a, id, is_me, &name, &ctx, net);
        }
    }

    /// Comments: the bar with their number and the page numbers, the thread under it.
    fn profile_comments(&mut self, ui: &mut egui::Ui, l: &Look, net: &NetState, id: u64, can_write: bool) {
        use crate::comments;
        let key = comments::Key::profile(id);
        let st = &mut self.social_ui.comments;
        let mut cmds = Vec::new();
        ui.add_space(40.0);
        egui::Frame::none().fill(SHADE).rounding(3.0).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 0.0;
            let total = net.threads.get(&key).and_then(|t| t.as_ref().ok()).map_or(0, |t| t.total);
            let many = total > key.per_page();
            let r = bar(ui, l, if many { 72.0 } else { 40.0 });
            let title = ui.painter().layout_no_wrap(tr!("Комментарии", "Comments").to_string(), plain(16.0), Color32::WHITE);
            ui.painter().galley(egui::pos2(r.left() + 10.0, r.top() + 20.0 - title.size().y / 2.0), title, Color32::WHITE);
            if many {
                let row = egui::Rect::from_min_max(egui::pos2(r.left() + 10.0, r.top() + 38.0), egui::pos2(r.right() - 10.0, r.bottom() - 8.0));
                ui.painter().text(row.left_center(), egui::Align2::LEFT_CENTER, trf!("Всего: {}", "{} comments", crate::store::group_digits(total.into())), plain(12.5), Color32::from_rgb(235, 235, 235));
                let mut c = ui.new_child(egui::UiBuilder::new().max_rect(row.with_min_x(row.left() + 90.0)));
                comments::pages(&mut c, key, st, net, egui::Align::Max, &mut cmds);
            }
            egui::Frame::none().inner_margin(egui::Margin { left: 11.0, right: 10.0, top: 20.0, bottom: 14.0 }).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 8.0;
                comments::show_under(ui, key, can_write, st, net, &mut cmds);
            });
        });
        for c in cmds {
            let _ = self.tx.send(c);
        }
    }

    /// The head: the avatar in its frame, the name, about; the level, the favorite badge and the buttons.
    #[allow(clippy::too_many_arguments)]
    fn profile_head(
        &mut self,
        ui: &mut egui::Ui,
        net: &NetState,
        l: &Look,
        p: &steam::steam_client::UserProfile,
        extra: Option<&ProfileExtra>,
        page: &PageInfo,
        name: &str,
        (id, is_me, is_friend, narrow, right_w): (u64, bool, bool, bool, f32),
        act: &mut Option<Act>,
    ) {
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            let size = if narrow { 112.0 } else { 168.0 };
            let (r, _) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::hover());
            let pic = r.shrink(2.0);
            ui.painter().rect_filled(r, 0.0, status_of(p).1.gamma_multiply(0.8));
            ui.painter().rect_filled(pic, 0.0, theme::CARD());
            let moving = extra.and_then(|x| x.animated_avatar.as_deref());
            if !moving.is_some_and(|a| crate::anim::paint(ui, a, pic)) {
                if let Some(a) = &p.avatar_url {
                    egui::Image::new(a.as_str()).paint_quiet(ui, pic);
                } else if let Some(a) = moving {
                    egui::Image::new(crate::imgload::still(a)).paint_quiet(ui, pic);
                }
            }
            crate::looks::frame_url(ui, pic, extra.and_then(|x| x.frame.as_deref()).unwrap_or_default());
            ui.add_space(if narrow { 20.0 } else { 36.0 });
            ui.vertical(|ui| {
                ui.set_width((ui.available_width() - right_w - GAP).max(120.0));
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.add_space(3.0);
                ui.add(egui::Label::new(egui::RichText::new(crate::richtext::fix(ui, name)).font(theme::light(24.0)).color(Color32::WHITE)).wrap());
                ui.add_space(5.0);
                // The page of the person says more than the client's answer; the latter comes sooner.
                let real = if page.real_name.is_empty() { p.real_name.clone().unwrap_or_default() } else { page.real_name.clone() };
                let place = if page.place.is_empty() { p.location.clone().unwrap_or_default() } else { page.place.clone() };
                if !real.trim().is_empty() || !place.trim().is_empty() {
                    ui.horizontal_wrapped(|ui| {
                        let words = |ui: &mut egui::Ui, t: &str| ui.label(egui::RichText::new(crate::richtext::fix(ui, t)).size(13.0).color(Color32::from_rgb(196, 196, 196)));
                        if !real.trim().is_empty() {
                            words(ui, real.trim());
                            ui.add_space(12.0);
                        }
                        if !place.trim().is_empty() {
                            if !page.flag.is_empty() {
                                let (r, _) = ui.allocate_exact_size(egui::vec2(20.0, 16.0), egui::Sense::hover());
                                egui::Image::new(page.flag.as_str()).paint_quiet(ui, egui::Rect::from_center_size(r.center() - egui::vec2(2.0, 0.0), egui::vec2(16.0, 11.0)));
                            }
                            words(ui, place.trim());
                        }
                    });
                }
                self.profile_about(ui, id, p, page);
            });
            ui.add_space(GAP);
            ui.vertical(|ui| {
                ui.set_width(right_w);
                ui.spacing_mut().item_spacing = egui::vec2(8.0, 8.0);
                if let Some(level) = extra.and_then(|x| x.level) {
                    let r = ui.horizontal(|ui| {
                        ui.label(egui::RichText::new(tr!("Уровень", "Level")).font(theme::light(24.0)).color(Color32::WHITE));
                        crate::levels::badge(ui, level, 32.0);
                    });
                    if ui.interact(r.response.rect, ui.id().with("level"), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tr!("Значки", "Badges")).clicked() {
                        *act = Some(Act::Section(crate::person::Tab::Badges));
                    }
                    ui.add_space(3.0);
                }
                if let Some((icon, bname, xp)) = &page.fav_badge {
                    let (r, resp) = ui.allocate_exact_size(egui::vec2(right_w, 70.0), egui::Sense::click());
                    ui.painter().rect_filled(r, 3.0, SHADE);
                    let i = egui::Rect::from_min_size(r.min + egui::vec2(8.0, 8.0), egui::vec2(54.0, 54.0));
                    egui::Image::new(icon.as_str()).paint_quiet(ui, i);
                    let (a, b) = (cut(ui, bname, plain(12.5), Color32::WHITE, r.right() - i.right() - 16.0), cut(ui, xp, plain(12.5), Color32::from_rgb(235, 235, 235), r.right() - i.right() - 16.0));
                    let y = r.center().y - (a.size().y + b.size().y) / 2.0;
                    let low = y + a.size().y;
                    ui.painter().galley(egui::pos2(i.right() + 8.0, y), a, Color32::WHITE);
                    ui.painter().galley(egui::pos2(i.right() + 8.0, low), b, Color32::WHITE);
                    if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        *act = Some(Act::Section(crate::person::Tab::Badges));
                    }
                }
                ui.scope(|ui| {
                    themed(ui, l);
                    ui.spacing_mut().item_spacing = egui::vec2(4.0, 4.0);
                    ui.horizontal_wrapped(|ui| self.profile_buttons(ui, net, (id, is_me, is_friend), act));
                });
            });
        });
    }

    /// What the person wrote about themself: three lines, all of it after a click.
    fn profile_about(&mut self, ui: &mut egui::Ui, id: u64, p: &steam::steam_client::UserProfile, page: &PageInfo) {
        let about = if !page.about.is_empty() { page.about.clone() } else { p.summary.as_deref().map(crate::webtext::parse).unwrap_or_default() };
        if about.is_empty() {
            return;
        }
        ui.add_space(16.0);
        let key = egui::Id::new(("profile_about", id));
        let open: bool = ui.data(|d| d.get_temp(key)).unwrap_or(false);
        let top = ui.cursor().min;
        let w = ui.available_width();
        let limit = if open { f32::INFINITY } else { 54.5 };
        let mut c = ui.new_child(egui::UiBuilder::new().max_rect(egui::Rect::from_min_size(top, egui::vec2(w, 10000.0))));
        c.set_clip_rect(ui.clip_rect().intersect(egui::Rect::from_min_size(top, egui::vec2(w, limit))));
        crate::webtext::show(&mut c, &about, 13.0, Color32::from_rgb(196, 196, 196));
        let all = c.min_rect().height();
        ui.allocate_space(egui::vec2(w, all.min(limit)));
        if all > 54.5 {
            ui.add_space(6.0);
            if link(ui, if open { tr!("Свернуть", "View less") } else { tr!("Подробнее", "View more info") }, 13.0) {
                ui.data_mut(|d| d.insert_temp(key, !open));
            }
        }
    }

    fn profile_buttons(&mut self, ui: &mut egui::Ui, net: &NetState, (id, is_me, is_friend): (u64, bool, bool), act: &mut Option<Act>) {
        if is_me {
            if ui.button(tr!("Редактировать профиль", "Edit Profile")).clicked() {
                *act = Some(Act::Edit);
            }
            return;
        }
        if is_friend {
            if ui.button(tr!("Сообщение...", "Message...")).clicked() {
                *act = Some(Act::Chat);
            }
        } else if ui.button(tr!("Добавить в друзья", "Add Friend")).clicked() {
            *act = Some(Act::AddFriend);
        }
        ui.menu_button(tr!("Еще...", "More..."), |ui| {
            theme::menu_style(ui);
            let mut item = |ui: &mut egui::Ui, text: &str, a: Act| {
                if ui.button(text).clicked() {
                    *act = Some(a);
                    ui.close_menu();
                }
            };
            item(ui, tr!("Список желаемого", "Wishlist"), Act::Wishlist);
            item(ui, tr!("Обзоры", "Reviews"), Act::Section(crate::person::Tab::Reviews));
            item(ui, tr!("Скопировать адрес профиля", "Copy Page URL"), Act::Copy(format!("https://steamcommunity.com/profiles/{id}")));
            item(ui, tr!("Скопировать код друга", "Copy the friend code"), Act::Copy(id.saturating_sub(social::STEAMID64_BASE).to_string()));
            if crate::exp::button(ui, tr!("Наградить...", "Award...")).on_hover_text(tr!("Наградить профиль очками Steam", "Award the profile with Steam Points")).clicked() {
                *act = Some(Act::Award);
                ui.close_menu();
            }
            theme::menu_sep(ui);
            // Blocked: by Steam (1 - blocked, 5/6 - ignored) or in this session.
            let rel = net.roster.read().unwrap().get(&id).map(|f| f.relationship).unwrap_or(0);
            let blocked = net.blocked.contains(&id) || matches!(rel, 1 | 5 | 6);
            if crate::exp::button(ui, if blocked { tr!("Разблокировать...", "Unblock...") } else { tr!("Заблокировать...", "Block...") }).clicked() {
                *act = Some(Act::Block(!blocked));
                ui.close_menu();
            }
        });
    }

    fn profile_act(&mut self, a: Act, id: u64, is_me: bool, name: &str, ctx: &egui::Context, net: &NetState) {
        use crate::person::Tab;
        match a {
            Act::Chat => self.open_chat(ctx, id, name.to_string(), net),
            Act::Wishlist => self.open_friend_wishlist(id, name.to_string()),
            Act::Recent => {
                // Own library, recently played on top.
                self.close_extras(crate::View::Library);
                self.view = crate::View::Library;
                self.lib_page = None;
                self.settings.sort = crate::settings::Sort::LastPlayed;
            }
            Act::Copy(what) => {
                ctx.copy_text(what);
                crate::popup::push(crate::popup::Kind::Info, tr!("Профиль", "Profile"), tr!("Скопировано.", "Copied.").to_string());
            }
            Act::Link(u) => crate::storewin::ask(UiReq::Link(u)),
            Act::Edit => self.open_profile_edit(),
            Act::Person(sid) => self.open_profile(sid, net),
            Act::AddFriend => {
                let _ = self.tx.send(Cmd::Social(SocialCmd::AddFriend(id)));
            }
            Act::Award => {
                self.net.lock().unwrap().action_msg = None;
                self.social_ui.award = Some((3, id.to_string(), tr!("этот профиль", "this profile").into()));
            }
            Act::Block(on) => self.social_ui.confirm_block = Some((id, on)),
            Act::Section(Tab::Inventory) if is_me => self.open_inventory(false),
            Act::Section(Tab::Badges) if is_me => self.open_badges(),
            Act::Section(t) => self.open_person(id, name.to_string(), t),
            Act::Count(href) => match count_section(&href) {
                "badges" if is_me => self.open_badges(),
                "inventory" if is_me => self.open_inventory(false),
                "friends" if is_me => self.open_friends_page(0),
                "games" if is_me => {
                    self.close_extras(crate::View::Library);
                    self.view = crate::View::Library;
                    self.lib_page = None;
                }
                "games" => {
                    // Someone's games inside the program: with hours and the ones you share.
                    if !net.user_games.contains_key(&id) {
                        let _ = self.tx.send(Cmd::UserGames(id));
                    }
                    self.social_ui.user_games = Some((id, name.to_string()));
                }
                "screenshots" if is_me => self.open_shots(None),
                "screenshots" => self.open_friend_shots(id, name.to_string()),
                s => match Tab::from_section(s) {
                    Some(t) => self.open_person(id, name.to_string(), t),
                    None => crate::storewin::ask(UiReq::Link(href)),
                },
            },
        }
    }
}
