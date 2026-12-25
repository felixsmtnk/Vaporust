//! More of a group: its events, inviting friends, the tools of its owner and officers
//! (announcements, events, members, join requests, history, profile, rights).
//! Everything that writes goes through [`Do`] and is guarded by the experimental switch.

use crate::grouppage::base as site;
use std::collections::HashSet;
use std::sync::Arc;

use eframe::egui::{self, Color32, RichText};
use steam::steam_client::SteamClient;

use crate::net::{Cmd, NetState};
use crate::pagekit;
use crate::theme::{self, QuietImage as _};
use crate::util::{attr, between};

/// What of a group is loaded.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum What {
    /// Events of a month: year, month from 1.
    Events(i32, u32),
    /// Members to manage, with this text in the name.
    Members(String),
    Requests,
    History(u32),
    Profile,
    Rights,
}

#[derive(Clone, Debug)]
pub enum Data {
    Events(Vec<Event>),
    People(Vec<Person>),
    /// (what, when, the rest of the line).
    History(Vec<(String, String, String)>),
    Form(Vec<Field>),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Event {
    pub id: u64,
    pub title: String,
    pub kind: u32,
    pub start: u64,
    pub text: String,
    pub appid: u32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Person {
    pub id: u64,
    pub name: String,
    pub avatar: String,
    /// "Officer", "Moderator", "Member"; empty - it cannot be changed.
    pub rank: String,
    pub can_kick: bool,
}

/// A field of a form of the site: everything the form has goes back when it is saved.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Field {
    pub name: String,
    pub value: String,
    pub hidden: bool,
    /// Values to choose from: (value, text).
    pub options: Vec<(String, String)>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct NewEvent {
    pub name: String,
    /// Index in [`kinds`].
    pub kind: usize,
    pub appid: u32,
    pub server: String,
    pub password: String,
    pub notes: String,
    /// "25.12.2026", "18:30".
    pub day: String,
    pub time: String,
}

#[derive(Clone, Debug)]
pub enum Do {
    Announce { title: String, body: String },
    Event(NewEvent),
    Kick(u64),
    /// Member - officer - member: Steam has one switch.
    Rank(u64),
    /// Answer join requests; no numbers - all of them.
    Requests { ids: Vec<u32>, yes: bool },
    /// The profile or the rights with all the fields of the form.
    Save(What, Vec<(String, String)>),
    Invite(Vec<u64>),
}

/// Kinds of events people can plan: (name of the site, title).
pub fn kinds() -> [(&'static str, &'static str); 10] {
    [
        ("GameEvent", tr!("Игра", "Play a game")),
        ("ChatEvent", tr!("Чат", "Chat")),
        ("BroadcastEvent", tr!("Трансляция", "Live broadcast")),
        ("PartyEvent", tr!("Вечеринка", "Party")),
        ("MeetingEvent", tr!("Встреча", "Meeting")),
        ("SpecialCauseEvent", tr!("Благотворительность", "Special cause")),
        ("MusicAndArtsEvent", tr!("Музыка и искусство", "Music or art")),
        ("SportsEvent", tr!("Спорт", "Sport")),
        ("TripEvent", tr!("Поездка", "Trip")),
        ("OtherEvent", tr!("Другое", "Something else")),
    ]
}

/// The title of an event kind as Steam numbers them.
fn kind_name(kind: u32) -> &'static str {
    match kind {
        2 => kinds()[0].1,
        9 => kinds()[1].1,
        11 => tr!("Фестиваль", "Festival"),
        3 => kinds()[3].1,
        4 => kinds()[4].1,
        5 => kinds()[5].1,
        6 => kinds()[6].1,
        7 => kinds()[7].1,
        8 => kinds()[8].1,
        12..=14 => tr!("Обновление", "Update"),
        20 => tr!("Распродажа", "Sale"),
        28 => tr!("Новость", "News"),
        _ => tr!("Событие", "Event"),
    }
}

// ---------- reading ----------

/// The form whose address ends with this: its fields in order.
pub fn parse_form(html: &str, action: &str) -> Vec<Field> {
    let form = html.split("<form").skip(1).find(|f| f.split('>').next().is_some_and(|t| attr(t, "action").is_some_and(|a| a.trim_end_matches('/').ends_with(action))));
    let Some(form) = form.map(|f| f.split("</form>").next().unwrap_or(f)) else { return Vec::new() };
    let mut out: Vec<Field> = Vec::new();
    for part in form.split('<').skip(1) {
        let tag = part.split('>').next().unwrap_or(part);
        let kind = tag.split_whitespace().next().unwrap_or("");
        match kind {
            "input" => {
                let (Some(name), t) = (attr(tag, "name"), attr(tag, "type").unwrap_or_default()) else { continue };
                let value = attr(tag, "value").unwrap_or_default();
                let on = tag.contains(" checked") || tag.contains(" CHECKED");
                match t.as_str() {
                    "submit" | "button" | "image" | "file" => {}
                    "checkbox" if !on => {}
                    // Rights this group cannot give now.
                    "radio" if tag.contains(" disabled") && !on => {}
                    "radio" => match out.iter_mut().find(|f| f.name == name) {
                        Some(f) => {
                            f.options.push((value.clone(), String::new()));
                            if on {
                                f.value = value;
                            }
                        }
                        None => out.push(Field { name, value: if on { value.clone() } else { String::new() }, options: vec![(value, String::new())], hidden: false }),
                    },
                    _ => out.push(Field { name, value, hidden: t == "hidden", options: Vec::new() }),
                }
            }
            "textarea" => {
                let Some(name) = attr(tag, "name") else { continue };
                // The text runs to the closing tag; it may hold no other tags, only codes of Steam.
                let value = form.split_once(tag).and_then(|x| between(x.1, ">", "</textarea>")).unwrap_or("");
                out.push(Field { name, value: crate::util::html_unescape(value), ..Default::default() });
            }
            "select" => {
                let Some(name) = attr(tag, "name") else { continue };
                let list = form.split_once(tag).map_or("", |x| x.1.split("</select>").next().unwrap_or(""));
                let mut f = Field { name, ..Default::default() };
                for (i, o) in list.split("<option").skip(1).enumerate() {
                    let t = o.split('>').next().unwrap_or("");
                    let text = crate::util::html_unescape(o.split_once('>').map_or("", |x| x.1.split('<').next().unwrap_or(""))).trim().to_string();
                    let v = attr(t, "value").unwrap_or_else(|| text.clone());
                    if i == 0 || t.contains("selected") {
                        f.value = v.clone();
                    }
                    f.options.push((v, text));
                }
                out.push(f);
            }
            _ => {}
        }
    }
    out
}

/// The page with members to manage, or with the people who ask to join.
pub fn parse_people(html: &str) -> Vec<Person> {
    let mut seen = HashSet::new();
    html.split("data-miniprofile=\"")
        .skip(1)
        .filter_map(|b| {
            let account: u64 = b.split('"').next()?.parse().ok()?;
            let name = crate::store::plain_text(between(b, "linkFriend", "</a>").and_then(|x| x.split_once('>')).map(|x| x.1)?).trim().to_string();
            let rank = between(b, "rankIcon_", ">").and_then(|x| between(x, "rankIcon", ".gif")).unwrap_or("").to_string();
            (!name.is_empty() && seen.insert(account)).then(|| Person {
                id: account + crate::social::STEAMID64_BASE,
                name,
                avatar: between(b, "<img src=\"", "\"").map(crate::util::html_unescape).filter(|u| crate::chatfmt::trusted_image(u)).unwrap_or_default(),
                rank,
                can_kick: b.contains("ManageMembers_Kick"),
            })
        })
        .collect()
}

pub fn parse_history(html: &str) -> Vec<(String, String, String)> {
    let text = |s: &str| crate::store::one_line(s);
    html.split("class=\"historyItem")
        .skip(1)
        .filter_map(|b| {
            let b = b.split("</div> <div class=\"group_paging").next()?;
            let what = text(between(b, "class=\"historyShort\">", "</span>")?);
            let when = text(between(b, "class=\"historyDate\">", "</span>")?);
            // After the second dash: who did it to whom.
            let rest = b.rsplit_once("class=\"historyDash\"").and_then(|x| x.1.split_once("</span>")).map_or("", |x| x.1);
            Some((what, when, text(rest.split("</div>").next().unwrap_or(rest))))
        })
        .take(200)
        .collect()
}

/// Numbers and titles of the events in the monthly feed.
pub fn parse_feed(xml: &str) -> Vec<(u64, String)> {
    xml.split("vent eventID=\"")
        .skip(1)
        .filter_map(|p| {
            let id = p.split('"').next()?.parse().ok()?;
            let title = between(p, "class=\"headlineLink\"", "</a>").and_then(|x| x.split_once('>')).map(|x| crate::store::plain_text(x.1).trim().to_string())?;
            Some((id, title))
        })
        .collect()
}

async fn events(client: &SteamClient, url: &str, clan: u32, year: i32, month: u32) -> Result<Vec<Event>, String> {
    let l = crate::lang::steam();
    let web = crate::webapi::web_session(client).await?;
    let xml = web.get_text(&format!("{}/events?content_only=true&action=eventFeed&month={month}&year={year}&l={l}", site(url))).await.map_err(|e| format!("{e:#}"))?;
    let list = parse_feed(&xml);
    if list.is_empty() {
        return Ok(Vec::new());
    }
    // The feed has only the text of the time in the zone of the site; the store tells it as a number.
    let http = steam::core::net::steam_web_client().map_err(|e| e.to_string())?;
    let ids = list.iter().take(60).map(|e| e.0.to_string()).collect::<Vec<_>>().join(",");
    let clans = vec![clan.to_string(); list.len().min(60)].join(",");
    let more: serde_json::Value = match http.get(format!("https://store.steampowered.com/events/ajaxgeteventdetails/?uniqueid_list={ids}&clanid_list={clans}&l={l}")).send().await {
        Ok(r) => r.json().await.unwrap_or_default(),
        Err(_) => Default::default(),
    };
    let known: Vec<&serde_json::Value> = more["events"].as_array().map(|l| l.iter().collect()).unwrap_or_default();
    let num = crate::util::num;
    let mut out: Vec<Event> = list
        .into_iter()
        .map(|(id, title)| {
            let Some(e) = known.iter().find(|e| num(&e["gid"]) == id) else { return Event { id, title, ..Default::default() } };
            let body = e["announcement_body"]["body"].as_str().filter(|b| !b.is_empty()).or(e["event_notes"].as_str()).unwrap_or("");
            Event { id, title, kind: num(&e["event_type"]) as u32, start: num(&e["rtime32_start_time"]), text: body.to_string(), appid: num(&e["appid"]) as u32 }
        })
        .collect();
    out.sort_by_key(|e| std::cmp::Reverse(e.start));
    Ok(out)
}

pub async fn load(client: &SteamClient, url: &str, clan: u32, what: &What) -> Result<Data, String> {
    if let What::Events(y, m) = what {
        return events(client, url, clan, *y, *m).await.map(Data::Events);
    }
    let base = site(url);
    let web = crate::webapi::web_session(client).await?;
    // The words of the ranks and of the history are read as they are shown: in the language of the program.
    let l = crate::lang::steam();
    let page = match what {
        What::Members(q) => format!("{base}/membersManage?searchKey={}&l={l}", crate::util::urlencode(q)),
        What::Requests => format!("{base}/joinRequestsManage?l={l}"),
        What::History(p) => format!("{base}/history?p={p}&l={l}"),
        What::Profile => format!("{base}/edit/profile?l={l}"),
        _ => format!("{base}/permissionsEdit?l={l}"),
    };
    let html = web.get_text(&page).await.map_err(|e| format!("{e:#}"))?;
    if !html.contains("group_admin_header") && !html.contains("groupadmin_header") {
        return Err(tr!("Steam не показывает эту страницу: нужны права в группе.", "Steam does not show this page: it needs rights in the group.").into());
    }
    Ok(match what {
        What::History(_) => Data::History(parse_history(&html)),
        What::Profile => Data::Form(parse_form(&html, "/edit/profile")),
        What::Rights => Data::Form(parse_form(&html, "/permissionsEdit")),
        What::Members(_) => Data::People(parse_people(html.split_once("id=\"memberManageList\"").map_or("", |x| x.1))),
        _ => Data::People(parse_people(html.split_once("joinRequestForm").map_or("", |x| x.1))),
    })
}

// ---------- writing ----------

/// "25.12.2026" and "18:30" as the fields of the site: "12/25/26", "6", "30", "PM".
fn when(day: &str, time: &str) -> Option<[String; 4]> {
    use chrono::Timelike;
    let d = chrono::NaiveDate::parse_from_str(day.trim(), "%d.%m.%Y").ok()?;
    let t = chrono::NaiveTime::parse_from_str(time.trim(), "%H:%M").ok()?;
    let (pm, h) = t.hour12();
    Some([d.format("%m/%d/%y").to_string(), h.to_string(), format!("{:02}", t.minute()), if pm { "PM" } else { "AM" }.into()])
}

/// Does it; the text for the user.
pub async fn act(client: &SteamClient, url: &str, id64: u64, what: Do) -> Result<String, String> {
    let base = site(url).to_string();
    let web = crate::webapi::web_session(client).await?;
    let sid = web.sessionid().to_string();
    let s = |v: &str| v.to_string();
    let (to, form, from): (String, Vec<(String, String)>, String) = match what {
        Do::Announce { title, body } => (
            format!("{base}/announcements"),
            vec![(s("sessionID"), sid), (s("action"), s("post")), (s("headline"), title.clone()), (s("body"), body.clone()), (s("languages[0][headline]"), title), (s("languages[0][body]"), body)],
            format!("{base}/announcements/create"),
        ),
        Do::Event(mut e) => {
            if e.kind != 0 {
                // The game and its server are only of "Play a game"; they may be left from another choice.
                (e.appid, e.server, e.password) = Default::default();
            }
            let [day, h, m, half] = when(&e.day, &e.time).ok_or(tr!("Дата или время записаны неверно", "The date or the time is wrong"))?;
            let zone = chrono::Local::now().offset().local_minus_utc();
            let f = [
                ("sessionid", sid),
                ("action", s("newEvent")),
                ("tzOffset", zone.to_string()),
                ("name", e.name),
                ("type", s(kinds()[e.kind.min(9)].0)),
                ("appID", if e.appid > 0 { e.appid.to_string() } else { String::new() }),
                ("serverIP", e.server),
                ("serverPassword", e.password),
                ("notes", e.notes),
                ("timeChoice", s("specific")),
                ("startDate", day),
                ("startHour", h),
                ("startMinute", m),
                ("startAMPM", half),
                ("eventQuickTime", s("now")),
            ];
            (format!("{base}/eventEdit"), f.into_iter().map(|(k, v)| (s(k), v)).collect(), format!("{base}/eventEdit"))
        }
        Do::Kick(id) => (format!("{base}/membersManage"), vec![(s("sessionID"), sid), (s("action"), s("kick")), (s("memberId"), id.to_string()), (s("queryString"), s(""))], format!("{base}/membersManage")),
        Do::Rank(id) => (format!("{base}/membersManage"), vec![(s("xml"), s("1")), (s("action"), s("toggleRank")), (s("memberId"), id.to_string()), (s("sessionID"), sid)], format!("{base}/membersManage")),
        Do::Requests { ids, yes } => {
            let mut f = vec![(s("bapprove"), s(if yes { "1" } else { "0" })), (s("sessionID"), sid)];
            if ids.is_empty() {
                f.push((s("action"), s("bulkrespond")));
            }
            f.extend(ids.iter().map(|i| (s("rgAccounts[]"), i.to_string())));
            (format!("{base}/joinRequestsManage"), f, format!("{base}/joinRequestsManage"))
        }
        Do::Save(what, mut fields) => {
            for (k, v) in &mut fields {
                if k.eq_ignore_ascii_case("sessionid") {
                    *v = sid.clone();
                }
            }
            let page = format!("{base}/{}", if what == What::Profile { "edit/profile" } else { "permissionsEdit" });
            (page.clone(), fields, page)
        }
        Do::Invite(friends) => {
            let mut bad = Vec::new();
            for f in &friends {
                let form = [("json", s("1")), ("type", s("groupInvite")), ("group", id64.to_string()), ("sessionID", sid.clone()), ("invitee", f.to_string())];
                let r = web.post_form_text("https://steamcommunity.com/actions/GroupInvite", &form, &base).await;
                let answer = r.map(|(_, t)| serde_json::from_str::<serde_json::Value>(&t).unwrap_or_default()).unwrap_or_default();
                if answer["results"].as_str() != Some("OK") && !answer["duplicate"].as_bool().unwrap_or(false) {
                    bad.push(answer["results"].as_str().unwrap_or("").to_string());
                }
                tokio::time::sleep(std::time::Duration::from_millis(300)).await;
            }
            return if bad.is_empty() {
                Ok(tr!("Приглашения отправлены.", "The invitations are sent.").into())
            } else {
                let why = bad.iter().find(|b| !b.is_empty()).map(|b| crate::store::plain_text(b)).unwrap_or_default();
                Err(trf!("отправлено {} из {}. {}", "sent {} of {}. {}", friends.len() - bad.len(), friends.len(), why))
            };
        }
    };
    let fields: Vec<(&str, String)> = form.iter().map(|(k, v)| (k.as_str(), v.clone())).collect();
    let (code, body) = web.post_form_text(&to, &fields, &from).await.map_err(|e| format!("{e:#}"))?;
    if !(200..400).contains(&code) {
        return Err(trf!("Steam ответил кодом {code}.", "Steam answered with code {code}."));
    }
    // The rank switch and the requests answer with a word, the pages with the page itself.
    if let Some(r) = between(&body, "<results>", "</results>").map(|r| r.trim_start_matches("<![CDATA[").trim_end_matches("]]>")).filter(|r| *r != "OK") {
        return Err(crate::store::plain_text(r));
    }
    if to.ends_with("joinRequestsManage") && body.trim() != "1" {
        return Err(tr!("Steam отказал", "Steam refused").into());
    }
    if let Some(e) = between(&body, "id=\"errorText\"", "</div>").and_then(|x| x.split_once('>')).map(|x| crate::store::plain_text(x.1).trim().to_string()).filter(|e| !e.is_empty()) {
        return Err(e);
    }
    Ok(tr!("Готово.", "Done.").into())
}

// ---------- pages ----------

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Tool {
    #[default]
    Announce,
    Event,
    Members,
    Requests,
    History,
    Profile,
    Rights,
}

/// State of the pages of one group.
#[derive(Default)]
pub struct AdminUi {
    tool: Tool,
    asked: HashSet<What>,
    /// (year, month) of the events; None - this month.
    month: Option<(i32, u32)>,
    open_event: Option<u64>,
    title: String,
    body: String,
    event: NewEvent,
    search: String,
    searched: String,
    history: u32,
    /// The form being changed: its page, what was loaded, what is in the fields.
    form: Option<(What, Arc<Data>, Vec<Field>)>,
    /// Waits for "yes": the question, the action.
    confirm: Option<(String, Do)>,
    /// The window "Invite friends": the search and the chosen ones.
    pub invite: Option<(String, HashSet<u64>)>,
}

impl AdminUi {
    /// The tour of the program opens the tools one by one.
    pub fn tour(&mut self, name: &str) {
        self.tool = match name {
            "_event" => Tool::Event,
            "_people" => Tool::Members,
            "_requests" => Tool::Requests,
            "_history" => Tool::History,
            "_profile" => Tool::Profile,
            "_rights" => Tool::Rights,
            _ => Tool::Announce,
        };
    }

