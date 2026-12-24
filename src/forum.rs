//! Steam forums: the home of the discussions (Steam's own forums and feature groups), a forum with
//! its sub forums, search and pages. The topic itself is in community.rs. Sources - the pages of the
//! Steam community as a browser sees them.

use crate::community::{parse_topics, topics_list, Topic};
use crate::net::{Cmd, NetState};
use crate::util::between;
use crate::{theme, webapi, LauncherApp};
use steam::steam_client::SteamClient;
use eframe::egui;
use std::sync::Arc;

pub const HOME: &str = "https://steamcommunity.com/discussions/";

/// What is asked: a forum, a page of it, a search in it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Key {
    pub url: String,
    pub query: String,
    /// Search results by time instead of relevance.
    pub newest: bool,
    /// From 1.
    pub page: u32,
}

/// A line of a list of forums.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sub {
    pub url: String,
    pub name: String,
    pub topics: u64,
    /// Time of the last post (home page only).
    pub last: u64,
    /// Picture of a group.
    pub avatar: String,
    /// The forum on the page.
    pub here: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Forum {
    pub name: String,
    pub list: Vec<Topic>,
    pub total: u64,
    pub per_page: u32,
    pub subs: Vec<Sub>,
    pub can_post: bool,
    /// Where a new topic is sent.
    pub post_url: String,
    pub appid: u64,
}

/// The home of the discussions: Steam's forums, forums about tools; on the right of each - groups.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Home {
    pub steam: (Vec<Sub>, Vec<Sub>),
    pub tools: (Vec<Sub>, Vec<Sub>),
}

fn text(s: &str) -> String {
    crate::store::plain_text(s).split_whitespace().collect::<Vec<_>>().join(" ")
}

/// "199,321 discussion threads" -> 199321.
fn number(s: &str) -> u64 {
    s.trim_start().chars().take_while(|c| c.is_ascii_digit() || *c == ',').filter(char::is_ascii_digit).collect::<String>().parse().unwrap_or(0)
}

/// Text of the element with this class.
fn inner<'a>(h: &'a str, class: &str) -> Option<&'a str> {
    let t = &h[h.find(class)?..];
    between(t, ">", "</div>")
}

fn steam_url(u: &str) -> Option<String> {
    u.starts_with("https://steamcommunity.com/").then(|| u.replace("&amp;", "&"))
}

fn parse_rows(html: &str) -> (Vec<Sub>, Vec<Sub>) {
    let rows = html
        .split("class=\"discussions_forum_row")
        .skip(1)
        .filter_map(|b| {
            Some(Sub {
                url: steam_url(between(b, "<a href=\"", "\"")?)?,
                name: inner(b, "discussions_forumlist_forumname").map(text).filter(|n| !n.is_empty())?,
                topics: inner(b, "discussions_forumlist_topiccount").map_or(0, number),
                last: between(b, "data-timestamp=\"", "\"").and_then(|n| n.parse().ok()).unwrap_or(0),
                ..Default::default()
            })
        })
        .collect();
    let groups = html
        .split("class=\"recent_game_discussion ")
        .skip(1)
        .filter_map(|b| {
            Some(Sub {
                url: steam_url(between(b, "href=\"", "\"")?)?,
                name: inner(b, "recent_game_discussion_name").map(text).filter(|n| !n.is_empty())?,
                topics: inner(b, "recent_game_discussion_count").map_or(0, number),
                avatar: between(b, "<img src=\"", "\"").unwrap_or("").to_string(),
                ..Default::default()
            })
        })
        .collect();
    (rows, groups)
}

pub fn parse_home(html: &str) -> Home {
    let part = |id: &str| html.split_once(id).map(|x| x.1.split("class=\"grouppage_content_area\"").next().unwrap_or("")).map(parse_rows).unwrap_or_default();
    Home { steam: part("id=\"forum_list_general\""), tools: part("id=\"forum_list_tools\"") }
}

