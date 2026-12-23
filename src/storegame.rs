//! The page of a game in the store, block by block as on store.steampowered.com: media and the facts,
//! Follow / Ignore, the library band, purchase boxes, the description, rows of games, reviews.

use super::*;
use crate::storepage::{Count, StorePage};

const LIME: egui::Color32 = egui::Color32::from_rgb(164, 208, 7);
/// The small grey names of facts ("DEVELOPER:").
const KEY: egui::Color32 = egui::Color32::from_rgb(104, 124, 140);

/// "2011-04-19" -> "19 Apr, 2011".
fn day(d: &str) -> String {
    let p: Vec<u32> = d.split('-').filter_map(|x| x.parse().ok()).collect();
    let [y, m @ 1..=12, day] = p[..] else { return ru_date(d) };
    let names = tr!("янв. фев. мар. апр. мая июн. июл. авг. сен. окт. ноя. дек.", "Jan Feb Mar Apr May Jun Jul Aug Sep Oct Nov Dec");
    let month = names.split(' ').nth(m as usize - 1).unwrap_or("");
    trf!("{day} {month} {y}", "{day} {month}, {y}")
}

/// The day a sale ends: "4 January".
fn end_day(unix: u64) -> String {
    use chrono::{Datelike, Local, TimeZone};
    let Some(t) = Local.timestamp_opt(unix as i64, 0).single() else { return String::new() };
    let names = tr!(
        "января февраля марта апреля мая июня июля августа сентября октября ноября декабря",
        "January February March April May June July August September October November December"
    );
    let month = names.split(' ').nth(t.month0() as usize).unwrap_or("");
    let day = t.day();
    trf!("{day} {month}", "{day} {month}")
}

/// A blue-grey store button; with `on` it carries a check mark. The width of its text decides its size.
fn blue_button(ui: &mut egui::Ui, text: &str, on: bool, icon: Option<theme::Icon>) -> egui::Response {
    let g = ui.painter().layout_no_wrap(text.to_string(), egui::FontId::proportional(13.5), egui::Color32::WHITE);
    let extra = if on { 18.0 } else { 0.0 };
    let tail = if icon.is_some() { 22.0 } else { 0.0 };
    let (r, resp) = ui.allocate_exact_size(egui::vec2(g.size().x + 28.0 + extra + tail, 30.0), egui::Sense::click());
    let hot = resp.hovered();
    ui.painter().rect_filled(r, 2.0, blue(if hot { 200 } else { 51 }));
    let c = if hot { egui::Color32::WHITE } else { theme::LINK };
    if on {
        theme::icon_check(ui.painter(), egui::Rect::from_center_size(egui::pos2(r.left() + 19.0, r.center().y), egui::vec2(11.0, 11.0)), c);
    }
    let x = r.left() + 14.0 + extra;
    let gw = g.size().x;
    ui.painter().galley_with_override_text_color(egui::pos2(x, r.center().y - g.size().y / 2.0), g, c);
    if let Some(i) = icon {
        i(ui.painter(), egui::Rect::from_center_size(egui::pos2(x + gw + 15.0, r.center().y), egui::vec2(12.0, 12.0)), c);
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// The light button of the library panel ("Play Now", "Edit review").
fn light_button(ui: &mut egui::Ui, text: &str) -> egui::Response {
    let ink = egui::Color32::from_rgb(35, 52, 66);
    let g = ui.painter().layout_no_wrap(text.to_string(), egui::FontId::proportional(14.0), ink);
    let (r, resp) = ui.allocate_exact_size(g.size() + egui::vec2(32.0, 15.0), egui::Sense::click());
    let p = ui.painter();
    p.rect_filled(r, 3.0, egui::Color32::from_rgb(16, 24, 32));
    let (a, b) = if resp.hovered() {
        (egui::Color32::from_rgb(222, 240, 250), egui::Color32::from_rgb(170, 208, 228))
    } else {
        (egui::Color32::from_rgb(186, 218, 235), egui::Color32::from_rgb(132, 172, 194))
    };
    theme::vgradient_rect(p, r.shrink(2.0), a, b);
    p.galley(r.center() - g.size() / 2.0, g, ink);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// "= IN LIBRARY" on lime.
fn library_flag(p: &egui::Painter, at: egui::Pos2) -> egui::Rect {
    let ink = egui::Color32::from_rgb(28, 36, 8);
    let g = p.layout_no_wrap(tr!("В БИБЛИОТЕКЕ", "IN LIBRARY").to_string(), theme::semibold(10.0), ink);
    let r = egui::Rect::from_min_size(at, egui::vec2(g.size().x + 27.0, 18.0));
    p.rect_filled(r.translate(egui::vec2(0.0, 1.0)), 0.0, egui::Color32::from_black_alpha(120));
    p.rect_filled(r, 0.0, LIME);
    for i in 0..3 {
        p.rect_filled(egui::Rect::from_min_size(egui::pos2(r.left() + 6.0, r.top() + 5.0 + 3.0 * i as f32), egui::vec2(9.0, 2.0)), 0.0, ink);
    }
    p.galley(egui::pos2(r.left() + 20.0, r.center().y - g.size().y / 2.0), g, ink);
    r
}

/// A dark box of the right column.
fn side_box(ui: &mut egui::Ui, title: &str, add: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::none().fill(egui::Color32::from_black_alpha(110)).inner_margin(egui::Margin::symmetric(14.0, 12.0)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 4.0;
        if !title.is_empty() {
            ui.add(egui::Label::new(egui::RichText::new(title).size(12.5).color(theme::TEXT2)).selectable(false).wrap());
            ui.add_space(2.0);
        }
        add(ui);
    });
    ui.add_space(8.0);
}

/// A line of the right column that leads somewhere.
fn side_link(ui: &mut egui::Ui, text: &str) -> bool {
    let (r, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 23.0), egui::Sense::click());
    let hot = resp.hovered();
    ui.painter().rect_filled(r, 0.0, blue(if hot { 200 } else { 18 }));
    let c = if hot { egui::Color32::WHITE } else { theme::LINK };
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_string(), egui::FontId::proportional(12.0), c);
    job.wrap = egui::text::TextWrapping::truncate_at_width(r.width() - 16.0);
    let g = ui.painter().layout_job(job);
    ui.painter().galley(egui::pos2(r.left() + 8.0, r.center().y - g.size().y / 2.0), g, c);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// The icon of a game feature by its Steam number.
fn feature_icon(id: u32) -> theme::Icon {
    match id {
        2 => theme::icon_person,
        1 | 9 | 20 | 24 | 27 | 36 | 37 | 38 | 39 | 44 | 47 | 48 | 49 => theme::icon_friends,
        22 => theme::icon_cup,
        23 => theme::icon_globe,
        28 | 18 | 55..=59 => theme::icon_play_circle,
        29 => theme::icon_picture,
        30 | 51 => theme::icon_box,
        41..=43 | 31 | 53 | 54 => theme::icon_monitor,
        62 => theme::icon_home,
        15 => theme::icon_chart,
        _ => theme::icon_check,
    }
}

/// The colour of a rating by its words.
fn verdict_color(words: &str) -> egui::Color32 {
    review_short(words).1
}

/// The game page: media and the facts, the library or purchase part in two columns, then rows of games
/// and reviews over the whole width, as on the Steam store.
#[allow(clippy::too_many_arguments)]
pub(in super::super) fn game_page(ui: &mut egui::Ui, appid: u32, st: &store::StoreState, m: &Mine, acts: &mut Acts, pc: &mut PageCtx, back: bool) {
    let Some(a) = st.apps.get(&appid) else {
        crate::spin::spinner(ui);
        return;
    };
    let none = store::Extras::default();
    let ex = st.extras.get(&appid).unwrap_or(&none);
    let no_page = StorePage::default();
    let page = ex.page.as_deref().unwrap_or(&no_page);
    if st.ignored.is_none() && st.first_ask("ignored") {
        acts.cmds.push(Cmd::Store(StoreCmd::IgnoredList));
    }
    let area = egui::ScrollArea::vertical().id_salt(("store_game", appid)).auto_shrink([false, false]);
    area.show(ui, |ui| {
        backdrop(ui, page);
        theme::centered(ui, 1066.0, |ui| {
            ui.add_space(8.0);
            // Breadcrumbs: All games > genre > the game.
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                ui.spacing_mut().interact_size.y = 16.0;
                if back && theme::text_link(ui, tr!("< Назад", "< Back")).clicked() {
                    acts.back = true;
                }
                if theme::text_link(ui, tr!("Все игры", "All Games")).clicked() {
                    acts.tab = Some((Tab::Home, None));
                }
                let sep = |ui: &mut egui::Ui| ui.add(egui::Label::new(egui::RichText::new(">").size(11.5).color(theme::DIM)).selectable(false));
                if let Some((id, name)) = a.tags.iter().find(|t| GENRES.contains(&t.id) && t.name.is_some()).or(a.tags.first()).and_then(|t| Some((t.id, t.name.clone()?))) {
                    sep(ui);
                    if theme::text_link(ui, &name).clicked() {
                        acts.page = Some(Page::List(name.clone(), format!("tags={id}")));
                    }
                }
                sep(ui);
                ui.add(egui::Label::new(egui::RichText::new(crate::richtext::fix(ui, &a.name)).size(12.5).color(theme::WEAK)).selectable(false).truncate());
            });
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if blue_button(ui, tr!("Центр сообщества", "Community Hub"), false, None).clicked() {
                        ask(UiReq::Hub(appid, a.name.clone()));
                    }
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        ui.add(egui::Label::new(egui::RichText::new(crate::richtext::fix(ui, &a.name)).font(theme::semibold(24.0)).color(egui::Color32::WHITE)).truncate());
                    });
                });
            });
            ui.add_space(4.0);
            let w = ui.available_width();
            let two = w >= 700.0;
            const GAP: f32 = 14.0;
            let right_w = if two { (w * 0.315).clamp(236.0, 334.0) } else { w };
            let left_w = if two { w - right_w - GAP } else { w };
            // The facts stand on a darker field as high as the media beside them.
            let top = ui.cursor().min;
            let media_h = media_height(left_w, a, ex);
            if two {
                let field = egui::Rect::from_min_size(top + egui::vec2(left_w, 0.0), egui::vec2(right_w + GAP, media_h));
                theme::gradient_rect(ui.painter(), field, egui::Color32::from_black_alpha(40), egui::Color32::from_black_alpha(110));
            }
            columns(ui, two, left_w, right_w, GAP, |ui, right| {
                if right {
                    info(ui, right_w, if two { media_h } else { 0.0 }, a, page, acts);
                } else {
                    media(ui, left_w, a, ex);
                }
            });
            follow_row(ui, a, page, st, m, acts);
            if m.owned.contains(&appid) {
                library_part(ui, a, page, m, acts);
            }
            ui.add_space(24.0);
            // The lower columns are a little wider on the right side of the page, as in Steam.
            columns(ui, two, left_w - if two { 6.0 } else { 0.0 }, right_w, GAP + 6.0, |ui, right| {
                if right {
                    right_column(ui, a, ex, page, st, m, acts, pc);
                } else {
                    left_column(ui, a, ex, st, m, acts);
                }
            });
            ui.add_space(14.0);
            if !page.mods.ids.is_empty() {
                game_row(ui, "mods", tr!("Модификации для этой игры", "Community-made mods for this game"), &page.mods.ids, false, st, m, acts);
            }
            if !page.maker.ids.is_empty() {
                let maker = a.developers.first().or(a.publishers.first());
                let title = maker.map_or_else(|| page.maker.title.clone(), |d| trf!("Другие игры: {d}", "More from {d}"));
                if game_row(ui, "maker", &title, &page.maker.ids, maker.is_some(), st, m, acts) {
                    if let Some(d) = maker {
                        acts.page = Some(Page::List(d.clone(), format!("developer={}", crate::util::urlencode(d))));
                    }
                }
            }
            if let Some(sim) = ex.similar.as_ref().filter(|s| !s.is_empty()) {
                game_row(ui, "similar", &trf!("Похожие на {}", "More like {}", a.name), sim, false, st, m, acts);
            }
            curators_block(ui, appid, st, &mut acts.cmds, &mut acts.page);
            reviews(ui, appid, a, page, st, acts);
            ui.add_space(20.0);
        });
    });
}