    /// The text Steam did not take comes back to its fields.
    pub fn give_back(&mut self, act: Do) {
        match act {
            Do::Announce { title, body } if self.title.is_empty() && self.body.is_empty() => (self.title, self.body) = (title, body),
            Do::Event(e) if self.event.name.is_empty() => self.event = e,
            _ => {}
        }
    }

    /// Read the pages again after an action.
    pub fn forget(&mut self) {
        self.asked.clear();
        self.form = None;
    }
}

/// The group the pages are about.
pub struct Group<'a> {
    pub url: &'a str,
    pub id64: u64,
    pub name: &'a str,
}

fn data<'a>(ui: &mut egui::Ui, u: &mut AdminUi, net: &'a NetState, g: &Group, what: What, cmds: &mut Vec<Cmd>) -> Option<&'a Arc<Data>> {
    if u.asked.insert(what.clone()) {
        cmds.push(Cmd::GroupData { url: g.url.to_string(), clan: g.id64 as u32, what: what.clone() });
    }
    match net.group_data.get(&(g.url.to_string(), what.clone())) {
        None => {
            crate::spin::spinner(ui);
            None
        }
        Some(Err(e)) => {
            if theme::failed(ui, e) {
                cmds.push(Cmd::GroupData { url: g.url.to_string(), clan: g.id64 as u32, what });
            }
            None
        }
        Some(Ok(d)) => Some(d),
    }
}

