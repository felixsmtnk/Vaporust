//! Community UI: profile window, "Add friend" window, friend requests,
//! the friend right-click menu.

use crate::net::{Cmd, NetState};
use crate::social::{self, SocialCmd};
use crate::LauncherApp;
use eframe::egui;

/// State of the community windows.
#[derive(Default)]
pub struct SocialUi {
    /// Someone's games window: (SteamID, name), its search and "shared only".
    pub user_games: Option<(u64, String)>,
    pub user_games_q: String,
    pub user_games_shared: bool,
    /// "Add friend": a Quick Invite link being accepted (whose, token) and the name searched for.
    pub add_invite: Option<(u64, String)>,
    pub add_search: Option<String>,
    /// "View server info": (address, answer; None - still asking).
    pub server_info: std::sync::Arc<std::sync::Mutex<Option<(String, Option<Result<crate::joingame::ServerInfo, String>>)>>>,
    /// Open profile (SteamID64).
    pub profile: Option<u64>,
    /// The "Add friend" window is open.
    pub add_open: bool,
    pub add_input: String,
    pub add_error: Option<String>,
    /// The account found from the input (for a preview before the request).
    pub add_found: Option<u64>,
    /// Waiting for the SteamID from a /id/<name> link.
    pub add_vanity: Option<String>,
    /// Comment draft in the profile window.
    pub comment_draft: String,
    /// A comment whose deletion awaits confirmation (id).
    pub confirm_delete: Option<String>,
    /// Open page of profile comments (from zero).
    pub comment_page: u32,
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
}