pub fn parse_forum(html: &str) -> Forum {
    let mut f = Forum { per_page: 15, ..Default::default() };
    if let Some(args) = between(html, "InitializeForum(", "\n") {
        if let Some((json, tail)) = args.split_once(", {").and_then(|x| x.1.split_once("}, '")) {
            let v: serde_json::Value = serde_json::from_str(&format!("{{{json}}}")).unwrap_or_default();
            let s = |k: &str| v[k].as_str().unwrap_or("").to_string();
            f.name = s("forum_display_name");
            f.total = v["total_count"].as_u64().unwrap_or(0);
            f.per_page = v["pagesize"].as_u64().filter(|n| (1..=100).contains(n)).unwrap_or(15) as u32;
            f.can_post = v["permissions"]["can_post"].as_u64() == Some(1);
            f.appid = v["appid"].as_u64().unwrap_or(0);
            // "https://steamcommunity.com/forum/<owner>/General/" + createtopic/<feature>/
            if let Some(base) = tail.split('\'').next().filter(|b| b.starts_with("https://steamcommunity.com/forum/")) {
                f.post_url = format!("{base}createtopic/{}/", s("feature"));
            }
        }
    }
    f.subs = html
        .split("class=\"rightbox_list_option ")
        .skip(1)
        .filter_map(|b| {
            Some(Sub {
                url: steam_url(between(b, "class=\"whiteLink\" href=\"", "\"")?)?,
                name: between(b, "class=\"whiteLink\"", "</a>").and_then(|x| x.split_once('>')).map(|x| text(x.1)).filter(|n| !n.is_empty())?,
                topics: inner(b, "forum_list_postcount").map_or(0, number),
                here: b.trim_start().starts_with("selected"),
                ..Default::default()
            })
        })
        .collect();
    if html.contains("class=\"post_searchresult\"") || html.contains("discussion_search_pagingcontrols") {
        f.per_page = 10;
        f.total = between(html, "Showing ", " entries").and_then(|x| x.rsplit(' ').next()).map_or(0, number);
        for b in html.split("class=\"post_searchresult\"").skip(1) {
            let forum = between(b, "class=\"searchresult_forum_link\"", "</a>").and_then(|x| x.split_once('>')).map(|x| text(x.1)).unwrap_or_default();
            let topics = parse_topics(b);
            if topics.is_empty() {
                f.list.extend(parse_post(b).map(|t| Topic { forum: forum.clone(), ..t }));
            }
            f.list.extend(topics.into_iter().map(|t| Topic { forum: forum.clone(), ..t }));
        }
    } else {
        f.list = parse_topics(html);
    }
    f
}

/// A single post among the results: the topic it is in, its time and text.
fn parse_post(b: &str) -> Option<Topic> {
    let link = b.split_once("forum_topic_link\" href=\"")?.1;
    Some(Topic {
        url: steam_url(link.split('"').next()?)?,
        // The tooltip before the name holds no bare ">": it is escaped.
        title: between(link, ">", "</a>").map(text).filter(|n| !n.is_empty())?,
        last: between(b, "data-timestamp=\"", "\"").and_then(|n| n.parse().ok()).unwrap_or(0),
        hint: between(b, "post_searchresult_simplereply\"", "</div>").and_then(|x| x.split_once('>')).map(|x| text(x.1)).unwrap_or_default(),
        ..Default::default()
    })
}

/// All posts of one person ("View Posts").
const POSTS: &str = "/posthistory/";

/// Address of a page of a forum or of a search in it.
fn address(k: &Key) -> Result<String, String> {
    let mut u = url::Url::parse(&k.url).ok().filter(|u| u.scheme() == "https" && u.host_str() == Some("steamcommunity.com")).ok_or("bad forum address")?;
    if k.url.ends_with(POSTS) {
        u.query_pairs_mut().append_pair("q", &k.query).append_pair("l", "english").append_pair("p", &k.page.to_string());
        return Ok(u.into());
    }
    if k.query.is_empty() {
        u.query_pairs_mut().append_pair("l", "english").append_pair("fp", &k.page.to_string());
        return Ok(u.into());
    }
    // The search is one for all sub forums: ".../discussions/<n>/" -> ".../discussions/search/".
    let path = u.path().to_string();
    let base = if path.starts_with("/discussions") { "/discussions/forum/".to_string() } else { path.split_once("/discussions").map(|x| format!("{}/discussions/", x.0)).unwrap_or(path) };
    u.set_path(&format!("{base}search/"));
    u.set_query(None);
    u.query_pairs_mut().append_pair("q", &k.query).append_pair("sort", if k.newest { "time" } else { "relevance" }).append_pair("l", "english").append_pair("p", &k.page.to_string());
    Ok(u.into())
}

