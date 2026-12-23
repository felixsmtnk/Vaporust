//! A Workshop page inside the program: a mod or a collection. Pictures, subscribing, votes, the
//! description, comments, change notes, the author, the items it needs or consists of.

use crate::comments::{CommentsUi, Key};
use crate::net::{self, Cmd, NetState};
use crate::social::{SocialCmd, WorkshopState};
use crate::theme::{self, QuietImage};
use crate::workshopui::{stars, WsUi};
use steam::steam_client::{WorkshopItem, WorkshopItemKind, WorkshopItemPage, WorkshopMedia};
use eframe::egui::{self, Color32};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Tab {
    #[default]
    About,
    Comments,
    Changes,
}

/// State of the open page.
#[derive(Default)]
pub struct ModUi {
    tab: Tab,
    preview: usize,
    comments: CommentsUi,
    /// Confirmation of "subscribe to the whole collection" (true) or "unsubscribe" (false).
    sub_all: Option<bool>,
}

fn head(ui: &mut egui::Ui, t: &str) {
    ui.label(egui::RichText::new(t).font(theme::semibold(15.0)).color(Color32::WHITE));
    ui.add_space(4.0);
}

/// The large preview of a mod page: reduced by Steam in its own proportions (no letterbox bars).
fn preview_big(url: &str) -> String {
    if url.contains("steamusercontent.com") && !url.contains('?') {
        format!("{url}?imw=800&imh=450&ima=fit&impolicy=Letterbox&letterbox=false")
    } else {
        url.to_string()
    }
}

pub fn page(ui: &mut egui::Ui, id: u64, w: &mut WsUi, ws: &WorkshopState, net: &NetState, cmds: &mut Vec<Cmd>) {
    let d = match ws.details.get(&id) {
        None => {
            if w.items_asked.insert(id) {
                cmds.push(Cmd::Social(SocialCmd::WorkshopDetail(id)));
            }
            crate::spin::spinner(ui);
            return;
        }
        Some(Err(e)) => {
            theme::empty(ui, theme::icon_box, tr!("Страница не загрузилась", "The page did not load"), e);
            return;
        }
        Some(Ok(d)) => d.clone(),
    };
    let it = &d.item;
    let collection = it.kind == WorkshopItemKind::Collection;
    ui.add(egui::Label::new(egui::RichText::new(crate::richtext::fix(ui, &it.title)).font(theme::semibold(23.0)).color(Color32::WHITE)).wrap());
    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        let count = |t: &str, n: u64| if n > 0 { format!("{t} ({})", crate::store::group_digits(n)) } else { t.to_string() };
        theme::tab_value(ui, &mut w.page.tab, Tab::About, tr!("Описание", "Description"));
        theme::tab_value(ui, &mut w.page.tab, Tab::Comments, count(tr!("Комментарии", "Comments"), d.comments_total.max(0) as u64));
        if d.changes_total > 0 {
            theme::tab_value(ui, &mut w.page.tab, Tab::Changes, count(tr!("Изменения", "Change notes"), d.changes_total.into()));
        }
    });
    ui.add_space(8.0);
    let key = Key::file(it.creator, id);
    match w.page.tab {
        Tab::Comments => crate::comments::show(ui, key, true, &mut w.page.comments, net, cmds),
        Tab::Changes => {
            for c in &d.changes {
                theme::block(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(egui::RichText::new(trf!("Обновление: {}", "Update: {}", crate::comments::date(c.timestamp.max(0) as u64))).font(theme::semibold(14.0)).color(theme::LIGHT_BLUE));
                    let text = if c.description.trim().is_empty() { tr!("Автор ничего не написал об этом обновлении.", "The author wrote nothing about this update.") } else { c.description.as_str() };
                    crate::richtext::show_blocks(ui, &crate::store::description_blocks(text));
                });
                ui.add_space(8.0);
            }
            if (d.changes.len() as u32) < d.changes_total {
                ui.weak(trf!("Показаны последние {}.", "The latest {} are shown.", d.changes.len()));
            }
        }
        Tab::About => {
            let side = 270.0;
            if ui.available_width() < 740.0 {
                main_column(ui, &d, w, ws, cmds);
                ui.add_space(12.0);
                side_column(ui, &d, w, net, cmds);
            } else {
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 20.0;
                    let width = ui.available_width() - side - 20.0;
                    ui.vertical(|ui| {
                        ui.set_width(width);
                        main_column(ui, &d, w, ws, cmds);
                    });
                    ui.vertical(|ui| {
                        ui.set_width(side);
                        side_column(ui, &d, w, net, cmds);
                    });
                });
            }
            ui.add_space(14.0);
            if collection {
                collection_items(ui, &d, w, ws, cmds);
                ui.add_space(14.0);
            }
            head(ui, tr!("Комментарии", "Comments"));
            crate::comments::show(ui, key, true, &mut w.page.comments, net, cmds);
        }
    }
    ui.add_space(20.0);
}

