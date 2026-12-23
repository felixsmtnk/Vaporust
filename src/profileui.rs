//! A person's profile page, as on Steam: their background over the whole page, their colour theme,
//! showcases, recent activity with achievements, comments; status, counters and friends on the right.

use crate::net::{Cmd, NetState};
use crate::theme::QuietImage;
use crate::profile_extra::{Kind, PageInfo, Pic, ProfileExtra, Progress, Showcase};
use crate::social::{self, SocialCmd};
use crate::storewin::UiReq;
use crate::theme;
use crate::LauncherApp;
use eframe::egui::{self, Color32};

/// Colours of a profile theme (from Steam's profile styles).
#[derive(Clone, Copy)]
struct Look {
    left: Color32,
    right: Color32,
    back: Color32,
    head_left: Color32,
    head: Color32,
    button: Color32,
}

type Rgba = [u8; 4];
/// Name, the left and right tints, the backing, the showcase header (left, right), the button.
const THEMES: &[(&str, Rgba, Rgba, Rgba, Rgba, Rgba, Rgba)] = &[
    ("Default", [50, 255, 193, 26], [109, 38, 44, 77], [34, 35, 48, 237], [115, 173, 184, 63], [43, 45, 68, 237], [43, 52, 68, 255]),
    ("Cosmic", [9, 243, 99, 63], [248, 70, 180, 77], [46, 13, 36, 237], [20, 60, 68, 237], [57, 24, 61, 237], [90, 40, 92, 255]),
    ("Summer", [9, 243, 153, 63], [252, 197, 16, 77], [51, 27, 16, 237], [33, 78, 76, 237], [70, 53, 31, 237], [95, 76, 39, 255]),
    ("Midnight", [12, 85, 241, 94], [51, 54, 253, 59], [10, 14, 32, 237], [20, 33, 68, 237], [34, 32, 61, 237], [38, 36, 68, 255]),
    ("DarkMode", [51, 51, 51, 94], [49, 49, 49, 59], [24, 24, 24, 237], [0, 0, 0, 128], [0, 0, 0, 128], [0, 0, 0, 128]),
    ("Steel", [86, 120, 134, 94], [70, 106, 128, 59], [41, 46, 51, 237], [68, 83, 93, 237], [55, 62, 76, 237], [66, 76, 92, 255]),
    ("PinkTeal", [137, 30, 67, 255], [139, 29, 68, 255], [0, 255, 255, 38], [42, 117, 122, 255], [42, 117, 122, 255], [42, 117, 122, 255]),
    ("MutedRed", [163, 53, 53, 94], [142, 40, 40, 59], [96, 17, 2, 77], [182, 27, 23, 89], [49, 9, 9, 207], [58, 13, 10, 255]),
    ("SteamGreen", [71, 78, 52, 255], [0, 0, 0, 0], [53, 58, 39, 255], [83, 92, 60, 255], [62, 69, 44, 255], [73, 82, 53, 255]),
    ("BlueRed", [12, 230, 241, 94], [253, 56, 51, 59], [10, 25, 32, 77], [27, 113, 132, 237], [64, 23, 23, 128], [45, 93, 111, 255]),
    ("GoldBurgundy", [97, 75, 37, 255], [253, 219, 51, 59], [39, 27, 16, 128], [120, 92, 20, 176], [53, 28, 22, 194], [57, 38, 25, 255]),
    ("VibrantBlue", [47, 137, 188, 255], [0, 0, 0, 0], [0, 0, 0, 0], [39, 106, 141, 255], [19, 57, 95, 255], [25, 70, 107, 255]),
    ("GoldenProfileDebut", [213, 172, 81, 158], [156, 66, 17, 46], [61, 47, 20, 153], [155, 122, 54, 230], [95, 72, 33, 209], [125, 98, 44, 255]),
    ("MutedBlue", [115, 124, 147, 255], [0, 0, 0, 0], [0, 0, 0, 0], [69, 79, 108, 191], [30, 44, 66, 138], [44, 55, 74, 255]),
    ("Gold", [128, 94, 36, 255], [197, 164, 79, 186], [116, 93, 44, 163], [120, 95, 31, 176], [185, 145, 76, 194], [145, 116, 66, 255]),
    ("BurntOrange", [251, 250, 251, 122], [136, 66, 8, 168], [47, 24, 6, 166], [168, 99, 5, 171], [48, 12, 5, 224], [50, 15, 7, 255]),
    ("FlatGrey", [59, 62, 65, 0], [0, 0, 0, 0], [59, 62, 65, 255], [105, 110, 113, 255], [105, 110, 113, 255], [105, 110, 113, 255]),
    ("GreenSlime", [98, 145, 152, 87], [254, 249, 156, 77], [35, 58, 26, 148], [113, 141, 46, 255], [27, 38, 18, 255], [33, 45, 20, 255]),
    ("Ghost", [3, 3, 4, 117], [82, 64, 83, 133], [93, 123, 137, 82], [93, 123, 136, 255], [69, 32, 46, 255], [93, 122, 135, 255]),
    ("ColorNightmare", [243, 106, 9, 64], [58, 183, 180, 130], [0, 0, 0, 128], [198, 96, 50, 255], [57, 144, 152, 156], [45, 114, 123, 255]),
    ("Murugiah", [84, 75, 158, 255], [84, 75, 158, 255], [84, 75, 158, 255], [11, 160, 232, 255], [11, 160, 232, 255], [225, 69, 40, 255]),
    ("Winter2021", [157, 204, 199, 89], [87, 136, 137, 36], [22, 77, 81, 224], [207, 132, 36, 255], [184, 99, 69, 255], [184, 99, 69, 255]),
    ("Lunar2022", [239, 65, 12, 255], [232, 63, 12, 199], [58, 44, 122, 212], [234, 101, 69, 255], [86, 62, 173, 255], [86, 62, 173, 255]),
];