/// The art of the game behind the top of the page, fading into the navy.
fn backdrop(ui: &egui::Ui, page: &StorePage) {
    if page.background.is_empty() || crate::lite::on() {
        return;
    }
    let at = ui.cursor().min;
    let w = ui.clip_rect().width();
    let r = egui::Rect::from_min_size(egui::pos2(ui.clip_rect().left(), at.y), egui::vec2(w, (w * 9.0 / 16.0).min(760.0)));
    if !ui.is_rect_visible(r) {
        return;
    }
    // A small copy stretched over the page: soft by itself and cheap.
    let img = egui::Image::new(crate::imgload::sized(&page.background, 480)).tint(egui::Color32::from_white_alpha(45));
    let k = r.height() / (w * 9.0 / 16.0);
    img.uv(egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, k))).paint_quiet(ui, r);
    let (_, low) = theme::store_navy();
    let fade = egui::Rect::from_min_max(egui::pos2(r.left(), r.top() + r.height() * 0.35), r.max);
    theme::vgradient_rect(ui.painter(), fade, egui::Color32::TRANSPARENT, low);
}

/// Two columns side by side, or the right one under the left in a narrow window.
fn columns(ui: &mut egui::Ui, two: bool, left_w: f32, right_w: f32, gap: f32, mut add: impl FnMut(&mut egui::Ui, bool)) {
    if !two {
        add(ui, false);
        ui.add_space(10.0);
        add(ui, true);
        return;
    }
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.vertical(|ui| {
            ui.set_width(left_w);
            ui.spacing_mut().item_spacing.x = 8.0;
            add(ui, false);
        });
        ui.add_space(gap);
        ui.vertical(|ui| {
            ui.set_width(right_w);
            ui.spacing_mut().item_spacing.x = 8.0;
            add(ui, true);
        });
    });
}

/// The width of a small picture under the media: a whole number of them in the row, the last one cut.
fn thumb_w(w: f32) -> f32 {
    let n = (w / 107.0).floor().max(2.0) - 0.25;
    (w - 4.0 * n.floor()) / n
}

fn media_height(w: f32, a: &StoreAppInfo, ex: &store::Extras) -> f32 {
    let big = w * 9.0 / 16.0;
    if ex.facts.movies.is_empty() && a.screenshots.is_empty() { big } else { big + 4.0 + thumb_w(w) * 9.0 / 16.0 + 4.0 + 17.0 + 4.0 }
}

/// Trailers and screenshots: the big one, arrows on hover, a strip of small ones with its own bar.
fn media(ui: &mut egui::Ui, w: f32, a: &StoreAppInfo, ex: &store::Extras) {
    let movies: Vec<&(String, String, String)> = ex.facts.movies.iter().take(6).collect();
    let n = movies.len() + a.screenshots.len();
    let size = egui::vec2(w, w * 9.0 / 16.0);
    if n == 0 {
        let (r, _) = ui.allocate_exact_size(size, egui::Sense::hover());
        theme::game_pic(ui, r, &capsule(ui, a.app_id, Some(a)), &a.name);
        return;
    }
    let key = egui::Id::new(("store_shot", a.app_id));
    let pass = ui.ctx().cumulative_pass_nr();
    let before: Option<(usize, u64, String)> = ui.data(|d| d.get_temp(key));
    let mut sel = before.as_ref().map_or(0, |b| b.0).min(n - 1);
    // The trailer to show: the list of them comes later than the screenshots of the page.
    let film = movies.get(sel).map_or(String::new(), |m| m.2.clone());
    // The page has just opened (again), or this picture was not the one of the previous frame.
    let fresh = before.is_none_or(|b| pass > b.1 + 2 || b.2 != film);
    let small = |i: usize| match movies.get(i) {
        Some(mv) => mv.1.clone(),
        None => store::screenshot_thumb(&a.screenshots[i - movies.len()]),
    };
    ui.spacing_mut().item_spacing.y = 0.0;
    let mut step = 0i32;
    let r = match movies.get(sel) {
        Some(mv) => {
            let (r, _) = ui.allocate_exact_size(size, egui::Sense::hover());
            if crate::trailer::show(ui, r, &mv.2, &mv.1, &a.name, fresh) {
                step = 1;
            }
            r
        }
        None => {
            let (r, resp) = ui.allocate_exact_size(size, egui::Sense::click());
            crate::newsfeed::cover_image(ui, r, &small(sel));
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                let list = a.screenshots.iter().map(|s| (s.split('?').next().unwrap_or(s).to_string(), String::new())).collect();
                crate::viewer::open(ui.ctx(), list, sel - movies.len());
            }
            r
        }
    };
    if n > 1 && ui.rect_contains_pointer(r) {
        for (d, icon, x) in [(-1i32, theme::icon_back as theme::Icon, r.left()), (1, theme::icon_forward as theme::Icon, r.right() - 34.0)] {
            let q = egui::Rect::from_min_size(egui::pos2(x, r.center().y - 34.0), egui::vec2(34.0, 68.0));
            let b = ui.interact(q, key.with(d), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            ui.painter().rect_filled(q, 0.0, egui::Color32::from_black_alpha(if b.hovered() { 200 } else { 120 }));
            icon(ui.painter(), egui::Rect::from_center_size(q.center(), egui::vec2(15.0, 15.0)), egui::Color32::WHITE);
            if b.clicked() {
                step = d;
            }
        }
    }
    if step != 0 {
        sel = (sel as i32 + step).rem_euclid(n as i32) as usize;
    }
    ui.add_space(4.0);
    let tw = thumb_w(w);
    let one = tw + 4.0;
    let full = (one * n as f32 - 4.0).max(w);
    let scroll_key = key.with("scroll");
    let mut want: Option<f32> = ui.data_mut(|d| d.remove_temp(scroll_key));
    if step != 0 {
        want = Some((sel as f32 - 1.0) * one);
    }
    let mut strip = egui::ScrollArea::horizontal().id_salt(("shots", a.app_id)).max_width(w).scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden);
    if let Some(x) = want {
        strip = strip.horizontal_scroll_offset(x.clamp(0.0, full - w));
    }
    let out = strip.show(ui, |ui| {
        // The strip ends exactly under the edge of the big picture.
        let mut clip = ui.clip_rect();
        clip.min.x = clip.min.x.max(r.left());
        clip.max.x = clip.max.x.min(r.right());
        ui.set_clip_rect(clip);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            for i in 0..n {
                let (q, b) = ui.allocate_exact_size(egui::vec2(tw, tw * 9.0 / 16.0), egui::Sense::click());
                if ui.is_rect_visible(q) {
                    crate::newsfeed::cover_image(ui, q, &crate::imgload::sized(&small(i), 240));
                    if i < movies.len() {
                        ui.painter().circle_filled(q.center(), 11.0, egui::Color32::from_black_alpha(170));
                        theme::icon_play(ui.painter(), egui::Rect::from_center_size(q.center(), egui::vec2(9.0, 9.0)), egui::Color32::WHITE);
                    }
                    if i == sel {
                        ui.painter().rect_stroke(q.shrink(1.0), 0.0, egui::Stroke::new(2.0_f32, egui::Color32::WHITE));
                    }
                }
                if b.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    sel = i;
                }
            }
        });
    });
    ui.add_space(4.0);
    // The bar under the strip: an arrow at each end, a handle between them.
    let (bar, _) = ui.allocate_exact_size(egui::vec2(w, 17.0), egui::Sense::hover());
    if full > w + 1.0 {
        let max = full - w;
        let mut x = out.state.offset.x;
        for (d, icon, at) in [(-1.0f32, theme::icon_back as theme::Icon, bar.left()), (1.0, theme::icon_forward as theme::Icon, bar.right() - 34.0)] {
            let q = egui::Rect::from_min_size(egui::pos2(at, bar.top()), egui::vec2(34.0, 17.0));
            let b = ui.interact(q, key.with(("bar", d as i32)), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            ui.painter().rect_filled(q, 2.0, blue(if b.hovered() { 160 } else { 51 }));
            icon(ui.painter(), egui::Rect::from_center_size(q.center(), egui::vec2(9.0, 9.0)), egui::Color32::WHITE);
            if b.clicked() {
                x += d * one * 3.0;
            }
        }
        let track = egui::Rect::from_min_max(egui::pos2(bar.left() + 36.0, bar.top()), egui::pos2(bar.right() - 36.0, bar.bottom()));
        ui.painter().rect_filled(track, 2.0, egui::Color32::from_black_alpha(60));
        let hw = (track.width() * w / full).max(30.0);
        let k = (track.width() - hw).max(1.0);
        let b = ui.interact(track, key.with("track"), egui::Sense::click_and_drag());
        if let Some(p) = b.interact_pointer_pos().filter(|_| b.dragged() || b.clicked()) {
            x = (p.x - track.left() - hw / 2.0) / k * max;
        }
        x = x.clamp(0.0, max);
        let handle = egui::Rect::from_min_size(egui::pos2(track.left() + x / max * k, track.top()), egui::vec2(hw, track.height()));
        ui.painter().rect_filled(handle, 2.0, blue(if b.hovered() || b.dragged() { 120 } else { 51 }));
        if (x - out.state.offset.x).abs() > 0.5 {
            ui.data_mut(|d| d.insert_temp(scroll_key, x));
            ui.ctx().request_repaint();
        }
    }
    ui.data_mut(|d| d.insert_temp(key, (sel, pass, film)));
}

/// The column beside the media: the picture, the short description, reviews, dates, makers; the tags
/// stand in one line at the very bottom of it. `h` - the height of the media (0 in a narrow window).
fn info(ui: &mut egui::Ui, w: f32, h: f32, a: &StoreAppInfo, page: &StorePage, acts: &mut Acts) {
    let top = ui.cursor().top();
    ui.spacing_mut().item_spacing.y = 0.0;
    let (r, _) = ui.allocate_exact_size(egui::vec2(w, w * 215.0 / 460.0), egui::Sense::hover());
    theme::game_pic(ui, r, &capsule(ui, a.app_id, Some(a)), &a.name);
    ui.add_space(10.0);
    let inner_w = w - 10.0;
    let short = store::plain_text(&a.short_description);
    // The rows below and the tags must fit under it.
    let tags_h = if a.tags.is_empty() { 0.0 } else { 44.0 };
    let rows_h = 6.0 * 18.0 + 24.0;
    let room = if h > 0.0 { (h - (ui.cursor().top() - top) - rows_h - tags_h).max(52.0) } else { 400.0 };
    if !short.is_empty() {
        let mut job = egui::text::LayoutJob::simple(crate::richtext::fix(ui, &short), egui::FontId::proportional(12.5), egui::Color32::from_rgb(198, 212, 223), inner_w);
        job.wrap.max_rows = (room / 17.0).floor().max(3.0) as usize;
        let resp = ui.add(egui::Label::new(job).selectable(false));
        resp.on_hover_text(short);
        ui.add_space(12.0);
    }
    let key_w = (w * 0.375).clamp(104.0, 126.0);
    // One row: the grey name, then pieces of text; a piece with a number can be clicked.
    let fact = |ui: &mut egui::Ui, k: &str, parts: &[(String, egui::Color32, bool)], tip: &str| -> Option<usize> {
        let mut hit = None;
        let (r, resp) = ui.allocate_exact_size(egui::vec2(inner_w, 17.0), egui::Sense::hover());
        let one = |text: &str, size: f32, c: egui::Color32, room: f32| {
            let mut job = egui::text::LayoutJob::simple_singleline(text.to_string(), egui::FontId::proportional(size), c);
            job.wrap = egui::text::TextWrapping::truncate_at_width(room.max(10.0));
            ui.painter().layout_job(job)
        };
        let g = one(&k.to_uppercase(), 10.5, KEY, key_w - 4.0);
        ui.painter().galley(egui::pos2(r.left(), r.center().y - g.size().y / 2.0), g, KEY);
        let mut x = r.left() + key_w;
        for (i, (text, c, link)) in parts.iter().enumerate() {
            if x > r.right() - 12.0 {
                break;
            }
            let g = one(text, 12.0, *c, r.right() - x);
            let q = egui::Rect::from_min_size(egui::pos2(x, r.center().y - g.size().y / 2.0), g.size());
            let mut c = *c;
            if *link {
                let b = ui.interact(q, ui.id().with((k, i)), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                if b.hovered() {
                    c = egui::Color32::WHITE;
                }
                if b.clicked() {
                    hit = Some(i);
                }
            }
            x += g.size().x + 5.0;
            ui.painter().galley_with_override_text_color(q.min, g, c);
        }
        if !tip.is_empty() {
            resp.on_hover_text(tip);
        }
        hit
    };
    if page.verdicts.is_empty() {
        if let Some(r) = &a.review_summary {
            let (short, color) = review_short(r);
            let n = review_parts(r).2;
            fact(ui, tr!("Все обзоры:", "All reviews:"), &[(short, color, false), (format!("({n})"), theme::WEAK, false)], &review_text(r));
        }
    }
    for v in &page.verdicts {
        fact(ui, &v.label, &[(v.verdict.clone(), verdict_color(&v.verdict), false), (v.count.clone(), theme::WEAK, false)], &v.tip);
    }
    ui.add_space(8.0);
    if let Some(d) = &a.release_date {
        fact(ui, tr!("Дата выхода:", "Release date:"), &[(day(d), theme::TEXT2, false)], "");
        ui.add_space(8.0);
    }
    for (k, list, param) in [(tr!("Разработчик:", "Developer:"), &a.developers, "developer"), (tr!("Издатель:", "Publisher:"), &a.publishers, "publisher")] {
        if list.is_empty() {
            continue;
        }
        let parts: Vec<(String, egui::Color32, bool)> = list.iter().take(3).map(|n| (n.clone(), theme::LINK, true)).collect();
        if let Some(i) = fact(ui, k, &parts, "") {
            acts.page = Some(Page::List(list[i].clone(), format!("{param}={}", crate::util::urlencode(&list[i]))));
        }
    }
    let tags: Vec<(u32, String)> = a.tags.iter().filter_map(|t| Some((t.id, t.name.clone()?))).collect();
    if tags.is_empty() {
        return;
    }
    let left = h - (ui.cursor().top() - top) - tags_h;
    ui.add_space(left.max(8.0));
    let g = ui.painter().layout_no_wrap(tr!("Популярные метки для этого продукта:", "Popular user-defined tags for this product:").to_string(), egui::FontId::proportional(11.5), KEY);
    let (r, _) = ui.allocate_exact_size(egui::vec2(inner_w, 18.0), egui::Sense::hover());
    ui.painter_at(r).galley(r.min, g, KEY);
    let key = egui::Id::new(("all_tags", a.app_id));
    let open: bool = ui.data(|d| d.get_temp(key)).unwrap_or(false);
    // As many as fit in one line together with "+".
    let mut n = 0;
    let mut used = 24.0;
    for (_, t) in &tags {
        used += ui.painter().layout_no_wrap(t.clone(), egui::FontId::proportional(11.5), KEY).size().x + 17.0;
        if used > inner_w {
            break;
        }
        n += 1;
    }
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(3.0, 3.0);
        for (id, t) in tags.iter().take(if open { usize::MAX } else { n }) {
            if tag_chip(ui, t).on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tr!("Игры с этой меткой", "Games with this tag")).clicked() {
                acts.page = Some(Page::List(t.clone(), format!("tags={id}")));
            }
        }
        if tags.len() > n && tag_chip(ui, if open { "-" } else { "+" }).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            ui.data_mut(|d| d.insert_temp(key, !open));
        }
    });
}

