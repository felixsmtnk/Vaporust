//! Windows for second-tier actions: friend nickname, points award, new group chat, own game
//! review, new discussion topic. All public actions happen only via a button with an explanation.

use crate::util::{Locked as _, Shared as _};
use crate::actions::MyReview;
use crate::net::{Cmd, NetState};
use crate::LauncherApp;
use eframe::egui;

#[derive(Default)]
pub struct Dialogs {
    /// Own review: (appid, game name, draft, draft filled from Steam).
    pub review: Option<(u32, String, MyReview, bool)>,
    /// New topic: (address of the forum, its name, title, text).
    pub topic: Option<(String, String, String, String)>,
    /// Last shown action message (a new one becomes a popup notification).
    pub last_msg: Option<String>,
    /// A review or a topic is on its way: a second click must not send it twice.
    sending: bool,
}

fn window(title: &str) -> crate::theme::Win {
    crate::theme::win(title, 440.0)
}

impl LauncherApp {
    pub(crate) fn open_review(&mut self, appid: u32, name: String) {
        let _ = self.tx.send(Cmd::ReviewLoad(appid));
        let mut n = self.net.locked();
        n.action_msg = None;
        // The form fills from the fresh answer, not from the one loaded last time.
        n.my_reviews.remove(&appid);
        drop(n);
        self.dialogs.review = Some((appid, name, MyReview { up: true, public: true, ..Default::default() }, false));
    }

    pub(crate) fn open_topic(&mut self, forum: String, name: String) {
        self.net.locked().action_msg = None;
        self.dialogs.topic = Some((forum, name, String::new(), String::new()));
    }

