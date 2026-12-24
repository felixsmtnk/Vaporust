//! The friends panel on the right, as the Steam friends list, and opening a chat.

use crate::util::{Locked as _, Shared as _};
use crate::*;

impl LauncherApp {
    pub(crate) fn friends_panel(&mut self, ui: &mut egui::Ui, net: &NetState) {
        // Friend list snapshot: (id, name, status, game, unread).
        let mut unknown_apps: Vec<u32> = Vec::new();
        let mut list: Vec<(u64, String, u32, Option<String>, u32)> = {
            let roster = net.roster.reading();
            roster
                .values()
                // 3 = friend (EFriendRelationship); Steam groups (account type 7) are in the same list - we hide them.
                .filter(|f| f.relationship == 3 && (f.steam_id >> 52) & 0xF == 1)
                .map(|f| {
                    // Game name: from Steam, from our library, from already resolved ones, otherwise the id.
                    let game = net.friend_game(f);
                    if game.is_some() && net.friend_game_name(f).is_none() {
                        unknown_apps.extend(f.game_app_id);
                    }
                    // Own nickname for the friend (set in Steam) comes first, the Steam name in parentheses, as in Steam.
                    // The name has not arrived yet (Steam sends it a bit later for offline friends) - do not show the id.
                    let persona = f.persona_name.clone().filter(|n| !n.is_empty()).unwrap_or_else(|| tr!("загружается...", "loading...").into());
                    let shown = match &f.nickname {
                        Some(n) => format!("{n} ({persona})"),
                        None => persona,
                    };
                    // Detailed in-game status (map, score), if the game reports it.
                    let game = match (game, &f.rich_status) {
                        (Some(g), Some(rs)) => Some(format!("{g} · {rs}")),
                        (g, _) => g,
                    };
                    (
                        f.steam_id,
                        shown,
                        f.persona_state.unwrap_or(0),
                        game,
                        net.chats.get(&f.steam_id).map_or(0, |c| c.unread),
                    )
                })
                .collect()
        };
        if crate::tour::SAMPLE_GAMES.load(std::sync::atomic::Ordering::Relaxed) {
            let games = ["Dota 2", "Counter-Strike 2 · Mirage [ 7 : 5 ]", "Portal 2", "A game with a really long name · A long status that does not fit either"];
            for (f, g) in list.iter_mut().zip(games) {
                (f.2, f.3) = (1, Some(g.to_string()));
            }
        }
        // Unknown names are requested once.
        unknown_apps.retain(|a| self.requested_apps.insert(*a));
        if !unknown_apps.is_empty() {
            let _ = self.tx.send(Cmd::ResolveApps(unknown_apps));
        }
        let online = list.iter().filter(|f| f.2 != 0).count();
        // Order: with new messages, in game, online, offline; within each - by name.
        let rank = |f: &(u64, String, u32, Option<String>, u32)| {
            if f.4 > 0 {
                0
            } else if f.3.is_some() {
                1
            } else if f.2 != 0 {
                2
            } else {
                3
            }
        };
        // Favorites on top (after friends with new messages).
        let favs = self.settings.fav_friends.clone();
        list.sort_by(|a, b| {
            let fa = a.4 == 0 && favs.contains(&a.0);
            let fb = b.4 == 0 && favs.contains(&b.0);
            (a.4 == 0).cmp(&(b.4 == 0)).then(fb.cmp(&fa)).then(rank(a).cmp(&rank(b))).then(a.1.to_lowercase().cmp(&b.1.to_lowercase()))
        });
        // Avatars (hash from the friend status): avatars.fastly.steamstatic.com/<hash>.jpg - 32x32.
        let avatars: HashMap<u64, String> = net
            .roster
            .reading()
            .values()
            .filter_map(|f| f.avatar_hash.as_ref().map(|h| (f.steam_id, format!("https://avatars.fastly.steamstatic.com/{h}.jpg"))))
            .collect();
        let notes = self.settings.friend_notes.clone();

        // Header with the menu, friend requests.
        self.friends_header(ui, net);
        // Offline in the friends network: as in Steam, no list until you come back.
        if self.settings.persona == 0 {
            ui.add_space(20.0);
            ui.vertical_centered(|ui| {
                ui.label(egui::RichText::new(tr!("Вы не в сети", "You are offline")).font(theme::semibold(15.0)).color(egui::Color32::WHITE));
                ui.label(egui::RichText::new(tr!("Друзья видят вас не в сети, сообщения не приходят.", "Friends see you as offline, messages do not arrive.")).size(12.0).color(theme::WEAK));
                ui.add_space(8.0);
                if theme::accent_button(ui, tr!("Войти в сеть", "Go online")).clicked() {
                    self.settings.persona = 1;
                    let _ = self.tx.send(Cmd::SetPersona(1));
                }
            });
            return;
        }
        if list.is_empty() {
            ui.horizontal(|ui| {
                crate::spin::spinner(ui);
                ui.weak(tr!("Загружаю список...", "Loading the list..."));
            });
            return;
        }
        // The "FRIENDS" bar, as in the Steam friends list: a darker strip with the count and the search.
        ui.add_space(4.0);
        egui::Frame::none().fill(egui::Color32::from_rgb(44, 49, 57)).inner_margin(egui::Margin::symmetric(8.0, 4.0)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let mut job = theme::spaced(&tr!("Друзья", "Friends").to_uppercase(), theme::semibold(11.5), theme::TEXT2, 1.0);
                job.append(&format!("  {online} / {}", list.len()), 0.0, egui::TextFormat { font_id: egui::FontId::proportional(11.0), color: theme::DIM, ..Default::default() });
                ui.add(egui::Label::new(job).selectable(false));
                // "Add a friend", as the icon in the same bar of Steam.
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if small_icon(ui, theme::icon_plus).on_hover_text(tr!("Добавить друга", "Add a friend")).clicked() {
                        self.open_add_friend();
                    }
                });
            });
            ui.add_space(3.0);
            let w = ui.available_width();
            theme::search_field(ui, &mut self.friend_filter, tr!("Поиск друзей", "Search friends"), w);
        });
        ui.add_space(4.0);
        let filter = self.friend_filter.to_lowercase();
        let mut open = None;
        let mut friend_act = None;
        // Groups, as in Steam: favorites, in game, online, offline (collapsible).
        let group_of = |f: &(u64, String, u32, Option<String>, u32)| -> u8 {
            if favs.contains(&f.0) {
                3
            } else if f.2 == 0 {
                2
            } else if f.3.is_some() {
                0
            } else {
                1
            }
        };
        let mut toggle_group: Option<u8> = None;
        // "GROUP CHATS" at the bottom, as in the Steam friends list.
        let full = ui.available_rect_before_wrap();
        let foot = full.with_min_y(full.bottom() - 30.0);
        let groups_new = {
            let resp = ui.interact(foot, ui.id().with("group_chats"), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            ui.painter().rect_filled(foot, 2.0, if resp.hovered() { theme::BUTTON() } else { egui::Color32::from_rgb(44, 49, 57) });
            theme::icon_chat(ui.painter(), egui::Rect::from_center_size(foot.left_center() + egui::vec2(16.0, 0.0), egui::vec2(13.0, 13.0)), theme::TEXT2);
            let g = ui.painter().layout_job(theme::spaced(&tr!("Групповые чаты", "Group chats").to_uppercase(), theme::semibold(11.5), theme::TEXT2, 1.0));
            ui.painter().galley(egui::pos2(foot.left() + 30.0, foot.center().y - g.size().y / 2.0), g, theme::TEXT2);
            let mut new = false;
            ui.allocate_new_ui(egui::UiBuilder::new().max_rect(foot.shrink2(egui::vec2(8.0, 0.0))).layout(egui::Layout::right_to_left(egui::Align::Center)), |ui| {
                new = small_icon(ui, theme::icon_plus).on_hover_text(tr!("Создать групповой чат", "Create a group chat")).clicked();
            });
            (resp.clicked() && !new, new)
        };
        let list_rect = full.with_max_y(foot.top() - 4.0);
        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(list_rect), |ui| {
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            for (gid, gname) in [(3u8, tr!("Избранные", "Favorites")), (0, tr!("В игре", "In-Game")), (1, tr!("Друзья в сети", "Online Friends")), (2, tr!("Не в сети", "Offline"))] {
            let members: Vec<&(u64, String, u32, Option<String>, u32)> = list
                .iter()
                .filter(|f| group_of(f) == gid)
                .filter(|f| {
                    let note = notes.get(&f.0).map(|n| n.to_lowercase()).unwrap_or_default();
                    filter.is_empty() || f.1.to_lowercase().contains(&filter) || note.contains(&filter)
                })
                .collect();
            if members.is_empty() {
                continue;
            }
            // Group header: a click collapses it (all groups are expanded while searching).
            let closed = filter.is_empty() && self.settings.friend_groups_closed.contains(&gid);
            let head = ui
                .horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(egui::vec2(10.0, 14.0), egui::Sense::hover());
                    let c = r.center();
                    let pts = if closed {
                        vec![c + egui::vec2(-2.5, -4.0), c + egui::vec2(3.0, 0.0), c + egui::vec2(-2.5, 4.0)]
                    } else {
                        vec![c + egui::vec2(-4.0, -2.0), c + egui::vec2(4.0, -2.0), c + egui::vec2(0.0, 3.0)]
                    };
                    ui.painter().add(egui::Shape::convex_polygon(pts, theme::WEAK, egui::Stroke::NONE));
                    let mut job = egui::text::LayoutJob::default();
                    job.append(gname, 0.0, egui::TextFormat { font_id: egui::FontId::proportional(12.5), color: theme::TEXT2, ..Default::default() });
                    job.append(&format!("  ({})", members.len()), 0.0, egui::TextFormat { font_id: egui::FontId::proportional(11.5), color: theme::DIM, ..Default::default() });
                    ui.add(egui::Label::new(job).selectable(false));
                })
                .response;
            let head = ui.interact(head.rect, ui.id().with(("friend_group", gid)), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            if head.clicked() {
                toggle_group = Some(gid);
            }
            ui.add_space(2.0);
            if closed {
                ui.add_space(4.0);
                continue;
            }
            if gid == 3 {
                ui.scope(|ui| favorites(ui, &members, &avatars, &mut open, &mut friend_act, net));
                ui.add_space(6.0);
                continue;
            }
            let compact = self.settings.friends_compact;
            for &(id, name, state, game, unread) in members.iter().map(|f| (&f.0, &f.1, &f.2, &f.3, &f.4)).collect::<Vec<_>>().iter() {
                let note = notes.get(id).cloned().unwrap_or_default();
                let (color, status) = match (state, game) {
                    (_, Some(g)) => (theme::IN_GAME, g.clone()),
                    (0, _) => (theme::OFFLINE, tr!("не в сети", "Offline").into()),
                    (1, _) => (theme::ONLINE, tr!("в сети", "Online").into()),
                    (2, _) => (crate::theme::ERROR, tr!("не беспокоить", "do not disturb").into()),
                    (3 | 4, _) => (egui::Color32::from_rgb(110, 140, 170), tr!("отошел", "away").into()),
                    _ => (theme::ONLINE, tr!("в сети", "Online").into()),
                };
                let mut title = egui::RichText::new(crate::richtext::fix(ui, name)).size(13.0).color(if *state == 0 { theme::OFFLINE } else { color });
                if *unread > 0 {
                    title = title.strong();
                }
                // "Game · map": the game on its own line, the rest under it.
                let (line, detail) = match status.split_once(" · ") {
                    Some((g, d)) if game.is_some() => (g.to_string(), Some(d.to_string())),
                    _ => (status.clone(), None),
                };
                // The whole row (avatar, name, status) is one button across the panel width.
                let block = ui
                    .horizontal(|ui| {
                    // Avatar with a status-colored border, as in Steam.
                    let side = if compact { 20.0 } else { 32.0 };
                    let (ar, _) = ui.allocate_exact_size(egui::vec2(side, side), egui::Sense::hover());
                    crate::looks::face(ui, ar, *id, avatars.get(id).map_or("", |u| u.as_str()));
                    ui.painter().rect_stroke(ar.expand(1.0), 2.0, egui::Stroke::new(1.5_f32, if *state == 0 { egui::Color32::from_gray(90) } else { color }));
                    if compact {
                        // One line: the name, then the game or the status in what is left of the width.
                        if *unread > 0 {
                            ui.colored_label(egui::Color32::from_rgb(240, 200, 80), format!("● {unread}"));
                        }
                        let room = ui.available_width();
                        ui.scope(|ui| {
                            ui.set_max_width(if *state == 0 { room } else { room * 0.6 });
                            ui.add(egui::Label::new(title).truncate());
                        });
                        if *state != 0 {
                            ui.add(egui::Label::new(egui::RichText::new(&line).size(11.5).color(color.gamma_multiply(0.75))).truncate());
                        }
                        return;
                    }
                    crate::looks::frame(ui, ar, *id);
                    ui.vertical(|ui| {
                        // Name and status stand close together, as one block beside the picture; a friend
                        // in a game has a third line with what the game reports (map, score).
                        ui.spacing_mut().item_spacing.y = 0.0;
                        ui.spacing_mut().interact_size.y = 0.0;
                        if detail.is_none() && note.is_empty() {
                            ui.add_space(1.0);
                        }
                        ui.horizontal(|ui| {
                            ui.add(egui::Label::new(title).truncate());
                            if *unread > 0 {
                                ui.colored_label(egui::Color32::from_rgb(240, 200, 80), format!("● {unread}"));
                            }
                        });
                        ui.add(egui::Label::new(egui::RichText::new(&line).size(11.5).color(color)).truncate());
                        if let Some(d) = &detail {
                            ui.add(egui::Label::new(egui::RichText::new(d).size(11.0).color(color.gamma_multiply(0.75))).truncate());
                        }
                        if !note.is_empty() {
                            ui.label(egui::RichText::new(&note).small().italics().weak());
                        }
                    });
                    })
                    .response;
                let rect = egui::Rect::from_min_max(
                    egui::pos2(ui.max_rect().left(), block.rect.top() - 2.0),
                    egui::pos2(ui.max_rect().right(), block.rect.bottom() + 2.0),
                );
                let resp = ui
                    .interact(rect, ui.id().with(("friend", *id)), egui::Sense::click())
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                mini_profile(ui, &resp, net, *id, name, avatars.get(id).map_or("", |u| u.as_str()), &status, if *state == 0 { theme::WEAK } else { color }, &note);
                if resp.hovered() {
                    ui.painter().rect_filled(
                        rect,
                        3.0,
                        egui::Color32::from_rgba_premultiplied(18, 18, 18, 18),
                    );
                }
                if resp.clicked() {
                    open = Some((*id, name.clone()));
                }
                // Right click: profile, message, remove from friends.
                socialwin::friend_menu(&resp, *id, name, favs.contains(id), net, &mut friend_act);
                ui.add_space(if compact { 0.0 } else { 4.0 });
            }
            ui.add_space(4.0);
            }
        });
        });
        if groups_new.0 {
            self.open_groups();
        } else if groups_new.1 {
            self.net.locked().action_msg = None;
            self.social_ui.group_create = Some((String::new(), Default::default()));
        }
        if let Some(g) = toggle_group {
            if !self.settings.friend_groups_closed.remove(&g) {
                self.settings.friend_groups_closed.insert(g);
            }
        }
        let ctx = ui.ctx().clone();
        if let Some((id, name)) = open {
            self.open_chat(&ctx, id, name, net);
        }
        if let Some(a) = friend_act {
            self.friend_action(a, net, &ctx);
        }
    }

    pub(crate) fn open_chat(&mut self, ctx: &egui::Context, id: u64, name: String, net: &NetState) {
        if !net.chats.get(&id).is_some_and(|c| c.history_loaded) {
            let _ = self.tx.send(Cmd::OpenChat(id));
        }
        // The same friend - just keep the window; another one - switch the window to them.
        // The window is already open - a new conversation opens as a tab (as in Steam).
        let mut chat = self.chat.locked();
        match chat.as_mut() {
            Some(c) => c.switch_to(id, name),
            None => *chat = Some(chatwin::ChatWin::new(id, name)),
        }
        drop(chat);
        // If the chat window is already open, bring it to the front (a command to a nonexistent window
        // would create an empty "egui window").
        if notify::chat_window_open() {
            ctx.send_viewport_cmd_to(chatwin::viewport_id(), egui::ViewportCommand::Focus);
        }
    }
    /// Whether the friends list is in its own window now: by the setting or called by the hot key.
    pub(crate) fn friends_window_shown(&self, net: &NetState) -> bool {
        net.account.is_some() && !self.settings.games_only && (crate::overlay::open() || (self.settings.friends_window && self.show_friends))
    }

    /// The friends list as a separate window (setting), as the Steam friends list.
    pub(crate) fn friends_window(&mut self, ctx: &egui::Context, net: &NetState) {
        if !self.friends_window_shown(net) {
            return;
        }
        let over = crate::overlay::open();
        // "Friends & Chat" in one window (as Steam): the open chat on the left, the list on the right.
        let docked = (self.settings.chat_docked || over) && self.chat.locked().is_some();
        let builder = egui::ViewportBuilder::default()
            .with_title(if self.settings.chat_docked { tr!("Друзья и чат - Vaporust", "Friends & Chat - Vaporust") } else { tr!("Друзья - Vaporust", "Friends - Vaporust") })
            .with_inner_size([300.0, 620.0])
            .with_min_inner_size([240.0, 360.0])
            .with_icon(crate::icons::icon(crate::icons::Kind::Chat))
            .with_decorations(crate::winframe::system())
            .with_window_level(if over { egui::WindowLevel::AlwaysOnTop } else { egui::WindowLevel::Normal });
        let mut close = false;
        let mut close_chat = false;
        let id = egui::ViewportId::from_hash_of("vaporust_friends");
        // The window widens when a chat opens in it, and narrows back when it closes.
        let key = egui::Id::new("friends_docked_was");
        let was: bool = ctx.data(|d| d.get_temp(key)).unwrap_or(false);
        // Called by the hot key: above the game and with the keyboard.
        let over_key = egui::Id::new("friends_over_was");
        if ctx.data(|d| d.get_temp::<bool>(over_key)).unwrap_or(false) != over {
            ctx.data_mut(|d| d.insert_temp(over_key, over));
            if over {
                ctx.send_viewport_cmd_to(id, egui::ViewportCommand::Focus);
            }
        }
        if was != docked {
            ctx.data_mut(|d| d.insert_temp(key, docked));
            ctx.send_viewport_cmd_to(id, egui::ViewportCommand::InnerSize(if docked { egui::vec2(860.0, 620.0) } else { egui::vec2(300.0, 620.0) }));
        }
        ctx.show_viewport_immediate(id, builder, |ctx, _| {
            crate::winframe::title_bar_auto(ctx);
            let frame = egui::Frame::none().fill(theme::SIDEBAR()).inner_margin(egui::Margin::same(6.0));
            if docked {
                egui::SidePanel::right("docked_friends").resizable(false).exact_width(280.0).frame(frame).show(ctx, |ui| self.friends_panel(ui, net));
                let (chat, shared, tx) = (self.chat.clone(), self.net.clone(), self.tx.clone());
                egui::CentralPanel::default().frame(egui::Frame::none()).show(ctx, |ui| {
                    let mut g = chat.locked();
                    if let Some(win) = g.as_mut() {
                        win.frame(ui, net, &shared, &tx);
                        if win.tabs.is_empty() {
                            close_chat = true;
                        }
                    }
                });
            } else {
                egui::CentralPanel::default().frame(frame).show(ctx, |ui| self.friends_panel(ui, net));
            }
            if ctx.input(|i| i.viewport().close_requested()) || (over && theme::esc(ctx)) {
                close = true;
            }
        });
        if close_chat {
            *self.chat.locked() = None;
            crate::notify::set_open_chat(0);
        }
        if close && over {
            crate::overlay::close();
        } else if close {
            self.show_friends = false;
            if docked {
                // The chat is a part of this window: it closes too, not moves into its own.
                *self.chat.locked() = None;
                crate::notify::set_open_chat(0);
            }
        }
    }
}

