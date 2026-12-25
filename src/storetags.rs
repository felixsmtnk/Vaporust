//! "Popular user-defined tags" of a game: which there are, the own ones, a field to add one.

use crate::util::Locked as _;
use std::sync::Mutex;

use eframe::egui::{self, RichText};

use crate::net::Cmd;
use crate::store::{StoreCmd, StoreState};
use crate::theme;

struct Ui {
    appid: u32,
    text: String,
}

static OPEN: Mutex<Option<Ui>> = Mutex::new(None);

pub fn open(appid: u32) {
    *OPEN.locked() = Some(Ui { appid, text: String::new() });
}

/// Steam takes tags of up to 20 letters without these signs.
fn clean(s: &str) -> String {
    s.chars().filter(|c| !matches!(c, '<' | '>' | '"' | ',')).collect::<String>().trim().chars().take(20).collect()
}

/// A tag and the plus (minus) at its right side as one piece: a row never tears them apart.
fn pair(ui: &mut egui::Ui, name: &str, on: bool) -> (egui::Response, egui::Response) {
    let g = ui.painter().layout_no_wrap(name.to_string(), egui::FontId::proportional(12.0), egui::Color32::WHITE);
    let (r, _) = ui.allocate_exact_size(egui::vec2(g.size().x + 40.0, 22.0), egui::Sense::hover());
    let cut = r.right() - 24.0;
    let left = egui::Rect::from_min_max(r.min, egui::pos2(cut - 1.0, r.bottom()));
    let right = egui::Rect::from_min_max(egui::pos2(cut, r.top()), r.max);
    let a = ui.interact(left, ui.id().with(("tag", name)), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
    let b = ui.interact(right, ui.id().with(("own", name)), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
    let bg = |r: &egui::Response| if r.hovered() { theme::LINK } else { egui::Color32::from_rgb(31, 53, 72) };
    let fg = |r: &egui::Response| if r.hovered() { egui::Color32::WHITE } else { theme::LINK };
    ui.painter().rect_filled(left, 2.0, bg(&a));
    ui.painter().rect_filled(right, 2.0, if on && !b.hovered() { theme::ACCENT() } else { bg(&b) });
    ui.painter().galley_with_override_text_color(egui::pos2(left.left() + 8.0, left.center().y - g.size().y / 2.0), g, fg(&a));
    let c = right.center();
    let s = egui::Stroke::new(1.5_f32, if on { egui::Color32::WHITE } else { fg(&b) });
    ui.painter().line_segment([c - egui::vec2(4.0, 0.0), c + egui::vec2(4.0, 0.0)], s);
    if !on {
        ui.painter().line_segment([c - egui::vec2(0.0, 4.0), c + egui::vec2(0.0, 4.0)], s);
    }
    (a, b)
}

/// The window, if it is open. True - show the games with the returned tag.
pub fn window(ctx: &egui::Context, st: &StoreState, cmds: &mut Vec<Cmd>) -> Option<(u32, String)> {
    let mut open = OPEN.locked();
    let u = open.as_mut()?;
    let app = st.apps.get(&u.appid)?;
    if st.tags.is_empty() && st.first_ask("tags") {
        cmds.push(Cmd::Store(StoreCmd::Tags));
    }
    let mine: Vec<String> = st.extras.get(&u.appid).and_then(|e| e.page.as_ref()).map(|p| p.my_tags.clone()).unwrap_or_default();
    let popular: Vec<(u32, String)> = app.tags.iter().filter_map(|t| Some((t.id, t.name.clone()?))).collect();
    let id_of = |name: &str| popular.iter().chain(st.tags.iter()).find(|t| t.1.to_lowercase() == name.to_lowercase()).map(|t| t.0);
    let (mut close, mut go) = (theme::esc(ctx), None);
    let mut set: Option<(String, bool)> = None;
    let title = trf!("Метки: {}", "Tags: {}", app.name);
    theme::dialog(ctx, "store_tags_win", &title, 560.0, |ui| {
        ui.add(egui::Label::new(RichText::new(tr!("Метки игроков помогают другим найти игру. Плюс рядом с меткой ставит ее и от вас.", "Tags by players help others find the game. The plus beside a tag puts it from you too.")).size(12.5).color(theme::TEXT2)).wrap());
        ui.add_space(10.0);
        theme::caps_title(ui, tr!("Популярные метки", "Popular tags"), None);
        egui::ScrollArea::vertical().id_salt("tags_win").max_height(230.0).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(8.0, 6.0);
                for (id, name) in &popular {
                    let on = mine.iter().any(|t| t.to_lowercase() == name.to_lowercase());
                    let (tag, own) = pair(ui, name, on);
                    if tag.on_hover_text(tr!("Игры с этой меткой", "Games with this tag")).clicked() {
                        go = Some((*id, name.clone()));
                    }
                    let own = own.on_hover_text(if on { tr!("Убрать свою метку", "Take your tag off") } else { tr!("Поставить и от себя", "Put it from you too") });
                    if crate::exp::clicked(&own, tr!("Свои метки игр", "Own game tags")) {
                        set = Some((name.clone(), !on));
                    }
                }
            });
        });
        ui.add_space(12.0);
        theme::caps_title(ui, tr!("Ваши метки", "Your tags"), Some(mine.len()));
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
            if mine.is_empty() {
                ui.label(RichText::new(tr!("Вы еще не ставили метки этой игре.", "You have not tagged this game yet.")).size(12.5).color(theme::WEAK));
            }
            for name in &mine {
                let r = crate::storewin::tag_chip(ui, &format!("{name}  x")).on_hover_text(tr!("Убрать", "Remove"));
                if crate::exp::clicked(&r, tr!("Свои метки игр", "Own game tags")) {
                    set = Some((name.clone(), false));
                }
            }
        });
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let field = ui.add(egui::TextEdit::singleline(&mut u.text).hint_text(tr!("Новая метка", "A new tag")).desired_width(260.0).char_limit(20).margin(egui::Margin::symmetric(8.0, 5.0)));
            let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let text = clean(&u.text);
            if (crate::exp::button(ui, tr!("Добавить", "Add")).clicked() || enter && crate::exp::on()) && !text.is_empty() {
                set = Some((text, true));
                u.text.clear();
            }
        });
        // Known tags that begin like the typed text.
        let q = u.text.trim().to_lowercase();
        if q.chars().count() >= 2 {
            let hints: Vec<&(u32, String)> = st.tags.iter().filter(|t| t.1.to_lowercase().starts_with(&q)).take(8).collect();
            ui.horizontal_wrapped(|ui| {
                for h in hints {
                    if theme::text_link(ui, &h.1).clicked() {
                        u.text = h.1.clone();
                    }
                }
            });
        }
        if let Some(e) = &st.error {
            ui.colored_label(theme::ERROR, e);
        }
        theme::dialog_buttons(ui, |ui| {
            if ui.button(tr!("Готово", "Done")).clicked() {
                close = true;
            }
        });
    });
    if let Some((name, on)) = set {
        let id = id_of(&name);
        cmds.push(Cmd::Store(StoreCmd::Tag { appid: u.appid, name, id, on }));
    }
    if close || go.is_some() {
        *open = None;
    }
    go
}