/// Right-click menu on a friend.
pub fn friend_menu(resp: &egui::Response, id: u64, name: &str, fav: bool, join: Option<(u32, aurelia::steam_client::JoinInfo)>, out: &mut Option<FriendAction>) {
    resp.context_menu(|ui| {
        ui.label(egui::RichText::new(name).strong());
        ui.separator();
        // Where the friend plays: join through Steam, the server info (as Steam's friend menu).
        if let Some((appid, j)) = &join {
            if let Some(url) = crate::joingame::join_url(*appid, id, j) {
                if ui
                    .button(tr!("Присоединиться к игре", "Join game"))
                    .on_hover_text(tr!("Запустить игру через Steam и войти туда же, где друг", "Start the game through Steam and join where the friend is"))
                    .clicked()
                {
                    *out = Some(FriendAction::Join(*appid, url));
                    ui.close_menu();
                }
            }
            if let Some(addr) = crate::joingame::query_addr(j) {
                if ui.button(tr!("Сведения о сервере", "View server info")).clicked() {
                    *out = Some(FriendAction::ServerInfo(addr));
                    ui.close_menu();
                }
            }
            ui.separator();
        }
        if ui.button(if fav { tr!("Убрать из избранных", "Remove from favorites") } else { tr!("В избранные", "Add to favorites") }).clicked() {
            *out = Some(FriendAction::Favorite(id));
            ui.close_menu();
        }
        if ui.button(tr!("Задать ник...", "Set nickname...")).on_hover_text(tr!("Ваш ник для друга (виден только вам, как в Steam)", "Your nickname for the friend (only you see it, as in Steam)")).clicked() {
            *out = Some(FriendAction::Nick(id, name.to_string()));
            ui.close_menu();
        }
        if ui.button(tr!("Заметка...", "Note...")).clicked() {
            *out = Some(FriendAction::Note(id, name.to_string()));
            ui.close_menu();
        }
        if ui.button(tr!("Профиль", "Profile")).clicked() {
            *out = Some(FriendAction::Profile(id));
            ui.close_menu();
        }
        if ui.button(tr!("Написать", "Message")).clicked() {
            *out = Some(FriendAction::Chat(id, name.to_string()));
            ui.close_menu();
        }
        if ui.button(tr!("Список желаемого", "Wishlist")).clicked() {
            *out = Some(FriendAction::Wishlist(id, name.to_string()));
            ui.close_menu();
        }
        if ui.button(tr!("Скриншоты", "Screenshots")).clicked() {
            *out = Some(FriendAction::Shots(id, name.to_string()));
            ui.close_menu();
        }
        ui.separator();
        if ui.button(tr!("Удалить из друзей…", "Remove friend…")).clicked() {
            *out = Some(FriendAction::Remove(id));
            ui.close_menu();
        }
        if crate::exp::button(ui, tr!("Заблокировать...", "Block...")).clicked() {
            *out = Some(FriendAction::Block(id));
            ui.close_menu();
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
        self.net.lock().unwrap().comment_msg = None;
        self.social_ui.profile = Some(id);
        // Level, frame, recent games, comments - always fresh.
        let _ = self.tx.send(Cmd::ProfileExtra(id));
        self.social_ui.comment_draft.clear();
        self.social_ui.comment_page = 0;
        self.social_ui.confirm_delete = None;
        if !net.profiles.contains_key(&id) {
            let _ = self.tx.send(Cmd::Social(SocialCmd::Profile(id)));
        }
    }

    /// Buttons above the friend list, friend requests and result messages.
    pub(crate) fn friends_header(&mut self, ui: &mut egui::Ui, net: &NetState) {
        // Requests: incoming (2) - accept/decline; outgoing (4) - cancel.
        let (incoming, outgoing): (Vec<_>, Vec<_>) = {
            let roster = net.roster.read().unwrap();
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
                Some(u) => {
                    egui::Image::new(u).rounding(3.0).paint_at(ui, ar);
                }
                None => {
                    ui.painter().rect_filled(ar, 3.0, crate::theme::CARD());
                }
            }
            ui.painter().rect_stroke(ar.expand(1.0), 3.0, egui::Stroke::new(2.0_f32, color));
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
                    let before = self.settings.persona;
                    for (state, label) in crate::settings::PERSONAS() {
                        ui.radio_value(&mut self.settings.persona, state, label);
                    }
                    if self.settings.persona != before {
                        let _ = self.tx.send(Cmd::SetPersona(self.settings.persona));
                        ui.close_menu();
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
                    ui.set_min_width(220.0);
                    if ui.button(tr!("Добавить друга...", "Add friend...")).clicked() {
                        self.social_ui.add_open = true;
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
                    ui.separator();
                    if ui.button(tr!("Активность друзей", "Friends activity")).on_hover_text(tr!("Лента событий и во что играли за две недели", "Activity feed and what they played in two weeks")).clicked() {
                        self.open_activity();
                        ui.close_menu();
                    }
                    if ui.button(tr!("Групповые чаты", "Group chats")).clicked() {
                        self.open_groups();
                        ui.close_menu();
                    }
                    if ui.button(tr!("Создать групповой чат...", "Create a group chat...")).clicked() {
                        self.net.lock().unwrap().action_msg = None;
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
            FriendAction::Chat(id, name) => self.open_chat(ctx, id, name, net),
            FriendAction::Remove(id) => self.social_ui.confirm_remove = Some(id),
            FriendAction::Block(id) => self.social_ui.confirm_block = Some((id, true)),
            FriendAction::Wishlist(id, name) => self.open_friend_wishlist(id, name),
            FriendAction::Shots(id, name) => self.open_friend_shots(id, name),
            FriendAction::Favorite(id) => {
                if !self.settings.fav_friends.remove(&id) {
                    self.settings.fav_friends.insert(id);
                }
            }
            FriendAction::Nick(id, name) => {
                let nick = net.roster.read().unwrap().get(&id).and_then(|f| f.nickname.clone()).unwrap_or_default();
                self.social_ui.nick_edit = Some((id, name, nick));
            }
            FriendAction::Note(id, name) => {
                let text = self.settings.friend_notes.get(&id).cloned().unwrap_or_default();
                self.social_ui.note_edit = Some((id, name, text));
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
                *slot.lock().unwrap() = Some((addr.clone(), None));
                let ctx = ctx.clone();
                std::thread::spawn(move || {
                    let r = crate::joingame::query(&addr);
                    if let Some(s) = slot.lock().unwrap().as_mut().filter(|s| s.0 == addr) {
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
    pub(crate) fn profile_contents(&mut self, ui: &mut egui::Ui, net: &NetState) {
        let Some(id) = self.social_ui.profile else {
            if let Some(me) = net.my_id {
                self.open_profile(me, net);
            }
            return;
        };
        let ctx = ui.ctx().clone();
        let is_friend = net.roster.read().unwrap().get(&id).is_some_and(|f| f.relationship == 3);
        let is_me = net.my_id == Some(id);
        let mut act: Option<ProfileAct> = None;
        let extra = net.profile_extra.get(&id).and_then(|r| r.as_ref().ok()).cloned();
        let my_avatar = net.my_id.and_then(|m| net.profiles.get(&m)).and_then(|p| p.as_ref().ok()).and_then(|p| p.avatar_url.clone());
        let p = match net.profiles.get(&id) {
            None => {
                crate::spin::spinner(ui);
                return;
            }
            Some(Err(e)) => {
                ui.label(trf!("Не удалось загрузить профиль: {e}", "Could not load the profile: {e}"));
                return;
            }
            Some(Ok(p)) => p.clone(),
        };
        let name = p.persona_name.clone().unwrap_or_else(crate::social::unknown_name);
        let page = extra.as_ref().map(|x| x.page.clone()).unwrap_or_default();
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            // Full-width profile background, smoothly fading into the window color at the bottom.
            let full = ui.available_rect_before_wrap();
            if let Some(bg) = extra.as_ref().and_then(|x| x.background.clone()) {
                let h = (full.width() * 9.0 / 16.0).min(760.0);
                let r = egui::Rect::from_min_size(full.min, egui::vec2(full.width(), h));
                egui::Image::new(bg).tint(egui::Color32::from_gray(175)).paint_at(ui, r);
                let fade = egui::Rect::from_min_max(egui::pos2(r.left(), r.bottom() - h * 0.45), r.max);
                let mut mesh = egui::Mesh::default();
                let (a, b) = (crate::theme::BG().gamma_multiply(0.0), crate::theme::BG());
                mesh.colored_vertex(fade.left_top(), a);
                mesh.colored_vertex(fade.right_top(), a);
                mesh.colored_vertex(fade.right_bottom(), b);
                mesh.colored_vertex(fade.left_bottom(), b);
                mesh.add_triangle(0, 1, 2);
                mesh.add_triangle(0, 2, 3);
                ui.painter().add(mesh);
            }
            ui.add_space(28.0);
            crate::theme::centered(ui, 1000.0, |ui| {
                // ---- Header ----
                egui::Frame::none()
                    .fill(egui::Color32::from_rgba_unmultiplied(0, 0, 0, 90))
                    .inner_margin(egui::Margin::same(14.0))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal_top(|ui| {
                            let avatar = extra.as_ref().and_then(|x| x.animated_avatar.clone()).or_else(|| p.avatar_url.clone());
                            if let Some(a) = &avatar {
                                let frame = extra.as_ref().and_then(|x| x.frame.clone());
                                crate::profile_extra::avatar_with_frame(ui, a, frame.as_deref(), 150.0);
                            }
                            ui.add_space(14.0);
                            let right_w = 270.0;
                            ui.vertical(|ui| {
                                ui.set_width((ui.available_width() - right_w - 2.0 * ui.spacing().item_spacing.x).max(200.0));
                                ui.add_space(8.0);
                                ui.label(egui::RichText::new(crate::richtext::fix(ui, &name)).size(26.0).color(egui::Color32::WHITE));
                                let place = [p.real_name.clone(), p.location.clone()].into_iter().flatten().collect::<Vec<_>>().join(" · ");
                                if !place.is_empty() {
                                    ui.label(egui::RichText::new(place).color(crate::theme::WEAK));
                                }
                                if let Some(s) = p.summary.as_ref().map(|s| crate::store::plain_text(s)).filter(|t| !t.is_empty()) {
                                    ui.add_space(10.0);
                                    ui.add(egui::Label::new(egui::RichText::new(crate::richtext::fix(ui, &s.chars().take(800).collect::<String>())).size(13.5)).wrap());
                                }
                                if !p.is_public {
                                    ui.add_space(6.0);
                                    ui.weak(tr!("Профиль скрыт настройками приватности.", "The profile is hidden by privacy settings."));
                                }
                            });
                            ui.vertical(|ui| {
                                ui.set_width(right_w);
                                ui.add_space(8.0);
                                if let Some(l) = extra.as_ref().and_then(|x| x.level) {
                                    ui.horizontal(|ui| {
                                        ui.label(egui::RichText::new(tr!("Уровень", "Level")).size(22.0).color(egui::Color32::WHITE));
                                        crate::profile_extra::level_badge(ui, l);
                                    });
                                }
                                if let Some((icon, bname, xp)) = &page.fav_badge {
                                    ui.add_space(6.0);
                                    ui.horizontal(|ui| {
                                        ui.add(egui::Image::new(icon.as_str()).fit_to_exact_size(egui::vec2(54.0, 54.0)));
                                        ui.vertical(|ui| {
                                            ui.label(egui::RichText::new(crate::richtext::fix(ui, bname)).size(13.0));
                                            ui.weak(xp);
                                        });
                                    });
                                }
                                ui.add_space(10.0);
                                if is_me {
                                    if crate::exp::button(ui, tr!("Редактировать профиль", "Edit profile")).clicked() {
                                        act = Some(ProfileAct::Edit);
                                    }
                                } else {
                                    ui.horizontal_wrapped(|ui| {
                                        if is_friend && ui.button(tr!("Написать", "Message")).clicked() {
                                            act = Some(ProfileAct::Chat);
                                        }
                                        if !is_friend && ui.button(tr!("Добавить в друзья", "Add friend")).clicked() {
                                            let _ = self.tx.send(Cmd::Social(SocialCmd::AddFriend(id)));
                                        }
                                        ui.menu_button(tr!("Еще", "More"), |ui| {
                                            if ui.button(tr!("Список желаемого", "Wishlist")).clicked() {
                                                act = Some(ProfileAct::Wishlist);
                                                ui.close_menu();
                                            }
                                            if ui.button(tr!("Открыть в браузере", "Open in browser")).clicked() {
                                                act = Some(ProfileAct::Url(p.profile_url.clone()));
                                                ui.close_menu();
                                            }
                                            if crate::exp::button(ui, tr!("Наградить...", "Award...")).on_hover_text(tr!("Наградить профиль очками Steam", "Award the profile with Steam Points")).clicked() {
                                                self.net.lock().unwrap().action_msg = None;
                                                self.social_ui.award = Some((3, id.to_string(), tr!("этот профиль", "this profile").into()));
                                                ui.close_menu();
                                            }
                                            ui.separator();
                                            // Blocked: by Steam (1 - blocked, 5/6 - ignored) or in this session.
                                            let rel = net.roster.read().unwrap().get(&id).map(|f| f.relationship).unwrap_or(0);
                                            let blocked = net.blocked.contains(&id) || matches!(rel, 1 | 5 | 6);
                                            if crate::exp::button(ui, if blocked { tr!("Разблокировать...", "Unblock...") } else { tr!("Заблокировать...", "Block...") }).clicked() {
                                                self.social_ui.confirm_block = Some((id, !blocked));
                                                ui.close_menu();
                                            }
                                        });
                                    });
                                }
                            });
                        });
                    });

                // Header and columns back to back, no background strip between them.
                ui.add_space(-ui.spacing().item_spacing.y);
                // ---- Two columns ----
                egui::Frame::none()
                    .fill(egui::Color32::from_rgba_unmultiplied(12, 15, 20, 205))
                    .inner_margin(egui::Margin::same(14.0))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        let right_w = 270.0;
                        ui.horizontal_top(|ui| {
                            // Between the columns: an 18 gap and two row spacings - otherwise the frame sticks out to the right.
                            let gap = ui.spacing().item_spacing.x;
                            let left_w = ui.available_width() - right_w - 18.0 - 2.0 * gap;
                            ui.vertical(|ui| {
                                ui.set_width(left_w);
                                match &extra {
                                    Some(x) => profile_left(ui, x, &page, is_me, is_friend || p.is_public, my_avatar.as_deref(), &mut self.social_ui, net.comment_msg.as_ref(), id, &mut act),
                                    None if !net.profile_extra.contains_key(&id) => {
                                        crate::spin::spinner(ui);
                                    }
                                    None => {}
                                }
                            });
                            ui.add_space(18.0);
                            ui.vertical(|ui| {
                                ui.set_width(right_w);
                                profile_right(ui, &p, extra.as_ref(), &page, id, &mut act);
                            });
                        });
                    });
                ui.add_space(20.0);
            });
        });
        match act {
            Some(ProfileAct::Chat) => self.open_chat(&ctx, id, name.clone(), net),
            Some(ProfileAct::Wishlist) => self.open_friend_wishlist(id, name.clone()),
            Some(ProfileAct::MyWishlist) => self.open_wishlist(),
            Some(ProfileAct::Recent) => {
                // Own library, recently played on top.
                self.close_extras(crate::View::Library);
                self.view = crate::View::Library;
                self.lib_page = None;
                self.settings.sort = crate::settings::Sort::LastPlayed;
            }
            Some(ProfileAct::Url(u)) => crate::util::open_url(&ctx, &u),
            Some(ProfileAct::Group(u)) => self.open_group(u),
            Some(ProfileAct::Edit) => self.open_profile_edit(),
            Some(ProfileAct::Store(a)) => self.open_store(Some(a), false),
            Some(ProfileAct::Profile(sid)) => self.open_profile(sid, net),
            Some(ProfileAct::Post(text)) => {
                let _ = self.tx.send(Cmd::PostComment { id, text });
                self.social_ui.comment_draft.clear();
                self.social_ui.comment_page = 0;
            }
            Some(ProfileAct::Delete(gid)) => {
                self.social_ui.confirm_delete = None;
                let _ = self.tx.send(Cmd::DeleteComment { id, gid });
                self.social_ui.comment_page = 0;
            }
            Some(ProfileAct::Page(n)) => {
                self.social_ui.comment_page = n;
                let _ = self.tx.send(Cmd::MoreComments { id, start: n * 10 });
            }
            Some(ProfileAct::Count(href)) => {
                // Own sections open in the program, the rest in the browser.
                match count_section(&href) {
                    "badges" if is_me => self.open_badges(),
                    "inventory" if is_me => self.open_inventory(false),
                    "friends" if is_me => self.open_friends_page(0),
                    "games" if is_me => {
                        self.close_extras(crate::View::Library);
                        self.view = crate::View::Library;
                        self.lib_page = None;
                    }
                    "games" => {
                        // Someone's games inside the program (as SteamInRust's profile pages): with hours and the ones you share.
                        if !net.user_games.contains_key(&id) {
                            let _ = self.tx.send(Cmd::UserGames(id));
                        }
                        self.social_ui.user_games = Some((id, name.clone()));
                    }
                    "screenshots" if is_me => self.open_shots(None),
                    "screenshots" => self.open_friend_shots(id, name.clone()),
                    _ => crate::util::open_url(&ctx, &href),
                }
            }
            None => {}
        }
    }

    pub(crate) fn social_windows(&mut self, ctx: &egui::Context, net: &NetState) {
        self.second_plan_dialogs(ctx, net);

        // Someone's games: name, hours, the ones you have too.
        if let Some((uid, uname)) = self.social_ui.user_games.clone() {
            let mut keep = !crate::theme::esc(ctx);
            let mine: std::collections::HashSet<u32> = net.owned.iter().map(|g| g.app_id).collect();
            egui::Window::new(trf!("Игры: {uname}", "Games: {uname}"))
                .collapsible(false)
                .default_size([520.0, 520.0])
                .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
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
                    if ui.button(tr!("Закрыть", "Close")).clicked() {
                        keep = false;
                    }
                });
            if !keep {
                self.social_ui.user_games = None;
            }
        }

        // "View server info": what the friend's game server answered.
        let info = self.social_ui.server_info.lock().unwrap().clone();
        if let Some((addr, answer)) = info {
            let mut keep = !crate::theme::esc(ctx);
            egui::Window::new(tr!("Сведения о сервере", "Server info"))
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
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
                    if ui.button(tr!("Закрыть", "Close")).clicked() {
                        keep = false;
                    }
                });
            if !keep {
                *self.social_ui.server_info.lock().unwrap() = None;
            }
        }

        // Own note about a friend (visible only to you, kept in Vaporust settings).
        if let Some((id, name, mut text)) = self.social_ui.note_edit.take() {
            let mut keep = !crate::theme::esc(ctx); // Esc - cancel
            let mut save = false;
            egui::Window::new(trf!("Заметка: {name}", "Note: {name}"))
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
                .show(ctx, |ui| {
                    ui.weak(tr!("Видна только вам: например, как друга зовут на самом деле или откуда вы знакомы.", "Only you see it: for example the friend's real name or how you met."));
                    ui.add(egui::TextEdit::multiline(&mut text).desired_rows(3).desired_width(320.0));
                    ui.horizontal(|ui| {
                        if ui.button(tr!("Сохранить", "Save")).clicked() {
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

        // Add a friend.
        if self.social_ui.add_open {
            let closed = ctx.show_viewport_immediate(
                egui::ViewportId::from_hash_of("vaporust_add_friend"),
                viewport(tr!("Добавить друга - Vaporust", "Add friend - Vaporust"), [540.0, 560.0], [420.0, 300.0]),
                |ctx, _| {
                    crate::winframe::title_bar_auto(ctx);
                egui::CentralPanel::default().show(ctx, |ui| {
                    ui.label(tr!("Код друга, SteamID64 или ссылка на профиль (…/profiles/… или …/id/имя)", "Friend code, SteamID64 or profile link (…/profiles/… or …/id/name)"));
                    ui.weak(tr!("Код друга есть в Steam: Друзья, затем «Добавить друга».", "The friend code is in Steam: Friends, then \"Add a Friend\"."));
                    ui.horizontal(|ui| {
                        let edit = ui.add(egui::TextEdit::singleline(&mut self.social_ui.add_input).desired_width(260.0));
                        let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                        let find = enter || ui.button(tr!("Найти", "Find")).clicked();
                        let vanity = social::vanity_name(&self.social_ui.add_input);
                        if find && vanity.is_some() {
                            let name = vanity.unwrap();
                            self.social_ui.add_error = None;
                            self.social_ui.add_found = None;
                            match net.vanity.get(&name) {
                                Some(Ok(id)) => self.social_ui.add_found = Some(*id),
                                _ => {
                                    let _ = self.tx.send(Cmd::Social(SocialCmd::ResolveVanity(name.clone())));
                                    self.social_ui.add_vanity = Some(name);
                                }
                            }
                        } else if let Some((id, token)) = crate::friendinvite::parse_invite_link(&self.social_ui.add_input).filter(|_| find) {
                            // A Quick Invite link: whose it is, then "Accept invite".
                            self.social_ui.add_vanity = None;
                            self.social_ui.add_error = None;
                            self.social_ui.add_search = None;
                            self.social_ui.add_found = Some(id);
                            self.social_ui.add_invite = Some((id, token));
                            if !net.profiles.contains_key(&id) {
                                let _ = self.tx.send(Cmd::Social(SocialCmd::Profile(id)));
                            }
                        } else if find {
                            self.social_ui.add_vanity = None;
                            self.social_ui.add_invite = None;
                            self.social_ui.add_search = None;
                            match social::parse_friend_input(&self.social_ui.add_input) {
                                Ok(id) => {
                                    self.social_ui.add_error = None;
                                    self.social_ui.add_found = Some(id);
                                    if !net.profiles.contains_key(&id) {
                                        let _ = self.tx.send(Cmd::Social(SocialCmd::Profile(id)));
                                    }
                                }
                                Err(e) => {
                                    self.social_ui.add_found = None;
                                    // Not a code or a link: search profiles by this name (as Steam's "Add a friend").
                                    let text = self.social_ui.add_input.trim().to_string();
                                    if text.chars().count() >= 2 && !text.contains('/') {
                                        self.social_ui.add_error = None;
                                        let _ = self.tx.send(Cmd::Social(SocialCmd::SearchUsers { text: text.clone(), page: 1 }));
                                        self.social_ui.add_search = Some(text);
                                    } else {
                                        self.social_ui.add_error = Some(e);
                                    }
                                }
                            }
                        }
                    });
                    // Answer for a /id/<name> link.
                    if let Some(name) = self.social_ui.add_vanity.clone() {
                        match net.vanity.get(&name) {
                            None => {
                                ui.horizontal(|ui| {
                                    crate::spin::spinner(ui);
                                    ui.weak(trf!("Ищу профиль «{name}»...", "Looking for profile \"{name}\"..."));
                                });
                            }
                            Some(Ok(id)) => {
                                self.social_ui.add_found = Some(*id);
                                self.social_ui.add_vanity = None;
                            }
                            Some(Err(e)) => {
                                self.social_ui.add_error = Some(e.clone());
                                self.social_ui.add_vanity = None;
                            }
                        }
                    }
                    if let Some(e) = &self.social_ui.add_error {
                        ui.colored_label(crate::theme::ERROR, e);
                    }
                    if let Some(id) = self.social_ui.add_found {
                        ui.separator();
                        match net.profiles.get(&id) {
                            None => {
                                crate::spin::spinner(ui);
                            }
                            Some(Err(e)) => {
                                ui.label(trf!("Аккаунт не найден: {e}", "Account not found: {e}"));
                            }
                            Some(Ok(p)) => {
                                ui.horizontal(|ui| {
                                    if let Some(a) = &p.avatar_url {
                                        ui.add(egui::Image::new(a).fit_to_exact_size(egui::vec2(40.0, 40.0)));
                                    }
                                    ui.strong(p.persona_name.clone().unwrap_or_else(crate::social::unknown_name));
                                    // Already friends / request already sent / it is you - no button.
                                    let rel = net.roster.read().unwrap().get(&id).map(|f| f.relationship);
                                    if Some(id) == net.my_id {
                                        ui.weak(tr!("это вы", "that is you"));
                                    } else if rel == Some(3) {
                                        ui.weak(tr!("уже в друзьях", "already a friend"));
                                    } else if rel == Some(4) {
                                        ui.weak(tr!("заявка уже отправлена", "request already sent"));
                                    } else if rel == Some(2) {
                                        ui.weak(tr!("ждет вашего ответа (заявки - в панели друзей)", "waits for your answer (requests are in the friends panel)"));
                                    } else if let Some((_, token)) = self.social_ui.add_invite.clone().filter(|i| i.0 == id) {
                                        if ui
                                            .button(tr!("Принять приглашение", "Accept invite"))
                                            .on_hover_text(tr!("Вы сразу станете друзьями", "You become friends right away"))
                                            .clicked()
                                        {
                                            let _ = self.tx.send(Cmd::Social(SocialCmd::Redeem { steamid: id, token }));
                                        }
                                    } else if ui.button(tr!("Отправить заявку", "Send request")).clicked() {
                                        let _ = self.tx.send(Cmd::Social(SocialCmd::AddFriend(id)));
                                    }
                                });
                            }
                        }
                    }
                    if let Some(m) = &net.friend_msg {
                        ui.weak(m);
                    }
                    self.user_search_results(ui, net);
                    self.invite_link_block(ui, net);
                });
                ctx.input(|i| i.viewport().close_requested())
                },
            );
            if closed {
                self.social_ui.add_open = false;
            }
        }

        // Confirm removal from friends.
        if let Some(id) = self.social_ui.confirm_remove {
            let name = net
                .roster
                .read()
                .unwrap()
                .get(&id)
                .and_then(|f| f.persona_name.clone())
                .unwrap_or_else(crate::social::unknown_name);
            let mut close = crate::theme::esc(ctx); // Esc - cancel
            egui::Window::new(tr!("Удалить из друзей?", "Remove friend?"))
                .id(egui::Id::new("confirm_remove"))
                .collapsible(false)
                .resizable(false)
                .show(ctx, |ui| {
                    ui.label(trf!("Удалить «{name}» из списка друзей?", "Remove \"{name}\" from the friend list?"));
                    ui.horizontal(|ui| {
                        if ui.button(tr!("Да, удалить", "Yes, remove")).clicked() {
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
                .read()
                .unwrap()
                .get(&id)
                .and_then(|f| f.persona_name.clone())
                .or_else(|| net.profiles.get(&id).and_then(|p| p.as_ref().ok()).and_then(|p| p.persona_name.clone()))
                .unwrap_or_else(crate::social::unknown_name);
            let mut close = crate::theme::esc(ctx); // Esc - cancel
            egui::Window::new(if block { tr!("Заблокировать?", "Block?") } else { tr!("Разблокировать?", "Unblock?") })
                .id(egui::Id::new("confirm_block"))
                .collapsible(false)
                .resizable(false)
                .show(ctx, |ui| {
                    if block {
                        ui.label(trf!("Заблокировать «{name}»?", "Block \"{name}\"?"));
                        ui.weak(tr!("Он не сможет писать вам, приглашать и комментировать ваш профиль. Если это друг, он будет удален из друзей.", "They will not be able to message you, invite you or comment on your profile. If they are a friend, they are removed from friends."));
                    } else {
                        ui.label(trf!("Разблокировать «{name}»?", "Unblock \"{name}\"?"));
                    }
                    ui.horizontal(|ui| {
                        if ui.button(if block { tr!("Да, заблокировать", "Yes, block") } else { tr!("Да, разблокировать", "Yes, unblock") }).clicked() {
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


/// What was clicked on the profile page.
enum ProfileAct {
    Chat,
    Wishlist,
    /// Own wishlist (in the program's store).
    MyWishlist,
    /// Own recently played games (library).
    Recent,
    /// Editing own profile (a program page).
    Edit,
    Url(String),
    /// Group page in the program.
    Group(String),
    Store(u32),
    Profile(u64),
    Post(String),
    Delete(String),
    Page(u32),
    /// A counter of the profile: its address.
    Count(String),
}

/// Section of a profile counter by its address (.../id/<name>/badges/ -> "badges"): the caption
/// depends on the language, the address does not.
fn count_section(href: &str) -> &str {
    let mut parts = href.split(['?', '#']).next().unwrap_or("").trim_end_matches('/').split('/').skip_while(|p| *p != "id" && *p != "profiles").skip(2);
    parts.next().unwrap_or("")
}

/// Section header as a bar, as on a Steam profile: name on the left, caption on the right.
fn section_bar(ui: &mut egui::Ui, title: &str, right: &str) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 32.0), egui::Sense::hover());
    let mut mesh = egui::Mesh::default();
    let (a, b) = (egui::Color32::from_rgb(52, 92, 140), egui::Color32::from_rgb(30, 52, 82));
    mesh.colored_vertex(rect.left_top(), a);
    mesh.colored_vertex(rect.right_top(), b);
    mesh.colored_vertex(rect.right_bottom(), b);
    mesh.colored_vertex(rect.left_bottom(), a);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    ui.painter().add(mesh);
    ui.painter().text(rect.left_center() + egui::vec2(12.0, 0.0), egui::Align2::LEFT_CENTER, title, egui::FontId::proportional(15.0), egui::Color32::WHITE);
    if !right.is_empty() {
        ui.painter().text(rect.right_center() - egui::vec2(12.0, 0.0), egui::Align2::RIGHT_CENTER, right, egui::FontId::proportional(13.5), egui::Color32::from_gray(225));
    }
    ui.add_space(8.0);
}

/// Comment date as in Steam: "18 мая в 18:08", for past years - "2 дек 2025 в 17:12".
fn comment_date(unix: u64) -> String {
    use chrono::{Datelike, Local, TimeZone};
    let months: [&str; 12] = [tr!("янв", "Jan"), tr!("фев", "Feb"), tr!("мар", "Mar"), tr!("апр", "Apr"), tr!("мая", "May"), tr!("июн", "Jun"), tr!("июл", "Jul"), tr!("авг", "Aug"), tr!("сен", "Sep"), tr!("окт", "Oct"), tr!("ноя", "Nov"), tr!("дек", "Dec")];
    let Some(t) = Local.timestamp_opt(unix as i64, 0).single() else { return String::new() };
    let month = months[t.month0() as usize];
    if t.year() == Local::now().year() {
        trf!("{} {month} в {}", "{} {month} at {}", t.day(), t.format("%H:%M"))
    } else {
        trf!("{} {month} {} в {}", "{} {month} {} at {}", t.day(), t.year(), t.format("%H:%M"))
    }
}

/// Comment page numbers: "< 1 2 3 4 5 6 ... 9 >".
fn pager(ui: &mut egui::Ui, current: u32, pages: u32, act: &mut Option<ProfileAct>) {
    if pages <= 1 {
        return;
    }
    // Order "< 1 2 3 ... >"; in a right-to-left layout elements are added in reverse.
    enum Item {
        Prev,
        Num(u32),
        Gap,
        Next,
    }
    let mut items = vec![Item::Prev];
    let mut shown_gap = false;
    for n in 0..pages {
        if n < 6 || n + 1 == pages || n.abs_diff(current) <= 1 {
            items.push(Item::Num(n));
            shown_gap = false;
        } else if !shown_gap {
            items.push(Item::Gap);
            shown_gap = true;
        }
    }
    items.push(Item::Next);
    if ui.layout().prefer_right_to_left() {
        items.reverse();
    }
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        for it in items {
            match it {
                Item::Prev => {
                    if ui.add_enabled(current > 0, egui::Button::new("<").small()).clicked() {
                        *act = Some(ProfileAct::Page(current - 1));
                    }
                }
                Item::Next => {
                    if ui.add_enabled(current + 1 < pages, egui::Button::new(">").small()).clicked() {
                        *act = Some(ProfileAct::Page(current + 1));
                    }
                }
                Item::Gap => {
                    ui.weak("...");
                }
                Item::Num(n) => {
                    let text = egui::RichText::new((n + 1).to_string())
                        .color(if n == current { egui::Color32::WHITE } else { crate::theme::WEAK });
                    if ui.add(egui::Button::new(text).frame(false)).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() && n != current {
                        *act = Some(ProfileAct::Page(n));
                    }
                }
            }
        }
    });
}

/// Profile left column: showcases, recent activity (3 games, as in Steam), comments.
#[allow(clippy::too_many_arguments)]
fn profile_left(
    ui: &mut egui::Ui,
    x: &crate::profile_extra::ProfileExtra,
    page: &crate::profile_extra::PageInfo,
    is_me: bool,
    can_comment: bool,
    my_avatar: Option<&str>,
    sui: &mut SocialUi,
    msg: Option<&String>,
    owner: u64,
    act: &mut Option<ProfileAct>,
) {
    // Showcases.
    for s in &x.showcases {
        section_bar(ui, &s.title, "");
        if !s.images.is_empty() {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
                for (img, href) in &s.images {
                    let r = ui.add(
                        egui::Image::new(crate::richtext::ugc_small(img, 400))
                            .fit_to_exact_size(egui::vec2(120.0, 72.0))
                            .sense(egui::Sense::click()),
                    );
                    if let Some(h) = href {
                        if r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                            *act = Some(ProfileAct::Url(h.clone()));
                        }
                    }
                }
            });
        }
        // Stats, as in Steam: a large number with a caption under it.
        if !s.stats.is_empty() {
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 26.0;
                for (value, label) in &s.stats {
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        ui.label(egui::RichText::new(value).size(22.0).color(egui::Color32::WHITE));
                        ui.label(egui::RichText::new(label).size(12.0).color(crate::theme::WEAK));
                    });
                }
            });
        }
        if !s.text.is_empty() {
            ui.add_space(2.0);
            ui.add(egui::Label::new(egui::RichText::new(crate::richtext::fix(ui, &s.text)).size(13.0).color(crate::theme::WEAK)).wrap());
        }
        ui.add_space(14.0);
    }

    // Recent activity - as on the Steam page (3 games, hours and last played on the right).
    if !page.recent.is_empty() {
        section_bar(ui, tr!("Недавняя активность", "Recent activity"), &page.recent_total);
        for g in &page.recent {
            let row = egui::Frame::none().fill(egui::Color32::from_rgba_unmultiplied(0, 0, 0, 70)).inner_margin(egui::Margin::same(8.0)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    let (ir, _) = ui.allocate_exact_size(egui::vec2(184.0, 69.0), egui::Sense::hover());
                    ui.painter().rect_filled(ir, 2.0, crate::theme::CARD());
                    if !g.capsule.is_empty() {
                        egui::Image::new(g.capsule.as_str()).paint_at(ui, ir);
                    }
                    ui.add_space(6.0);
                    ui.vertical(|ui| {
                        ui.label(egui::RichText::new(crate::richtext::fix(ui, &g.name)).size(15.0).color(egui::Color32::WHITE));
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Max), |ui| {
                        ui.vertical(|ui| {
                            for d in &g.details {
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                                    ui.label(egui::RichText::new(d).size(12.5).color(crate::theme::WEAK));
                                });
                            }
                        });
                    });
                });
            });
            let resp = ui.interact(row.response.rect, ui.id().with(("recent", g.appid)), egui::Sense::click());
            if resp.hovered() {
                ui.painter().rect_stroke(row.response.rect, 2.0, egui::Stroke::new(1.0_f32, crate::theme::ACCENT()));
            }
            if g.appid != 0 && resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tr!("Страница в магазине", "Store page")).clicked() {
                *act = Some(ProfileAct::Store(g.appid));
            }
            ui.add_space(6.0);
        }
        ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let base = format!("https://steamcommunity.com/profiles/{owner}");
                if ui.link(tr!("Обзоры", "Reviews")).clicked() {
                    *act = Some(ProfileAct::Url(format!("{base}/recommended/")));
                }
                ui.weak("|");
                if ui.link(tr!("Список желаемого", "Wishlist")).clicked() {
                    *act = Some(if is_me { ProfileAct::MyWishlist } else { ProfileAct::Wishlist });
                }
                ui.weak("|");
                if ui.link(tr!("Все недавно запущенные", "All recently played")).clicked() {
                    *act = Some(if is_me { ProfileAct::Recent } else { ProfileAct::Url(format!("{base}/games/?tab=recent")) });
                }
            });
        });
        ui.add_space(14.0);
    }

    // Comments - paged, as in Steam.
    let pages = x.comments_total.div_ceil(10);
    let all = trf!("Все комментарии ({})", "All comments ({})", x.comments_total);
    section_bar(ui, tr!("Комментарии", "Comments"), &all);
    ui.horizontal(|ui| {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.scope(|ui| pager(ui, sui.comment_page, pages, act));
        });
    });
    if can_comment {
        ui.horizontal(|ui| {
            let (ar, _) = ui.allocate_exact_size(egui::vec2(32.0, 32.0), egui::Sense::hover());
            match my_avatar {
                Some(a) => {
                    egui::Image::new(a).rounding(2.0).paint_at(ui, ar);
                }
                None => {
                    ui.painter().rect_filled(ar, 2.0, crate::theme::CARD());
                }
            }
            ui.add(egui::TextEdit::singleline(&mut sui.comment_draft).hint_text(tr!("Оставить комментарий", "Leave a comment")).desired_width(ui.available_width() - 100.0));
            if ui.add_enabled(!sui.comment_draft.trim().is_empty() && crate::exp::on(), egui::Button::new(tr!("Отправить", "Send"))).on_disabled_hover_text(crate::exp::HINT()).clicked() {
                *act = Some(ProfileAct::Post(sui.comment_draft.trim().to_string()));
            }
        });
        if let Some(m) = msg {
            ui.weak(m);
        }
        ui.add_space(8.0);
    }
    for c in &x.comments {
        // Comment row: whether it is hovered - by its position from the previous frame (ignoring layers,
        // otherwise the trash icon "stole" the hover from the row and vanished before the click).
        let row_id = ui.id().with(("comment_row", &c.id));
        let hovered = ui
            .ctx()
            .data(|d| d.get_temp::<egui::Rect>(row_id))
            .zip(ui.input(|i| i.pointer.hover_pos()))
            .is_some_and(|(r, p)| r.contains(p));
        let confirm = sui.confirm_delete.as_deref() == Some(c.id.as_str());
        let row = ui.horizontal_top(|ui| {
            // Avatar; the avatar frame (a Steam item) on top, slightly larger, as in Steam.
            let (ar, _) = ui.allocate_exact_size(egui::vec2(40.0, 40.0), egui::Sense::hover());
            if !c.avatar.is_empty() {
                egui::Image::new(c.avatar.as_str()).rounding(2.0).paint_at(ui, ar);
            } else {
                ui.painter().rect_filled(ar, 2.0, crate::theme::CARD());
            }
            if !c.frame.is_empty() {
                egui::Image::new(c.frame.as_str()).paint_at(ui, ar.expand(ar.width() * 0.11));
            }
            ui.vertical(|ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 1.0;
                ui.horizontal(|ui| {
                    if ui.link(egui::RichText::new(crate::richtext::fix(ui, &c.author)).color(egui::Color32::WHITE).strong()).clicked()
                        && !c.author_url.is_empty()
                    {
                        *act = Some(ProfileAct::Url(c.author_url.clone()));
                    }
                    // Delete - a trash icon on the right on hover, as in Steam.
                    if c.can_delete && !c.id.is_empty() && (hovered || confirm) {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if confirm {
                                if ui.small_button(tr!("Нет", "No")).clicked() {
                                    sui.confirm_delete = None;
                                }
                                if ui
                                    .small_button(egui::RichText::new(tr!("Удалить навсегда", "Delete forever")).color(crate::theme::ERROR))
                                    .clicked()
                                {
                                    *act = Some(ProfileAct::Delete(c.id.clone()));
                                }
                            } else if crate::exp::on() && trash_button(ui)
                                .on_hover_text(if is_me { tr!("Удалить комментарий из своего профиля", "Delete the comment from your profile") } else { tr!("Удалить свой комментарий", "Delete your comment") })
                                .clicked()
                            {
                                sui.confirm_delete = Some(c.id.clone());
                            }
                        });
                    }
                });
                if c.time > 0 {
                    ui.label(egui::RichText::new(comment_date(c.time)).size(12.0).color(crate::theme::WEAK));
                }
                ui.add(egui::Label::new(crate::richtext::fix(ui, &c.text)).wrap());
            });
        });
        ui.ctx().data_mut(|d| d.insert_temp(row_id, row.response.rect));
        ui.add_space(10.0);
    }
    ui.horizontal(|ui| {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.scope(|ui| pager(ui, sui.comment_page, pages, act));
        });
    });
}

