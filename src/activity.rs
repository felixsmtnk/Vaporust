//! "Friends activity": what friends played in the last two weeks. For each friend -
//! Web API IPlayerService/GetRecentlyPlayedGames (for those whose game details are visible to you).
//! At the top - games popular among friends.

use crate::net::{Cmd, NetState};
use crate::{webapi, LauncherApp};
use steam::steam_client::SteamClient;
use eframe::egui;
use std::collections::HashMap;

#[derive(Clone, Debug, Default)]
pub struct Recent {
    pub appid: u32,
    pub name: String,
    /// Minutes in two weeks and in total.
    pub two_weeks: u32,
    pub forever: u32,
}

#[derive(Clone, Debug, Default)]
pub struct FriendRecent {
    pub steamid: u64,
    pub name: String,
    pub games: Vec<Recent>,
}

use crate::util::num;

pub fn parse_recent(v: &serde_json::Value) -> Vec<Recent> {
    v["games"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|g| Recent {
            appid: num(&g["appid"]) as u32,
            name: g["name"].as_str().unwrap_or("").to_string(),
            two_weeks: num(&g["playtime_2weeks"]) as u32,
            forever: num(&g["playtime_forever"]) as u32,
        })
        .collect()
}

/// Friends' recent games (6 requests at a time). Friends with hidden details are skipped.
pub async fn load(client: &SteamClient, friends: Vec<(u64, String)>) -> Result<Vec<FriendRecent>, String> {
    let mut set = tokio::task::JoinSet::new();
    let mut out = Vec::new();
    if friends.is_empty() {
        return Ok(out);
    }
    let mut queue = friends.into_iter();
    let mut ok = 0;
    loop {
        while set.len() < 6 {
            let Some((id, name)) = queue.next() else { break };
            let c = client.clone();
            set.spawn(async move {
                let r = webapi::get(&c, "IPlayerService/GetRecentlyPlayedGames/v1", &[("steamid", id.to_string())]).await;
                (id, name, r)
            });
        }
        let Some(done) = set.join_next().await else { break };
        if let Ok((steamid, name, Ok(v))) = done {
            ok += 1;
            let games = parse_recent(&v);
            if !games.is_empty() {
                out.push(FriendRecent { steamid, name, games });
            }
        }
    }
    if ok == 0 {
        return Err(tr!("Steam не ответил.", "Steam did not answer.").into());
    }
    out.sort_by_key(|f| std::cmp::Reverse(f.games.iter().map(|g| g.two_weeks).sum::<u32>()));
    Ok(out)
}

/// Games popular among friends: (appid, name, how many friends, minutes in 2 weeks for all).
pub fn popular(list: &[FriendRecent]) -> Vec<(u32, String, usize, u32)> {
    let mut m: HashMap<u32, (String, usize, u32)> = HashMap::new();
    for f in list {
        for g in &f.games {
            let e = m.entry(g.appid).or_insert((g.name.clone(), 0, 0));
            e.1 += 1;
            e.2 += g.two_weeks;
        }
    }
    let mut v: Vec<_> = m.into_iter().map(|(a, (n, c, t))| (a, n, c, t)).collect();
    v.sort_by(|a, b| b.2.cmp(&a.2).then(b.3.cmp(&a.3)));
    v
}

#[derive(Default)]
pub struct ActivityUi {
    pub open: bool,
    pub asked: bool,
    /// 0 - activity feed, 1 - what they played.
    pub tab: u8,
    pub feed_asked: bool,
    /// The status being written, the game it is about, the one being sent.
    status: String,
    status_app: u32,
    sent: Option<String>,
}

fn hours(min: u32) -> String {
    trf!("{:.1} ч", "{:.1} h", min as f32 / 60.0)
}

impl LauncherApp {
    pub(crate) fn open_activity(&mut self) {
        self.close_extras(crate::View::Activity);
        self.activity_ui.open = true;
        self.activity_ui.asked = false;
        self.view = crate::View::Activity;
    }

