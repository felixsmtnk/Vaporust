//! A Steam community group inside the program, with the same pages as on the site: overview,
//! announcements, discussions, members, comments. "Join" and "Leave group" ask first.
//! Numbers and the description come from /memberslistxml/, the rest from the group's pages.

use crate::store::one_line as plain;
use crate::comments::{CommentsUi, Key};
use crate::community::Topic;
use crate::net::{Cmd, NetState};
use crate::groupadmin::{self, AdminUi};
use crate::newsfeed::FeedItem;
use crate::theme::{self, QuietImage};
use crate::util::between;
use crate::LauncherApp;
use steam::steam_client::SteamClient;
use eframe::egui::{self, Color32};

#[derive(Clone, Debug, Default)]
pub struct GroupInfo {
    pub id64: u64,
    pub name: String,
    /// Short URL (groups/<url>).
    pub url: String,
    pub headline: String,
    pub summary: Vec<crate::richtext::Item>,
    pub avatar: String,
    pub members: u64,
    pub in_chat: u64,
    pub in_game: u64,
    pub online: u64,
    /// The short name in the header ("Steam U"), the founding date - from the group's page.
    pub tag: String,
    pub founded: String,
    /// Pages of its tools this account may open ("eventEdit"); empty - an ordinary member.
    pub tools: Vec<String>,
    /// Newest topics and announcements (the overview shows the first few).
    pub topics: Vec<Topic>,
    pub news: Vec<FeedItem>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Member {
    pub id: u64,
    pub name: String,
    pub avatar: String,
    pub status: String,
    /// "Group Officer", "Group Owner".
    pub rank: String,
    /// online / offline / in-game.
    pub state: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Overview,
    News,
    Topics,
    Members,
    Events,
    Comments,
    Manage,
}

#[derive(Default)]
pub struct GroupUi {
    /// Open group: page URL (https://steamcommunity.com/groups/<url>).
    pub url: Option<String>,
    /// Waiting for confirmation: true - join, false - leave.
    pub confirm: Option<bool>,
    pub tab: Tab,
    /// Pages of the topics and of the members, from 1.
    pages: [u32; 2],
    asked: Option<(bool, u32)>,
    draft: String,
    comments: CommentsUi,
    pub admin: AdminUi,
    /// How many actions were finished when the pages were read.
    acts: u32,
}

/// Topics on a page of the discussions, members on a page of the list.
const TOPICS: u32 = 15;
const MEMBERS: u32 = 51;

fn cdata(s: &str) -> String {
    s.trim().trim_start_matches("<![CDATA[").trim_end_matches("]]>").trim().to_string()
}

pub fn parse(xml: &str) -> Option<GroupInfo> {
    let d = between(xml, "<groupDetails>", "</groupDetails>")?;
    let num = |k: &str| between(d, &format!("<{k}>"), &format!("</{k}>")).and_then(|v| v.trim().parse().ok()).unwrap_or(0);
    let text = |k: &str| between(d, &format!("<{k}>"), &format!("</{k}>")).map(cdata).unwrap_or_default();
    Some(GroupInfo {
        id64: between(xml, "<groupID64>", "</groupID64>").and_then(|v| v.trim().parse().ok()).unwrap_or(0),
        name: text("groupName"),
        url: text("groupURL"),
        headline: text("headline"),
        summary: crate::richtext::parse(&text("summary")),
        avatar: text("avatarFull"),
        members: num("memberCount"),
        in_chat: num("membersInChat"),
        in_game: num("membersInGame"),
        online: num("membersOnline"),
        ..Default::default()
    })
}

/// The short name and the founding date from the group's page.
fn parse_page(html: &str) -> (String, String) {
    let tag = html.split_once("grouppage_header_abbrev\"").and_then(|x| between(x.1, ">", "<")).map(plain).unwrap_or_default();
    let founded = html.split_once("class=\"groupstat\"").and_then(|x| between(x.1, "class=\"data\">", "<")).map(plain).unwrap_or_default();
    (tag, founded)
}

/// The tools of the group its page links to.
fn parse_tools(html: &str, url: &str) -> Vec<String> {
    let start = format!("href=\"{}/", base(url));
    let mut l: Vec<String> = html.match_indices(&start).filter_map(|(i, _)| html[i + start.len()..].split('"').next()).filter(|p| matches!(*p, "announcements/create" | "eventEdit" | "edit" | "permissionsEdit" | "membersManage" | "joinRequestsManage" | "history")).map(str::to_string).collect();
    l.sort();
    l.dedup();
    l
}

pub fn parse_members(html: &str) -> Vec<Member> {
    html.split("class=\"member_block ")
        .skip(1)
        .filter_map(|b| {
            let account: u64 = between(b, "data-miniprofile=\"", "\"")?.parse().ok()?;
            Some(Member {
                id: account.checked_add(crate::social::STEAMID64_BASE)?,
                name: b.split_once("class=\"linkFriend\"").and_then(|x| between(x.1, ">", "</a>")).map(plain)?,
                avatar: b.split_once("playerAvatar").and_then(|x| between(x.1, "<img src=\"", "\"")).unwrap_or("").to_string(),
                status: between(b, "class=\"friendSmallText\">", "</div>").map(plain).unwrap_or_default(),
                rank: between(b, "class=\"rank_icon\" title=\"", "\"").map(crate::util::html_unescape).unwrap_or_default(),
                state: between(b, "playerAvatar ", "\"").unwrap_or("").trim().to_string(),
            })
        })
        .collect()
}

/// The address of a page without its query and the last "/".
pub(crate) fn base(url: &str) -> &str {
    url.split(['?', '#']).next().unwrap_or(url).trim_end_matches('/')
}

pub async fn load(client: &SteamClient, url: &str) -> Result<GroupInfo, String> {
    let l = crate::lang::steam();
    let web = crate::webapi::web_session(client).await?;
    let (xml, page) = (format!("{}/memberslistxml/?xml=1&l={l}", base(url)), format!("{}?l={l}", base(url)));
    let (xml, page) = tokio::join!(web.get_text(&xml), web.get_text(&page));
    let xml = xml.map_err(|e| format!("{e:#}"))?;
    let mut g = parse(&xml).ok_or_else(|| tr!("Группа не найдена.", "Group not found.").to_string())?;
    if let Ok(page) = page {
        (g.tag, g.founded) = parse_page(&page);
        g.tools = parse_tools(&page, url);
    }
    let (topics, news) = tokio::join!(load_topics(client, url, 1), crate::newsfeed::clan_events(g.id64, &g.name, 20));
    g.topics = topics.unwrap_or_default();
    g.news = news.unwrap_or_default();
    Ok(g)
}

pub async fn load_topics(client: &SteamClient, url: &str, page: u32) -> Result<Vec<Topic>, String> {
    let web = crate::webapi::web_session(client).await?;
    let html = web.get_text(&format!("{}/discussions/?l=english&fp={page}", base(url))).await.map_err(|e| format!("{e:#}"))?;
    Ok(crate::community::parse_topics(&html))
}

pub async fn load_members(client: &SteamClient, url: &str, page: u32) -> Result<Vec<Member>, String> {
    let web = crate::webapi::web_session(client).await?;
    let html = web.get_text(&format!("{}/members/?p={page}&l={}", base(url), crate::lang::steam())).await.map_err(|e| format!("{e:#}"))?;
    Ok(parse_members(&html))
}

/// Join (join = true) or leave the group. Visible to others (the profile's group list).
pub async fn membership(client: &SteamClient, g: &GroupInfo, join: bool) -> Result<(), String> {
    let web = crate::webapi::web_session(client).await?;
    let sid = web.sessionid().to_string();
    let page = format!("https://steamcommunity.com/groups/{}", g.url);
    let r = if join {
        web.post_form_text(&format!("{page}/"), &[("action", "join".into()), ("sessionID", sid)], &page).await
    } else {
        let me = client.steam_id().ok_or(tr!("нет входа", "not logged in"))?;
        web.post_form_text(
            &format!("https://steamcommunity.com/profiles/{me}/home_process"),
            &[("sessionID", sid), ("action", "leaveGroup".into()), ("groupId", g.id64.to_string())],
            &page,
        )
        .await
    };
    match r {
        Ok((200..=399, _)) => Ok(()),
        Ok((code, _)) => Err(trf!("Steam ответил кодом {code}.", "Steam answered with code {code}.")),
        Err(e) => Err(format!("{e:#}")),
    }
}

/// A section title with a link at the right end ("View all"); true when the link is clicked.
fn head(ui: &mut egui::Ui, title: &str, more: Option<&str>) -> bool {
    let mut hit = false;
    ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), 24.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
        ui.label(egui::RichText::new(title).font(theme::semibold(15.0)).color(Color32::WHITE));
        if let Some(m) = more {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| hit = theme::text_link(ui, m).clicked());
        }
    });
    let (l, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 1.0), egui::Sense::hover());
    ui.painter().rect_filled(l, 0.0, Color32::from_white_alpha(24));
    ui.add_space(6.0);
    hit
}