/// Pictures, the buttons, subscribing, the description.
fn main_column(ui: &mut egui::Ui, d: &WorkshopItemPage, w: &mut WsUi, ws: &WorkshopState, cmds: &mut Vec<Cmd>) {
    let it = &d.item;
    let (id, appid) = (it.id, w.appid);
    // The main picture first; a video is a link to YouTube.
    let mut shots: Vec<&str> = vec![it.preview_url.as_str()];
    shots.extend(d.media.iter().filter_map(|m| match m {
        WorkshopMedia::Picture(url) => Some(url.as_str()),
        WorkshopMedia::Video(_) => None,
    }));
    let mut seen = std::collections::HashSet::new();
    shots.retain(|u| !u.is_empty() && seen.insert(*u));
    let cur = w.page.preview.min(shots.len().saturating_sub(1));
    if let Some(u) = shots.get(cur) {
        let width = ui.available_width();
        let big = egui::vec2(width, (width * 9.0 / 16.0).min(430.0));
        // A dark frame with the picture in its own proportions (Steam previews are not all 16:9).
        let (frame, resp) = ui.allocate_exact_size(big, egui::Sense::click());
        ui.painter().rect_filled(frame, 3.0, theme::TRACK);
        let img = egui::Image::new(preview_big(u)).rounding(3.0);
        if let Ok(egui::load::TexturePoll::Ready { texture }) = img.load_for_size(ui.ctx(), big) {
            let s = texture.size;
            let k = (big.x / s.x).min(big.y / s.y);
            img.paint_quiet(ui, egui::Rect::from_center_size(frame.center(), s * k));
        } else {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(250));
        }
        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            crate::viewer::open_one(ui.ctx(), u.to_string(), it.title.clone());
        }
    }
    let videos: Vec<&str> = d.media.iter().filter_map(|m| match m {
        WorkshopMedia::Video(id) => Some(id.as_str()),
        WorkshopMedia::Picture(_) => None,
    }).collect();
    if shots.len() + videos.len() > 1 {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
            for (i, u) in shots.iter().enumerate().take(24) {
                let (rect, r) = ui.allocate_exact_size(egui::vec2(96.0, 54.0), egui::Sense::click());
                crate::newsfeed::cover_image(ui, rect, u);
                if i == cur {
                    ui.painter().rect_stroke(rect, 2.0, egui::Stroke::new(2.0_f32, theme::ACCENT()));
                }
                if r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    w.page.preview = i;
                }
            }
            for v in videos.iter().take(6) {
                let (rect, r) = ui.allocate_exact_size(egui::vec2(96.0, 54.0), egui::Sense::click());
                ui.painter().rect_filled(rect, 2.0, theme::TRACK);
                theme::icon_play(ui.painter(), egui::Rect::from_center_size(rect.center(), egui::vec2(20.0, 20.0)), if r.hovered() { Color32::WHITE } else { theme::TEXT2 });
                if r.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tr!("Видео на YouTube", "Video on YouTube")).clicked() {
                    crate::util::open_url(ui.ctx(), format!("https://www.youtube.com/watch?v={v}"));
                }
            }
        });
    }
    ui.add_space(8.0);
    ui.horizontal_wrapped(|ui| {
        let vote = d.user_vote;
        let mark = |on: bool, t: &str| if on { egui::RichText::new(t).color(theme::GOOD) } else { egui::RichText::new(t) };
        if crate::exp::button(ui, mark(vote == Some(true), tr!("Нравится", "Like"))).on_hover_text(tr!("Оценить мод (видно автору)", "Rate the mod (the author sees it)")).clicked() {
            cmds.push(Cmd::WsVote { id, up: true });
        }
        if crate::exp::button(ui, mark(vote == Some(false), tr!("Не нравится", "Dislike"))).clicked() {
            cmds.push(Cmd::WsVote { id, up: false });
        }
        let fav = w.favorites.get(&id).copied().unwrap_or(d.favorited);
        if crate::exp::button(ui, if fav { tr!("Убрать из избранного", "Unfavorite") } else { tr!("В избранное", "Favorite") }).clicked() && crate::exp::on() {
            w.favorites.insert(id, !fav);
            cmds.push(Cmd::WsFavorite { id, appid, add: !fav });
        }
        if crate::exp::button(ui, tr!("Наградить...", "Award...")).on_hover_text(tr!("Наградить мод очками Steam", "Award the mod with Steam Points")).clicked() {
            crate::storewin::ask(crate::storewin::UiReq::Award(2, id.to_string(), trf!("мод «{}»", "mod \"{}\"", it.title)));
        }
        if ui.button(tr!("Копировать ссылку", "Copy link")).clicked() {
            ui.ctx().copy_text(page_url(id));
        }
        if theme::text_link(ui, tr!("На сайте", "On the website")).clicked() {
            crate::util::open_url(ui.ctx(), page_url(id));
        }
    });
    ui.add_space(8.0);
    if it.kind == WorkshopItemKind::Item {
        let on = ws.sub_ids.get(&appid).is_some_and(|s| s.contains(&id));
        theme::block(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let (text, fill, dark) = if on { (tr!("Вы подписаны", "Subscribed"), theme::BUTTON(), theme::BUTTON()) } else { (tr!("Подписаться", "Subscribe"), theme::PLAY, theme::PLAY_DARK) };
                let r = theme::action_button(ui, text, fill, dark, None, true);
                if r.on_hover_text(if on { tr!("Щелкните, чтобы отписаться", "Click to unsubscribe") } else { "" }).clicked() {
                    cmds.push(Cmd::Social(SocialCmd::WorkshopSubscribe { appid, id, on: !on }));
                }
                ui.add(egui::Label::new(egui::RichText::new(tr!("Steam скачает мод при следующем запуске игры.", "Steam downloads the mod the next time the game starts.")).size(12.0).color(theme::WEAK)).wrap());
            });
            if let Some(e) = &ws.error {
                ui.colored_label(theme::ERROR, e);
            }
        });
        ui.add_space(10.0);
    }
    if !d.description.trim().is_empty() {
        head(ui, tr!("Описание", "Description"));
        crate::richtext::show_blocks(ui, &crate::store::description_blocks(&d.description));
    }
}