/// Under the media: wishlist, Follow, Ignore with its menu, the discovery queue on the right.
fn follow_row(ui: &mut egui::Ui, a: &StoreAppInfo, page: &StorePage, st: &store::StoreState, m: &Mine, acts: &mut Acts) {
    let id = a.app_id;
    ui.add_space(4.0);
    egui::Frame::none().fill(egui::Color32::from_black_alpha(50)).inner_margin(egui::Margin::symmetric(14.0, 13.0)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
            if !m.owned.contains(&id) {
                let on = m.wish.contains(&id);
                let label = if on { tr!("В списке желаемого", "On Wishlist") } else { tr!("В список желаемого", "Add to your wishlist") };
                if blue_button(ui, label, on, None).on_hover_text(if on { tr!("Нажмите, чтобы убрать", "Click to remove") } else { tr!("Придет уведомление, когда будет скидка", "You will be notified when it is on sale") }).clicked() {
                    acts.cmds.push(Cmd::Store(StoreCmd::WishlistSet(id, !on)));
                }
            }
            let on = page.following;
            let label = if on { tr!("В подписках", "Following") } else { tr!("Подписаться", "Follow") };
            if blue_button(ui, label, on, None).on_hover_text(tr!("Объявления игры будут в вашей ленте активности", "The announcements of the game will be in your activity feed")).clicked() {
                acts.cmds.push(Cmd::Store(StoreCmd::Follow(id, !on)));
            }
            let hidden = st.ignored.as_ref().is_some_and(|s| s.contains(&id));
            ui.spacing_mut().item_spacing.x = 1.0;
            let label = if hidden { tr!("Скрыто", "Ignored") } else { tr!("Скрыть", "Ignore") };
            if blue_button(ui, label, hidden, None).on_hover_text(tr!("Скрытые игры не предлагаются в магазине", "Ignored games are not offered in the store")).clicked() {
                acts.cmds.push(Cmd::Store(StoreCmd::Ignore { appid: id, on: !hidden, elsewhere: false }));
            }
            let (r, resp) = ui.allocate_exact_size(egui::vec2(20.0, 30.0), egui::Sense::click());
            let hot = resp.hovered();
            ui.painter().rect_filled(r, 2.0, blue(if hot { 200 } else { 51 }));
            theme::icon_caret(ui.painter(), egui::Rect::from_center_size(r.center(), egui::vec2(9.0, 9.0)), if hot { egui::Color32::WHITE } else { theme::LINK });
            let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
            let pid = egui::Id::new(("ignore_menu", id));
            if resp.clicked() {
                ui.memory_mut(|m| m.toggle_popup(pid));
            }
            egui::popup::popup_below_widget(ui, pid, &resp, egui::PopupCloseBehavior::CloseOnClick, |ui| {
                theme::menu_style(ui);
                ui.set_width(300.0);
                let lines = [
                    (false, tr!("Скрыть (обычно)", "Default"), tr!("Не показывать в магазине и не учитывать в рекомендациях.", "Not shown in the store and not used for recommendations.")),
                    (true, tr!("Играл на другой платформе", "Played on another platform"), tr!("Не показывать, но учитывать в рекомендациях.", "Not shown, but used for recommendations.")),
                ];
                for (elsewhere, title, note) in lines {
                    if theme::menu_item(ui, title) {
                        acts.cmds.push(Cmd::Store(StoreCmd::Ignore { appid: id, on: true, elsewhere }));
                    }
                    ui.horizontal(|ui| {
                        ui.add_space(12.0);
                        ui.add(egui::Label::new(egui::RichText::new(note).size(11.5).color(theme::WEAK)).wrap().selectable(false));
                    });
                    ui.add_space(4.0);
                }
            });
            ui.spacing_mut().item_spacing.x = 6.0;
            if ui.available_width() > 190.0 {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if blue_button(ui, tr!("Список рекомендаций", "View Your Queue"), false, Some(theme::icon_forward)).clicked() {
                        acts.tab = Some((Tab::Discovery, None));
                    }
                });
            }
        });
    });
}

/// "X is already in your library": the lime band, under it the button, the hours, the own review.
fn library_part(ui: &mut egui::Ui, a: &StoreAppInfo, page: &StorePage, m: &Mine, acts: &mut Acts) {
    let id = a.app_id;
    ui.add_space(12.0);
    ui.spacing_mut().item_spacing.y = 0.0;
    let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 34.0), egui::Sense::hover());
    theme::gradient_rect(ui.painter(), r, egui::Color32::from_rgb(94, 126, 20), egui::Color32::from_rgb(58, 82, 42));
    let f = library_flag(ui.painter(), egui::pos2(r.left() - 6.0, r.center().y - 9.0));
    let mut job = egui::text::LayoutJob::simple_singleline(trf!("{} уже есть в вашей библиотеке Steam", "{} is already in your Steam library", crate::richtext::fix(ui, &a.name)), egui::FontId::proportional(16.0), LIME);
    job.wrap = egui::text::TextWrapping::truncate_at_width(r.right() - f.right() - 16.0);
    let g = ui.painter().layout_job(job);
    ui.painter().galley(egui::pos2(f.right() + 8.0, r.center().y - g.size().y / 2.0), g, LIME);
    // The panel is drawn behind its contents once their height is known.
    let back = ui.painter().add(egui::Shape::Noop);
    let inner = egui::Frame::none().inner_margin(egui::Margin::symmetric(14.0, 14.0)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            if m.installed.contains(&id) {
                if light_button(ui, tr!("Играть", "Play Now")).clicked() {
                    acts.play = Some(id);
                }
            } else if light_button(ui, tr!("Установить", "Install")).clicked() {
                acts.install = Some((id, a.name.clone()));
            }
            ui.vertical(|ui| {
                ui.spacing_mut().interact_size.y = 15.0;
                let min = m.minutes.get(&id).copied().unwrap_or(0);
                let hours = if min > 0 { trf!("{:.1} ч. всего", "{:.1} hrs on record", min as f32 / 60.0) } else { tr!("Вы еще не играли", "Not played yet").to_string() };
                ui.add(egui::Label::new(egui::RichText::new(hours).size(12.0).color(theme::TEXT2)).selectable(false));
                ui.add_space(2.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 12.0;
                    let link = |ui: &mut egui::Ui, text: &str| {
                        let r = ui.add(egui::Label::new(egui::RichText::new(text).size(12.0).color(theme::LINK)).selectable(false).sense(egui::Sense::click()));
                        r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
                    };
                    if link(ui, tr!("Ваша статистика и достижения", "View your stats")) {
                        ask(UiReq::Achievements(id, a.name.clone()));
                    }
                    if link(ui, tr!("Страница в библиотеке", "Library page")) {
                        ask(UiReq::Library(id));
                    }
                });
            });
        });
        ui.add_space(12.0);
        let (line, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 1.0), egui::Sense::hover());
        ui.painter().rect_filled(line, 0.0, egui::Color32::from_black_alpha(130));
        ui.add_space(12.0);
        let title = |ui: &mut egui::Ui, t: String| ui.add(egui::Label::new(egui::RichText::new(t).size(16.0).color(theme::LINK)).wrap().selectable(false));
        match &page.my_review {
            Some(r) => {
                title(ui, r.title.clone());
                ui.add_space(10.0);
                ui.horizontal_top(|ui| {
                    let (q, _) = ui.allocate_exact_size(egui::vec2(36.0, 36.0), egui::Sense::hover());
                    thumb(ui.painter(), q, r.positive);
                    ui.add_space(4.0);
                    ui.add(egui::Label::new(egui::RichText::new(&r.note).size(12.5).color(theme::TEXT2)).wrap().selectable(false));
                });
                ui.add_space(8.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    if !r.url.is_empty() && light_button(ui, tr!("Просмотреть обзор", "View your review")).clicked() {
                        crate::route::open(r.url.clone());
                    }
                    let b = light_button(ui, tr!("Изменить обзор", "Edit review")).on_hover_text(tr!("Текст, оценка и видимость обзора", "The text, the rating and who sees the review"));
                    if crate::exp::clicked(&b, tr!("Изменить обзор", "Edit review")) {
                        ask(UiReq::Review(id, a.name.clone()));
                    }
                });
            }
            None => {
                title(ui, trf!("Напишите обзор на {}", "Write a review for {}", a.name));
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    let b = light_button(ui, tr!("Написать обзор", "Write a review")).on_hover_text(tr!("Что вам понравилось или нет и советуете ли вы игру", "What you liked or not and whether you recommend the game"));
                    if crate::exp::clicked(&b, tr!("Написать обзор", "Write a review")) {
                        ask(UiReq::Review(id, a.name.clone()));
                    }
                });
            }
        }
    });
    let r = inner.response.rect;
    let mut mesh = egui::Mesh::default();
    for (p, c) in [
        (r.left_top(), egui::Color32::from_rgb(62, 74, 86)),
        (r.right_top(), egui::Color32::from_rgb(78, 94, 108)),
        (r.right_bottom(), egui::Color32::from_rgb(82, 100, 115)),
        (r.left_bottom(), egui::Color32::from_rgb(56, 70, 82)),
    ] {
        mesh.colored_vertex(p, c);
    }
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    ui.painter().set(back, egui::Shape::mesh(mesh));
}

