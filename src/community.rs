//! Game "Community": discussions (topic list, topic with replies, own reply) and guides.
//! Discussions - Steam community pages (as a browser sees them), replies - via the same
//! comment mechanism as on the site. Guides are in guides.rs.

use crate::net::{Cmd, NetState};
use crate::comments::{parse_comments, Comment};
use crate::{theme, webapi, LauncherApp};
use steam::steam_client::SteamClient;
use eframe::egui;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Topic {
    pub url: String,
    pub title: String,
    pub author: String,
    pub replies: u32,
    pub last: u64,
    pub sticky: bool,
    pub locked: bool,
    /// The beginning of the first post.
    pub hint: String,
    /// The forum it is in (search results).
    pub forum: String,
}

#[derive(Clone, Debug, Default)]
pub struct TopicView {
    pub url: String,
    pub title: String,
    pub author: String,
    pub time: u64,
    /// First post text with paragraphs and images.
    pub items: Vec<crate::richtext::Item>,
    /// For replies: thread owner, forum, topic, extended_data.
    pub owner: String,
    pub forum: String,
    pub topic: String,
    pub extended: String,
    pub can_reply: bool,
    /// Steam reports new replies of this topic.
    pub subscribed: bool,
    /// SteamID64 of the author (0 - not in the markup).
    pub author_id: u64,
    pub total: u32,
    /// Page of the replies, from 0, and how many are on a page.
    pub page: u32,
    pub replies: Vec<Comment>,
}

use crate::util::between;