/// A small icon in the bars of the list.
fn small_icon(ui: &mut egui::Ui, icon: theme::Icon) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(egui::vec2(20.0, 20.0), egui::Sense::click());
    icon(ui.painter(), r.shrink(5.0), if resp.hovered() { egui::Color32::WHITE } else { theme::TEXT2 });
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// The mini profile beside a friend the mouse rests on.
#[allow(clippy::too_many_arguments)]
fn mini_profile(ui: &egui::Ui, resp: &egui::Response, net: &NetState, id: u64, name: &str, avatar: &str, status: &str, color: egui::Color32, note: &str) {
    let key = egui::Id::new("mini_profile_since");
    let now = ui.input(|i| i.time);
    if !resp.hovered() || resp.context_menu_opened() || ui.input(|i| i.pointer.any_down()) {
        // Left this friend: the next one waits its moment again.
        if ui.data(|d| d.get_temp::<(u64, f64)>(key)).is_some_and(|s| s.0 == id) {
            ui.data_mut(|d| d.remove_temp::<(u64, f64)>(key));
        }
        return;
    }
    let since = match ui.data(|d| d.get_temp::<(u64, f64)>(key)) {
        Some((who, t)) if who == id => t,
        _ => {
            ui.data_mut(|d| d.insert_temp(key, (id, now)));
            now
        }
    };
    const REST: f64 = 0.35;
    if now - since < REST {
        ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(REST - (now - since) + 0.01));
        return;
    }
    let f = net.roster.reading().get(&id).cloned();
    let app = f.as_ref().and_then(|f| f.game_app_id).filter(|a| *a > 0);
    let game = f.as_ref().and_then(|f| net.friend_game(f));
    let rich = f.as_ref().and_then(|f| f.rich_status.clone()).unwrap_or_default();
    let who = crate::looks::Who {
        id,
        name,
        avatar: &avatar.replace(".jpg", "_full.jpg"),
        status: if app.is_some() { tr!("В игре", "In-Game") } else { status },
        color,
        note,
        game: app.zip(game.as_deref()).map(|(a, n)| (a, n, rich.as_str())),
    };
    crate::looks::mini_card(ui.ctx(), resp.rect, &who);
}