/// A big number with its caption under it, as "1,234 / IN GAME" on the site.
fn number(ui: &mut egui::Ui, n: u64, name: &str, c: Color32) {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        ui.label(egui::RichText::new(crate::store::group_digits(n)).font(theme::semibold(19.0)).color(c));
        ui.label(egui::RichText::new(name).size(11.5).color(c.gamma_multiply(0.75)));
    });
}

enum Act {
    News(FeedItem),
    Topic(String),
    Chat(u64, u64),
    Join(bool),
}

/// The start of an announcement: title, date, comments, the first lines.
fn news_row(ui: &mut egui::Ui, n: &FeedItem) -> bool {
    let w = ui.available_width();
    let pic = if n.image.is_some() && w > 460.0 { 170.0 } else { 0.0 };
    let (r, resp) = ui.allocate_exact_size(egui::vec2(w, 102.0), egui::Sense::click());
    if !ui.is_rect_visible(r) {
        return false;
    }
    if resp.hovered() {
        ui.painter().rect_filled(r, 2.0, Color32::from_white_alpha(12));
    }
    if let Some(u) = n.image.as_ref().filter(|_| pic > 0.0) {
        crate::newsfeed::cover_image(ui, egui::Rect::from_min_size(r.min + egui::vec2(6.0, 8.0), egui::vec2(pic - 14.0, 80.0)), u);
    }
    let inner = egui::Rect::from_min_max(r.min + egui::vec2(pic + 6.0, 6.0), r.max - egui::vec2(8.0, 6.0));
    let p = ui.painter_at(inner);
    let line = |t: &str, font: egui::FontId, c: Color32, rows: usize| {
        let mut job = egui::text::LayoutJob::simple(crate::richtext::fix(ui, t), font, c, inner.width());
        job.wrap.max_rows = rows;
        p.layout_job(job)
    };
    p.galley(inner.min, line(&n.title, theme::semibold(15.0), theme::LINK, 1), theme::LINK);
    let mut when = crate::comments::date(n.date);
    if n.comments > 0 {
        when.push_str(&trf!("  ·  комментариев: {}", "  ·  {} comments", crate::store::group_digits(n.comments.into())));
    }
    p.galley(inner.min + egui::vec2(0.0, 21.0), line(&when, egui::FontId::proportional(11.5), theme::WEAK, 1), theme::WEAK);
    p.galley(inner.min + egui::vec2(0.0, 39.0), line(&n.excerpt, egui::FontId::proportional(12.5), theme::TEXT2, 3), theme::TEXT2);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

fn state_color(state: &str) -> Color32 {
    match state {
        "in-game" => theme::IN_GAME,
        "online" => theme::ONLINE,
        _ => theme::OFFLINE,
    }
}

fn member_tile(ui: &mut egui::Ui, m: &Member, w: f32) {
    let (r, resp) = ui.allocate_exact_size(egui::vec2(w, 46.0), egui::Sense::click());
    ui.painter().rect_filled(r, 2.0, if resp.hovered() { theme::BUTTON() } else { theme::CARD() });
    let c = state_color(&m.state);
    let a = egui::Rect::from_min_size(r.min + egui::vec2(6.0, 6.0), egui::vec2(34.0, 34.0));
    if !m.avatar.is_empty() {
        egui::Image::new(m.avatar.as_str()).rounding(2.0).paint_quiet(ui, a);
    }
    ui.painter().rect_filled(egui::Rect::from_min_size(a.right_top(), egui::vec2(2.0, 34.0)), 0.0, c);
    let p = ui.painter_at(r.shrink(4.0));
    p.text(egui::pos2(a.right() + 9.0, r.center().y - 8.0), egui::Align2::LEFT_CENTER, crate::richtext::fix(ui, &m.name), egui::FontId::proportional(13.0), c);
    let under = if m.rank.is_empty() { m.status.clone() } else { format!("{} · {}", m.rank, m.status) };
    p.text(egui::pos2(a.right() + 9.0, r.center().y + 8.0), egui::Align2::LEFT_CENTER, crate::richtext::fix(ui, &under), egui::FontId::proportional(11.0), theme::WEAK);
    if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
        crate::route::open(format!("https://steamcommunity.com/profiles/{}", m.id));
    }
}

