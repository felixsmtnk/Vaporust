//! "Steam Family" (IFamilyGroupsService and, for the restrictions of a child, the Parental service):
//! the members, the common library, the requests of the children, the time played, the history.

use crate::net::{Cmd, NetState};
use crate::util::num;
use crate::{theme, webapi, LauncherApp};
use eframe::egui::{self, Color32, RichText};
use std::collections::{HashMap, HashSet};
use steam::steam_client::{ParentalAsk, ParentalRules, SteamClient};

const CHILD: u32 = 2;

#[derive(Clone, Debug, Default)]
pub struct Member {
    pub steamid: u64,
    /// 1 - adult, 2 - child.
    pub role: u32,
    pub joined: u64,
}

#[derive(Clone, Debug, Default)]
pub struct Play {
    pub steamid: u64,
    pub appid: u32,
    pub seconds: u64,
    pub latest: u64,
}

/// A game of the common library.
#[derive(Clone, Debug, Default)]
pub struct Game {
    pub appid: u32,
    pub name: String,
    pub owners: Vec<u64>,
    pub art: String,
    /// 0 - shared, otherwise why it is not (ESharedLibraryExcludeReason).
    pub excluded: u32,
    pub acquired: u64,
}

/// A line of the history of the family.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Change {
    pub time: u64,
    pub who: u64,
    /// EFamilyGroupChangeLogType.
    pub kind: u32,
    /// Whom it is about, or 0.
    pub whom: u64,
    pub name: String,
}

/// A child asks an adult to buy something.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Purchase {
    pub id: u64,
    pub who: u64,
    pub time: u64,
    pub count: usize,
    pub open: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Family {
    /// Empty - not in a family.
    pub id: String,
    pub name: String,
    pub free_spots: u32,
    pub members: Vec<Member>,
    pub games: Vec<Game>,
    /// Games played in the family, most recent first.
    pub plays: Vec<Play>,
    /// Sent invitations: (SteamID, role).
    pub pending: Vec<(u64, u32)>,
    pub history: Vec<Change>,
    pub purchases: Vec<Purchase>,
    pub asks: Vec<ParentalAsk>,
    /// The restrictions of the children, for an adult.
    pub rules: HashMap<u64, ParentalRules>,
}

impl Family {
    fn adult(&self, me: Option<u64>) -> bool {
        self.members.iter().any(|m| Some(m.steamid) == me && m.role != CHILD)
    }

    fn waiting(&self) -> usize {
        self.asks.len() + self.purchases.iter().filter(|p| p.open).count()
    }
}

/// What changes the family. The number of the family is taken from the loaded one.
#[derive(Clone, Debug)]
pub enum Do {
    Create(String),
    Rename(String),
    Invite(u64, u32),
    Uninvite(u64),
    /// Oneself - to leave.
    Remove(u64),
    Rules(u64, Box<ParentalRules>),
    /// For how many seconds; None - no.
    Answer(ParentalAsk, Option<u32>),
    DeclinePurchase(u64),
}

/// Does it, then says what happened.
pub async fn act(client: &SteamClient, family: &str, d: &Do) -> Result<String, String> {
    let send = |method: &'static str, more: Vec<(&'static str, String)>| async move {
        let mut fields = vec![("family_groupid", family.to_string())];
        fields.extend(more);
        webapi::post(client, &format!("IFamilyGroupsService/{method}/v1"), &fields).await
    };
    let e = |e: anyhow::Error| format!("{e:#}");
    let done = match d {
        Do::Create(name) => {
            let me = client.steam_id().ok_or_else(|| tr!("нет входа", "not logged in").to_string())?;
            webapi::post(client, "IFamilyGroupsService/CreateFamilyGroup/v1", &[("name", name.clone()), ("steamid", me.to_string())]).await?;
            tr!("Семья создана.", "The family is created.")
        }
        Do::Rename(name) => {
            send("ModifyFamilyGroupDetails", vec![("name", name.clone())]).await?;
            tr!("Название изменено.", "The name is changed.")
        }
        Do::Invite(id, role) => {
            send("InviteToFamilyGroup", vec![("receiver_steamid", id.to_string()), ("receiver_role", role.to_string())]).await?;
            tr!("Приглашение отправлено: Steam попросит подтвердить его по почте или в приложении.", "The invitation is sent: Steam asks to confirm it by email or in the app.")
        }
        Do::Uninvite(id) => {
            send("CancelFamilyGroupInvite", vec![("steamid_to_cancel", id.to_string())]).await?;
            tr!("Приглашение отменено.", "Invitation cancelled.")
        }
        Do::Remove(id) => {
            send("RemoveFromFamilyGroup", vec![("steamid_to_remove", id.to_string())]).await?;
            tr!("Готово.", "Done.")
        }
        Do::Rules(id, rules) => {
            client.set_parental_rules(*id, rules).await.map_err(e)?;
            tr!("Ограничения сохранены.", "The restrictions are saved.")
        }
        Do::Answer(ask, seconds) => {
            client.answer_parental_ask(ask, *seconds).await.map_err(e)?;
            tr!("Ответ отправлен.", "The answer is sent.")
        }
        Do::DeclinePurchase(id) => {
            // EPurchaseRequestAction: 1 - declined.
            send("RespondToRequestedPurchase", vec![("action", "1".into()), ("request_id", id.to_string())]).await?;
            tr!("Запрос покупки отклонен.", "The purchase request is declined.")
        }
    };
    Ok(done.into())
}

