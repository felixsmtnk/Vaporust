//! "Friends activity": what friends played in the last two weeks. For each friend -
//! Web API IPlayerService/GetRecentlyPlayedGames (for those whose game details are visible to you).
//! At the top - games popular among friends.

use crate::util::Shared as _;
use crate::net::{Cmd, NetState};
use crate::feed::{Entry, Part, What};
use crate::storewin::{ask, UiReq};
use crate::theme::{self, QuietImage};
use crate::{webapi, LauncherApp};
use steam::steam_client::SteamClient;
use eframe::egui::{self, Color32};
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
    /// "Search for friends" at the right.
    find: String,
    /// By the number in the feed: news shown whole, events rated, open comments.
    opened: std::collections::HashSet<usize>,
    rated: std::collections::HashSet<usize>,
    talk: HashMap<usize, crate::comments::CommentsUi>,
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
            .reading()
            .values()
            .filter(|f| f.relationship == 3 && (f.steam_id >> 52) & 0xF == 1)
            .map(|f| (f.steam_id, f.persona_name.clone().unwrap_or_else(crate::social::unknown_name)))
            .collect();
        let _ = self.tx.send(Cmd::Activity(friends));
    }

    /// "Post a status to your friends...": the text and the game it is about.
    fn status_box(&mut self, ui: &mut egui::Ui, net: &NetState) {
        let u = &mut self.activity_ui;
        egui::Frame::none().fill(egui::Color32::from_black_alpha(80)).inner_margin(egui::Margin::same(12.0)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_top(|ui| {
                let (r, _) = ui.allocate_exact_size(egui::vec2(34.0, 34.0), egui::Sense::hover());
                let me = net.my_id.unwrap_or(0);
                crate::looks::person(ui, r, me, &crate::pagekit::who(net, me, "").1);
                ui.vertical(|ui| {
                    let rows = if u.status.is_empty() { 1 } else { 3 };
                    ui.add(egui::TextEdit::multiline(&mut u.status).hint_text(tr!("Напишите статус для друзей...", "Post a status to your friends...")).margin(egui::Margin::symmetric(8.0, 8.0)).desired_rows(rows).desired_width(f32::INFINITY));
                    ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), 28.0), egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let ready = !u.status.trim().is_empty();
                        let post = ui.add_enabled(ready, egui::Button::new(tr!("Опубликовать", "Post status")));
                        if crate::exp::clicked(&post, tr!("Опубликовать статус", "Post a status")) {
                            let text = std::mem::take(&mut u.status).trim().to_string();
                            u.sent = Some(text.clone());
                            let _ = self.tx.send(Cmd::PostStatus(text, u.status_app));
                        }
                        let mut games: Vec<(u32, String)> = net.owned.iter().map(|g| (g.app_id, g.name.clone())).collect();
                        let none = tr!("Об игре...", "Tag with game");
                        let name = games.iter().find(|g| g.0 == u.status_app).map_or(none.to_string(), |g| g.1.clone());
                        egui::ComboBox::from_id_salt("status_game").width(170.0).truncate().selected_text(name).show_ui(ui, |ui| {
                            games.sort_by_key(|g| g.1.to_lowercase());
                            ui.selectable_value(&mut u.status_app, 0, none);
                            for (id, n) in games {
                                ui.selectable_value(&mut u.status_app, id, n);
                            }
                        });
                    });
                });
            });
            if let Some(Err(e)) = &net.status_posted {
                // The text comes back: it is not lost with the refusal.
                if let Some(t) = u.sent.take().filter(|_| u.status.is_empty()) {
                    u.status = t;
                }
                ui.label(egui::RichText::new(e).size(12.0).color(theme::WARN));
            }
        });
    }

    /// The feed: cards of purchases, shared things and news, short lines in one plate per day.
    fn feed_contents(&mut self, ui: &mut egui::Ui, net: &NetState) {
        self.status_box(ui, net);
        let page = match &net.feed {
            None => {
                crate::spin::spinner(ui);
                return;
            }
            Some(Err(e)) => {
                theme::empty(ui, theme::icon_friends, tr!("Не удалось загрузить", "Could not load"), e);
                return;
            }
            Some(Ok(p)) => p,
        };
        let mut day = "";
        let mut i = 0;
        while i < page.entries.len() {
            let e = &page.entries[i];
            if e.day != day {
                day = &e.day;
                ui.add_space(6.0);
                let g = ui.painter().layout_no_wrap(day.to_string(), egui::FontId::proportional(12.5), theme::LINK);
                let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 20.0), egui::Sense::hover());
                ui.painter().hline(r.left() + g.size().x + 8.0..=r.right(), r.center().y, egui::Stroke::new(1.0_f32, theme::LINK.gamma_multiply(0.4)));
                ui.painter().galley(egui::pos2(r.left(), r.center().y - g.size().y / 2.0), g, theme::LINK);
            }
            if e.what == What::Line {
                // Neighbouring short lines share a plate.
                let n = page.entries[i..].iter().take_while(|x| x.what == What::Line && x.day == e.day).count();
                plate(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 8.0;
                    for l in &page.entries[i..i + n] {
                        rollup(ui, l);
                    }
                });
                i += n;
            } else {
                ui.push_id(i, |ui| plate(ui, |ui| self.event(ui, i, e, net)));
                i += 1;
            }
        }
        if page.entries.is_empty() {
            theme::empty(ui, theme::icon_friends, tr!("Событий нет", "No events"), "");
        }
        if let Some(n) = page.next {
            ui.add_space(6.0);
            ui.vertical_centered(|ui| {
                if net.feed_busy {
                    crate::spin::spinner(ui);
                } else if ui.button(tr!("Показать раньше", "Show earlier")).clicked() {
                    let _ = self.tx.send(Cmd::Feed { start: n });
                }
            });
        }
        ui.add_space(20.0);
    }

    /// One large event.
    fn event(&mut self, ui: &mut egui::Ui, n: usize, e: &Entry, net: &NetState) {
        ui.spacing_mut().item_spacing.y = 8.0;
        if let What::News { app, game, logo, title, url, body } = &e.what {
            ui.horizontal(|ui| {
                let l = theme::game_tile(ui, egui::vec2(110.0, 41.0), logo, game);
                if l.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() && *app != 0 {
                    ask(UiReq::Hub(*app, game.clone()));
                }
                ui.vertical(|ui| {
                    ui.label(egui::RichText::new(game).font(theme::semibold(14.0)).color(Color32::WHITE));
                    ui.label(egui::RichText::new(tr!("Новость", "Announcement")).size(12.0).color(theme::WEAK));
                });
            });
            let t = ui.add(egui::Label::new(egui::RichText::new(crate::richtext::fix(ui, title)).size(18.0).color(theme::LINK)).wrap().sense(egui::Sense::click()));
            if t.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                ask(UiReq::Link(url.clone()));
            }
            // The beginning of the text; "Read more" shows the rest in place.
            let open = self.activity_ui.opened.contains(&n);
            let most = if open { f32::INFINITY } else { 330.0 };
            let top = ui.cursor().top();
            let shown = ui.scope(|ui| {
                ui.set_max_height(most);
                let area = egui::Rect::from_min_size(ui.cursor().min, egui::vec2(ui.available_width(), most.min(1.0e6)));
                ui.set_clip_rect(ui.clip_rect().intersect(area));
                let start = ui.cursor().top();
                let mut child = ui.new_child(egui::UiBuilder::new().max_rect(area));
                crate::richtext::show(&mut child, body);
                let h = child.min_rect().bottom() - start;
                ui.allocate_space(egui::vec2(area.width(), h.min(most)));
                h
            });
            if shown.inner > most {
                let r = egui::Rect::from_min_size(egui::pos2(ui.min_rect().left(), ui.cursor().top() - 40.0), egui::vec2(ui.available_width(), 40.0));
                let _ = top;
                theme::vgradient_rect(ui.painter(), r, Color32::TRANSPARENT, Color32::from_rgb(24, 32, 43));
                let (b, more) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 24.0), egui::Sense::click());
                ui.painter().rect_filled(b, 0.0, Color32::from_black_alpha(if more.hovered() { 120 } else { 70 }));
                ui.painter().text(b.center(), egui::Align2::CENTER_CENTER, tr!("ЧИТАТЬ ДАЛЬШЕ", "READ MORE"), theme::semibold(11.5), theme::LINK);
                if more.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    self.activity_ui.opened.insert(n);
                }
            }
            return;
        }
        ui.horizontal_top(|ui| {
            person_pic(ui, e, 38.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.add_space(2.0);
                line(ui, &e.line, 13.5);
            });
        });
        match &e.what {
            What::Games(games, t) => {
                let one = games.len() == 1;
                let tile = |ui: &mut egui::Ui, g: &(u32, String)| {
                    let r = theme::game_tile(ui, egui::vec2(184.0, 69.0), &g.1, "");
                    if r.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tr!("Страница игры в магазине", "Game page in the store")).clicked() && g.0 != 0 {
                        ask(UiReq::Store(g.0));
                    }
                };
                if one {
                    ui.horizontal_top(|ui| {
                        tile(ui, &games[0]);
                        ui.add(egui::Label::new(egui::RichText::new(crate::richtext::fix(ui, t)).size(12.5).color(theme::TEXT2)).wrap());
                    });
                } else {
                    ui.horizontal_wrapped(|ui| games.iter().for_each(|g| tile(ui, g)));
                    ui.add(egui::Label::new(egui::RichText::new(crate::richtext::fix(ui, t)).size(12.5).color(theme::TEXT2)).wrap());
                }
            }
            What::Item { url, image, title, kind, author } => {
                let (r, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 72.0), egui::Sense::click());
                ui.painter().rect_filled(r, 2.0, if resp.hovered() { theme::BUTTON() } else { Color32::from_black_alpha(70) });
                let p = egui::Rect::from_min_size(r.min + egui::vec2(6.0, 6.0), egui::vec2(60.0, 60.0));
                crate::newsfeed::cover_image(ui, p, image);
                let w = r.width() - 90.0;
                let mut y = r.top() + 9.0;
                for (t, f, c) in [(title.as_str(), theme::semibold(14.0), Color32::WHITE), (kind.as_str(), egui::FontId::proportional(12.0), theme::TEXT2), (author.as_str(), egui::FontId::proportional(12.0), theme::WEAK)] {
                    let g = theme::fit_line(ui, t, f, c, w);
                    ui.painter().galley(egui::pos2(p.right() + 12.0, y), g, c);
                    y += 19.0;
                }
                if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    ask(UiReq::Link(url.clone()));
                }
            }
            What::Pictures(pics, t) => {
                if !t.is_empty() {
                    ui.add(egui::Label::new(egui::RichText::new(crate::richtext::fix(ui, t)).size(13.0).color(theme::TEXT)).wrap());
                }
                ui.horizontal_wrapped(|ui| {
                    for (k, img) in pics.iter().enumerate() {
                        let w = if pics.len() == 1 { ui.available_width() } else { (ui.available_width() / 2.0 - 5.0).max(150.0) };
                        let (r, resp) = ui.allocate_exact_size(egui::vec2(w, w * 0.5625), egui::Sense::click());
                        crate::newsfeed::cover_image(ui, r, &crate::richtext::ugc_small(img, 640));
                        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                            crate::viewer::open(ui.ctx(), pics.iter().map(|p| (p.split('?').next().unwrap_or("").to_string(), String::new())).collect(), k);
                        }
                    }
                });
            }
            _ => {}
        }
        let Some(key) = e.thread else {
            if !e.votes.is_empty() {
                ui.label(egui::RichText::new(&e.votes).size(12.0).color(theme::WEAK));
            }
            return;
        };
        ui.horizontal(|ui| {
            let rated = self.activity_ui.rated.contains(&n);
            let up = theme::bare_icon(ui, theme::icon_thumb, 15.0, !rated, rated).on_hover_text(tr!("Нравится", "Rate up"));
            if crate::exp::clicked(&up, tr!("Оценить событие", "Rate an event")) {
                self.activity_ui.rated.insert(n);
                let _ = self.tx.send(Cmd::EventVote(key));
            }
            if !e.votes.is_empty() {
                ui.label(egui::RichText::new(&e.votes).size(12.0).color(theme::WEAK));
            }
            let open = self.activity_ui.talk.contains_key(&n);
            if theme::text_link(ui, if open { tr!("Свернуть комментарии", "Hide comments") } else { tr!("Комментарии", "Comments") }).clicked() {
                if open {
                    self.activity_ui.talk.remove(&n);
                } else {
                    self.activity_ui.talk.insert(n, Default::default());
                }
            }
        });
        if let Some(t) = self.activity_ui.talk.get_mut(&n) {
            let mut send = Vec::new();
            crate::comments::show(ui, key, true, t, net, &mut send);
            for c in send {
                let _ = self.tx.send(c);
            }
        }
    }

    /// The column on the right: friends search, own pages, who is in a game.
    fn activity_side(&mut self, ui: &mut egui::Ui, net: &NetState) {
        let mut playing: Vec<(u64, String, String, String)> = Vec::new();
        let (mut all, mut online) = (0, 0);
        for f in net.roster.reading().values().filter(|f| f.relationship == 3 && (f.steam_id >> 52) & 0xF == 1) {
            all += 1;
            online += usize::from(f.persona_state.unwrap_or(0) != 0);
            if let Some(g) = net.friend_game(f) {
                playing.push((f.steam_id, f.persona_name.clone().unwrap_or_default(), f.avatar_hash.as_ref().map(|h| format!("https://avatars.fastly.steamstatic.com/{h}_medium.jpg")).unwrap_or_default(), g));
            }
        }
        playing.sort_by_key(|p| p.1.to_lowercase());
        let me = net.my_id.unwrap_or(0);
        plate(ui, |ui| {
            let e = theme::search_field(ui, &mut self.activity_ui.find, tr!("Поиск друзей", "Search for friends"), ui.available_width());
            if e.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                let q = std::mem::take(&mut self.activity_ui.find);
                self.open_friends_page(0);
                self.friends_page.filter = q;
            }
            if theme::side_item(ui, false, tr!("Список друзей", "View Friends List"), Some(theme::icon_friends)).on_hover_text(trf!("{online} из {all} в сети", "{online} of {all} online")).clicked() {
                self.open_friends_page(0);
            }
            if theme::side_item(ui, false, tr!("Добавить друга", "Add friends"), Some(theme::icon_plus)).clicked() {
                self.open_add_friend();
            }
        });
        plate(ui, |ui| {
            let (name, avatar) = crate::pagekit::who(net, me, "");
            let (r, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 36.0), egui::Sense::click());
            crate::looks::person(ui, egui::Rect::from_min_size(r.min, egui::vec2(36.0, 36.0)), me, &avatar);
            let c = if resp.hovered() { Color32::WHITE } else { theme::ONLINE };
            let g = theme::fit_line(ui, &name, theme::semibold(14.0), c, r.width() - 50.0);
            ui.painter().galley(egui::pos2(r.left() + 46.0, r.center().y - g.size().y / 2.0), g, c);
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() && me != 0 {
                self.open_profile(me, net);
            }
            ui.add_space(4.0);
            ui.spacing_mut().item_spacing.y = 0.0;
            use crate::person::Tab;
            if theme::side_item(ui, false, tr!("Редактировать профиль", "Edit my Profile"), None).clicked() {
                self.open_profile_edit();
            }
            if theme::side_item(ui, false, tr!("Друзья", "Friends"), None).clicked() {
                self.open_friends_page(0);
            }
            if theme::side_item(ui, false, tr!("Группы", "Groups"), None).clicked() {
                self.open_friends_page(crate::friendspage::GROUPS);
            }
            if theme::side_item(ui, false, tr!("Инвентарь", "Inventory"), None).clicked() {
                self.open_inventory(false);
            }
            if theme::side_item(ui, false, tr!("Обмены", "Trade Offers"), None).clicked() {
                self.open_inventory_tab(3);
            }
            for (t, label) in [(Tab::Screenshots, tr!("Скриншоты", "Screenshots")), (Tab::Videos, tr!("Видео", "Videos")), (Tab::Guides, tr!("Руководства", "Guides")), (Tab::Workshop, tr!("Моя Мастерская", "My Workshop"))] {
                if theme::side_item(ui, false, label, None).clicked() {
                    self.open_person(me, name.clone(), t);
                }
            }
        });
        if playing.is_empty() {
            return;
        }
        plate(ui, |ui| {
            theme::caps_title(ui, tr!("Друзья в игре", "Friends In-Game"), Some(playing.len()));
            ui.add_space(4.0);
            for (id, name, avatar, game) in playing.iter().take(8) {
                let (r, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 36.0), egui::Sense::click());
                if resp.hovered() {
                    ui.painter().rect_filled(r, 2.0, theme::BUTTON());
                }
                crate::looks::person(ui, egui::Rect::from_min_size(r.min + egui::vec2(2.0, 2.0), egui::vec2(32.0, 32.0)), *id, avatar);
                for (k, t, c) in [(0.0, name, theme::IN_GAME), (16.0, game, theme::IN_GAME.gamma_multiply(0.8))] {
                    let g = theme::fit_line(ui, t, egui::FontId::proportional(12.5), c, r.width() - 48.0);
                    ui.painter().galley(r.min + egui::vec2(42.0, 2.0 + k), g, c);
                }
                if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    ask(UiReq::Person(*id));
                }
            }
        });
    }

    /// "What they played": the same friends as a shelf of games and a list by person.
    fn played_contents(&mut self, ui: &mut egui::Ui, net: &NetState) {
        let list = match &net.activity {
            None => {
                crate::spin::spinner(ui);
                return;
            }
            Some(Err(e)) => {
                theme::empty(ui, theme::icon_friends, tr!("Не удалось загрузить", "Could not load"), e);
                return;
            }
            Some(Ok(v)) => v,
        };
        if list.is_empty() {
            theme::empty(ui, theme::icon_friends, tr!("Никто не играл", "Nobody played"), tr!("За последние две недели друзья не играли или скрыли данные об играх.", "In the last two weeks friends did not play or hide their game details."));
            return;
        }
        theme::caps_title(ui, tr!("Популярно у друзей", "Popular with friends"), None);
        let gap = 8.0;
        let cols = ((ui.available_width() + gap) / (184.0 + gap)).floor().max(1.0) as usize;
        let w = (ui.available_width() + gap) / cols as f32 - gap;
        for row in popular(list).into_iter().take(cols * 3).collect::<Vec<_>>().chunks(cols) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for (appid, name, count, total) in row {
                    let (r, resp) = ui.allocate_exact_size(egui::vec2(w, w * 0.375 + 44.0), egui::Sense::click());
                    ui.painter().rect_filled(r, 2.0, if resp.hovered() { theme::BUTTON() } else { Color32::from_black_alpha(80) });
                    let p = egui::Rect::from_min_size(r.min, egui::vec2(w, w * 0.375));
                    theme::game_pic(ui, p, &format!("https://shared.fastly.steamstatic.com/store_item_assets/steam/apps/{appid}/capsule_231x87.jpg"), name);
                    let g = theme::fit_line(ui, name, egui::FontId::proportional(13.0), Color32::WHITE, w - 16.0);
                    ui.painter().galley(p.left_bottom() + egui::vec2(8.0, 5.0), g, Color32::WHITE);
                    ui.painter().text(p.left_bottom() + egui::vec2(8.0, 24.0), egui::Align2::LEFT_TOP, trf!("друзей: {count} · {}", "friends: {count} · {}", hours(*total)), egui::FontId::proportional(11.5), theme::LINK);
                    if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        ask(UiReq::Store(*appid));
                    }
                }
            });
        }
        ui.add_space(8.0);
        theme::caps_title(ui, tr!("По друзьям", "By friend"), None);
        for f in list {
            plate(ui, |ui| {
                let (r, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 32.0), egui::Sense::click());
                let avatar = net.roster.reading().get(&f.steamid).and_then(|x| x.avatar_hash.clone()).map(|h| format!("https://avatars.fastly.steamstatic.com/{h}_medium.jpg")).unwrap_or_default();
                crate::looks::person(ui, egui::Rect::from_min_size(r.min, egui::vec2(32.0, 32.0)), f.steamid, &avatar);
                let c = if resp.hovered() { Color32::WHITE } else { theme::ONLINE };
                let g = theme::fit_line(ui, &f.name, theme::semibold(14.0), c, r.width() - 140.0);
                ui.painter().galley(egui::pos2(r.left() + 42.0, r.center().y - g.size().y / 2.0), g, c);
                let sum: u32 = f.games.iter().map(|g| g.two_weeks).sum();
                ui.painter().text(r.right_center(), egui::Align2::RIGHT_CENTER, trf!("{} за 2 недели", "{} in 2 weeks", hours(sum)), egui::FontId::proportional(12.5), theme::TEXT2);
                if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    ask(UiReq::Person(f.steamid));
                }
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
                    for g in f.games.iter().take(6) {
                        let t = theme::game_tile(ui, egui::vec2(120.0, 45.0), &format!("https://shared.fastly.steamstatic.com/store_item_assets/steam/apps/{}/capsule_184x69.jpg", g.appid), &g.name);
                        if t.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(trf!("{}\n{} за 2 недели, всего {}", "{}\n{} in 2 weeks, total {}", g.name, hours(g.two_weeks), hours(g.forever))).clicked() {
                            ask(UiReq::Store(g.appid));
                        }
                    }
                });
            });
        }
        ui.add_space(20.0);
    }

    pub(crate) fn activity_contents(&mut self, ui: &mut egui::Ui, net: &NetState) {
        let feed = self.activity_ui.tab == 0;
        if feed && !self.activity_ui.feed_asked && net.account.is_some() {
            self.activity_ui.feed_asked = true;
            let _ = self.tx.send(Cmd::Feed { start: 0 });
        }
        if !feed && !self.activity_ui.asked && net.account.is_some() && !net.roster.reading().is_empty() {
            self.activity_ui.asked = true;
            self.ask_activity(net);
        }
        egui::ScrollArea::vertical().id_salt(("activity", feed)).auto_shrink([false, false]).show(ui, |ui| {
            theme::centered(ui, 960.0, |ui| {
                let mut refresh = false;
                theme::page_head(ui, None, tr!("Активность друзей", "Friend Activity"), |ui| {
                    refresh = theme::text_link(ui, tr!("Обновить", "Refresh")).clicked();
                    if if feed { net.feed_busy } else { net.activity_busy } {
                        crate::spin::spinner(ui);
                    }
                });
                if refresh {
                    if feed {
                        self.activity_ui.opened.clear();
                        self.activity_ui.talk.clear();
                        let _ = self.tx.send(Cmd::Feed { start: 0 });
                    } else {
                        self.ask_activity(net);
                    }
                }
                ui.horizontal(|ui| {
                    theme::tab_value(ui, &mut self.activity_ui.tab, 0, tr!("Лента событий", "Activity feed"));
                    theme::tab_value(ui, &mut self.activity_ui.tab, 1, tr!("Во что играли", "What they played"));
                });
                ui.add_space(8.0);
                let w = ui.available_width();
                // A narrow window: the menus above have all the links of the column.
                let side = if w > 700.0 { 230.0 } else { 0.0 };
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 14.0;
                    ui.vertical(|ui| {
                        ui.set_width(if side > 0.0 { w - side - 14.0 } else { w });
                        ui.spacing_mut().item_spacing.y = 10.0;
                        if feed {
                            self.feed_contents(ui, net);
                        } else {
                            self.played_contents(ui, net);
                        }
                    });
                    if side > 0.0 {
                        ui.vertical(|ui| {
                            ui.set_width(side);
                            ui.spacing_mut().item_spacing.y = 8.0;
                            self.activity_side(ui, net);
                        });
                    }
                });
            });
        });
    }
}