fn text(s: &str) -> String {
    crate::store::plain_text(s).split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Topic list from the discussions page (l=english).
pub fn parse_topics(html: &str) -> Vec<Topic> {
    html.split("class=\"forum_topic ")
        .skip(1)
        .filter_map(|t| {
            let classes = t.split('"').next().unwrap_or("");
            let url = between(t, "class=\"forum_topic_overlay\" href=\"", "\"")?.to_string();
            let replies = between(t, "forum_topic_reply_count\">", "</div>")
                .and_then(|r| r.rsplit('>').next())
                .and_then(|n| n.trim().replace(',', "").parse().ok())
                .unwrap_or(0);
            let last = between(t, "forum_topic_lastpost\"", ">").and_then(|a| between(a, "data-timestamp=\"", "\"")).and_then(|n| n.parse().ok()).unwrap_or(0);
            let name_html = between(t, "class=\"forum_topic_name", "</div>").and_then(|n| n.split_once('>').map(|x| x.1)).unwrap_or("");
            // The "PINNED:" label is in its own span, we remove it.
            let name_html = match name_html.find("</span>") {
                Some(i) if name_html.contains("forum_topic_label") => &name_html[i + 7..],
                _ => name_html,
            };
            let author = between(t, "class=\"forum_topic_op\">", "</div>").map(text).unwrap_or_default();
            // The preview is HTML inside an attribute: unescaped twice.
            let hint = between(t, "topic_hover_text&quot;&gt;", "&lt;/div").map(|h| text(&crate::util::html_unescape(h))).unwrap_or_default();
            Some(Topic {
                hint,
                forum: String::new(),
                url,
                title: text(name_html),
                author,
                replies,
                last,
                sticky: classes.contains("sticky"),
                locked: classes.contains("locked"),
            })
        })
        .collect()
}

/// The topic's first post and data for replies.
pub fn parse_topic(html: &str, url: &str) -> TopicView {
    let op = html.split("class=\"forum_op ").nth(1).unwrap_or("");
    let title = between(op, "class=\"topic\"", "</div>").and_then(|t| t.split_once('>').map(|x| x.1)).map(text).unwrap_or_default();
    let author = between(op, "forum_op_author", "<span").and_then(|a| a.split_once('>').map(|x| x.1)).map(text).unwrap_or_default();
    let time = between(op, "commentthread_comment_timestamp\"", ">").and_then(|a| between(a, "data-timestamp=\"", "\"")).and_then(|n| n.parse().ok()).unwrap_or(0);
    let body = between(op, "class=\"content\"", "<div class=\"forum_op_footer\"").or_else(|| between(op, "class=\"content\"", "</div>")).unwrap_or("");
    let body = body.split_once('>').map(|x| x.1).unwrap_or(body);
    let items = crate::richtext::parse(body);
    // InitializeCommentThread( "ForumTopic", "ForumTopic_<owner>_<forum>_<topic>", {...})
    let mut v = TopicView { url: url.to_string(), title, author, time, items, ..Default::default() };
    if let Some(args) = between(html, "InitializeCommentThread( \"ForumTopic\", \"", "\n") {
        if let Some(json) = args.split_once(", {").map(|x| format!("{{{}", x.1)) {
            // The object ends before the second argument: "}, 'https://steamcommunity.com/comment/...', 40 );".
            let json = json.rsplit_once("}, '").map(|x| format!("{}}}", x.0)).unwrap_or(json);
            if let Ok(j) = serde_json::from_str::<serde_json::Value>(&json) {
                let s = |k: &str| j.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string();
                v.owner = s("owner");
                v.forum = s("feature");
                v.topic = s("feature2");
                v.extended = s("extended_data");
                v.subscribed = j["subscribed"] == true;
                v.total = j.get("total_count").and_then(|x| x.as_u64()).unwrap_or(0) as u32;
            }
        }
    }
    v.author_id = between(op, "data-miniprofile=\"", "\"").and_then(|a| a.parse::<u64>().ok()).map_or(0, |a| a + crate::social::STEAMID64_BASE);
    v.can_reply = html.contains("\"can_reply\":1") && !v.owner.is_empty();
    // The first page of replies is already on the topic page.
    if let Some(area) = html.split("commentthread_area").nth(1) {
        v.replies = parse_comments(area);
    }
    v
}

/// Replies on a page of a topic, as on the site.
pub const REPLIES: u32 = 15;

pub async fn load_topic(client: &SteamClient, url: &str, page: u32) -> Result<TopicView, String> {
    let web = webapi::web_session(client).await?;
    let html = web.get_text(&format!("{url}?l=english")).await.map_err(|e| format!("{e:#}"))?;
    let mut v = parse_topic(&html, url);
    v.page = page;
    // Other pages - the way the site loads them (POST render with the thread data).
    if !v.owner.is_empty() && page > 0 {
        let fields = [
            ("start", (page * REPLIES).to_string()),
            ("count", REPLIES.to_string()),
            ("sessionid", web.sessionid().to_string()),
            ("extended_data", v.extended.clone()),
            ("feature2", v.topic.clone()),
            ("oldestfirst", "true".to_string()),
            ("include_raw", "true".to_string()),
        ];
        let r = web
            .post_form_text(&format!("https://steamcommunity.com/comment/ForumTopic/render/{}/{}/", v.owner, v.forum), &fields, url)
            .await;
        if let Ok((200, t)) = r {
            if let Ok(j) = serde_json::from_str::<serde_json::Value>(&t) {
                v.replies = parse_comments(j["comments_html"].as_str().unwrap_or(""));
            }
        }
    }
    Ok(v)
}

/// Delete an own reply.
pub async fn delete_reply(client: &SteamClient, t: &TopicView, gid: &str) -> Result<(), String> {
    write(client, t, "delete", ("gidcomment", gid.to_string())).await.map_err(|why| trf!("Ответ не удален: {why}", "Reply not deleted: {why}"))
}

pub async fn reply(client: &SteamClient, t: &TopicView, msg: &str) -> Result<(), String> {
    write(client, t, "post", ("comment", msg.to_string())).await.map_err(|why| trf!("Ответ не отправлен: {why}", "Reply not sent: {why}"))
}

/// Get Steam notifications about new replies, or stop them.
pub async fn subscribe(client: &SteamClient, t: &TopicView, on: bool) -> Result<(), String> {
    write(client, t, if on { "subscribe" } else { "unsubscribe" }, ("start", "0".into())).await.map_err(|e| trf!("Подписка не изменена: {e}", "The subscription was not changed: {e}"))
}

async fn write(client: &SteamClient, t: &TopicView, action: &str, field: (&'static str, String)) -> Result<(), String> {
    let web = webapi::web_session(client).await?;
    let fields = [
        field,
        ("count", "15".to_string()),
        ("sessionid", web.sessionid().to_string()),
        ("extended_data", t.extended.clone()),
        ("feature2", t.topic.clone()),
        ("oldestfirst", "true".to_string()),
        ("include_raw", "true".to_string()),
    ];
    let (status, body) = web
        .post_form_text(&format!("https://steamcommunity.com/comment/ForumTopic/{action}/{}/{}/", t.owner, t.forum), &fields, &t.url)
        .await
        .map_err(|e| format!("{e:#}"))?;
    let v: serde_json::Value = serde_json::from_str(&body).unwrap_or_default();
    if status == 200 && v.get("success").and_then(|s| s.as_bool()) == Some(true) {
        Ok(())
    } else {
        Err(v.get("error").and_then(|e| e.as_str()).map(text).unwrap_or_else(|| trf!("код {status}", "code {status}")))
    }
}

/// What was done with the replies of a topic.
pub enum TalkAct {
    Page(u32),
    Reply(String),
    Delete(String),
}

/// The replies of a topic (or the comments of a news item): page numbers, the posts with their
/// numbers, "Quote", the field for a reply.
pub fn talk(ui: &mut egui::Ui, t: &TopicView, title: &str, msg: Option<&str>, draft: &mut String) -> Option<TalkAct> {
    let mut act = None;
    let pages = t.total.div_ceil(REPLIES);
    ui.horizontal(|ui| {
        theme::caps_title(ui, title, Some(t.total as usize));
        if t.total > 0 {
            let first = t.page * REPLIES;
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(egui::RichText::new(trf!("Показаны {}-{} из {}", "Showing {}-{} of {}", first + 1, first + t.replies.len() as u32, t.total)).size(11.5).color(theme::DIM));
            });
        }
    });
    let mut page = theme::pager(ui, egui::Align::Max, t.page, pages);
    ui.add_space(4.0);
    let confirm_id = ui.id().with("talk_delete");
    let mut confirm: Option<String> = ui.data(|d| d.get_temp(confirm_id));
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 6.0;
        for (i, c) in t.replies.iter().enumerate() {
            egui::Frame::none().fill(egui::Color32::from_black_alpha(45)).rounding(2.0).inner_margin(egui::Margin::symmetric(10.0, 8.0)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                crate::comments::row_with(ui, c, true, |ui, hovered| {
                    if !t.author.is_empty() && c.author == t.author {
                        theme::plate(ui, tr!("автор", "author"));
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(egui::RichText::new(format!("#{}", t.page * REPLIES + i as u32 + 1)).size(11.5).color(theme::DIM));
                        if confirm.as_deref() == Some(c.id.as_str()) {
                            if ui.small_button(tr!("Нет", "No")).clicked() {
                                confirm = None;
                            }
                            if ui.small_button(egui::RichText::new(tr!("Удалить навсегда", "Delete forever")).color(theme::ERROR)).clicked() {
                                act = Some(TalkAct::Delete(c.id.clone()));
                                confirm = None;
                            }
                        } else if hovered {
                            if t.can_reply && theme::text_link(ui, tr!("Цитировать", "Quote")).clicked() {
                                // Only the comment itself: quotes of quotes grow without end.
                                let own: Vec<&str> = c.text.lines().filter(|l| !l.starts_with('>')).collect();
                                draft.push_str(&format!("[quote={};{}]{}[/quote]\n", c.author, c.id, own.join("\n").trim()));
                            }
                            if c.can_delete && !c.id.is_empty() && crate::exp::on() && theme::text_link(ui, tr!("Удалить", "Delete")).clicked() {
                                confirm = Some(c.id.clone());
                            }
                        }
                    });
                });
            });
        }
    });
    ui.data_mut(|d| match confirm {
        Some(c) => d.insert_temp(confirm_id, c),
        None => d.remove::<String>(confirm_id),
    });
    if t.total == 0 {
        ui.label(egui::RichText::new(tr!("Комментариев пока нет.", "No comments yet.")).size(12.5).color(theme::WEAK));
    }
    page = page.or(theme::pager(ui, egui::Align::Center, t.page, pages));
    if let Some(p) = page {
        act = Some(TalkAct::Page(p));
    }
    if let Some(m) = msg {
        ui.weak(m);
    }
    ui.add_space(6.0);
    if t.can_reply {
        let rows = if draft.is_empty() { 2 } else { 5 };
        ui.add(egui::TextEdit::multiline(draft).hint_text(tr!("Написать комментарий", "Add a comment")).margin(egui::Margin::symmetric(8.0, 8.0)).desired_rows(rows).desired_width(f32::INFINITY));
        ui.horizontal(|ui| {
            if !draft.trim().is_empty() && crate::exp::button(ui, tr!("Отправить", "Post")).clicked() {
                act = Some(TalkAct::Reply(std::mem::take(draft).trim().to_string()));
            }
            // The markup of the site: wraps nothing, puts the tags at the end of the text.
            for (name, tag, tip) in [("B", "b", tr!("Жирный", "Bold")), ("I", "i", tr!("Курсив", "Italic")), ("S", "strike", tr!("Зачеркнутый", "Strikethrough")), ("[ ]", "spoiler", tr!("Спойлер", "Spoiler")), ("\"", "quote", tr!("Цитата", "Quote")), ("<>", "code", tr!("Код", "Code"))] {
                if ui.small_button(name).on_hover_text(tip).clicked() {
                    draft.push_str(&format!("[{tag}][/{tag}]"));
                }
            }
        });
    } else {
        ui.label(egui::RichText::new(tr!("Писать здесь нельзя: тема закрыта или у аккаунта нет прав.", "You cannot write here: the topic is locked or the account lacks permission.")).size(12.0).color(theme::DIM));
    }
    act
}