pub async fn load(client: &SteamClient, me: u64) -> Result<Family, String> {
    let g = webapi::get(client, "IFamilyGroupsService/GetFamilyGroupForUser/v1", &[("steamid", me.to_string())]).await?;
    let id = num(&g["family_groupid"]);
    if id == 0 || g["is_not_member_of_any_group"] == true {
        return Ok(Family::default());
    }
    let of = |more: &[(&'static str, String)]| [&[("family_groupid", id.to_string())], more].concat();
    let since = crate::util::unix_now().saturating_sub(30 * 24 * 3600).to_string();
    let apps = of(&[("include_own", "true".into()), ("include_excluded", "true".into()), ("steamid", me.to_string()), ("language", crate::lang::steam().into())]);
    let (only, asked) = (of(&[]), of(&[("rt_include_completed_since", since)]));
    let (group, apps, played, changes, bought, asks) = tokio::join!(
        webapi::get(client, "IFamilyGroupsService/GetFamilyGroup/v1", &only),
        webapi::get(client, "IFamilyGroupsService/GetSharedLibraryApps/v1", &apps),
        webapi::post(client, "IFamilyGroupsService/GetPlaytimeSummary/v1", &only),
        webapi::get(client, "IFamilyGroupsService/GetChangeLog/v1", &only),
        webapi::get(client, "IFamilyGroupsService/GetPurchaseRequests/v1", &asked),
        client.parental_asks(id),
    );
    // Only the family itself is a must: the lists stay empty if Steam did not give them.
    let mut f = parse_group(&group?);
    f.id = id.to_string();
    f.games = parse_games(&apps.unwrap_or_default());
    f.plays = parse_plays(&played.unwrap_or_default());
    f.history = parse_history(&changes.unwrap_or_default());
    f.purchases = parse_purchases(&bought.unwrap_or_default());
    f.asks = asks.unwrap_or_default();
    if f.adult(Some(me)) {
        let children: Vec<u64> = f.members.iter().filter(|m| m.role == CHILD).map(|m| m.steamid).collect();
        for child in children {
            if let Ok(r) = client.parental_rules(child).await {
                f.rules.insert(child, r);
            }
        }
    }
    Ok(f)
}

fn list<'a>(v: &'a serde_json::Value, key: &str) -> impl Iterator<Item = &'a serde_json::Value> {
    v[key].as_array().into_iter().flatten()
}

fn text(v: &serde_json::Value) -> String {
    v.as_str().unwrap_or("").to_string()
}

pub(crate) fn parse_group(f: &serde_json::Value) -> Family {
    Family {
        name: text(&f["name"]),
        free_spots: num(&f["free_spots"]) as u32,
        members: list(f, "members").map(|m| Member { steamid: num(&m["steamid"]), role: num(&m["role"]) as u32, joined: num(&m["time_joined"]) }).collect(),
        pending: list(f, "pending_invites").map(|p| (num(&p["steamid"]), num(&p["role"]) as u32)).collect(),
        ..Default::default()
    }
}

pub(crate) fn parse_games(v: &serde_json::Value) -> Vec<Game> {
    let game = |a: &serde_json::Value| {
        let appid = num(&a["appid"]) as u32;
        let file = a["capsule_filename"].as_str().filter(|f| !f.is_empty() && !f.contains("..")).unwrap_or("library_600x900.jpg");
        Game {
            appid,
            name: text(&a["name"]),
            owners: list(a, "owner_steamids").map(num).collect(),
            art: format!("https://shared.fastly.steamstatic.com/store_item_assets/steam/apps/{appid}/{file}"),
            excluded: num(&a["exclude_reason"]) as u32,
            acquired: num(&a["rt_time_acquired"]),
        }
    };
    let mut out: Vec<Game> = list(v, "apps").map(game).filter(|g| g.appid != 0).collect();
    out.sort_by_cached_key(|g| g.name.to_lowercase());
    out
}

pub(crate) fn parse_plays(v: &serde_json::Value) -> Vec<Play> {
    let play = |e: &serde_json::Value| Play {
        steamid: num(&e["steamid"]),
        appid: num(&e["appid"]) as u32,
        seconds: num(&e["seconds_played"]),
        latest: num(&e["latest_played"]),
    };
    let mut out: Vec<Play> = list(v, "entries").map(play).collect();
    out.sort_by_key(|p| std::cmp::Reverse(p.latest));
    out
}

pub(crate) fn parse_history(v: &serde_json::Value) -> Vec<Change> {
    let change = |c: &serde_json::Value| {
        let who = num(&c["actor_steamid"]);
        // The details are a JSON text; its keys are not described anywhere, so they are found by their kind.
        let body: serde_json::Value = serde_json::from_str(c["body"].as_str().unwrap_or("")).unwrap_or_default();
        let fields = || body.as_object().into_iter().flatten();
        Change {
            time: num(&c["timestamp"]),
            who,
            kind: num(&c["type"]) as u32,
            whom: fields().map(|(_, x)| num(x)).find(|n| *n >> 32 == 0x0110_0001 && *n != who).unwrap_or(0),
            name: fields().find(|(k, x)| k.contains("name") && x.is_string()).map(|(_, x)| text(x)).unwrap_or_default(),
        }
    };
    let mut out: Vec<Change> = list(v, "changes").map(change).collect();
    out.sort_by_key(|c| std::cmp::Reverse(c.time));
    out
}

pub(crate) fn parse_purchases(v: &serde_json::Value) -> Vec<Purchase> {
    let one = |p: &serde_json::Value| Purchase {
        id: num(&p["request_id"]),
        who: num(&p["requester_steamid"]),
        time: num(&p["time_requested"]),
        count: list(p, "requested_packageids").count() + list(p, "requested_bundleids").count(),
        open: p["is_completed"] != true && num(&p["response_action"]) == 0,
    };
    let mut out: Vec<Purchase> = list(v, "requests").map(one).collect();
    out.sort_by_key(|p| (!p.open, std::cmp::Reverse(p.time)));
    out
}