/// Profile right column: status, counters (with award and badge images), friends.
fn profile_right(
    ui: &mut egui::Ui,
    p: &aurelia::steam_client::UserProfile,
    extra: Option<&crate::profile_extra::ProfileExtra>,
    page: &crate::profile_extra::PageInfo,
    id: u64,
    act: &mut Option<ProfileAct>,
) {
    let (status, color) = match (p.persona_state, &p.game_name) {
        (_, Some(g)) if !g.is_empty() => (trf!("В игре\n{g}", "In game\n{g}"), crate::theme::IN_GAME),
        (Some(0) | None, _) => (tr!("Не в сети", "Offline").to_string(), egui::Color32::GRAY),
        _ => (tr!("В сети", "Online").to_string(), crate::theme::ONLINE),
    };
    ui.label(egui::RichText::new(status).size(22.0).color(color));
    ui.add_space(12.0);
    let counts = extra.map(|x| x.counts.clone()).unwrap_or_default();
    for (label, total, href) in counts.into_iter().filter(|(_, t, href)| !t.is_empty() || count_section(href) == "inventory") {
        let resp = ui
            // A fixed-height row: otherwise a bottom-aligned layout stretched over the whole
            // remaining column height and pushed the rest below the comments.
            .allocate_ui_with_layout(egui::vec2(ui.available_width(), 26.0), egui::Layout::left_to_right(egui::Align::Max), |ui| {
                // As in Steam: a caption, then after a small gap the number - larger and greyer, bottom-aligned.
                ui.spacing_mut().item_spacing.x = 7.0;
                let l = ui.add(egui::Label::new(egui::RichText::new(&label).size(15.0).color(egui::Color32::from_gray(215))).sense(egui::Sense::click()));
                if !total.is_empty() {
                    ui.add(egui::Label::new(egui::RichText::new(&total).size(20.0).color(crate::theme::WEAK)).selectable(false));
                }
                l
            })
            .inner
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        if resp.clicked() {
            *act = Some(ProfileAct::Count(href.clone()));
        }
        // Images under a counter: profile awards and badges.
        let icons: &[String] = match count_section(&href) {
            "awards" => &page.awards,
            "badges" => &page.badges,
            _ => &[],
        };
        if !icons.is_empty() {
            ui.horizontal_wrapped(|ui| {
                for i in icons.iter().take(4) {
                    ui.add(egui::Image::new(i.as_str()).fit_to_exact_size(egui::vec2(48.0, 48.0)));
                }
            });
        }
        ui.add_space(6.0);
    }
    // Friends with levels, as in Steam's right column.
    if !page.friends.is_empty() {
        ui.add_space(6.0);
        for f in &page.friends {
            let row = ui.horizontal(|ui| {
                let (ar, _) = ui.allocate_exact_size(egui::vec2(32.0, 32.0), egui::Sense::hover());
                if !f.avatar.is_empty() {
                    egui::Image::new(f.avatar.as_str()).rounding(2.0).paint_at(ui, ar);
                }
                let c = if f.in_game {
                    crate::theme::IN_GAME
                } else if f.online {
                    crate::theme::ONLINE
                } else {
                    egui::Color32::from_gray(110)
                };
                ui.painter().rect_stroke(ar.expand(1.0), 2.0, egui::Stroke::new(1.5_f32, c));
                ui.vertical(|ui| {
                    ui.set_width(ui.available_width() - 34.0);
                    ui.spacing_mut().item_spacing.y = 0.0;
                    ui.add(egui::Label::new(egui::RichText::new(crate::richtext::fix(ui, &f.name)).size(13.0).color(c)).truncate());
                    ui.add(egui::Label::new(egui::RichText::new(&f.status).size(11.0).color(crate::theme::WEAK)).truncate());
                });
                if let Some(l) = f.level {
                    crate::profile_extra::level_badge_sized(ui, l, 28.0);
                }
            });
            let resp = ui.interact(row.response.rect, ui.id().with(("pfriend", f.steamid)), egui::Sense::click());
            if f.steamid != 0 && resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tr!("Профиль", "Profile")).clicked() {
                *act = Some(ProfileAct::Profile(f.steamid));
            }
            ui.add_space(4.0);
        }
    }
    if let Some(x) = extra {
        if !x.groups.is_empty() {
            ui.add_space(8.0);
            ui.label(egui::RichText::new(trf!("Группы  {}", "Groups  {}", x.groups.len())).size(15.0).color(egui::Color32::from_gray(225)));
            for g in x.groups.iter().take(6) {
                let l = ui.link(egui::RichText::new(crate::richtext::fix(ui, &g.name)).size(12.5));
                let l = if g.members > 0 { l.on_hover_text(trf!("участников: {}", "members: {}", crate::store::group_digits(g.members))) } else { l };
                if l.clicked() && !g.url.is_empty() {
                    *act = Some(ProfileAct::Group(g.url.clone()));
                }
            }
        }
    }
    ui.add_space(10.0);
    if let Some(c) = p.created {
        ui.weak(trf!("В Steam с {}", "On Steam since {}", fmt_date(c)));
    }
    ui.weak(trf!("Код друга: {}", "Friend code: {}", id.saturating_sub(social::STEAMID64_BASE)));
}

