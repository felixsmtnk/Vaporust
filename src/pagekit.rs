//! Parts shared by the community pages about a person (profile editor, content, badges, inventory,
//! friends): the background, the head plate "avatar, name > section", form titles and fields.

use crate::util::Shared as _;
use crate::net::NetState;
use crate::theme;
use eframe::egui::{self, Color32};

/// The background of community pages: slate at the top, darker below. Drawn first.
/// The friends pages are sea-blue on Steam.
pub fn community_bg(ui: &egui::Ui, blue: bool) {
    let r = ui.max_rect().expand(8.0).intersect(ui.clip_rect());
    let top = theme::lerp_color(theme::BG(), if blue { Color32::from_rgb(30, 84, 108) } else { Color32::from_rgb(38, 52, 70) }, 0.62);
    let low = theme::lerp_color(theme::BG(), if blue { Color32::from_rgb(24, 44, 64) } else { Color32::from_rgb(27, 36, 49) }, 0.62);
    let cut = egui::Rect::from_min_max(r.min, egui::pos2(r.right(), (r.top() + 320.0).min(r.bottom())));
    ui.painter().rect_filled(r, 0.0, low);
    theme::vgradient_rect(ui.painter(), cut, top, low);
}

/// Name and avatar of a person: the own profile, the friends list or what is known already.
pub fn who(net: &NetState, id: u64, known: &str) -> (String, String) {
    let p = net.profiles.get(&id).and_then(|p| p.as_ref().ok());
    let mut name = p.and_then(|p| p.persona_name.clone()).filter(|n| !n.trim().is_empty()).unwrap_or_else(|| known.to_string());
    if name.trim().is_empty() {
        name = net.roster.reading().get(&id).and_then(|f| f.persona_name.clone()).unwrap_or_default();
    }
    if name.trim().is_empty() {
        name = crate::social::unknown_name();
    }
    // Friends: the picture is known from the friends list before their profile is asked for.
    let avatar = p.and_then(|p| p.avatar_url.clone()).or_else(|| {
        let r = net.roster.reading();
        r.get(&id).and_then(|f| f.avatar_hash.as_ref()).map(|h| format!("https://avatars.fastly.steamstatic.com/{h}.jpg"))
    });
    (name, avatar.unwrap_or_default())
}

/// The head plate of such a page: the framed avatar, the name and "> Section". `right` adds controls
/// at the right edge. True - the name or the avatar was clicked (to the profile).
pub fn owner_head(ui: &mut egui::Ui, id: u64, name: &str, avatar: &str, section: &str, right: impl FnOnce(&mut egui::Ui)) -> bool {
    let w = ui.available_width();
    let (r, _) = ui.allocate_exact_size(egui::vec2(w, 68.0), egui::Sense::hover());
    theme::gradient_rect(ui.painter(), r, Color32::from_rgba_unmultiplied(120, 150, 190, 34), Color32::from_rgba_unmultiplied(120, 150, 190, 10));
    let mut hit = false;
    let mut c = ui.new_child(egui::UiBuilder::new().max_rect(r.shrink2(egui::vec2(12.0, 8.0))).layout(egui::Layout::right_to_left(egui::Align::Center)));
    right(&mut c);
    c.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        let (a, resp) = ui.allocate_exact_size(egui::vec2(52.0, 52.0), egui::Sense::click());
        let pic = a.shrink(4.0);
        ui.painter().rect_filled(pic, 0.0, theme::CARD());
        crate::looks::person(ui, pic, id, avatar);
        ui.add_space(4.0);
        let n = ui.add(egui::Label::new(egui::RichText::new(crate::richtext::fix(ui, name)).size(21.0).color(Color32::WHITE)).truncate().sense(egui::Sense::click()));
        if !section.is_empty() {
            ui.add(egui::Label::new(egui::RichText::new(format!("»  {section}")).size(14.0).color(theme::TEXT)).truncate());
        }
        hit = resp.union(n).on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tr!("К профилю", "To the profile")).clicked();
    });
    ui.add_space(12.0);
    hit
}

/// The title of a form page with a line of explanation under it.
pub fn form_title(ui: &mut egui::Ui, title: &str, text: &str) {
    ui.label(egui::RichText::new(title).font(theme::semibold(20.0)).color(Color32::WHITE));
    if !text.is_empty() {
        ui.add(egui::Label::new(egui::RichText::new(text).size(13.0).color(theme::TEXT2)).wrap());
    }
    ui.add_space(12.0);
}