fn change_text(c: &Change, who: &str, whom: &str) -> String {
    let name = &c.name;
    match c.kind {
        1 => trf!("{who} создает семью «{name}»", "{who} created the family \"{name}\""),
        2 => trf!("{who} меняет название семьи на «{name}»", "{who} renamed the family to \"{name}\""),
        3 => trf!("{who} удаляет семью", "{who} deleted the family"),
        4 => trf!("{who} приглашает {whom}", "{who} invited {whom}"),
        5 => trf!("Приглашение от {who} не отправлено: в семье нет мест", "The invitation by {who} was blocked: the family is full"),
        6 | 25 => trf!("{who} вступает в семью", "{who} joined the family"),
        7..=11 | 24 => trf!("{who} не может вступить в семью (ограничение Steam)", "{who} could not join the family (a limit of Steam)"),
        12 if c.whom == 0 => trf!("{who} выходит из семьи", "{who} left the family"),
        12 => trf!("{who} исключает {whom} из семьи", "{who} removed {whom} from the family"),
        13 => trf!("{who} отменяет приглашение для {whom}", "{who} cancelled the invitation of {whom}"),
        14 => trf!("{who} просит о покупке", "{who} requested a purchase"),
        15 => trf!("{who} включает ограничения для {whom}", "{who} turned on the restrictions of {whom}"),
        16 => trf!("{who} выключает ограничения для {whom}", "{who} turned off the restrictions of {whom}"),
        17 => trf!("{who} меняет ограничения для {whom}", "{who} changed the restrictions of {whom}"),
        19 => trf!("{who} отменяет запрос покупки", "{who} cancelled a purchase request"),
        20 => trf!("{who} одобряет запрос покупки: {whom}", "{who} approved a purchase request of {whom}"),
        21 => trf!("{who} отклоняет запрос покупки: {whom}", "{who} declined a purchase request of {whom}"),
        23 => trf!("{who} восстанавливает семью", "{who} restored the family"),
        _ => trf!("{who}: другое изменение", "{who}: another change"),
    }
}

#[derive(Default, Clone, Copy, PartialEq)]
pub enum Tab {
    #[default]
    Members,
    Library,
    Requests,
    Playtime,
    History,
}

#[derive(Default)]
pub struct FamilyUi {
    pub tab: Tab,
    /// Invite: (whom - SteamID, role).
    invite: (u64, u32),
    pub asked: bool,
    /// Creating a family: its name.
    create: Option<String>,
    rename: Option<String>,
    /// A question before removing a member (or leaving).
    remove: Option<u64>,
    /// The child whose restrictions are open, the edited ones, the search among the games.
    pub rules: Option<(u64, ParentalRules, String)>,
    search: String,
    /// The library: only what is not shared, the newest first.
    excluded: bool,
    by_date: bool,
    /// Whose profiles were already requested for the name.
    asked_names: HashSet<u64>,
    /// Whose game names were already requested.
    asked_apps: HashSet<u32>,
}

fn role_name(role: u32) -> &'static str {
    if role == CHILD {
        tr!("Ребенок", "Child")
    } else {
        tr!("Взрослый", "Adult")
    }
}

fn dim(ui: &mut egui::Ui, text: impl Into<String>) {
    ui.label(RichText::new(text.into()).size(12.0).color(theme::WEAK));
}

impl LauncherApp {
    pub(crate) fn open_family(&mut self) {
        self.close_extras(crate::View::Family);
        self.family_ui.asked = false;
        self.view = crate::View::Family;
    }

    /// Name and avatar of a member; an unknown person is asked for once.
    fn member(&mut self, id: u64, net: &NetState) -> (String, String) {
        let (name, avatar) = crate::pagekit::who(net, id, "");
        if name == crate::social::unknown_name() && id != 0 && self.family_ui.asked_names.insert(id) {
            let _ = self.tx.send(Cmd::Social(crate::social::SocialCmd::Profile(id)));
        }
        (name, avatar)
    }

    pub(crate) fn family_contents(&mut self, ui: &mut egui::Ui, net: &NetState) {
        if !self.family_ui.asked && net.account.is_some() {
            self.family_ui.asked = true;
            let _ = self.tx.send(Cmd::Family);
        }
        theme::page_head(ui, None, tr!("Семья Steam", "Steam Family"), |ui| {
            if theme::text_link(ui, tr!("Обновить", "Refresh")).clicked() {
                let _ = self.tx.send(Cmd::Family);
            }
        });
        let fam = match &net.family_group {
            None => {
                crate::spin::spinner(ui);
                return;
            }
            Some(Err(e)) => {
                theme::empty(ui, theme::icon_friends, tr!("Семья не загрузилась", "The family did not load"), e);
                return;
            }
            Some(Ok(f)) => f.clone(),
        };
        if fam.id.is_empty() {
            self.no_family(ui, net);
            return;
        }
        let adult = fam.adult(net.my_id);
        ui.horizontal(|ui| {
            let waiting = fam.waiting();
            let requests = if waiting > 0 { trf!("Запросы ({waiting})", "Requests ({waiting})") } else { tr!("Запросы", "Requests").into() };
            for (tab, name) in [
                (Tab::Members, tr!("Участники", "Members").to_string()),
                (Tab::Library, tr!("Библиотека", "Library").into()),
                (Tab::Requests, requests),
                (Tab::Playtime, tr!("Время в игре", "Playtime").into()),
                (Tab::History, tr!("История", "History").into()),
            ] {
                theme::tab_value(ui, &mut self.family_ui.tab, tab, name);
                ui.add_space(6.0);
            }
        });
        ui.add_space(8.0);
        if let Some(m) = &net.action_msg {
            ui.label(m);
        }
        egui::ScrollArea::vertical().id_salt(("family", self.family_ui.tab as u8)).auto_shrink([false, false]).show(ui, |ui| match self.family_ui.tab {
            Tab::Members => self.family_members(ui, net, &fam, adult),
            Tab::Library => self.family_library(ui, net, &fam),
            Tab::Requests => self.family_requests(ui, net, &fam, adult),
            Tab::Playtime => self.family_playtime(ui, net, &fam),
            Tab::History => self.family_history(ui, net, &fam),
        });
        self.family_windows(ui.ctx(), net, &fam);
    }

