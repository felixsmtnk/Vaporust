//! Steam "Group chats": groups and their channels on the left, channel messages and input on the right.
//! While the tab is open, the channel refreshes every 4 seconds.

use crate::net::{Cmd, NetState};
use crate::LauncherApp;
use steam::steam_client::GroupMessage;
use eframe::egui;
use std::time::{Duration, Instant};

#[derive(Default)]
pub struct GroupsUi {
    pub open: bool,
    pub asked: bool,
    /// Selected channel: (group, channel).
    pub current: Option<(u64, u64)>,
    /// "Leave the group?" waiting for an answer: (group, name).
    pub leave: Option<(u64, String)>,
    pub draft: String,
    /// The message sent last: it comes back into the field if Steam did not take it.
    pub sent: Option<String>,
    pub polled: Option<Instant>,
    /// Whose names were already requested.
    pub asked_names: std::collections::HashSet<u64>,
    /// Animated stickers of the open channel.
    pub anims: crate::anim::Cache,
}

impl LauncherApp {
    pub(crate) fn open_groups(&mut self) {
        self.close_extras(crate::View::Groups);
        self.groups_ui.open = true;
        self.groups_ui.asked = false;
        self.view = crate::View::Groups;
    }

    /// Name by account number: friends, profiles, otherwise the number (and request the profile).
    fn group_sender(&mut self, account: u32, net: &NetState) -> String {
        let id = crate::social::STEAMID64_BASE + account as u64;
        if Some(id) == net.my_id {
            return tr!("Вы", "You").into();
        }
        if let Some(n) = net.roster.read().unwrap().get(&id).and_then(|f| f.persona_name.clone()) {
            return n;
        }
        if let Some(Ok(p)) = net.profiles.get(&id) {
            if let Some(n) = &p.persona_name {
                return n.clone();
            }
        }
        if self.groups_ui.asked_names.insert(id) {
            let _ = self.tx.send(Cmd::Social(crate::social::SocialCmd::Profile(id)));
        }
        crate::social::unknown_name()
    }