/// Trash icon (drawn with lines, as in Steam): the comment delete button.
fn trash_button(ui: &mut egui::Ui) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(egui::vec2(20.0, 20.0), egui::Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let c = if resp.hovered() { crate::theme::ERROR } else { crate::theme::WEAK };
    let s = egui::Stroke::new(1.4_f32, c);
    let p = ui.painter();
    let m = r.center();
    // Lid with a handle.
    p.line_segment([m + egui::vec2(-6.0, -4.5), m + egui::vec2(6.0, -4.5)], s);
    p.line_segment([m + egui::vec2(-2.0, -6.5), m + egui::vec2(2.0, -6.5)], s);
    // Bin.
    let body = [m + egui::vec2(-4.5, -3.0), m + egui::vec2(-3.5, 6.5), m + egui::vec2(3.5, 6.5), m + egui::vec2(4.5, -3.0)];
    p.add(egui::Shape::line(body.to_vec(), s));
    p.line_segment([m + egui::vec2(-1.3, -1.0), m + egui::vec2(-1.1, 4.5)], s);
    p.line_segment([m + egui::vec2(1.3, -1.0), m + egui::vec2(1.1, 4.5)], s);
    resp
}

impl LauncherApp {
    /// "Add friend": profiles found by name, with "Add" (and "Show more").
    fn user_search_results(&mut self, ui: &mut egui::Ui, net: &NetState) {
        let Some(text) = self.social_ui.add_search.clone() else { return };
        ui.separator();
        let Some((t, page, res)) = net.user_search.as_ref().filter(|s| s.0 == text) else {
            crate::spin::spinner(ui);
            return;
        };
        let (list, total) = match res {
            Ok(r) => r,
            Err(e) => {
                ui.label(e);
                return;
            }
        };
        ui.weak(trf!("Найдено профилей: {total}", "Profiles found: {total}"));
        let mut more = false;
        egui::ScrollArea::vertical().max_height(220.0).id_salt("user_search").show(ui, |ui| {
            for u in list {
                ui.horizontal(|ui| {
                    if !u.avatar.is_empty() {
                        ui.add(egui::Image::new(u.avatar.as_str()).fit_to_exact_size(egui::vec2(32.0, 32.0)));
                    }
                    ui.vertical(|ui| {
                        ui.strong(crate::richtext::fix(ui, &u.name));
                        if !u.details.is_empty() {
                            ui.weak(crate::richtext::fix(ui, &u.details.replace('\n', " · ")));
                        }
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let rel = net.roster.read().unwrap().get(&u.steamid).map(|f| f.relationship);
                        if Some(u.steamid) == net.my_id {
                            ui.weak(tr!("это вы", "that is you"));
                        } else if rel == Some(3) {
                            ui.weak(tr!("уже в друзьях", "already a friend"));
                        } else if rel == Some(4) {
                            ui.weak(tr!("заявка отправлена", "request sent"));
                        } else if ui.button(tr!("Добавить", "Add")).clicked() {
                            let _ = self.tx.send(Cmd::Social(SocialCmd::AddFriend(u.steamid)));
                        }
                        if ui.small_button(tr!("Профиль", "Profile")).clicked() {
                            self.open_profile(u.steamid, net);
                        }
                    });
                });
            }
            if list.len() < *total as usize && !list.is_empty() {
                more = ui.button(tr!("Показать еще", "Show more")).clicked();
            }
        });
        // Each page is asked once, however many times the button is pressed.
        let key = egui::Id::new(("user_search_page", t));
        if more && ui.data(|d| d.get_temp::<u32>(key)) != Some(page + 1) {
            ui.data_mut(|d| d.insert_temp(key, page + 1));
            let _ = self.tx.send(Cmd::Social(SocialCmd::SearchUsers { text: t.clone(), page: page + 1 }));
        }
    }