    fn no_family(&mut self, ui: &mut egui::Ui, net: &NetState) {
        theme::empty(
            ui,
            theme::icon_friends,
            tr!("Вы не состоите в семье Steam", "You are not in a Steam Family"),
            tr!(
                "Семья - это до шести человек с общей библиотекой: каждый играет в игры остальных со своими сохранениями и достижениями. Вышедший из семьи год не может вступить в другую.",
                "A family is up to six people with a shared library: everyone plays the others' games with their own saves and achievements. Whoever leaves a family cannot join another one for a year."
            ),
        );
        ui.vertical_centered(|ui| {
            if let Some(m) = &net.action_msg {
                dim(ui, m);
            }
            let Some(name) = &mut self.family_ui.create else {
                if crate::exp::button(ui, tr!("Создать семью...", "Create a family...")).clicked() {
                    self.family_ui.create = Some(String::new());
                }
                ui.add_space(4.0);
                if theme::text_link(ui, tr!("Вступить по приглашению (на сайте Steam)", "Join by invitation (on the Steam website)")).clicked() {
                    crate::util::open_url(ui.ctx(), "https://store.steampowered.com/account/familymanagement");
                }
                return;
            };
            ui.add(egui::TextEdit::singleline(name).hint_text(tr!("Название семьи", "Family name")).desired_width(260.0).char_limit(64));
            ui.add_space(4.0);
            let ok = !name.trim().is_empty();
            if ui.add_enabled_ui(ok, |ui| theme::accent_button(ui, tr!("Создать семью", "Create the family"))).inner.clicked() {
                let _ = self.tx.send(Cmd::FamilyDo(Do::Create(name.trim().to_string())));
                self.family_ui.create = None;
            } else if theme::text_link(ui, tr!("Отмена", "Cancel")).clicked() {
                self.family_ui.create = None;
            }
        });
    }