pub(crate) fn page_url(id: u64) -> String {
    format!("https://steamcommunity.com/sharedfiles/filedetails/?id={id}")
}

fn line(ui: &mut egui::Ui, k: &str, v: String) {
    let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 18.0), egui::Sense::hover());
    let f = egui::FontId::proportional(12.5);
    ui.painter().text(r.left_center(), egui::Align2::LEFT_CENTER, k, f.clone(), theme::WEAK);
    ui.painter().text(r.right_center(), egui::Align2::RIGHT_CENTER, v, f, theme::TEXT);
}

/// Rating, the author, sizes and dates, numbers, tags, what the mod needs.
fn side_column(ui: &mut egui::Ui, d: &WorkshopItemPage, w: &mut WsUi, net: &NetState, cmds: &mut Vec<Cmd>) {
    let it = &d.item;
    theme::block(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 3.0;
        let votes = it.votes_up as u64 + it.votes_down as u64;
        let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 20.0), egui::Sense::hover());
        if votes > 0 {
            stars(ui.painter(), r.left_center() + egui::vec2(6.0, 0.0), it.votes_up as f32 / votes as f32);
        }
        let t = if votes > 0 { trf!("оценок: {}", "{} ratings", crate::store::group_digits(votes)) } else { tr!("Оценок пока мало", "Not enough ratings").to_string() };
        ui.painter().text(if votes > 0 { r.left_center() + egui::vec2(74.0, 0.0) } else { r.left_center() }, egui::Align2::LEFT_CENTER, t, egui::FontId::proportional(12.0), theme::WEAK);
        ui.add_space(4.0);
        if it.file_size > 0 {
            line(ui, tr!("Размер", "File size"), net::fmt_bytes(it.file_size));
        }
        line(ui, tr!("Опубликован", "Posted"), crate::comments::date(it.time_created.max(0) as u64));
        if it.time_updated > it.time_created {
            line(ui, tr!("Обновлен", "Updated"), crate::comments::date(it.time_updated.max(0) as u64));
        }
        ui.add_space(4.0);
        for (k, n) in [
            (tr!("Уникальных посетителей", "Unique visitors"), it.views),
            (tr!("Подписчиков сейчас", "Current subscribers"), it.subscriptions),
            (tr!("В избранном", "Current favorites"), it.favorited),
        ] {
            if n > 0 {
                line(ui, k, crate::store::group_digits(n.into()));
            }
        }
    });
    ui.add_space(10.0);
    if it.creator != 0 {
        let p = net.profiles.get(&it.creator);
        if p.is_none() {
            let id = ui.id().with(("ws_author", it.creator));
            if !ui.data_mut(|m| std::mem::replace(m.get_temp_mut_or_default::<bool>(id), true)) {
                cmds.push(Cmd::Social(SocialCmd::Profile(it.creator)));
            }
        }
        theme::block(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(egui::RichText::new(tr!("АВТОР", "CREATED BY")).size(11.5).color(theme::WEAK));
            let avatar = p.and_then(|p| p.as_ref().ok()).and_then(|p| p.avatar_url.clone()).unwrap_or_default();
            let name = if it.creator_name.is_empty() { crate::social::unknown_name().to_string() } else { it.creator_name.clone() };
            crate::guides::creator_row(ui, it.creator, &name, &avatar, "");
        });
        ui.add_space(10.0);
    }
    if !it.tags.is_empty() {
        theme::block(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(egui::RichText::new(tr!("МЕТКИ", "TAGS")).size(11.5).color(theme::WEAK));
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(3.0, 3.0);
                for t in &it.tags {
                    theme::plate(ui, t);
                }
            });
        });
        ui.add_space(10.0);
    }
    if !d.required_items.is_empty() {
        theme::block(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(egui::RichText::new(tr!("НУЖНЫ ДЛЯ РАБОТЫ", "REQUIRED ITEMS")).size(11.5).color(theme::WEAK));
            for r in &d.required_items {
                let t = crate::richtext::fix(ui, &r.title);
                if ui.add(egui::Label::new(egui::RichText::new(t).size(13.0).color(theme::LINK)).truncate().sense(egui::Sense::click())).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    w.open(r.id);
                }
            }
        });
    }
}