/// A section of a form: capitals with a line after them.
pub fn form_section(ui: &mut egui::Ui, title: &str) {
    ui.add_space(14.0);
    let g = ui.painter().layout_job(theme::spaced(&title.to_uppercase(), theme::semibold(12.5), Color32::WHITE, 0.6));
    let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 20.0), egui::Sense::hover());
    let x = r.left() + g.size().x + 10.0;
    ui.painter().galley(egui::pos2(r.left(), r.center().y - g.size().y / 2.0), g, Color32::WHITE);
    ui.painter().hline(x..=r.right(), r.center().y, egui::Stroke::new(1.0_f32, Color32::from_white_alpha(22)));
    ui.add_space(6.0);
}

/// The small caption above a field.
pub fn field_label(ui: &mut egui::Ui, text: &str) {
    ui.add_space(6.0);
    ui.label(egui::RichText::new(text.to_uppercase()).size(11.0).color(theme::WEAK));
}

/// A text field over the whole width.
pub fn field(ui: &mut egui::Ui, text: &mut String, hint: &str) -> egui::Response {
    ui.add(egui::TextEdit::singleline(text).hint_text(hint).margin(egui::Margin::symmetric(8.0, 6.0)).desired_width(ui.available_width() - 16.0))
}

/// "Cancel" and "Save" at the right edge under a form: (cancel, save). Saving changes the account, so
/// with the experimental features off the question about them comes first.
pub fn form_buttons(ui: &mut egui::Ui, changed: bool, ready: bool) -> (bool, bool) {
    ui.add_space(16.0);
    let mut out = (false, false);
    ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), 30.0), egui::Layout::right_to_left(egui::Align::Center), |ui| {
        ui.spacing_mut().button_padding = egui::vec2(34.0, 6.0);
        let save = egui::Button::new(egui::RichText::new(tr!("Сохранить", "Save")).color(Color32::WHITE)).fill(theme::ACCENT());
        out.1 = crate::exp::clicked(&ui.add_enabled(changed && ready, save), tr!("Сохранить профиль", "Save the profile"));
        out.0 = ui.add_enabled(changed, egui::Button::new(tr!("Отмена", "Cancel"))).clicked();
    });
    out
}

/// A card with things to choose: a dark plate with a title.
pub fn card<R>(ui: &mut egui::Ui, title: &str, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    egui::Frame::none().fill(Color32::from_black_alpha(80)).rounding(2.0).inner_margin(egui::Margin::same(14.0)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        if !title.is_empty() {
            ui.label(egui::RichText::new(title).font(theme::semibold(14.0)).color(Color32::WHITE));
            ui.add_space(8.0);
        }
        add(ui)
    })
    .inner
}

/// A drop-down that looks like a link: the value with an arrow (sorting, filters of Steam pages).
pub fn link_menu<V: PartialEq + Clone>(ui: &mut egui::Ui, cur: &mut V, options: &[(V, &str)]) -> bool {
    let name = options.iter().find(|o| o.0 == *cur).map_or("", |o| o.1);
    let mut hit = false;
    let g = ui.painter().layout_no_wrap(name.to_string(), egui::FontId::proportional(13.0), Color32::WHITE);
    let (r, resp) = ui.allocate_exact_size(egui::vec2(g.size().x + 18.0, 22.0), egui::Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let color = if resp.hovered() { Color32::WHITE } else { theme::TEXT };
    ui.painter().galley_with_override_text_color(egui::pos2(r.left(), r.center().y - g.size().y / 2.0), g, color);
    theme::icon_caret(ui.painter(), egui::Rect::from_center_size(egui::pos2(r.right() - 7.0, r.center().y + 1.0), egui::vec2(9.0, 9.0)), color);
    let id = ui.make_persistent_id(("link_menu", resp.id));
    if resp.clicked() {
        ui.memory_mut(|m| m.toggle_popup(id));
    }
    egui::popup::popup_below_widget(ui, id, &resp, egui::PopupCloseBehavior::CloseOnClick, |ui| {
        theme::menu_style(ui);
        ui.set_min_width(150.0);
        for (v, t) in options {
            if theme::menu_check(ui, *v == *cur, t) {
                *cur = v.clone();
                hit = true;
            }
        }
    });
    hit
}

/// A plate of the community pages: Steam's slate blue, a little lighter at the top.
pub fn slate<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    plate(ui, slate_color(0.0), slate_color(1.0), add)
}

/// The slate blue: 0 - the top of a plate, 1 - its bottom.
pub fn slate_color(t: f32) -> Color32 {
    theme::lerp_color(theme::BG(), theme::lerp_color(Color32::from_rgb(52, 84, 118), Color32::from_rgb(36, 58, 84), t), 0.8)
}

/// A dark block of a right column.
pub fn dark<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    plate(ui, Color32::from_black_alpha(120), Color32::from_black_alpha(66), add)
}

