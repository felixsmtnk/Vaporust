//! Right-click menu in text fields: Cut, Copy, Paste, Select all (egui's text fields have none).
//! After SteamInRust (MIT), which added the same menu to every field.
//!
//! egui cannot reach every field from outside, so the menu works on the field that has the
//! keyboard focus: the commands are sent to it as the same input events the keyboard would make
//! (Copy, Cut, Paste with the clipboard text, Ctrl+A), at the start of the next frame.

use crate::util::Locked as _;
use eframe::egui;
use std::sync::Mutex;

static PENDING: Mutex<Vec<egui::Event>> = Mutex::new(Vec::new());

/// The open menu: where it is and the field it belongs to.
#[derive(Clone, Copy)]
struct Open {
    pos: egui::Pos2,
    field: egui::Id,
    /// There is text in the clipboard (looked at once: other programs need it too).
    paste: bool,
}

/// Every frame, after the windows are drawn: open the menu on a right click over the focused text
/// field, draw it, turn a choice into input events.
pub fn tick(ctx: &egui::Context) {
    let key = egui::Id::new("vaporust_edit_menu");
    let mut open: Option<Open> = ctx.data(|d| d.get_temp(key));
    if ctx.input(|i| i.pointer.secondary_clicked()) {
        open = None;
        let focused = ctx.memory(|m| m.focused());
        let pos = ctx.input(|i| i.pointer.interact_pos());
        if let (Some(id), Some(pos)) = (focused, pos) {
            let is_text = egui::TextEdit::load_state(ctx, id).is_some();
            if is_text && ctx.read_response(id).is_some_and(|r| r.rect.contains(pos)) {
                open = Some(Open { pos, field: id, paste: clipboard().is_some() });
                ctx.request_repaint();
            }
        }
    }
    let Some(o) = open else {
        ctx.data_mut(|d| d.remove::<Open>(key));
        return;
    };
    let mut keep = true;
    let has_selection = egui::TextEdit::load_state(ctx, o.field)
        .and_then(|s| s.cursor.char_range())
        .is_some_and(|r| r.primary != r.secondary);
    let area = egui::Area::new(key.with("area")).order(egui::Order::Foreground).fixed_pos(o.pos).show(ctx, |ui| {
        egui::Frame::menu(ui.style()).show(ui, |ui| ui.with_layout(egui::Layout::top_down_justified(egui::Align::LEFT), |ui| {
            crate::theme::menu_style(ui);
            let mut item = |ui: &mut egui::Ui, text: &str, enabled: bool, ev: &dyn Fn() -> Option<egui::Event>| {
                if ui.add_enabled(enabled, egui::Button::new(text)).clicked() {
                    PENDING.locked().extend(ev());
                    keep = false;
                }
            };
            item(ui, tr!("Вырезать", "Cut"), has_selection, &|| Some(egui::Event::Cut));
            item(ui, tr!("Копировать", "Copy"), has_selection, &|| Some(egui::Event::Copy));
            item(ui, tr!("Вставить", "Paste"), o.paste, &|| clipboard().map(egui::Event::Paste));
            crate::theme::menu_sep(ui);
            item(ui, tr!("Выделить все", "Select all"), true, &|| {
                Some(egui::Event::Key { key: egui::Key::A, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::COMMAND })
            });
        }));
    });
    // A click elsewhere or Esc closes it.
    let away = ctx.input(|i| i.pointer.primary_pressed()) && !area.response.contains_pointer();
    if away || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        keep = false;
    }
    // Keep the focus on the field while the menu is open (a click in the menu would take it away).
    ctx.memory_mut(|m| m.request_focus(o.field));
    if keep {
        ctx.data_mut(|d| d.insert_temp(key, o));
    } else {
        ctx.data_mut(|d| d.remove::<Open>(key));
        // One more frame: the chosen command goes to the field at its start.
        ctx.request_repaint();
    }
}

fn clipboard() -> Option<String> {
    arboard::Clipboard::new().ok()?.get_text().ok().filter(|t| !t.is_empty())
}

/// At the start of a frame: hand the chosen command to the focused field.
pub fn inject(raw: &mut egui::RawInput) {
    let mut p = PENDING.locked();
    if !p.is_empty() {
        raw.events.append(&mut p);
    }
}