/// Favorites: a row of large avatars with names under them, as at the top of the Steam list.
fn favorites(
    ui: &mut egui::Ui,
    list: &[&(u64, String, u32, Option<String>, u32)],
    avatars: &HashMap<u64, String>,
    open: &mut Option<(u64, String)>,
    act: &mut Option<socialwin::FriendAction>,
    net: &NetState,
) {
    let w = ui.available_width();
    let cols = (w / 66.0).floor().max(2.0);
    let cell = w / cols;
    ui.spacing_mut().item_spacing = egui::vec2(0.0, 4.0);
    for row in list.chunks(cols as usize) {
        ui.horizontal(|ui| {
            for (id, name, state, game, unread) in row.iter().map(|f| (f.0, &f.1, f.2, &f.3, f.4)) {
                let (r, resp) = ui.allocate_exact_size(egui::vec2(cell, 68.0), egui::Sense::click());
                let color = if game.is_some() { theme::IN_GAME } else if state == 0 { theme::OFFLINE } else { theme::ONLINE };
                if resp.hovered() {
                    ui.painter().rect_filled(r, 3.0, egui::Color32::from_white_alpha(12));
                }
                let a = egui::Rect::from_center_size(egui::pos2(r.center().x, r.top() + 25.0), egui::vec2(42.0, 42.0));
                crate::looks::face(ui, a, id, &avatars.get(&id).map(|u| u.replace(".jpg", "_medium.jpg")).unwrap_or_default());
                ui.painter().rect_stroke(a.expand(1.0), 2.0, egui::Stroke::new(1.5_f32, color));
                crate::looks::frame(ui, a, id);
                if unread > 0 {
                    ui.painter().circle_filled(a.right_top(), 8.0, theme::ERROR);
                    ui.painter().text(a.right_top(), egui::Align2::CENTER_CENTER, unread, egui::FontId::proportional(10.5), egui::Color32::WHITE);
                }
                let mut j = egui::text::LayoutJob::simple_singleline(crate::richtext::fix(ui, name), egui::FontId::proportional(11.0), color);
                j.wrap = egui::text::TextWrapping::truncate_at_width(cell - 6.0);
                let g = ui.painter().layout_job(j);
                ui.painter().galley(egui::pos2(r.center().x - g.size().x / 2.0, r.bottom() - 17.0), g, color);
                let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                let status = match game {
                    Some(g) => g.clone(),
                    None if state == 0 => tr!("Не в сети", "Offline").to_string(),
                    None => tr!("В сети", "Online").to_string(),
                };
                mini_profile(ui, &resp, net, id, name, avatars.get(&id).map_or("", |u| u.as_str()), &status, color, "");
                if resp.clicked() {
                    *open = Some((id, name.clone()));
                }
                socialwin::friend_menu(&resp, id, name, true, net, act);
            }
        });
    }
}
