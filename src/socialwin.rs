//! Community UI: profile window, "Add friend" window, friend requests,
//! the friend right-click menu.

use crate::util::{Locked as _, Shared as _};
use crate::net::{Cmd, NetState};
use crate::social::SocialCmd;
use crate::LauncherApp;
use eframe::egui;

/// State of the community windows.
#[derive(Default)]
pub struct SocialUi {
    /// Someone's games window: (SteamID, name), its search and "shared only".
    pub user_games: Option<(u64, String)>,
    pub user_games_q: String,
    pub user_games_shared: bool,
    /// "View server info": (address, answer; None - still asking).
    pub server_info: std::sync::Arc<std::sync::Mutex<Option<(String, Option<Result<crate::joingame::ServerInfo, String>>)>>>,
    /// Open profile (SteamID64).
    pub profile: Option<u64>,
    pub comments: crate::comments::CommentsUi,
    /// A friend note being edited: (SteamID64, name, text).
    pub note_edit: Option<(u64, String, String)>,
    /// Own nickname for a friend: (who, name, nickname).
    pub nick_edit: Option<(u64, String, String)>,
    /// Points award: (target type 1 review / 2 item / 3 profile, target, what is awarded).
    pub award: Option<(u32, String, String)>,
    /// New group chat: name and whom to invite.
    pub group_create: Option<(String, std::collections::BTreeSet<u64>)>,
    /// Friend whose removal is being confirmed.
    pub confirm_remove: Option<u64>,
    /// Block confirmation: (whom, block or unblock).
    pub confirm_block: Option<(u64, bool)>,
    /// Profiles already requested for names in requests (so we do not send a request every frame).
    pub requested: std::collections::HashSet<u64>,
}

/// What was chosen in the friend menu.
pub enum FriendAction {
    Profile(u64),
    Chat(u64, String),
    Remove(u64),
    Block(u64),
    /// The friend's wishlist (in the store).
    Wishlist(u64, String),
    /// The friend's screenshots.
    Shots(u64, String),
    /// To favorites (top of the list) or remove.
    Favorite(u64),
    /// Own note about a friend (visible only to you).
    Note(u64, String),
    /// Own nickname for a friend.
    Nick(u64, String),
    /// Join the friend's game: (appid, Steam command).
    Join(u32, String),
    /// Ask the friend's game server about itself (address for the query).
    ServerInfo(String),
    /// A section of the friend (games in common, inventory...).
    Person(u64, String, crate::person::Tab),
    /// A new trade offer to the friend.
    Trade(u64),
    /// Games both of you have.
    Common(u64, String),
    /// Play the same game.
    Launch(u32),
    /// Invite into the game this account plays: friend, game, lobby, words for joining.
    Invite(u64, u32, u64, String),
}