pub const FEED: u8 = 100;
pub const NEWS: u8 = 2;
/// Not a tab: the Workshop has its own page.
pub const WORKSHOP: u8 = 99;

#[derive(Default)]
pub struct CommunityUi {
    pub appid: Option<(u32, String)>,
    /// 0 - discussions, 1 - guides, 2 - news, from FEED on - the hub feed (FEED + Steam's section number).
    pub tab: u8,
    /// Order of the feed.
    pub order: &'static str,
    /// The forum on the "Discussions" tab and the game it belongs to.
    pub forum: Option<(u32, crate::forum::ForumUi)>,
    pub asked: Option<(u32, u8, u32)>,
    pub draft: String,
    pub guides: crate::guides::GuidesUi,
}

/// Topic rows as on the Steam forum: the title (pinned ones with a mark), the author, the replies and
/// the last post on the right. Returns the clicked topic.
pub fn topics_list(ui: &mut egui::Ui, list: &[Topic]) -> Option<String> {
    let mut open = None;
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        for t in list {
            let (r, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 46.0), egui::Sense::click());
            if !ui.is_rect_visible(r) {
                continue;
            }
            // A single post found by a search or in the history of a person: its text instead of the author.
            let post = t.author.is_empty() && !t.hint.is_empty();
            let fill = if resp.hovered() { theme::BUTTON() } else if t.sticky { egui::Color32::from_rgb(39, 50, 64) } else { theme::CARD() };
            ui.painter().rect_filled(r, 2.0, fill);
            let right = egui::Rect::from_min_max(egui::pos2(r.right() - 130.0, r.top()), r.max - egui::vec2(10.0, 0.0));
            let p = ui.painter();
            let small = egui::FontId::proportional(11.5);
            p.text(egui::pos2(right.right(), r.center().y - 8.0), egui::Align2::RIGHT_CENTER, if post { String::new() } else { trf!("ответов: {}", "{} replies", t.replies) }, small.clone(), theme::TEXT2);
            if t.last > 0 {
                p.text(egui::pos2(right.right(), r.center().y + if post { -8.0 } else { 8.0 }), egui::Align2::RIGHT_CENTER, crate::comments::date(t.last), small.clone(), theme::DIM);
            }
            let left = egui::Rect::from_min_max(r.min + egui::vec2(10.0, 0.0), egui::pos2(right.left() - 8.0, r.bottom()));
            let p = ui.painter_at(left);
            let mut x = left.left();
            for (on, name, c) in [(t.sticky, tr!("Закреплено", "Pinned"), theme::WARN), (t.locked, tr!("Закрыта", "Locked"), theme::DIM)] {
                if on {
                    x = p.text(egui::pos2(x, r.center().y - 8.0), egui::Align2::LEFT_CENTER, name, small.clone(), c).right() + 7.0;
                }
            }
            let mut job = egui::text::LayoutJob::simple_singleline(crate::richtext::fix(ui, &t.title), egui::FontId::proportional(13.5), theme::LIGHT_BLUE);
            job.wrap = egui::text::TextWrapping::truncate_at_width((left.right() - x).max(20.0));
            let g = p.layout_job(job);
            p.galley(egui::pos2(x, r.center().y - 8.0 - g.size().y / 2.0), g, theme::LIGHT_BLUE);
            p.text(egui::pos2(left.left(), r.center().y + 8.0), egui::Align2::LEFT_CENTER, crate::richtext::fix(ui, &if post { crate::util::excerpt(&t.hint, 200) } else if t.forum.is_empty() { t.author.clone() } else { format!("{} · {}", t.author, t.forum) }), small, theme::DIM);
            let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
            let resp = if t.hint.is_empty() { resp } else { resp.on_hover_text(crate::util::excerpt(&t.hint, 300)) };
            if resp.clicked() {
                open = Some(t.url.clone());
            }
        }
    });
    open
}