/// The square with a thumb up or down of a review.
fn thumb(p: &egui::Painter, r: egui::Rect, up: bool) {
    let (bg, fg) = if up { (egui::Color32::from_rgb(28, 71, 97), theme::LINK) } else { (egui::Color32::from_rgb(80, 38, 32), egui::Color32::from_rgb(222, 112, 90)) };
    p.rect_filled(r, 0.0, bg);
    crate::hub::icon_thumb(p, r.shrink(r.width() * 0.22), fg, up);
}

/// What is sold in a purchase box.
struct Buy<'a> {
    title: String,
    /// The blue word after the title ("BUNDLE").
    kind: &'a str,
    note: String,
    off: i32,
    old: &'a str,
    now: &'a str,
    button: &'a str,
    /// The blue button before the price ("Bundle info").
    info: &'a str,
    owned: bool,
}

/// A purchase box: "Buy X", a line under it, the price plate and the green button half out of the box.
/// (the green button, the blue one) clicked.
fn buy_box(ui: &mut egui::Ui, b: Buy) -> (bool, bool) {
    let w = ui.available_width();
    if b.owned {
        ui.add_space(6.0);
    }
    let h = if b.note.is_empty() { 62.0 } else { 78.0 };
    let (r, _) = ui.allocate_exact_size(egui::vec2(w, h + 26.0), egui::Sense::hover());
    let bx = egui::Rect::from_min_size(r.min, egui::vec2(w, h));
    ui.painter().rect_filled(bx, 4.0, egui::Color32::from_rgb(58, 72, 86));
    theme::gradient_rect(ui.painter(), bx.shrink2(egui::vec2(2.0, 0.0)), egui::Color32::from_rgb(52, 66, 80), egui::Color32::from_rgb(76, 91, 106));
    if b.owned {
        library_flag(ui.painter(), egui::pos2(bx.left() - 5.0, bx.top() - 8.0));
    }
    let p = ui.painter_at(bx.expand2(egui::vec2(0.0, 16.0)));
    // Windows: four squares in the corner.
    let win = egui::Rect::from_min_size(egui::pos2(bx.right() - 32.0, bx.top() + 13.0), egui::vec2(17.0, 17.0));
    for (x, y) in [(0.0, 0.0), (9.0, 0.0), (0.0, 9.0), (9.0, 9.0)] {
        p.rect_filled(egui::Rect::from_min_size(win.min + egui::vec2(x, y), egui::vec2(8.0, 8.0)), 0.0, theme::TEXT2);
    }
    let mut job = egui::text::LayoutJob::default();
    job.append(&crate::richtext::fix(ui, &b.title), 0.0, egui::TextFormat::simple(egui::FontId::proportional(17.0), egui::Color32::WHITE));
    if !b.kind.is_empty() {
        job.append(&format!("  {}", b.kind), 0.0, egui::TextFormat::simple(egui::FontId::proportional(14.0), theme::LINK));
    }
    job.wrap = egui::text::TextWrapping::truncate_at_width(win.left() - bx.left() - 28.0);
    p.galley(bx.min + egui::vec2(14.0, 12.0), p.layout_job(job), egui::Color32::WHITE);
    if !b.note.is_empty() {
        let mut job = egui::text::LayoutJob::simple_singleline(b.note, egui::FontId::proportional(12.0), theme::LINK);
        job.wrap = egui::text::TextWrapping::truncate_at_width(w - 28.0);
        p.galley(bx.min + egui::vec2(14.0, 36.0), p.layout_job(job), theme::LINK);
    }
    // The dark strip at the lower right: price and button.
    let bg = p.layout_no_wrap(b.button.to_string(), egui::FontId::proportional(13.5), egui::Color32::WHITE);
    let bw = bg.size().x + 28.0;
    let right = bx.right() - 14.0;
    let bottom = bx.bottom() + 15.0;
    let br = egui::Rect::from_min_max(egui::pos2(right - bw - 2.0, bottom - 32.0), egui::pos2(right - 2.0, bottom - 2.0));
    let mut strip = br.expand(2.0);
    if !b.now.is_empty() {
        let at = egui::pos2(br.left() - 2.0, bottom - if b.off > 0 { 2.0 } else { 5.0 });
        let pr = theme::price_plate(&p, at, b.off, b.old, b.now);
        strip = strip.union(egui::Rect::from_min_max(egui::pos2(pr.left() - 2.0, strip.top()), pr.max));
        p.rect_filled(strip, 2.0, egui::Color32::BLACK);
        theme::price_plate(&p, at, b.off, b.old, b.now);
    } else {
        p.rect_filled(strip, 2.0, egui::Color32::BLACK);
    }
    let resp = ui.interact(br, ui.id().with(("buy", &b.title)), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
    let hot = resp.hovered();
    theme::gradient_rect(&p, br, if hot { egui::Color32::from_rgb(140, 210, 40) } else { egui::Color32::from_rgb(117, 176, 34) }, if hot { egui::Color32::from_rgb(110, 165, 34) } else { egui::Color32::from_rgb(88, 138, 27) });
    p.galley(br.center() - bg.size() / 2.0, bg, egui::Color32::WHITE);
    let mut info = false;
    if !b.info.is_empty() {
        let g = p.layout_no_wrap(b.info.to_string(), egui::FontId::proportional(13.5), egui::Color32::WHITE);
        let q = egui::Rect::from_min_max(egui::pos2(strip.left() - g.size().x - 34.0, strip.top()), egui::pos2(strip.left() - 6.0, strip.bottom()));
        // In a narrow column only the price and the button fit.
        if q.left() > bx.left() + 8.0 {
            let resp = ui.interact(q, ui.id().with(("info", &b.title)), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            let hot = resp.hovered();
            p.rect_filled(q, 2.0, egui::Color32::BLACK);
            theme::gradient_rect(&p, q.shrink(2.0), if hot { egui::Color32::from_rgb(90, 190, 255) } else { egui::Color32::from_rgb(60, 156, 240) }, if hot { egui::Color32::from_rgb(60, 120, 230) } else { egui::Color32::from_rgb(40, 92, 210) });
            p.galley(q.center() - g.size() / 2.0, g, egui::Color32::WHITE);
            info = resp.clicked();
        }
    }
    (resp.clicked(), info)
}

fn left_column(ui: &mut egui::Ui, a: &StoreAppInfo, ex: &store::Extras, st: &store::StoreState, m: &Mine, acts: &mut Acts) {
    let id = a.app_id;
    let owned = m.owned.contains(&id);
    ui.spacing_mut().item_spacing.y = 4.0;
    // ----- Purchase -----
    let name = &a.name;
    let old = a.original_price.as_deref().unwrap_or("");
    if a.coming_soon {
        side_box(ui, "", |ui| {
            ui.label(egui::RichText::new(tr!("Игра еще не вышла", "This game is not yet available on Steam")).font(theme::semibold(16.0)).color(egui::Color32::WHITE));
            if let Some(d) = &a.release_date {
                ui.label(egui::RichText::new(trf!("Планируемая дата выхода: {}", "Planned release date: {}", day(d))).color(theme::LINK));
            }
        });
    } else if a.is_free {
        if !owned && buy_box(ui, Buy { title: trf!("Играть в {name}", "Play {name}"), kind: "", note: String::new(), off: 0, old: "", now: tr!("Бесплатно", "Free to Play"), button: tr!("Установить", "Install Game"), info: "", owned }).0 {
            acts.cmds.push(Cmd::AddFree(id, name.clone(), true));
        }
    } else if a.discount_pct == 100 && !owned {
        let note = a.discount_end.map(|end| trf!("Раздача до {}: игра останется у вас навсегда", "Free until {}: the game stays yours forever", end_day(end))).unwrap_or_default();
        if buy_box(ui, Buy { title: trf!("Забрать {name}", "Get {name}"), kind: "", note, off: 100, old, now: tr!("Бесплатно", "Free"), button: tr!("В библиотеку", "Add to Account"), info: "", owned }).0 {
            acts.cmds.push(Cmd::AddFree(id, name.clone(), false));
        }
    } else if let Some(p) = &a.price {
        let note = match (a.discount_pct > 0, a.discount_end) {
            (true, Some(end)) => trf!("СПЕЦИАЛЬНОЕ ПРЕДЛОЖЕНИЕ! До {}", "SPECIAL PROMOTION! Offer ends {}", end_day(end)),
            _ => String::new(),
        };
        if buy_box(ui, Buy { title: trf!("Купить {name}", "Buy {name}"), kind: "", note, off: a.discount_pct, old, now: p, button: tr!("В корзину", "Add to Cart"), info: "", owned }).0 {
            match a.purchase_options.first().filter(|o| o.kind != "bundle" && o.id > 0) {
                Some(o) => acts.cmds.push(Cmd::CartAdd { pkg: o.id, gift_to: None, bundle: false }),
                None => ask(UiReq::Cart(id)),
            }
        }
    } else if a.region_locked && !owned {
        side_box(ui, "", |ui| {
            ui.label(tr!("Игра недоступна для покупки в вашем регионе.", "This item is currently unavailable in your region."));
        });
    }
    // Editions and bundles; the first option is the game itself.
    for o in a.purchase_options.iter().skip(1).filter(|o| !o.name.is_empty()).take(10) {
        let bundle = o.kind == "bundle";
        let mut note = String::new();
        if bundle {
            note = trf!("Включенные товары: {}", "Items included in this bundle: {}", o.included_games);
            if o.bundle_discount_pct > 0 {
                note.push_str(&trf!(" · скидка за набор {}%", " · bundle discount {}%", o.bundle_discount_pct));
            }
        }
        let Some(p) = &o.price else { continue };
        let b = Buy {
            title: trf!("Купить {}", "Buy {}", o.name),
            kind: if bundle { tr!("НАБОР", "BUNDLE") } else { "" },
            note,
            off: o.discount_pct,
            old: o.original_price.as_deref().unwrap_or(""),
            now: p,
            button: tr!("В корзину", "Add to Cart"),
            info: if bundle { tr!("Информация о наборе", "Bundle info") } else { "" },
            owned: false,
        };
        let (buy, what) = buy_box(ui, b);
        if buy {
            acts.cmds.push(Cmd::CartAdd { pkg: o.id, gift_to: None, bundle });
        }
        if what {
            acts.page = Some(Page::Offer(true, o.id));
        }
    }
    // ----- DLC -----
    if !ex.facts.dlc.is_empty() {
        let key = egui::Id::new(("dlc_all", id));
        let mut all: bool = ui.data(|d| d.get_temp(key)).unwrap_or(false);
        let known: Vec<&StoreAppInfo> = ex.facts.dlc.iter().filter_map(|x| st.apps.get(x)).collect();
        let button = if all { tr!("Свернуть", "Collapse").to_string() } else { trf!("Просмотреть все ({})", "See all ({})", ex.facts.dlc.len()) };
        if heading(ui, tr!("Контент для этой игры", "Content for this game"), (known.len() > 4).then_some(button.as_str())) {
            all = !all;
            ui.data_mut(|d| d.insert_temp(key, all));
        }
        if known.is_empty() {
            crate::spin::spinner(ui);
        }
        for d in known.iter().take(if all { usize::MAX } else { 4 }) {
            if dlc_row(ui, d, m) {
                acts.page = Some(Page::Game(d.app_id));
            }
        }
        // Only the ones with a price of their own that the account does not have.
        let buy: Vec<u32> = known
            .iter()
            .filter(|d| d.price.is_some() && !d.is_free && !d.coming_soon && !m.owned.contains(&d.app_id))
            .filter_map(|d| d.purchase_options.first().filter(|o| o.kind != "bundle" && o.id > 0).map(|o| o.id))
            .collect();
        if buy.len() > 1 {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                if blue_button(ui, &trf!("Все дополнения в корзину ({})", "Add all DLC to Cart ({})", buy.len()), false, None).clicked() {
                    acts.cmds.push(Cmd::CartAddAll(buy));
                }
            });
        }
    }
    // ----- Events -----
    if let Some(v) = ex.feed.as_ref().filter(|v| !v.is_empty()) {
        if heading(ui, tr!("Недавние события и объявления", "Recent events & announcements"), Some(tr!("Все новости", "View all"))) {
            ask(UiReq::HubNews(id, a.name.clone()));
        }
        for n in v.iter().take(2) {
            if crate::newsfeed::news_card(ui, n, false, true) == crate::newsfeed::CardClick::Read {
                ask(UiReq::News(n.clone()));
            }
            ui.add_space(4.0);
        }
    }
    // ----- About -----
    let blocks = store::description_blocks(&a.full_description);
    if !blocks.is_empty() {
        heading(ui, tr!("Об этой игре", "About this game"), None);
        let key = egui::Id::new(("about_all", id));
        let all: bool = ui.data(|d| d.get_temp(key)).unwrap_or(false);
        const FEW: usize = 14;
        crate::richtext::show_blocks(ui, if all { &blocks } else { &blocks[..blocks.len().min(FEW)] });
        if blocks.len() > FEW {
            ui.add_space(4.0);
            if blue_button(ui, if all { tr!("Свернуть", "Read less") } else { tr!("Читать дальше", "Read more") }, false, None).clicked() {
                ui.data_mut(|d| d.insert_temp(key, !all));
            }
        }
    }
    if !ex.facts.note.is_empty() {
        heading(ui, tr!("Описание содержимого для взрослых", "Mature content description"), None);
        ui.add(egui::Label::new(egui::RichText::new(&ex.facts.note).color(theme::TEXT2)).wrap());
    }
    if let Some(first) = ex.requirements.first() {
        heading(ui, tr!("Системные требования", "System requirements"), None);
        // Tabs of the systems, as on the Steam page.
        let mut shown = first;
        if ex.requirements.len() > 1 {
            let key = ui.id().with("req_os");
            let mut at: usize = ui.data(|d| d.get_temp(key)).unwrap_or(0).min(ex.requirements.len() - 1);
            ui.horizontal(|ui| {
                for (i, r) in ex.requirements.iter().enumerate() {
                    if theme::tab_value(ui, &mut at, i, r.0).clicked() {
                        ui.data_mut(|d| d.insert_temp(key, i));
                    }
                }
            });
            ui.add_space(4.0);
            shown = &ex.requirements[at];
        }
        let (_, min, rec) = shown;
        let half = (ui.available_width() - 20.0) / 2.0;
        let both = !min.is_empty() && !rec.is_empty() && half > 190.0;
        ui.horizontal_top(|ui| {
            for t in [min, rec].into_iter().filter(|t| !t.is_empty()) {
                ui.vertical(|ui| {
                    ui.set_width(if both { half } else { ui.available_width() });
                    requirements(ui, t);
                });
            }
        });
    }
}