/// The page "Events": a month with arrows, the events, the open one with its text.
pub fn events_page(ui: &mut egui::Ui, u: &mut AdminUi, net: &NetState, g: &Group, cmds: &mut Vec<Cmd>) {
    use chrono::Datelike as _;
    let today = chrono::Local::now();
    let now = (today.year(), today.month());
    let (mut y, mut m) = u.month.unwrap_or(now);
    ui.horizontal(|ui| {
        if theme::bare_icon(ui, theme::icon_back, 14.0, y > 2003, false).on_hover_text(tr!("Прошлый месяц", "Previous month")).clicked() {
            (y, m) = if m == 1 { (y - 1, 12) } else { (y, m - 1) };
            u.open_event = None;
        }
        ui.label(RichText::new(format!("{} {y}", crate::storecharts::month(m))).font(theme::semibold(17.0)).color(Color32::WHITE));
        if theme::bare_icon(ui, theme::icon_forward, 14.0, y < now.0 + 2, false).on_hover_text(tr!("Следующий месяц", "Next month")).clicked() {
            (y, m) = if m == 12 { (y + 1, 1) } else { (y, m + 1) };
            u.open_event = None;
        }
        if (y, m) != now && theme::text_link(ui, tr!("Этот месяц", "This month")).clicked() {
            (y, m) = now;
        }
    });
    u.month = Some((y, m));
    ui.add_space(8.0);
    let Some(Data::Events(list)) = data(ui, u, net, g, What::Events(y, m), cmds).map(|d| &**d) else { return };
    if list.is_empty() {
        theme::empty(ui, theme::icon_clock, tr!("В этом месяце событий нет", "No events this month"), "");
        return;
    }
    for e in list {
        let open = u.open_event == Some(e.id);
        let (r, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 52.0), egui::Sense::click());
        let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
        ui.painter().rect_filled(r, 2.0, if open || resp.hovered() { theme::BUTTON() } else { theme::CARD() });
        let date = chrono::DateTime::from_timestamp(e.start as i64, 0).filter(|_| e.start > 0).map(|t| t.with_timezone(&chrono::Local));
        if let Some(t) = date {
            let c = egui::pos2(r.left() + 32.0, r.center().y);
            ui.painter().text(c - egui::vec2(0.0, 7.0), egui::Align2::CENTER_CENTER, t.day().to_string(), theme::semibold(20.0), Color32::WHITE);
            ui.painter().text(c + egui::vec2(0.0, 13.0), egui::Align2::CENTER_CENTER, t.format("%H:%M").to_string(), egui::FontId::proportional(11.5), theme::WEAK);
        }
        let x = r.left() + 64.0;
        let title = crate::richtext::fix(ui, &e.title);
        let t = theme::fit_line(ui, &title, theme::semibold(14.5), theme::TEXT, r.right() - x - 12.0);
        ui.painter().galley(egui::pos2(x, r.center().y - 18.0), t, theme::TEXT);
        let soon = e.start > today.timestamp().max(0) as u64;
        let mut under = kind_name(e.kind).to_string();
        if soon {
            under.push_str(tr!("  ·  еще впереди", "  ·  upcoming"));
        }
        ui.painter().text(egui::pos2(x, r.center().y + 11.0), egui::Align2::LEFT_CENTER, under, egui::FontId::proportional(12.0), if soon { theme::LIME } else { theme::WEAK });
        if resp.clicked() {
            u.open_event = if open { None } else { Some(e.id) };
        }
        if open {
            egui::Frame::none().fill(Color32::from_black_alpha(50)).inner_margin(egui::Margin::same(14.0)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                crate::richtext::show_blocks(ui, &crate::store::written_blocks(&e.text));
                ui.horizontal(|ui| {
                    if e.appid > 0 && theme::text_link(ui, tr!("Страница игры", "The game's page")).clicked() {
                        crate::route::open(format!("https://store.steampowered.com/app/{}", e.appid));
                    }
                    if theme::text_link(ui, tr!("Событие на сайте Steam", "The event on Steam's site")).clicked() {
                        crate::util::open_url(ui.ctx(), format!("{}/events/{}", site(g.url), e.id));
                    }
                });
            });
        }
    }
}