fn look(name: &str) -> Look {
    let t = THEMES.iter().find(|t| t.0 == name).unwrap_or(&THEMES[0]);
    // The browser multiplies by alpha as is; egui's own conversion makes faint tints far too bright.
    let c = |v: Rgba| {
        let m = |x: u8| (x as u32 * v[3] as u32 / 255) as u8;
        Color32::from_rgba_premultiplied(m(v[0]), m(v[1]), m(v[2]), v[3])
    };
    // Tints lie over the backing: strong ones would hide the text, so they are kept soft.
    let tint = |v: Rgba| c([v[0], v[1], v[2], v[3].min(90)]);
    let back = if t.3[3] < 120 { c([t.3[0] / 3, t.3[1] / 3, t.3[2] / 3, 205]) } else { c([t.3[0], t.3[1], t.3[2], t.3[3].min(225)]) };
    Look { left: tint(t.1), right: tint(t.2), back, head_left: c(t.4), head: c(t.5), button: Color32::from_rgb(t.6[0], t.6[1], t.6[2]) }
}

/// A small picture of a profile theme for choosing it.
pub fn theme_sample(ui: &egui::Ui, r: egui::Rect, name: &str) {
    let l = look(name);
    let p = ui.painter().with_clip_rect(r);
    p.rect_filled(r, 1.0, theme::BG());
    p.rect_filled(r, 1.0, l.back);
    theme::gradient_rect(&p, r, l.left, l.right);
    let y = r.top() + r.height() * 0.42;
    p.rect_filled(egui::Rect::from_min_size(r.min + egui::vec2(8.0, 8.0), egui::vec2(20.0, 20.0)), 1.0, l.button);
    p.rect_filled(egui::Rect::from_min_max(egui::pos2(r.left() + 8.0, y), egui::pos2(r.left() + r.width() * 0.64, y + 9.0)), 0.0, l.head);
    for k in 0..2 {
        let t = y + 14.0 + k as f32 * 13.0;
        p.rect_filled(egui::Rect::from_min_max(egui::pos2(r.left() + 8.0, t), egui::pos2(r.left() + r.width() * 0.64, t + 9.0)), 0.0, egui::Color32::from_black_alpha(70));
        p.rect_filled(egui::Rect::from_min_max(egui::pos2(r.left() + r.width() * 0.7, t), egui::pos2(r.right() - 8.0, t + 4.0)), 0.0, l.button);
    }
}

enum Act {
    Chat,
    Wishlist,
    MyWishlist,
    /// Own recently played games (library).
    Recent,
    Edit,
    /// A Steam address: opened by its own page of the program when there is one.
    Link(String),
    Group(String),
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

/// A colour changing from left to right.
fn band(p: &egui::Painter, r: egui::Rect, a: Color32, b: Color32) {
    theme::gradient_rect(p, r, a, b);
}

/// A showcase: the title over the theme's bar, the content in a dark box under it.
fn section(ui: &mut egui::Ui, l: &Look, title: &str, right: &str, add: impl FnOnce(&mut egui::Ui)) {
    ui.spacing_mut().item_spacing.y = 0.0;
    let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 30.0), egui::Sense::hover());
    band(ui.painter(), r, l.head_left, l.head);
    let p = ui.painter_at(r);
    let right_g = p.layout_no_wrap(right.to_string(), egui::FontId::proportional(12.5), theme::TEXT2);
    let mut job = egui::text::LayoutJob::simple_singleline(crate::richtext::fix(ui, title), egui::FontId::proportional(14.0), Color32::WHITE);
    job.wrap = egui::text::TextWrapping::truncate_at_width((r.width() - right_g.size().x - 36.0).max(40.0));
    let g = p.layout_job(job);
    p.galley(egui::pos2(r.left() + 12.0, r.center().y - g.size().y / 2.0), g, Color32::WHITE);
    p.galley(egui::pos2(r.right() - 12.0 - right_g.size().x, r.center().y - right_g.size().y / 2.0), right_g, theme::TEXT2);
    egui::Frame::none().fill(Color32::from_black_alpha(75)).inner_margin(egui::Margin::same(10.0)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 6.0;
        add(ui);
    });
    ui.add_space(14.0);
}