    /// "Your Quick Invite link": a link that adds you as a friend once, valid 30 days (as Steam's).
    fn invite_link_block(&mut self, ui: &mut egui::Ui, net: &NetState) {
        ui.separator();
        ui.strong(tr!("Ваша ссылка-приглашение", "Your Quick Invite link"));
        ui.weak(tr!(
            "Отправьте ссылку человеку: открыв ее, он сразу станет вашим другом. Работает один раз и 30 дней.",
            "Send the link to someone: opening it makes them your friend right away. Works once, for 30 days."
        ));
        match &net.invite_link {
            None => {
                if ui.button(tr!("Получить ссылку", "Get the link")).clicked() {
                    let _ = self.tx.send(Cmd::Social(SocialCmd::InviteLink { new: false }));
                }
            }
            Some(Err(e)) => {
                ui.label(e);
                if ui.button(tr!("Еще раз", "Try again")).clicked() {
                    let _ = self.tx.send(Cmd::Social(SocialCmd::InviteLink { new: false }));
                }
            }
            Some(Ok((link, _expires))) => {
                ui.horizontal(|ui| {
                    ui.add(egui::Label::new(egui::RichText::new(link).monospace()).truncate());
                    if ui.button(tr!("Копировать", "Copy")).clicked() {
                        ui.ctx().copy_text(link.clone());
                    }
                    if ui.small_button(tr!("Новая", "New")).on_hover_text(tr!("Сделать новую ссылку", "Make a new link")).clicked() {
                        let _ = self.tx.send(Cmd::Social(SocialCmd::InviteLink { new: true }));
                    }
                });
            }
        }
    }
}
