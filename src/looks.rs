//! What people wear, moving as in Steam: animated avatars, avatar frames, the video behind a profile
//! and behind the mini profile that opens over a friend.
//!
//! The pages only say whose face is on the screen (`face`, `frame`); the equipped items of that person
//! are asked from Steam once, a few people at a time. With "Animations" off in the settings (or in the
//! light mode) everything stands still and no video is loaded.

use crate::util::Locked as _;
use crate::theme::{self, QuietImage};
use eframe::egui::{self, Color32};
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

/// Equipped items of a person; empty strings - nothing equipped.
#[derive(Clone, Default, Debug, PartialEq)]
pub struct Look {
    /// Animated avatar (GIF).
    pub avatar: String,
    /// Avatar frame (PNG, often animated).
    pub frame: String,
    /// The video of the mini profile (MP4) and its still picture.
    pub mini: String,
    pub mini_still: String,
}

/// The lower part of the mini profile: the badge and the level.
#[derive(Clone, Default, Debug, PartialEq)]
pub struct Mini {
    pub level: Option<u32>,
    /// Favorite badge: icon, name, experience.
    pub badge: Option<(String, String, String)>,
}

#[derive(Default)]
struct People {
    looks: HashMap<u64, Look>,
    minis: HashMap<u64, Mini>,
    /// Seen on the screen, not asked yet.
    want: Vec<u64>,
    want_mini: Option<u64>,
    asked: std::collections::HashSet<(u64, bool)>,
}

static PEOPLE: Mutex<Option<People>> = Mutex::new(None);
/// "Videos of profiles" in the settings.
static VIDEOS: AtomicBool = AtomicBool::new(true);

fn people<R>(f: impl FnOnce(&mut People) -> R) -> R {
    f(PEOPLE.locked().get_or_insert_with(People::default))
}

/// Another account or a change of the own look: everything is asked again.
pub fn forget(id: Option<u64>) {
    people(|p| match id {
        Some(id) => {
            p.looks.remove(&id);
            p.minis.remove(&id);
            p.asked.retain(|a| a.0 != id);
        }
        None => *p = People::default(),
    });
}

pub fn put(id: u64, look: Look) {
    people(|p| p.looks.insert(id, look));
}

pub fn put_mini(id: u64, mini: Mini) {
    people(|p| p.minis.insert(id, mini));
}

fn get(id: u64) -> Option<Look> {
    if id == 0 || crate::lite::on() {
        return None;
    }
    people(|p| {
        let l = p.looks.get(&id).cloned();
        if l.is_none() && p.asked.insert((id, false)) {
            p.want.push(id);
        }
        l
    })
}

/// People to ask Steam about (every frame of the main window), and the end of videos nobody draws.
pub fn tick(ctx: &egui::Context, videos: bool, signed_in: bool) -> Vec<crate::net::Cmd> {
    VIDEOS.store(videos, Ordering::Relaxed);
    let pass = ctx.cumulative_pass_nr();
    LIVE.with(|l| l.borrow_mut().retain(|_, v| pass <= v.seen + 3));
    if !signed_in {
        return Vec::new();
    }
    people(|p| {
        let mut out = Vec::new();
        if !p.want.is_empty() {
            out.push(crate::net::Cmd::Looks(std::mem::take(&mut p.want)));
        }
        if let Some(id) = p.want_mini.take() {
            out.push(crate::net::Cmd::MiniProfile(id));
        }
        out
    })
}

/// The items of a person, from the answer of Steam.
pub fn from_items(i: &steam::steam_client::ProfileItems) -> Look {
    let own = |x: &Option<String>| x.clone().unwrap_or_default();
    Look {
        avatar: own(&i.animated_avatar),
        frame: own(&i.avatar_frame),
        mini: own(&i.mini_background),
        mini_still: own(&i.mini_background_still),
    }
}

/// steamcommunity.com/miniprofile/<account>/json: the level and the favorite badge.
pub fn parse_mini(json: &str) -> Mini {
    let v: serde_json::Value = serde_json::from_str(json).unwrap_or_default();
    let text = |v: &serde_json::Value| v.as_str().map(str::to_string).or_else(|| v.as_u64().map(|n| n.to_string())).unwrap_or_default();
    let b = &v["favorite_badge"];
    Mini {
        level: v["level"].as_u64().map(|l| l.min(u32::MAX as u64) as u32),
        badge: b["name"].as_str().filter(|n| !n.is_empty()).map(|n| (text(&b["icon"]), n.to_string(), text(&b["xp"]).replace(',', ""))),
    }
}