    fn family_members(&mut self, ui: &mut egui::Ui, net: &NetState, fam: &Family, adult: bool) {
        ui.horizontal(|ui| {
            ui.label(RichText::new(crate::richtext::fix(ui, &fam.name)).font(theme::semibold(19.0)).color(Color32::WHITE));
            if adult && crate::exp::small_button(ui, tr!("Изменить название...", "Change the name...")).clicked() {
                self.family_ui.rename = Some(fam.name.clone());
            }
            let all = fam.members.len() + fam.free_spots as usize;
            dim(ui, trf!("занято мест: {} из {all}", "{} of {all} spots taken", fam.members.len()));
        });
        ui.add_space(8.0);
        let mut profile = None;
        for m in &fam.members {
            let (name, avatar) = self.member(m.steamid, net);
            let me = Some(m.steamid) == net.my_id;
            let games = fam.games.iter().filter(|g| g.excluded == 0 && g.owners.contains(&m.steamid)).count();
            egui::Frame::none().fill(theme::CARD()).inner_margin(egui::Margin::symmetric(12.0, 9.0)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    let (r, resp) = ui.allocate_exact_size(egui::vec2(42.0, 42.0), egui::Sense::click());
                    crate::looks::person(ui, r, m.steamid, &avatar);
                    if resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tr!("Профиль", "Profile")).clicked() {
                        profile = Some(m.steamid);
                    }
                    ui.add_space(4.0);
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(crate::richtext::fix(ui, &name)).size(14.5).color(Color32::WHITE));
                            ui.label(RichText::new(role_name(m.role)).size(12.0).color(theme::LIGHT_BLUE));
                            if me {
                                dim(ui, tr!("это вы", "you"));
                            }
                        });
                        dim(ui, trf!("Общих игр: {games} · в семье с {}", "Shared games: {games} · in the family since {}", crate::util::fmt_date(m.joined)));
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if (adult || me) && crate::exp::small_button(ui, if me { tr!("Выйти из семьи...", "Leave the family...") } else { tr!("Исключить...", "Remove...") }).clicked() {
                            self.family_ui.remove = Some(m.steamid);
                        }
                        if let Some(rules) = fam.rules.get(&m.steamid) {
                            if ui.small_button(tr!("Ограничения...", "Restrictions...")).clicked() {
                                self.family_ui.rules = Some((m.steamid, rules.clone(), String::new()));
                            }
                            dim(ui, if rules.enabled { tr!("ограничения включены", "restricted") } else { tr!("без ограничений", "no restrictions") });
                        }
                    });
                });
            });
            ui.add_space(4.0);
        }
        if let Some(id) = profile {
            self.open_profile(id, net);
        }
        if !fam.pending.is_empty() {
            ui.add_space(10.0);
            theme::caps_title(ui, tr!("Отправленные приглашения", "Sent invitations"), Some(fam.pending.len()));
            for (id, role) in &fam.pending {
                let (name, _) = self.member(*id, net);
                ui.horizontal(|ui| {
                    ui.label(format!("{} ({})", crate::richtext::fix(ui, &name), role_name(*role)));
                    if adult && crate::exp::small_button(ui, tr!("Отменить", "Cancel")).clicked() {
                        let _ = self.tx.send(Cmd::FamilyDo(Do::Uninvite(*id)));
                    }
                });
            }
        }
        if !adult || fam.free_spots == 0 {
            return;
        }
        ui.add_space(12.0);
        theme::caps_title(ui, tr!("Пригласить в семью", "Invite to the family"), None);
        ui.add_space(4.0);
        let mut friends: Vec<(u64, String)> = {
            use crate::util::Shared as _;
            let roster = net.roster.reading();
            let free = roster.values().filter(|f| f.is_friend() && !fam.members.iter().any(|m| m.steamid == f.steam_id) && !fam.pending.iter().any(|p| p.0 == f.steam_id));
            free.map(|f| (f.steam_id, f.persona_name.clone().unwrap_or_else(crate::social::unknown_name))).collect()
        };
        friends.sort_by_cached_key(|a| a.1.to_lowercase());
        let inv = &mut self.family_ui.invite;
        inv.1 = inv.1.max(1);
        ui.horizontal(|ui| {
            let chosen = friends.iter().find(|(id, _)| *id == inv.0).map_or(tr!("Выберите друга", "Choose a friend").to_string(), |(_, n)| n.clone());
            egui::ComboBox::from_id_salt("family_invite").width(220.0).selected_text(chosen).show_ui(ui, |ui| {
                for (id, n) in &friends {
                    ui.selectable_value(&mut inv.0, *id, n);
                }
            });
            theme::segment(ui, &mut inv.1, &[(1, role_name(1)), (CHILD, role_name(CHILD))]);
            ui.add_enabled_ui(inv.0 != 0, |ui| {
                if crate::exp::button(ui, tr!("Отправить приглашение", "Send the invitation")).clicked() {
                    let _ = self.tx.send(Cmd::FamilyDo(Do::Invite(inv.0, inv.1)));
                    inv.0 = 0;
                }
            });
        });
        dim(ui, tr!("Вступивший получит доступ к общей библиотеке, а его игры станут доступны остальным. Детям взрослые могут ограничить игры, магазин и время.", "Whoever joins gets the shared library, and their games become available to the others. For children adults can limit games, the store and the time."));
    }

    fn family_library(&mut self, ui: &mut egui::Ui, net: &NetState, fam: &Family) {
        let ui_state = &mut self.family_ui;
        let hidden = fam.games.iter().filter(|g| g.excluded != 0).count();
        ui.horizontal(|ui| {
            theme::segment(ui, &mut ui_state.excluded, &[(false, &trf!("Общие ({})", "Included ({})", fam.games.len() - hidden)), (true, &trf!("Не общие ({hidden})", "Excluded ({hidden})"))]);
            theme::segment(ui, &mut ui_state.by_date, &[(false, tr!("По имени", "A-Z")), (true, tr!("Новые", "Date acquired"))]);
            theme::search_field(ui, &mut ui_state.search, tr!("Поиск", "Search"), 200.0);
        });
        ui.add_space(8.0);
        let find = ui_state.search.trim().to_lowercase();
        let mut games: Vec<&Game> = fam.games.iter().filter(|g| (g.excluded != 0) == ui_state.excluded && (find.is_empty() || g.name.to_lowercase().contains(&find))).collect();
        if ui_state.by_date {
            games.sort_by_key(|g| std::cmp::Reverse(g.acquired));
        }
        if games.is_empty() {
            theme::empty(ui, theme::icon_grid, tr!("Игр нет", "No games"), "");
            return;
        }
        let names: HashMap<u64, String> = fam.members.iter().map(|m| (m.steamid, self.member(m.steamid, net).0)).collect();
        let gap = 10.0;
        let cols = ((ui.available_width() + gap) / (120.0 + gap)).floor().max(1.0) as usize;
        let w = (ui.available_width() - gap * (cols - 1) as f32) / cols as f32;
        ui.spacing_mut().item_spacing = egui::vec2(gap, gap);
        for row in games.chunks(cols) {
            ui.horizontal(|ui| {
                for g in row {
                    let resp = theme::game_tile(ui, egui::vec2(w, w * 1.5), &g.art, &g.name);
                    if g.owners.len() > 1 && ui.is_rect_visible(resp.rect) {
                        let at = egui::Rect::from_min_size(resp.rect.right_bottom() - egui::vec2(30.0, 24.0), egui::vec2(24.0, 18.0));
                        ui.painter().rect_filled(at, 2.0, Color32::from_black_alpha(200));
                        ui.painter().text(at.center(), egui::Align2::CENTER_CENTER, g.owners.len(), theme::semibold(12.0), Color32::WHITE);
                    }
                    let who: Vec<&str> = g.owners.iter().filter_map(|o| names.get(o)).map(String::as_str).collect();
                    let tip = format!("{}\n{}", g.name, trf!("Есть у: {}", "Owned by: {}", who.join(", ")));
                    if resp.on_hover_text(tip).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        crate::storewin::ask(crate::storewin::UiReq::Store(g.appid));
                    }
                }
            });
        }
    }

    fn family_requests(&mut self, ui: &mut egui::Ui, net: &NetState, fam: &Family, adult: bool) {
        if fam.asks.is_empty() && fam.purchases.is_empty() {
            theme::empty(ui, theme::icon_info, tr!("Запросов нет", "No requests"), tr!("Здесь появится просьба ребенка о покупке, о лишнем часе игры или о доступе к разделу Steam.", "A child's request for a purchase, for more time to play or for a part of Steam appears here."));
            return;
        }
        let mut send = None;
        for a in &fam.asks {
            let (name, avatar) = self.member(a.child, net);
            let what = if a.features == 0 {
                tr!("больше времени для игр", "more time to play").to_string()
            } else {
                let (store, community, profile, friends) = a.parts();
                let parts: Vec<&str> = [(store, tr!("магазин", "the store")), (community, tr!("сообщество", "the community")), (profile, tr!("профиль", "the profile")), (friends, tr!("друзья и чат", "friends and chat"))]
                    .into_iter()
                    .filter_map(|(on, t)| on.then_some(t))
                    .collect();
                if parts.is_empty() { tr!("доступ к разделу Steam", "a part of Steam").into() } else { parts.join(", ") }
            };
            request_row(ui, a.child, &avatar, &name, &trf!("Просит: {what}", "Asks for: {what}"), a.time.into(), |ui| {
                if !adult {
                    return;
                }
                if crate::exp::small_button(ui, tr!("Отказать", "Decline")).clicked() {
                    send = Some(Do::Answer(a.clone(), None));
                }
                for (name, hours) in [(tr!("На сутки", "For a day"), 24), (tr!("На 3 часа", "For 3 hours"), 3), (tr!("На час", "For an hour"), 1)] {
                    if crate::exp::small_button(ui, name).clicked() {
                        send = Some(Do::Answer(a.clone(), Some(hours * 3600)));
                    }
                }
            });
        }
        for p in &fam.purchases {
            let (name, avatar) = self.member(p.who, net);
            let text = trf!("Просит купить, товаров: {}", "Asks to buy, items: {}", p.count);
            request_row(ui, p.who, &avatar, &name, &text, p.time, |ui| {
                if !p.open {
                    dim(ui, tr!("закрыт", "closed"));
                    return;
                }
                if (adult || Some(p.who) == net.my_id) && theme::text_link(ui, tr!("Посмотреть и оплатить на сайте", "View and pay on the website")).clicked() {
                    crate::util::open_url(ui.ctx(), format!("https://store.steampowered.com/cart/purchaserequest/{}/{}", fam.id, p.id));
                }
                if adult && crate::exp::small_button(ui, tr!("Отказать", "Decline")).clicked() {
                    send = Some(Do::DeclinePurchase(p.id));
                }
            });
        }
        if let Some(d) = send {
            let _ = self.tx.send(Cmd::FamilyDo(d));
        }
    }

    fn family_playtime(&mut self, ui: &mut egui::Ui, net: &NetState, fam: &Family) {
        dim(ui, tr!("Время в чужих играх из общей библиотеки (Steam считает его для каждого участника).", "Time in other members' games from the shared library (Steam counts it for each member)."));
        ui.add_space(6.0);
        if fam.plays.is_empty() {
            theme::empty(ui, theme::icon_clock, tr!("Никто еще не играл в общие игры", "Nobody has played the shared games yet"), "");
            return;
        }
        // Names that are neither in the common library nor in the cache - ask Steam once.
        let known: HashMap<u32, &str> = fam.games.iter().filter(|g| !g.name.is_empty()).map(|g| (g.appid, g.name.as_str())).collect();
        let shown = &fam.plays[..fam.plays.len().min(80)];
        let unknown: Vec<u32> = shown.iter().map(|p| p.appid).filter(|a| !known.contains_key(a) && !net.app_names.contains_key(a) && self.family_ui.asked_apps.insert(*a)).collect();
        if !unknown.is_empty() {
            let _ = self.tx.send(Cmd::ResolveApps(unknown));
        }
        ui.spacing_mut().item_spacing.y = 3.0;
        for p in shown {
            let game = known.get(&p.appid).map(|n| n.to_string()).or_else(|| net.app_names.get(&p.appid).cloned()).unwrap_or_else(|| trf!("Игра {}", "Game {}", p.appid));
            let (who, _) = self.member(p.steamid, net);
            let (r, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 46.0), egui::Sense::click());
            if !ui.is_rect_visible(r) {
                continue;
            }
            ui.painter().rect_filled(r, 0.0, if resp.hovered() { theme::BUTTON() } else { theme::CARD() });
            let pic = egui::Rect::from_min_size(r.min + egui::vec2(6.0, 5.0), egui::vec2(96.0, 36.0));
            theme::game_pic(ui, pic, &format!("https://cdn.akamai.steamstatic.com/steam/apps/{}/capsule_184x69.jpg", p.appid), &game);
            let right = ui.painter().text(r.right_center() + egui::vec2(-12.0, -9.0), egui::Align2::RIGHT_CENTER, trf!("{:.1} ч", "{:.1} h", p.seconds as f64 / 3600.0), theme::semibold(13.0), theme::TEXT);
            let last = ui.painter().text(r.right_center() + egui::vec2(-12.0, 9.0), egui::Align2::RIGHT_CENTER, trf!("последний раз {}", "last time {}", crate::util::fmt_date(p.latest)), egui::FontId::proportional(11.0), theme::DIM);
            let (x, w) = (pic.right() + 12.0, right.left().min(last.left()) - pic.right() - 24.0);
            for (text, size, color, y) in [(game, 13.5, Color32::WHITE, 6.0), (who, 11.5, theme::LIGHT_BLUE, 25.0)] {
                let g = theme::fit_line(ui, &crate::richtext::fix(ui, &text), egui::FontId::proportional(size), color, w);
                ui.painter().galley(egui::pos2(x, r.top() + y), g, color);
            }
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                crate::storewin::ask(crate::storewin::UiReq::Store(p.appid));
            }
        }
    }

    fn family_history(&mut self, ui: &mut egui::Ui, net: &NetState, fam: &Family) {
        if fam.history.is_empty() {
            theme::empty(ui, theme::icon_clock, tr!("История пуста", "The history is empty"), "");
            return;
        }
        for c in &fam.history {
            let who = if c.who == 0 { tr!("Поддержка Steam", "Steam Support").to_string() } else { self.member(c.who, net).0 };
            let whom = if c.whom == 0 { String::new() } else { self.member(c.whom, net).0 };
            ui.horizontal(|ui| {
                ui.add_sized([130.0, 20.0], egui::Label::new(RichText::new(crate::comments::date(c.time)).size(12.0).color(theme::WEAK)).truncate());
                ui.add(egui::Label::new(crate::richtext::fix(ui, &change_text(c, &who, &whom))).wrap());
            });
        }
    }

    fn family_windows(&mut self, ctx: &egui::Context, net: &NetState, fam: &Family) {
        if let Some(name) = &mut self.family_ui.rename {
            let (mut close, mut save) = (theme::esc(ctx), false);
            theme::dialog(ctx, "family_name", tr!("Название семьи", "Family name"), 380.0, |ui| {
                ui.add(egui::TextEdit::singleline(name).desired_width(f32::INFINITY).char_limit(64));
                theme::dialog_buttons(ui, |ui| {
                    save = theme::accent_button(ui, tr!("Сохранить", "Save")).clicked() && !name.trim().is_empty();
                    close |= save || ui.button(tr!("Отмена", "Cancel")).clicked();
                });
            });
            if save {
                let _ = self.tx.send(Cmd::FamilyDo(Do::Rename(name.trim().to_string())));
            }
            if close {
                self.family_ui.rename = None;
            }
        }
        if let Some(id) = self.family_ui.remove {
            let me = Some(id) == net.my_id;
            let (name, _) = self.member(id, net);
            let (mut close, mut yes) = (theme::esc(ctx), false);
            theme::dialog(ctx, "family_remove", if me { tr!("Выйти из семьи?", "Leave the family?") } else { tr!("Исключить из семьи?", "Remove from the family?") }, 440.0, |ui| {
                if !me {
                    ui.label(RichText::new(crate::richtext::fix(ui, &name)).font(theme::semibold(15.0)).color(Color32::WHITE));
                }
                ui.label(tr!("Доступ к общим играм пропадет сразу. Год после выхода нельзя вступить в другую семью, а освободившееся место год нельзя занять.", "Access to the shared games ends at once. For a year one cannot join another family, and the freed spot stays closed for a year."));
                theme::dialog_buttons(ui, |ui| {
                    yes = ui.button(RichText::new(if me { tr!("Выйти", "Leave") } else { tr!("Исключить", "Remove") }).color(theme::ERROR)).clicked();
                    close |= yes || ui.button(tr!("Отмена", "Cancel")).clicked();
                });
            });
            if yes {
                let _ = self.tx.send(Cmd::FamilyDo(Do::Remove(id)));
            }
            if close {
                self.family_ui.remove = None;
            }
        }
        let Some((id, mut rules, mut find)) = self.family_ui.rules.take() else { return };
        let (name, _) = self.member(id, net);
        let (mut close, mut save) = (theme::esc(ctx), false);
        let changed = fam.rules.get(&id) != Some(&rules);
        theme::dialog(ctx, "family_rules", &trf!("Ограничения: {name}", "Restrictions: {name}"), 640.0, |ui| {
            rules_form(ui, fam, &mut rules, &mut find);
            theme::dialog_buttons(ui, |ui| {
                ui.add_enabled_ui(changed, |ui| save = crate::exp::button(ui, tr!("Сохранить", "Save")).clicked());
                close |= save || ui.button(tr!("Отмена", "Cancel")).clicked();
            });
        });
        if save {
            let _ = self.tx.send(Cmd::FamilyDo(Do::Rules(id, Box::new(rules))));
        } else if !close {
            self.family_ui.rules = Some((id, rules, find));
        }
    }
}