/// An addition of the game: its picture, the name, the price.
fn dlc_row(ui: &mut egui::Ui, d: &StoreAppInfo, m: &Mine) -> bool {
    let (r, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 46.0), egui::Sense::click());
    let hot = resp.hovered();
    let (a, b) = if hot { (egui::Color32::from_rgb(84, 110, 134), egui::Color32::from_rgb(98, 124, 148)) } else { (egui::Color32::from_rgb(46, 60, 74), egui::Color32::from_rgb(70, 86, 102)) };
    theme::gradient_rect(ui.painter(), r, a, b);
    let img = egui::Rect::from_min_size(r.min + egui::vec2(3.0, 3.0), egui::vec2(40.0 * 460.0 / 215.0, 40.0));
    theme::game_pic(ui, img, &capsule(ui, d.app_id, Some(d)), &d.name);
    let own = m.owned.contains(&d.app_id);
    let (off, old, now) = price_texts(d);
    let now = if own { tr!("В библиотеке", "In library").to_string() } else { now };
    let mut right = r.right() - 10.0;
    if off > 0 && !own {
        right = theme::price_plate(ui.painter(), egui::pos2(right, r.center().y + 15.0), off, &old, &now).left() - 8.0;
    } else {
        let g = ui.painter().layout_no_wrap(now, egui::FontId::proportional(12.5), egui::Color32::WHITE);
        right -= g.size().x;
        ui.painter().galley(egui::pos2(right, r.center().y - g.size().y / 2.0), g, egui::Color32::WHITE);
    }
    let mut job = egui::text::LayoutJob::simple(crate::richtext::fix(ui, &d.name), egui::FontId::proportional(13.0), theme::TEXT, (right - img.right() - 22.0).max(20.0));
    job.wrap.max_rows = 2;
    let g = ui.painter().layout_job(job);
    ui.painter().galley(egui::pos2(img.right() + 10.0, r.center().y - g.size().y / 2.0), g, theme::TEXT);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// "Minimum: OS: Windows 10 • Processor: ..." line by line.
fn requirements(ui: &mut egui::Ui, text: &str) {
    ui.spacing_mut().item_spacing.y = 4.0;
    for line in text.split('•').map(str::trim).filter(|l| !l.is_empty()) {
        let mut job = egui::text::LayoutJob::default();
        let (k, v) = match line.split_once(':') {
            Some((k, v)) if k.chars().count() < 40 => (format!("{}:", k.to_uppercase()), v.to_string()),
            _ => (String::new(), line.to_string()),
        };
        job.append(&k, 0.0, egui::TextFormat::simple(egui::FontId::proportional(11.0), theme::TEXT2));
        job.append(&v, 3.0, egui::TextFormat::simple(egui::FontId::proportional(12.5), theme::WEAK));
        ui.add(egui::Label::new(job).wrap());
    }
}

#[allow(clippy::too_many_arguments)]
fn right_column(ui: &mut egui::Ui, a: &StoreAppInfo, ex: &store::Extras, page: &StorePage, st: &store::StoreState, m: &Mine, acts: &mut Acts, pc: &mut PageCtx) {
    let id = a.app_id;
    let f = &ex.facts;
    // ----- Is it for you: own hours, reviews, friends -----
    let min = m.minutes.get(&id).copied().unwrap_or(0);
    let mut have: Vec<(u64, String)> = Vec::new();
    let mut wants: Vec<(u64, String)> = Vec::new();
    if let Some(fr) = &ex.friends {
        for (who, min) in &fr.ever {
            have.push((*who, trf!("{:.1} ч в игре", "{:.1} hrs on record", *min as f32 / 60.0)));
        }
        for who in &fr.owns {
            if !have.iter().any(|h| h.0 == *who) {
                have.push((*who, tr!("есть в библиотеке", "owns the game").into()));
            }
        }
        wants = fr.wants.iter().map(|w| (*w, String::new())).collect();
    }
    if min > 0 || a.review_summary.is_some() || !have.is_empty() || !wants.is_empty() {
        let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 34.0), egui::Sense::hover());
        ui.painter().rect_filled(r, 0.0, egui::Color32::from_black_alpha(170));
        let g = ui.painter().layout_no_wrap(tr!("Подойдет ли вам эта игра?", "Is this game relevant to you?").to_string(), egui::FontId::proportional(14.0), egui::Color32::WHITE);
        ui.painter().galley(egui::pos2(r.left() + 14.0, r.center().y - g.size().y / 2.0), g, egui::Color32::WHITE);
        ui.add_space(-ui.spacing().item_spacing.y);
        side_box(ui, "", |ui| {
            // A yellow dot - for information, a green check - a good sign.
            let line = |ui: &mut egui::Ui, good: bool, parts: &[(String, egui::Color32)]| {
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(egui::vec2(14.0, 18.0), egui::Sense::hover());
                    if good {
                        theme::icon_check(ui.painter(), egui::Rect::from_center_size(r.center(), egui::vec2(11.0, 11.0)), LIME);
                    } else {
                        ui.painter().circle_filled(r.center(), 6.0, egui::Color32::from_rgb(222, 184, 40));
                        ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, "i", theme::semibold(10.0), egui::Color32::BLACK);
                    }
                    let mut job = egui::text::LayoutJob::default();
                    for (t, c) in parts {
                        job.append(t, 0.0, egui::TextFormat::simple(egui::FontId::proportional(12.5), *c));
                    }
                    ui.add(egui::Label::new(job).wrap().selectable(false));
                });
            };
            if min > 0 {
                line(ui, false, &[(trf!("{:.1} ч. в игре", "{:.1} hours played", min as f32 / 60.0), theme::TEXT2)]);
            }
            if let Some(r) = &a.review_summary {
                let (short, c) = review_short(r);
                line(ui, c == theme::LINK, &[(tr!("Обзоры пользователей: ", "User reviews: ").to_string(), theme::TEXT2), (short, c)]);
            }
            let faces = |ui: &mut egui::Ui, title: String, list: &[(u64, String)]| {
                if list.is_empty() {
                    return;
                }
                line(ui, false, &[(title, theme::LINK)]);
                ui.horizontal(|ui| {
                    ui.add_space(14.0);
                    ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(5.0, 5.0);
                    for (who, what) in list.iter().take(12) {
                        let (name, face) = m.people.get(who).cloned().unwrap_or_else(|| (crate::social::unknown_name(), String::new()));
                        let (r, resp) = ui.allocate_exact_size(egui::vec2(32.0, 32.0), egui::Sense::click());
                        crate::looks::face(ui, r, *who, &face);
                        ui.painter().rect_stroke(r, 0.0, egui::Stroke::new(1.0_f32, if resp.hovered() { theme::ONLINE } else { theme::OFFLINE }));
                        let tip = if what.is_empty() { name } else { format!("{name}: {what}") };
                        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tip).clicked() {
                            ask(UiReq::Person(*who));
                        }
                    }
                    });
                });
            };
            faces(ui, trf!("Друзей с этой игрой: {}", "Friends who own this game: {}", have.len()), &have);
            faces(ui, trf!("Хотят купить: {}", "Friends who want it: {}", wants.len()), &wants);
        });
    }
    // ----- Features -----
    if !f.features.is_empty() {
        side_box(ui, "", |ui| {
            ui.spacing_mut().item_spacing.y = 3.0;
            let key = egui::Id::new(("features_all", id));
            let all: bool = ui.data(|d| d.get_temp(key)).unwrap_or(false);
            for (n, t) in f.features.iter().take(if all { usize::MAX } else { 12 }) {
                let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 23.0), egui::Sense::hover());
                let b = egui::Rect::from_min_size(r.min, egui::vec2(32.0, r.height()));
                ui.painter().rect_filled(b, 0.0, egui::Color32::from_black_alpha(90));
                ui.painter().rect_filled(egui::Rect::from_min_max(egui::pos2(b.right() + 1.0, r.top()), r.max), 0.0, blue(18));
                feature_icon(*n)(ui.painter(), egui::Rect::from_center_size(b.center(), egui::vec2(13.0, 13.0)), egui::Color32::WHITE);
                let mut job = egui::text::LayoutJob::simple_singleline(t.clone(), egui::FontId::proportional(12.0), theme::LINK);
                job.wrap = egui::text::TextWrapping::truncate_at_width(r.width() - 46.0);
                let g = ui.painter().layout_job(job);
                ui.painter().galley(egui::pos2(b.right() + 9.0, r.center().y - g.size().y / 2.0), g, theme::LINK);
            }
            if f.features.len() > 12 && theme::text_link(ui, &if all { tr!("Свернуть", "Collapse").to_string() } else { trf!("Еще {}", "{} more", f.features.len() - 12) }).clicked() {
                ui.data_mut(|d| d.insert_temp(key, !all));
            }
        });
    }
    languages(ui, id, f, page);
    if f.achievements > 0 {
        side_box(ui, &trf!("Достижений в Steam: {}", "Includes {} Steam Achievements", f.achievements), |ui| {
            let n = 4;
            let s = ((ui.available_width() - 4.0 * n as f32) / (n + 1) as f32).min(64.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                for (name, url) in f.ach_icons.iter().take(n) {
                    let (r, resp) = ui.allocate_exact_size(egui::vec2(s, s), egui::Sense::hover());
                    egui::Image::new(url.as_str()).paint_quiet(ui, r);
                    resp.on_hover_text(name);
                }
                if see_all(ui, s, f.achievements) {
                    ask(UiReq::Achievements(id, a.name.clone()));
                }
            });
        });
    }
    if !page.points.is_empty() {
        side_box(ui, tr!("Товары в магазине очков", "Points Shop items available"), |ui| {
            let s = ((ui.available_width() - 4.0 * 4.0) / 5.0).min(64.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                for (img, name) in page.points.iter().take(4) {
                    let (r, resp) = ui.allocate_exact_size(egui::vec2(s, s), egui::Sense::hover());
                    ui.painter().rect_filled(r, 0.0, egui::Color32::from_black_alpha(90));
                    egui::Image::new(crate::imgload::sized(img, 128)).paint_quiet(ui, r);
                    resp.on_hover_text(crate::richtext::fix(ui, name));
                }
                if see_all(ui, s, page.points_total) {
                    ask(UiReq::Points(id));
                }
            });
        });
    }
    // ----- Facts and links -----
    side_box(ui, "", |ui| {
        ui.spacing_mut().item_spacing.y = 3.0;
        let line = |ui: &mut egui::Ui, k: &str, v: String, link: bool| -> bool {
            let mut job = egui::text::LayoutJob::default();
            job.append(&format!("{} ", k.to_uppercase()), 0.0, egui::TextFormat::simple(egui::FontId::proportional(10.5), KEY));
            job.append(&v, 2.0, egui::TextFormat::simple(egui::FontId::proportional(12.0), if link { theme::LINK } else { theme::TEXT2 }));
            let r = ui.add(egui::Label::new(job).wrap().selectable(false).sense(if link { egui::Sense::click() } else { egui::Sense::hover() }));
            link && r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
        };
        line(ui, tr!("Название:", "Title:"), crate::richtext::fix(ui, &a.name), false);
        if !ex.genres.is_empty() {
            line(ui, tr!("Жанр:", "Genre:"), ex.genres.join(", "), false);
        }
        for (k, list, param) in [(tr!("Разработчик:", "Developer:"), &a.developers, "developer"), (tr!("Издатель:", "Publisher:"), &a.publishers, "publisher"), (tr!("Серия игр:", "Franchise:"), &a.franchises, "franchise")] {
            if let Some(n) = list.first() {
                if line(ui, k, n.clone(), true) {
                    acts.page = Some(Page::List(n.clone(), format!("{param}={}", crate::util::urlencode(n))));
                }
            }
        }
        if let Some(d) = &a.release_date {
            line(ui, tr!("Дата выхода:", "Release date:"), day(d), false);
        }
        if let Some(p) = ex.players {
            line(ui, tr!("Сейчас играют:", "Playing now:"), store::group_digits(p.max(0) as u64), false);
        }
        if !f.controller.is_empty() {
            line(ui, tr!("Геймпад:", "Controller:"), if f.controller == "full" { tr!("полная поддержка", "full support").into() } else { tr!("частичная поддержка", "partial support").into() }, false);
        }
        if ex.deck > 0 {
            let v = match ex.deck {
                3 => tr!("Проверено", "Verified"),
                2 => tr!("Играбельно", "Playable"),
                _ => tr!("Не поддерживается", "Unsupported"),
            };
            line(ui, "Steam Deck:", v.into(), false);
        }
        if f.age > 0 {
            line(ui, tr!("Возраст:", "Age:"), format!("{}+", f.age), false);
        }
        ui.add_space(8.0);
        ui.spacing_mut().item_spacing.y = 2.0;
        // The maker's own site is not Steam: it opens in the browser.
        if let Some(u) = &f.website {
            if side_link(ui, &trf!("Посетить сайт ({})", "Visit the website ({})", crate::chatfmt::host_of(u))) {
                crate::util::open_url(ui.ctx(), u.clone());
            }
        }
        if side_link(ui, tr!("История обновлений и новости", "Update history and news")) {
            ask(UiReq::HubNews(id, a.name.clone()));
        }
        if side_link(ui, tr!("Обсуждения и руководства", "Discussions and guides")) {
            ask(UiReq::Hub(id, a.name.clone()));
        }
        if f.features.iter().any(|x| x.0 == 30 || x.0 == 51) && side_link(ui, tr!("Мастерская", "Visit the Workshop")) {
            ask(UiReq::Workshop(id, a.name.clone()));
        }
        if let Some(u) = &ex.support {
            if side_link(ui, tr!("Поддержка разработчика", "Developer support")) {
                crate::util::open_url(ui.ctx(), u.clone());
            }
        }
        let page = format!("https://store.steampowered.com/app/{id}/");
        if side_link(ui, tr!("Копировать ссылку", "Copy link")) {
            ui.ctx().copy_text(page.clone());
        }
        // Reports and the embed code are forms of the site only.
        if side_link(ui, tr!("Пожаловаться (на сайте)", "Report (on the website)")) {
            crate::util::open_url(ui.ctx(), page);
        }
    });
    if let Some(s) = f.metacritic {
        side_box(ui, "", |ui| {
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(egui::vec2(44.0, 44.0), egui::Sense::hover());
                let c = if s >= 75 { egui::Color32::from_rgb(102, 204, 51) } else if s >= 50 { egui::Color32::from_rgb(220, 180, 50) } else { egui::Color32::from_rgb(210, 70, 60) };
                ui.painter().rect_filled(r, 0.0, c);
                ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, s.to_string(), egui::FontId::proportional(20.0), egui::Color32::WHITE);
                ui.add_space(4.0);
                ui.add(egui::Label::new(egui::RichText::new("Metacritic").font(theme::semibold(19.0)).color(egui::Color32::WHITE)).selectable(false));
            });
        });
    }
    // Not on the Steam page: how the price changed, and whether a friend can get it as a gift.
    if !a.is_free {
        side_box(ui, "", |ui| {
            if !a.coming_soon && a.price.is_some() {
                gift_block(ui, id, st, &mut acts.cmds, pc);
            }
            price_history_block(ui, id, st, &mut acts.cmds, pc);
        });
    }
}