/// Right-click menu on a friend, in the order of Steam: message; the profile, common games, trading,
/// managing; the game the friend plays.
pub fn friend_menu(resp: &egui::Response, id: u64, name: &str, fav: bool, net: &NetState, out: &mut Option<FriendAction>) {
    resp.context_menu(|ui| {
        use crate::storewin::{ask, UiReq};
        use crate::theme::{menu_item, menu_sep, menu_style};
        menu_style(ui);
        let pick = std::cell::Cell::new(None);
        let item = |ui: &mut egui::Ui, text: &str, a: FriendAction| {
            if menu_item(ui, text) {
                pick.set(Some(a));
            }
        };
        item(ui, tr!("Отправить сообщение", "Send Message"), FriendAction::Chat(id, name.to_string()));
        menu_sep(ui);
        item(ui, tr!("Открыть профиль", "View Profile"), FriendAction::Profile(id));
        item(ui, tr!("Найти общие игры", "Find Games to Play Together"), FriendAction::Common(id, name.to_string()));
        ui.menu_button(tr!("Обмен", "Trading"), |ui| {
            menu_style(ui);
            item(ui, tr!("Предложить обмен...", "Send a Trade Offer..."), FriendAction::Trade(id));
            item(ui, tr!("Инвентарь друга", "View Their Inventory"), FriendAction::Person(id, name.to_string(), crate::person::Tab::Inventory));
        });
        ui.menu_button(tr!("Перейти", "Go to"), |ui| {
            menu_style(ui);
            item(ui, tr!("Список желаемого", "Wishlist"), FriendAction::Wishlist(id, name.to_string()));
            item(ui, tr!("Скриншоты", "Screenshots"), FriendAction::Shots(id, name.to_string()));
            for (text, tab) in [
                (tr!("Значки", "Badges"), crate::person::Tab::Badges),
                (tr!("Обзоры", "Reviews"), crate::person::Tab::Reviews),
                (tr!("Группы", "Groups"), crate::person::Tab::Groups),
            ] {
                item(ui, text, FriendAction::Person(id, name.to_string(), tab));
            }
        });
        ui.menu_button(tr!("Управление", "Manage"), |ui| {
            menu_style(ui);
            item(ui, if fav { tr!("Убрать из избранных", "Remove from Favorites") } else { tr!("В избранные", "Add to Favorites") }, FriendAction::Favorite(id));
            item(ui, tr!("Задать ник...", "Change Nickname..."), FriendAction::Nick(id, name.to_string()));
            item(ui, tr!("Заметка...", "Note..."), FriendAction::Note(id, name.to_string()));
            menu_sep(ui);
            item(ui, tr!("Удалить из друзей...", "Remove as Friend..."), FriendAction::Remove(id));
            if crate::exp::button(ui, tr!("Заблокировать...", "Block...")).clicked() {
                pick.set(Some(FriendAction::Block(id)));
                ui.close_menu();
            }
        });
        // Where the friend plays: join through Steam, the server info, the pages of the game.
        let game = net.roster.reading().get(&id).and_then(|f| Some((f.game_app_id.filter(|a| *a != 0)?, net.friend_game(f)?, f.join.clone())));
        if let Some((appid, title, join)) = game {
            menu_sep(ui);
            ui.horizontal(|ui| {
                ui.add_space(8.0);
                let (r, _) = ui.allocate_exact_size(egui::vec2(43.0, 20.0), egui::Sense::hover());
                crate::theme::game_pic(ui, r, &format!("https://shared.fastly.steamstatic.com/store_item_assets/steam/apps/{appid}/header.jpg"), "");
                let g = crate::theme::fit_line(ui, &title, crate::theme::semibold(13.0), crate::theme::PLAY_TEXT, 170.0);
                ui.add(egui::Label::new(g).selectable(false));
            });
            if let Some(j) = &join {
                if let Some(url) = crate::joingame::join_url(appid, id, j) {
                    item(ui, tr!("Присоединиться к игре", "Join Game"), FriendAction::Join(appid, url));
                }
                if let Some(addr) = crate::joingame::query_addr(j) {
                    item(ui, tr!("Сведения о сервере", "View Server Info"), FriendAction::ServerInfo(addr));
                }
            }
            let own = net.owned.iter().any(|g| g.app_id == appid);
            if own {
                item(ui, tr!("Запустить игру", "Launch Game"), FriendAction::Launch(appid));
            }
            if menu_item(ui, tr!("Смотреть игру", "Watch Game")) {
                crate::route::open(crate::broadcast::page_url(id));
            }
            if own && menu_item(ui, tr!("Страница игры", "View Game Info")) {
                ask(UiReq::Library(appid));
            }
            if menu_item(ui, tr!("Страница в магазине", "Store Page")) {
                ask(UiReq::Store(appid));
            }
            if menu_item(ui, tr!("Центр сообщества", "Community Hub")) {
                ask(UiReq::Hub(appid, title.clone()));
            }
        }
        // The own game, if it takes guests.
        crate::storewin::ask(UiReq::OwnGame);
        if let Some((appid, title, lobby, connect)) = crate::joingame::own_game(net) {
            menu_sep(ui);
            item(ui, &trf!("Пригласить в «{title}»", "Invite to \"{title}\""), FriendAction::Invite(id, appid, lobby, connect));
        }
        if let Some(a) = pick.into_inner() {
            *out = Some(a);
        }
        crate::pluginhost::friend_menu(ui, id);
    });
}

