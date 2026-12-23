//! "Friends" page (a profile section), as in Steam: tabs "My friends", "Friend requests",
//! "Sent" and an "Add friend" button.

use crate::net::{Cmd, NetState};
use crate::social::SocialCmd;
use crate::{theme, LauncherApp, View};
use eframe::egui;

#[derive(Default)]
pub struct FriendsPage {
    /// 0 - my friends, 1 - requests, 2 - sent, 3 - recent players, 4 - blocked, 5 - groups, 6 - group search, 7 - followed games.
    pub tab: u8,
    pub filter: String,
    /// Whose profiles were already requested (names and avatars of those in requests).
    pub asked: std::collections::HashSet<u64>,
    /// "Recent players" already requested.
    pub coplay_asked: bool,
    /// "Find a group": the text.
    group_text: String,
}

/// Person in the list: id, name, avatar, status line and its color.
struct Person {
    id: u64,
    name: String,
    avatar: Option<String>,
    status: String,
    color: egui::Color32,
    /// 0 - in game, 1 - online, 2 - offline.
    group: u8,
}

impl LauncherApp {
    pub(crate) fn open_friends_page(&mut self, tab: u8) {
        self.close_extras(View::Friends);
        self.view = View::Friends;
        self.friends_page.tab = tab;
    }