impl LauncherApp {
    pub(crate) fn open_group(&mut self, url: String) {
        self.close_extras(crate::View::Group);
        let url = base(&url).to_string();
        self.group_ui = GroupUi { url: Some(url.clone()), pages: [1, 1], ..Default::default() };
        self.view = crate::View::Group;
        let mut s = self.net.locked();
        s.comm_topic = None;
        s.comm_msg = None;
        s.group_topics = None;
        s.group_members = None;
        s.group_data.clear();
        let (me, chats) = (s.my_id, s.chat_groups.is_some());
        drop(s);
        let _ = self.tx.send(Cmd::GroupInfo(url));
        if let Some(me) = me {
            let _ = self.tx.send(Cmd::ProfileExtra(me));
        }
        if !chats {
            let _ = self.tx.send(Cmd::ChatGroups);
        }
    }

    pub(crate) fn group_contents(&mut self, ui: &mut egui::Ui, net: &NetState) {
        let Some(url) = self.group_ui.url.clone() else { return };
        let g = match net.groups_info.get(&url) {
            None => {
                crate::spin::spinner(ui);
                return;
            }
            Some(Ok(g)) => g.clone(),
            Some(Err(e)) => {
                theme::empty(ui, theme::icon_person, tr!("Группа не загрузилась", "The group did not load"), e);
                return;
            }
        };
        let mut act = None;
        let mut cmds = Vec::new();
        if self.group_ui.acts != net.group_acts {
            self.group_ui.acts = net.group_acts;
            self.group_ui.admin.forget();
            if let Some((_, act)) = self.net.locked().group_unsent.take().filter(|u| u.0 == url) {
                self.group_ui.admin.give_back(act);
            }
        }
        let me = groupadmin::Group { url: &url, id64: g.id64, name: &g.name };
        egui::ScrollArea::vertical().id_salt(("group", &url, self.group_ui.tab as u8)).auto_shrink([false, false]).show(ui, |ui| {
            theme::centered(ui, 1040.0, |ui| {
                self.group_head(ui, net, &g, &url, &mut act);
                let before = self.group_ui.tab;
                ui.horizontal_wrapped(|ui| {
                    let t = &mut self.group_ui.tab;
                    theme::tab_value(ui, t, Tab::Overview, tr!("Обзор", "Overview"));
                    theme::tab_value(ui, t, Tab::News, tr!("Объявления", "Announcements"));
                    theme::tab_value(ui, t, Tab::Topics, tr!("Обсуждения", "Discussions"));
                    theme::tab_value(ui, t, Tab::Members, tr!("Участники", "Members"));
                    theme::tab_value(ui, t, Tab::Events, tr!("События", "Events"));
                    theme::tab_value(ui, t, Tab::Comments, tr!("Комментарии", "Comments"));
                    if !g.tools.is_empty() {
                        theme::tab_value(ui, t, Tab::Manage, tr!("Управление", "Manage"));
                    }
                });
                if before != self.group_ui.tab && net.comm_topic.is_some() {
                    self.net.locked().comm_topic = None;
                }
                ui.add_space(10.0);
                let key = Key::group(g.id64);
                match self.group_ui.tab {
                    Tab::Overview => {
                        let wide = ui.available_width() >= 700.0;
                        if !wide {
                            self.group_side(ui, net, &g, &mut act);
                            ui.add_space(14.0);
                            self.group_overview(ui, net, &g, key, &mut act, &mut cmds);
                            return;
                        }
                        let side = 250.0;
                        ui.horizontal_top(|ui| {
                            ui.spacing_mut().item_spacing.x = 24.0;
                            let w = ui.available_width() - side - 24.0;
                            ui.vertical(|ui| {
                                ui.set_width(w);
                                self.group_overview(ui, net, &g, key, &mut act, &mut cmds);
                            });
                            ui.vertical(|ui| {
                                ui.set_width(side);
                                self.group_side(ui, net, &g, &mut act);
                            });
                        });
                    }
                    Tab::News => {
                        for n in &g.news {
                            if news_row(ui, n) {
                                act = Some(Act::News(n.clone()));
                            }
                        }
                        if g.news.is_empty() {
                            theme::empty(ui, theme::icon_news, tr!("Объявлений нет", "No announcements"), tr!("Группа ничего не объявляла.", "The group has announced nothing."));
                        }
                    }
                    Tab::Topics => self.group_topics(ui, net, &url, &mut act),
                    Tab::Members => self.group_members(ui, net, &g, &url),
                    Tab::Events => groupadmin::events_page(ui, &mut self.group_ui.admin, net, &me, &mut cmds),
                    Tab::Manage => groupadmin::manage_page(ui, &mut self.group_ui.admin, net, &me, &g.tools, &mut cmds),
                    Tab::Comments => crate::comments::show(ui, key, true, &mut self.group_ui.comments, net, &mut cmds),
                }
                ui.add_space(20.0);
            });
        });
        // People on the loaded page of members are already in it.
        let inside = match &net.group_members {
            Some((u, _, Ok(l))) if *u == url => l.iter().map(|m| m.id).collect(),
            _ => Default::default(),
        };
        groupadmin::windows(ui.ctx(), &mut self.group_ui.admin, net, &me, &inside, &mut cmds);
        for c in cmds {
            let _ = self.tx.send(c);
        }
        match act {
            None => {}
            Some(Act::News(n)) => self.open_news_item(n),
            Some(Act::Topic(u)) => {
                self.group_ui.tab = Tab::Topics;
                let _ = self.tx.send(Cmd::CommTopic { url: u, page: 0 });
            }
            Some(Act::Chat(group, chat)) => {
                self.open_groups();
                self.groups_ui.current = Some((group, chat));
            }
            Some(Act::Join(join)) => {
                let _ = self.tx.send(Cmd::GroupMembership { url, info: Box::new(g), join });
                self.group_ui.confirm = None;
            }
        }
    }