/// Large numbers with captions ("148 / Games").
fn stats(ui: &mut egui::Ui, list: &[(String, String)]) {
    if list.is_empty() {
        return;
    }
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(28.0, 6.0);
        for (value, label) in list {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.add(egui::Label::new(egui::RichText::new(value).size(23.0).color(Color32::WHITE)).extend());
                ui.add(egui::Label::new(egui::RichText::new(label).size(12.0).color(theme::WEAK)).extend());
            });
        }
    });
}

/// Achievements of a game: the line, the bar, the last pictures and "+N".
fn progress(ui: &mut egui::Ui, g: &Progress) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 5.0;
        let icons_w = (g.icons.len() as f32 + if g.more.is_empty() { 0.0 } else { 1.0 }) * 37.0;
        let bar_w = (ui.available_width() - icons_w - 8.0).max(90.0);
        ui.vertical(|ui| {
            ui.set_width(bar_w);
            ui.spacing_mut().item_spacing.y = 4.0;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                ui.add(egui::Label::new(egui::RichText::new(&g.text).size(12.0).color(theme::TEXT)).truncate());
                if !g.rare.is_empty() && ui.available_width() > 60.0 {
                    ui.add(egui::Label::new(egui::RichText::new(&g.rare).size(12.0).color(theme::WARN)).truncate());
                }
            });
            let (r, _) = ui.allocate_exact_size(egui::vec2(bar_w, 7.0), egui::Sense::hover());
            ui.painter().rect_filled(r, 3.5, Color32::from_black_alpha(110));
            let k = g.done as f32 / g.total.max(1) as f32;
            let c = if g.done >= g.total && g.total > 0 { theme::WARN } else { theme::ACCENT() };
            ui.painter().rect_filled(r.with_max_x(r.left() + r.width() * k.min(1.0)), 3.5, c);
        });
        for (url, name) in &g.icons {
            let (r, resp) = ui.allocate_exact_size(egui::vec2(32.0, 32.0), egui::Sense::hover());
            egui::Image::new(url.as_str()).rounding(2.0).paint_quiet(ui, r);
            if !name.is_empty() {
                resp.on_hover_text(name);
            }
        }
        if !g.more.is_empty() {
            let (r, _) = ui.allocate_exact_size(egui::vec2(32.0, 32.0), egui::Sense::hover());
            ui.painter().rect_filled(r, 2.0, Color32::from_black_alpha(90));
            ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, &g.more, egui::FontId::proportional(12.0), theme::TEXT2);
        }
    });
}

/// A picture that opens what it points to; a light edge on hover.
fn picture(ui: &mut egui::Ui, size: egui::Vec2, pic: &Pic, act: &mut Option<Act>) -> egui::Rect {
    let (r, resp) = ui.allocate_exact_size(size, egui::Sense::click());
    ui.painter().rect_filled(r, 0.0, Color32::from_black_alpha(80));
    egui::Image::new(pic.url.as_str()).paint_quiet(ui, r);
    if let Some(h) = &pic.href {
        if resp.hovered() {
            ui.painter().rect_stroke(r, 0.0, egui::Stroke::new(1.5_f32, theme::LIGHT_BLUE));
        }
        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            *act = Some(Act::Link(h.clone()));
        }
    }
    r
}

/// Artwork and screenshots: one large picture and up to four small ones beside it.
fn art(ui: &mut egui::Ui, s: &Showcase) {
    // The address without the size asked for: the viewer shows the picture in full.
    let full: Vec<(String, String)> = s.images.iter().map(|p| (p.url.split('?').next().unwrap_or(&p.url).to_string(), p.caption.clone())).collect();
    let mut open = None;
    let tile = |ui: &mut egui::Ui, size: egui::Vec2, i: usize, px: u32, open: &mut Option<usize>| {
        let (r, resp) = ui.allocate_exact_size(size, egui::Sense::click());
        ui.painter().rect_filled(r, 0.0, Color32::from_black_alpha(80));
        crate::newsfeed::cover_image(ui, r, &crate::richtext::ugc_small(&full[i].0, px));
        if resp.hovered() {
            ui.painter().rect_stroke(r, 0.0, egui::Stroke::new(1.5_f32, theme::LIGHT_BLUE));
        }
        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            *open = Some(i);
        }
    };
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(8.0, 8.0);
        let w = ui.available_width();
        let small = s.images.len().saturating_sub(1).min(4);
        let side = if small > 0 { (w * 0.2).clamp(76.0, 150.0) } else { 0.0 };
        let big = w - side - if small > 0 { 8.0 } else { 0.0 };
        let h = big * 9.0 / 16.0;
        tile(ui, egui::vec2(big, h), 0, 640, &mut open);
        ui.vertical(|ui| {
            for i in 1..=small {
                tile(ui, egui::vec2(side, ((h - 8.0 * 3.0) / 4.0).max(30.0)), i, 256, &mut open);
            }
        });
    });
    if let Some(c) = s.images.first().map(|p| p.caption.as_str()).filter(|c| !c.is_empty()) {
        ui.label(egui::RichText::new(crate::richtext::fix(ui, c)).size(13.0).color(theme::TEXT2));
    }
    if let Some(i) = open {
        crate::viewer::open(ui.ctx(), full, i);
    }
}