/// The page "Manage": the tools on the left, the chosen one on the right.
pub fn manage_page(ui: &mut egui::Ui, u: &mut AdminUi, net: &NetState, g: &Group, tools: &[String], cmds: &mut Vec<Cmd>) {
    let has = |k: &str| tools.iter().any(|t| t == k);
    let list: Vec<(Tool, &str)> = [
        (Tool::Announce, "announcements/create", tr!("Новое объявление", "Post an announcement")),
        (Tool::Event, "eventEdit", tr!("Новое событие", "Schedule an event")),
        (Tool::Members, "membersManage", tr!("Участники", "Manage members")),
        (Tool::Requests, "joinRequestsManage", tr!("Заявки", "Join requests")),
        (Tool::History, "history", tr!("История группы", "Group history")),
        (Tool::Profile, "edit", tr!("Профиль группы", "Group profile")),
        (Tool::Rights, "permissionsEdit", tr!("Права", "Permissions")),
    ]
    .into_iter()
    .filter(|t| has(t.1))
    .map(|t| (t.0, t.2))
    .collect();
    let Some(first) = list.first() else { return };
    if !list.iter().any(|t| t.0 == u.tool) {
        u.tool = first.0;
    }
    let w = ui.available_width();
    let side = 200.0;
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 20.0;
        ui.vertical(|ui| {
            ui.set_width(side);
            pagekit::side_title(ui, tr!("Управление", "Admin tools"));
            for (t, name) in &list {
                if pagekit::side_row(ui, u.tool == *t, name, "").clicked() && u.tool != *t {
                    u.tool = *t;
                    u.form = None;
                }
            }
        });
        ui.vertical(|ui| {
            ui.set_width((w - side - 20.0).max(260.0));
            match u.tool {
                Tool::Announce => announce(ui, u, g, cmds),
                Tool::Event => event_form(ui, u, g, cmds),
                Tool::Members => members(ui, u, net, g, cmds),
                Tool::Requests => requests(ui, u, net, g, cmds),
                Tool::History => history(ui, u, net, g, cmds),
                Tool::Profile => form_page(ui, u, net, g, What::Profile, cmds),
                Tool::Rights => form_page(ui, u, net, g, What::Rights, cmds),
            }
        });
    });
}

