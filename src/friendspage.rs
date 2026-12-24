//! "Friends" page (a profile section), as in Steam: tabs "My friends", "Friend requests",
//! "Sent" and an "Add friend" button.

use crate::util::{Locked as _, Shared as _};
use crate::net::{Cmd, NetState};
use crate::social::SocialCmd;
use crate::{theme, LauncherApp, View};
use eframe::egui::{self, Color32};

/// "My groups" in [`FriendsPage::tab`].
pub const GROUPS: u8 = 5;
/// "Add a friend".
pub const ADD: u8 = 8;

#[derive(Default)]
pub struct FriendsPage {
    /// 0 - my friends, 1 - requests, 2 - sent, 3 - recent players, 4 - blocked, 5 - groups, 6 - group search, 7 - followed games, 8 - add a friend.
    pub tab: u8,
    pub filter: String,
    /// Whose profiles were already requested (names and avatars of those in requests).
    pub asked: std::collections::HashSet<u64>,
    /// "Recent players" already requested.
    pub coplay_asked: bool,
    /// "Find a group": the text.
    group_text: String,
    /// "Manage friends list": the marked ones.
    manage: Option<std::collections::HashSet<u64>>,
    ask_remove: bool,
}

impl FriendsPage {
    /// The marks of "Manage friends list" (the tour of the pages).
    pub fn show_manage(&mut self) {
        self.manage = Some(Default::default());
    }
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
    pub(crate) fn friends_on_groups(&self) -> bool {
        matches!(self.friends_page.tab, GROUPS | 6)
    }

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
            let roster = net.roster.reading();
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
                    (_, Some(g)) => (g.clone(), crate::theme::IN_GAME),
                    (0, _) => (last_online(f.last_seen), crate::theme::OFFLINE),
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