/// A picture that may move; still when animations are off or it is not an animation.
fn moving(ui: &egui::Ui, url: &str, r: egui::Rect, still: impl FnOnce()) {
    if !crate::anim::paint(ui, url, r) {
        still();
    }
}

/// An avatar: the animated one if the person wears it, otherwise `url`.
pub fn face(ui: &egui::Ui, r: egui::Rect, id: u64, url: &str) {
    ui.painter().rect_filled(r, 0.0, theme::CARD());
    if !ui.is_rect_visible(r) {
        return;
    }
    let plain = || {
        if !url.is_empty() {
            egui::Image::new(url).paint_quiet(ui, r);
        }
    };
    match get(id).filter(|l| !l.avatar.is_empty() && crate::imgload::animations()) {
        Some(l) => moving(ui, &l.avatar, r, plain),
        None => plain(),
    }
}

/// The frame of a person over the avatar in `r` (drawn after the border of the avatar).
pub fn frame(ui: &egui::Ui, r: egui::Rect, id: u64) {
    if let Some(l) = get(id).filter(|l| !l.frame.is_empty()) {
        frame_url(ui, r, &l.frame);
    }
}

/// A frame by its address: Steam's frames are 22% wider than the avatar.
pub fn frame_url(ui: &egui::Ui, r: egui::Rect, url: &str) {
    if url.is_empty() || !ui.is_rect_visible(r) {
        return;
    }
    let out = r.expand(r.width() * 0.11);
    moving(ui, url, out, || egui::Image::new(url).paint_quiet(ui, out));
}

/// The avatar with the frame.
pub fn person(ui: &egui::Ui, r: egui::Rect, id: u64, url: &str) {
    face(ui, r, id, url);
    frame(ui, r, id);
}

// ---------- Videos ----------

struct Live {
    url: String,
    player: video::Player,
    seen: u64,
}

thread_local! {
    static LIVE: RefCell<HashMap<&'static str, Live>> = RefCell::new(HashMap::new());
}

pub fn videos() -> bool {
    VIDEOS.load(Ordering::Relaxed) && crate::imgload::animations() && !crate::lite::on()
}

/// A silent looped video filling `r` (the edges are cut, as the picture under it). `place` - one video
/// per place. False - nothing to show yet.
pub fn video(ui: &egui::Ui, place: &'static str, r: egui::Rect, url: &str) -> bool {
    if url.is_empty() || !videos() || !url.starts_with("https://") || crate::notify::in_tray() {
        return false;
    }
    let ctx = ui.ctx();
    LIVE.with(|l| {
        let mut l = l.borrow_mut();
        if l.get(place).is_none_or(|v| v.url != url) {
            let width = ((r.width() * ctx.pixels_per_point()) as u32).clamp(320, 1920);
            let opts = video::Options { autoplay: true, sound: false, muted: true, volume: 0.0, looping: true, width };
            let player = video::Player::new(ctx, crate::trailer::fetch(), video::Source::Mp4(url.to_string()), &opts);
            l.insert(place, Live { url: url.to_string(), player, seen: 0 });
        }
        let Some(v) = l.get_mut(place) else { return false };
        v.seen = ctx.cumulative_pass_nr();
        // Another program is in front: the last picture stays, nothing is decoded.
        let active = ctx.input(|i| i.focused || i.pointer.has_pointer());
        if active == v.player.is_paused() {
            v.player.toggle();
        }
        v.player.poll(ctx);
        let Some((tex, size)) = v.player.texture() else { return false };
        ui.painter_at(r).image(tex, r, cover(size, r.size()), Color32::WHITE);
        true
    })
}

/// The part of a picture of `size` that fills a place of another shape.
fn cover(size: egui::Vec2, place: egui::Vec2) -> egui::Rect {
    let (a, b) = (size.x / size.y.max(1.0), place.x / place.y.max(1.0));
    let k = if a > b { egui::vec2(b / a, 1.0) } else { egui::vec2(1.0, a / b) };
    egui::Rect::from_center_size(egui::pos2(0.5, 0.5), k)
}

// ---------- The mini profile ----------

/// What the mini profile shows besides the items of the person.
pub struct Who<'a> {
    pub id: u64,
    pub name: &'a str,
    pub avatar: &'a str,
    pub status: &'a str,
    pub color: Color32,
    pub note: &'a str,
    /// The game being played: number, name, details of the game (map, score).
    pub game: Option<(u32, &'a str, &'a str)>,
}