fn send(g: &Group, act: Do) -> Cmd {
    Cmd::GroupDo { url: g.url.to_string(), id64: g.id64, act: Box::new(act) }
}

fn text_box(ui: &mut egui::Ui, text: &mut String, hint: &str, rows: usize) {
    ui.add(egui::TextEdit::multiline(text).hint_text(hint).desired_rows(rows).margin(egui::Margin::symmetric(8.0, 7.0)).desired_width(ui.available_width() - 16.0));
}

fn announce(ui: &mut egui::Ui, u: &mut AdminUi, g: &Group, cmds: &mut Vec<Cmd>) {
    pagekit::form_title(ui, tr!("Новое объявление", "Post an announcement"), tr!("Его увидят все участники группы. Работают коды Steam: [b], [h1], [url=...], [img].", "All members of the group will see it. Steam's codes work: [b], [h1], [url=...], [img]."));
    pagekit::field_label(ui, tr!("Заголовок", "Headline"));
    pagekit::field(ui, &mut u.title, "");
    pagekit::field_label(ui, tr!("Текст", "Text"));
    text_box(ui, &mut u.body, "", 9);
    ui.add_space(10.0);
    let ready = !u.title.trim().is_empty() && !u.body.trim().is_empty();
    ui.add_enabled_ui(ready, |ui| {
        if crate::exp::button(ui, tr!("Опубликовать...", "Publish...")).clicked() {
            let act = Do::Announce { title: u.title.trim().to_string(), body: u.body.trim().to_string() };
            u.confirm = Some((trf!("Опубликовать объявление «{}» в группе {}?", "Publish the announcement \"{}\" in {}?", u.title.trim(), g.name), act));
        }
    });
    let _ = cmds;
}

fn event_form(ui: &mut egui::Ui, u: &mut AdminUi, g: &Group, _cmds: &mut [Cmd]) {
    pagekit::form_title(ui, tr!("Новое событие", "Schedule an event"), tr!("Участники увидят его в календаре группы и получат напоминание.", "Members see it in the calendar of the group and get a reminder."));
    let e = &mut u.event;
    if e.day.is_empty() {
        let t = chrono::Local::now() + chrono::Duration::days(1);
        (e.day, e.time) = (t.format("%d.%m.%Y").to_string(), "19:00".into());
    }
    pagekit::field_label(ui, tr!("Название", "Title"));
    pagekit::field(ui, &mut e.name, "");
    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        ui.label(tr!("Вид", "Type"));
        egui::ComboBox::from_id_salt("event_kind").selected_text(kinds()[e.kind.min(9)].1).show_ui(ui, |ui| {
            for (i, k) in kinds().iter().enumerate() {
                ui.selectable_value(&mut e.kind, i, k.1);
            }
        });
        ui.label(tr!("Дата", "Date"));
        ui.add(egui::TextEdit::singleline(&mut e.day).desired_width(84.0).char_limit(10));
        ui.label(tr!("Время", "Time"));
        ui.add(egui::TextEdit::singleline(&mut e.time).desired_width(46.0).char_limit(5));
    });
    if e.kind == 0 {
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(tr!("Номер игры в Steam", "The game's Steam number"));
            let mut t = if e.appid > 0 { e.appid.to_string() } else { String::new() };
            if ui.add(egui::TextEdit::singleline(&mut t).desired_width(80.0).char_limit(9)).changed() {
                e.appid = t.trim().parse().unwrap_or(0);
            }
        });
        pagekit::field_label(ui, tr!("Адрес сервера (если есть)", "Server address (if any)"));
        pagekit::field(ui, &mut e.server, "");
        pagekit::field_label(ui, tr!("Пароль сервера (его увидят участники)", "Server password (members will see it)"));
        pagekit::field(ui, &mut e.password, "");
    }
    pagekit::field_label(ui, tr!("Описание", "Description"));
    text_box(ui, &mut e.notes, "", 5);
    ui.add_space(10.0);
    let ok = when(&e.day, &e.time).is_some();
    if !ok {
        ui.colored_label(theme::ERROR, tr!("Дата: 25.12.2026, время: 18:30", "Date: 25.12.2026, time: 18:30"));
    }
    ui.add_enabled_ui(ok && !e.name.trim().is_empty(), |ui| {
        if crate::exp::button(ui, tr!("Создать событие...", "Create the event...")).clicked() {
            u.confirm = Some((trf!("Создать событие «{}» в группе {}: {} {}?", "Create the event \"{}\" in {}: {} {}?", e.name.trim(), g.name, e.day, e.time), Do::Event(e.clone())));
        }
    });
}