    /// Avatar, "STEAM GROUP", the name with the tag, the motto, join or leave.
    fn group_head(&mut self, ui: &mut egui::Ui, net: &NetState, g: &GroupInfo, url: &str, act: &mut Option<Act>) {
        // Am I a member: Steam names only the first groups of a profile, the rest come as numbers.
        let member = net
            .my_id
            .and_then(|me| net.profile_extra.get(&me))
            .and_then(|x| x.as_ref().ok())
            .map(|x| (g.id64 != 0 && x.group_ids.contains(&g.id64)) || x.groups.iter().any(|m| base(&m.url).eq_ignore_ascii_case(url)));
        ui.add_space(12.0);
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 18.0;
            let (a, resp) = ui.allocate_exact_size(egui::vec2(120.0, 120.0), egui::Sense::click());
            ui.painter().rect_filled(a, 2.0, theme::CARD());
            if !g.avatar.is_empty() {
                egui::Image::new(g.avatar.as_str()).rounding(2.0).paint_quiet(ui, a);
                if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    crate::viewer::open_one(ui.ctx(), g.avatar.clone(), g.name.clone());
                }
            }
            ui.vertical(|ui| {
                ui.set_width(ui.available_width());
                ui.label(egui::RichText::new(tr!("ГРУППА STEAM", "STEAM GROUP")).size(12.0).color(theme::WEAK));
                ui.horizontal_wrapped(|ui| {
                    ui.label(egui::RichText::new(crate::richtext::fix(ui, &g.name)).size(26.0).color(Color32::WHITE));
                    if !g.tag.is_empty() {
                        ui.label(egui::RichText::new(crate::richtext::fix(ui, &g.tag)).size(18.0).color(theme::WEAK));
                    }
                });
                if !g.headline.is_empty() && g.headline != g.name {
                    ui.add(egui::Label::new(egui::RichText::new(crate::richtext::fix(ui, &g.headline)).color(theme::TEXT2)).wrap());
                }
                ui.add_space(8.0);
                match (self.group_ui.confirm, member) {
                    (Some(join), _) => {
                        ui.label(if join {
                            tr!("Вступить? Группа появится в вашем профиле.", "Join? The group appears in your profile.")
                        } else {
                            tr!("Выйти из группы? Если она закрытая, вернуться можно только по приглашению.", "Leave the group? If it is private, you can only come back by invitation.")
                        });
                        ui.horizontal(|ui| {
                            if crate::exp::button(ui, if join { tr!("Вступить", "Join") } else { tr!("Выйти", "Leave") }).clicked() {
                                *act = Some(Act::Join(join));
                            }
                            if ui.button(tr!("Отмена", "Cancel")).clicked() {
                                self.group_ui.confirm = None;
                            }
                        });
                    }
                    (None, Some(is)) => {
                        let t = if is { tr!("Выйти из группы", "Leave Group") } else { tr!("Вступить в группу", "Join Group") };
                        ui.horizontal(|ui| {
                            if is && ui.button(tr!("Пригласить друзей...", "Invite friends...")).clicked() {
                                self.group_ui.admin.invite = Some(Default::default());
                            }
                            if crate::exp::button(ui, t).clicked() {
                                self.group_ui.confirm = Some(!is);
                            }
                        });
                    }
                    _ => {}
                }
                if let Some(m) = net.group_msg.as_ref() {
                    ui.label(egui::RichText::new(m).size(12.0).color(theme::WARN));
                }
            });
        });
        ui.add_space(10.0);
    }

    /// The right column: the numbers, the chat, the founding date.
    fn group_side(&mut self, ui: &mut egui::Ui, net: &NetState, g: &GroupInfo, act: &mut Option<Act>) {
        theme::block(ui, |ui| {
            ui.set_width(ui.available_width());
            number(ui, g.members, tr!("УЧАСТНИКОВ", "MEMBERS"), theme::TEXT);
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 26.0;
                number(ui, g.in_game, tr!("В ИГРЕ", "IN-GAME"), theme::IN_GAME);
                number(ui, g.online, tr!("В СЕТИ", "ONLINE"), theme::ONLINE);
            });
            if !g.founded.is_empty() {
                ui.add_space(8.0);
                ui.label(egui::RichText::new(tr!("Основана", "Founded")).size(11.5).color(theme::WEAK));
                ui.label(egui::RichText::new(&g.founded).color(theme::TEXT));
            }
        });
        ui.add_space(10.0);
        // The chat of the group is a chat room of the same name, when I am in it.
        let chat = match &net.chat_groups {
            Some(Ok(l)) => l.iter().find(|c| c.name == g.name).map(|c| (c.group_id, c.default_chat)),
            _ => None,
        };
        theme::block(ui, |ui| {
            ui.set_width(ui.available_width());
            number(ui, g.in_chat, tr!("УЧАСТНИКОВ В ЧАТЕ", "MEMBERS IN CHAT"), theme::TEXT2);
            if let Some((group, chat)) = chat {
                ui.add_space(6.0);
                if theme::accent_button(ui, tr!("Войти в чат", "Enter Chat Room")).clicked() {
                    *act = Some(Act::Chat(group, chat));
                }
            }
        });
    }

    fn group_overview(&mut self, ui: &mut egui::Ui, net: &NetState, g: &GroupInfo, key: Key, act: &mut Option<Act>, cmds: &mut Vec<Cmd>) {
        if !g.summary.is_empty() {
            head(ui, &trf!("О группе {}", "About {}", crate::richtext::fix(ui, &g.name)), None);
            crate::richtext::show(ui, &g.summary);
            ui.add_space(14.0);
        }
        if !g.topics.is_empty() {
            if head(ui, tr!("Обсуждения", "Discussions"), Some(tr!("Все обсуждения", "View all"))) {
                self.group_ui.tab = Tab::Topics;
            }
            if let Some(u) = crate::community::topics_list(ui, &g.topics[..g.topics.len().min(4)]) {
                *act = Some(Act::Topic(u));
            }
            ui.add_space(14.0);
        }
        if !g.news.is_empty() {
            if head(ui, tr!("Последние объявления", "Recent announcements"), Some(tr!("Все объявления", "View all"))) {
                self.group_ui.tab = Tab::News;
            }
            for n in g.news.iter().take(3) {
                if news_row(ui, n) {
                    *act = Some(Act::News(n.clone()));
                }
            }
            ui.add_space(14.0);
        }
        head(ui, tr!("Комментарии", "Comments"), None);
        crate::comments::show(ui, key, true, &mut self.group_ui.comments, net, cmds);
    }

    /// Ask for the page of topics or members that is on the screen, once.
    fn group_ask(&mut self, url: &str, members: bool) -> u32 {
        let page = self.group_ui.pages[members as usize].max(1);
        if self.group_ui.asked != Some((members, page)) {
            self.group_ui.asked = Some((members, page));
            let _ = self.tx.send(Cmd::GroupList { url: url.to_string(), page, members });
        }
        page
    }

    fn group_topics(&mut self, ui: &mut egui::Ui, net: &NetState, url: &str, act: &mut Option<Act>) {
        if net.comm_topic.is_some() {
            let mut draft = std::mem::take(&mut self.group_ui.draft);
            self.topic_page(ui, net, tr!("Обсуждения", "Discussions"), &Default::default(), &mut draft);
            self.group_ui.draft = draft;
            return;
        }
        if let Some(m) = &net.comm_msg {
            ui.weak(m);
        }
        let page = self.group_ask(url, false);
        let list = match &net.group_topics {
            Some((u, p, r)) if u == url && *p == page => r,
            _ => {
                crate::spin::spinner(ui);
                return;
            }
        };
        match list {
            Err(e) => {
                ui.label(trf!("Не удалось загрузить: {e}", "Could not load: {e}"));
            }
            Ok(l) => {
                if let Some(u) = crate::community::topics_list(ui, l) {
                    *act = Some(Act::Topic(u));
                }
                // Steam does not say how many topics there are: one more page while this one is full.
                let pages = page + (l.len() as u32 >= TOPICS) as u32;
                if let Some(n) = theme::pager(ui, egui::Align::Center, page - 1, pages) {
                    self.group_ui.pages[0] = n + 1;
                }
            }
        }
    }

    fn group_members(&mut self, ui: &mut egui::Ui, net: &NetState, g: &GroupInfo, url: &str) {
        let page = self.group_ask(url, true);
        let list = match &net.group_members {
            Some((u, p, r)) if u == url && *p == page => r,
            _ => {
                crate::spin::spinner(ui);
                return;
            }
        };
        let l = match list {
            Err(e) => {
                ui.label(trf!("Не удалось загрузить: {e}", "Could not load: {e}"));
                return;
            }
            Ok(l) => l,
        };
        if l.is_empty() {
            theme::empty(ui, theme::icon_person, tr!("Список закрыт", "The list is hidden"), tr!("Группа показывает участников только своим.", "The group shows its members only to its own people."));
            return;
        }
        let gap = 8.0;
        let cols = ((ui.available_width() + gap) / (230.0 + gap)).floor().max(1.0) as usize;
        let w = (ui.available_width() + gap) / cols as f32 - gap;
        ui.spacing_mut().item_spacing = egui::vec2(gap, gap);
        for row in l.chunks(cols) {
            ui.horizontal(|ui| {
                for m in row {
                    member_tile(ui, m, w);
                }
            });
        }
        ui.add_space(6.0);
        if let Some(n) = theme::pager(ui, egui::Align::Center, page - 1, g.members.div_ceil(MEMBERS as u64) as u32) {
            self.group_ui.pages[1] = n + 1;
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn parse_xml() {
        let xml = "<memberList><groupID64>103582791429521408</groupID64><groupDetails><groupName><![CDATA[Valve]]></groupName>\
            <groupURL><![CDATA[Valve]]></groupURL><headline><![CDATA[Valve]]></headline><summary><![CDATA[Строка 1<br>Строка 2]]></summary>\
            <avatarFull><![CDATA[https://a/full.jpg]]></avatarFull><memberCount>12345</memberCount><membersInChat>1</membersInChat>\
            <membersInGame>20</membersInGame><membersOnline>300</membersOnline></groupDetails></memberList>";
        let g = super::parse(xml).unwrap();
        assert_eq!(g.id64, 103582791429521408);
        assert_eq!(g.name, "Valve");
        assert_eq!(g.members, 12345);
        assert_eq!(g.online, 300);
        assert_eq!(g.summary, vec![crate::richtext::Item::Text("Строка 1\nСтрока 2".into())]);
    }

    #[test]
    fn members_and_header() {
        let html = r#"<span class="grouppage_header_abbrev" style="x">Tag &amp; co</span><div class="groupstat"><div class="label">Founded</div><div class="data">23 September, 2013</div></div>
            <div class="member_block " data-miniprofile="5"><div class="rank_icon" title="Group Officer"></div><div class="playerAvatar in-game"><a href="x"><img src="https://a/1.jpg"></a></div>
            <div class="member_block_content in-game"><div><a class="linkFriend" href="x">A&lt;b</a></div><div class="friendSmallText">In-Game<br>Dota 2</div></div></div>
            <div class="member_block last" data-miniprofile="nope"></div>"#;
        assert_eq!(super::parse_page(html), ("Tag & co".into(), "23 September, 2013".into()));
        let m = super::parse_members(html);
        assert_eq!(m.len(), 1);
        assert_eq!((m[0].name.as_str(), m[0].rank.as_str(), m[0].state.as_str(), m[0].id), ("A<b", "Group Officer", "in-game", 76561197960265733));
    }

    #[test]
    #[ignore]
    fn group_live() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let mut c = steam::steam_client::SteamClient::new();
            c.restore_session().await.unwrap();
            let url = "https://steamcommunity.com/groups/steamuniverse";
            let g = super::load(&c, url).await.unwrap();
            println!("{} | {} | members {} online {} | founded {} | topics {} news {}", g.name, g.tag, g.members, g.online, g.founded, g.topics.len(), g.news.len());
            assert!(!g.tag.is_empty() && !g.founded.is_empty() && g.topics.len() >= 5);
            let m = super::load_members(&c, url, 2).await.unwrap();
            println!("members on page 2: {}, with a name {}", m.len(), m.iter().filter(|x| !x.name.is_empty()).count());
            assert!(m.len() > 20);
        });
    }
}