fn showcase(ui: &mut egui::Ui, l: &Look, s: &Showcase, act: &mut Option<Act>) {
    section(ui, l, &s.title, "", |ui| {
        match s.kind {
            Kind::Favorite => {
                ui.horizontal_top(|ui| {
                    if let Some(p) = s.images.first() {
                        picture(ui, egui::vec2(184.0, 69.0), p, act);
                    }
                    ui.add_space(6.0);
                    ui.vertical(|ui| {
                        ui.add(egui::Label::new(egui::RichText::new(crate::richtext::fix(ui, &s.game)).font(theme::semibold(16.0)).color(Color32::WHITE)).truncate());
                        ui.add_space(2.0);
                        stats(ui, &s.stats);
                    });
                });
            }
            Kind::Games => {
                stats(ui, &s.stats);
                ui.add_space(2.0);
                let gap = 8.0;
                // Four in a row, as on Steam, when they are not too small.
                let cols = ((ui.available_width() + gap) / (108.0 + gap)).floor().clamp(2.0, 4.0);
                let w = (ui.available_width() + gap) / cols - gap;
                for line in s.images.chunks(cols as usize) {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = gap;
                        for p in line {
                            let ratio = if p.url.contains("/header") { 215.0 / 460.0 } else { 69.0 / 184.0 };
                            let r = picture(ui, egui::vec2(w, w * ratio), p, act);
                            if !p.caption.is_empty() {
                                let b = r.with_min_y(r.bottom() - 20.0);
                                ui.painter().rect_filled(b, 0.0, Color32::from_black_alpha(190));
                                ui.painter().text(b.left_center() + egui::vec2(8.0, 0.0), egui::Align2::LEFT_CENTER, &p.caption, egui::FontId::proportional(11.5), theme::TEXT);
                            }
                        }
                    });
                }
            }
            Kind::Items => {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
                    for p in &s.images {
                        let (r, resp) = ui.allocate_exact_size(egui::vec2(84.0, 84.0), egui::Sense::click());
                        let c = p.color.map_or(theme::BUTTON(), |c| Color32::from_rgb(c[0], c[1], c[2]));
                        ui.painter().rect_filled(r, 0.0, Color32::from_black_alpha(90));
                        egui::Image::new(p.url.as_str()).paint_quiet(ui, r.shrink(4.0));
                        ui.painter().rect_stroke(r.shrink(0.5), 0.0, egui::Stroke::new(1.0_f32, if resp.hovered() { theme::LIGHT_BLUE } else { c }));
                        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                            *act = Some(Act::Section(crate::person::Tab::Inventory));
                        }
                    }
                });
                stats(ui, &s.stats);
            }
            Kind::Art if !s.images.is_empty() => {
                art(ui, s);
                stats(ui, &s.stats);
            }
            Kind::Awards => {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(10.0, 8.0);
                    for p in &s.images {
                        let (r, _) = ui.allocate_exact_size(egui::vec2(60.0, 60.0), egui::Sense::hover());
                        egui::Image::new(p.url.as_str()).paint_quiet(ui, r);
                        if !p.caption.is_empty() && p.caption != "1" {
                            let g = ui.painter().layout_no_wrap(p.caption.clone(), theme::semibold(11.5), Color32::WHITE);
                            let b = egui::Rect::from_min_size(r.right_bottom() - egui::vec2(g.size().x + 10.0, 18.0), egui::vec2(g.size().x + 10.0, 18.0));
                            ui.painter().rect_filled(b, 9.0, Color32::from_black_alpha(200));
                            ui.painter().galley(b.min + egui::vec2(5.0, 1.0), g, Color32::WHITE);
                        }
                    }
                });
                stats(ui, &s.stats);
            }
            _ => {
                if !s.images.is_empty() {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
                        for p in &s.images {
                            // Badges and avatars are square, game pictures are wide.
                            let wide = p.url.contains("steam/apps/") || p.url.contains("steamusercontent");
                            let p = Pic { url: crate::richtext::ugc_small(&p.url, 400), ..p.clone() };
                            picture(ui, if wide { egui::vec2(150.0, 70.0) } else { egui::vec2(60.0, 60.0) }, &p, act);
                        }
                    });
                }
                if !s.text.is_empty() {
                    ui.add(egui::Label::new(egui::RichText::new(crate::richtext::fix(ui, &s.text)).size(13.0).color(theme::TEXT2)).wrap());
                }
                stats(ui, &s.stats);
            }
        }
        if let Some(g) = &s.progress {
            ui.add_space(4.0);
            progress(ui, g);
        }
    });
}

