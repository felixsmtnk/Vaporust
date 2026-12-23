//! "View -> Small Mode", as in Steam: a narrow window with nothing but the game list.

use eframe::egui::{self, RichText};

use crate::net::NetState;
use crate::{libview, theme, LauncherApp, Row, View};

/// The smallest window of the mode, in points.
pub const MIN: egui::Vec2 = egui::vec2(260.0, 360.0);

/// What to return to.
pub struct Small {
    size: egui::Vec2,
    maximized: bool,
    /// The game chosen in the list.
    pick: Option<u32>,
}

impl LauncherApp {
    pub(crate) fn small_on(&mut self, ctx: &egui::Context) {
        let (size, maximized) = ctx.input(|i| (i.screen_rect().size(), i.viewport().maximized.unwrap_or(false)));
        self.small = Some(Small { size, maximized, pick: self.lib_page });
        self.close_extras(View::Library);
        self.view = View::Library;
        self.lib_page = None;
        self.collections_page = false;
        if maximized {
            ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(false));
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::MinInnerSize(MIN));
        ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(300.0, size.y.clamp(MIN.y, 720.0))));
    }

    pub(crate) fn small_off(&mut self, ctx: &egui::Context) {
        let Some(s) = self.small.take() else { return };
        // The usual minimum size is sent again by zoom_tick.
        self.min_ppp_sent = 0.0;
        ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(s.size));
        if s.maximized {
            ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(true));
        }
    }

    /// Any other page (properties, the store, a notification) needs the whole window.
    pub(crate) fn small_tick(&mut self, ctx: &egui::Context) {
        if self.small.is_some() && (self.view != View::Library || self.lib_page.is_some() || self.collections_page) {
            self.small_off(ctx);
        }
    }

    pub(crate) fn small_title(&mut self, ui: &mut egui::Ui, net: &NetState) {
        ui.horizontal(|ui| {
            ui.set_height(28.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                crate::winframe::window_buttons(ui, 28.0);
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    if theme::text_link(ui, tr!("Большой режим", "Large Mode")).clicked() {
                        let ctx = ui.ctx().clone();
                        self.small_off(&ctx);
                    }
                    if net.offline {
                        ui.add_space(8.0);
                        ui.label(RichText::new(tr!("не в сети", "offline")).size(12.0).color(theme::WEAK));
                    }
                });
            });
        });
    }

    /// The list; a click only chooses the game, its page is for the large window.
    pub(crate) fn small_list(&mut self, ui: &mut egui::Ui, net: &NetState, rows: &[Row], vc: &libview::Ctx) -> Option<libview::Action> {
        // The chosen game is highlighted the way an open page is.
        self.lib_page = self.small.as_ref().and_then(|s| s.pick);
        let clicked = self.library_sidebar(ui, net, rows, vc);
        // "Home" clears the choice.
        let pick = self.lib_page.take();
        if let Some(s) = &mut self.small {
            s.pick = pick;
        }
        match clicked {
            Some(libview::Action::Page(id)) if self.small.is_some() => {
                if let Some(s) = &mut self.small {
                    s.pick = Some(id);
                }
                None
            }
            a => a,
        }
    }

    pub(crate) fn small_bottom(&mut self, ctx: &egui::Context, rows: &[Row], vc: &libview::Ctx, out: &mut Option<libview::Action>) {
        let Some(r) = self.small.as_ref().and_then(|s| s.pick).and_then(|id| rows.iter().find(|r| r.appid == id)) else { return };
        let frame = egui::Frame::none().fill(theme::TOP()).inner_margin(egui::Margin::symmetric(8.0, 7.0));
        egui::TopBottomPanel::bottom("small_game").frame(frame).show_separator_line(false).show(ctx, |ui| {
            ui.add(egui::Label::new(RichText::new(&r.name).font(theme::semibold(13.5)).color(egui::Color32::WHITE)).truncate());
            if vc.status_app == Some(r.appid) && !vc.status.is_empty() {
                ui.label(RichText::new(vc.status).size(12.0).color(theme::WEAK));
            }
            ui.horizontal(|ui| {
                libview::big_main_button(ui, r, vc, out);
                if theme::text_link(ui, tr!("Подробнее", "Details")).clicked() {
                    self.lib_page = Some(r.appid);
                }
            });
        });
    }
}