pub async fn load(client: &SteamClient, k: &Key) -> Result<Forum, String> {
    let web = webapi::web_session(client).await?;
    let html = web.get_text(&address(k)?).await.map_err(|e| format!("{e:#}"))?;
    Ok(parse_forum(&html))
}

pub async fn load_home(client: &SteamClient) -> Result<Home, String> {
    let web = webapi::web_session(client).await?;
    let html = web.get_text(&format!("{HOME}?l=english")).await.map_err(|e| format!("{e:#}"))?;
    let h = parse_home(&html);
    if h.steam.0.is_empty() {
        return Err(tr!("Steam прислал страницу без форумов", "Steam sent a page without forums").into());
    }
    Ok(h)
}

/// State of an open forum (a page of the community or a tab of a game's hub).
#[derive(Default)]
pub struct ForumUi {
    pub key: Key,
    /// The search field.
    typed: String,
    /// Steam's names of sub forums; a search page does not repeat them.
    subs: Vec<Sub>,
}

impl ForumUi {
    pub fn open(url: impl Into<String>) -> Self {
        ForumUi { key: Key { url: url.into(), page: 1, ..Default::default() }, ..Default::default() }
    }

    /// The forum: topics on the left, search, "New topic" and sub forums on the right (below in a
    /// narrow window). `topic` - the topic to open, `new` - "New topic" was pressed.
    fn show(&mut self, ui: &mut egui::Ui, net: &NetState, cmds: &mut Vec<Cmd>, new: &mut Option<(String, String)>) -> Option<String> {
        let mut topic = None;
        let answer = match &net.forum {
            Some((k, r)) if *k == self.key => Some(r),
            _ => {
                if net.account.is_some() && net.forum_asked.as_ref() != Some(&self.key) {
                    cmds.push(Cmd::Forum(self.key.clone()));
                }
                None
            }
        };
        if let Some(Ok(f)) = answer {
            if !f.subs.is_empty() && self.subs != f.subs {
                self.subs = f.subs.clone();
            }
        }
        let posts = self.key.url.ends_with(POSTS);
        let wide = ui.available_width() > 760.0;
        let side = 250.0;
        let w = ui.available_width();
        let mut list = |this: &mut Self, ui: &mut egui::Ui| match answer {
            None => {
                crate::spin::spinner(ui);
            }
            Some(Err(e)) => {
                ui.label(trf!("Не удалось загрузить: {e}", "Could not load: {e}"));
                if ui.button(tr!("Повторить", "Try again")).clicked() {
                    cmds.push(Cmd::Forum(this.key.clone()));
                }
            }
            Some(Ok(f)) => {
                let pages = (f.total as u32).div_ceil(f.per_page.max(1));
                ui.horizontal(|ui| {
                    let title = if this.key.query.is_empty() && posts { tr!("Сообщения на форумах", "Post History").into() } else if this.key.query.is_empty() { f.name.clone() } else { trf!("Поиск: {}", "Search: {}", this.key.query) };
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if !f.list.is_empty() {
                            let first = (this.key.page - 1) as u64 * f.per_page as u64 + 1;
                            ui.label(egui::RichText::new(trf!("{}-{} из {}", "{}-{} of {}", first, first + f.list.len() as u64 - 1, crate::store::group_digits(f.total.max(f.list.len() as u64)))).size(12.0).color(theme::DIM));
                        }
                        if !this.key.query.is_empty() && !posts {
                            egui::ComboBox::from_id_salt("forum_sort").width(150.0).selected_text(if this.key.newest { tr!("Сначала новые", "Newest first") } else { tr!("По совпадению", "Relevance") }).show_ui(ui, |ui| {
                                for (v, n) in [(false, tr!("По совпадению", "Relevance")), (true, tr!("Сначала новые", "Newest first"))] {
                                    if ui.selectable_label(this.key.newest == v, n).clicked() {
                                        this.key = Key { newest: v, page: 1, ..this.key.clone() };
                                    }
                                }
                            });
                        }
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            ui.add(egui::Label::new(egui::RichText::new(crate::richtext::fix(ui, &title)).font(theme::semibold(15.0)).color(egui::Color32::WHITE)).truncate());
                        });
                    });
                });
                ui.add_space(4.0);
                if f.list.is_empty() {
                    theme::empty(ui, theme::icon_chat, if posts { tr!("Сообщений нет", "No posts") } else { tr!("Тем нет", "No topics") }, if posts { "" } else if this.key.query.is_empty() { tr!("В этом разделе пока ничего не обсуждали.", "Nothing has been discussed here yet.") } else { tr!("Попробуйте другие слова.", "Try other words.") });
                }
                topic = topics_list(ui, &f.list);
                ui.add_space(6.0);
                if let Some(n) = theme::pager(ui, egui::Align::Center, this.key.page - 1, pages) {
                    this.key.page = n + 1;
                }
                ui.add_space(12.0);
            }
        };
        if wide {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 14.0;
                ui.vertical(|ui| {
                    ui.set_width(w - side - 14.0);
                    ui.spacing_mut().item_spacing.x = 8.0;
                    list(self, ui);
                });
                ui.vertical(|ui| {
                    ui.set_width(side);
                    ui.spacing_mut().item_spacing.x = 8.0;
                    self.side(ui, answer, new);
                });
            });
        } else {
            self.side(ui, answer, new);
            ui.add_space(8.0);
            list(self, ui);
        }
        topic
    }

    fn side(&mut self, ui: &mut egui::Ui, answer: Option<&Result<Arc<Forum>, String>>, new: &mut Option<(String, String)>) {
        let w = ui.available_width();
        // Steam has no search inside the discussions of one mod.
        if !self.key.url.contains("/filedetails/") {
            let e = theme::search_field(ui, &mut self.typed, tr!("Поиск по обсуждениям", "Search discussions"), w.min(420.0));
            if e.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) || (self.typed.is_empty() && !self.key.query.is_empty() && e.changed()) {
                self.key = Key { query: self.typed.trim().to_string(), page: 1, ..self.key.clone() };
            }
        }
        ui.add_space(6.0);
        if let Some(Ok(f)) = answer.filter(|_| self.key.query.is_empty() && !self.key.url.ends_with(POSTS)) {
            if f.can_post && !f.post_url.is_empty() {
                if crate::exp::button(ui, tr!("Начать обсуждение", "Start a New Discussion")).clicked() {
                    *new = Some((self.key.url.clone(), f.name.clone()));
                }
            } else {
                ui.label(egui::RichText::new(tr!("Создавать темы в этом разделе Steam вам не разрешает.", "Steam does not let you create topics in this forum.")).size(11.5).color(theme::DIM));
            }
            ui.add_space(8.0);
        }
        if self.subs.len() > 1 {
            crate::pagekit::dark(ui, |ui| {
                crate::pagekit::side_title(ui, tr!("Разделы", "Sub forums"));
                ui.spacing_mut().item_spacing.y = 1.0;
                for s in self.subs.clone() {
                    if crate::pagekit::side_row(ui, self.key.query.is_empty() && s.here, &s.name, &crate::store::group_digits(s.topics)).clicked() {
                        self.key = Key { url: s.url, page: 1, ..Default::default() };
                        self.typed.clear();
                    }
                }
            });
            ui.add_space(8.0);
        }
        crate::pagekit::dark(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            if theme::text_link(ui, tr!("Правила обсуждений", "Discussions Rules and Guidelines")).clicked() {
                crate::storewin::ask(crate::storewin::UiReq::Link("https://help.steampowered.com/faqs/view/6862-8119-C23E-EA7B".into()));
            }
            if theme::text_link(ui, tr!("Мои сообщения на форумах", "Post History")).clicked() {
                self.key = Key { url: format!("https://steamcommunity.com/my{POSTS}"), page: 1, ..Default::default() };
            }
        });
    }
}

