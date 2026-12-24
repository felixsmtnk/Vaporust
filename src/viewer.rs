//! Full-window picture viewer (screenshots of the store, Workshop, community, own shots), as in Steam:
//! a black backdrop, arrows, Esc or a click beside the picture closes it. Screenshots also have the game
//! above, the date and the size below and buttons (share, delete, comments).

use crate::util::Locked as _;
use crate::theme;
use eframe::egui;
use std::sync::Mutex;

/// What a button of the viewer or of the screenshots page asks to do.
#[derive(Clone, Debug)]
pub enum Act {
    /// Votes and comments of a screenshot: owner, file, caption, preview.
    Comments(u64, u64, String, String),
    Copy(String),
    Delete(Vec<crate::shots::Del>),
    Folder(std::path::PathBuf),
    Download(Box<steam::steam_client::CloudScreenshot>),
    /// Change the caption: file, game, the present one.
    Caption(u64, u32, String),
}

#[derive(Clone, Default)]
pub struct Pic {
    pub url: String,
    pub caption: String,
    /// The game in the middle of the top line.
    pub game: String,
    /// "Taken: ..." and, at the right, who sees it.
    pub line: String,
    pub side: String,
    pub acts: Vec<(theme::Icon, &'static str, Act)>,
}

struct View {
    list: Vec<Pic>,
    at: usize,
}

static OPEN: Mutex<Option<View>> = Mutex::new(None);
static ACTS: Mutex<Vec<Act>> = Mutex::new(Vec::new());

/// Ask for an action from a place without access to the program.
pub fn act(a: Act) {
    ACTS.locked().push(a);
}

pub fn take_acts() -> Vec<Act> {
    std::mem::take(&mut *ACTS.locked())
}

/// Show these pictures (address, caption) from number `at`.
pub fn open(ctx: &egui::Context, list: Vec<(String, String)>, at: usize) {
    open_pics(ctx, list.into_iter().map(|(url, caption)| Pic { url, caption, ..Default::default() }).collect(), at);
}

pub fn open_pics(ctx: &egui::Context, list: Vec<Pic>, at: usize) {
    if list.is_empty() {
        return;
    }
    let at = at.min(list.len() - 1);
    *OPEN.locked() = Some(View { list, at });
    ctx.request_repaint();
}

pub fn open_one(ctx: &egui::Context, url: String, caption: String) {
    open(ctx, vec![(url, caption)], 0);
}

/// Draws the viewer over the main window (called every frame from main.rs).
pub fn tick(ctx: &egui::Context) {
    let mut g = OPEN.locked();
    let Some(v) = g.as_mut() else { return };
    let mut close = theme::esc(ctx);
    let n = v.list.len();
    let mut step = 0i32;
    ctx.input(|i| {
        if i.key_pressed(egui::Key::ArrowLeft) {
            step = -1;
        }
        if i.key_pressed(egui::Key::ArrowRight) {
            step = 1;
        }
    });
    let screen = ctx.screen_rect();
    egui::Area::new(egui::Id::new("vaporust_viewer")).order(egui::Order::Foreground).fixed_pos(screen.min).show(ctx, |ui| {
        let (rect, back) = ui.allocate_exact_size(screen.size(), egui::Sense::click());
        ui.painter().rect_filled(rect, 0.0, egui::Color32::from_black_alpha(238));
        let p = &v.list[v.at];
        let rich = !p.acts.is_empty() || !p.line.is_empty();
        let (top, bar) = (46.0, if rich { 74.0 } else { 40.0 });
        let area = egui::Rect::from_min_max(rect.min + egui::vec2(46.0, top), rect.max - egui::vec2(46.0, bar));
        // Large enough for the window: the usual limit of pictures is for thumbnails.
        let px = (area.width().max(area.height()) * ctx.pixels_per_point()).clamp(800.0, 2560.0);
        let url = if crate::imgload::is_gif(&p.url) { p.url.clone() } else { crate::imgload::sized(&p.url, (px / 320.0).ceil() as u32 * 320) };
        // The picture keeps its proportions and never grows over its own size twice.
        let img = egui::Image::new(url);
        let size = img.load_for_size(ctx, area.size()).ok().and_then(|p| p.size());
        let pic = match size {
            Some(s) if s.x > 0.0 && s.y > 0.0 => {
                let k = (area.width() / s.x).min(area.height() / s.y).min(2.0);
                egui::Rect::from_center_size(area.center(), s * k)
            }
            _ => {
                let c = egui::Rect::from_center_size(area.center(), egui::vec2(24.0, 24.0));
                crate::spin::spinner(&mut ui.new_child(egui::UiBuilder::new().max_rect(c)));
                egui::Rect::NOTHING
            }
        };
        if pic.is_positive() {
            img.paint_at(ui, pic);
        }
        let on_pic = ui.interact(pic, ui.id().with("pic"), egui::Sense::click());
        if n > 1 {
            for (d, icon, x) in [(-1, theme::icon_back as theme::Icon, rect.left()), (1, theme::icon_forward as theme::Icon, rect.right() - 44.0)] {
                let r = egui::Rect::from_min_size(egui::pos2(x, rect.center().y - 45.0), egui::vec2(44.0, 90.0));
                let resp = ui.interact(r, ui.id().with(("arrow", d)), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                if resp.hovered() {
                    ui.painter().rect_filled(r, 2.0, egui::Color32::from_white_alpha(20));
                }
                icon(ui.painter(), egui::Rect::from_center_size(r.center(), egui::vec2(18.0, 18.0)), egui::Color32::WHITE);
                if resp.clicked() {
                    step = d;
                }
            }
            if on_pic.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                step = 1;
            }
        }
        // The top line: "< Back" at the left, the game in the middle, the cross at the right.
        let b = egui::Rect::from_min_size(rect.min + egui::vec2(10.0, 8.0), egui::vec2(90.0, 30.0));
        let back_btn = ui.interact(b, ui.id().with("back"), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        let c = if back_btn.hovered() { egui::Color32::WHITE } else { theme::TEXT2 };
        theme::icon_back(ui.painter(), egui::Rect::from_center_size(b.left_center() + egui::vec2(10.0, 0.0), egui::vec2(12.0, 12.0)), c);
        ui.painter().text(b.left_center() + egui::vec2(24.0, 0.0), egui::Align2::LEFT_CENTER, tr!("Назад", "Back"), egui::FontId::proportional(14.0), c);
        let head = if p.game.is_empty() && !rich { "" } else { p.game.as_str() };
        let g2 = theme::fit_line(ui, head, theme::semibold(15.0), egui::Color32::WHITE, rect.width() - 260.0);
        ui.painter().galley(egui::pos2(rect.center().x - g2.size().x / 2.0, rect.top() + 23.0 - g2.size().y / 2.0), g2, egui::Color32::WHITE);
        let line = if n > 1 { format!("{} / {n}", v.at + 1) } else { String::new() };
        let text = [p.caption.trim(), line.as_str()].iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join("   ");
        ui.painter().text(egui::pos2(rect.center().x, rect.bottom() - bar + 16.0), egui::Align2::CENTER_CENTER, text, egui::FontId::proportional(13.0), theme::TEXT2);
        if rich {
            let low = egui::Rect::from_min_max(egui::pos2(rect.left() + 20.0, rect.bottom() - 46.0), rect.max - egui::vec2(20.0, 8.0));
            let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(low).layout(egui::Layout::right_to_left(egui::Align::Center)));
            ui.spacing_mut().item_spacing.x = 8.0;
            for (icon, name, a) in p.acts.iter().rev() {
                let g = ui.painter().layout_no_wrap(name.to_string(), egui::FontId::proportional(13.0), theme::TEXT);
                let (r, resp) = ui.allocate_exact_size(egui::vec2(g.size().x + 40.0, 30.0), egui::Sense::click());
                let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                ui.painter().rect_filled(r, 2.0, if resp.hovered() { theme::BUTTON_HOVER() } else { theme::BUTTON() });
                icon(ui.painter(), egui::Rect::from_center_size(r.left_center() + egui::vec2(17.0, 0.0), egui::vec2(14.0, 14.0)), theme::TEXT);
                ui.painter().galley(egui::pos2(r.left() + 31.0, r.center().y - g.size().y / 2.0), g, theme::TEXT);
                if resp.clicked() {
                    // Questions open over the page: the picture makes room for them.
                    close |= matches!(a, Act::Delete(_) | Act::Caption(..) | Act::Comments(..));
                    act(a.clone());
                }
            }
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                ui.add(egui::Label::new(egui::RichText::new([p.line.as_str(), p.side.as_str()].iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join("   ·   ")).size(13.0).color(theme::WEAK)).truncate());
            });
        }
        let x = egui::Rect::from_min_size(egui::pos2(rect.right() - 40.0, rect.top() + 8.0), egui::vec2(30.0, 30.0));
        let cross = ui.interact(x, ui.id().with("close"), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        theme::icon_cross(ui.painter(), x.shrink(9.0), if cross.hovered() { egui::Color32::WHITE } else { theme::TEXT2 });
        close |= cross.clicked() || back_btn.clicked() || (back.clicked() && step == 0);
    });
    if step != 0 && n > 1 {
        v.at = (v.at as i32 + step).rem_euclid(n as i32) as usize;
    }
    if close {
        *g = None;
    }
}