/// The last square of a row of pictures: "See all 17".
fn see_all(ui: &mut egui::Ui, s: f32, n: u32) -> bool {
    let (r, resp) = ui.allocate_exact_size(egui::vec2(s, s), egui::Sense::click());
    let hot = resp.hovered();
    ui.painter().rect_filled(r, 0.0, blue(if hot { 120 } else { 26 }));
    let c = if hot { egui::Color32::WHITE } else { theme::TEXT2 };
    let text = if n > 0 { trf!("Все\n({n})", "All\n({n})") } else { tr!("Все", "All").to_string() };
    ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, text, egui::FontId::proportional(12.0), c);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// The table of languages: interface, full audio, subtitles.
fn languages(ui: &mut egui::Ui, id: u32, f: &store::Facts, page: &StorePage) {
    // Subtitles are known only from the web page.
    let subs = !page.languages.is_empty();
    let list: Vec<(String, [bool; 3])> = if subs { page.languages.clone() } else { f.languages.iter().map(|(n, a)| (n.clone(), [true, *a, false])).collect() };
    if list.is_empty() {
        return;
    }
    side_box(ui, tr!("Языки:", "Languages:"), |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        let key = egui::Id::new(("langs_all", id));
        let all: bool = ui.data(|d| d.get_temp(key)).unwrap_or(false);
        let w = ui.available_width();
        let cols = if subs { 3 } else { 2 };
        let cw = 62.0;
        let at = |r: egui::Rect, i: usize| egui::pos2(r.right() - cw * (cols - i) as f32 + cw / 2.0, r.center().y);
        let (r, _) = ui.allocate_exact_size(egui::vec2(w, 18.0), egui::Sense::hover());
        for (i, t) in [tr!("Интерфейс", "Interface"), tr!("Озвучка", "Full Audio"), tr!("Субтитры", "Subtitles")].into_iter().take(cols).enumerate() {
            ui.painter().text(at(r, i), egui::Align2::CENTER_CENTER, t, egui::FontId::proportional(11.0), theme::TEXT2);
        }
        // Own language first, then as Steam lists them.
        let mine = crate::lang::site_language_name();
        let mut order: Vec<&(String, [bool; 3])> = list.iter().collect();
        order.sort_by_key(|l| !l.0.to_lowercase().starts_with(mine));
        for (l, on) in order.into_iter().take(if all { usize::MAX } else { 5 }) {
            let (r, _) = ui.allocate_exact_size(egui::vec2(w, 21.0), egui::Sense::hover());
            ui.painter().hline(r.x_range(), r.top(), egui::Stroke::new(1.0_f32, blue(30)));
            let mut job = egui::text::LayoutJob::simple_singleline(l.clone(), egui::FontId::proportional(12.0), theme::WEAK);
            job.wrap = egui::text::TextWrapping::truncate_at_width((w - cw * cols as f32 - 4.0).max(30.0));
            let g = ui.painter().layout_job(job);
            ui.painter().galley(egui::pos2(r.left(), r.center().y - g.size().y / 2.0), g, theme::WEAK);
            for (i, _) in on.iter().take(cols).enumerate().filter(|x| *x.1) {
                theme::icon_check(ui.painter(), egui::Rect::from_center_size(at(r, i), egui::vec2(9.0, 9.0)), theme::LINK);
            }
        }
        if list.len() > 5 {
            ui.add_space(6.0);
            let t = if all { tr!("Свернуть", "Collapse").to_string() } else { trf!("Все поддерживаемые языки ({})", "See all {} supported languages", list.len()) };
            let r = ui.add(egui::Label::new(egui::RichText::new(t).size(12.0).color(theme::LINK)).selectable(false).sense(egui::Sense::click()));
            if r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                ui.data_mut(|d| d.insert_temp(key, !all));
            }
        }
    });
}

/// A row of games on a lighter plate, turned over with arrows. True - "See all" clicked.
#[allow(clippy::too_many_arguments)]
fn game_row(ui: &mut egui::Ui, key: &str, title: &str, ids: &[u32], all: bool, st: &store::StoreState, m: &Mine, acts: &mut Acts) -> bool {
    const GAP: f32 = 10.0;
    const SIDE: f32 = 32.0;
    let mut hit = false;
    egui::Frame::none().fill(blue(16)).rounding(3.0).inner_margin(egui::Margin { left: 0.0, right: 0.0, top: 12.0, bottom: 12.0 }).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 0.0;
        ui.horizontal(|ui| {
            ui.add_space(SIDE);
            let job = theme::spaced(&crate::richtext::fix(ui, &title.to_uppercase()), egui::FontId::proportional(13.5), theme::TEXT2, 0.8);
            ui.add(egui::Label::new(job).selectable(false).truncate());
            if all {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.add_space(SIDE);
                    hit = blue_button(ui, tr!("Показать все", "See All"), false, None).clicked();
                });
            }
        });
        ui.add_space(10.0);
        let w = ui.available_width() - SIDE * 2.0;
        let n = (((w + GAP) / (214.0 + GAP)).floor() as usize).max(2);
        let cw = (w + GAP) / n as f32 - GAP;
        let id = ui.id().with(("game_row", key, ids.first()));
        let pages = ids.len().div_ceil(n).max(1);
        let mut at: usize = ui.data(|d| d.get_temp(id)).unwrap_or(0).min(pages - 1);
        let row = ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.add_space(SIDE);
            for (i, x) in ids.iter().skip(at * n).take(n).enumerate() {
                if i > 0 {
                    ui.add_space(GAP);
                }
                if !st.apps.contains_key(x) {
                    acts.missing.push(*x);
                }
                if card(ui, *x, st.apps.get(x), cw, m).clicked() {
                    acts.page = Some(Page::Game(*x));
                }
            }
        });
        if pages > 1 {
            let r = egui::Rect::from_min_size(egui::pos2(ui.min_rect().left(), row.response.rect.top()), egui::vec2(w + SIDE * 2.0, row.response.rect.height()));
            for (d, icon, x) in [(pages - 1, theme::icon_back as theme::Icon, r.left()), (1, theme::icon_forward as theme::Icon, r.right() - SIDE)] {
                let q = egui::Rect::from_min_size(egui::pos2(x, r.center().y - 34.0), egui::vec2(SIDE, 68.0));
                let b = ui.interact(q, id.with(d == 1), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                icon(ui.painter(), egui::Rect::from_center_size(q.center(), egui::vec2(18.0, 18.0)), if b.hovered() { egui::Color32::WHITE } else { theme::TEXT2.gamma_multiply(0.6) });
                if b.clicked() {
                    at = (at + d) % pages;
                }
            }
            // Where the row is: a thin line with a lighter piece.
            ui.add_space(10.0);
            let (l, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 2.0), egui::Sense::hover());
            let l = l.shrink2(egui::vec2(SIDE, 0.0));
            ui.painter().rect_filled(l, 0.0, blue(30));
            let piece = l.width() / pages as f32;
            ui.painter().rect_filled(egui::Rect::from_min_size(l.min + egui::vec2(piece * at as f32, 0.0), egui::vec2(piece, 2.0)), 0.0, theme::TEXT2.gamma_multiply(0.7));
            ui.data_mut(|d| d.insert_temp(id, at));
        }
    });
    ui.add_space(12.0);
    hit
}

// ---------- Reviews ----------

