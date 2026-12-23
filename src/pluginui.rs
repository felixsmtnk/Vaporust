//! Drawing plugin pages: every widget of the plugin API, in the main window and in Big Picture.

use crate::theme;
use crate::theme::QuietImage;
use eframe::egui;
use plugins::{ChartKind, Tone, Widget};
use std::collections::HashMap;

/// What the user did on a page.
pub enum PageEvent {
    Click(String),
    Input(String, String),
    Toggle(String, bool),
    Select(String, String),
    Slider(String, f64),
    Game(u32),
    /// A link: page of Vaporust and its argument.
    Go(String, Option<String>),
}

/// Fields being edited: what the script gave and what is in the field now, by (plugin, field).
#[derive(Default)]
pub struct Edits {
    texts: HashMap<(String, String), (String, String)>,
    numbers: HashMap<(String, String), (f64, f64)>,
}

impl Edits {
    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

pub struct Page<'a> {
    pub plugin: &'a str,
    /// Sites its pictures may come from (besides Steam's).
    pub sites: &'a [String],
    pub rows: &'a HashMap<u32, crate::Row>,
    /// Picture address of a friend (or the user).
    pub avatar: &'a dyn Fn(u64) -> Option<String>,
    /// Shown in Big Picture: choices are buttons, they work with a controller.
    pub big: bool,
    pub edits: &'a mut Edits,
    pub events: Vec<PageEvent>,
}

fn tone(t: Tone) -> egui::Color32 {
    match t {
        Tone::Neutral => theme::TEXT2,
        Tone::Accent => theme::LINK,
        Tone::Good => theme::GOOD,
        Tone::Warn => theme::WARN,
        Tone::Bad => theme::ERROR,
    }
}

