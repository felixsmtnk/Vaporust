//! "Add a Friend", a page of the friends section as in Steam: the own friend code, the field for the
//! code of another person, Quick Invite links and the search by name.

use crate::util::Shared as _;
use crate::net::{Cmd, NetState};
use crate::social::{self, SocialCmd};
use crate::{pagekit, theme, LauncherApp};
use eframe::egui::{self, Color32};

#[derive(Default)]
pub struct AddFriend {
    input: String,
    error: Option<String>,
    found: Option<u64>,
    /// The short name of a /id/<name> link being resolved.
    vanity: Option<String>,
    /// A Quick Invite link: whose it is and its token.
    invite: Option<(u64, String)>,
    text: String,
    search: Option<String>,
}

impl LauncherApp {
    pub(crate) fn open_add_friend(&mut self) {
        self.open_friends_page(crate::friendspage::ADD);
    }

    pub(crate) fn add_friend_contents(&mut self, ui: &mut egui::Ui, net: &NetState) {
        let me = net.my_id.unwrap_or(0);
        egui::ScrollArea::vertical().id_salt("add_friend").auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            if let Some(m) = &net.friend_msg {
                ui.label(egui::RichText::new(m).color(theme::LINK));
            }
            pagekit::card(ui, tr!("Ваш код друга", "Your Friend Code"), |ui| {
                ui.horizontal(|ui| {
                    let code = (me & 0xFFFF_FFFF).to_string();
                    code_plate(ui, &code);
                    if ui.button(tr!("Копировать", "Copy")).clicked() {
                        ui.ctx().copy_text(code);
                    }
                });
                note(ui, tr!("Скажите его другу: по коду вас легко найти.", "Tell it to a friend: the code finds you right away."));
            });
            pagekit::card(ui, tr!("Добавить по коду или ссылке", "Add by a code or a link"), |ui| self.by_code(ui, net));
            pagekit::card(ui, tr!("Или отправьте ссылку-приглашение", "Or send a Quick Invite"), |ui| self.invite_link_block(ui, net));
            pagekit::card(ui, tr!("Или найдите человека по имени", "Or try searching for your friend"), |ui| {
                let w = ui.available_width().min(420.0);
                let e = theme::search_field(ui, &mut self.add_friend.text, tr!("Имя в профиле", "Your friend's profile name"), w);
                let text = self.add_friend.text.trim().to_string();
                if e.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) && text.chars().count() >= 2 {
                    let _ = self.tx.send(Cmd::Social(SocialCmd::SearchUsers { text: text.clone(), page: 1 }));
                    self.add_friend.search = Some(text);
                }
                self.user_search_results(ui, net);
            });
            ui.add_space(16.0);
        });
    }

    fn by_code(&mut self, ui: &mut egui::Ui, net: &NetState) {
        ui.horizontal(|ui| {
            let w = (ui.available_width() - 100.0).min(420.0);
            let edit = ui.add(egui::TextEdit::singleline(&mut self.add_friend.input).hint_text(tr!("Код друга, SteamID или ссылка на профиль", "Friend code, SteamID or profile link")).margin(egui::Margin::symmetric(8.0, 6.0)).desired_width(w));
            let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if ui.button(tr!("Найти", "Find")).clicked() || enter {
                self.find_person(net);
            }
        });
        // Answer for a /id/<name> link.
        if let Some(name) = self.add_friend.vanity.clone() {
            match net.vanity.get(&name) {
                None => {
                    crate::spin::spinner(ui);
                }
                Some(Ok(id)) => {
                    self.add_friend.found = Some(*id);
                    self.add_friend.vanity = None;
                }
                Some(Err(e)) => {
                    self.add_friend.error = Some(e.clone());
                    self.add_friend.vanity = None;
                }
            }
        }
        if let Some(e) = &self.add_friend.error {
            ui.colored_label(theme::ERROR, e);
        }
        let Some(id) = self.add_friend.found else { return };
        match net.profiles.get(&id) {
            None => {
                crate::spin::spinner(ui);
            }
            Some(Err(e)) => {
                ui.label(trf!("Аккаунт не найден: {e}", "Account not found: {e}"));
            }
            Some(Ok(p)) => {
                let name = p.persona_name.clone().unwrap_or_else(social::unknown_name);
                let token = self.add_friend.invite.clone().filter(|i| i.0 == id).map(|i| i.1);
                self.person_row(ui, net, id, &name, p.avatar_url.as_deref().unwrap_or(""), "", token);
            }
        }
    }

    fn find_person(&mut self, net: &NetState) {
        let a = &mut self.add_friend;
        (a.error, a.found, a.vanity, a.invite) = (None, None, None, None);
        let id = if let Some(name) = social::vanity_name(&a.input) {
            if let Some(Ok(id)) = net.vanity.get(&name) {
                *id
            } else {
                let _ = self.tx.send(Cmd::Social(SocialCmd::ResolveVanity(name.clone())));
                a.vanity = Some(name);
                return;
            }
        } else if let Some((id, token)) = crate::friendinvite::parse_invite_link(&a.input) {
            a.invite = Some((id, token));
            id
        } else {
            match social::parse_friend_input(&a.input) {
                Ok(id) => id,
                Err(e) => {
                    a.error = Some(e);
                    return;
                }
            }
        };
        a.found = Some(id);
        if !net.profiles.contains_key(&id) {
            let _ = self.tx.send(Cmd::Social(SocialCmd::Profile(id)));
        }
    }

    /// A found person: avatar, name, what is known, "Add" or why it is not needed.
    #[allow(clippy::too_many_arguments)]
    fn person_row(&mut self, ui: &mut egui::Ui, net: &NetState, id: u64, name: &str, avatar: &str, details: &str, token: Option<String>) {
        let (r, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 52.0), egui::Sense::click());
        ui.painter().rect_filled(r, 2.0, if ui.rect_contains_pointer(r) { theme::BUTTON() } else { Color32::from_black_alpha(70) });
        let a = egui::Rect::from_min_size(r.min + egui::vec2(6.0, 6.0), egui::vec2(40.0, 40.0));
        crate::looks::person(ui, a, id, avatar);
        let area = r.with_min_x(a.right() + 12.0).with_max_x(r.right() - 10.0);
        let mut row = ui.new_child(egui::UiBuilder::new().max_rect(area).layout(egui::Layout::right_to_left(egui::Align::Center)));
        // Already friends / request already sent / it is you - no button.
        let rel = net.roster.reading().get(&id).map(|f| f.relationship);
        let known = match rel {
            _ if Some(id) == net.my_id => tr!("это вы", "that is you"),
            Some(3) => tr!("уже в друзьях", "already a friend"),
            Some(4) => tr!("заявка отправлена", "request sent"),
            Some(2) => tr!("ждет вашего ответа", "waits for your answer"),
            _ => "",
        };
        let mut pressed = false;
        if !known.is_empty() {
            row.label(egui::RichText::new(known).size(12.5).color(theme::WEAK));
        } else if let Some(token) = token {
            if theme::accent_button(&mut row, tr!("Принять приглашение", "Accept invite")).on_hover_text(tr!("Вы сразу станете друзьями", "You become friends right away")).clicked() {
                pressed = true;
                let _ = self.tx.send(Cmd::Social(SocialCmd::Redeem { steamid: id, token }));
            }
        } else if theme::accent_button(&mut row, tr!("Добавить в друзья", "Add as Friend")).clicked() {
            pressed = true;
            let _ = self.tx.send(Cmd::Social(SocialCmd::AddFriend(id)));
        }
        let w = row.available_width() - 8.0;
        let two = !details.is_empty();
        let n = theme::fit_line(ui, &crate::richtext::fix(ui, name), theme::semibold(14.0), Color32::WHITE, w);
        ui.painter().galley(egui::pos2(area.left(), r.center().y - if two { 17.0 } else { n.size().y / 2.0 }), n, Color32::WHITE);
        if two {
            let d = theme::fit_line(ui, &crate::richtext::fix(ui, details), egui::FontId::proportional(12.0), theme::WEAK, w);
            ui.painter().galley(egui::pos2(area.left(), r.center().y + 2.0), d, theme::WEAK);
        }
        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() && !pressed {
            self.open_profile(id, net);
        }
    }

    fn user_search_results(&mut self, ui: &mut egui::Ui, net: &NetState) {
        let Some(text) = self.add_friend.search.clone() else { return };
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
        note(ui, &trf!("Найдено профилей: {total}", "Profiles found: {total}"));
        ui.spacing_mut().item_spacing.y = 4.0;
        for u in list {
            self.person_row(ui, net, u.steamid, &u.name, &u.avatar, &u.details.replace('\n', " · "), None);
        }
        // Each page is asked once, however many times the button is pressed.
        let more = list.len() < *total as usize && !list.is_empty() && ui.button(tr!("Показать еще", "Show more")).clicked();
        let key = egui::Id::new(("user_search_page", t));
        if more && ui.data(|d| d.get_temp::<u32>(key)) != Some(page + 1) {
            ui.data_mut(|d| d.insert_temp(key, page + 1));
            let _ = self.tx.send(Cmd::Social(SocialCmd::SearchUsers { text: t.clone(), page: page + 1 }));
        }
    }

    /// "Quick Invite": a link that adds you as a friend once, valid 30 days (as Steam's).
    fn invite_link_block(&mut self, ui: &mut egui::Ui, net: &NetState) {
        let mut ask = None;
        ui.horizontal(|ui| match &net.invite_link {
            None => {
                if ui.button(tr!("Получить ссылку", "Get the link")).clicked() {
                    ask = Some(false);
                }
            }
            Some(Err(e)) => {
                ui.label(e);
                if ui.button(tr!("Еще раз", "Try again")).clicked() {
                    ask = Some(false);
                }
            }
            Some(Ok((link, _expires))) => {
                code_plate(ui, link);
                if ui.button(tr!("Копировать", "Copy")).clicked() {
                    ui.ctx().copy_text(link.clone());
                }
                if theme::text_link(ui, tr!("Новая ссылка", "Generate new link")).clicked() {
                    ask = Some(true);
                }
            }
        });
        note(ui, tr!("Открыв ссылку, человек сразу станет вашим другом. Она работает один раз и 30 дней.", "Opening the link makes the person your friend right away. It works once, for 30 days."));
        if let Some(new) = ask {
            let _ = self.tx.send(Cmd::Social(SocialCmd::InviteLink { new }));
        }
    }
}

fn note(ui: &mut egui::Ui, text: &str) {
    ui.add(egui::Label::new(egui::RichText::new(text).size(12.5).color(theme::WEAK)).wrap());
}

/// A code in large figures on a dark plate.
fn code_plate(ui: &mut egui::Ui, text: &str) {
    egui::Frame::none().fill(Color32::from_black_alpha(110)).rounding(2.0).inner_margin(egui::Margin::symmetric(12.0, 6.0)).show(ui, |ui| {
        ui.add(egui::Label::new(egui::RichText::new(text).size(17.0).color(Color32::WHITE)).truncate().selectable(true));
    });
}
