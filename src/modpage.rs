//! A Workshop page inside the program: a mod or a collection. Pictures, subscribing, votes, the
//! description, comments, change notes, the author, the items it needs or consists of.

use crate::comments::{CommentsUi, Key};
use crate::net::{self, Cmd, NetState};
use crate::social::{SocialCmd, WorkshopState};
use crate::pagekit;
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

pub fn page(ui: &mut egui::Ui, id: u64, w: &mut WsUi, ws: &WorkshopState, groups: Option<&crate::workshop::Groups>, net: &NetState, cmds: &mut Vec<Cmd>) {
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
    // The name, the stars at the right.
    let votes = it.votes_up as u64 + it.votes_down as u64;
    ui.horizontal_top(|ui| {
        let all = ui.available_width();
        ui.vertical(|ui| {
            ui.set_width(all - 110.0);
            ui.add(egui::Label::new(egui::RichText::new(crate::richtext::fix(ui, &it.title)).size(23.0).color(Color32::WHITE)).wrap());
        });
        let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 36.0), egui::Sense::hover());
        if votes > 0 {
            stars(ui.painter(), egui::pos2(r.right() - 60.0, r.top() + 11.0), it.votes_up as f32 / votes as f32);
        }
        let t = if votes > 0 { trf!("оценок: {}", "{} ratings", crate::store::group_digits(votes)) } else { tr!("оценок пока мало", "not enough ratings").to_string() };
        ui.painter().text(egui::pos2(r.right(), r.top() + 28.0), egui::Align2::RIGHT_CENTER, t, egui::FontId::proportional(11.5), theme::WEAK);
    });
    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        let count = |t: &str, n: u64| if n > 0 { format!("{t} ({})", crate::store::group_digits(n)) } else { t.to_string() };
        theme::tab_value(ui, &mut w.page.tab, Tab::About, tr!("Описание", "Description"));
        theme::tab_value(ui, &mut w.page.tab, Tab::Comments, count(tr!("Комментарии", "Comments"), d.comments_total.max(0) as u64));
        // A page of its own, with topics, replies and "Start a new discussion".
        if theme::tab(ui, false, tr!("Обсуждения", "Discussions")).clicked() {
            crate::storewin::ask(crate::storewin::UiReq::Link(crate::route::mod_forum(id)));
        }
        if d.changes_total > 0 {
            theme::tab_value(ui, &mut w.page.tab, Tab::Changes, count(tr!("Изменения", "Change Notes"), d.changes_total.into()));
        }
    });
    ui.add_space(8.0);
    let key = Key::file(it.creator, id);
    match w.page.tab {
        Tab::Comments => crate::comments::show(ui, key, true, &mut w.page.comments, net, cmds),
        Tab::Changes => {
            for c in &d.changes {
                pagekit::slate(ui, |ui| {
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
            let side = 250.0;
            let wide = ui.available_width() > 700.0;
            // The pictures on the left, what the item is on the right, the buttons under both.
            pagekit::slate(ui, |ui| {
                if wide {
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = 14.0;
                        let width = ui.available_width() - side - 14.0;
                        ui.vertical(|ui| {
                            ui.set_width(width);
                            pictures(ui, &d, w);
                        });
                        ui.vertical(|ui| {
                            ui.set_width(side);
                            facts(ui, &d, w, groups);
                        });
                    });
                } else {
                    pictures(ui, &d, w);
                    ui.add_space(8.0);
                    facts(ui, &d, w, groups);
                }
                ui.add_space(8.0);
                buttons(ui, &d, w, cmds);
            });
            ui.add_space(10.0);
            if wide {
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
            } else {
                main_column(ui, &d, w, ws, cmds);
                ui.add_space(12.0);
                side_column(ui, &d, w, net, cmds);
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

/// The square preview, tags by their groups, the size and dates.
fn facts(ui: &mut egui::Ui, d: &WorkshopItemPage, w: &mut WsUi, groups: Option<&crate::workshop::Groups>) {
    let it = &d.item;
    let side = ui.available_width().min(250.0);
    if !it.preview_url.is_empty() {
        let (r, _) = ui.allocate_exact_size(egui::vec2(side, side * 0.6), egui::Sense::hover());
        ui.painter().rect_filled(r, 0.0, Color32::from_black_alpha(90));
        let img = egui::Image::new(crate::richtext::ugc_small(&it.preview_url, 320)).max_size(r.size()).maintain_aspect_ratio(true);
        let size = img.load_and_calc_size(ui, r.size()).unwrap_or(r.size());
        img.paint_quiet(ui, egui::Rect::from_center_size(r.center(), size));
        ui.add_space(6.0);
    }
    ui.spacing_mut().item_spacing.y = 3.0;
    // "Game Content: Scripts"; tags outside the known groups stand together.
    let mut lines: Vec<(String, Vec<String>)> = Vec::new();
    for t in it.tags.iter().filter(|t| !t.is_empty()) {
        let g = groups.and_then(|g| g.iter().find(|g| g.1.iter().any(|x| x.0 == *t))).map_or(tr!("Метки", "Tags").to_string(), |g| g.0.clone());
        match lines.iter_mut().find(|l| l.0 == g) {
            Some(l) => l.1.push(t.clone()),
            None => lines.push((g, vec![t.clone()])),
        }
    }
    for (g, tags) in lines {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            ui.label(egui::RichText::new(format!("{}:", crate::richtext::fix(ui, &g))).size(12.0).color(theme::WEAK));
            for (i, t) in tags.iter().enumerate() {
                let text = format!("{}{}", crate::richtext::fix(ui, t), if i + 1 < tags.len() { "," } else { "" });
                if ui.add(egui::Label::new(egui::RichText::new(text).size(12.0).color(theme::LINK)).selectable(false).sense(egui::Sense::click())).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    w.by_tag(t);
                }
            }
        });
    }
    ui.add_space(4.0);
    if it.file_size > 0 {
        line(ui, tr!("Размер", "File Size"), net::fmt_bytes(it.file_size));
    }
    line(ui, tr!("Опубликован", "Posted"), crate::comments::date(it.time_created.max(0) as u64));
    if it.time_updated > it.time_created {
        line(ui, tr!("Обновлен", "Updated"), crate::comments::date(it.time_updated.max(0) as u64));
    }
    if d.changes_total > 0 && theme::text_link(ui, &trf!("Изменений: {} (показать)", "{} Change Notes (view)", d.changes_total)).clicked() {
        w.page.tab = Tab::Changes;
    }
}

/// The main picture and the small ones under it.
fn pictures(ui: &mut egui::Ui, d: &WorkshopItemPage, w: &mut WsUi) {
    let it = &d.item;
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
        let big = egui::vec2(width, (width * 9.0 / 16.0).min(400.0));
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
}

/// Rating, favorites, awards, the link.
fn buttons(ui: &mut egui::Ui, d: &WorkshopItemPage, w: &mut WsUi, cmds: &mut Vec<Cmd>) {
    let it = &d.item;
    let (id, appid) = (it.id, w.appid);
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
}

/// Subscribing and the description.
fn main_column(ui: &mut egui::Ui, d: &WorkshopItemPage, w: &mut WsUi, ws: &WorkshopState, cmds: &mut Vec<Cmd>) {
    let it = &d.item;
    let (id, appid) = (it.id, w.appid);
    if it.kind == WorkshopItemKind::Item {
        let on = ws.sub_ids.get(&appid).is_some_and(|s| s.contains(&id));
        pagekit::dark(ui, |ui| {
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let (text, fill, dark) = if on { (tr!("Вы подписаны", "Subscribed"), theme::BUTTON(), theme::BUTTON()) } else { (tr!("+ Подписаться", "+ Subscribe"), theme::PLAY, theme::PLAY_DARK) };
                    let r = theme::action_button(ui, text, fill, dark, None, true);
                    if r.on_hover_text(if on { tr!("Щелкните, чтобы отписаться", "Click to unsubscribe") } else { tr!("Steam скачает мод при следующем запуске игры.", "Steam downloads the mod the next time the game starts.") }).clicked() {
                        cmds.push(Cmd::Social(SocialCmd::WorkshopSubscribe { appid, id, on: !on }));
                    }
                    ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        ui.label(egui::RichText::new(if on { tr!("Мод скачает и обновит Steam", "Steam downloads and updates it") } else { tr!("Подпишитесь, чтобы скачать", "Subscribe to download") }).size(12.0).color(theme::WEAK));
                        ui.add(egui::Label::new(egui::RichText::new(crate::richtext::fix(ui, &it.title)).font(theme::semibold(15.0)).color(Color32::WHITE)).truncate());
                    });
                });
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

/// The author, the numbers, what the mod needs.
fn side_column(ui: &mut egui::Ui, d: &WorkshopItemPage, w: &mut WsUi, net: &NetState, cmds: &mut Vec<Cmd>) {
    let it = &d.item;
    if it.creator != 0 {
        let p = net.profiles.get(&it.creator);
        if p.is_none() {
            let id = ui.id().with(("ws_author", it.creator));
            if !ui.data_mut(|m| std::mem::replace(m.get_temp_mut_or_default::<bool>(id), true)) {
                cmds.push(Cmd::Social(SocialCmd::Profile(it.creator)));
            }
        }
        pagekit::dark(ui, |ui| {
            pagekit::side_title(ui, tr!("Автор", "Created by"));
            let avatar = p.and_then(|p| p.as_ref().ok()).and_then(|p| p.avatar_url.clone()).unwrap_or_default();
            let name = if it.creator_name.is_empty() { crate::social::unknown_name().to_string() } else { it.creator_name.clone() };
            crate::guides::creator_row(ui, it.creator, &name, &avatar, "");
            if theme::text_link(ui, tr!("Мастерская автора", "Author's Workshop")).clicked() {
                crate::storewin::ask(crate::storewin::UiReq::PersonPage(it.creator, Some(crate::person::Tab::Workshop)));
            }
        });
        ui.add_space(8.0);
    }
    pagekit::dark(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 3.0;
        for (k, n) in [
            (tr!("Уникальных посетителей", "Unique Visitors"), it.views),
            (tr!("Подписчиков сейчас", "Current Subscribers"), it.subscriptions),
            (tr!("В избранном", "Current Favorites"), it.favorited),
        ] {
            line(ui, k, crate::store::group_digits(n.into()));
        }
    });
    if !d.required_items.is_empty() {
        ui.add_space(8.0);
        pagekit::dark(ui, |ui| {
            pagekit::side_title(ui, tr!("Нужны для работы", "Required items"));
            for r in &d.required_items {
                if pagekit::side_row(ui, false, &r.title, "").clicked() {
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