fn request_row(ui: &mut egui::Ui, id: u64, avatar: &str, name: &str, text: &str, time: u64, buttons: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::none().fill(theme::CARD()).inner_margin(egui::Margin::symmetric(12.0, 8.0)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(egui::vec2(36.0, 36.0), egui::Sense::hover());
            crate::looks::person(ui, r, id, avatar);
            ui.add_space(4.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.label(RichText::new(crate::richtext::fix(ui, name)).size(14.0).color(Color32::WHITE));
                dim(ui, format!("{text} · {}", crate::comments::date(time)));
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), buttons);
        });
    });
    ui.add_space(4.0);
}

/// What a child may do.
fn rules_form(ui: &mut egui::Ui, fam: &Family, r: &mut ParentalRules, find: &mut String) {
    theme::switch(ui, true, &mut r.enabled, tr!("Ограничить этот аккаунт", "Restrict this account"));
    let on = r.enabled;
    egui::ScrollArea::vertical().max_height((ui.ctx().screen_rect().height() - 230.0).clamp(160.0, 480.0)).show(ui, |ui| {
        ui.add_enabled_ui(on, |ui| {
            crate::pagekit::form_section(ui, tr!("Разделы Steam", "Parts of Steam"));
            for (value, name) in [
                (&mut r.store, tr!("Магазин", "Store")),
                (&mut r.community, tr!("Материалы сообщества", "Community content")),
                (&mut r.friends, tr!("Друзья, чат и группы", "Friends, chat and groups")),
                (&mut r.profile, tr!("Профиль, скриншоты и достижения", "Profile, screenshots and achievements")),
            ] {
                theme::switch(ui, on, value, name);
            }
            crate::pagekit::form_section(ui, tr!("Игры", "Games"));
            theme::segment(ui, &mut r.all_games, &[(true, tr!("Все игры", "All games")), (false, tr!("Только выбранные", "Only chosen ones"))]);
            if !r.all_games {
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    theme::search_field(ui, find, tr!("Поиск", "Search"), 240.0);
                    dim(ui, trf!("выбрано: {}", "chosen: {}", r.games.len()));
                });
                let q = find.trim().to_lowercase();
                let games: Vec<&Game> = fam.games.iter().filter(|g| q.is_empty() || g.name.to_lowercase().contains(&q)).collect();
                ui.spacing_mut().item_spacing.y = 0.0;
                egui::ScrollArea::vertical().id_salt("family_rules_games").max_height(190.0).show_rows(ui, 24.0, games.len(), |ui, rows| {
                    for g in &games[rows] {
                        let mut yes = r.games.contains(&g.appid);
                        if ui.add_sized([ui.available_width(), 24.0], egui::SelectableLabel::new(yes, "")).clicked() {
                            yes = !yes;
                            if yes {
                                r.games.insert(g.appid);
                            } else {
                                r.games.remove(&g.appid);
                            }
                        }
                        let at = ui.min_rect().left_bottom() + egui::vec2(8.0, -12.0);
                        let mark = if yes { "✔ " } else { "    " };
                        ui.painter().text(at, egui::Align2::LEFT_CENTER, format!("{mark}{}", g.name), egui::FontId::proportional(13.0), theme::TEXT);
                    }
                });
                ui.spacing_mut().item_spacing.y = 6.0;
            }
            crate::pagekit::form_section(ui, tr!("Время в игре", "Playtime"));
            theme::switch(ui, on, &mut r.limit_time, tr!("Ограничить время", "Limit the time"));
            if r.limit_time {
                dim(ui, tr!("Синие клетки - когда можно играть, клетка - полчаса. Нажмите или проведите мышью. Справа - сколько часов в день.", "Blue cells are when playing is allowed, a cell is half an hour. Click or drag. On the right - how many hours a day."));
                let names = [tr!("Вс", "Sun"), tr!("Пн", "Mon"), tr!("Вт", "Tue"), tr!("Ср", "Wed"), tr!("Чт", "Thu"), tr!("Пт", "Fri"), tr!("Сб", "Sat")];
                for i in [1, 2, 3, 4, 5, 6, 0] {
                    day_row(ui, names[i], i, &mut r.days[i]);
                }
            }
        });
    });
}