const W: f32 = 300.0;

/// The card beside a hovered friend, as in Steam: their moving background, the avatar in its frame,
/// the status, the game, the favorite badge and the level. `at` - the hovered row.
pub fn mini_card(ctx: &egui::Context, at: egui::Rect, who: &Who) {
    let look = get(who.id).unwrap_or_default();
    let mini = people(|p| {
        if !p.minis.contains_key(&who.id) && p.asked.insert((who.id, true)) {
            p.want_mini = Some(who.id);
        }
        p.minis.get(&who.id).cloned()
    });
    let screen = ctx.screen_rect();
    // On the side where there is room; in the narrow friends window - under the row.
    let x = if at.left() - W - 10.0 >= screen.left() {
        at.left() - W - 10.0
    } else if at.right() + W + 10.0 <= screen.right() {
        at.right() + 10.0
    } else {
        (screen.center().x - W / 2.0).max(screen.left())
    };
    let under = x < at.right() && x + W > at.left();
    let key = egui::Id::new("mini_profile_h");
    let h: f32 = ctx.data(|d| d.get_temp(key)).unwrap_or(170.0);
    let y = if !under {
        at.top()
    } else if at.bottom() + h + 8.0 < screen.bottom() {
        at.bottom() + 4.0
    } else {
        at.top() - h - 4.0
    };
    let y = y.min(screen.bottom() - h - 6.0).max(screen.top() + 4.0);
    let out = egui::Area::new("mini_profile".into()).order(egui::Order::Tooltip).interactable(false).fixed_pos(egui::pos2(x, y)).show(ctx, |ui| {
        ui.set_width(W);
        ui.spacing_mut().item_spacing = egui::vec2(0.0, 0.0);
        let top = ui.cursor().min;
        // Last frame's height: the background is drawn first, the contents over it.
        let all = egui::Rect::from_min_size(top, egui::vec2(W, h));
        ui.painter().rect_filled(all.translate(egui::vec2(0.0, 3.0)).expand(3.0), 4.0, Color32::from_black_alpha(90));
        theme::vgradient_rect(ui.painter(), all, Color32::from_rgb(42, 46, 56), Color32::from_rgb(28, 31, 38));
        if !look.mini.is_empty() && !video(ui, "mini", all, &look.mini) && !look.mini_still.is_empty() {
            crate::newsfeed::cover_image(ui, all, &look.mini_still);
        }
        let (r, _) = ui.allocate_exact_size(egui::vec2(W, 96.0), egui::Sense::hover());
        // The name has to be readable over any video.
        theme::gradient_rect(ui.painter(), r, Color32::from_black_alpha(170), Color32::TRANSPARENT);
        let a = egui::Rect::from_min_size(r.min + egui::vec2(16.0, 16.0), egui::vec2(64.0, 64.0));
        face(ui, a, who.id, who.avatar);
        ui.painter().rect_stroke(a.expand(1.0), 0.0, egui::Stroke::new(2.0_f32, who.color));
        frame(ui, a, who.id);
        let left = a.right() + 14.0;
        // Text over a video needs a shadow to stay readable.
        let line = |ui: &egui::Ui, y: f32, t: &str, font: egui::FontId, c: Color32| {
            let mut j = egui::text::LayoutJob::simple_singleline(crate::richtext::fix(ui, t), font, c);
            j.wrap = egui::text::TextWrapping::truncate_at_width(r.right() - left - 10.0);
            let g = ui.painter().layout_job(j);
            ui.painter().galley_with_override_text_color(egui::pos2(left + 1.0, y + 1.0), g.clone(), Color32::from_black_alpha(200));
            ui.painter().galley(egui::pos2(left, y), g, c);
        };
        line(ui, a.top() + 2.0, who.name, theme::semibold(17.0), who.color);
        line(ui, a.top() + 26.0, who.status, egui::FontId::proportional(12.5), who.color);
        if !who.note.is_empty() {
            line(ui, a.top() + 44.0, who.note, egui::FontId::proportional(12.0), theme::TEXT2);
        }
        let dark = |ui: &mut egui::Ui, add: &mut dyn FnMut(&mut egui::Ui)| {
            egui::Frame::none().fill(Color32::from_black_alpha(150)).inner_margin(egui::Margin::symmetric(16.0, 10.0)).show(ui, |ui| {
                ui.set_width(W - 32.0);
                add(ui);
            });
        };
        if let Some((app, name, more)) = who.game {
            dark(ui, &mut |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 12.0;
                    let (q, _) = ui.allocate_exact_size(egui::vec2(96.0, 45.0), egui::Sense::hover());
                    theme::game_pic(ui, q, &format!("https://shared.fastly.steamstatic.com/store_item_assets/steam/apps/{app}/header.jpg"), name);
                    ui.vertical(|ui| {
                        ui.add_space(2.0);
                        ui.add(egui::Label::new(egui::RichText::new(tr!("Сейчас играет", "Currently In-Game")).size(11.0).color(theme::WEAK)).truncate());
                        ui.add(egui::Label::new(egui::RichText::new(crate::richtext::fix(ui, name)).size(13.0).color(Color32::WHITE)).truncate());
                        if !more.is_empty() {
                            ui.add(egui::Label::new(egui::RichText::new(crate::richtext::fix(ui, more)).size(11.5).color(theme::IN_GAME)).truncate());
                        }
                    });
                });
            });
            ui.add_space(1.0);
        }
        if let Some(m) = mini.filter(|m| m.level.is_some() || m.badge.is_some()) {
            dark(ui, &mut |ui| {
                let row = |ui: &mut egui::Ui, title: &str, under: &str, pic: &mut dyn FnMut(&mut egui::Ui, egui::Rect)| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 12.0;
                        let (q, _) = ui.allocate_exact_size(egui::vec2(40.0, 40.0), egui::Sense::hover());
                        pic(ui, q);
                        ui.vertical(|ui| {
                            ui.add_space(if under.is_empty() { 11.0 } else { 3.0 });
                            ui.add(egui::Label::new(egui::RichText::new(crate::richtext::fix(ui, title)).size(13.0).color(Color32::WHITE)).truncate());
                            if !under.is_empty() {
                                ui.add(egui::Label::new(egui::RichText::new(under).size(11.5).color(theme::TEXT2)).truncate());
                            }
                        });
                    });
                };
                if let Some((icon, name, xp)) = &m.badge {
                    let xp = if xp.is_empty() { String::new() } else { trf!("{xp} ед. опыта", "{xp} XP") };
                    row(ui, name, &xp, &mut |ui, q| egui::Image::new(icon.as_str()).paint_quiet(ui, q));
                    ui.add_space(6.0);
                }
                if let Some(l) = m.level {
                    row(ui, tr!("Уровень Steam", "Steam Level"), "", &mut |ui, q| crate::levels::paint(ui, q.shrink(3.0), l));
                }
            });
        }
        ui.min_rect().height()
    });
    if (out.inner - h).abs() > 0.5 {
        ctx.data_mut(|d| d.insert_temp(key, out.inner));
        ctx.request_repaint();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mini_from_json() {
        let m = parse_mini(r#"{"level":32,"persona_name":"R","favorite_badge":{"name":"Valve","xp":"1000","level":1,"icon":"https://x/80.png"}}"#);
        assert_eq!(m, Mini { level: Some(32), badge: Some(("https://x/80.png".into(), "Valve".into(), "1000".into())) });
        assert_eq!(parse_mini(r#"{"level":0,"favorite_badge":null}"#), Mini { level: Some(0), badge: None });
        assert_eq!(parse_mini("<html>"), Mini::default());
    }

    #[test]
    fn cover_cuts_the_long_side() {
        let r = cover(egui::vec2(200.0, 100.0), egui::vec2(50.0, 50.0));
        assert_eq!((r.left(), r.right(), r.top(), r.bottom()), (0.25, 0.75, 0.0, 1.0));
        let r = cover(egui::vec2(100.0, 100.0), egui::vec2(100.0, 50.0));
        assert_eq!((r.left(), r.right(), r.top(), r.bottom()), (0.0, 1.0, 0.25, 0.75));
    }

    #[test]
    fn a_person_is_asked_once() {
        let id = 76561197960265728 + 7;
        assert!(get(id).is_none());
        assert!(get(id).is_none());
        assert_eq!(people(|p| p.want.iter().filter(|w| **w == id).count()), 1);
        put(id, Look { frame: "f".into(), ..Default::default() });
        assert_eq!(get(id).map(|l| l.frame), Some("f".to_string()));
        forget(Some(id));
        assert!(get(id).is_none());
    }
}