/// A drop-down of the filter bar: plain text with an arrow.
fn filter_menu(ui: &mut egui::Ui, title: &str, add: impl FnOnce(&mut egui::Ui)) {
    let g = ui.painter().layout_no_wrap(title.to_string(), theme::semibold(12.5), theme::TEXT);
    let (r, resp) = ui.allocate_exact_size(egui::vec2(g.size().x + 32.0, 32.0), egui::Sense::click());
    let pid = ui.id().with(("filter", title));
    let open = ui.memory(|m| m.is_popup_open(pid));
    let c = if resp.hovered() || open { egui::Color32::WHITE } else { theme::TEXT };
    if open {
        ui.painter().rect_filled(r, 0.0, blue(40));
    }
    let x = r.left() + 10.0;
    let gw = g.size().x;
    ui.painter().galley_with_override_text_color(egui::pos2(x, r.center().y - g.size().y / 2.0), g, c);
    theme::icon_caret(ui.painter(), egui::Rect::from_center_size(egui::pos2(x + gw + 10.0, r.center().y), egui::vec2(8.0, 8.0)), c);
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    if resp.clicked() {
        ui.memory_mut(|m| m.toggle_popup(pid));
    }
    egui::popup::popup_below_widget(ui, pid, &resp, egui::PopupCloseBehavior::CloseOnClick, |ui| {
        theme::menu_style(ui);
        ui.set_width(210.0);
        egui::ScrollArea::vertical().max_height(330.0).show(ui, add);
    });
}

fn count_text(n: u64) -> String {
    if n > 0 { format!(" ({})", store::group_digits(n)) } else { String::new() }
}

/// Customer reviews over the whole width: the summary, the filters, helpful ones on the left, the
/// newest on the right.
fn reviews(ui: &mut egui::Ui, appid: u32, a: &StoreAppInfo, page: &StorePage, st: &store::StoreState, acts: &mut Acts) {
    heading(ui, &trf!("Обзоры покупателей: {}", "Customer reviews for {}", a.name), None);
    let table_key = egui::Id::new(("rev_table", appid));
    let mut table: bool = ui.data(|d| d.get_temp(table_key)).unwrap_or(false);
    summary(ui, a, page);
    let rv = st.extras.get(&appid).and_then(|e| e.reviews.as_ref());
    // Language is a Steam code: a language switch of the interface keeps the chosen reviews.
    let (sort, lang, kind) = rv.map_or((0, crate::lang::steam(), 0), |r| (r.sort, r.lang, r.kind));
    if rv.is_none() && st.first_ask(format!("reviews {appid}")) {
        acts.cmds.push(Cmd::Store(StoreCmd::Reviews { appid, sort: 0, kind: 0, lang, page: 1 }));
    }
    let sorts = store::REVIEW_SORTS();
    let langs = store::REVIEW_LANGS();
    let (mut s2, mut l2, mut k2) = (sort, lang, kind);
    let kinds = [
        (0u8, tr!("Все", "All"), page.kinds.0 + page.kinds.1),
        (1, tr!("Положительные", "Positive"), page.kinds.0),
        (2, tr!("Отрицательные", "Negative"), page.kinds.1),
    ];
    egui::Frame::none().fill(egui::Color32::from_black_alpha(70)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            filter_menu(ui, tr!("Тип обзора", "Review Type"), |ui| {
                for (n, t, c) in kinds {
                    if theme::menu_check(ui, k2 == n, &format!("{t}{}", count_text(c))) {
                        k2 = n;
                    }
                }
            });
            filter_menu(ui, tr!("Язык", "Language"), |ui| {
                for (code, t) in langs.iter().copied() {
                    let n = if code == "all" { page.kinds.0 + page.kinds.1 } else { page.by_language.iter().find(|x| x.0 == code).map_or(0, |x| x.1.all) };
                    if theme::menu_check(ui, l2 == code, &format!("{t}{}", count_text(n))) {
                        l2 = code;
                    }
                }
            });
            filter_menu(ui, tr!("Показывать", "Display"), |ui| {
                for (i, s) in sorts.iter().enumerate() {
                    if theme::menu_check(ui, s2 == i as u8, s.1) {
                        s2 = i as u8;
                    }
                }
            });
            if !page.by_language.is_empty() {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.add_space(10.0);
                    if theme::text_link(ui, if table { tr!("Скрыть таблицу языков", "Hide language breakdown") } else { tr!("Обзоры по языкам", "See language breakdown") }).clicked() {
                        table = !table;
                        ui.data_mut(|d| d.insert_temp(table_key, table));
                    }
                });
            }
        });
    });
    if table {
        language_table(ui, page);
    }
    // What is chosen, each with a cross that takes it off.
    ui.add_space(6.0);
    ui.horizontal_wrapped(|ui| {
        ui.label(egui::RichText::new(tr!("Фильтры", "Filters")).size(13.0).color(theme::TEXT2));
        let chip = |ui: &mut egui::Ui, t: &str| {
            let g = ui.painter().layout_no_wrap(t.to_string(), egui::FontId::proportional(12.0), theme::TEXT);
            let (r, resp) = ui.allocate_exact_size(egui::vec2(g.size().x + 30.0, 22.0), egui::Sense::click());
            ui.painter().rect_filled(r, 2.0, if resp.hovered() { egui::Color32::from_rgb(86, 100, 114) } else { egui::Color32::from_rgb(62, 74, 86) });
            ui.painter().galley(egui::pos2(r.left() + 8.0, r.center().y - g.size().y / 2.0), g, theme::TEXT);
            theme::icon_cross(ui.painter(), egui::Rect::from_center_size(egui::pos2(r.right() - 11.0, r.center().y), egui::vec2(7.0, 7.0)), theme::TEXT);
            resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
        };
        if kind != 0 && chip(ui, kinds[kind.min(2) as usize].1) {
            k2 = 0;
        }
        if lang != "all" && chip(ui, langs.iter().find(|l| l.0 == lang).map_or(lang, |l| l.1)) {
            l2 = "all";
        }
        ui.label(egui::RichText::new(sorts.get(sort as usize).map_or("", |s| s.1)).size(12.5).color(theme::WEAK));
    });
    if (s2, l2, k2) != (sort, lang, kind) {
        acts.cmds.push(Cmd::Store(StoreCmd::Reviews { appid, sort: s2, kind: k2, lang: l2, page: 1 }));
    }
    ui.add_space(8.0);
    let w = ui.available_width();
    let two = w >= 700.0;
    let right_w = if two { w * 0.34 } else { w };
    let left_w = if two { w - right_w - 14.0 } else { w };
    let newest = st.extras.get(&appid).and_then(|e| e.newest.as_ref());
    if two && rv.is_some_and(|r| !r.loading) && newest.is_none() && st.first_ask(format!("newest {appid}")) {
        acts.cmds.push(Cmd::Store(StoreCmd::NewestReviews(appid, crate::lang::steam())));
    }
    columns(ui, two, left_w, right_w, 14.0, |ui, right| {
        ui.spacing_mut().item_spacing.y = 4.0;
        let caption = |ui: &mut egui::Ui, t: &str| {
            ui.add(egui::Label::new(theme::spaced(&t.to_uppercase(), theme::semibold(12.5), egui::Color32::WHITE, 0.8)).selectable(false));
        };
        if right {
            // In a narrow window the newest ones are only an order of the first list.
            let Some(list) = newest.filter(|l| two && !l.is_empty()) else { return };
            caption(ui, tr!("Недавно опубликованные", "Recently posted"));
            for r in list {
                review_card(ui, r, st, &mut acts.cmds, true);
            }
            return;
        }
        caption(ui, if sort == 0 { tr!("Самые полезные", "Most helpful reviews") } else { tr!("Обзоры", "Reviews") });
        let Some(rv) = rv else {
            crate::spin::spinner(ui);
            return;
        };
        if let Some(e) = &rv.error {
            ui.colored_label(theme::ERROR, trf!("Не удалось загрузить отзывы: {e}", "Could not load reviews: {e}"));
        }
        if rv.list.is_empty() && !rv.loading && rv.error.is_none() {
            ui.weak(tr!("Отзывов с такими условиями нет.", "No reviews with these conditions."));
            if lang != "all" && theme::text_link(ui, tr!("Показать на всех языках", "Show in all languages")).clicked() {
                acts.cmds.push(Cmd::Store(StoreCmd::Reviews { appid, sort, kind, lang: "all", page: 1 }));
            }
        }
        for r in &rv.list {
            review_card(ui, r, st, &mut acts.cmds, false);
        }
        if rv.loading {
            crate::spin::spinner(ui);
        } else if rv.more && blue_button(ui, tr!("Показать еще", "Show more"), false, None).clicked() {
            acts.cmds.push(Cmd::Store(StoreCmd::Reviews { appid, sort, kind, lang, page: rv.pages + 1 }));
        }
    });
}

/// The plate with the rating in the own language and two lines beside it.
fn summary(ui: &mut egui::Ui, a: &StoreAppInfo, page: &StorePage) {
    let Some(total) = &a.review_summary else {
        ui.label(egui::RichText::new(tr!("Обзоров пока мало.", "Not many reviews yet.")).color(theme::WEAK));
        ui.add_space(6.0);
        return;
    };
    let (total_words, total_c) = review_short(total);
    let total_n = if page.total.all > 0 { store::group_digits(page.total.all) } else { review_parts(total).2 };
    let main = page.verdicts.last();
    let (label, words, count) = match main {
        Some(v) => (v.label.clone(), v.verdict.clone(), v.count.clone()),
        None => (tr!("Все обзоры:", "All reviews:").to_string(), total_words.clone(), format!("({total_n})")),
    };
    let w = ui.available_width();
    let (r, _) = ui.allocate_exact_size(egui::vec2(w, 70.0), egui::Sense::hover());
    let p = ui.painter();
    let side_w = (w * 0.42).min(400.0);
    let main_w = (w - side_w - 14.0).min(270.0);
    let x = r.center().x - (side_w + 14.0 + main_w) / 2.0;
    let q = egui::Rect::from_min_size(egui::pos2(x, r.top()), egui::vec2(main_w, 66.0));
    p.rect_filled(q, 3.0, blue(34));
    let c = verdict_color(&words);
    let mid = |y: f32, t: String, font: egui::FontId, c: egui::Color32| {
        let mut job = egui::text::LayoutJob::simple_singleline(t, font, c);
        job.wrap = egui::text::TextWrapping::truncate_at_width(main_w - 12.0);
        let g = p.layout_job(job);
        p.galley(egui::pos2(q.center().x - g.size().x / 2.0, y - g.size().y / 2.0), g, c);
    };
    mid(q.top() + 14.0, label.to_uppercase(), egui::FontId::proportional(10.5), theme::WEAK);
    mid(q.top() + 33.0, words, theme::semibold(17.0), c);
    mid(q.top() + 53.0, count, egui::FontId::proportional(11.5), theme::WEAK);
    let recent = (page.verdicts.len() > 1).then(|| &page.verdicts[0]);
    let rows = [
        Some((tr!("Всего на всех языках:", "Total reviews in all languages:"), total_n, total_words, total_c, page.total)),
        recent.map(|v| (tr!("Недавние на всех языках:", "Recent reviews in all languages:"), v.count.trim_matches(['(', ')']).to_string(), v.verdict.clone(), verdict_color(&v.verdict), page.recent)),
    ];
    for (i, (k, n, words, c, count)) in rows.into_iter().flatten().enumerate() {
        let b = egui::Rect::from_min_size(egui::pos2(q.right() + 14.0, r.top() + 5.0 + 31.0 * i as f32), egui::vec2(side_w, 25.0));
        p.rect_filled(b, 3.0, blue(26));
        let words = if count.all > 0 { format!("{words} · {}%", count.percent()) } else { words };
        let g = p.layout_no_wrap(words, egui::FontId::proportional(12.0), c);
        let gx = b.right() - 10.0 - g.size().x;
        p.galley(egui::pos2(gx, b.center().y - g.size().y / 2.0), g, c);
        let mut job = egui::text::LayoutJob::default();
        job.append(k, 0.0, egui::TextFormat::simple(egui::FontId::proportional(12.0), theme::WEAK));
        job.append(&n, 4.0, egui::TextFormat::simple(theme::semibold(12.0), egui::Color32::WHITE));
        job.wrap = egui::text::TextWrapping::truncate_at_width((gx - b.left() - 18.0).max(20.0));
        let g = p.layout_job(job);
        p.galley(egui::pos2(b.left() + 10.0, b.center().y - g.size().y / 2.0), g, theme::WEAK);
    }
    // The lines from the edges of the page to the plates.
    let line = egui::Stroke::new(1.0_f32, blue(40));
    p.hline(r.left()..=(q.left() - 12.0).max(r.left()), q.center().y, line);
    p.hline((q.right() + 26.0 + side_w).min(r.right())..=r.right(), q.center().y, line);
    ui.add_space(8.0);
}