fn day_row(ui: &mut egui::Ui, name: &str, i: usize, day: &mut steam::steam_client::PlayDay) {
    ui.horizontal(|ui| {
        ui.add_sized([26.0, 20.0], egui::Label::new(name));
        let w = (ui.available_width() - 100.0).max(150.0);
        let (r, resp) = ui.allocate_exact_size(egui::vec2(w, 18.0), egui::Sense::click_and_drag());
        let cell = w / 48.0;
        let under = resp.interact_pointer_pos().or(resp.hover_pos()).map(|p| (((p.x - r.left()) / cell) as usize).min(47));
        // The first cell of a drag decides whether it allows or forbids.
        let id = ui.id().with(("day", i));
        let pressed = resp.is_pointer_button_down_on();
        if let Some(n) = under {
            if pressed {
                let allow = ui.data(|d| d.get_temp::<bool>(id)).unwrap_or(day.hours >> n & 1 == 0);
                ui.data_mut(|d| d.insert_temp(id, allow));
                day.hours = if allow { day.hours | 1 << n } else { day.hours & !(1 << n) };
            }
        }
        // The button may be released outside of the row.
        if !pressed {
            ui.data_mut(|d| d.remove::<bool>(id));
        }
        for n in 0..48 {
            let c = egui::Rect::from_min_size(r.min + egui::vec2(cell * n as f32, 0.0), egui::vec2(cell - if n % 2 == 1 { 1.5 } else { 0.5 }, r.height()));
            ui.painter().rect_filled(c, 0.0, if day.hours >> n & 1 == 1 { theme::ACCENT() } else { theme::BUTTON() });
        }
        if let Some(n) = under {
            resp.on_hover_text(format!("{}:{:02} - {}:{:02}", n / 2, n % 2 * 30, n.div_ceil(2), (n + 1) % 2 * 30));
        }
        let mut hours = day.minutes as f32 / 60.0;
        if ui.add(egui::DragValue::new(&mut hours).range(0.0..=24.0).speed(0.1).fixed_decimals(1).suffix(tr!(" ч", " h"))).changed() {
            day.minutes = (hours * 60.0).round() as u32;
        }
    });
}