impl Page<'_> {
    pub fn draw_all(&mut self, ui: &mut egui::Ui, widgets: &[Widget]) {
        for w in widgets {
            self.draw(ui, w);
        }
    }

    fn key(&self, id: &str) -> (String, String) {
        (self.plugin.to_string(), id.to_string())
    }

    fn draw(&mut self, ui: &mut egui::Ui, w: &Widget) {
        match w {
            Widget::Heading(t) => {
                ui.add_space(4.0);
                ui.label(egui::RichText::new(t).font(theme::semibold(17.0)).color(egui::Color32::WHITE));
            }
            Widget::Text(t) => {
                ui.label(t);
            }
            Widget::Muted(t) => {
                ui.weak(t);
            }
            Widget::Button { id, text } => {
                if ui.button(text).clicked() {
                    self.events.push(PageEvent::Click(id.clone()));
                }
            }
            Widget::Stat { label, value } => self.metric(ui, label, value, None, Tone::Neutral, ""),
            Widget::Metric { label, value, change, tone, hint } => self.metric(ui, label, value, change.as_deref(), *tone, hint),
            Widget::Separator => {
                ui.separator();
            }
            Widget::Row(items) => {
                ui.horizontal_wrapped(|ui| {
                    for i in items {
                        self.draw(ui, i);
                        ui.add_space(12.0);
                    }
                });
            }
            Widget::Card { title, items } => {
                theme::block(ui, |ui| {
                    ui.set_width(ui.available_width());
                    if !title.is_empty() {
                        theme::caps_title(ui, title, None);
                    }
                    self.draw_all(ui, items);
                });
            }
            Widget::Section { title, items } => {
                ui.add_space(8.0);
                theme::caps_title(ui, title, None);
                self.draw_all(ui, items);
            }
            Widget::Grid { columns, items } => {
                // Narrow window: fewer columns, so that nothing is squeezed.
                let n = (*columns).min((ui.available_width() / 150.0) as usize).max(1);
                for line in items.chunks(n) {
                    ui.columns(n, |cols| {
                        for (ui, w) in cols.iter_mut().zip(line) {
                            self.draw(ui, w);
                        }
                    });
                }
            }
            Widget::Progress(v) => {
                theme::progress(ui, *v, 300.0, None);
            }
            Widget::Game(appid) => {
                let name = self.rows.get(appid).map(|r| r.name.clone()).unwrap_or_else(|| appid.to_string());
                ui.horizontal(|ui| {
                    theme::game_tile(ui, egui::vec2(184.0, 69.0), &format!("https://shared.fastly.steamstatic.com/store_item_assets/steam/apps/{appid}/capsule_184x69.jpg"), "");
                    if ui.link(name).clicked() {
                        self.events.push(PageEvent::Game(*appid));
                    }
                });
            }
            Widget::Input { id, value, hint } => {
                let (given, text) = self.edits.texts.entry((self.plugin.to_string(), id.clone())).or_insert_with(|| (value.clone(), value.clone()));
                // The script put another value into the field.
                if given != value {
                    (*given, *text) = (value.clone(), value.clone());
                }
                let r = ui.add(egui::TextEdit::singleline(text).hint_text(hint.as_str()).desired_width(300.0));
                if r.lost_focus() && (text != given || ui.input(|i| i.key_pressed(egui::Key::Enter))) {
                    given.clone_from(text);
                    self.events.push(PageEvent::Input(id.clone(), text.clone()));
                }
            }
            Widget::Toggle { id, text, value } => {
                let mut on = *value;
                ui.horizontal(|ui| {
                    if theme::toggle(ui, &mut on).changed() {
                        self.events.push(PageEvent::Toggle(id.clone(), on));
                    }
                    ui.label(text);
                });
            }
            Widget::Select { id, label, options, value } => {
                let mut now = value.clone();
                ui.horizontal_wrapped(|ui| {
                    if !label.is_empty() {
                        ui.label(label);
                    }
                    if self.big {
                        for (v, text) in options {
                            ui.selectable_value(&mut now, v.clone(), text);
                        }
                    } else {
                        let shown = options.iter().find(|o| o.0 == *value).map_or("", |o| o.1.as_str());
                        egui::ComboBox::from_id_salt(("plugin_select", self.plugin, id)).selected_text(shown).show_ui(ui, |ui| {
                            for (v, text) in options {
                                ui.selectable_value(&mut now, v.clone(), text);
                            }
                        });
                    }
                });
                if now != *value {
                    self.events.push(PageEvent::Select(id.clone(), now));
                }
            }
            Widget::Tabs { id, items, value } => {
                ui.horizontal_wrapped(|ui| {
                    for (v, text) in items {
                        if theme::tab(ui, v == value, text.as_str()).clicked() && v != value {
                            self.events.push(PageEvent::Select(id.clone(), v.clone()));
                        }
                    }
                });
            }
            Widget::Slider { id, label, min, max, step, value } => {
                let key = self.key(id);
                let (given, now) = self.edits.numbers.entry(key).or_insert((*value, *value));
                if given != value {
                    (*given, *now) = (*value, *value);
                }
                let r = ui.add(egui::Slider::new(now, *min..=*max).step_by(*step).text(label));
                // While it is dragged the script is not asked on every pixel.
                if !r.dragged() && now != given {
                    *given = *now;
                    self.events.push(PageEvent::Slider(id.clone(), *now));
                }
            }
            Widget::Link { text, page, arg } => {
                if ui.link(text).clicked() {
                    self.events.push(PageEvent::Go(page.clone(), arg.clone()));
                }
            }
            Widget::Table { columns, rows } => {
                egui::Grid::new(("ptable", self.plugin, columns.len())).striped(true).show(ui, |ui| {
                    for c in columns {
                        ui.strong(c);
                    }
                    ui.end_row();
                    for r in rows {
                        for c in r {
                            ui.label(c);
                        }
                        ui.end_row();
                    }
                });
            }
            Widget::Pill(t) => theme::plate(ui, t),
            Widget::Badge { text, tone: t } => {
                egui::Frame::none().fill(tone(*t).gamma_multiply(0.18)).rounding(2.0).inner_margin(egui::Margin::symmetric(7.0, 2.0)).show(ui, |ui| {
                    ui.label(egui::RichText::new(text).size(12.0).color(tone(*t)));
                });
            }
            Widget::Image { url, width, height } => {
                // A picture from any other server would carry what the plugin knows in its address.
                if crate::chatfmt::trusted_image(url) || plugins::host_allowed(url, self.sites).is_ok() {
                    ui.add(egui::Image::new(url.as_str()).fit_to_exact_size(egui::vec2(width.clamp(8.0, 800.0), height.clamp(8.0, 800.0))));
                }
            }
            Widget::Avatar { steam_id, size } => {
                let (rect, _) = ui.allocate_exact_size(egui::Vec2::splat(*size), egui::Sense::hover());
                ui.painter().rect_filled(rect, 2.0, theme::CARD());
                if let Some(url) = (self.avatar)(*steam_id) {
                    egui::Image::new(url).paint_quiet(ui, rect);
                }
            }
            Widget::Empty { title, text, .. } => {
                ui.vertical_centered(|ui| {
                    ui.add_space(24.0);
                    ui.label(egui::RichText::new(title).font(theme::semibold(16.0)).color(theme::TEXT));
                    ui.weak(text);
                    ui.add_space(24.0);
                });
            }
            Widget::Loading(t) => {
                ui.horizontal(|ui| {
                    crate::spin::spinner(ui);
                    ui.weak(t);
                });
            }
            Widget::Chart { kind, values, labels, height } => chart(ui, *kind, values, labels, *height),
            Widget::Sparkline(values) => {
                let (r, _) = ui.allocate_exact_size(egui::vec2(90.0, 22.0), egui::Sense::hover());
                line(ui.painter(), r.shrink(2.0), values);
            }
            Widget::Tooltip { text, item } => {
                let r = ui.scope(|ui| self.draw(ui, item)).response;
                // Not `on_hover_text`: a button inside takes the pointer for itself.
                if !text.is_empty() && ui.rect_contains_pointer(r.rect) {
                    egui::show_tooltip_text(ui.ctx(), ui.layer_id(), r.id.with("tip"), text);
                }
            }
        }
    }

    fn metric(&self, ui: &mut egui::Ui, label: &str, value: &str, change: Option<&str>, t: Tone, hint: &str) {
        ui.vertical(|ui| {
            ui.weak(label);
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(value).font(theme::semibold(20.0)).color(egui::Color32::WHITE));
                if let Some(c) = change {
                    ui.label(egui::RichText::new(c).size(13.0).color(tone(t)));
                }
            });
            if !hint.is_empty() {
                ui.label(egui::RichText::new(hint).size(11.5).color(theme::DIM));
            }
        });
    }
}