/// A forum in a list: the name on the left, the number of topics (and the last post) on the right.
fn forum_row(ui: &mut egui::Ui, s: &Sub, on: bool) -> egui::Response {
    let big = s.last > 0 || !s.avatar.is_empty();
    let (r, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), if big { 40.0 } else { 28.0 }), egui::Sense::click());
    if ui.is_rect_visible(r) {
        ui.painter().rect_filled(r, 2.0, if on { theme::SELECTED() } else if resp.hovered() { theme::BUTTON() } else { theme::CARD() });
        let small = egui::FontId::proportional(11.5);
        let mut x = r.left() + 10.0;
        if !s.avatar.is_empty() {
            let a = egui::Rect::from_min_size(r.min + egui::vec2(4.0, 4.0), egui::vec2(32.0, 32.0));
            crate::theme::QuietImage::paint_quiet(&egui::Image::new(s.avatar.as_str()), ui, a);
            x = a.right() + 10.0;
        }
        let n = crate::store::group_digits(s.topics);
        let p = ui.painter();
        let mut right = r.right() - 10.0;
        if s.last > 0 {
            p.text(egui::pos2(right, r.center().y), egui::Align2::RIGHT_CENTER, crate::comments::date(s.last), small.clone(), theme::DIM);
            right -= 128.0;
        }
        let nr = p.text(egui::pos2(right, r.center().y), egui::Align2::RIGHT_CENTER, n, small, theme::TEXT2);
        let mut job = egui::text::LayoutJob::simple_singleline(crate::richtext::fix(ui, &s.name), egui::FontId::proportional(13.0), if on { egui::Color32::WHITE } else { theme::LIGHT_BLUE });
        job.wrap = egui::text::TextWrapping::truncate_at_width((nr.left() - x - 8.0).max(20.0));
        let g = p.layout_job(job);
        p.galley(egui::pos2(x, r.center().y - g.size().y / 2.0), g, theme::LIGHT_BLUE);
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(trf!("Тем: {}", "Topics: {}", crate::store::group_digits(s.topics)))
}