/// Recent activity: the picture of the game, hours and last played, the badge, achievements.
fn recent(ui: &mut egui::Ui, l: &Look, page: &PageInfo, is_me: bool, act: &mut Option<Act>) {
    if page.recent.is_empty() {
        return;
    }
    section(ui, l, tr!("Недавняя активность", "Recent activity"), &page.recent_total, |ui| {
        for g in &page.recent {
            egui::Frame::none().fill(Color32::from_black_alpha(70)).inner_margin(egui::Margin::same(8.0)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_top(|ui| {
                    let (ir, resp) = ui.allocate_exact_size(egui::vec2(160.0, 60.0), egui::Sense::click());
                    let url = if g.capsule.is_empty() { format!("https://cdn.akamai.steamstatic.com/steam/apps/{}/capsule_184x69.jpg", g.appid) } else { g.capsule.clone() };
                    theme::game_pic(ui, ir, &url, &g.name);
                    if resp.hovered() {
                        ui.painter().rect_stroke(ir, 0.0, egui::Stroke::new(1.5_f32, theme::LIGHT_BLUE));
                    }
                    if g.appid != 0 && resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        crate::storewin::ask(UiReq::Store(g.appid));
                    }
                    ui.add_space(4.0);
                    let details_w = 150.0;
                    ui.vertical(|ui| {
                        ui.set_width((ui.available_width() - details_w - 8.0).max(60.0));
                        ui.add_space(2.0);
                        ui.add(egui::Label::new(egui::RichText::new(crate::richtext::fix(ui, &g.name)).font(theme::semibold(14.5)).color(Color32::WHITE)).wrap());
                    });
                    ui.with_layout(egui::Layout::top_down(egui::Align::Max), |ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        for d in &g.details {
                            ui.label(egui::RichText::new(d).size(12.0).color(theme::WEAK));
                        }
                    });
                });
                if let Some((icon, name, xp)) = &g.badge {
                    ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(egui::vec2(30.0, 30.0), egui::Sense::hover());
                        egui::Image::new(icon.as_str()).paint_quiet(ui, r);
                        ui.label(egui::RichText::new(crate::richtext::fix(ui, name)).size(12.5).color(theme::TEXT2));
                        ui.label(egui::RichText::new(xp).size(12.0).color(theme::WEAK));
                    });
                }
                if let Some(p) = &g.progress {
                    progress(ui, p);
                }
            });
        }
        // The row gets a height of its own: a right-to-left layout takes all the height left on the page.
        ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), 22.0), egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 14.0;
            if theme::text_link(ui, tr!("Обзоры", "Reviews")).clicked() {
                *act = Some(Act::Section(crate::person::Tab::Reviews));
            }
            if theme::text_link(ui, tr!("Список желаемого", "Wishlist")).clicked() {
                *act = Some(if is_me { Act::MyWishlist } else { Act::Wishlist });
            }
            if theme::text_link(ui, tr!("Все недавно запущенные", "All recently played")).clicked() {
                *act = Some(if is_me { Act::Recent } else { Act::Count("x/id/x/games".into()) });
            }
        });
    });
}

/// The right column: status, bans, counters (with pictures of awards and badges), groups, friends.
fn right_column(ui: &mut egui::Ui, p: &steam::steam_client::UserProfile, x: Option<&ProfileExtra>, page: &PageInfo, id: u64, act: &mut Option<Act>) {
    let (status, color, game) = match (p.persona_state, &p.game_name) {
        (_, Some(g)) if !g.is_empty() => (tr!("В игре", "In-Game"), theme::IN_GAME, g.clone()),
        (Some(0) | None, _) => (tr!("Не в сети", "Offline"), theme::OFFLINE, String::new()),
        _ => (tr!("В сети", "Online"), theme::ONLINE, String::new()),
    };
    ui.label(egui::RichText::new(status).size(20.0).color(color));
    if !game.is_empty() {
        ui.add(egui::Label::new(egui::RichText::new(crate::richtext::fix(ui, &game)).size(14.0).color(color)).wrap());
    }
    if !page.bans.is_empty() {
        ui.add_space(4.0);
        ui.add(egui::Label::new(egui::RichText::new(&page.bans).size(12.0).color(theme::ERROR)).wrap());
    }
    ui.add_space(12.0);
    let Some(x) = x else { return };
    for (label, total, href) in x.counts.iter().filter(|(_, t, href)| !t.is_empty() || count_section(href) == "inventory") {
        let (r, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 26.0), egui::Sense::click());
        let c = if resp.hovered() { Color32::WHITE } else { theme::TEXT };
        let g = ui.painter().layout_no_wrap(label.clone(), egui::FontId::proportional(14.0), c);
        let w = g.size().x;
        ui.painter().galley(egui::pos2(r.left(), r.center().y - g.size().y / 2.0), g, c);
        ui.painter().text(egui::pos2(r.left() + w + 9.0, r.center().y - 1.0), egui::Align2::LEFT_CENTER, total, egui::FontId::proportional(19.0), theme::WEAK);
        let section = count_section(href);
        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            *act = Some(Act::Count(href.clone()));
        }
        // Pictures under a counter: awards and badges.
        let icons: &[String] = match section {
            "awards" => &page.awards,
            "badges" => &page.badges,
            _ => &[],
        };
        if !icons.is_empty() {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let size = ((ui.available_width() + 6.0) / 4.0 - 6.0).min(50.0);
                for i in icons.iter().take(4) {
                    let (r, _) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::hover());
                    egui::Image::new(i.as_str()).paint_quiet(ui, r);
                }
            });
        }
        // The first groups and friends under their counters, as in Steam.
        if section == "groups" {
            // The main group is larger, the others are small rows.
            for (n, g) in x.groups.iter().filter(|g| !g.name.is_empty()).take(4).enumerate() {
                group_row(ui, g, g.primary || n == 0, act);
            }
        }
        if section == "friends" {
            for f in &page.friends {
                friend_row(ui, f, act);
            }
        }
        ui.add_space(4.0);
    }
    if !x.counts.iter().any(|c| count_section(&c.2) == "friends") {
        for f in &page.friends {
            friend_row(ui, f, act);
        }
    }
    ui.add_space(10.0);
    if let Some(c) = p.created {
        ui.label(egui::RichText::new(trf!("В Steam с {}", "On Steam since {}", crate::socialwin::fmt_date(c))).size(12.0).color(theme::WEAK));
    }
    let code = id.saturating_sub(social::STEAMID64_BASE).to_string();
    let l = ui.add(egui::Label::new(egui::RichText::new(trf!("Код друга: {code}", "Friend code: {code}")).size(12.0).color(theme::WEAK)).sense(egui::Sense::click()));
    if l.on_hover_text(tr!("Щелкните, чтобы скопировать", "Click to copy")).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
        ui.ctx().copy_text(code);
    }
}