    pub(crate) fn second_plan_dialogs(&mut self, ctx: &egui::Context, net: &NetState) {
        self.drain_ui_req(ctx);
        self.points_item_dialog(ctx, net);
        if net.action_msg.is_some() {
            self.dialogs.sending = false;
        }
        if net.action_msg != self.dialogs.last_msg {
            if let Some(m) = &net.action_msg {
                crate::popup::push(crate::popup::Kind::Info, "Vaporust", m.clone());
            }
            self.dialogs.last_msg = net.action_msg.clone();
        }
        self.cart_pick_dialog(ctx, net);
        self.review_window(ctx, net);
        self.cart_added_dialog(ctx, net);
        // Friend nickname.
        if let Some((id, name, mut nick)) = self.social_ui.nick_edit.take() {
            let mut keep = !crate::theme::esc(ctx); // Esc - cancel
            window(&trf!("Ник: {name}", "Nickname: {name}")).show(ctx, |ui| {
                ui.weak(tr!("Ваш ник для друга: виден только вам (в Steam и в Vaporust). Пусто - убрать.", "Your nickname for the friend: only you see it (in Steam and in Vaporust). Empty - remove."));
                ui.add(egui::TextEdit::singleline(&mut nick).desired_width(f32::INFINITY).margin(egui::vec2(8.0, 6.0)));
                crate::theme::dialog_buttons(ui, |ui| {
                    if crate::theme::accent_button(ui, tr!("Сохранить", "Save")).clicked() {
                        let _ = self.tx.send(Cmd::SetNickname(id, nick.trim().to_string()));
                        keep = false;
                    }
                    if ui.button(tr!("Отмена", "Cancel")).clicked() {
                        keep = false;
                    }
                });
            });
            if keep {
                self.social_ui.nick_edit = Some((id, name, nick));
            }
        }

        // Steam points award.
        if let Some((kind, target, what)) = self.social_ui.award.clone() {
            let mut keep = !crate::theme::esc(ctx); // Esc - cancel
            if net.award_config.is_none() && !self.award_asked {
                self.award_asked = true;
                let _ = self.tx.send(Cmd::AwardConfig);
                let _ = self.tx.send(Cmd::PointsBalance);
            }
            window(tr!("Наградить", "Award")).show(ctx, |ui| {
                ui.label(trf!("Наградить: {what}", "Award: {what}"));
                ui.weak(tr!("Награда тратит ваши очки Steam; автор получит часть очков. Ее увидят все.", "An award spends your Steam Points; the author gets part of them. Everyone can see it."));
                if let Some(p) = net.points_balance {
                    ui.label(trf!("У вас очков: {}", "Your points: {}", crate::store::group_digits(p)));
                }
                match &net.award_config {
                    None => {
                        crate::spin::spinner(ui);
                    }
                    Some(Err(e)) => {
                        ui.label(trf!("Не удалось загрузить награды: {e}", "Could not load awards: {e}"));
                    }
                    Some(Ok(list)) => {
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = egui::vec2(4.0, 4.0);
                            for (id, cost) in list {
                                let url = format!("https://store.fastly.steamstatic.com/public/images/loyalty/reactions/still/{id}.png");
                                let (rect, r) = ui.allocate_exact_size(egui::vec2(58.0, 60.0), egui::Sense::click());
                                let on = self.award_pick == Some((*id, *cost));
                                if on || r.hovered() {
                                    ui.painter().rect_filled(rect, 3.0, if on { crate::theme::SELECTED() } else { crate::theme::BUTTON() });
                                }
                                let pic = egui::Rect::from_center_size(rect.center_top() + egui::vec2(0.0, 24.0), egui::vec2(36.0, 36.0));
                                crate::theme::game_pic(ui, pic, &url, "");
                                ui.painter().text(rect.center_bottom() - egui::vec2(0.0, 9.0), egui::Align2::CENTER_CENTER, crate::store::group_digits(*cost as u64), egui::FontId::proportional(11.5), crate::theme::WEAK);
                                let r = r.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(trf!("{cost} очков", "{cost} points"));
                                if r.clicked() {
                                    self.award_pick = Some((*id, *cost));
                                }
                            }
                        });
                    }
                }
                if let Some((id, cost)) = self.award_pick {
                    ui.separator();
                    ui.label(trf!("Выбрана награда за {cost} очков. Отправить?", "Award for {cost} points selected. Send?"));
                    crate::theme::dialog_buttons(ui, |ui| {
                        if crate::theme::accent_button(ui, tr!("Да, наградить", "Yes, award")).clicked() {
                            let _ = self.tx.send(Cmd::Award { target_type: kind, target: target.clone(), reaction: id });
                            self.award_pick = None;
                        }
                        if ui.button(tr!("Нет", "No")).clicked() {
                            self.award_pick = None;
                        }
                    });
                }
                if let Some(m) = &net.action_msg {
                    ui.label(m);
                }
                if self.award_pick.is_none() {
                    crate::theme::dialog_buttons(ui, |ui| {
                        if ui.button(tr!("Закрыть", "Close")).clicked() {
                            keep = false;
                        }
                    });
                }
            });
            if !keep {
                self.social_ui.award = None;
                self.award_pick = None;
            }
        }

        // New group chat.
        if let Some((mut name, mut picked)) = self.social_ui.group_create.take() {
            let mut keep = !crate::theme::esc(ctx); // Esc - cancel
            let mut friends: Vec<(u64, String)> = net
                .roster
                .reading()
                .values()
                .filter(|f| f.relationship == 3 && (f.steam_id >> 52) & 0xF == 1)
                .map(|f| (f.steam_id, f.persona_name.clone().unwrap_or_else(crate::social::unknown_name)))
                .collect();
            friends.sort_by_key(|a| a.1.to_lowercase());
            window(tr!("Новый групповой чат", "New group chat")).show(ctx, |ui| {
                ui.add(egui::TextEdit::singleline(&mut name).desired_width(f32::INFINITY).margin(egui::vec2(8.0, 6.0)).hint_text(tr!("Название (необязательно)", "Name (optional)")));
                ui.add_space(6.0);
                crate::theme::caps_title(ui, tr!("Пригласить друзей", "Invite friends"), Some(picked.len()));
                egui::ScrollArea::vertical().max_height(270.0).auto_shrink([false, true]).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    for (id, n) in &friends {
                        let on = picked.contains(id);
                        let (row, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 36.0), egui::Sense::click());
                        if !ui.is_rect_visible(row) {
                            continue;
                        }
                        if on || resp.hovered() {
                            ui.painter().rect_filled(row, 2.0, if on { crate::theme::SELECTED() } else { crate::theme::CARD() });
                        }
                        let (_, avatar) = crate::pagekit::who(net, *id, n);
                        crate::theme::game_pic(ui, egui::Rect::from_min_size(row.min + egui::vec2(4.0, 2.0), egui::vec2(32.0, 32.0)), &avatar, "");
                        let t = crate::richtext::fix(ui, n);
                        ui.painter().text(egui::pos2(row.left() + 46.0, row.center().y), egui::Align2::LEFT_CENTER, t, egui::FontId::proportional(13.5), egui::Color32::WHITE);
                        crate::shots::check_box(ui.painter(), egui::pos2(row.right() - 28.0, row.center().y - 9.0), on);
                        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() && !picked.remove(id) {
                            picked.insert(*id);
                        }
                    }
                });
                ui.add_space(6.0);
                ui.weak(tr!("Друзьям придут приглашения; чат появится в «Групповых чатах».", "Friends get invitations; the chat appears in \"Group chats\"."));
                crate::theme::dialog_buttons(ui, |ui| {
                    if ui.add_enabled(!picked.is_empty(), crate::theme::main_button(tr!("Создать", "Create"))).clicked() {
                        let _ = self.tx.send(Cmd::CreateChatGroup { name: name.trim().to_string(), invitees: picked.iter().copied().collect() });
                        keep = false;
                    }
                    if ui.button(tr!("Отмена", "Cancel")).clicked() {
                        keep = false;
                    }
                });
            });
            if keep {
                self.social_ui.group_create = Some((name, picked));
            }
        }

        // Own game review.
        if let Some((appid, game, mut r, mut filled)) = self.dialogs.review.take() {
            let mut keep = !crate::theme::esc(ctx); // Esc - cancel
            let existing = net.my_reviews.get(&appid);
            if !filled {
                if let Some(Ok(Some(old))) = existing {
                    r = old.clone();
                    filled = true;
                } else if matches!(existing, Some(Ok(None)) | Some(Err(_))) {
                    filled = true;
                }
            }
            window(&trf!("Обзор: {game}", "Review: {game}")).show(ctx, |ui| {
                match existing {
                    None => {
                        ui.horizontal(|ui| {
                            crate::spin::spinner(ui);
                            ui.weak(tr!("Проверяю, писали ли вы уже обзор...", "Checking whether you already reviewed this game..."));
                        });
                    }
                    Some(Ok(Some(_))) => {
                        ui.weak(tr!("У вас уже есть обзор этой игры - сохранение заменит его.", "You already have a review of this game - saving replaces it."));
                    }
                    _ => {}
                }
                ui.horizontal(|ui| {
                    crate::theme::segment(ui, &mut r.up, &[(true, tr!("Рекомендую", "Recommended")), (false, tr!("Не рекомендую", "Not recommended"))]);
                });
                ui.add(egui::TextEdit::multiline(&mut r.text).desired_rows(8).desired_width(460.0).hint_text(tr!("Что понравилось, что нет", "What you liked and what you did not")));
                crate::theme::switch(ui, true, &mut r.public, tr!("Виден всем (иначе - только друзьям)", "Visible to everyone (otherwise only to friends)"));
                ui.weak(tr!("Обзор появится на странице игры в магазине и в вашем профиле.", "The review appears on the game's store page and in your profile."));
                crate::theme::dialog_buttons(ui, |ui| {
                    if ui.add_enabled(!self.dialogs.sending && !r.text.trim().is_empty(), crate::theme::main_button(tr!("Опубликовать", "Publish"))).clicked() {
                        self.net.locked().action_msg = None;
                        self.dialogs.sending = true;
                        let _ = self.tx.send(Cmd::ReviewSave { appid, review: MyReview { text: r.text.trim().to_string(), ..r.clone() } });
                    }
                    if ui.button(tr!("Закрыть", "Close")).clicked() {
                        keep = false;
                    }
                });
                if let Some(m) = &net.action_msg {
                    ui.label(m);
                }
            });
            if keep {
                self.dialogs.review = Some((appid, game, r, filled));
            }
        }

        // New topic in a forum.
        if let Some((forum, game, mut title, mut text)) = self.dialogs.topic.take() {
            let mut keep = !crate::theme::esc(ctx); // Esc - cancel
            window(&trf!("Новая тема: {game}", "New topic: {game}")).show(ctx, |ui| {
                ui.add(egui::TextEdit::singleline(&mut title).desired_width(460.0).hint_text(tr!("Заголовок", "Title")));
                ui.add(egui::TextEdit::multiline(&mut text).desired_rows(8).desired_width(460.0).hint_text(tr!("Текст", "Text")));
                ui.weak(tr!("Тему увидят все.", "Everyone can see the topic."));
                crate::theme::dialog_buttons(ui, |ui| {
                    let ok = !title.trim().is_empty() && !text.trim().is_empty();
                    if ui.add_enabled(ok && !self.dialogs.sending, crate::theme::main_button(tr!("Создать тему", "Create topic"))).clicked() {
                        self.net.locked().action_msg = None;
                        self.dialogs.sending = true;
                        let _ = self.tx.send(Cmd::CreateTopic { forum: forum.clone(), title: title.trim().to_string(), text: text.trim().to_string() });
                    }
                    if ui.button(tr!("Закрыть", "Close")).clicked() {
                        keep = false;
                    }
                });
                if let Some(m) = &net.action_msg {
                    ui.label(m);
                }
            });
            if keep {
                self.dialogs.topic = Some((forum, game, title, text));
            }
        }
    }
}