fn plate<R>(ui: &mut egui::Ui, top: Color32, low: Color32, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let back = ui.painter().add(egui::Shape::Noop);
    let r = egui::Frame::none().inner_margin(egui::Margin::same(12.0)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        add(ui)
    });
    let mut m = egui::Mesh::default();
    let b = r.response.rect;
    m.colored_vertex(b.left_top(), top);
    m.colored_vertex(b.right_top(), top);
    m.colored_vertex(b.right_bottom(), low);
    m.colored_vertex(b.left_bottom(), low);
    m.add_triangle(0, 1, 2);
    m.add_triangle(0, 2, 3);
    ui.painter().set(back, egui::Shape::mesh(m));
    r.inner
}

/// The small title of a block in a right column.
pub fn side_title(ui: &mut egui::Ui, t: &str) {
    ui.label(egui::RichText::new(t.to_uppercase()).size(11.5).color(theme::WEAK));
    ui.add_space(3.0);
}

/// A row of a right column: the chosen one is a blue bar. `count` stands at the right edge.
pub fn side_row(ui: &mut egui::Ui, on: bool, text: &str, count: &str) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 25.0), egui::Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    if ui.is_rect_visible(r) {
        if on {
            theme::gradient_rect(ui.painter(), r, theme::ACCENT().gamma_multiply(0.55), theme::ACCENT().gamma_multiply(0.12));
        } else if resp.hovered() {
            ui.painter().rect_filled(r, 0.0, Color32::from_white_alpha(12));
        }
        let c = if on || resp.hovered() { Color32::WHITE } else { theme::TEXT2 };
        let n = ui.painter().text(egui::pos2(r.right() - 8.0, r.center().y), egui::Align2::RIGHT_CENTER, count, egui::FontId::proportional(12.0), if on { Color32::WHITE } else { theme::WEAK });
        let g = theme::fit_line(ui, text, egui::FontId::proportional(13.0), c, (n.left() - r.left() - 16.0).max(20.0));
        ui.painter().galley(egui::pos2(r.left() + 8.0, r.center().y - g.size().y / 2.0), g, c);
    }
    resp
}

/// "Left 4 Dead 2 > Guides > Co-op": which part was clicked (the last one is not a link).
pub fn crumbs(ui: &mut egui::Ui, parts: &[&str]) -> Option<usize> {
    let mut hit = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        for (i, p) in parts.iter().enumerate() {
            let last = i + 1 == parts.len();
            let t = egui::RichText::new(crate::richtext::fix(ui, p)).size(12.0).color(theme::WEAK);
            let l = egui::Label::new(t).selectable(false).truncate();
            if last {
                ui.add(l);
            } else {
                if ui.add(l.sense(egui::Sense::click())).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    hit = Some(i);
                }
                ui.label(egui::RichText::new(">").size(11.0).color(theme::DIM));
            }
        }
    });
    ui.add_space(4.0);
    hit
}

pub enum HubGo {
    Store,
    /// A tab of the hub (community.rs).
    Tab(u8),
}

/// The head of every community page of a game: the name, "Store Page", the tabs of the hub.
pub fn hub_head(ui: &mut egui::Ui, name: &str, open: u8) -> Option<HubGo> {
    use crate::community::{FEED, NEWS, WORKSHOP};
    let mut go = None;
    ui.add_space(4.0);
    ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), 34.0), egui::Layout::right_to_left(egui::Align::Center), |ui| {
        if theme::accent_button(ui, tr!("Страница в магазине", "Store Page")).clicked() {
            go = Some(HubGo::Store);
        }
        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
            ui.add(egui::Label::new(egui::RichText::new(crate::richtext::fix(ui, name)).size(24.0).color(Color32::WHITE)).truncate().selectable(false));
        });
    });
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        for (n, t) in [
            (FEED + 1, tr!("Все", "All")),
            (0, tr!("Обсуждения", "Discussions")),
            (FEED + 2, tr!("Скриншоты", "Screenshots")),
            (FEED + 4, tr!("Иллюстрации", "Artwork")),
            (FEED + crate::hub::LIVE, tr!("Трансляции", "Broadcasts")),
            (FEED + 3, tr!("Видео", "Videos")),
            (WORKSHOP, tr!("Мастерская", "Workshop")),
            (NEWS, tr!("Новости", "News")),
            (1, tr!("Руководства", "Guides")),
            (FEED + 10, tr!("Обзоры", "Reviews")),
        ] {
            if theme::tab(ui, open == n, t).clicked() {
                go = Some(HubGo::Tab(n));
            }
        }
    });
    ui.add_space(8.0);
    go
}