/// A group under the "Groups" counter: its avatar, the name, the number of members.
fn group_row(ui: &mut egui::Ui, g: &crate::profile_extra::Group, main: bool, act: &mut Option<Act>) {
    let size = if main { 48.0 } else { 32.0 };
    let (r, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), size + 6.0), egui::Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(r, 2.0, Color32::from_white_alpha(14));
    }
    let a = egui::Rect::from_min_size(r.min + egui::vec2(2.0, 3.0), egui::vec2(size, size));
    ui.painter().rect_filled(a, 2.0, Color32::from_black_alpha(80));
    if !g.avatar.is_empty() {
        egui::Image::new(g.avatar.as_str()).rounding(2.0).paint_quiet(ui, a);
    }
    let w = (r.right() - a.right() - 10.0).max(20.0);
    let mut job = egui::text::LayoutJob::simple_singleline(crate::richtext::fix(ui, &g.name), egui::FontId::proportional(if main { 14.0 } else { 13.0 }), theme::TEXT);
    job.wrap = egui::text::TextWrapping::truncate_at_width(w);
    let name = ui.painter().layout_job(job);
    let members = ui.painter().layout_no_wrap(trf!("участников: {}", "{} members", crate::store::group_digits(g.members)), egui::FontId::proportional(11.5), theme::WEAK);
    let y = r.center().y - (name.size().y + members.size().y) / 2.0;
    let below = y + name.size().y;
    ui.painter().galley(egui::pos2(a.right() + 8.0, y), name, theme::TEXT);
    if g.members > 0 {
        ui.painter().galley(egui::pos2(a.right() + 8.0, below), members, theme::WEAK);
    }
    if !g.url.is_empty() && resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
        *act = Some(Act::Group(g.url.clone()));
    }
}

fn friend_row(ui: &mut egui::Ui, f: &crate::profile_extra::PageFriend, act: &mut Option<Act>) {
    let (r, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 38.0), egui::Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(r, 2.0, Color32::from_white_alpha(14));
    }
    let c = if f.in_game { theme::IN_GAME } else if f.online { theme::ONLINE } else { theme::OFFLINE };
    let a = egui::Rect::from_min_size(r.min + egui::vec2(2.0, 3.0), egui::vec2(32.0, 32.0));
    if !f.avatar.is_empty() {
        egui::Image::new(f.avatar.as_str()).paint_quiet(ui, a);
    }
    ui.painter().rect_stroke(a.expand(0.5), 1.0, egui::Stroke::new(1.5_f32, c));
    let right = if let Some(l) = f.level {
        let b = egui::Rect::from_center_size(egui::pos2(r.right() - 16.0, r.center().y), egui::vec2(26.0, 26.0));
        crate::profile_extra::level_circle(ui, b, l);
        34.0
    } else {
        4.0
    };
    let w = r.right() - right - a.right() - 10.0;
    let line = |text: &str, font: egui::FontId, c: Color32| {
        let mut job = egui::text::LayoutJob::simple_singleline(crate::richtext::fix(ui, text), font, c);
        job.wrap = egui::text::TextWrapping::truncate_at_width(w.max(20.0));
        ui.painter().layout_job(job)
    };
    ui.painter().galley(egui::pos2(a.right() + 8.0, r.top() + 2.0), line(&f.name, egui::FontId::proportional(13.0), c), c);
    ui.painter().galley(egui::pos2(a.right() + 8.0, r.top() + 19.0), line(&f.status, egui::FontId::proportional(11.0), theme::WEAK), theme::WEAK);
    if f.steamid != 0 && resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
        *act = Some(Act::Person(f.steamid));
    }
}