    pub(crate) fn friends_page_contents(&mut self, ui: &mut egui::Ui, net: &NetState) {
        // List snapshot: friends (3), incoming (2), outgoing (4), blocked (1, 5, 6).
        let mut lists: [Vec<Person>; 4] = [Vec::new(), Vec::new(), Vec::new(), Vec::new()];
        let mut ask = Vec::new();
        {
            let roster = net.roster.read().unwrap();
            for f in roster.values() {
                // Only people: Steam groups (account type 7) also come in the list.
                if (f.steam_id >> 52) & 0xF != 1 {
                    continue;
                }
                let slot = match f.relationship {
                    3 => 0,
                    2 => 1,
                    4 => 2,
                    1 | 5 | 6 => 3,
                    _ => continue,
                };
                let prof = net.profiles.get(&f.steam_id).and_then(|p| p.as_ref().ok());
                let name = f
                    .persona_name
                    .clone()
                    .or_else(|| prof.and_then(|p| p.persona_name.clone()))
                    .unwrap_or_else(|| {
                        ask.push(f.steam_id);
                        "...".into()
                    });
                // Own nickname for the friend first, as in the friends list.
                let name = match f.nickname.as_deref().filter(|n| !n.is_empty()) {
                    Some(n) => format!("{n} ({name})"),
                    None => name,
                };
                let avatar = f
                    .avatar_hash
                    .as_ref()
                    .map(|h| format!("https://avatars.fastly.steamstatic.com/{h}_medium.jpg"))
                    .or_else(|| prof.and_then(|p| p.avatar_url.clone()));
                let state = f.persona_state.unwrap_or(0);
                let game = net.friend_game(f);
                let (status, color) = match (state, &game) {
                    (_, Some(g)) => (trf!("В игре: {g}", "In game: {g}"), crate::theme::IN_GAME),
                    (0, _) => (tr!("не в сети", "offline").into(), crate::theme::OFFLINE),
                    (2, _) => (tr!("не беспокоить", "busy").into(), crate::theme::ONLINE.gamma_multiply(0.7)),
                    (3 | 4, _) => (tr!("отошел", "away").into(), crate::theme::ONLINE.gamma_multiply(0.7)),
                    _ => (tr!("в сети", "online").into(), crate::theme::ONLINE),
                };
                let status = if slot == 0 { status } else { String::new() };
                let group = if game.is_some() { 0 } else if state == 0 { 2 } else { 1 };
                lists[slot].push(Person { id: f.steam_id, name, avatar, status, color, group });
            }
        }
        for id in ask {
            if !net.profiles.contains_key(&id) && self.friends_page.asked.insert(id) {
                let _ = self.tx.send(Cmd::Social(SocialCmd::Profile(id)));
            }
        }
        // Friends: in game, online, offline; within each - by name.
        lists[0].sort_by(|a, b| {
            a.group.cmp(&b.group).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });

        // The head as on Steam: own avatar, name, "Add a friend" on the right.
        theme::page_head(ui, None, tr!("Друзья", "Friends"), |ui| {
            if theme::accent_button(ui, tr!("Добавить друга", "Add a friend")).clicked() {
                self.social_ui.add_open = true;
            }
        });
        let mut chat = None;
        let mut profile = None;
        let tx = self.tx.clone();
        let side = if ui.available_width() > 760.0 { 200.0 } else { 160.0 };
        let page = ui.available_rect_before_wrap();
        let menu = page.with_max_x(page.left() + side);
        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(menu), |ui| {
            ui.set_width(side);
            ui.spacing_mut().item_spacing.y = 0.0;
            let fp = &mut self.friends_page;
            let mut item = |ui: &mut egui::Ui, n: u8, label: &str, count: usize| {
                let text = if count > 0 { format!("{label} ({count})") } else { label.to_string() };
                if theme::side_item(ui, fp.tab == n, &text, None).clicked() {
                    fp.tab = n;
                    fp.filter.clear();
                }
            };
            theme::caps_title(ui, tr!("Друзья", "Friends"), None);
            ui.add_space(4.0);
            item(ui, 0, tr!("Мои друзья", "Your friends"), lists[0].len());
            item(ui, 1, tr!("Заявки в друзья", "Pending invites"), lists[1].len());
            item(ui, 2, tr!("Отправленные", "Sent invites"), lists[2].len());
            item(ui, 3, tr!("Недавние игроки", "Recently played with"), 0);
            item(ui, 4, tr!("Заблокированные", "Blocked"), lists[3].len());
            ui.add_space(12.0);
            theme::caps_title(ui, tr!("Подписки", "Following"), None);
            ui.add_space(4.0);
            item(ui, 7, tr!("Игры", "Followed games"), 0);
            ui.add_space(12.0);
            theme::caps_title(ui, tr!("Группы", "Groups"), None);
            ui.add_space(4.0);
            item(ui, 5, tr!("Мои группы", "Your groups"), 0);
            item(ui, 6, tr!("Найти группу", "Find a group"), 0);
            if theme::side_item(ui, false, tr!("Групповые чаты", "Group chats"), None).clicked() {
                self.open_groups();
            }
        });
        let body = egui::Rect::from_min_max(egui::pos2(menu.right() + 16.0, page.top()), page.max);
        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(body), |ui| {
            let tab = self.friends_page.tab;
            if tab == 3 {
                self.coplay_contents(ui, net);
                return;
            }
            if tab == 5 {
                self.own_groups(ui, net);
                return;
            }
            if tab == 7 {
                self.followed_games(ui, net);
                return;
            }
            if tab == 6 {
                self.group_search(ui, net);
                return;
            }
            let people = &lists[match tab {
                1 => 1,
                2 => 2,
                4 => 3,
                _ => 0,
            }];
            // The bar of the Steam page: the section, how many are online, the search.
            ui.horizontal(|ui| {
                let (title, online) = match tab {
                    1 => (tr!("Заявки в друзья", "Pending invites"), None),
                    2 => (tr!("Отправленные заявки", "Sent invites"), None),
                    4 => (tr!("Заблокированные", "Blocked"), None),
                    _ => (tr!("Мои друзья", "Your friends"), Some(people.iter().filter(|p| p.group < 2).count())),
                };
                theme::caps_title(ui, title, None);
                match online {
                    Some(on) => ui.label(egui::RichText::new(trf!("{on} из {} в сети", "{on} of {} online", people.len())).size(12.5).color(theme::WEAK)),
                    None => ui.label(egui::RichText::new(people.len().to_string()).size(12.5).color(theme::WEAK)),
                };
                if tab == 0 {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let w = ui.available_width().min(240.0);
                        theme::search_field(ui, &mut self.friends_page.filter, tr!("Поиск друзей", "Search friends"), w);
                    });
                }
            });
            ui.add_space(8.0);
            if let Some(m) = &net.friend_msg {
                ui.label(egui::RichText::new(m).color(theme::WEAK));
            }
            let filter = self.friends_page.filter.trim().to_lowercase();
            let shown: Vec<&Person> = people.iter().filter(|p| tab != 0 || filter.is_empty() || p.name.to_lowercase().contains(&filter) || p.status.to_lowercase().contains(&filter)).collect();
            if shown.is_empty() {
                let (title, text) = match tab {
                    0 if people.is_empty() => (tr!("Друзей пока нет", "No friends yet"), tr!("Кнопка «Добавить друга» находит человека по ссылке, коду друга или имени.", "The button finds a person by a link, friend code or name.")),
                    0 => (tr!("Никого не найдено", "Nobody found"), ""),
                    1 => (tr!("Новых заявок нет", "No new requests"), ""),
                    2 => (tr!("Отправленных заявок нет", "No sent requests"), ""),
                    _ => (tr!("Вы никого не блокировали", "You have not blocked anyone"), ""),
                };
                theme::empty(ui, theme::icon_friends, title, text);
                return;
            }
            let titles = [tr!("В игре", "In game"), tr!("В сети", "Online"), tr!("Не в сети", "Offline")];
            egui::ScrollArea::vertical().id_salt(("friends", tab)).auto_shrink([false, false]).show(ui, |ui| {
                for g in 0..if tab == 0 { 3u8 } else { 1 } {
                    let list: Vec<&&Person> = shown.iter().filter(|p| tab != 0 || p.group == g).collect();
                    if list.is_empty() {
                        continue;
                    }
                    if tab == 0 {
                        theme::caps_title(ui, titles[g as usize], Some(list.len()));
                        ui.add_space(4.0);
                    }
                    let gap = 8.0;
                    let cols = ((ui.available_width() + gap) / (220.0 + gap)).floor().max(1.0) as usize;
                    let w = (ui.available_width() + gap) / cols as f32 - gap;
                    ui.spacing_mut().item_spacing = egui::vec2(gap, gap);
                    for line in list.chunks(cols) {
                        ui.horizontal(|ui| {
                            for p in line {
                                match card(ui, p, w, tab) {
                                    Some(Do::Profile) => profile = Some(p.id),
                                    Some(Do::Chat) => chat = Some((p.id, p.name.clone())),
                                    Some(Do::Accept) => {
                                        let _ = tx.send(Cmd::Social(SocialCmd::AddFriend(p.id)));
                                    }
                                    Some(Do::Remove) => {
                                        let _ = tx.send(Cmd::Social(SocialCmd::RemoveFriend(p.id)));
                                    }
                                    Some(Do::Unblock) => {
                                        let _ = tx.send(Cmd::Social(SocialCmd::Block(p.id, false)));
                                    }
                                    None => {}
                                }
                            }
                        });
                    }
                    ui.add_space(10.0);
                }
            });
        });
        let ctx = ui.ctx().clone();
        if let Some((id, name)) = chat {
            self.open_chat(&ctx, id, name, net);
        }
        if let Some(id) = profile {
            self.open_profile(id, net);
        }
    }

    /// "Your groups": the same list as in the profile.
    fn followed_games(&mut self, ui: &mut egui::Ui, net: &NetState) {
        use crate::store::StoreCmd;
        theme::caps_title(ui, tr!("Игры, на которые вы подписаны", "Followed games"), None);
        ui.add_space(6.0);
        let st = net.store.lock().unwrap();
        let Some(list) = &st.followed_apps else {
            if st.first_ask("userdata") {
                let _ = self.tx.send(Cmd::Store(StoreCmd::IgnoredList));
            }
            drop(st);
            crate::spin::spinner(ui);
            return;
        };
        if list.is_empty() {
            theme::empty(ui, theme::icon_news, tr!("Подписок пока нет", "Nothing here yet"), tr!("Кнопка «Подписаться» есть на странице игры в магазине и в ее центре сообщества.", "\"Follow\" is on the store page of a game and in its community hub."));
            return;
        }
        let mut ids: Vec<u32> = list.iter().copied().collect();
        ids.sort_unstable();
        let unknown: Vec<u32> = ids.iter().copied().filter(|i| !st.apps.contains_key(i)).collect();
        if !unknown.is_empty() && st.first_ask(format!("followed {}", unknown.len())) {
            let _ = self.tx.send(Cmd::Store(StoreCmd::Details(unknown)));
        }
        egui::ScrollArea::vertical().id_salt("followed_games").auto_shrink([false, false]).show(ui, |ui| {
            for id in ids {
                let name = st.apps.get(&id).map(|a| a.name.clone()).unwrap_or_default();
                let (r, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 52.0), egui::Sense::click());
                if !ui.is_rect_visible(r) {
                    continue;
                }
                ui.painter().rect_filled(r, 2.0, if resp.hovered() { theme::BUTTON() } else { theme::CARD() });
                let pic = egui::Rect::from_min_size(r.min + egui::vec2(5.0, 5.0), egui::vec2(112.0, 42.0));
                theme::game_pic(ui, pic, &format!("https://cdn.akamai.steamstatic.com/steam/apps/{id}/capsule_184x69.jpg"), &name);
                ui.painter().text(egui::pos2(pic.right() + 12.0, r.center().y), egui::Align2::LEFT_CENTER, crate::richtext::fix(ui, &name), theme::semibold(14.0), egui::Color32::WHITE);
                let b = egui::Rect::from_min_max(egui::pos2(r.right() - 130.0, r.top()), r.max - egui::vec2(10.0, 0.0));
                let mut right = ui.new_child(egui::UiBuilder::new().max_rect(b).layout(egui::Layout::right_to_left(egui::Align::Center)));
                if theme::text_link(&mut right, tr!("Отписаться", "Unfollow")).clicked() {
                    let _ = self.tx.send(Cmd::Store(StoreCmd::Follow(id, false)));
                } else if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    crate::storewin::ask(crate::storewin::UiReq::Hub(id, name));
                }
            }
        });
    }

    fn group_search(&mut self, ui: &mut egui::Ui, net: &NetState) {
        theme::caps_title(ui, tr!("Найти группу", "Find a group"), None);
        ui.add_space(6.0);
        let e = theme::search_field(ui, &mut self.friends_page.group_text, tr!("Название группы", "Group name"), 320.0);
        let q = self.friends_page.group_text.trim().to_string();
        if e.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) && !q.is_empty() {
            let _ = self.tx.send(Cmd::GroupSearch(q, 0));
        }
        ui.add_space(8.0);
        let Some((text, page, found)) = &net.groups_found else {
            theme::empty(ui, theme::icon_friends, tr!("Группы Steam", "Steam groups"), tr!("Введите название и нажмите Enter.", "Type a name and press Enter."));
            return;
        };
        match found {
            None => {
                crate::spin::spinner(ui);
            }
            Some(Err(e)) => theme::empty(ui, theme::icon_friends, tr!("Не удалось загрузить", "Could not load"), e),
            Some(Ok((list, _))) if list.is_empty() => theme::empty(ui, theme::icon_friends, tr!("Ничего не найдено", "Nothing found"), ""),
            Some(Ok((list, total))) => {
                egui::ScrollArea::vertical().id_salt(("group_search", text, page)).auto_shrink([false, false]).show(ui, |ui| {
                    ui.label(egui::RichText::new(trf!("Найдено: {}", "Found: {}", crate::store::group_digits(u64::from(*total)))).size(12.0).color(theme::WEAK));
                    crate::person::groups(ui, list);
                    if let Some(n) = theme::pager(ui, egui::Align::Center, *page, total.div_ceil(crate::person::GROUPS_PAGE)) {
                        let _ = self.tx.send(Cmd::GroupSearch(text.clone(), n));
                    }
                });
            }
        }
    }

    fn own_groups(&mut self, ui: &mut egui::Ui, net: &NetState) {
        let Some(me) = net.my_id else {
            crate::spin::spinner(ui);
            return;
        };
        let key = (me, crate::person::Tab::Groups, 1);
        theme::caps_title(ui, tr!("Мои группы", "Your groups"), None);
        ui.add_space(8.0);
        match net.person.get(&key) {
            None => {
                let mut s = self.net.lock().unwrap();
                if let std::collections::hash_map::Entry::Vacant(e) = s.person.entry(key) {
                    e.insert(None);
                    drop(s);
                    let _ = self.tx.send(Cmd::Person { id: me, tab: crate::person::Tab::Groups, page: 1 });
                }
                crate::spin::spinner(ui);
            }
            Some(None) => {
                crate::spin::spinner(ui);
            }
            Some(Some(Err(e))) => theme::empty(ui, theme::icon_friends, tr!("Не удалось загрузить", "Could not load"), e),
            Some(Some(Ok(l))) => {
                if let crate::person::Data::Groups(g) = &l.data {
                    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| crate::person::groups(ui, g));
                }
            }
        }
    }
}