    pub(crate) fn groups_contents(&mut self, ui: &mut egui::Ui, net: &NetState) {
        if !self.groups_ui.asked && net.account.is_some() {
            self.groups_ui.asked = true;
            let _ = self.tx.send(Cmd::ChatGroups);
        }
        let groups = match &net.chat_groups {
            None => {
                crate::spin::spinner(ui);
                return;
            }
            Some(Err(e)) => {
                ui.label(trf!("Не удалось загрузить групповые чаты: {e}", "Could not load group chats: {e}"));
                return;
            }
            Some(Ok(g)) => g.clone(),
        };
        if groups.is_empty() {
            crate::theme::empty(ui, crate::theme::icon_chat, tr!("Групповых чатов нет", "No group chats"), tr!("Соберите друзей в один чат: у него будут свое название и каналы.", "Gather friends in one chat: it has its own name and channels."));
            ui.vertical_centered(|ui| {
                if crate::theme::accent_button(ui, tr!("Создать групповой чат", "Create a group chat")).clicked() {
                    self.net.lock().unwrap().action_msg = None;
                    self.social_ui.group_create = Some((String::new(), Default::default()));
                }
            });
            return;
        }
        // By default - the first channel of the first group.
        if self.groups_ui.current.is_none() {
            self.groups_ui.current = groups.first().map(|g| (g.group_id, // The group's default channel if it is in the list, otherwise the first one (comparing
                // numbers with max chose just the larger number).
                if g.channels.iter().any(|c| c.chat_id == g.default_chat) { g.default_chat } else { g.channels.first().map_or(g.default_chat, |c| c.chat_id) }));
        }
        let (gid, cid) = self.groups_ui.current.unwrap();
        // Refresh the open channel every 4 s (and right away on selection).
        if self.groups_ui.polled.is_none_or(|t| t.elapsed() >= Duration::from_secs(4)) {
            self.groups_ui.polled = Some(Instant::now());
            let _ = self.tx.send(Cmd::GroupMessages { group: gid, chat: cid });
        }
        ui.ctx().request_repaint_after(Duration::from_secs(4));

        egui::SidePanel::left("groups_list").resizable(true).default_width(230.0).frame(egui::Frame::none().fill(crate::theme::SIDEBAR()).inner_margin(egui::Margin::same(8.0))).show_inside(ui, |ui| {
            ui.horizontal(|ui| {
                crate::theme::caps_title(ui, tr!("Групповые чаты", "Group chats"), Some(groups.len()));
            });
            ui.horizontal(|ui| {
                if crate::theme::text_link(ui, tr!("Обновить", "Refresh")).clicked() {
                    let _ = self.tx.send(Cmd::ChatGroups);
                }
                ui.add_space(8.0);
                if crate::theme::text_link(ui, tr!("Создать...", "Create...")).clicked() {
                    self.net.lock().unwrap().action_msg = None;
                    self.social_ui.group_create = Some((String::new(), Default::default()));
                }
            });
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                for g in &groups {
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        if !g.avatar_url.is_empty() {
                            ui.add(egui::Image::new(g.avatar_url.as_str()).fit_to_exact_size(egui::vec2(24.0, 24.0)));
                        }
                        // Group without a name: as in Steam - member names.
                        let title = if g.name.is_empty() {
                            let me = net.my_id.map(|m| m.saturating_sub(crate::social::STEAMID64_BASE) as u32);
                            let names: Vec<String> = g
                                .top_members
                                .iter()
                                .filter(|a| Some(**a) != me)
                                .take(3)
                                .map(|a| self.group_sender(*a, net))
                                .collect();
                            if names.is_empty() { tr!("Групповой чат", "Group chat").to_string() } else { names.join(", ") }
                        } else {
                            g.name.clone()
                        };
                        let name_resp = ui.add(egui::Label::new(egui::RichText::new(crate::richtext::fix(ui, &title)).size(14.0).color(egui::Color32::WHITE)).sense(egui::Sense::click()));
                        // Managing the group, as Steam's group chat menu: an invite link, leaving.
                        name_resp.on_hover_text(tr!("Правый щелчок - меню группы", "Right click - group menu")).context_menu(|ui| {
                            crate::theme::menu_style(ui);
                            if ui.button(tr!("Ссылка-приглашение", "Invite link")).clicked() {
                                let _ = self.tx.send(Cmd::GroupInviteLink(g.group_id));
                                ui.close_menu();
                            }
                            if crate::exp::button(ui, tr!("Покинуть группу...", "Leave the group...")).clicked() {
                                self.groups_ui.leave = Some((g.group_id, title.clone()));
                                ui.close_menu();
                            }
                        });
                    });
                    if let Some((lg, link)) = &net.group_link {
                        if *lg == g.group_id {
                            match link {
                                Ok(l) => {
                                    ui.horizontal(|ui| {
                                        ui.add(egui::Label::new(egui::RichText::new(l).monospace().size(11.0)).truncate());
                                        if ui.small_button(tr!("Копировать", "Copy")).clicked() {
                                            ui.ctx().copy_text(l.clone());
                                        }
                                    });
                                }
                                Err(e) => {
                                    ui.weak(e);
                                }
                            }
                        }
                    }
                    if g.members_online > 0 {
                        ui.label(egui::RichText::new(trf!("в сети: {}", "online: {}", g.members_online)).size(11.5).color(crate::theme::ONLINE));
                    }
                    for c in &g.channels {
                        let sel = (gid, cid) == (g.group_id, c.chat_id);
                        let name = if c.name.is_empty() { tr!("Общий", "General").to_string() } else { c.name.clone() };
                        if crate::theme::side_item(ui, sel, &format!("# {name}"), None).clicked() && !sel {
                            self.groups_ui.current = Some((g.group_id, c.chat_id));
                            self.groups_ui.polled = None;
                        }
                    }
                }
            });
        });

        let msgs: Vec<GroupMessage> = match net.group_messages.get(&(gid, cid)) {
            Some(Ok(v)) => v.clone(),
            Some(Err(e)) => {
                ui.label(trf!("Сообщения не загрузились: {e}", "Messages did not load: {e}"));
                Vec::new()
            }
            None => Vec::new(),
        };
        // The head of the channel: the group, its channel, how many are online.
        if let Some(g) = groups.iter().find(|g| g.group_id == gid) {
            egui::TopBottomPanel::top("group_head").frame(egui::Frame::none().fill(crate::theme::TOP()).inner_margin(egui::Margin::symmetric(10.0, 7.0))).show_inside(ui, |ui| {
                ui.horizontal(|ui| {
                    let channel = g.channels.iter().find(|c| c.chat_id == cid).map(|c| c.name.as_str()).filter(|n| !n.is_empty()).unwrap_or(tr!("Общий", "General"));
                    ui.label(egui::RichText::new(format!("# {channel}")).font(crate::theme::semibold(15.0)).color(egui::Color32::WHITE));
                    if !g.name.is_empty() {
                        ui.label(egui::RichText::new(crate::richtext::fix(ui, &g.name)).size(12.5).color(crate::theme::WEAK));
                    }
                    if g.members_online > 0 {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(egui::RichText::new(trf!("в сети: {}", "online: {}", crate::store::group_digits(g.members_online as u64))).size(12.0).color(crate::theme::ONLINE));
                        });
                    }
                });
            });
        }
        let mut send = None;
        egui::TopBottomPanel::bottom("group_input").frame(egui::Frame::none().fill(crate::theme::TOP()).inner_margin(egui::Margin::same(8.0))).show_inside(ui, |ui| {
            // A message that was not sent comes back into the field.
            if net.group_error.is_some() && self.groups_ui.draft.is_empty() {
                self.groups_ui.draft = self.groups_ui.sent.take().unwrap_or_default();
            }
            let w = ui.available_width();
            if crate::chatwin::input_field(ui, &mut self.groups_ui.draft, w, false).1 {
                send = Some(self.groups_ui.draft.trim().to_string());
            }
            if let Some(e) = &net.group_error {
                ui.colored_label(crate::theme::ERROR, e);
            }
            ui.add_space(4.0);
        });
        let names: Vec<String> = msgs.iter().map(|m| self.group_sender(m.sender, net)).collect();
        let targets: std::collections::HashMap<u32, String> =
            msgs.iter().filter_map(|m| m.event.as_ref()).map(|e| e.account).filter(|a| *a != 0).map(|a| (a, self.group_sender(a, net))).collect();
        // Pictures of the senders: from the friend list or from their profiles.
        let face = |id: u64| -> String {
            let hash = net.roster.read().unwrap().get(&id).and_then(|f| f.avatar_hash.clone());
            match hash {
                Some(h) => format!("https://avatars.fastly.steamstatic.com/{h}_medium.jpg"),
                None => net.profiles.get(&id).and_then(|p| p.as_ref().ok()).and_then(|p| p.avatar_url.clone()).unwrap_or_default(),
            }
        };
        egui::CentralPanel::default().frame(egui::Frame::none().fill(crate::chatwin::BODY).inner_margin(egui::Margin::symmetric(10.0, 4.0))).show_inside(ui, |ui| {
            if !net.group_messages.contains_key(&(gid, cid)) {
                crate::spin::spinner(ui);
            } else if msgs.is_empty() {
                ui.add_space(20.0);
                ui.vertical_centered(|ui| ui.weak(tr!("В этом канале пока нет сообщений. Напишите первым.", "No messages in this channel yet. Write first.")));
            }
            egui::ScrollArea::vertical().auto_shrink([false, false]).stick_to_bottom(true).show(ui, |ui| {
                let mut last_day = String::new();
                let mut last: Option<(u32, u32)> = None;
                for (m, name) in msgs.iter().zip(&names) {
                    if m.deleted {
                        continue;
                    }
                    let day = crate::fmt_day_long(m.time as u64);
                    if day != last_day {
                        crate::chatwin::day_line(ui, &day);
                        last_day = day;
                        last = None;
                    }
                    // A Steam line about the group ("joined the chat"), not a message of a person.
                    if let Some(line) = event_line(m, name, &targets) {
                        last = None;
                        ui.add_space(4.0);
                        ui.label(egui::RichText::new(format!("{line}  {}", crate::fmt_time(m.time as u64))).size(12.0).color(crate::theme::DIM));
                        continue;
                    }
                    if m.text.is_empty() {
                        continue;
                    }
                    // The same look and pieces as in a friend chat: a block per sender, images, stickers, links.
                    let first = last.is_none_or(|(who, t)| who != m.sender || m.time.saturating_sub(t) > 300);
                    last = Some((m.sender, m.time));
                    if first {
                        ui.add_space(4.0);
                    }
                    ui.horizontal_top(|ui| {
                        let (ar, _) = ui.allocate_exact_size(egui::vec2(32.0, if first { 32.0 } else { 1.0 }), egui::Sense::hover());
                        if first {
                            let id = crate::social::STEAMID64_BASE + u64::from(m.sender);
                            crate::looks::person(ui, ar, id, &face(id));
                        }
                        ui.vertical(|ui| {
                            if first {
                                ui.horizontal(|ui| {
                                    ui.label(egui::RichText::new(crate::richtext::fix(ui, name)).font(crate::theme::semibold(13.0)).color(crate::theme::ONLINE));
                                    ui.label(egui::RichText::new(crate::fmt_time(m.time as u64)).size(10.5).color(crate::theme::DIM));
                                });
                            }
                            ui.horizontal_wrapped(|ui| {
                                let segs = crate::chatfmt::parse(&m.text);
                                let emote = crate::chatfmt::emote_size(&segs);
                                for seg in segs {
                                    crate::draw_seg(ui, seg, &mut self.groups_ui.anims, name, emote);
                                }
                            });
                        });
                    });
                }
            });
        });
        if let Some(t) = send {
            self.groups_ui.draft.clear();
            self.groups_ui.sent = Some(t.clone());
            self.net.lock().unwrap().group_error = None;
            let t = crate::emoticons_to_bbcode(&t, net);
            self.groups_ui.polled = Some(Instant::now());
            let _ = self.tx.send(Cmd::GroupSend { group: gid, chat: cid, text: t });
        }
    }
}