/// The page "Discussions" of the community.
#[derive(Default)]
pub struct ForumsUi {
    /// 0 - Steam's forums, 1 - forums of games, 2 - tools and servers.
    pub tab: u8,
    pub open: Option<ForumUi>,
    typed: String,
}

impl LauncherApp {
    pub(crate) fn open_forums(&mut self, url: Option<&str>) {
        self.close_extras(crate::View::Forums);
        self.view = crate::View::Forums;
        self.forums_ui.open = url.map(ForumUi::open);
        self.net.locked().comm_topic = None;
    }

    /// A forum with its topic list or the open topic. Used by the page of discussions and by a hub.
    pub(crate) fn forum_view(&mut self, ui: &mut egui::Ui, net: &NetState, f: &mut ForumUi) {
        if net.comm_topic.is_some() {
            let mut draft = std::mem::take(&mut self.community_ui.draft);
            egui::ScrollArea::vertical().id_salt("topic").auto_shrink([false, false]).show(ui, |ui| {
                let name = f.subs.iter().find(|s| s.here).map_or(tr!("Обсуждения", "Discussions").to_string(), |s| s.name.clone());
                theme::centered(ui, 1160.0, |ui| self.topic_page(ui, net, &name, f, &mut draft))
            });
            self.community_ui.draft = draft;
            return;
        }
        let (mut cmds, mut new, mut topic) = (Vec::new(), None, None);
        egui::ScrollArea::vertical().id_salt(("forum", &f.key.url, &f.key.query, f.key.page)).auto_shrink([false, false]).show(ui, |ui| {
            theme::centered(ui, 1160.0, |ui| {
                if let Some(m) = &net.comm_msg {
                    ui.weak(m);
                }
                topic = f.show(ui, net, &mut cmds, &mut new);
            });
        });
        for c in cmds {
            let _ = self.tx.send(c);
        }
        if let Some(url) = topic {
            let _ = self.tx.send(Cmd::CommTopic { url, page: 0 });
        }
        if let Some((url, name)) = new {
            self.open_topic(url, name);
        }
    }