/// Reviews by language: how many and how many positive.
fn language_table(ui: &mut egui::Ui, page: &StorePage) {
    let names = store::REVIEW_LANGS();
    egui::Frame::none().fill(egui::Color32::from_black_alpha(50)).inner_margin(egui::Margin::symmetric(12.0, 8.0)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 0.0;
        let w = ui.available_width();
        let line = |ui: &mut egui::Ui, name: &str, c: Count, i: usize| {
            let (r, _) = ui.allocate_exact_size(egui::vec2(w, 21.0), egui::Sense::hover());
            if i % 2 == 1 {
                ui.painter().rect_filled(r, 0.0, blue(12));
            }
            let f = egui::FontId::proportional(12.0);
            ui.painter().text(r.left_center() + egui::vec2(6.0, 0.0), egui::Align2::LEFT_CENTER, name, f.clone(), theme::TEXT2);
            ui.painter().text(egui::pos2(r.left() + w * 0.5, r.center().y), egui::Align2::RIGHT_CENTER, store::group_digits(c.all), f.clone(), theme::TEXT2);
            let col = if c.percent() >= 70 { theme::LINK } else if c.percent() >= 40 { egui::Color32::from_rgb(190, 160, 90) } else { egui::Color32::from_rgb(200, 90, 70) };
            ui.painter().text(egui::pos2(r.right() - 8.0, r.center().y), egui::Align2::RIGHT_CENTER, trf!("{}% положительных", "{}% positive", c.percent()), f, col);
        };
        for (i, (code, c)) in page.by_language.iter().enumerate() {
            line(ui, names.iter().find(|n| n.0 == code).map_or(code.as_str(), |n| n.1), *c, i);
        }
    });
}

/// A review: who wrote it on the left, the verdict, the hours, the text and the votes on the right.
/// `narrow` - the form of the right column, without the author's block.
fn review_card(ui: &mut egui::Ui, r: &store::Review, st: &store::StoreState, cmds: &mut Vec<Cmd>, narrow: bool) {
    // Hours at review time and the full text exist only on the review page: loaded once, when the card is seen.
    let full = st.review_full.get(&r.url);
    let at = match full {
        Some(Ok((_, _, at))) => at.clone(),
        Some(Err(_)) => String::new(),
        None => {
            let here = egui::Rect::from_min_size(ui.cursor().min, egui::vec2(ui.available_width(), 160.0));
            if !narrow && !r.url.is_empty() && ui.is_rect_visible(here) && st.first_ask(format!("review {}", r.url)) {
                cmds.push(Cmd::Store(StoreCmd::ReviewFull(r.url.clone())));
            }
            String::new()
        }
    };
    let verdict = if r.positive { tr!("Рекомендую", "Recommended") } else { tr!("Не рекомендую", "Not Recommended") };
    egui::Frame::none().fill(egui::Color32::from_black_alpha(60)).inner_margin(egui::Margin::same(if narrow { 0.0 } else { 8.0 })).show(ui, |ui| {
        ui.set_width(ui.available_width());
        let w = ui.available_width();
        let person_w = if narrow { 0.0 } else { (w * 0.3).clamp(120.0, 200.0) };
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            if !narrow {
                ui.vertical(|ui| {
                    ui.set_width(person_w);
                    ui.horizontal_top(|ui| {
                        let (q, _) = ui.allocate_exact_size(egui::vec2(34.0, 34.0), egui::Sense::hover());
                        ui.painter().rect_filled(q, 0.0, theme::BUTTON());
                        if !r.avatar.is_empty() {
                            egui::Image::new(r.avatar.as_str()).paint_quiet(ui, q);
                        }
                        ui.add_space(8.0);
                        ui.vertical(|ui| {
                            ui.set_width(person_w - 50.0);
                            ui.spacing_mut().item_spacing.y = 2.0;
                            ui.add(egui::Label::new(egui::RichText::new(crate::richtext::fix(ui, &r.author)).font(theme::semibold(12.5)).color(egui::Color32::from_rgb(142, 170, 192))).truncate());
                            if !r.products.is_empty() {
                                ui.add(egui::Label::new(egui::RichText::new(&r.products).size(11.0).color(theme::WEAK)).wrap().selectable(false));
                            }
                        });
                    });
                });
            }
            ui.vertical(|ui| {
                ui.set_width(w - person_w);
                ui.spacing_mut().item_spacing = egui::vec2(6.0, 5.0);
                let h = if narrow { 24.0 } else { 38.0 };
                let (q, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), h), egui::Sense::hover());
                ui.painter().rect_filled(q, 0.0, egui::Color32::from_black_alpha(70));
                thumb(ui.painter(), egui::Rect::from_min_size(q.min, egui::vec2(h, h)), r.positive);
                let one = |t: String, font: egui::FontId, c: egui::Color32, room: f32| {
                    let mut job = egui::text::LayoutJob::simple_singleline(t, font, c);
                    job.wrap = egui::text::TextWrapping::truncate_at_width(room.max(20.0));
                    ui.painter().layout_job(job)
                };
                let x = q.left() + h + 8.0;
                if narrow {
                    let hours = one(r.hours.clone(), egui::FontId::proportional(11.0), theme::WEAK, 110.0);
                    let hx = q.right() - hours.size().x - 8.0;
                    ui.painter().galley(egui::pos2(hx, q.center().y - hours.size().y / 2.0), hours, theme::WEAK);
                    let g = one(crate::richtext::fix(ui, &r.author), egui::FontId::proportional(12.0), theme::TEXT, hx - x - 8.0);
                    ui.painter().galley(egui::pos2(x, q.center().y - g.size().y / 2.0), g, theme::TEXT);
                } else {
                    let g = one(verdict.to_string(), egui::FontId::proportional(14.5), egui::Color32::WHITE, q.right() - x - 8.0);
                    ui.painter().galley(egui::pos2(x, q.top() + 3.0), g, egui::Color32::WHITE);
                    let hours = if at.is_empty() { r.hours.clone() } else { format!("{} ({at})", r.hours) };
                    let g = one(hours, egui::FontId::proportional(11.0), theme::WEAK, q.right() - x - 8.0);
                    ui.painter().galley(egui::pos2(x, q.top() + 21.0), g, theme::WEAK);
                }
                let pad = if narrow { 8.0 } else { 0.0 };
                egui::Frame::none().inner_margin(egui::Margin { left: pad, right: pad, top: 0.0, bottom: pad }).show(ui, |ui| review_body(ui, r, full, st, cmds, narrow));
            });
        });
    });
    ui.add_space(8.0);
}

type FullReview = Result<(String, u64, String), String>;

/// The date, the text (cut when it is long), the votes and the awards of a review.
fn review_body(ui: &mut egui::Ui, r: &store::Review, full: Option<&FullReview>, st: &store::StoreState, cmds: &mut Vec<Cmd>, narrow: bool) {
    ui.set_width(ui.available_width());
    ui.add(egui::Label::new(egui::RichText::new(r.date.to_uppercase()).size(10.0).color(theme::DIM)).selectable(false));
    let text = match full {
        Some(Ok((t, _, _))) if !t.is_empty() => t.as_str(),
        _ => r.text.as_str(),
    };
    let key = egui::Id::new(("review_open", &r.url, narrow));
    let open: bool = ui.data(|d| d.get_temp(key)).unwrap_or(false);
    let mut job = egui::text::LayoutJob::simple(crate::richtext::fix(ui, text), egui::FontId::proportional(12.5), egui::Color32::from_rgb(172, 178, 184), ui.available_width());
    if !open {
        job.wrap.max_rows = 12;
    }
    let g = ui.painter().layout_job(job);
    let cut = g.elided || full.is_none() && (r.text.ends_with('…') || r.text.ends_with("..."));
    ui.add(egui::Label::new(g));
    if cut || open {
        let t = if open { tr!("Свернуть", "Read less") } else { tr!("Читать дальше", "Read more") };
        if theme::text_link(ui, t).clicked() {
            ui.data_mut(|d| d.insert_temp(key, !open));
            if !open && full.is_none() && !r.url.is_empty() {
                cmds.push(Cmd::Store(StoreCmd::ReviewFull(r.url.clone())));
            }
        }
    }
    let (line, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 1.0), egui::Sense::hover());
    ui.painter().rect_filled(line, 0.0, blue(44));
    // Own vote in this session is added to Steam's numbers (we do not reread Steam's list itself).
    let mine = st.review_mine.get(&r.url).copied();
    if !r.url.is_empty() {
        ui.add(egui::Label::new(egui::RichText::new(tr!("Был ли обзор полезен?", "Was this review helpful?")).size(11.5).color(theme::DIM)).selectable(false));
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(4.0, 4.0);
            // The vote looks like a small dark button; the chosen one is lit.
            let button = |ui: &mut egui::Ui, t: &str, on: bool, up: Option<bool>| {
                let g = ui.painter().layout_no_wrap(t.to_string(), egui::FontId::proportional(12.0), theme::LINK);
                let iw = if up.is_some() { 15.0 } else { 0.0 };
                let (q, resp) = ui.allocate_exact_size(egui::vec2(g.size().x + 14.0 + iw, 22.0), egui::Sense::click());
                ui.painter().rect_filled(q, 2.0, blue(if on { 150 } else if resp.hovered() { 90 } else { 18 }));
                let c = if on || resp.hovered() { egui::Color32::WHITE } else { theme::LINK };
                if let Some(up) = up {
                    crate::hub::icon_thumb(ui.painter(), egui::Rect::from_center_size(egui::pos2(q.left() + 13.0, q.center().y), egui::vec2(11.0, 11.0)), c, up);
                }
                ui.painter().galley_with_override_text_color(egui::pos2(q.left() + 7.0 + iw, q.center().y - g.size().y / 2.0), g, c);
                crate::exp::clicked(&resp.on_hover_cursor(egui::CursorIcon::PointingHand), t)
            };
            for (kind, t, up) in [(0u8, tr!("Да", "Yes"), Some(true)), (1, tr!("Нет", "No"), Some(false)), (2, tr!("Забавный", "Funny"), None)] {
                if button(ui, t, mine == Some(kind), up) && mine != Some(kind) {
                    cmds.push(Cmd::Store(StoreCmd::ReviewVote { url: r.url.clone(), kind }));
                }
            }
            if let Some(Ok((_, rid, _))) = full {
                if *rid > 0 && button(ui, tr!("Наградить", "Award"), false, None) {
                    ask(UiReq::Award(1, rid.to_string(), trf!("обзор {}", "review {}", r.author)));
                }
            }
            if theme::text_link(ui, tr!("Комментарии", "Comments")).clicked() {
                crate::reviewpage::open(&r.url);
            }
            if let Some(m) = st.review_vote.get(&r.url).filter(|m| !m.is_empty()) {
                ui.label(egui::RichText::new(m).size(11.0).color(theme::WEAK));
            }
        });
    }
    let helpful = r.helpful_n + u32::from(mine == Some(0));
    let funny = r.funny_n + u32::from(mine == Some(2));
    let small = |ui: &mut egui::Ui, t: String| ui.add(egui::Label::new(egui::RichText::new(t).size(11.0).color(theme::DIM)).selectable(false));
    if helpful > 0 {
        small(ui, trf!("Обзор полезен: {helpful}", "Found this review helpful: {helpful}"));
    }
    if funny > 0 {
        small(ui, trf!("Обзор забавен: {funny}", "Found this review funny: {funny}"));
    }
    // Steam points awards (reactions): a picture with a count.
    if !r.awards.is_empty() {
        ui.horizontal_wrapped(|ui| {
            for (id, n) in r.awards.iter().take(8) {
                let (q, _) = ui.allocate_exact_size(egui::vec2(18.0, 18.0), egui::Sense::hover());
                egui::Image::new(format!("https://store.fastly.steamstatic.com/public/images/loyalty/reactions/still/{id}.png")).paint_quiet(ui, q);
                small(ui, n.to_string());
            }
        });
    }
}