/// What a Steam line of the channel says (numbers of EChatRoomServerMessage); None - a normal message.
fn event_line(m: &GroupMessage, who: &str, names: &std::collections::HashMap<u32, String>) -> Option<String> {
    let e = m.event.as_ref()?;
    let whom = names.get(&e.account).map(String::as_str).unwrap_or("");
    let text = &e.text;
    Some(match e.kind {
        1 => trf!("{who}: новое название чата - {text}", "{who} renamed the chat to {text}"),
        2 => trf!("{who} вступает в чат", "{who} joined the chat"),
        3 => trf!("{who} выходит из чата", "{who} left the chat"),
        4 => trf!("{who} исключает из чата {whom}", "{who} kicked {whom} from the chat"),
        5 => trf!("{who} приглашает в чат {whom}", "{who} invited {whom} to the chat"),
        8 => trf!("{who} отменяет приглашение для {whom}", "{who} dismissed the invite to {whom}"),
        9 => trf!("{who} меняет описание чата", "{who} changed the chat's tagline"),
        10 => trf!("{who} меняет значок чата", "{who} changed the chat's avatar"),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    /// Service lines of a channel are not shown as empty messages.
    #[test]
    fn service_lines() {
        use super::*;
        let mut m = GroupMessage { sender: 1, time: 1, ordinal: 0, text: String::new(), deleted: false, event: None };
        assert_eq!(event_line(&m, "Ann", &Default::default()), None);
        m.event = Some(steam::steam_client::GroupEvent { kind: 5, text: String::new(), account: 7 });
        let names = [(7, "Bob".to_string())].into_iter().collect();
        let l = event_line(&m, "Ann", &names).unwrap();
        assert!(l.starts_with("Ann") && l.contains("Bob"), "{l}");
        m.event.as_mut().unwrap().kind = 11;
        assert_eq!(event_line(&m, "Ann", &names), None);
    }

    /// Live test (read only): own group chats and the latest messages of the first channel.
    #[test]
    #[ignore]
    fn groups_live() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let mut c = steam::steam_client::SteamClient::new();
            c.restore_session().await.unwrap();
            let g = c.my_chat_groups().await.unwrap();
            c.activate_chat_groups(&g.iter().map(|x| x.group_id).collect::<Vec<_>>()).await.unwrap();
            println!("groups: {}, channels: {:?}", g.len(), g.iter().map(|x| x.channels.len()).collect::<Vec<_>>());
            for x in &g {
                println!("group: has name {}, icon {:?}, members listed {}", !x.name.is_empty(), x.avatar_url, x.top_members.len());
            }
            for x in &g {
                println!("channels: {}", x.channels.len());
            }
            for x in &g {
                for ch in &x.channels {
                    let m = c.group_messages(x.group_id, ch.chat_id, 20).await;
                    println!("channel {}: {:?}", ch.chat_id % 1000, m.map(|v| v.len()).map_err(|e| format!("{e:#}")));
                }
            }
            if let Some(first) = g.first() {
                let ch = first.channels.first().map_or(first.default_chat, |c| c.chat_id);
                let m = c.group_messages(first.group_id, ch, 20).await.unwrap();
                println!("messages: {}, in order: {}", m.len(), m.windows(2).all(|w| w[0].time <= w[1].time));
            }
        });
    }
}

impl LauncherApp {
    /// "Leave the group?" (Steam's own question: you can come back only by a new invite).
    pub(crate) fn group_leave_dialog(&mut self, ctx: &egui::Context) {
        let Some((gid, name)) = self.groups_ui.leave.clone() else { return };
        let mut close = crate::theme::esc(ctx);
        crate::theme::win(tr!("Покинуть группу?", "Leave the group?"), 440.0)
            .show(ctx, |ui| {
                ui.label(trf!(
                    "Вы выйдете из группового чата «{name}». Вернуться можно только по новому приглашению.",
                    "You will leave the group chat \"{name}\". You can come back only by a new invite."
                ));
                crate::theme::dialog_buttons(ui, |ui| {
                    if crate::theme::accent_button(ui, tr!("Покинуть", "Leave")).clicked() {
                        let _ = self.tx.send(Cmd::GroupLeave(gid));
                        if self.groups_ui.current.is_some_and(|c| c.0 == gid) {
                            self.groups_ui.current = None;
                        }
                        close = true;
                    }
                    if ui.button(tr!("Отмена", "Cancel")).clicked() {
                        close = true;
                    }
                });
            });
        if close {
            self.groups_ui.leave = None;
        }
    }
}