fn person_row(ui: &mut egui::Ui, p: &Person, under: &str, right: impl FnOnce(&mut egui::Ui)) {
    let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 48.0), egui::Sense::hover());
    ui.painter().rect_filled(r, 2.0, theme::CARD());
    let a = egui::Rect::from_min_size(r.min + egui::vec2(7.0, 7.0), egui::vec2(34.0, 34.0));
    if !p.avatar.is_empty() {
        egui::Image::new(p.avatar.as_str()).rounding(2.0).paint_quiet(ui, a);
    }
    let x = a.right() + 10.0;
    let name = crate::richtext::fix(ui, &p.name);
    let g = theme::fit_line(ui, &name, theme::semibold(13.5), theme::TEXT, (r.right() - x - 260.0).max(60.0));
    let hit = ui.interact(egui::Rect::from_min_size(egui::pos2(a.left(), r.top()), egui::vec2(x - a.left() + g.size().x, 48.0)), ui.id().with(("person", p.id)), egui::Sense::click());
    ui.painter().galley(egui::pos2(x, r.center().y - if under.is_empty() { 8.0 } else { 15.0 }), g, theme::TEXT);
    if !under.is_empty() {
        ui.painter().text(egui::pos2(x, r.center().y + 10.0), egui::Align2::LEFT_CENTER, under, egui::FontId::proportional(11.5), theme::WEAK);
    }
    if hit.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
        crate::route::open(format!("https://steamcommunity.com/profiles/{}", p.id));
    }
    let mut c = ui.new_child(egui::UiBuilder::new().max_rect(r.shrink2(egui::vec2(10.0, 9.0))).layout(egui::Layout::right_to_left(egui::Align::Center)));
    right(&mut c);
}

fn members(ui: &mut egui::Ui, u: &mut AdminUi, net: &NetState, g: &Group, cmds: &mut Vec<Cmd>) {
    pagekit::form_title(ui, tr!("Участники", "Manage members"), tr!("Повышение делает участника офицером или модератором, повторное нажатие возвращает обратно.", "A promotion makes a member an officer or a moderator, the next click takes it back."));
    ui.horizontal(|ui| {
        let r = theme::search_field(ui, &mut u.search, tr!("Имя участника", "A member's name"), 240.0);
        if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) || ui.button(tr!("Найти", "Search")).clicked() {
            u.searched = u.search.trim().to_string();
        }
    });
    ui.add_space(8.0);
    let what = What::Members(u.searched.clone());
    let Some(Data::People(l)) = data(ui, u, net, g, what, cmds).map(|d| &**d) else { return };
    if l.is_empty() {
        ui.weak(tr!("Никого не нашлось.", "Nobody was found."));
    }
    for p in l {
        let rank = match p.rank.as_str() {
            "Officer" => tr!("Офицер", "Officer"),
            "Moderator" => tr!("Модератор", "Moderator"),
            "Member" => tr!("Участник", "Member"),
            _ => "",
        };
        person_row(ui, p, rank, |ui| {
            if p.can_kick && crate::exp::small_button(ui, tr!("Исключить", "Kick")).clicked() {
                u.confirm = Some((trf!("Исключить {} из группы {}?", "Kick {} from {}?", p.name, g.name), Do::Kick(p.id)));
            }
            if !rank.is_empty() {
                let down = p.rank == "Officer";
                if crate::exp::small_button(ui, if down { tr!("Понизить", "Demote") } else { tr!("Повысить", "Promote") }).clicked() {
                    let q = if down { trf!("Сделать {} обычным участником?", "Make {} an ordinary member?", p.name) } else { trf!("Повысить {} в группе {}?", "Promote {} in {}?", p.name, g.name) };
                    u.confirm = Some((q, Do::Rank(p.id)));
                }
            }
        });
    }
}

fn requests(ui: &mut egui::Ui, u: &mut AdminUi, net: &NetState, g: &Group, cmds: &mut Vec<Cmd>) {
    pagekit::form_title(ui, tr!("Заявки на вступление", "Join requests"), "");
    let Some(Data::People(l)) = data(ui, u, net, g, What::Requests, cmds).map(|d| &**d) else { return };
    if l.is_empty() {
        theme::empty(ui, theme::icon_person, tr!("Новых заявок нет", "No join requests"), "");
        return;
    }
    if l.len() > 1 {
        ui.horizontal(|ui| {
            if crate::exp::button(ui, tr!("Принять всех...", "Approve all...")).clicked() {
                u.confirm = Some((trf!("Принять в группу всех ({})?", "Approve everybody ({})?", l.len()), Do::Requests { ids: Vec::new(), yes: true }));
            }
            if crate::exp::button(ui, tr!("Отклонить всех...", "Deny all...")).clicked() {
                u.confirm = Some((trf!("Отклонить все заявки ({})?", "Deny all the requests ({})?", l.len()), Do::Requests { ids: Vec::new(), yes: false }));
            }
        });
        ui.add_space(6.0);
    }
    for p in l {
        person_row(ui, p, "", |ui| {
            for (t, yes) in [(tr!("Отклонить", "Deny"), false), (tr!("Принять", "Approve"), true)] {
                if crate::exp::small_button(ui, t).clicked() {
                    cmds.push(send(g, Do::Requests { ids: vec![p.id as u32], yes }));
                }
            }
        });
    }
}

fn history(ui: &mut egui::Ui, u: &mut AdminUi, net: &NetState, g: &Group, cmds: &mut Vec<Cmd>) {
    pagekit::form_title(ui, tr!("История группы", "Group history"), "");
    let page = u.history.max(1);
    let Some(Data::History(l)) = data(ui, u, net, g, What::History(page), cmds).map(|d| &**d) else { return };
    if l.is_empty() {
        ui.weak(tr!("Записей больше нет.", "No more records."));
    }
    for (i, (what, at, rest)) in l.iter().enumerate() {
        let bg = if i % 2 == 0 { Color32::from_black_alpha(40) } else { Color32::TRANSPARENT };
        egui::Frame::none().fill(bg).inner_margin(egui::Margin::symmetric(10.0, 6.0)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(crate::richtext::fix(ui, rest)).color(theme::TEXT));
                ui.label(RichText::new(format!("{what}  ·  {at}")).size(11.5).color(theme::WEAK));
            });
        });
    }
    // The page says how many records there are only in words: another page while this one is long.
    if let Some(n) = theme::pager(ui, egui::Align::Center, page - 1, page + (l.len() >= 50) as u32) {
        u.history = n + 1;
    }
}

