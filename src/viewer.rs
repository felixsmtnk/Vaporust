//! Full-window picture viewer (screenshots of the store, Workshop, community, own shots), as in the
//! Steam overlay of the store page: a dark backdrop, arrows, Esc or a click closes it.

use crate::theme;
use eframe::egui;
use std::sync::Mutex;

struct View {
    /// (picture address, caption).
    list: Vec<(String, String)>,
    at: usize,
}

static OPEN: Mutex<Option<View>> = Mutex::new(None);

/// Show these pictures from number `at`.
pub fn open(ctx: &egui::Context, list: Vec<(String, String)>, at: usize) {
    if list.is_empty() {
        return;
    }
    let at = at.min(list.len() - 1);
    *OPEN.lock().unwrap_or_else(|e| e.into_inner()) = Some(View { list, at });
    ctx.request_repaint();
}

pub fn open_one(ctx: &egui::Context, url: String, caption: String) {
    open(ctx, vec![(url, caption)], 0);
}


/// Draws the viewer over the main window (called every frame from main.rs).
pub fn tick(ctx: &egui::Context) {
    let mut g = OPEN.lock().unwrap_or_else(|e| e.into_inner());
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
        ui.painter().rect_filled(rect, 0.0, egui::Color32::from_black_alpha(225));
        let (url, caption) = &v.list[v.at];
        let bar = 34.0;
        let area = egui::Rect::from_min_max(rect.min + egui::vec2(46.0, 40.0), rect.max - egui::vec2(46.0, bar + 8.0));
        // The picture keeps its proportions and never grows over its own size twice.
        let img = egui::Image::new(url.as_str());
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
        let line = if n > 1 { format!("{} / {n}", v.at + 1) } else { String::new() };
        let text = [caption.trim(), line.as_str()].iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join("   ");
        ui.painter().text(egui::pos2(rect.center().x, rect.bottom() - bar / 2.0 - 4.0), egui::Align2::CENTER_CENTER, text, egui::FontId::proportional(13.0), theme::TEXT2);
        let x = egui::Rect::from_min_size(egui::pos2(rect.right() - 40.0, rect.top() + 6.0), egui::vec2(30.0, 30.0));
        let cross = ui.interact(x, ui.id().with("close"), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        let c = if cross.hovered() { egui::Color32::WHITE } else { theme::TEXT2 };
        let q = x.shrink(9.0);
        ui.painter().line_segment([q.left_top(), q.right_bottom()], egui::Stroke::new(1.8_f32, c));
        ui.painter().line_segment([q.right_top(), q.left_bottom()], egui::Stroke::new(1.8_f32, c));
        close |= cross.clicked() || (back.clicked() && step == 0);
    });
    if step != 0 && n > 1 {
        v.at = (v.at as i32 + step).rem_euclid(n as i32) as usize;
    }
    if close {
        *g = None;
    }
}