        let me = net.my_id.unwrap_or(0);
        let (own, avatar) = crate::pagekit::who(net, me, "");
        if crate::pagekit::owner_head(ui, me, &own, &avatar, tr!("Друзья", "Friends"), |_| {}) && me != 0 {
            self.open_profile(me, net);
            return;
        }
        let mut chat = None;
        let mut profile = None;
        let mut picked = None;
        let tx = self.tx.clone();
        let side = if ui.available_width() > 760.0 { 200.0 } else { 186.0 };
        let page = ui.available_rect_before_wrap();
        let menu = page.with_max_x(page.left() + side);
        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(menu), |ui| {
            egui::ScrollArea::vertical().id_salt("friends_menu").show(ui, |ui| {
                ui.set_width(side);
                ui.spacing_mut().item_spacing.y = 0.0;
                let fp = &mut self.friends_page;
                let mut item = |ui: &mut egui::Ui, n: u8, icon: theme::Icon, label: &str, count: usize| {
                    let r = theme::side_item(ui, fp.tab == n, label, Some(icon));
                    if count > 0 {
                        // Requests that wait stand out, other numbers are quiet.
                        let g = ui.painter().layout_no_wrap(count.to_string(), theme::semibold(11.0), if n == 1 { Color32::BLACK } else { theme::TEXT2 });
                        let c = egui::pos2(r.rect.right() - 16.0, r.rect.center().y);
                        if n == 1 {
                            ui.painter().rect_filled(egui::Rect::from_center_size(c, g.size() + egui::vec2(9.0, 3.0)), 2.0, Color32::from_rgb(164, 208, 7));
                        }
                        ui.painter().galley(c - g.size() / 2.0, g, Color32::WHITE);
                    }
                    if r.clicked() {
                        fp.tab = n;
                        fp.filter.clear();
                        fp.manage = None;
                    }
                };
                theme::caps_title(ui, tr!("Друзья", "Friends"), None);
                ui.add_space(4.0);
                item(ui, 0, theme::icon_friends, tr!("Мои друзья", "Your Friends"), lists[0].len());
                item(ui, ADD, theme::icon_plus, tr!("Добавить друга", "Add a Friend"), 0);
                item(ui, 1, theme::icon_chat, tr!("Заявки в друзья", "Pending Invites"), lists[1].len());
                item(ui, 2, theme::icon_forward, tr!("Отправленные", "Sent Invites"), lists[2].len());
                item(ui, 4, theme::icon_shield, tr!("Заблокированные", "Blocked"), lists[3].len());
                item(ui, 3, theme::icon_clock, tr!("Недавние игроки", "Recently Played With"), 0);
                ui.add_space(12.0);
                theme::caps_title(ui, tr!("Подписки", "Following"), None);
                ui.add_space(4.0);
                item(ui, 7, theme::icon_heart, tr!("Игры", "Followed Games"), 0);
                ui.add_space(12.0);
                theme::caps_title(ui, tr!("Группы", "Groups"), None);
                ui.add_space(4.0);
                item(ui, 5, theme::icon_grid, tr!("Мои группы", "Your Groups"), 0);
                item(ui, 6, theme::icon_filter, tr!("Найти группу", "Find a Group"), 0);
                if theme::side_item(ui, false, tr!("Групповые чаты", "Group Chats"), Some(theme::icon_chat)).clicked() {
                    self.open_groups();
                }
            });
        });
        let body = egui::Rect::from_min_max(egui::pos2(menu.right() + 16.0, page.top()), page.max);
        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(body), |ui| {
            let tab = self.friends_page.tab;
            let people = &lists[match tab {
                1 => 1,
                2 => 2,
                4 => 3,
                _ => 0,
            }];
            // The bar of the Steam page: the section, how many there are, its buttons.
            let title = match tab {
                1 => tr!("Заявки в друзья", "Pending Invites"),
                2 => tr!("Отправленные заявки", "Sent Invites"),
                3 => tr!("Недавние игроки", "Recently Played With"),
                4 => tr!("Заблокированные", "Blocked"),
                5 => tr!("Мои группы", "Your Groups"),
                6 => tr!("Найти группу", "Find a Group"),
                7 => tr!("Игры, на которые вы подписаны", "Followed Games"),
                ADD => tr!("Добавить друга", "Add a Friend"),
                _ => tr!("Мои друзья", "Your Friends"),
            };
            let count = if matches!(tab, 0 | 1 | 2 | 4) { people.len().to_string() } else { String::new() };
            bar(ui, title, &count, |ui| match tab {
                0 => {
                    if green_button(ui, tr!("Добавить друга", "Add a Friend")).clicked() {
                        self.open_add_friend();
                    }
                    if ui.button(tr!("Управление списком", "Manage Friends List")).clicked() {
                        self.friends_page.manage = if self.friends_page.manage.is_some() { None } else { Some(Default::default()) };
                    }
                }
                5
                    if ui.button(tr!("Найти группу", "Find a Group")).clicked() => {
                        self.friends_page.tab = 6;
                    }
                _ => {}
            });
            match tab {
                3 => return self.coplay_contents(ui, net),
                5 => return self.own_groups(ui, net),
                6 => return self.group_search(ui, net),
                7 => return self.followed_games(ui, net),
                ADD => return self.add_friend_contents(ui, net),
                _ => {}
            }
            if let Some(m) = &net.friend_msg {
                ui.label(egui::RichText::new(m).color(theme::LINK));
            }
            if tab == 0 {
                ui.horizontal(|ui| {
                    // Beside it stand "None" and the button of removal while the list is managed.
                    let beside = if self.friends_page.manage.is_some() { 260.0 } else { 0.0 };
                    let w = (ui.available_width() - beside).min(320.0);
                    theme::search_field(ui, &mut self.friends_page.filter, tr!("Поиск друзей по имени или игре", "Search friends by name or game"), w);
                    if let Some(m) = &mut self.friends_page.manage {
                        ui.add_space(8.0);
                        if theme::text_link(ui, tr!("Никого", "None")).clicked() {
                            m.clear();
                        }
                        let n = m.len();
                        if ui.add_enabled(n > 0, egui::Button::new(trf!("Удалить из друзей ({n})", "Remove Friend ({n})"))).clicked() {
                            self.friends_page.ask_remove = true;
                        }
                    }
                });
                ui.add_space(8.0);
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
            let titles = [tr!("В игре", "Playing"), tr!("В сети", "Online"), tr!("Не в сети", "Offline")];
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
                                let marked = self.friends_page.manage.as_ref().map(|m| m.contains(&p.id));
                                match card(ui, p, w, tab, marked) {
                                    Some(Do::Profile) if marked.is_some() => picked = Some(p.id),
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
        if let (Some(id), Some(m)) = (picked, &mut self.friends_page.manage) {
            if !m.remove(&id) {
                m.insert(id);
            }
        }
        if self.friends_page.ask_remove {
            self.ask_remove_several(&ctx, net);
        }
        if let Some((id, name)) = chat {
            self.open_chat(&ctx, id, name, net);
        }
        if let Some(id) = profile {
            self.open_profile(id, net);
        }
    }

    /// "Remove these friends?" with their names.
    fn ask_remove_several(&mut self, ctx: &egui::Context, net: &NetState) {
        let ids: Vec<u64> = self.friends_page.manage.iter().flatten().copied().collect();
        let names: Vec<String> = ids.iter().map(|id| crate::pagekit::who(net, *id, "").0).collect();
        let mut close = theme::esc(ctx) || ids.is_empty();
        theme::win(tr!("Удалить из друзей?", "Remove friends?"), 440.0).show(ctx, |ui| {
            ui.label(names.join(", "));
            theme::dialog_buttons(ui, |ui| {
                if theme::accent_button(ui, tr!("Да, удалить", "Yes, remove")).clicked() {
                    for id in &ids {
                        let _ = self.tx.send(Cmd::Social(SocialCmd::RemoveFriend(*id)));
                    }
                    self.friends_page.manage = None;
                    close = true;
                }
                if ui.button(tr!("Отмена", "Cancel")).clicked() {
                    close = true;
                }
            });
        });
        if close {
            self.friends_page.ask_remove = false;
        }
    }

    /// Games whose news come from Steam.
    fn followed_games(&mut self, ui: &mut egui::Ui, net: &NetState) {
        use crate::store::StoreCmd;
        let st = net.store.locked();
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
                ui.painter().rect_filled(r, 2.0, if resp.hovered() { theme::BUTTON() } else { Color32::from_black_alpha(80) });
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
        let key = (me, crate::person::Tab::Groups, 1, Default::default());
        match net.person.get(&key) {
            None => {
                let mut s = self.net.locked();
                if let std::collections::hash_map::Entry::Vacant(e) = s.person.entry(key) {
                    e.insert(None);
                    drop(s);
                    let _ = self.tx.send(Cmd::Person { id: me, tab: crate::person::Tab::Groups, page: 1, opt: Default::default() });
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
fn card(ui: &mut egui::Ui, p: &Person, w: f32, tab: u8, marked: Option<bool>) -> Option<Do> {
    let mut act = None;
    let h = if tab == 0 { 50.0 } else { 74.0 };
    let (r, resp) = ui.allocate_exact_size(egui::vec2(w, h), egui::Sense::click());
    if !ui.is_rect_visible(r) {
        return None;
    }
    let over = ui.rect_contains_pointer(r);
    ui.painter().rect_filled(r, 2.0, if marked == Some(true) { theme::ACCENT().gamma_multiply(0.45) } else if over { Color32::from_rgba_unmultiplied(120, 180, 220, 60) } else { Color32::from_black_alpha(75) });
    let a = egui::Rect::from_min_size(r.min + egui::vec2(5.0, 5.0), egui::vec2(40.0, 40.0));
    crate::looks::face(ui, a, p.id, p.avatar.as_deref().unwrap_or(""));
    let color = if tab == 0 { p.color } else { egui::Color32::WHITE };
    if tab == 0 {
        ui.painter().rect_filled(egui::Rect::from_min_size(a.right_top(), egui::vec2(2.0, 40.0)), 0.0, p.color);
    }
    crate::looks::frame(ui, a, p.id);
    let left = a.right() + 11.0;
    let room = r.right() - left - if tab == 0 && (over || marked.is_some()) { 38.0 } else { 8.0 };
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
    if let Some(on) = marked {
        let c = buttons.shrink(5.0);
        ui.painter().rect(c, 2.0, Color32::from_black_alpha(90), egui::Stroke::new(1.0_f32, theme::WEAK));
        if on {
            theme::icon_check(ui.painter(), c.shrink(3.0), Color32::WHITE);
        }
    } else if tab != 0 || over {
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

/// "Last online 5 h ago".
fn last_online(time: u32) -> String {
    if time == 0 {
        return tr!("Не в сети", "Offline").into();
    }
    trf!("В сети: {}", "Last online {}", crate::comments::date(time as u64))
}

/// The blue bar above a list: the title in capitals, how many, the buttons at the right.
fn bar(ui: &mut egui::Ui, title: &str, count: &str, right: impl FnOnce(&mut egui::Ui)) {
    let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 40.0), egui::Sense::hover());
    theme::gradient_rect(ui.painter(), r, Color32::from_rgba_unmultiplied(62, 152, 190, 130), Color32::from_rgba_unmultiplied(62, 152, 190, 40));
    let mut x = r.left() + 14.0;
    for (g, gap) in [
        (ui.painter().layout_job(theme::spaced(&title.to_uppercase(), theme::semibold(13.0), Color32::WHITE, 0.8)), 10.0),
        (ui.painter().layout_no_wrap(count.to_string(), theme::semibold(15.0), Color32::WHITE), 0.0),
    ] {
        let w = g.size().x;
        ui.painter().galley(egui::pos2(x, r.center().y - g.size().y / 2.0), g, Color32::WHITE);
        x += w + gap;
    }
    let area = r.with_min_x(x + 10.0).with_max_x(r.right() - 8.0);
    right(&mut ui.new_child(egui::UiBuilder::new().max_rect(area).layout(egui::Layout::right_to_left(egui::Align::Center))));
    ui.add_space(6.0);
}

fn green_button(ui: &mut egui::Ui, text: &str) -> egui::Response {
    ui.add(egui::Button::new(egui::RichText::new(text).color(Color32::WHITE)).fill(Color32::from_rgb(98, 142, 24)))
}