fn plate<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    egui::Frame::none().fill(Color32::from_black_alpha(80)).inner_margin(egui::Margin::same(12.0)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        add(ui)
    })
    .inner
}

fn person_pic(ui: &mut egui::Ui, e: &Entry, size: f32) {
    let (a, who) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::click());
    crate::looks::person(ui, a, e.person, &e.avatar);
    if e.person != 0 && who.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
        ask(UiReq::Person(e.person));
    }
}

/// The words of an event; people and games are links.
fn line(ui: &mut egui::Ui, parts: &[Part], size: f32) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.spacing_mut().item_spacing.y = 2.0;
        let mut first = true;
        for p in parts {
            let (t, link) = match p {
                Part::Text(t) => (t, None),
                Part::Link(t, u, id) => (t, Some((u, *id))),
            };
            let t = crate::richtext::fix(ui, t);
            let gap = if first || t.starts_with(['.', ',', ':', ';', '!', '?', ')']) { "" } else { " " };
            first = false;
            match link {
                None => {
                    ui.label(egui::RichText::new(format!("{gap}{t}")).size(size).color(theme::TEXT2));
                }
                Some((url, id)) => {
                    if !gap.is_empty() {
                        ui.label(egui::RichText::new(gap).size(size));
                    }
                    let c = if id != 0 { theme::ONLINE } else { Color32::WHITE };
                    let l = ui.add(egui::Label::new(egui::RichText::new(t).font(theme::semibold(size)).color(c)).sense(egui::Sense::click()));
                    if l.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        ask(if id != 0 { UiReq::Person(id) } else { UiReq::Link(url.clone()) });
                    }
                }
            }
        }
    });
}

/// A short line: the avatar, the words, the icons of achievements.
fn rollup(ui: &mut egui::Ui, e: &Entry) {
    ui.horizontal_top(|ui| {
        person_pic(ui, e, 22.0);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 5.0;
            ui.add_space(2.0);
            line(ui, &e.line, 13.0);
            if !e.icons.is_empty() {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(5.0, 5.0);
                    for (url, title) in e.icons.iter().take(24) {
                        let (r, resp) = ui.allocate_exact_size(egui::vec2(32.0, 32.0), egui::Sense::hover());
                        egui::Image::new(url.as_str()).paint_quiet(ui, r);
                        resp.on_hover_text(title);
                    }
                });
            }
        });
    });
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