/// A button in the colours of the profile's theme.
fn themed_button(ui: &mut egui::Ui, l: &Look, text: &str) -> egui::Response {
    ui.add(egui::Button::new(egui::RichText::new(text).color(Color32::WHITE)).fill(l.button).stroke(egui::Stroke::NONE))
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

        // The background stays in place under the scrolling page and fills it whole.
        let full = ui.available_rect_before_wrap();
        ui.painter().rect_filled(full, 0.0, Color32::from_rgb(20, 23, 28));
        if let Some(bg) = extra.as_ref().and_then(|x| x.background.clone()) {
            let movie = extra.as_ref().and_then(|x| x.background_movie.as_deref()).unwrap_or_default();
            if !crate::looks::video(ui, "profile", full, movie) {
                crate::newsfeed::cover_image(ui, full, &bg);
            }
        }
        egui::ScrollArea::vertical().id_salt(("profile", id)).auto_shrink([false, false]).show(ui, |ui| {
            let narrow = ui.available_width() < 640.0;
            let wide = ui.available_width() - if narrow { 0.0 } else { 40.0 };
            theme::centered(ui, wide.min(1000.0), |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                let back = ui.painter().add(egui::Shape::Noop);
                let tint = ui.painter().add(egui::Shape::Noop);
                let start = ui.cursor().min;
                let w = ui.available_width();
                egui::Frame::none().inner_margin(egui::Margin::symmetric(if narrow { 10.0 } else { 18.0 }, 18.0)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    self.profile_head(ui, net, &l, &p, extra.as_ref(), &page, &name, (id, is_me, is_friend, narrow), &mut act);
                    ui.add_space(18.0);
                    if !p.is_public && !is_me && page.recent.is_empty() && extra.as_ref().is_some_and(|x| x.showcases.is_empty()) {
                        section(ui, &l, tr!("Профиль скрыт", "This profile is private"), "", |ui| {
                            ui.label(egui::RichText::new(tr!("Профиль скрыт настройками приватности.", "The profile is hidden by privacy settings.")).color(theme::TEXT2));
                        });
                    }
                    ui.horizontal_top(|ui| {
                        let right_w = if narrow { 170.0 } else { 220.0 };
                        ui.spacing_mut().item_spacing.x = 18.0;
                        let left_w = ui.available_width() - right_w - 18.0;
                        ui.vertical(|ui| {
                            ui.set_width(left_w);
                            ui.spacing_mut().item_spacing.x = 8.0;
                            match &extra {
                                Some(x) => {
                                    for s in &x.showcases {
                                        showcase(ui, &l, s, &mut act);
                                    }
                                    recent(ui, &l, &page, is_me, &mut act);
                                    let key = crate::comments::Key::profile(id);
                                    let total = net.threads.get(&key).and_then(|t| t.as_ref().ok()).map(|t| crate::store::group_digits(t.total as u64)).unwrap_or_default();
                                    let mut cmds = Vec::new();
                                    section(ui, &l, tr!("Комментарии", "Comments"), &total, |ui| {
                                        crate::comments::show(ui, key, is_friend || is_me || p.is_public, &mut self.social_ui.comments, net, &mut cmds);
                                    });
                                    for c in cmds {
                                        let _ = self.tx.send(c);
                                    }
                                }
                                None if !net.profile_extra.contains_key(&id) => {
                                    crate::spin::spinner(ui);
                                }
                                None => {}
                            }
                        });
                        ui.vertical(|ui| {
                            ui.set_width(right_w);
                            ui.spacing_mut().item_spacing = egui::vec2(8.0, 4.0);
                            right_column(ui, &p, extra.as_ref(), &page, id, &mut act);
                        });
                    });
                });
                // The panel of the theme's colours reaches at least the bottom of the window.
                let bottom = ui.cursor().min.y.max(full.bottom());
                let r = egui::Rect::from_min_max(start, egui::pos2(start.x + w, bottom));
                ui.painter().set(back, egui::Shape::rect_filled(r, 0.0, l.back));
                let mut m = egui::Mesh::default();
                for (pos, c) in [(r.left_top(), l.left), (r.right_top(), l.right), (r.right_bottom(), l.right), (r.left_bottom(), l.left)] {
                    m.colored_vertex(pos, c);
                }
                m.add_triangle(0, 1, 2);
                m.add_triangle(0, 2, 3);
                ui.painter().set(tint, egui::Shape::mesh(m));
            });
        });
        if let Some(a) = act {
            self.profile_act(a, id, is_me, &name, &ctx, net);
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
        (id, is_me, is_friend, narrow): (u64, bool, bool, bool),
        act: &mut Option<Act>,
    ) {
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 14.0;
            let avatar = extra.and_then(|x| x.animated_avatar.clone()).or_else(|| p.avatar_url.clone());
            if let Some(a) = &avatar {
                let size = if narrow { 100.0 } else { 136.0 };
                crate::profile_extra::avatar_with_frame(ui, a, extra.and_then(|x| x.frame.as_deref()), size);
            }
            let right_w = if narrow { 150.0 } else { 220.0 };
            ui.vertical(|ui| {
                ui.set_width((ui.available_width() - right_w - 14.0).max(120.0));
                ui.spacing_mut().item_spacing.y = 4.0;
                ui.add_space(10.0);
                ui.add(egui::Label::new(egui::RichText::new(crate::richtext::fix(ui, name)).size(24.0).color(Color32::WHITE)).wrap());
                let place = [p.real_name.clone(), p.location.clone()].into_iter().flatten().filter(|s| !s.trim().is_empty()).collect::<Vec<_>>().join(" · ");
                if !place.is_empty() {
                    ui.label(egui::RichText::new(crate::richtext::fix(ui, &place)).size(13.0).color(theme::TEXT2));
                }
                if let Some(s) = p.summary.as_ref().map(|s| crate::store::plain_text(s)).filter(|t| !t.is_empty()) {
                    ui.add_space(8.0);
                    ui.add(egui::Label::new(egui::RichText::new(crate::richtext::fix(ui, &s.chars().take(800).collect::<String>())).size(13.0).color(theme::TEXT)).wrap());
                }
            });
            ui.vertical(|ui| {
                ui.set_width(right_w);
                ui.spacing_mut().item_spacing = egui::vec2(8.0, 8.0);
                ui.add_space(10.0);
                if let Some(level) = extra.and_then(|x| x.level) {
                    let r = ui.horizontal(|ui| {
                        ui.label(egui::RichText::new(tr!("Уровень", "Level")).size(20.0).color(Color32::WHITE));
                        crate::profile_extra::level_badge(ui, level);
                    });
                    if ui.interact(r.response.rect, ui.id().with("level"), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tr!("Значки", "Badges")).clicked() {
                        *act = Some(Act::Section(crate::person::Tab::Badges));
                    }
                }
                if let Some((icon, bname, xp)) = &page.fav_badge {
                    egui::Frame::none().fill(Color32::from_black_alpha(80)).inner_margin(egui::Margin::same(6.0)).show(ui, |ui| {
                        ui.set_width(right_w - 12.0);
                        ui.horizontal(|ui| {
                            let (r, _) = ui.allocate_exact_size(egui::vec2(44.0, 44.0), egui::Sense::hover());
                            egui::Image::new(icon.as_str()).paint_quiet(ui, r);
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 1.0;
                                ui.add_space(5.0);
                                ui.add(egui::Label::new(egui::RichText::new(crate::richtext::fix(ui, bname)).size(12.5).color(Color32::WHITE)).truncate());
                                ui.label(egui::RichText::new(xp).size(11.5).color(theme::WEAK));
                            });
                        });
                    });
                }
                if is_me {
                    if themed_button(ui, l, tr!("Редактировать профиль", "Edit profile")).clicked() {
                        *act = Some(Act::Edit);
                    }
                    return;
                }
                ui.horizontal_wrapped(|ui| {
                    if is_friend && themed_button(ui, l, tr!("Написать", "Message")).clicked() {
                        *act = Some(Act::Chat);
                    }
                    if !is_friend && themed_button(ui, l, tr!("Добавить в друзья", "Add friend")).clicked() {
                        *act = Some(Act::AddFriend);
                    }
                    // A new row when "More" does not fit (otherwise its letters go one under another).
                    if ui.available_size_before_wrap().x < 60.0 {
                        ui.end_row();
                    }
                    ui.scope(|ui| {
                        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
                        ui.visuals_mut().widgets.inactive.weak_bg_fill = l.button;
                        ui.menu_button(tr!("Еще", "More"), |ui| {
                            theme::menu_style(ui);
                            let mut item = |ui: &mut egui::Ui, text: &str, a: Act| {
                                if ui.button(text).clicked() {
                                    *act = Some(a);
                                    ui.close_menu();
                                }
                            };
                            item(ui, tr!("Список желаемого", "Wishlist"), Act::Wishlist);
                            item(ui, tr!("Скопировать адрес профиля", "Copy the profile address"), Act::Link(String::new()));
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
                    });
                });
            });
        });
    }

    fn profile_act(&mut self, a: Act, id: u64, is_me: bool, name: &str, ctx: &egui::Context, net: &NetState) {
        use crate::person::Tab;
        match a {
            Act::Chat => self.open_chat(ctx, id, name.to_string(), net),
            Act::Wishlist => self.open_friend_wishlist(id, name.to_string()),
            Act::MyWishlist => self.open_wishlist(),
            Act::Recent => {
                // Own library, recently played on top.
                self.close_extras(crate::View::Library);
                self.view = crate::View::Library;
                self.lib_page = None;
                self.settings.sort = crate::settings::Sort::LastPlayed;
            }
            // An empty address - "copy the address" of this profile.
            Act::Link(u) if u.is_empty() => {
                ctx.copy_text(format!("https://steamcommunity.com/profiles/{id}"));
                crate::popup::push(crate::popup::Kind::Info, tr!("Профиль", "Profile"), tr!("Адрес скопирован.", "Address copied.").to_string());
            }
            Act::Link(u) => crate::storewin::ask(UiReq::Link(u)),
            Act::Group(u) => self.open_group(u),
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