    pub(crate) fn forums_contents(&mut self, ui: &mut egui::Ui, net: &NetState) {
        if let Some(mut f) = self.forums_ui.open.take() {
            // A topic has its own way back, to the list.
            let back = net.comm_topic.is_none() && theme::page_head(ui, Some(tr!("< Обсуждения", "< Discussions")), if f.key.url.contains("/filedetails/") { tr!("Обсуждения мода", "Item discussions") } else { tr!("Форум Steam", "Steam forum") }, |_| {});
            self.forum_view(ui, net, &mut f);
            if !back && self.forums_ui.open.is_none() {
                self.forums_ui.open = Some(f);
            }
            return;
        }
        if net.forums.is_none() && !net.forums_busy && net.account.is_some() {
            self.net.locked().forums_busy = true;
            let _ = self.tx.send(Cmd::Forums);
        }
        let mut open = None;
        egui::ScrollArea::vertical().id_salt("forums").auto_shrink([false, false]).show(ui, |ui| {
            theme::centered(ui, 1160.0, |ui| {
                theme::page_head(ui, None, tr!("Обсуждения", "Discussions"), |_| {});
                ui.horizontal(|ui| {
                    let e = theme::search_field(ui, &mut self.forums_ui.typed, tr!("Поиск по всем форумам", "Search all discussions"), 320.0);
                    if e.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) && !self.forums_ui.typed.trim().is_empty() {
                        let q = std::mem::take(&mut self.forums_ui.typed).trim().to_string();
                        open = Some(ForumUi { key: Key { url: HOME.into(), query: q.clone(), newest: false, page: 1 }, typed: q, subs: Vec::new() });
                    }
                    if theme::text_link(ui, tr!("Правила", "Rules and guidelines")).clicked() {
                        crate::route::open("https://help.steampowered.com/faqs/view/6862-8119-C23E-EA7B");
                    }
                });
                ui.label(egui::RichText::new(tr!("Прежде чем задать вопрос, поищите: возможно, на него уже ответили.", "Searching is key! Before you post a question, check whether your topic has already been covered.")).size(12.0).color(theme::WEAK));
                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    for (n, name) in [(0, tr!("Форумы Steam", "Steam Forums")), (1, tr!("Форумы игр", "Game Forums")), (2, tr!("Инструменты и серверы", "Tools & Servers"))] {
                        theme::tab_value(ui, &mut self.forums_ui.tab, n, name);
                    }
                });
                ui.add_space(8.0);
                if self.forums_ui.tab == 1 {
                    self.hub_shortcuts(ui, net, 0);
                    return;
                }
                let (forums, groups) = match &net.forums {
                    None => {
                        crate::spin::spinner(ui);
                        return;
                    }
                    Some(Err(e)) => {
                        ui.label(trf!("Не удалось загрузить: {e}", "Could not load: {e}"));
                        if ui.button(tr!("Повторить", "Try again")).clicked() {
                            self.net.locked().forums = None;
                        }
                        return;
                    }
                    Some(Ok(h)) if self.forums_ui.tab == 0 => &h.steam,
                    Some(Ok(h)) => &h.tools,
                };
                let column = |ui: &mut egui::Ui, title: &str, list: &[Sub]| {
                    theme::caps_title(ui, title, None);
                    ui.spacing_mut().item_spacing.y = 2.0;
                    for s in list {
                        if forum_row(ui, s, false).clicked() {
                            crate::route::open(&s.url);
                        }
                    }
                };
                let (a, b) = (tr!("Форумы", "Forums"), tr!("Обсуждения возможностей Steam", "Steam feature discussions"));
                let w = ui.available_width();
                if w > 760.0 {
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = 14.0;
                        ui.vertical(|ui| {
                            ui.set_width(w * 0.62);
                            column(ui, a, forums);
                        });
                        ui.vertical(|ui| {
                            ui.set_width(w * 0.38 - 14.0);
                            column(ui, b, groups);
                        });
                    });
                } else {
                    column(ui, a, forums);
                    ui.add_space(10.0);
                    column(ui, b, groups);
                }
                ui.add_space(16.0);
            });
        });
        if open.is_some() {
            self.forums_ui.open = open;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses() {
        let k = |url: &str, q: &str| address(&Key { url: url.into(), query: q.into(), newest: false, page: 2 });
        assert_eq!(k("https://steamcommunity.com/app/550/discussions/1/", "").unwrap(), "https://steamcommunity.com/app/550/discussions/1/?l=english&fp=2");
        assert_eq!(k("https://steamcommunity.com/app/550/discussions/1/", "a b").unwrap(), "https://steamcommunity.com/app/550/discussions/search/?q=a+b&sort=relevance&l=english&p=2");
        assert!(k(HOME, "x").unwrap().starts_with("https://steamcommunity.com/discussions/forum/search/?q=x"));
        assert!(k("https://steamcommunity.com/discussions/forum/30/", "x").unwrap().starts_with("https://steamcommunity.com/discussions/forum/search/?q=x"));
        assert!(k("https://evil.com/app/1/discussions/", "").is_err());
    }

    #[test]
    fn forum_page() {
        let html = r#"InitializeForum( "General_9", {"owner":"9","type":"General","feature":"2","forum_display_name":"Trading","permissions":{"can_view":1,"can_post":1},"appid":550,"total_count":300,"pagesize":15}, 'https://steamcommunity.com/forum/9/General/' );
<div class="rightbox_list_option selected "><div class="forum_list_postcount">
 104,188 </div><a class="whiteLink" href="https://steamcommunity.com/app/550/discussions/0/"> General &amp; more </a></div>"#;
        let f = parse_forum(html);
        assert_eq!((f.name.as_str(), f.total, f.per_page, f.can_post, f.appid), ("Trading", 300, 15, true, 550));
        assert_eq!(f.post_url, "https://steamcommunity.com/forum/9/General/createtopic/2/");
        assert_eq!(f.subs, [Sub { url: "https://steamcommunity.com/app/550/discussions/0/".into(), name: "General & more".into(), topics: 104188, here: true, ..Default::default() }]);
    }

    #[test]
    #[ignore]
    fn forum_live() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let mut c = SteamClient::new();
            c.restore_session().await.unwrap();
            let h = load_home(&c).await.unwrap();
            println!("home: {} + {} groups; tools {} + {}", h.steam.0.len(), h.steam.1.len(), h.tools.0.len(), h.tools.1.len());
            for (url, query) in [("https://steamcommunity.com/app/550/discussions/", ""), ("https://steamcommunity.com/app/550/discussions/2/", "crash"), (h.steam.0[0].url.as_str(), ""), (HOME, "crash")] {
                let f = load(&c, &Key { url: url.into(), query: query.into(), newest: false, page: 2 }).await.unwrap();
                println!("{url} '{query}': {} | topics {} of {} | subs {} | post {} {} | forum {:?} hint {}", f.name, f.list.len(), f.total, f.subs.len(), f.can_post, f.post_url, f.list.first().map(|t| &t.forum), f.list.iter().filter(|t| !t.hint.is_empty()).count());
                assert!(!f.list.is_empty() && f.total > f.list.len() as u64);
            }
        });
    }

    #[test]
    fn single_posts() {
        let h = r##"<div class="post_searchresult"><a class="searchresult_forum_link" href="https://steamcommunity.com/app/70/discussions/0/">HL General</a>
            <div class="searchresult_timestamp" data-timestamp="17">x</div>In topic <a class="whiteLink forum_topic_link" href="https://steamcommunity.com/app/70/discussions/0/5/" data-tooltip-forum="&lt;div&gt;a&lt;/div&gt;">Half &amp; Life</a>
            <div class="post_searchresult_simplereply" onclick="window.location='x'">
            no <b>work</b></div></div><div class="discussion_search_pagingcontrols">Showing 1-1 of 1 entries</div>"##;
        let f = parse_forum(h);
        assert_eq!((f.total, f.list.len()), (1, 1));
        let t = &f.list[0];
        assert_eq!((t.title.as_str(), t.hint.as_str(), t.last, t.forum.as_str()), ("Half & Life", "no work", 17, "HL General"));
        assert_eq!(t.url, "https://steamcommunity.com/app/70/discussions/0/5/");
        let a = address(&Key { url: "https://steamcommunity.com/profiles/76561198000000001/posthistory/".into(), page: 2, ..Default::default() }).unwrap();
        assert_eq!(a, "https://steamcommunity.com/profiles/76561198000000001/posthistory/?q=&l=english&p=2");
    }
}