/// A family that does not exist, to look at the pages (only the tour of the sections).
pub fn sample(me: u64, others: [u64; 3]) -> Family {
    let [adult, child, asked] = others;
    let now = crate::util::unix_now();
    let game = |appid, name: &str, owners: &[u64], excluded| {
        let v = serde_json::json!({ "apps": [{ "appid": appid, "name": name, "owner_steamids": owners, "exclude_reason": excluded }] });
        parse_games(&v).remove(0)
    };
    let mut days = ParentalRules { enabled: true, store: true, limit_time: true, ..Default::default() };
    days.games.extend([620, 400]);
    days.days[1] = steam::steam_client::PlayDay { hours: 0x3F_0000_0000, minutes: 120 };
    Family {
        id: "1".into(),
        name: "Family".into(),
        free_spots: 3,
        members: [(me, 1), (adult, 1), (child, CHILD)].map(|(steamid, role)| Member { steamid, role, joined: now - 90 * 86400 }).into(),
        games: vec![game(70, "Half-Life", &[me, adult], 0), game(400, "Portal", &[me], 0), game(620, "Portal 2", &[adult], 0), game(550, "Left 4 Dead 2", &[me, adult, child], 0), game(730, "Counter-Strike 2", &[me], 3)],
        plays: vec![Play { steamid: child, appid: 620, seconds: 9000, latest: now - 3600 }, Play { steamid: adult, appid: 400, seconds: 3000, latest: now - 99999 }],
        pending: vec![(asked, CHILD)],
        history: [(1, 0), (4, adult), (15, child), (17, child), (14, 0)].map(|(kind, whom)| Change { time: now - 86400 * u64::from(kind), who: me, kind, whom, name: "Family".into() }).into(),
        purchases: vec![Purchase { id: 1, who: child, time: now - 7200, count: 1, open: true }],
        asks: vec![ParentalAsk { id: 1, child, time: now as u32 - 600, features: 0 }, ParentalAsk { id: 2, child, time: now as u32 - 900, features: 0b10010 }],
        rules: HashMap::from([(child, days)]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn answers_of_steam() {
        let g = parse_group(&json!({ "name": "F", "free_spots": 4, "members": [{ "steamid": "76561198000000001", "role": 1, "time_joined": 5 }, { "steamid": "76561198000000002", "role": 2 }], "pending_invites": [{ "steamid": "76561198000000003", "role": 2 }] }));
        assert!(g.adult(Some(76561198000000001)) && !g.adult(Some(76561198000000002)) && !g.adult(None));
        assert_eq!((g.members.len(), g.free_spots, g.pending[0].1), (2, 4, 2));
        let games = parse_games(&json!({ "apps": [{ "appid": 2, "name": "b", "capsule_filename": "../x.jpg" }, { "appid": 1, "name": "A", "owner_steamids": ["7"], "exclude_reason": 3, "capsule_filename": "ab/c.jpg" }] }));
        assert_eq!(games.iter().map(|g| g.appid).collect::<Vec<_>>(), [1, 2]);
        assert!(games[0].art.ends_with("/1/ab/c.jpg") && games[1].art.ends_with("/2/library_600x900.jpg"));
        let h = parse_history(&json!({ "changes": [
            { "timestamp": "10", "actor_steamid": "76561198000000001", "type": 17, "body": "{\"steamid\":\"76561198000000002\"}" },
            { "timestamp": "20", "actor_steamid": "76561198000000001", "type": 2, "body": "{\"family_name\":\"N\"}" },
            { "timestamp": "5", "actor_steamid": "76561198000000001", "type": 99, "body": "not json" } ] }));
        assert_eq!(h[0], Change { time: 20, who: 76561198000000001, kind: 2, whom: 0, name: "N".into() });
        assert_eq!(h[1].whom, 76561198000000002);
        let p = parse_purchases(&json!({ "requests": [{ "request_id": "1", "is_completed": true, "time_requested": 9 }, { "request_id": "2", "requested_packageids": [5, 6], "time_requested": 3 }] }));
        assert_eq!((p[0].id, p[0].count, p[0].open, p[1].open), (2, 2, true, false));
    }

    #[test]
    fn nothing_breaks_on_garbage() {
        for v in [json!(null), json!([]), json!({ "apps": 5, "members": {}, "changes": [null], "requests": [1], "entries": "x" })] {
            parse_group(&v);
            parse_games(&v);
            parse_plays(&v);
            parse_history(&v);
            parse_purchases(&v);
        }
    }

    #[test]
    #[ignore]
    fn family_live() {
        tokio::runtime::Runtime::new().unwrap().block_on(async {
            let mut c = SteamClient::new();
            c.restore_session().await.unwrap();
            let me = c.steam_id().unwrap();
            let f = load(&c, me).await.unwrap();
            println!("in a family: {}, members {}, games {}, playtime {}, history {}, requests {}", !f.id.is_empty(), f.members.len(), f.games.len(), f.plays.len(), f.history.len(), f.waiting());
            println!("own restrictions: {}", c.parental_rules(me).await.unwrap().enabled);
        });
    }
}