enum Do {
    Profile,
    Chat,
    Accept,
    Remove,
    Unblock,
}

/// A person's card: avatar with a colored edge, name, status; the buttons of the section.
fn card(ui: &mut egui::Ui, p: &Person, w: f32, tab: u8) -> Option<Do> {
    let mut act = None;
    let h = if tab == 0 { 50.0 } else { 74.0 };
    let (r, resp) = ui.allocate_exact_size(egui::vec2(w, h), egui::Sense::click());
    if !ui.is_rect_visible(r) {
        return None;
    }
    let over = ui.rect_contains_pointer(r);
    ui.painter().rect_filled(r, 2.0, if over { theme::BUTTON() } else { theme::CARD() });
    let a = egui::Rect::from_min_size(r.min + egui::vec2(5.0, 5.0), egui::vec2(40.0, 40.0));
    crate::looks::face(ui, a, p.id, p.avatar.as_deref().unwrap_or(""));
    let color = if tab == 0 { p.color } else { egui::Color32::WHITE };
    if tab == 0 {
        ui.painter().rect_filled(egui::Rect::from_min_size(a.right_top(), egui::vec2(2.0, 40.0)), 0.0, p.color);
    }
    crate::looks::frame(ui, a, p.id);
    let left = a.right() + 11.0;
    let room = r.right() - left - if tab == 0 && over { 38.0 } else { 8.0 };
    let line = |y: f32, t: &str, size: f32, c: egui::Color32| {
        let mut j = egui::text::LayoutJob::simple_singleline(crate::richtext::fix(ui, t), egui::FontId::proportional(size), c);
        j.wrap = egui::text::TextWrapping::truncate_at_width(room.max(20.0));
        ui.painter().galley(egui::pos2(left, y), ui.painter().layout_job(j), c);
    };
    line(r.top() + 7.0, &p.name, 13.5, color);
    if tab == 0 {
        line(r.top() + 27.0, &p.status, 11.5, p.color.gamma_multiply(0.85));
    }
    if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
        act = Some(Do::Profile);
    }
    let buttons = if tab == 0 { egui::Rect::from_center_size(egui::pos2(r.right() - 20.0, r.center().y), egui::vec2(28.0, 28.0)) } else { egui::Rect::from_min_max(egui::pos2(left, r.bottom() - 34.0), r.max - egui::vec2(6.0, 6.0)) };
    if tab != 0 || over {
        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(buttons).layout(egui::Layout::left_to_right(egui::Align::Center)), |ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            match tab {
                0 => {
                    if theme::icon_button(ui, theme::icon_chat, false).on_hover_text(tr!("Написать", "Message")).clicked() {
                        act = Some(Do::Chat);
                    }
                }
                1 => {
                    if theme::accent_button(ui, tr!("Принять", "Accept")).clicked() {
                        act = Some(Do::Accept);
                    }
                    if ui.button(tr!("Отклонить", "Decline")).clicked() {
                        act = Some(Do::Remove);
                    }
                }
                4 => {
                    if crate::exp::button(ui, tr!("Разблокировать", "Unblock")).clicked() {
                        act = Some(Do::Unblock);
                    }
                }
                _ => {
                    if ui.button(tr!("Отменить заявку", "Cancel invite")).clicked() {
                        act = Some(Do::Remove);
                    }
                }
            }
        });
    }
    act
}