/// Lowest and highest value, zero included for bars; never the same.
fn range(values: &[f64], zero: bool) -> (f64, f64) {
    let start = if zero { (0.0, 0.0) } else { (f64::INFINITY, f64::NEG_INFINITY) };
    let (lo, hi) = values.iter().fold(start, |(a, b), v| (a.min(*v), b.max(*v)));
    if hi - lo > f64::EPSILON { (lo, hi) } else { (lo - 0.5, lo + 0.5) }
}

fn line(p: &egui::Painter, r: egui::Rect, values: &[f64]) {
    if values.len() < 2 {
        return;
    }
    let (lo, hi) = range(values, false);
    let step = r.width() / (values.len() - 1) as f32;
    let points = values.iter().enumerate().map(|(i, v)| egui::pos2(r.left() + step * i as f32, r.bottom() - r.height() * ((v - lo) / (hi - lo)) as f32)).collect();
    p.add(egui::Shape::line(points, egui::Stroke::new(1.5_f32, theme::ACCENT())));
}

fn chart(ui: &mut egui::Ui, kind: ChartKind, values: &[f64], labels: &[String], height: f32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width().min(900.0), height), egui::Sense::hover());
    let p = ui.painter_at(rect);
    p.rect_filled(rect, 2.0, theme::TRACK);
    if values.is_empty() {
        return;
    }
    let names = if labels.is_empty() { 0.0 } else { 16.0 };
    let area = egui::Rect::from_min_max(rect.min + egui::vec2(8.0, 8.0), rect.max - egui::vec2(8.0, 8.0 + names));
    let step = area.width() / values.len() as f32;
    let center = |i: usize| area.left() + step * (i as f32 + 0.5);
    match kind {
        ChartKind::Line => line(&p, area, values),
        ChartKind::Bar => {
            let (lo, hi) = range(values, true);
            let y = |v: f64| area.bottom() - area.height() * ((v - lo) / (hi - lo)) as f32;
            for (i, v) in values.iter().enumerate() {
                let half = (step * 0.35).clamp(0.5, 40.0);
                let bar = egui::Rect::from_two_pos(egui::pos2(center(i) - half, y(0.0)), egui::pos2(center(i) + half, y(*v)));
                p.rect_filled(bar, 1.0, theme::ACCENT());
            }
        }
    }
    // Labels under the values, only as many as fit.
    let font = egui::FontId::proportional(11.0);
    let mut free = f32::NEG_INFINITY;
    for (i, l) in labels.iter().take(values.len()).enumerate() {
        let g = p.layout_no_wrap(crate::util::excerpt(l, 18), font.clone(), theme::WEAK);
        let x = (center(i) - g.size().x / 2.0).clamp(rect.left() + 2.0, (rect.right() - g.size().x - 2.0).max(rect.left() + 2.0));
        if x > free {
            free = x + g.size().x + 8.0;
            p.galley(egui::pos2(x, area.bottom() + 3.0), g, theme::WEAK);
        }
    }
    // The value under the pointer.
    if let Some(pos) = ui.input(|i| i.pointer.hover_pos()).filter(|q| area.contains(*q) && ui.rect_contains_pointer(rect)) {
        let i = (((pos.x - area.left()) / step) as usize).min(values.len() - 1);
        let name = labels.get(i).map(|l| format!("{l}: ")).unwrap_or_default();
        egui::show_tooltip_text(ui.ctx(), ui.layer_id(), ui.id().with("chart_tip"), format!("{name}{}", plugins::format_number((values[i] * 100.0).round() / 100.0)));
    }
}