/// The items of a collection as tiles, and "Subscribe to all" (asks first).
fn collection_items(ui: &mut egui::Ui, d: &WorkshopItemPage, w: &mut WsUi, ws: &WorkshopState, cmds: &mut Vec<Cmd>) {
    let appid = w.appid;
    let subs = ws.sub_ids.get(&appid).cloned().unwrap_or_default();
    let items: Vec<WorkshopItem> = d.collection_items.clone();
    let missing: Vec<u64> = items.iter().filter(|i| i.kind == WorkshopItemKind::Item && !subs.contains(&i.id)).map(|i| i.id).collect();
    let mine: Vec<u64> = items.iter().filter(|i| i.kind == WorkshopItemKind::Item && subs.contains(&i.id)).map(|i| i.id).collect();
    head(ui, &trf!("Предметы в коллекции ({})", "Items ({})", items.len()));
    ui.horizontal_wrapped(|ui| {
        ui.weak(trf!("Вы подписаны на {} из {}.", "You are subscribed to {} of {}.", items.len() - missing.len(), items.len()));
        match w.page.sub_all {
            None => {
                if !missing.is_empty() && ui.button(trf!("Подписаться на все ({})", "Subscribe to all ({})", missing.len())).clicked() {
                    w.page.sub_all = Some(true);
                }
                if !mine.is_empty() && ui.button(trf!("Отписаться от всех ({})", "Unsubscribe from all ({})", mine.len())).clicked() {
                    w.page.sub_all = Some(false);
                }
            }
            Some(on) => {
                let ids = if on { missing } else { mine };
                ui.label(if on {
                    trf!("Подписаться на {} модов? Steam скачает их при запуске игры.", "Subscribe to {} mods? Steam downloads them when the game starts.", ids.len())
                } else {
                    trf!("Отписаться от {} модов? Steam удалит их файлы.", "Unsubscribe from {} mods? Steam deletes their files.", ids.len())
                });
                if theme::accent_button(ui, tr!("Да", "Yes")).clicked() {
                    cmds.push(Cmd::Social(SocialCmd::WorkshopSubscribeAll { appid, ids, on }));
                    w.page.sub_all = None;
                }
                if ui.button(tr!("Нет", "No")).clicked() {
                    w.page.sub_all = None;
                }
            }
        }
    });
    if let Some(e) = &ws.error {
        ui.colored_label(theme::ERROR, e);
    }
    ui.add_space(6.0);
    if let Some(id) = crate::workshopui::grid(ui, appid, &items, &subs, cmds) {
        w.open(id);
    }
}

#[cfg(test)]
mod live {
    /// Live test (read only): a mod of L4D2 with pictures, its author, comments and change notes.
    #[test]
    #[ignore]
    fn mod_page_live() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let mut c = steam::steam_client::SteamClient::new();
            c.restore_session().await.unwrap();
            let p = c.workshop_item_page(121088946).await.unwrap();
            println!(
                "{} | by {} | media {} | tags {:?} | comments {} | changes {}/{} | needs {} | votes {}/{}",
                p.item.title, !p.item.creator_name.is_empty(), p.media.len(), p.item.tags, p.comments_total, p.changes.len(), p.changes_total, p.required_items.len(), p.item.votes_up, p.item.votes_down
            );
            assert!(p.item.creator != 0 && !p.description.is_empty());
            let colls = crate::workshop::load(&c, &crate::workshop::Key::new(550, crate::workshop::Kind::Collections)).await.unwrap().items;
            let k = c.workshop_item_page(colls[0].id).await.unwrap();
            println!("collection: {} items, first {}", k.collection_items.len(), k.collection_items.first().map_or("", |i| i.title.as_str()));
            assert!(!k.collection_items.is_empty());
        });
    }
}
