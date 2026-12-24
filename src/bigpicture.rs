//! Big Picture: full screen for the TV, driven by a controller or the keyboard (after SteamInRust,
//! MIT; its Big Picture is much larger). Large covers of your games: arrows / the stick move, A or
//! Enter plays (or installs), Y switches "installed / all games", B or Esc leaves.
//!
//! The controller is read with Windows XInput (Xbox-style pads, as Steam's own Big Picture does
//! by default); other pads work through the keyboard or Steam Input's keyboard mapping.

use crate::util::Locked as _;
use crate::net::NetState;
use crate::{theme, LauncherApp, Row};
use eframe::egui;
use std::collections::HashMap;
use std::sync::Arc;

#[derive(Default)]
pub struct BigPicture {
    pub on: bool,
    /// The open plugin page (its plugin's id) and key presses for egui made from controller buttons.
    pub plugin: Option<String>,
    keys: Vec<egui::Key>,
    sel: usize,
    all: bool,
    /// Buttons held in the last poll and when a held direction last repeated.
    held: u16,
    repeat_at: f64,
    /// The shown games and what they were made from (the library map, "all"): 20 frames a second must
    /// not sort the whole library each time.
    rows: Option<(Arc<HashMap<u32, Row>>, bool, Arc<Vec<Row>>)>,
}

// XInput buttons (XINPUT_GAMEPAD_*).
const UP: u16 = 0x0001;
const DOWN: u16 = 0x0002;
const LEFT: u16 = 0x0004;
const RIGHT: u16 = 0x0008;
const A: u16 = 0x1000;
const B: u16 = 0x2000;
const X: u16 = 0x4000;
const Y: u16 = 0x8000;

impl BigPicture {
    /// On a plugin page the controller works as the keyboard: egui moves the focus itself.
    pub fn inject(&mut self, raw: &mut egui::RawInput) {
        for key in self.keys.drain(..) {
            for pressed in [true, false] {
                raw.events.push(egui::Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: egui::Modifiers::NONE });
            }
        }
    }
}

/// Buttons pressed on the first connected controller (the left stick counts as the D-pad).
#[cfg(windows)]
fn pad() -> u16 {
    use windows_sys::Win32::UI::Input::XboxController::{XInputGetState, XINPUT_STATE};
    for i in 0..4 {
        // SAFETY: a plain C structure: all zeros is a valid value of it.
        let mut s: XINPUT_STATE = unsafe { std::mem::zeroed() };
        // SAFETY: a valid place for the answer; a pad that is not there gives an error code.
        if unsafe { XInputGetState(i, &mut s) } == 0 {
            let g = s.Gamepad;
            let mut b = g.wButtons;
            const DEAD: i16 = 16000;
            if g.sThumbLX < -DEAD {
                b |= LEFT;
            }
            if g.sThumbLX > DEAD {
                b |= RIGHT;
            }
            if g.sThumbLY > DEAD {
                b |= UP;
            }
            if g.sThumbLY < -DEAD {
                b |= DOWN;
            }
            return b;
        }
    }
    0
}

#[cfg(not(windows))]
fn pad() -> u16 {
    0
}

