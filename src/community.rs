//! Game "Community": discussions (topic list, topic with replies, own reply) and guides.
//! Discussions - Steam community pages (as a browser sees them), replies - via the same
//! comment mechanism as on the site. Guides are in guides.rs.

use crate::net::{Cmd, NetState};
use crate::comments::{parse_comments, Comment};
use crate::{theme, webapi, LauncherApp};
use aurelia::steam_client::SteamClient;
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
            Some(Topic {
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
                v.total = j.get("total_count").and_then(|x| x.as_u64()).unwrap_or(0) as u32;
            }
        }
    }
    v.can_reply = html.contains("\"can_reply\":1") && !v.owner.is_empty();
    // The first page of replies is already on the topic page.
    if let Some(area) = html.split("commentthread_area").nth(1) {
        v.replies = parse_comments(area);
    }
    v
}

pub async fn load_topics(client: &SteamClient, appid: u32, page: u32) -> Result<Vec<Topic>, String> {
    let web = webapi::web_session(client).await?;
    let html = web
        .get_text(&format!("https://steamcommunity.com/app/{appid}/discussions/?l=english&fp={page}"))
        .await
        .map_err(|e| format!("{e:#}"))?;
    Ok(parse_topics(&html))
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

pub async fn reply(client: &SteamClient, t: &TopicView, msg: &str) -> Result<(), String> {
    let web = webapi::web_session(client).await?;
    let fields = [
        ("comment", msg.to_string()),
        ("count", "15".to_string()),
        ("sessionid", web.sessionid().to_string()),
        ("extended_data", t.extended.clone()),
        ("feature2", t.topic.clone()),
        ("oldestfirst", "true".to_string()),
        ("include_raw", "true".to_string()),
    ];
    let (status, body) = web
        .post_form_text(&format!("https://steamcommunity.com/comment/ForumTopic/post/{}/{}/", t.owner, t.forum), &fields, &t.url)
        .await
        .map_err(|e| format!("{e:#}"))?;
    let v: serde_json::Value = serde_json::from_str(&body).unwrap_or_default();
    if status == 200 && v.get("success").and_then(|s| s.as_bool()) == Some(true) {
        Ok(())
    } else {
        let why = v.get("error").and_then(|e| e.as_str()).map(text).unwrap_or_else(|| trf!("код {status}", "code {status}"));
        Err(trf!("Ответ не отправлен: {why}", "Reply not sent: {why}"))
    }
}

pub const FEED: u8 = 100;

#[derive(Default)]
pub struct CommunityUi {
    pub appid: Option<(u32, String)>,
    /// 0 - discussions, 1 - guides, from FEED on - the hub feed (FEED + Steam's section number).
    pub tab: u8,
    /// Order of the feed.
    pub order: &'static str,
    pub page: u32,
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
            let fill = if resp.hovered() { theme::BUTTON() } else if t.sticky { egui::Color32::from_rgb(39, 50, 64) } else { theme::CARD() };
            ui.painter().rect_filled(r, 2.0, fill);
            let right = egui::Rect::from_min_max(egui::pos2(r.right() - 130.0, r.top()), r.max - egui::vec2(10.0, 0.0));
            let p = ui.painter();
            let small = egui::FontId::proportional(11.5);
            p.text(egui::pos2(right.right(), r.center().y - 8.0), egui::Align2::RIGHT_CENTER, trf!("ответов: {}", "{} replies", t.replies), small.clone(), theme::TEXT2);
            if t.last > 0 {
                p.text(egui::pos2(right.right(), r.center().y + 8.0), egui::Align2::RIGHT_CENTER, crate::comments::date(t.last), small.clone(), theme::DIM);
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
            p.text(egui::pos2(left.left(), r.center().y + 8.0), egui::Align2::LEFT_CENTER, crate::richtext::fix(ui, &t.author), small, theme::DIM);
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                open = Some(t.url.clone());
            }
        }
    });
    open
}