impl LauncherApp {
    /// Requests from store and Workshop pages (award, review, cart).
    pub(crate) fn drain_ui_req(&mut self, ctx: &egui::Context) {
        for c in std::mem::take(&mut *crate::trade::MARKET_REQ.locked()) {
            if let crate::trade::MarketCmd::Sell { appid, hash, .. } = &c {
                let inv = self.net.locked().inv.clone();
                let mut s = inv.locked();
                s.trade.busy = true;
                s.trade.msg = Some(tr!("Выставляю на продажу...", "Listing for sale...").into());
                s.trade.msg_item = Some((*appid, hash.clone()));
                s.trade.msg_at = Some(std::time::Instant::now());
            }
            let _ = self.tx.send(Cmd::Market(c));
        }
        use crate::storewin::UiReq;
        for r in std::mem::take(&mut *crate::storewin::UI_REQ.locked()) {
            match r {
                UiReq::Award(kind, target, what) => {
                    self.net.locked().action_msg = None;
                    self.social_ui.award = Some((kind, target, what));
                }
                UiReq::Review(appid, name) => self.open_review(appid, name),
                UiReq::Hub(appid, name) => self.open_community(appid, name),
                UiReq::Workshop(appid, name) => self.open_workshop(appid, name, false),
                UiReq::Achievements(appid, name) => self.open_achievements(appid, name),
                UiReq::Link(u) => self.open_link(ctx, &u),
                UiReq::Net(c) => {
                    let _ = self.tx.send(c);
                }

                UiReq::Cards(id, app, foil) => self.open_cards(id, app, foil),
                UiReq::PersonPage(id, tab) => self.open_person_link(id, tab),
                UiReq::Shared(id, what) => self.open_shared(ctx, id, what),
                UiReq::OwnGame => crate::joingame::ask_own_game(&self.tx),
                UiReq::Join(appid, url) => {
                    crate::tray::show_main();
                    let net = self.net.locked().clone();
                    self.friend_action(crate::socialwin::FriendAction::Join(appid, url), &net, ctx);
                }
                UiReq::Store(appid) => self.open_store(Some(appid), false),
                UiReq::Library(appid) => {
                    self.close_extras(crate::View::Library);
                    self.view = crate::View::Library;
                    self.collections_page = false;
                    self.lib_page = Some(appid);
                }
                UiReq::Person(id) => {
                    let net = self.net.locked().clone();
                    self.open_profile(id, &net);
                }
                UiReq::Points(class) => self.open_points_class(class),
                UiReq::GroupWith(id) => {
                    self.net.locked().action_msg = None;
                    self.social_ui.group_create = Some((String::new(), std::collections::BTreeSet::from([id])));
                }
                UiReq::News(item) => self.open_news_item(item),
                UiReq::HubNews(id, name) => {
                    self.open_community(id, name);
                    self.community_ui.tab = crate::community::NEWS;
                }
                UiReq::Cart(appid) => {
                    self.net.locked().action_msg = None;
                    let _ = self.tx.send(Cmd::AppPackages(appid));
                    self.cart_ui.pick = Some(appid);
                    self.cart_ui.gift = None;
                }
                UiReq::CartGift(appid, friend, name) => {
                    self.net.locked().action_msg = None;
                    let _ = self.tx.send(Cmd::AppPackages(appid));
                    self.cart_ui.pick = Some(appid);
                    self.cart_ui.gift = Some((friend, name));
                }
            }
        }
    }
}