impl LauncherApp {
    pub(crate) fn big_picture_toggle(&mut self, ctx: &egui::Context, on: bool) {
        self.bp.on = on;
        self.bp.plugin = None;
        crate::winframe::FULL.store(on, std::sync::atomic::Ordering::Relaxed);
        ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(on));
    }

    pub(crate) fn big_picture_ui(&mut self, ctx: &egui::Context, net: &NetState) {
        // The games: installed ones first (by last launch), or all of them.
        let map = self.row_map(net);
        let rows = match &self.bp.rows {
            Some((m, all, rows)) if Arc::ptr_eq(m, &map) && *all == self.bp.all => rows.clone(),
            _ => {
                let mut rows: Vec<_> = map.values().filter(|r| self.bp.all || r.installed).cloned().collect();
                rows.sort_by_cached_key(|r| (!r.installed, std::cmp::Reverse(r.last_played), r.name.to_lowercase()));
                let rows = Arc::new(rows);
                self.bp.rows = Some((map, self.bp.all, rows.clone()));
                rows
            }
        };
        // "Install game?" is open: the keys belong to it.
        let asking = self.install_asked();
        let now = ctx.input(|i| i.time);
        // Input: controller and keyboard, a held direction repeats every 0.18 s.
        // Only while the window is in front: in a game the same buttons must not start or close anything
        // here. What is held when the window comes back does not count as pressed.
        let front = ctx.input(|i| i.focused);
        let buttons = if front { pad() } else { u16::MAX };
        let (pressed, held_dir) = if front { (buttons & !self.bp.held, buttons & (UP | DOWN | LEFT | RIGHT)) } else { (0, 0) };
        let mut dir = pressed & (UP | DOWN | LEFT | RIGHT);
        // The controller is polled while Big Picture is open.
        ctx.request_repaint_after(std::time::Duration::from_millis(if front { 50 } else { 500 }));
        if held_dir != 0 && pressed & held_dir == 0 && now >= self.bp.repeat_at {
            dir = held_dir;
        }
        if dir != 0 {
            self.bp.repeat_at = now + if pressed & held_dir != 0 { 0.4 } else { 0.18 };
        }
        self.bp.held = buttons;
        // X / P: the pages of plugins made for Big Picture, one after another.
        let pages = self.plugin_big_pages();
        if !asking && !pages.is_empty() && (pressed & X != 0 || !ctx.wants_keyboard_input() && ctx.input(|i| i.key_pressed(egui::Key::P))) {
            let at = self.bp.plugin.as_ref().and_then(|id| pages.iter().position(|p| p.0 == *id));
            self.bp.plugin = pages.get(at.map_or(0, |i| i + 1)).map(|p| p.0.clone());
        }
        if let Some(id) = self.bp.plugin.clone().filter(|id| pages.iter().any(|p| p.0 == *id)) {
            if !asking {
                self.big_plugin(ctx, net, &id, dir, pressed);
                return;
            }
        }
        let key = |k| ctx.input(|i| i.key_pressed(k));
        if key(egui::Key::ArrowLeft) {
            dir |= LEFT;
        }
        if key(egui::Key::ArrowRight) {
            dir |= RIGHT;
        }
        if key(egui::Key::ArrowUp) {
            dir |= UP;
        }
        if key(egui::Key::ArrowDown) {
            dir |= DOWN;
        }
        let mut play = pressed & A != 0 || key(egui::Key::Enter);
        let mut back = pressed & B != 0 || key(egui::Key::Escape) || key(egui::Key::Backspace);
        let mut toggle_all = pressed & Y != 0 || key(egui::Key::Tab);
        if asking {
            if play || back {
                self.answer_install(play, net);
            }
            (dir, play, back, toggle_all) = (0, false, false, false);
        }

        let screen = ctx.screen_rect();
        // Whole columns over the full width: the covers grow or shrink a little to fit.
        let (gap, wide) = (30.0, screen.width() - 80.0);
        let cols = ((wide + gap) / (200.0 + gap)).round().max(2.0) as usize;
        let tile_w = (wide - gap * (cols - 1) as f32) / cols as f32;
        if !rows.is_empty() {
            let n = rows.len();
            let s = self.bp.sel.min(n - 1);
            self.bp.sel = match () {
                _ if dir & LEFT != 0 => s.saturating_sub(1),
                _ if dir & RIGHT != 0 => (s + 1).min(n - 1),
                _ if dir & UP != 0 => s.saturating_sub(cols),
                _ if dir & DOWN != 0 => (s + cols).min(n - 1),
                _ => s,
            };
        }
        if toggle_all {
            self.bp.all = !self.bp.all;
            self.bp.sel = 0;
        }
        if back {
            self.big_picture_toggle(ctx, false);
            return;
        }
        let chosen = rows.get(self.bp.sel).cloned();
        if play {
            if let Some(r) = &chosen {
                if r.ready {
                    self.start(r.appid, ctx);
                } else if !r.installed {
                    self.ask_install(r.appid, r.name.clone());
                }
            }
        }

        let hint = tr!("A / Enter - играть    Y / Tab - все игры    B / Esc - выйти", "A / Enter - play    Y / Tab - all games    B / Esc - exit");
        hints(ctx, &if pages.is_empty() { hint.to_string() } else { format!("{}    {hint}", tr!("X / P - плагины", "X / P - plugins")) });
        // The background is the picture of the chosen game under a dark veil, as in Steam's Big Picture.
        let back = ctx.layer_painter(egui::LayerId::background());
        back.rect_filled(screen, 0.0, theme::TOP());
        if let Some(crate::covers::Cover::Ready(t)) = chosen.as_ref().map(|r| self.covers.hero(r.appid)) {
            let s = t.size_vec2();
            let h = (screen.width() * s.y / s.x).max(screen.height() * 0.55);
            let part = (screen.width() / (h * s.x / s.y)).min(1.0);
            let top = egui::Rect::from_min_size(screen.min, egui::vec2(screen.width(), h));
            back.image(t.id(), top, egui::Rect::from_min_max(egui::pos2(0.5 - part / 2.0, 0.0), egui::pos2(0.5 + part / 2.0, 1.0)), egui::Color32::from_gray(150));
            let c = theme::TOP();
            theme::vgradient_rect(&back, top.expand(1.0), egui::Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), 90), c);
        }
        egui::CentralPanel::default().frame(egui::Frame::none().inner_margin(egui::Margin { left: 40.0, right: 40.0, top: 24.0, bottom: 0.0 })).show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("VAPORUST").font(theme::semibold(28.0)).color(egui::Color32::WHITE));
                ui.add_space(16.0);
                ui.label(egui::RichText::new(if self.bp.all { tr!("Все игры", "All games") } else { tr!("Установленные", "Installed") }).size(20.0).color(theme::ACCENT()));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let t = chrono::Local::now().format("%H:%M").to_string();
                    ui.label(egui::RichText::new(t).size(24.0).color(egui::Color32::WHITE));
                });
            });
            ui.add_space(10.0);
            // The chosen game: name, hours, what A does.
            if let Some(r) = &chosen {
                ui.label(egui::RichText::new(crate::richtext::fix(ui, &r.name)).font(theme::semibold(30.0)).color(egui::Color32::WHITE));
                let hours = r.playtime_min.map(|m| trf!("{:.1} ч в игре", "{:.1} h played", m as f32 / 60.0)).unwrap_or_default();
                let action = if self.launching.load(std::sync::atomic::Ordering::Relaxed) {
                    self.launch_status.locked().clone()
                } else if r.ready {
                    tr!("A - Играть", "A - Play").to_string()
                } else if r.installed {
                    tr!("Загружается", "Downloading").to_string()
                } else {
                    tr!("A - Установить", "A - Install").to_string()
                };
                let line = if hours.is_empty() { action } else { format!("{hours}    {action}") };
                ui.label(egui::RichText::new(line).size(18.0).color(theme::TEXT2));
            }
            ui.add_space(12.0);
            let tile = egui::vec2(tile_w, tile_w * 1.5);
            let rows_n = rows.len().div_ceil(cols);
            let sel_row = self.bp.sel / cols;
            egui::ScrollArea::vertical().auto_shrink([false, false]).scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden).show(ui, |ui| {
                for row in 0..rows_n {
                    let line = ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = gap;
                        for c in 0..cols {
                            let i = row * cols + c;
                            let Some(r) = rows.get(i) else { break };
                            let sel = i == self.bp.sel;
                            let (rect, resp) = ui.allocate_exact_size(tile, egui::Sense::click());
                            let rect = if sel { rect } else { rect.shrink(6.0) };
                            // Rows outside the screen: no covers are loaded for them.
                            if !ui.is_rect_visible(rect) {
                                continue;
                            }
                            match self.covers.get(r.appid) {
                                crate::covers::Cover::Ready(t) => {
                                    let tint = if r.installed { egui::Color32::WHITE } else { egui::Color32::from_gray(140) };
                                    ui.painter().image(t.id(), rect, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), tint);
                                }
                                _ => {
                                    ui.painter().rect_filled(rect, 4.0, theme::CARD());
                                    let g = ui.painter().layout(r.name.clone(), egui::FontId::proportional(16.0), egui::Color32::WHITE, rect.width() - 16.0);
                                    ui.painter().galley(rect.center() - g.size() / 2.0, g, egui::Color32::WHITE);
                                }
                            }
                            if sel {
                                ui.painter().rect_stroke(rect, 4.0, egui::Stroke::new(4.0_f32, theme::ACCENT()));
                            }
                            if resp.clicked() {
                                self.bp.sel = i;
                            }
                            if resp.double_clicked() && r.ready {
                                self.start(r.appid, ctx);
                            }
                        }
                    });
                    if row == sel_row && dir != 0 {
                        line.response.scroll_to_me(Some(egui::Align::Center));
                    }
                    ui.add_space(24.0);
                }
            });
            ui.add_space(4.0);
        });

    }

    /// A plugin's page: arrows move the focus, A presses, B goes back to the games.
    fn big_plugin(&mut self, ctx: &egui::Context, net: &NetState, id: &str, dir: u16, pressed: u16) {
        if pressed & B != 0 || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.bp.plugin = None;
            return;
        }
        // Arrows move the focus only when something has it: the first press takes the first widget.
        let nothing = ctx.memory(|m| m.focused()).is_none();
        for (button, key) in [(UP, egui::Key::ArrowUp), (DOWN, egui::Key::ArrowDown), (LEFT, egui::Key::ArrowLeft), (RIGHT, egui::Key::ArrowRight)] {
            if dir & button != 0 {
                self.bp.keys.push(if nothing { egui::Key::Tab } else { key });
                break;
            }
            if nothing && ctx.input(|i| i.key_pressed(key)) {
                self.bp.keys.push(egui::Key::Tab);
                break;
            }
        }
        if pressed & A != 0 {
            self.bp.keys.push(egui::Key::Enter);
        }
        hints(ctx, tr!("A / Enter - нажать    X / P - следующая страница    B / Esc - к играм", "A / Enter - press    X / P - next page    B / Esc - back to the games"));
        egui::CentralPanel::default().frame(egui::Frame::none().fill(theme::TOP()).inner_margin(egui::Margin::symmetric(40.0, 24.0))).show(ctx, |ui| {
            for font in ui.style_mut().text_styles.values_mut() {
                font.size *= 1.3;
            }
            self.plugin_page(ui, net, id, plugins::View::BigPicture);
        });
    }
}

/// Hints at the bottom, as Steam's Big Picture: on their own strip, not over the covers.
fn hints(ctx: &egui::Context, text: &str) {
    egui::TopBottomPanel::bottom("bp_hints").show_separator_line(false).frame(egui::Frame::none().fill(theme::TOP()).inner_margin(egui::Margin::symmetric(40.0, 12.0))).show(ctx, |ui| {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            // "A / Enter - play": the button in a white circle, then the key and what it does.
            for part in text.split("    ").collect::<Vec<_>>().into_iter().rev() {
                let Some((button, rest)) = part.split_once(" / ") else { continue };
                ui.label(egui::RichText::new(rest).size(16.0).color(theme::TEXT2));
                let (r, _) = ui.allocate_exact_size(egui::vec2(24.0, 24.0), egui::Sense::hover());
                ui.painter().circle_filled(r.center(), 11.5, theme::TEXT);
                ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, button, theme::semibold(14.0), theme::TOP());
                ui.add_space(16.0);
            }
        });
    });
}