impl LauncherApp {
    pub(crate) fn open_community(&mut self, appid: u32, name: String) {
        self.close_extras(crate::View::Community);
        self.community_ui = CommunityUi { appid: Some((appid, name)), page: 1, tab: FEED + 1, order: "trend", ..Default::default() };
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
        let want = (appid, st.tab, st.page);
        if st.tab == 0 && st.asked != Some(want) && net.account.is_some() {
            st.asked = Some(want);
            let _ = self.tx.send(Cmd::CommTopics { appid, page: st.page });
        }
        let mut open_topic: Option<String> = None;
        let mut new_topic = false;
        let mut back = false;
        // The head as on a Steam hub: the picture, the name, links to the other pages of the game.
        let (mut to_store, mut to_workshop) = (false, false);
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(egui::vec2(112.0, 42.0), egui::Sense::hover());
            theme::game_pic(ui, r, &format!("https://cdn.akamai.steamstatic.com/steam/apps/{appid}/capsule_184x69.jpg"), &name);
            ui.add_space(4.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                to_store = theme::text_link(ui, tr!("Страница в магазине", "Store page")).clicked();
                ui.add_space(8.0);
                if st.tab == 0 && net.comm_topic.is_none() && crate::exp::button(ui, tr!("Новая тема...", "New topic...")).on_hover_text(tr!("Создать тему в «Общем обсуждении» игры", "Create a topic in the game's \"General Discussions\"")).clicked() {
                    new_topic = true;
                }
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    ui.add(egui::Label::new(egui::RichText::new(crate::richtext::fix(ui, &name)).size(20.0).color(egui::Color32::WHITE)).truncate());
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
            theme::tab_value(ui, &mut st.tab, 1, tr!("Руководства", "Guides"));
            if st.tab >= FEED {
                ui.add_space(8.0);
                crate::hub::order_box(ui, &mut st.order);
            }
        });
        ui.add_space(6.0);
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
        // Open topic.
        if net.comm_topic.is_some() && !back {
            let mut draft = std::mem::take(&mut st.draft);
            egui::ScrollArea::vertical().id_salt("topic").auto_shrink([false, false]).show(ui, |ui| theme::centered(ui, 1000.0, |ui| self.topic_page(ui, net, &mut draft)));
            self.community_ui.draft = draft;
            return;
        }
        if back && net.comm_topic.is_some() {
            self.net.lock().unwrap().comm_topic = None;
        }
        if let Some(m) = &net.comm_msg {
            ui.weak(m);
        }
        match &net.comm_topics {
            Some(Ok((a, p, list))) if *a == appid && *p == st.page => {
                egui::ScrollArea::vertical().id_salt(("topics", appid, st.page)).auto_shrink([false, false]).show(ui, |ui| {
                    if list.is_empty() {
                        theme::empty(ui, theme::icon_chat, tr!("Тем нет", "No topics"), tr!("В этом разделе пока ничего не обсуждали.", "Nothing has been discussed here yet."));
                    }
                    open_topic = topics_list(ui, list);
                    ui.add_space(6.0);
                    // Steam does not say how many topics there are: one more page while this one is full.
                    if let Some(n) = theme::pager(ui, egui::Align::Center, st.page - 1, st.page + (list.len() >= 15) as u32) {
                        st.page = n + 1;
                    }
                    ui.add_space(12.0);
                });
            }
            Some(Err(e)) => {
                ui.label(trf!("Не удалось загрузить: {e}", "Could not load: {e}"));
            }
            _ => {
                crate::spin::spinner(ui);
            }
        }
        if let Some(url) = open_topic {
            let _ = self.tx.send(Cmd::CommTopic { url, page: 0 });
        }
        if new_topic {
            self.open_topic(appid, name);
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
            ui.label(egui::RichText::new(crate::richtext::fix(ui, &t.author)).font(theme::semibold(13.0)).color(theme::LINK));
            if t.time > 0 {
                ui.label(egui::RichText::new(crate::comments::date(t.time)).size(11.0).color(theme::WEAK));
            }
            ui.add_space(4.0);
            ui.add(egui::Label::new(egui::RichText::new(crate::richtext::fix(ui, &t.title)).font(theme::semibold(18.0)).color(egui::Color32::WHITE)).wrap());
            ui.add_space(4.0);
            crate::richtext::show(ui, &t.items);
        });
        ui.add_space(12.0);
        theme::caps_title(ui, tr!("Ответы", "Replies"), Some(t.total as usize));
        let mut page = theme::pager(ui, egui::Align::Max, t.page, t.total.div_ceil(REPLIES));
        ui.add_space(4.0);
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 12.0;
            for c in &t.replies {
                crate::comments::row(ui, c, |_, _| {});
            }
        });
        page = page.or(theme::pager(ui, egui::Align::Center, t.page, t.total.div_ceil(REPLIES)));
        if let Some(page) = page {
            let _ = self.tx.send(Cmd::CommTopic { url: t.url.clone(), page });
        }
        if let Some(m) = &net.comm_msg {
            ui.weak(m);
        }
        ui.add_space(6.0);
        if t.can_reply {
            ui.add(egui::TextEdit::multiline(draft).hint_text(tr!("Ваш ответ", "Your reply")).margin(egui::Margin::symmetric(8.0, 8.0)).desired_rows(3).desired_width(f32::INFINITY));
            if !draft.trim().is_empty() && crate::exp::button(ui, tr!("Ответить", "Reply")).clicked() {
                let _ = self.tx.send(Cmd::CommReply { topic: Box::new(t.clone()), text: draft.trim().to_string() });
                draft.clear();
            }
        } else {
            ui.weak(tr!("Отвечать в этой теме нельзя (закрыта или нет прав).", "You cannot reply in this topic (it is locked or you lack permission)."));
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
            let mut c = SteamClient::new().unwrap();
            c.restore_session().await.unwrap();
            let topics = load_topics(&c, 550, 1).await.unwrap();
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