impl LauncherApp {
    pub(crate) fn open_community(&mut self, appid: u32, name: String) {
        self.close_extras(crate::View::Community);
        self.community_ui = CommunityUi { appid: Some((appid, name)), tab: FEED + 1, order: "trend", ..Default::default() };
        let mut s = self.net.lock().unwrap();
        s.comm_topic = None;
        s.comm_guide = None;
        s.comm_msg = None;
        drop(s);
        self.view = crate::View::Community;
    }

    pub(crate) fn community_contents(&mut self, ui: &mut egui::Ui, net: &NetState) {
        let Some((appid, name)) = self.community_ui.appid.clone() else { return };
        let st = &mut self.community_ui;
        let mut back = false;
        // The head as on a Steam hub: the picture, the name, links to the other pages of the game.
        let (mut to_store, mut to_workshop, mut follow) = (false, false, None);
        let (players, following) = {
            let s = net.store.lock().unwrap();
            if net.account.is_some() {
                if s.first_ask(format!("online {appid}")) {
                    let _ = self.tx.send(Cmd::Store(crate::store::StoreCmd::Online(appid)));
                }
                if s.followed_apps.is_none() && s.first_ask("userdata") {
                    let _ = self.tx.send(Cmd::Store(crate::store::StoreCmd::IgnoredList));
                }
            }
            (s.extras.get(&appid).and_then(|e| e.players), s.followed_apps.as_ref().map(|l| l.contains(&appid)))
        };
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(egui::vec2(112.0, 42.0), egui::Sense::hover());
            theme::game_pic(ui, r, &format!("https://cdn.akamai.steamstatic.com/steam/apps/{appid}/capsule_184x69.jpg"), &name);
            ui.add_space(4.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                to_store = ui.button(tr!("Страница в магазине", "Store page")).clicked();
                if let Some(on) = following {
                    let label = if on { tr!("В подписках", "Following") } else { tr!("Подписаться", "Follow") };
                    if ui.selectable_label(on, label).on_hover_text(tr!("Новости игры будут в вашей ленте", "The news of the game will be in your activity feed")).clicked() {
                        follow = Some(!on);
                    }
                }
                ui.add_space(8.0);
                ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                    ui.spacing_mut().item_spacing.y = 1.0;
                    ui.add(egui::Label::new(egui::RichText::new(crate::richtext::fix(ui, &name)).size(20.0).color(egui::Color32::WHITE)).truncate());
                    if let Some(n) = players.filter(|n| *n > 0) {
                        ui.label(egui::RichText::new(trf!("Сейчас играют: {}", "{} in game", crate::store::group_digits(n as u64))).size(12.0).color(theme::WEAK));
                    }
                });
            });
        });
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            let feed = crate::hub::game_sections();
            theme::tab_value(ui, &mut st.tab, FEED + feed[0].0, feed[0].1);
            if theme::tab(ui, st.tab == 0, tr!("Обсуждения", "Discussions")).clicked() {
                st.tab = 0;
                back = true;
            }
            for (n, label) in &feed[1..] {
                theme::tab_value(ui, &mut st.tab, FEED + n, *label);
            }
            to_workshop = theme::tab(ui, false, tr!("Мастерская", "Workshop")).clicked();
            theme::tab_value(ui, &mut st.tab, NEWS, tr!("Новости", "News"));
            theme::tab_value(ui, &mut st.tab, 1, tr!("Руководства", "Guides"));
            if st.tab >= FEED {
                ui.add_space(8.0);
                crate::hub::order_box(ui, &mut st.order);
            }
        });
        ui.add_space(6.0);
        if let Some(on) = follow {
            let _ = self.tx.send(Cmd::Store(crate::store::StoreCmd::Follow(appid, on)));
        }
        if to_store {
            self.open_store(Some(appid), false);
            return;
        }
        if to_workshop {
            self.open_workshop(appid, name, false);
            return;
        }
        if st.tab >= FEED {
            let key = crate::hub::Key { app: appid, sub: st.tab - FEED, order: st.order };
            egui::ScrollArea::vertical().id_salt(("hub", appid, st.tab)).auto_shrink([false, false]).show(ui, |ui| self.hub_feed(ui, net, key));
            return;
        }
        if st.tab == NEWS {
            let Some(list) = net.news_of.get(&appid) else {
                if st.asked != Some((appid, NEWS, 0)) {
                    st.asked = Some((appid, NEWS, 0));
                    let _ = self.tx.send(Cmd::NewsOf { appid, name });
                }
                crate::spin::spinner(ui);
                return;
            };
            let mut open = None;
            egui::ScrollArea::vertical().id_salt(("hub_news", appid)).auto_shrink([false, false]).show(ui, |ui| {
                theme::centered(ui, 1000.0, |ui| {
                    ui.spacing_mut().item_spacing.y = 10.0;
                    if list.is_empty() {
                        theme::empty(ui, theme::icon_news, tr!("Новостей нет", "No news"), tr!("Разработчик ничего не публиковал.", "The developer has posted nothing."));
                    }
                    for n in list.iter() {
                        if crate::newsfeed::news_card(ui, n, false, true) == crate::newsfeed::CardClick::Read {
                            open = Some(n.clone());
                        }
                    }
                    ui.add_space(12.0);
                });
            });
            if let Some(n) = open {
                self.open_news_item(n);
            }
            return;
        }
        if st.tab == 1 {
            let mut cmds = Vec::new();
            st.guides.show(ui, appid, net, &mut cmds);
            for c in cmds {
                if matches!(c, Cmd::CommGuideClose) {
                    self.net.lock().unwrap().comm_guide = None;
                } else {
                    let _ = self.tx.send(c);
                }
            }
            return;
        }
        if back && net.comm_topic.is_some() {
            self.net.lock().unwrap().comm_topic = None;
        }
        let mut f = match self.community_ui.forum.take() {
            Some((a, f)) if a == appid => f,
            _ => crate::forum::ForumUi::open(format!("https://steamcommunity.com/app/{appid}/discussions/")),
        };
        self.forum_view(ui, net, &mut f);
        if self.community_ui.forum.is_none() {
            self.community_ui.forum = Some((appid, f));
        }
    }

    /// The open topic: the first post, a page of the replies, the field for a reply.
    pub(crate) fn topic_page(&mut self, ui: &mut egui::Ui, net: &NetState, draft: &mut String) {
        let Some(t) = &net.comm_topic else { return };
        ui.horizontal(|ui| {
            if theme::text_link(ui, tr!("< К списку тем", "< Back to topics")).clicked() {
                self.net.lock().unwrap().comm_topic = None;
            }
            if let Ok(t) = t {
                ui.add_space(10.0);
                if theme::text_link(ui, tr!("На сайте", "On the website")).clicked() {
                    crate::util::open_url(ui.ctx(), &t.url);
                }
                if !t.owner.is_empty() && net.account.is_some() && crate::exp::on() {
                    ui.add_space(10.0);
                    let name = if t.subscribed { tr!("Не следить за темой", "Unsubscribe from the topic") } else { tr!("Следить за темой", "Subscribe to the topic") };
                    if theme::text_link(ui, name).on_hover_text(tr!("Steam сообщит о новых ответах", "Steam reports new replies")).clicked() {
                        let _ = self.tx.send(Cmd::CommSubscribe(Box::new(t.clone()), !t.subscribed));
                    }
                }
            }
        });
        let t = match t {
            Err(e) => {
                ui.label(trf!("Тема не загрузилась: {e}", "The topic did not load: {e}"));
                return;
            }
            Ok(t) => t,
        };
        ui.add_space(6.0);
        // The first post in a card, the replies under it, as on the Steam forum.
        theme::block(ui, |ui| {
            ui.set_width(ui.available_width());
            crate::comments::author_name(ui, &t.author, t.author_id, "", true);
            if t.time > 0 {
                ui.label(egui::RichText::new(crate::comments::date(t.time)).size(11.0).color(theme::WEAK));
            }
            ui.add_space(4.0);
            ui.add(egui::Label::new(egui::RichText::new(crate::richtext::fix(ui, &t.title)).font(theme::semibold(18.0)).color(egui::Color32::WHITE)).wrap());
            ui.add_space(4.0);
            crate::richtext::show(ui, &t.items);
        });
        ui.add_space(12.0);
        match talk(ui, t, tr!("Ответы", "Replies"), net.comm_msg.as_deref(), draft) {
            Some(TalkAct::Page(page)) => drop(self.tx.send(Cmd::CommTopic { url: t.url.clone(), page })),
            Some(TalkAct::Reply(text)) => drop(self.tx.send(Cmd::CommReply { topic: Box::new(t.clone()), text, delete: false, news: false })),
            Some(TalkAct::Delete(gid)) => drop(self.tx.send(Cmd::CommReply { topic: Box::new(t.clone()), text: gid, delete: true, news: false })),
            None => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore]
    fn community_live() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let mut c = SteamClient::new();
            c.restore_session().await.unwrap();
            let topics = crate::forum::load(&c, &crate::forum::Key { url: "https://steamcommunity.com/app/550/discussions/".into(), page: 1, ..Default::default() }).await.unwrap().list;
            println!("topics: {}, pinned {}, with replies {}", topics.len(), topics.iter().filter(|t| t.sticky).count(), topics.iter().filter(|t| t.replies > 0).count());
            assert!(topics.iter().all(|t| !t.title.is_empty() && t.url.starts_with("https://")));
            let t = topics.iter().filter(|t| !t.sticky).max_by_key(|t| t.replies).unwrap();
            let v = load_topic(&c, &t.url, 0).await.unwrap();
            println!(
                "topic: title {}, author {}, text {} chars, replies {} (loaded {}), can reply {}, thread {}",
                !v.title.is_empty(),
                !v.author.is_empty(),
                v.items.len(),
                v.total,
                v.replies.len(),
                v.can_reply,
                !v.owner.is_empty() && !v.extended.is_empty()
            );
        });
    }
}