    pub(crate) fn ask_activity(&mut self, net: &NetState) {
        let friends: Vec<(u64, String)> = net
            .roster
            .read()
            .unwrap()
            .values()
            .filter(|f| f.relationship == 3 && (f.steam_id >> 52) & 0xF == 1)
            .map(|f| (f.steam_id, f.persona_name.clone().unwrap_or_else(crate::social::unknown_name)))
            .collect();
        let _ = self.tx.send(Cmd::Activity(friends));
    }

    /// "Post a status to your friends...": the text and the game it is about.
    fn status_box(&mut self, ui: &mut egui::Ui, net: &NetState) {
        let u = &mut self.activity_ui;
        crate::theme::block(ui, |ui| {
            ui.set_width(ui.available_width());
            let rows = if u.status.is_empty() { 1 } else { 3 };
            ui.add(egui::TextEdit::multiline(&mut u.status).hint_text(tr!("Напишите статус для друзей", "Post a status to your friends")).margin(egui::Margin::symmetric(8.0, 7.0)).desired_rows(rows).desired_width(f32::INFINITY));
            if !u.status.trim().is_empty() {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new(tr!("Об игре:", "About a game:")).size(12.5).color(crate::theme::WEAK));
                    let mut games: Vec<(u32, String)> = net.owned.iter().map(|g| (g.app_id, g.name.clone())).collect();
                    let name = games.iter().find(|g| g.0 == u.status_app).map_or(tr!("без игры", "none").to_string(), |g| g.1.clone());
                    egui::ComboBox::from_id_salt("status_game").width(220.0).truncate().selected_text(name).show_ui(ui, |ui| {
                        games.sort_by_key(|g| g.1.to_lowercase());
                        ui.selectable_value(&mut u.status_app, 0, tr!("без игры", "none"));
                        for (id, n) in games {
                            ui.selectable_value(&mut u.status_app, id, n);
                        }
                    });
                    if crate::exp::button(ui, tr!("Опубликовать", "Post status")).clicked() {
                        let text = std::mem::take(&mut u.status).trim().to_string();
                        u.sent = Some(text.clone());
                        let _ = self.tx.send(Cmd::PostStatus(text, u.status_app));
                    }
                });
            }
            if let Some(Err(e)) = &net.status_posted {
                // The text comes back: it is not lost with the refusal.
                if let Some(t) = u.sent.take().filter(|_| u.status.is_empty()) {
                    u.status = t;
                }
                ui.label(egui::RichText::new(e).size(12.0).color(crate::theme::WARN));
            }
        });
        ui.add_space(8.0);
    }

    /// "Activity feed" tab in "Activity".
    fn feed_contents(&mut self, ui: &mut egui::Ui, net: &NetState) {
        if !self.activity_ui.feed_asked && net.account.is_some() {
            self.activity_ui.feed_asked = true;
            let _ = self.tx.send(Cmd::Feed { start: 0 });
        }

        self.status_box(ui, net);
        let page = match &net.feed {
            None => {
                crate::spin::spinner(ui);
                return;
            }
            Some(Err(e)) => {
                ui.label(trf!("Не удалось загрузить: {e}", "Could not load: {e}"));
                return;
            }
            Some(Ok(p)) => p,
        };
        let mut open_store = None;
        let mut open_person = None;
        let mut more = None;
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            let mut day = String::new();
            ui.spacing_mut().item_spacing.y = 4.0;
            for e in &page.entries {
                if e.day != day {
                    day = e.day.clone();
                    ui.add_space(10.0);
                    crate::theme::caps_title(ui, &day, None);
                    ui.add_space(2.0);
                }
                // Each event is a card, as on the Steam community activity page: who, what and the game.
                let w = ui.available_width();
                egui::Frame::none().fill(crate::theme::CARD()).rounding(2.0).inner_margin(egui::Margin::same(8.0)).show(ui, |ui| {
                    ui.set_width(w - 16.0);
                    ui.horizontal_top(|ui| {
                        let (a, who) = ui.allocate_exact_size(egui::vec2(38.0, 38.0), egui::Sense::click());
                        let person = net.roster.read().unwrap().values().find(|f| f.avatar_hash.as_ref().is_some_and(|h| e.avatar.contains(h.as_str()))).map(|f| f.steam_id);
                        crate::looks::person(ui, a, person.unwrap_or(0), &e.avatar);
                        if person.is_some() && who.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                            open_person = person;
                        }
                        ui.add_space(4.0);
                        let right = if e.appid.is_some() { 128.0 } else { 0.0 };
                        ui.vertical(|ui| {
                            ui.set_width((ui.available_width() - right).max(80.0));
                            ui.spacing_mut().item_spacing.y = 6.0;
                            // The name of the person stands out, the rest is plain.
                            let mut j = egui::text::LayoutJob::default();
                            j.wrap.max_width = ui.available_width();
                            let t = crate::richtext::fix(ui, &e.text);
                            let name = net.roster.read().unwrap().values().filter_map(|f| f.persona_name.as_ref()).map(|n| crate::richtext::fix(ui, n)).filter(|n| !n.is_empty() && t.starts_with(n.as_str())).max_by_key(|n| n.len()).unwrap_or_default();
                            j.append(&name, 0.0, egui::TextFormat::simple(crate::theme::semibold(13.5), crate::theme::LIGHT_BLUE));
                            j.append(&t[name.len()..], 0.0, egui::TextFormat::simple(egui::FontId::proportional(13.5), crate::theme::TEXT));
                            ui.add_space(1.0);
                            ui.label(j);
                            let pics: Vec<&String> = e.images.iter().filter(|i| i.contains("steamusercontent") || i.contains("/ugc/")).collect();
                            if !pics.is_empty() {
                                ui.horizontal_wrapped(|ui| {
                                    for (n, img) in pics.iter().enumerate() {
                                        let (r, resp) = ui.allocate_exact_size(egui::vec2(200.0, 113.0), egui::Sense::click());
                                        ui.painter().rect_filled(r, 0.0, egui::Color32::from_black_alpha(90));
                                        crate::newsfeed::cover_image(ui, r, &crate::richtext::ugc_small(img, 400));
                                        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                            crate::viewer::open(ui.ctx(), pics.iter().map(|p| (p.split('?').next().unwrap_or("").to_string(), String::new())).collect(), n);
                                        }
                                    }
                                });
                            }
                        });
                        if let Some(app) = e.appid {
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                                let pic = crate::theme::game_tile(ui, egui::vec2(102.0, 38.0), &format!("https://cdn.akamai.steamstatic.com/steam/apps/{app}/capsule_184x69.jpg"), "");
                                if pic.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tr!("Страница игры в магазине", "Game page in the store")).clicked() {
                                    open_store = Some(app);
                                }
                            });
                        }
                    });
                });
            }
            if page.entries.is_empty() {
                crate::theme::empty(ui, crate::theme::icon_friends, tr!("Событий нет", "No events"), "");
            }
            if let Some(n) = page.next {
                if ui.add_enabled(!net.feed_busy, egui::Button::new(tr!("Показать раньше", "Show earlier"))).clicked() {
                    more = Some(n);
                }
            }
        });
        if let Some(a) = open_store {
            self.open_store(Some(a), false);
        }
        if let Some(id) = open_person {
            self.open_profile(id, net);
        }
        if let Some(n) = more {
            let _ = self.tx.send(Cmd::Feed { start: n });
        }
    }

    pub(crate) fn activity_contents(&mut self, ui: &mut egui::Ui, net: &NetState) {
        let feed = self.activity_ui.tab == 0;
        let mut refresh = false;
        crate::theme::page_head(ui, None, tr!("Активность друзей", "Friends activity"), |ui| {
            refresh = crate::theme::text_link(ui, tr!("Обновить", "Refresh")).clicked();
            if if feed { net.feed_busy } else { net.activity_busy } {
                crate::spin::spinner(ui);
            }
        });
        ui.horizontal(|ui| {
            crate::theme::tab_value(ui, &mut self.activity_ui.tab, 0, tr!("Лента событий", "Activity feed"));
            crate::theme::tab_value(ui, &mut self.activity_ui.tab, 1, tr!("Во что играли", "What they played"));
        });
        ui.add_space(4.0);
        if feed {
            if refresh {
                let _ = self.tx.send(Cmd::Feed { start: 0 });
            }
            self.feed_contents(ui, net);
            return;
        }
        if !self.activity_ui.asked && net.account.is_some() && !net.roster.read().unwrap().is_empty() {
            self.activity_ui.asked = true;
            self.ask_activity(net);
        }
        if refresh {
            self.ask_activity(net);
        }
        ui.weak(tr!("Во что друзья играли за последние две недели (у кого данные об играх открыты вам).", "What friends played in the last two weeks (those whose game details are visible to you)."));
        let list = match &net.activity {
            None => {
                crate::spin::spinner(ui);
                return;
            }
            Some(Err(e)) => {
                ui.label(trf!("Не удалось загрузить: {e}", "Could not load: {e}"));
                return;
            }
            Some(Ok(v)) => v,
        };
        let mut open_store = None;
        let mut open_chat = None;
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            crate::theme::caps_title(ui, tr!("Популярно у друзей", "Popular with friends"), None);
            ui.add_space(4.0);
            // A shelf of capsules, as "Friends are playing" in Steam.
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(8.0, 8.0);
                for (appid, name, count, total) in popular(list).into_iter().take(15) {
                    ui.allocate_ui(egui::vec2(184.0, 118.0), |ui| {
                    egui::Frame::none().fill(crate::theme::CARD()).show(ui, |ui| {
                        ui.set_width(184.0);
                        ui.vertical(|ui| {
                            let cap = crate::theme::game_tile(ui, egui::vec2(184.0, 69.0), &format!("https://cdn.akamai.steamstatic.com/steam/apps/{appid}/capsule_184x69.jpg"), &name);
                            if cap.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(&name).clicked() {
                                open_store = Some(appid);
                            }
                            egui::Frame::none().inner_margin(egui::Margin::symmetric(6.0, 4.0)).show(ui, |ui| {
                                ui.add(egui::Label::new(egui::RichText::new(&name).size(12.5).color(egui::Color32::WHITE)).truncate());
                                ui.label(egui::RichText::new(trf!("друзей: {count} · {}", "friends: {count} · {}", hours(total))).size(11.0).color(crate::theme::LIGHT_BLUE));
                            });
                        });
                    });
                    });
                }
            });
            ui.add_space(10.0);
            crate::theme::caps_title(ui, tr!("По друзьям", "By friend"), None);
            for f in list {
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    if ui.link(egui::RichText::new(&f.name).strong()).on_hover_text(tr!("Написать", "Message")).clicked() {
                        open_chat = Some((f.steamid, f.name.clone()));
                    }
                });
                for g in &f.games {
                    ui.horizontal(|ui| {
                        ui.add_space(14.0);
                        if ui.link(&g.name).clicked() {
                            open_store = Some(g.appid);
                        }
                        ui.weak(trf!("{} за 2 недели, всего {}", "{} in 2 weeks, total {}", hours(g.two_weeks), hours(g.forever)));
                    });
                }
            }
            if list.is_empty() {
                ui.weak(tr!("Никто из друзей не играл последние две недели (или скрыл данные об играх).", "None of your friends played in the last two weeks (or they hide their game details)."));
            }
        });
        if let Some(a) = open_store {
            self.open_store(Some(a), false);
        }
        if let Some((id, name)) = open_chat {
            let ctx = ui.ctx().clone();
            self.open_chat(&ctx, id, name, net);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn popular_counts() {
        let f = |id: u64, games: &[(u32, u32)]| FriendRecent {
            steamid: id,
            name: String::new(),
            games: games.iter().map(|(a, m)| Recent { appid: *a, name: format!("g{a}"), two_weeks: *m, forever: *m }).collect(),
        };
        let p = popular(&[f(1, &[(10, 60), (20, 5)]), f(2, &[(10, 30)]), f(3, &[(30, 900)])]);
        assert_eq!(p[0], (10, "g10".into(), 2, 90));
        assert_eq!(p[1].0, 30);
    }

    #[test]
    #[ignore]
    fn activity_live() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let mut c = SteamClient::new();
            c.restore_session().await.unwrap();
            let friends = crate::net::livetests::live::friends(&c).await;
            let ids: Vec<(u64, String)> = friends.iter().map(|f| (f.steam_id, String::new())).collect();
            let n = ids.len();
            let v = load(&c, ids).await.unwrap();
            println!("friends {n}, played in 2 weeks {}, popular games {}", v.len(), popular(&v).len());
        });
    }
}