pub(crate) fn fmt_date(unix: u64) -> String {
    use chrono::{Local, TimeZone};
    Local
        .timestamp_opt(unix as i64, 0)
        .single()
        .map(|t| t.format("%d.%m.%Y").to_string())
        .unwrap_or_default()
}

impl LauncherApp {
    pub(crate) fn open_profile(&mut self, id: u64, net: &NetState) {
        self.close_extras(crate::View::Profile);
        self.view = crate::View::Profile;
        self.social_ui.profile = Some(id);
        // Level, frame, recent games, comments - always fresh.
        let _ = self.tx.send(Cmd::ProfileExtra(id));
        self.social_ui.comments = Default::default();
        if !net.profiles.contains_key(&id) {
            let _ = self.tx.send(Cmd::Social(SocialCmd::Profile(id)));
        }
    }

    /// Buttons above the friend list, friend requests and result messages.
    pub(crate) fn friends_header(&mut self, ui: &mut egui::Ui, net: &NetState) {
        // Requests: incoming (2) - accept/decline; outgoing (4) - cancel.
        let (incoming, outgoing): (Vec<_>, Vec<_>) = {
            let roster = net.roster.reading();
            let pick = |rel: u32| {
                roster
                    .values()
                    .filter(|f| f.relationship == rel)
                    .map(|f| (f.steam_id, f.persona_name.clone()))
                    .collect::<Vec<_>>()
            };
            (pick(2), pick(4))
        };
        // Steam does not send names of those in requests: we take them from the profile (requested once).
        let mut name_of = |id: u64, name: Option<String>| -> String {
            if let Some(n) = name {
                return n;
            }
            if let Some(Ok(p)) = net.profiles.get(&id) {
                if let Some(n) = &p.persona_name {
                    return n.clone();
                }
            }
            if !net.profiles.contains_key(&id) && self.social_ui.requested.insert(id) {
                let _ = self.tx.send(Cmd::Social(SocialCmd::Profile(id)));
            }
            id.to_string()
        };
        let incoming: Vec<(u64, String)> = incoming.into_iter().map(|(id, n)| (id, name_of(id, n))).collect();
        let outgoing: Vec<(u64, String)> = outgoing.into_iter().map(|(id, n)| (id, name_of(id, n))).collect();

        // Header, as in Steam: own avatar with a status-colored border, name, status (menu); "..." on the right.
        let me = net.my_id.and_then(|m| net.profiles.get(&m)).and_then(|p| p.as_ref().ok());
        let persona = self.settings.persona;
        let color = match persona {
            0 | 7 => egui::Color32::from_gray(140),
            2 => crate::theme::ERROR,
            3 | 4 => egui::Color32::from_rgb(110, 140, 170),
            _ => crate::theme::ONLINE,
        };
        let mut open_profile = false;
        let mut open_page: Option<u8> = None;
        ui.horizontal(|ui| {
            let (ar, resp) = ui.allocate_exact_size(egui::vec2(40.0, 40.0), egui::Sense::click());
            match me.and_then(|p| p.avatar_url.clone()) {
                Some(u) => crate::looks::face(ui, ar, net.my_id.unwrap_or(0), &u),
                None => {
                    ui.painter().rect_filled(ar, 3.0, crate::theme::CARD());
                }
            }
            ui.painter().rect_stroke(ar.expand(1.0), 3.0, egui::Stroke::new(2.0_f32, color));
            crate::looks::frame(ui, ar, net.my_id.unwrap_or(0));
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tr!("Мой профиль", "My profile")).clicked() {
                open_profile = true;
            }
            ui.vertical(|ui| {
                ui.set_max_width((ui.available_width() - 66.0).max(60.0));
                ui.spacing_mut().item_spacing.y = 0.0;
                let name = me.and_then(|p| p.persona_name.clone()).unwrap_or_else(|| tr!("Вы", "You").into());
                ui.add(egui::Label::new(egui::RichText::new(crate::richtext::fix(ui, &name)).font(crate::theme::semibold(15.0)).color(egui::Color32::WHITE)).truncate());
                // Status - a click opens the choice, as in Steam.
                // A down arrow after the status and a hand cursor - it is clear the status can be changed.
                // Text on one line (no wrap), space for the arrow - to the right of the text.
                let text = crate::settings::persona_label(persona);
                // We draw the text and arrow ourselves on top of an empty button - so their position is exactly known.
                let galley = ui.painter().layout_no_wrap(text.to_string(), egui::FontId::proportional(12.0), color);
                let text_w = galley.size().x;
                let btn = egui::Button::new("").frame(false).min_size(egui::vec2(text_w + 13.0, galley.size().y + 2.0));
                let st = egui::menu::menu_custom_button(ui, btn, |ui| {
                    crate::theme::menu_style(ui);
                    for (state, label) in crate::settings::PERSONAS() {
                        if crate::theme::menu_check(ui, persona == state, label) && persona != state {
                            self.settings.persona = state;
                            let _ = self.tx.send(Cmd::SetPersona(state));
                        }
                    }
                    crate::theme::menu_sep(ui);
                    if crate::theme::menu_check(ui, self.settings.dnd, tr!("Не беспокоить", "Do Not Disturb")) {
                        self.settings.dnd = !self.settings.dnd;
                    }
                    ui.horizontal(|ui| {
                        ui.add_space(26.0);
                        ui.label(egui::RichText::new(tr!("Без уведомлений о сообщениях", "Disables all chat notifications")).size(11.0).color(crate::theme::WEAK));
                    });
                    crate::theme::menu_sep(ui);
                    if crate::theme::menu_item(ui, tr!("Изменить имя в профиле...", "Edit Profile Name...")) {
                        self.open_profile_edit();
                    }
                });
                let r = st.response.rect;
                let fg = if st.response.hovered() { egui::Color32::WHITE } else { color };
                let ty = r.center().y - galley.size().y / 2.0;
                ui.painter().galley_with_override_text_color(egui::pos2(r.left(), ty), galley, fg);
                // The arrow - 4 points after the text, as in Steam.
                let c = egui::pos2(r.left() + text_w + 7.5, r.center().y + 0.5);
                ui.painter().add(egui::Shape::convex_polygon(
                    vec![c + egui::vec2(-3.5, -1.8), c + egui::vec2(3.5, -1.8), c + egui::vec2(0.0, 2.5)],
                    fg,
                    egui::Stroke::NONE,
                ));
                st.response
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text(tr!("Сменить статус. «Невидимка»: вы видите друзей, они вас - нет.", "Change status. \"Invisible\": you see friends, they do not see you."));
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                // On the right, the friends menu icon (with the number of new requests): add friend, requests, activity, groups.
                let menu = egui::menu::menu_custom_button(ui, egui::Button::new("").frame(false).min_size(egui::vec2(28.0, 28.0)), |ui| {
                    crate::theme::menu_style(ui);
                    if ui.button(tr!("Добавить друга...", "Add friend...")).clicked() {
                        self.open_add_friend();
                        ui.close_menu();
                    }
                    // Requests are on the "Friends" page (submenus covered the other items).
                    let req = if incoming.is_empty() {
                        egui::RichText::new(tr!("Заявки в друзья", "Friend requests"))
                    } else {
                        egui::RichText::new(trf!("Заявки в друзья ({})", "Friend requests ({})", incoming.len())).color(egui::Color32::from_rgb(240, 200, 80))
                    };
                    if ui.button(req).clicked() {
                        open_page = Some(1);
                        ui.close_menu();
                    }
                    if !outgoing.is_empty() && ui.button(trf!("Отправленные заявки ({})", "Sent requests ({})", outgoing.len())).clicked() {
                        open_page = Some(2);
                        ui.close_menu();
                    }
                    if ui.button(tr!("Все друзья", "All friends")).clicked() {
                        open_page = Some(0);
                        ui.close_menu();
                    }
                    if ui.button(tr!("Недавние игроки", "Recent players")).on_hover_text(tr!("С кем вы недавно играли в сетевых играх", "Who you recently played online games with")).clicked() {
                        open_page = Some(3);
                        ui.close_menu();
                    }
                    crate::theme::menu_sep(ui);
                    if ui.button(tr!("Активность друзей", "Friends activity")).on_hover_text(tr!("Лента событий и во что играли за две недели", "Activity feed and what they played in two weeks")).clicked() {
                        self.open_activity();
                        ui.close_menu();
                    }
                    if ui.button(tr!("Групповые чаты", "Group chats")).clicked() {
                        self.open_groups();
                        ui.close_menu();
                    }
                    if ui.button(tr!("Создать групповой чат...", "Create a group chat...")).clicked() {
                        self.net.locked().action_msg = None;
                        self.social_ui.group_create = Some((String::new(), Default::default()));
                        ui.close_menu();
                    }
                });
                let mr = menu.response.rect;
                let col = if menu.response.hovered() { egui::Color32::WHITE } else { crate::theme::TEXT };
                for k in 0..3 {
                    let y = mr.center().y - 5.0 + k as f32 * 5.0;
                    ui.painter().line_segment([egui::pos2(mr.center().x - 7.0, y), egui::pos2(mr.center().x + 7.0, y)], egui::Stroke::new(1.8_f32, col));
                }
                if !incoming.is_empty() {
                    let b = egui::pos2(mr.right() - 3.0, mr.top() + 4.0);
                    ui.painter().circle_filled(b, 7.0, egui::Color32::from_rgb(220, 160, 40));
                    ui.painter().text(b, egui::Align2::CENTER_CENTER, incoming.len().to_string(), egui::FontId::proportional(10.0), egui::Color32::BLACK);
                }
                menu.response
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text(tr!("Заявки в друзья, активность, групповые чаты", "Friend requests, activity, group chats"));
            });
        });
        if let Some(t) = open_page {
            self.open_friends_page(t);
        }
        if open_profile {
            if let Some(m) = net.my_id {
                self.open_profile(m, net);
            }
        }
        if let Some(m) = &net.friend_msg {
            ui.weak(m);
        }
    }

    /// Handle the choice in the friend menu.
    pub(crate) fn friend_action(&mut self, a: FriendAction, net: &NetState, ctx: &egui::Context) {
        match a {
            FriendAction::Profile(id) => self.open_profile(id, net),
            FriendAction::Person(id, name, tab) => self.open_person(id, name, tab),
            FriendAction::Trade(id) => {
                self.open_inventory_tab(3);
                if let Some(w) = &mut self.inv_win {
                    crate::econui::offer_to(&mut w.mk, id);
                }
            }
            FriendAction::Chat(id, name) => self.open_chat(ctx, id, name, net),
            FriendAction::Remove(id) => self.social_ui.confirm_remove = Some(id),
            FriendAction::Block(id) => self.social_ui.confirm_block = Some((id, true)),
            FriendAction::Wishlist(id, name) => self.open_friend_wishlist(id, name),
            FriendAction::Shots(id, name) => self.open_person(id, name, crate::person::Tab::Screenshots),
            FriendAction::Favorite(id) => {
                if !self.settings.fav_friends.remove(&id) {
                    self.settings.fav_friends.insert(id);
                }
            }
            FriendAction::Nick(id, name) => {
                let nick = net.roster.reading().get(&id).and_then(|f| f.nickname.clone()).unwrap_or_default();
                self.social_ui.nick_edit = Some((id, name, nick));
            }
            FriendAction::Note(id, name) => {
                let text = self.settings.friend_notes.get(&id).cloned().unwrap_or_default();
                self.social_ui.note_edit = Some((id, name, text));
            }
            FriendAction::Common(id, name) => {
                if !net.user_games.contains_key(&id) {
                    let _ = self.tx.send(Cmd::UserGames(id));
                }
                self.social_ui.user_games_shared = true;
                self.social_ui.user_games = Some((id, name));
            }
            FriendAction::Launch(appid) => {
                if self.games.iter().any(|g| g.appid == appid && g.ready) {
                    self.start(appid, ctx);
                } else {
                    crate::storewin::ask(crate::storewin::UiReq::Library(appid));
                }
            }
            FriendAction::Invite(id, appid, lobby, connect) => {
                self.net.locked().action_msg = None;
                let _ = self.tx.send(Cmd::InviteToGame(id, appid, lobby, connect));
            }
            FriendAction::Join(appid, url) => {
                if self.games.iter().any(|g| g.appid == appid && g.ready) {
                    self.join_url = Some((appid, url, std::time::Instant::now()));
                    self.start(appid, ctx);
                } else {
                    crate::popup::push(crate::popup::Kind::Info, tr!("Присоединиться к игре", "Join game"), tr!("Сначала установите эту игру.", "Install this game first."));
                }
            }
            FriendAction::ServerInfo(addr) => {
                let slot = self.social_ui.server_info.clone();
                *slot.locked() = Some((addr.clone(), None));
                let ctx = ctx.clone();
                std::thread::spawn(move || {
                    let r = crate::joingame::query(&addr);
                    if let Some(s) = slot.locked().as_mut().filter(|s| s.0 == addr) {
                        s.1 = Some(r);
                    }
                    ctx.request_repaint();
                });
            }
        }
    }

    /// Profile, "Add friend" and removal confirmation windows.
    /// Profile (own or a friend's) - a section of the main window, modeled on the Steam profile page:
    /// a full-width background; a header (avatar with frame, name, about; on the right level, badge, buttons);
    /// below it two columns - showcases, 3 recent games and paged comments on the left,
    /// status, counters with badges and awards, friends with levels on the right.
    pub(crate) fn social_windows(&mut self, ctx: &egui::Context, net: &NetState) {
        self.second_plan_dialogs(ctx, net);

        // Someone's games: name, hours, the ones you have too.
        if let Some((uid, uname)) = self.social_ui.user_games.clone() {
            let mut keep = !crate::theme::esc(ctx);
            let mine: std::collections::HashSet<u32> = net.owned.iter().map(|g| g.app_id).collect();
            crate::theme::win(trf!("Игры: {uname}", "Games: {uname}"), 520.0)
                .show(ctx, |ui| {
                    match net.user_games.get(&uid) {
                        None => {
                            crate::spin::spinner(ui);
                        }
                        Some(Err(e)) => {
                            ui.label(e);
                        }
                        Some(Ok(list)) => {
                            let shared = list.iter().filter(|g| mine.contains(&g.0)).count();
                            ui.horizontal(|ui| {
                                crate::theme::search_field(ui, &mut self.social_ui.user_games_q, tr!("Поиск", "Search"), 200.0);
                                crate::theme::switch(ui, true, &mut self.social_ui.user_games_shared, trf!("Только общие ({shared})", "Shared only ({shared})"));
                            });
                            ui.weak(trf!("Игр: {} · общих с вами: {shared}", "Games: {} · shared with you: {shared}", list.len()));
                            let q = self.social_ui.user_games_q.to_lowercase();
                            let rows: Vec<&(u32, String, u32)> = list
                                .iter()
                                .filter(|g| q.is_empty() || g.1.to_lowercase().contains(&q))
                                .filter(|g| !self.social_ui.user_games_shared || mine.contains(&g.0))
                                .collect();
                            let mut open = None;
                            egui::ScrollArea::vertical().max_height(420.0).auto_shrink([false, false]).show_rows(ui, 40.0, rows.len(), |ui, range| {
                                for g in &rows[range] {
                                    let (r, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 40.0), egui::Sense::click());
                                    if resp.hovered() {
                                        ui.painter().rect_filled(r, 2.0, crate::theme::SELECTED());
                                    }
                                    // New games have no small capsule: the header, made smaller when loaded.
                                    let img = crate::imgload::sized(&format!("https://cdn.akamai.steamstatic.com/steam/apps/{}/header.jpg", g.0), 160);
                                    crate::theme::game_pic(ui, egui::Rect::from_min_size(r.min + egui::vec2(2.0, 2.0), egui::vec2(80.0, 36.0)), &img, "");
                                    let col = if mine.contains(&g.0) { crate::theme::PLAY_TEXT } else { egui::Color32::WHITE };
                                    ui.painter().text(egui::pos2(r.left() + 92.0, r.center().y), egui::Align2::LEFT_CENTER, crate::richtext::fix(ui, &g.1), egui::FontId::proportional(13.5), col);
                                    let hours = trf!("{:.1} ч", "{:.1} h", g.2 as f32 / 60.0);
                                    ui.painter().text(egui::pos2(r.right() - 6.0, r.center().y), egui::Align2::RIGHT_CENTER, hours, egui::FontId::proportional(12.5), crate::theme::TEXT2);
                                    if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                        open = Some(g.0);
                                    }
                                }
                            });
                            if let Some(a) = open {
                                self.open_store(Some(a), false);
                                keep = false;
                            }
                        }
                    }
                    crate::theme::dialog_buttons(ui, |ui| {
                        if ui.button(tr!("Закрыть", "Close")).clicked() {
                            keep = false;
                        }
                    });
                });
            if !keep {
                self.social_ui.user_games = None;
            }
        }

        // "View server info": what the friend's game server answered.
        let info = self.social_ui.server_info.locked().clone();
        if let Some((addr, answer)) = info {
            let mut keep = !crate::theme::esc(ctx);
            crate::theme::win(tr!("Сведения о сервере", "Server info"), 440.0)
                .show(ctx, |ui| {
                    ui.weak(&addr);
                    match &answer {
                        None => {
                            crate::spin::spinner(ui);
                        }
                        Some(Err(e)) => {
                            ui.label(e);
                        }
                        Some(Ok(s)) => {
                            egui::Grid::new("server_info").num_columns(2).spacing([12.0, 4.0]).show(ui, |ui| {
                                let mut row = |k: &str, v: String| {
                                    ui.weak(k);
                                    ui.label(crate::richtext::fix(ui, &v));
                                    ui.end_row();
                                };
                                row(tr!("Название", "Name"), s.name.clone());
                                row(tr!("Игра", "Game"), s.game.clone());
                                row(tr!("Карта", "Map"), s.map.clone());
                                row(tr!("Игроки", "Players"), trf!("{} из {} (ботов: {})", "{} of {} (bots: {})", s.players, s.max_players, s.bots));
                                row(tr!("Пинг", "Ping"), format!("{} ms", s.ping_ms));
                                row("VAC", if s.vac { tr!("включен", "secured") } else { tr!("нет", "no") }.to_string());
                                row(tr!("Пароль", "Password"), if s.password { tr!("нужен", "required") } else { tr!("нет", "no") }.to_string());
                            });
                        }
                    }
                    crate::theme::dialog_buttons(ui, |ui| {
                        if ui.button(tr!("Закрыть", "Close")).clicked() {
                            keep = false;
                        }
                    });
                });
            if !keep {
                *self.social_ui.server_info.locked() = None;
            }
        }

        // Own note about a friend (visible only to you, kept in Vaporust settings).
        if let Some((id, name, mut text)) = self.social_ui.note_edit.take() {
            let mut keep = !crate::theme::esc(ctx); // Esc - cancel
            let mut save = false;
            crate::theme::win(trf!("Заметка: {name}", "Note: {name}"), 440.0)
                .show(ctx, |ui| {
                    ui.weak(tr!("Видна только вам: например, как друга зовут на самом деле или откуда вы знакомы.", "Only you see it: for example the friend's real name or how you met."));
                    ui.add(egui::TextEdit::multiline(&mut text).desired_rows(3).desired_width(f32::INFINITY).margin(egui::vec2(8.0, 6.0)));
                    crate::theme::dialog_buttons(ui, |ui| {
                        if crate::theme::accent_button(ui, tr!("Сохранить", "Save")).clicked() {
                            save = true;
                            keep = false;
                        }
                        if ui.button(tr!("Отмена", "Cancel")).clicked() {
                            keep = false;
                        }
                    });
                });
            if save {
                let t = text.trim().to_string();
                if t.is_empty() {
                    self.settings.friend_notes.remove(&id);
                } else {
                    self.settings.friend_notes.insert(id, t);
                }
            }
            if keep {
                self.social_ui.note_edit = Some((id, name, text));
            }
        }

        // Confirm removal from friends.
        if let Some(id) = self.social_ui.confirm_remove {
            let name = net
                .roster
                .reading()
                .get(&id)
                .and_then(|f| f.persona_name.clone())
                .unwrap_or_else(crate::social::unknown_name);
            let mut close = crate::theme::esc(ctx); // Esc - cancel
            crate::theme::win(tr!("Удалить из друзей?", "Remove friend?"), 440.0)
                .show(ctx, |ui| {
                    ui.label(trf!("Удалить «{name}» из списка друзей?", "Remove \"{name}\" from the friend list?"));
                    crate::theme::dialog_buttons(ui, |ui| {
                        if crate::theme::accent_button(ui, tr!("Да, удалить", "Yes, remove")).clicked() {
                            let _ = self.tx.send(Cmd::Social(SocialCmd::RemoveFriend(id)));
                            close = true;
                        }
                        if ui.button(tr!("Отмена", "Cancel")).clicked() {
                            close = true;
                        }
                    });
                });
            if close {
                self.social_ui.confirm_remove = None;
            }
        }

        // Block confirmation.
        if let Some((id, block)) = self.social_ui.confirm_block {
            let name = net
                .roster
                .reading()
                .get(&id)
                .and_then(|f| f.persona_name.clone())
                .or_else(|| net.profiles.get(&id).and_then(|p| p.as_ref().ok()).and_then(|p| p.persona_name.clone()))
                .unwrap_or_else(crate::social::unknown_name);
            let mut close = crate::theme::esc(ctx); // Esc - cancel
            crate::theme::win(if block { tr!("Заблокировать?", "Block?") } else { tr!("Разблокировать?", "Unblock?") }, 440.0)
                .show(ctx, |ui| {
                    if block {
                        ui.label(trf!("Заблокировать «{name}»?", "Block \"{name}\"?"));
                        ui.weak(tr!("Он не сможет писать вам, приглашать и комментировать ваш профиль. Если это друг, он будет удален из друзей.", "They will not be able to message you, invite you or comment on your profile. If they are a friend, they are removed from friends."));
                    } else {
                        ui.label(trf!("Разблокировать «{name}»?", "Unblock \"{name}\"?"));
                    }
                    crate::theme::dialog_buttons(ui, |ui| {
                        if crate::theme::accent_button(ui, if block { tr!("Да, заблокировать", "Yes, block") } else { tr!("Да, разблокировать", "Yes, unblock") }).clicked() {
                            let _ = self.tx.send(Cmd::Social(SocialCmd::Block(id, block)));
                            close = true;
                        }
                        if ui.button(tr!("Отмена", "Cancel")).clicked() {
                            close = true;
                        }
                    });
                });
            if close {
                self.social_ui.confirm_block = None;
            }
        }
    }
}

/// A separate Windows window with a minimum size (like the chat), with the Vaporust icon.
pub(crate) fn viewport(title: &str, size: [f32; 2], min: [f32; 2]) -> egui::ViewportBuilder {
    egui::ViewportBuilder::default()
        .with_title(title)
        .with_inner_size(size)
        .with_min_inner_size(min)
        .with_icon(crate::icons::icon(crate::icons::Kind::Launcher))
        .with_decorations(crate::winframe::system())
}


impl LauncherApp {
}