/// The names of the rights; the value is a mask: 15 - all members, 11 - officers and moderators,
/// 3 - officers, 1 - only the owner.
fn right_name(key: &str) -> &'static str {
    match key {
        "caneditprops" => tr!("Менять описание и аватар", "Edit the description and the avatar"),
        "canmakeofficer" => tr!("Назначать офицеров", "Make members officers"),
        "canschedule" => tr!("Создавать события", "Schedule events"),
        "canannounce" => tr!("Публиковать объявления", "Post announcements"),
        "canpotw" => tr!("Выбирать игрока недели", "Choose the player of the week"),
        "cankickmembers" => tr!("Исключать участников", "Kick members"),
        "cancurateapps" => tr!("Писать обзоры куратора", "Write curator reviews"),
        "canclaimoffers" => tr!("Принимать предложения куратору", "Accept curator offers"),
        "canbroadcast" => tr!("Вести трансляции", "Broadcast"),
        "canpostcomments" => tr!("Комментировать", "Post comments"),
        "candeletecomments" => tr!("Удалять комментарии", "Delete comments"),
        "canacceptnewmembers" => tr!("Принимать новых участников", "Accept new members"),
        _ => "",
    }
}

fn form_page(ui: &mut egui::Ui, u: &mut AdminUi, net: &NetState, g: &Group, what: What, cmds: &mut Vec<Cmd>) {
    let rights = what == What::Rights;
    pagekit::form_title(ui, if rights { tr!("Права в группе", "Permissions") } else { tr!("Профиль группы", "Group profile") }, "");
    let Some(d) = data(ui, u, net, g, what.clone(), cmds) else { return };
    let Data::Form(loaded) = &**d else { return };
    if loaded.is_empty() {
        theme::empty(ui, theme::icon_info, tr!("Steam изменил эту страницу", "Steam changed this page"), tr!("Откройте ее на сайте Steam.", "Open it on Steam's site."));
        return;
    }
    if !u.form.as_ref().is_some_and(|f| f.0 == what && Arc::ptr_eq(&f.1, d)) {
        u.form = Some((what.clone(), d.clone(), loaded.clone()));
    }
    let Some((_, _, fields)) = &mut u.form else { return };
    for f in fields.iter_mut().filter(|f| !f.hidden) {
        let key = f.name.trim_start_matches("permissions[").trim_end_matches(']').to_string();
        match key.as_str() {
            "abbreviation" => {
                pagekit::field_label(ui, tr!("Короткое название", "Abbreviation"));
                pagekit::field(ui, &mut f.value, "");
            }
            "headline" => {
                pagekit::field_label(ui, tr!("Заголовок", "Headline"));
                pagekit::field(ui, &mut f.value, "");
            }
            "summary" => {
                pagekit::field_label(ui, tr!("О группе", "Summary"));
                text_box(ui, &mut f.value, "", 9);
            }
            "language" | "country" => {
                pagekit::field_label(ui, if key == "language" { tr!("Язык", "Language") } else { tr!("Страна", "Country") });
                let cur = f.options.iter().find(|o| o.0 == f.value).map_or("", |o| o.1.as_str()).to_string();
                egui::ComboBox::from_id_salt(("group_field", &key)).width(300.0).selected_text(crate::richtext::fix(ui, &cur)).show_ui(ui, |ui| {
                    for (v, t) in &f.options {
                        let t = crate::richtext::fix(ui, t);
                        ui.selectable_value(&mut f.value, v.clone(), t);
                    }
                });
            }
            "groupType" => {
                pagekit::field_label(ui, tr!("Кто может вступить", "Who can join"));
                theme::segment(ui, &mut f.value, &[("open".to_string(), tr!("Все", "Anybody")), ("private".to_string(), tr!("По заявке", "On request")), ("invite".to_string(), tr!("По приглашению", "By invitation"))]);
                pagekit::form_section(ui, tr!("Кто может", "Who can"));
            }
            _ if rights && !right_name(&key).is_empty() => {
                ui.horizontal(|ui| {
                    let w = (ui.available_width() - 340.0).clamp(120.0, 260.0);
                    ui.allocate_ui_with_layout(egui::vec2(w, 24.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        ui.set_min_width(w);
                        ui.add(egui::Label::new(right_name(&key)).truncate());
                    });
                    let names = [("1", tr!("Владелец", "Owner")), ("3", tr!("Офицеры", "Officers")), ("11", tr!("Модераторы", "Moderators")), ("15", tr!("Все", "Everybody"))];
                    let l: Vec<(String, &str)> = names.iter().filter(|n| f.options.iter().any(|o| o.0 == n.0)).map(|n| (n.0.to_string(), n.1)).collect();
                    theme::segment(ui, &mut f.value, &l);
                });
            }
            // Everything else goes back to Steam as it came.
            _ => {}
        }
    }
    let changed = fields != loaded;
    let (cancel, save) = pagekit::form_buttons(ui, changed, true);
    if save {
        let l = fields.iter().map(|f| (f.name.clone(), f.value.clone())).collect();
        u.confirm = Some((trf!("Сохранить изменения в группе {}?", "Save the changes of {}?", g.name), Do::Save(what, l)));
    } else if cancel {
        u.form = None;
    }
}

/// The question before an action, the window "Invite friends".
pub fn windows(ctx: &egui::Context, u: &mut AdminUi, net: &NetState, g: &Group, members: &HashSet<u64>, cmds: &mut Vec<Cmd>) {
    if let Some((q, _)) = &u.confirm {
        let (mut yes, mut no) = (false, theme::esc(ctx));
        theme::dialog(ctx, "group_confirm", tr!("Подтвердите", "Confirm"), 420.0, |ui| {
            ui.add(egui::Label::new(q.as_str()).wrap());
            theme::dialog_buttons(ui, |ui| {
                yes = ui.add(theme::main_button(tr!("Да", "Yes"))).clicked();
                no |= ui.button(tr!("Отмена", "Cancel")).clicked();
            });
        });
        if yes || no {
            if let Some((_, act)) = u.confirm.take().filter(|_| yes) {
                match &act {
                    Do::Announce { .. } => (u.title, u.body) = Default::default(),
                    Do::Event(_) => u.event = Default::default(),
                    _ => {}
                }
                cmds.push(send(g, act));
            }
        }
    }
    let Some((search, chosen)) = &mut u.invite else { return };
    let mut close = theme::esc(ctx);
    let mut go = false;
    theme::dialog(ctx, "group_invite", &trf!("Пригласить в {}", "Invite to {}", g.name), 420.0, |ui| {
        theme::search_field(ui, search, tr!("Поиск друзей", "Search friends"), ui.available_width() - 8.0);
        ui.add_space(6.0);
        let q = search.trim().to_lowercase();
        let roster = crate::util::Shared::reading(&*net.roster);
        let mut l: Vec<_> = roster.values().filter(|f| f.is_friend()).map(|f| (f.steam_id, f.persona_name.clone().unwrap_or_else(crate::social::unknown_name), f.avatar_hash.clone())).filter(|f| q.is_empty() || f.1.to_lowercase().contains(&q)).collect();
        l.sort_by_key(|f| f.1.to_lowercase());
        egui::ScrollArea::vertical().id_salt("invite_list").max_height(320.0).auto_shrink([false, true]).show_rows(ui, 34.0, l.len(), |ui, rows| {
            for (id, name, avatar) in &l[rows] {
                let there = members.contains(id);
                let (r, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 34.0), if there { egui::Sense::hover() } else { egui::Sense::click() });
                let on = chosen.contains(id);
                if on || resp.hovered() {
                    ui.painter().rect_filled(r, 2.0, if on { theme::SELECTED() } else { theme::BUTTON() });
                }
                let a = egui::Rect::from_min_size(r.min + egui::vec2(5.0, 4.0), egui::vec2(26.0, 26.0));
                if let Some(h) = avatar {
                    egui::Image::new(format!("https://avatars.fastly.steamstatic.com/{h}.jpg")).rounding(2.0).paint_quiet(ui, a);
                }
                let name = crate::richtext::fix(ui, name);
                let t = theme::fit_line(ui, &name, egui::FontId::proportional(13.5), if there { theme::DIM } else { theme::TEXT }, r.width() - 130.0);
                ui.painter().galley(egui::pos2(a.right() + 9.0, r.center().y - t.size().y / 2.0), t, theme::TEXT);
                if there {
                    ui.painter().text(r.right_center() - egui::vec2(10.0, 0.0), egui::Align2::RIGHT_CENTER, tr!("уже в группе", "already in it"), egui::FontId::proportional(11.5), theme::DIM);
                } else if on {
                    theme::icon_check(ui.painter(), egui::Rect::from_center_size(r.right_center() - egui::vec2(18.0, 0.0), egui::vec2(14.0, 14.0)), Color32::WHITE);
                }
                if resp.clicked() && !chosen.remove(id) {
                    chosen.insert(*id);
                }
            }
        });
        theme::dialog_buttons(ui, |ui| {
            ui.add_enabled_ui(!chosen.is_empty(), |ui| {
                go = crate::exp::button(ui, trf!("Пригласить ({})", "Invite ({})", chosen.len())).clicked();
            });
            close |= ui.button(tr!("Отмена", "Cancel")).clicked();
        });
    });
    if go {
        cmds.push(send(g, Do::Invite(chosen.iter().copied().collect())));
    }
    if go || close {
        u.invite = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forms() {
        let html = r#"<form action="https://a/other"><input name="x" value="1"></form>
            <form id="p" action="https://steamcommunity.com/groups/a/edit/profile"><input type="hidden" name="sessionID" value="s"><input type="text" name="headline" value="A &amp; B">
            <textarea name="summary">[b]Hi[/b] &lt;3</textarea><select name="language"><option value="">none</option><option value="english" selected>English</option></select>
            <input type="radio" name="r[a]" value="15"><input type="radio" name="r[a]" value="1" checked /><input type="checkbox" name="off" value="1"><input type="submit" name="go" value="1"></form>"#;
        let f = parse_form(html, "/edit/profile");
        let get = |n: &str| f.iter().find(|x| x.name == n).unwrap();
        assert_eq!(f.len(), 5);
        assert!(get("sessionID").hidden);
        assert_eq!(get("headline").value, "A & B");
        assert_eq!(get("summary").value, "[b]Hi[/b] <3");
        assert_eq!((get("language").value.as_str(), get("language").options.len()), ("english", 2));
        assert_eq!((get("r[a]").value.as_str(), get("r[a]").options.len()), ("1", 2));
        assert!(parse_form(html, "/nothing").is_empty());
        assert!(parse_form("<form action=\"/edit/profile\"><textarea name=\"a", "/edit/profile").len() < 2);
    }

    #[test]
    fn people_history_feed() {
        let html = r##"<div class="member_block " data-miniprofile="5"><img src="https://avatars.akamai.steamstatic.com/a.jpg"><a class="linkFriend" href="#">A&lt;b</a>
            <img id="rankIcon_76561197960265733" src="https://x/rankIconOfficer.gif"><a href="javascript:ManageMembers_Kick( '1' )"></a></div>
            <div class="member_block" data-miniprofile="6"><a class="linkFriend" href="#">Me</a></div>"##;
        let p = parse_people(html);
        assert_eq!((p.len(), p[0].id, p[0].name.as_str(), p[0].rank.as_str(), p[0].can_kick), (2, crate::social::STEAMID64_BASE + 5, "A<b", "Officer", true));
        assert_eq!((p[1].rank.as_str(), p[1].can_kick), ("", false));
        let h = parse_history(r#"<div class="historyItem"> <span class="historyShort">Member Left</span> <span class="historyDash">-</span> <span class="historyDate">10 Jul</span> <span class="historyDash">-</span> <a href="x">Bob</a> left group </div>"#);
        assert_eq!(h, [("Member Left".into(), "10 Jul".into(), "Bob left group".into())]);
        let f = parse_feed(r#"<event eventID="7"><![CDATA[<a class="headlineLink" href="x">One</a>]]></event><expiredEvent eventID="8"><![CDATA[<a class="headlineLink" href="x">Two</a>]]></expiredEvent>"#);
        assert_eq!(f, [(7, "One".into()), (8, "Two".into())]);
    }

    #[test]
    fn time_of_an_event() {
        assert_eq!(when("25.12.2026", "18:05"), Some(["12/25/26".into(), "6".into(), "05".into(), "PM".into()]));
        assert_eq!(when("01.02.2027", "00:30").unwrap()[1..], ["12".to_string(), "30".into(), "AM".into()]);
        assert_eq!(when("31.02.2027", "10:00"), None);
        assert_eq!(when("1", ""), None);
    }
}
