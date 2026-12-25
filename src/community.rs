//! Game "Community": discussions (topic list, topic with replies, own reply) and guides.
//! Discussions - Steam community pages (as a browser sees them), replies - via the same
//! comment mechanism as on the site. Guides are in guides.rs.

use crate::store::one_line as text;
use crate::util::{Locked as _, Shared as _};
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
    pub avatar: String,
    /// SteamID64 of the author (0 - not in the markup).
    pub author_id: u64,
    /// The text of the first post with the codes of Steam, if this account may change or delete the topic.
    pub raw: String,
    pub can_edit: bool,
    pub can_delete: bool,
    /// Where the topic is changed: "https://steamcommunity.com/forum/<owner>/General/", the number of the forum.
    pub forum_at: (String, String),
    pub total: u32,
    /// Page of the replies, from 0, and how many are on a page.
    pub page: u32,
    pub replies: Vec<Comment>,
}

use crate::util::between;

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
    let mut raws = serde_json::Value::Null;
    parse_rights(html, &mut v);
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
                raws = j["comments_raw"].clone();
                v.total = j.get("total_count").and_then(|x| x.as_u64()).unwrap_or(0) as u32;
            }
        }
    }
    v.author_id = between(op, "data-miniprofile=\"", "\"").and_then(|a| a.parse::<u64>().ok()).map_or(0, |a| a + crate::social::STEAMID64_BASE);
    v.avatar = op.split_once("forum_op_avatar").and_then(|x| between(x.1, "<img src=\"", "\"")).unwrap_or("").to_string();
    v.can_reply = html.contains("\"can_reply\":1") && !v.owner.is_empty();
    // The first page of replies is already on the topic page.
    if let Some(area) = html.split("commentthread_area").nth(1) {
        v.replies = parse_comments(area);
        put_raw(&mut v.replies, &raws);
    }
    v
}

/// The texts with the codes of Steam, for editing: `{"<number>": {"text": ..}}`.
fn put_raw(l: &mut [Comment], raws: &serde_json::Value) {
    for c in l {
        c.raw = raws[c.id.as_str()]["text"].as_str().unwrap_or("").to_string();
    }
}

/// `InitializeForumTopic( {forum}, "<address>", "<topic>", {text of the topic} )`.
fn parse_rights(html: &str, v: &mut TopicView) {
    let Some(args) = html.split_once("InitializeForumTopic(").map(|x| x.1.trim_start()) else { return };
    let mut parts = Vec::new();
    let mut rest = args;
    while parts.len() < 4 {
        let mut one = serde_json::Deserializer::from_str(rest).into_iter::<serde_json::Value>();
        let Some(Ok(x)) = one.next() else { break };
        parts.push(x);
        rest = rest[one.byte_offset()..].trim_start_matches(|c: char| c == ',' || c.is_whitespace());
    }
    let Some(forum) = parts.first() else { return };
    let may = |k: &str| crate::util::num(&forum["permissions"][k]) == 1 || forum["permissions"][k] == true;
    v.can_edit = may("can_edit");
    v.can_delete = may("can_delete");
    let at = parts.get(1).and_then(|x| x.as_str()).filter(|u| u.starts_with("https://steamcommunity.com/forum/")).unwrap_or("");
    v.forum_at = (at.to_string(), forum["feature"].as_str().unwrap_or("").to_string());
    v.raw = parts.get(3).and_then(|x| x["text"].as_str()).unwrap_or("").to_string();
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
                put_raw(&mut v.replies, &j["comments_raw"]);
            }
        }
    }
    Ok(v)
}

/// What is done with a post of a topic.
#[derive(Clone, Debug)]
pub enum Post {
    New(String),
    /// The number of an own reply, its new text.
    Edit(String, String),
    Delete(String),
    /// The first post: the title, the text.
    Topic(String, String),
    /// The whole topic with its replies.
    DropTopic,
}

pub async fn change(client: &SteamClient, t: &TopicView, p: &Post) -> Result<(), String> {
    match p {
        Post::New(text) => reply(client, t, text).await,
        Post::Delete(gid) => delete_reply(client, t, gid).await,
        Post::Edit(gid, text) => {
            let f = [("gidcomment", gid.clone()), ("comment", text.clone()), ("start", (t.page * REPLIES).to_string())];
            write(client, t, "edit", &f).await.map_err(|why| trf!("Ответ не изменен: {why}", "Reply not changed: {why}"))
        }
        Post::Topic(title, text) => topic_do(client, t, "edittopic", &[("title", title.clone()), ("text", text.clone())]).await.map_err(|why| trf!("Тема не изменена: {why}", "Topic not changed: {why}")),
        Post::DropTopic => topic_do(client, t, "deletetopic", &[]).await.map_err(|why| trf!("Тема не удалена: {why}", "Topic not deleted: {why}")),
    }
}

async fn topic_do(client: &SteamClient, t: &TopicView, action: &str, more: &[(&'static str, String)]) -> Result<(), String> {
    if t.forum_at.0.is_empty() {
        return Err(tr!("страница темы изменилась", "the topic page has changed").into());
    }
    let web = webapi::web_session(client).await?;
    let mut fields = more.to_vec();
    fields.push(("gidforumtopic", t.topic.clone()));
    fields.push(("sessionid", web.sessionid().to_string()));
    let mut to = format!("{}{action}/", t.forum_at.0);
    if !t.forum_at.1.is_empty() {
        to.push_str(&format!("{}/", t.forum_at.1));
    }
    let (status, body) = web.post_form_text(&to, &fields, &t.url).await.map_err(|e| format!("{e:#}"))?;
    let v: serde_json::Value = serde_json::from_str(&body).unwrap_or_default();
    // Eresult 1 or a plain "success": true, by the page.
    if status == 200 && (v["success"] == true || crate::util::num(&v["success"]) == 1) {
        return Ok(());
    }
    Err(v["error"].as_str().or(v["errmsg"].as_str()).map(text).filter(|e| !e.is_empty()).unwrap_or_else(|| trf!("код {status}", "code {status}")))
}

async fn delete_reply(client: &SteamClient, t: &TopicView, gid: &str) -> Result<(), String> {
    write(client, t, "delete", &[("gidcomment", gid.to_string())]).await.map_err(|why| trf!("Ответ не удален: {why}", "Reply not deleted: {why}"))
}

async fn reply(client: &SteamClient, t: &TopicView, msg: &str) -> Result<(), String> {
    write(client, t, "post", &[("comment", msg.to_string())]).await.map_err(|why| trf!("Ответ не отправлен: {why}", "Reply not sent: {why}"))
}

/// Get Steam notifications about new replies, or stop them.
pub async fn subscribe(client: &SteamClient, t: &TopicView, on: bool) -> Result<(), String> {
    write(client, t, if on { "subscribe" } else { "unsubscribe" }, &[("start", "0".into())]).await.map_err(|e| trf!("Подписка не изменена: {e}", "The subscription was not changed: {e}"))
}

async fn write(client: &SteamClient, t: &TopicView, action: &str, own: &[(&'static str, String)]) -> Result<(), String> {
    let web = webapi::web_session(client).await?;
    let mut fields = vec![
        ("count", "15".to_string()),
        ("sessionid", web.sessionid().to_string()),
        ("extended_data", t.extended.clone()),
        ("feature2", t.topic.clone()),
        ("oldestfirst", "true".to_string()),
        ("include_raw", "true".to_string()),
    ];
    fields.extend(own.iter().cloned());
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
    Do(Post),
}

/// The markup of the site: puts the tags at the end of the text.
fn markup(ui: &mut egui::Ui, text: &mut String) {
    for (name, tag, tip) in [("B", "b", tr!("Жирный", "Bold")), ("I", "i", tr!("Курсив", "Italic")), ("S", "strike", tr!("Зачеркнутый", "Strikethrough")), ("[ ]", "spoiler", tr!("Спойлер", "Spoiler")), ("\"", "quote", tr!("Цитата", "Quote")), ("<>", "code", tr!("Код", "Code"))] {
        if ui.small_button(name).on_hover_text(tip).clicked() {
            text.push_str(&format!("[{tag}][/{tag}]"));
        }
    }
}

/// The field with the text being changed, "Save" and "Cancel": Some(true) - save it.
fn editor(ui: &mut egui::Ui, text: &mut String, rows: usize) -> Option<bool> {
    let mut out = None;
    ui.add_space(6.0);
    ui.add(egui::TextEdit::multiline(text).margin(egui::Margin::symmetric(8.0, 8.0)).desired_rows(rows).desired_width(f32::INFINITY));
    ui.horizontal(|ui| {
        ui.add_enabled_ui(!text.trim().is_empty(), |ui| {
            if crate::exp::button(ui, tr!("Сохранить", "Save")).clicked() {
                out = Some(true);
            }
        });
        if ui.button(tr!("Отмена", "Cancel")).clicked() {
            out = Some(false);
        }
        markup(ui, text);
    });
    out
}

/// Where the post being changed is kept: "" - the first one, "reply" - one of the replies.
pub(crate) fn edit_key(topic: &str, what: &str) -> egui::Id {
    egui::Id::new(("topic_edit", topic, what))
}

/// The text Steam did not take comes back to where it was written.
pub fn give_back(shared: &crate::net::SharedNet, net: &NetState, ctx: &egui::Context, topic: &str, draft: &mut String) {
    if net.comm_unsent.as_ref().is_none_or(|u| u.0 != topic) {
        return;
    }
    let Some((_, post)) = shared.locked().comm_unsent.take() else { return };
    match post {
        Post::New(text) if draft.is_empty() => *draft = text,
        Post::Edit(id, text) => ctx.data_mut(|d| d.insert_temp(edit_key(topic, "reply"), (id, text))),
        Post::Topic(title, text) => ctx.data_mut(|d| d.insert_temp(edit_key(topic, ""), (title, text))),
        _ => {}
    }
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
    // The reply being changed: its number, the text.
    let edit_id = edit_key(&t.topic, "reply");
    let mut edit: Option<(String, String)> = ui.data(|d| d.get_temp(edit_id));
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 6.0;
        for (i, c) in t.replies.iter().enumerate() {
            crate::pagekit::slate(ui, |ui| {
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
                                act = Some(TalkAct::Do(Post::Delete(c.id.clone())));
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
                            if c.can_edit && !c.raw.is_empty() && crate::exp::on() && theme::text_link(ui, tr!("Изменить", "Edit")).clicked() {
                                edit = Some((c.id.clone(), c.raw.clone()));
                            }
                        }
                    });
                });
                if let Some((_, text)) = edit.as_mut().filter(|e| e.0 == c.id) {
                    if let Some(save) = editor(ui, text, 5) {
                        if let Some((id, text)) = edit.take().filter(|_| save) {
                            act = Some(TalkAct::Do(Post::Edit(id, text.trim().to_string())));
                        }
                    }
                }
            });
        }
    });
    ui.data_mut(|d| match confirm {
        Some(c) => d.insert_temp(confirm_id, c),
        None => d.remove::<String>(confirm_id),
    });
    ui.data_mut(|d| match edit {
        Some(e) => d.insert_temp(edit_id, e),
        None => d.remove::<(String, String)>(edit_id),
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
                act = Some(TalkAct::Do(Post::New(std::mem::take(draft).trim().to_string())));
            }
            markup(ui, draft);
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
    /// Language of the reviews in the hub.
    pub lang: &'static str,
    /// The forum on the "Discussions" tab and the game it belongs to.
    pub forum: Option<(u32, crate::forum::ForumUi)>,
    pub asked: Option<(u32, u8, u32)>,
    pub draft: String,
    pub guides: crate::guides::GuidesUi,
}

/// Topic rows as on the Steam forum: the title (pinned ones with a green mark), the author under it, the
/// last post and the number of replies on the right. Returns the clicked topic.
pub fn topics_list(ui: &mut egui::Ui, list: &[Topic]) -> Option<String> {
    let mut open = None;
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        for t in list {
            let (r, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 42.0), egui::Sense::click());
            if !ui.is_rect_visible(r) {
                continue;
            }
            // A single post found by a search or in the history of a person: its text instead of the author.
            let post = t.author.is_empty() && !t.hint.is_empty();
            let k = if resp.hovered() { -0.6 } else { 0.0 };
            theme::vgradient_rect(ui.painter(), r, crate::pagekit::slate_color(k), crate::pagekit::slate_color(1.0 + k));
            let p = ui.painter();
            let small = egui::FontId::proportional(11.5);
            theme::icon_chat(p, egui::Rect::from_center_size(egui::pos2(r.left() + 17.0, r.center().y), egui::vec2(14.0, 14.0)), if t.sticky { theme::PLAY_TEXT } else { theme::LINK });
            let mut right = r.right() - 12.0;
            if !post {
                let n = p.text(egui::pos2(right, r.center().y), egui::Align2::RIGHT_CENTER, crate::store::group_digits(t.replies as u64), egui::FontId::proportional(12.5), egui::Color32::WHITE);
                theme::icon_chat(p, egui::Rect::from_center_size(egui::pos2(r.right() - 56.0, r.center().y), egui::vec2(12.0, 12.0)), theme::TEXT2);
                right = n.left().min(r.right() - 66.0) - 8.0;
            }
            if t.last > 0 {
                right = p.text(egui::pos2(right, r.center().y), egui::Align2::RIGHT_CENTER, crate::comments::date(t.last), small.clone(), theme::TEXT2).left();
            }
            let mut x = r.left() + 34.0;
            let end = right - 10.0;
            for (on, name, c) in [(t.sticky, tr!("ЗАКРЕПЛЕНО:", "PINNED:"), theme::PLAY_TEXT), (t.locked, tr!("ЗАКРЫТА:", "LOCKED:"), theme::WEAK)] {
                if on {
                    x = p.text(egui::pos2(x, r.top() + 13.0), egui::Align2::LEFT_CENTER, name, theme::semibold(11.5), c).right() + 6.0;
                }
            }
            let g = theme::fit_line(ui, &t.title, theme::semibold(13.5), egui::Color32::WHITE, (end - x).max(20.0));
            ui.painter().galley(egui::pos2(x, r.top() + 13.0 - g.size().y / 2.0), g, egui::Color32::WHITE);
            let sub = if post { crate::util::excerpt(&t.hint, 200) } else if t.forum.is_empty() { t.author.clone() } else { format!("{} · {}", t.author, t.forum) };
            let g = theme::fit_line(ui, &sub, small, theme::TEXT2, end - r.left() - 34.0);
            ui.painter().galley(egui::pos2(r.left() + 34.0, r.top() + 30.0 - g.size().y / 2.0), g, theme::TEXT2);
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
        let mut s = self.net.locked();
        s.comm_topic = None;
        s.comm_guide = None;
        s.comm_msg = None;
        drop(s);
        self.view = crate::View::Community;
    }

    /// Pages opened by a link know only the number of their game: its name is asked for once and
    /// remembered by the page (and by the history, or the page would count as another one).
    pub(crate) fn name_when_known(&mut self, appid: u32, name: String, net: &NetState) -> String {
        if !name.is_empty() {
            return name;
        }
        let local = self.games.iter().find(|g| g.appid == appid).map(|g| g.name.clone());
        let Some(found) = local.or_else(|| net.app_name(appid)) else {
            if net.account.is_some() && net.store.locked().first_ask(format!("name {appid}")) {
                let _ = self.tx.send(Cmd::ResolveApps(vec![appid]));
            }
            return name;
        };
        for page in [&mut self.community_ui.appid, &mut self.ws_open, self.nav_last.hub_mut()].into_iter().flatten() {
            if page.0 == appid && page.1.is_empty() {
                page.1.clone_from(&found);
            }
        }
        found
    }

    pub(crate) fn community_contents(&mut self, ui: &mut egui::Ui, net: &NetState) {
        let Some((appid, name)) = self.community_ui.appid.clone() else { return };
        let name = self.name_when_known(appid, name, net);
        // Asked for by the strip over the feed.
        let (mut follow, mut go) = (None, None);
        let (players, following) = {
            let s = net.store.locked();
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
        let st = &mut self.community_ui;
        let most = match st.tab {
            t if t >= FEED => 1240.0,
            _ => 1160.0,
        };
        theme::centered(ui, most, |ui| {
            go = crate::pagekit::hub_head(ui, &name, st.tab);
            if st.tab < FEED {
                return;
            }
            egui::Frame::none().fill(egui::Color32::from_black_alpha(70)).inner_margin(egui::Margin::symmetric(12.0, 6.0)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.set_min_height(26.0);
                    // Friends who are in this game now.
                    let here: Vec<(u64, String, String)> = net.roster.reading().iter().filter(|(_, f)| f.game_app_id == Some(appid)).map(|(id, f)| (*id, f.persona_name.clone().unwrap_or_default(), f.avatar_hash.as_ref().map_or(String::new(), |h| format!("https://avatars.fastly.steamstatic.com/{h}.jpg")))).collect();
                    if !here.is_empty() {
                        ui.label(egui::RichText::new(tr!("Сейчас играют друзья:", "Friends playing now:")).size(12.5).color(theme::TEXT2));
                        for (id, name, avatar) in here.iter().take(8) {
                            let (r, resp) = ui.allocate_exact_size(egui::vec2(24.0, 24.0), egui::Sense::click());
                            crate::looks::person(ui, r, *id, avatar);
                            if resp.on_hover_text(name).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                crate::storewin::ask(crate::storewin::UiReq::Person(*id));
                            }
                        }
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 12.0;
                        crate::hub::order_box(ui, &mut st.order);
                        if st.tab == FEED + 10 {
                            crate::hub::lang_box(ui, &mut st.lang);
                        }
                        if let Some(on) = following {
                            let label = if on { tr!("Вы подписаны", "Following") } else { tr!("Подписаться", "Follow") };
                            if theme::text_link(ui, label).on_hover_text(tr!("Новости игры будут в вашей ленте", "The news of the game will be in your activity feed")).clicked() {
                                follow = Some(!on);
                            }
                        }
                        if let Some(n) = players.filter(|n| *n > 0) {
                            ui.label(egui::RichText::new(trf!("В игре: {}", "{} In-Game", crate::store::group_digits(n as u64))).size(12.5).color(theme::PLAY_TEXT));
                        }
                    });
                });
            });
            ui.add_space(10.0);
        });
        if let Some(on) = follow {
            let _ = self.tx.send(Cmd::Store(crate::store::StoreCmd::Follow(appid, on)));
        }
        if let Some(g) = go {
            self.hub_go(appid, name, g);
            return;
        }
        let st = &mut self.community_ui;
        if st.tab >= FEED {
            let key = crate::hub::Key { app: appid, sub: st.tab - FEED, order: st.order, lang: if st.tab - FEED == 10 { st.lang } else { "" } };
            egui::ScrollArea::vertical().id_salt(("hub", appid, st.tab)).auto_shrink([false, false]).show(ui, |ui| theme::centered(ui, most, |ui| self.hub_feed(ui, net, key)));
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
                theme::centered(ui, 1160.0, |ui| {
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
                    self.net.locked().comm_guide = None;
                } else {
                    let _ = self.tx.send(c);
                }
            }
            return;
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

    /// A tab of the hub was pressed on any community page of the game.
    pub(crate) fn hub_go(&mut self, appid: u32, name: String, go: crate::pagekit::HubGo) {
        use crate::pagekit::HubGo;
        match go {
            HubGo::Store => self.open_store(Some(appid), false),
            HubGo::Tab(WORKSHOP) => self.open_workshop(appid, name, false),
            HubGo::Tab(t) => {
                if self.view != crate::View::Community || self.community_ui.appid.as_ref().is_none_or(|a| a.0 != appid) {
                    self.open_community(appid, name);
                } else {
                    // The tab of an open topic or guide leads back to its list.
                    let mut s = self.net.locked();
                    s.comm_topic = None;
                    s.comm_guide = None;
                }
                self.community_ui.tab = t;
            }
        }
    }

    /// The open topic: the first post, a page of the replies, the field for a reply; dates, the
    /// subscription and other topics on the right.
    pub(crate) fn topic_page(&mut self, ui: &mut egui::Ui, net: &NetState, forum: &str, f: &crate::forum::ForumUi, draft: &mut String) {
        let Some(t) = &net.comm_topic else { return };
        let (mut back, mut other) = (false, None);
        let t = match t {
            Err(e) => {
                back = crate::pagekit::crumbs(ui, &[forum, tr!("Тема", "Topic Details")]).is_some();
                theme::empty(ui, theme::icon_chat, tr!("Тема не загрузилась", "The topic did not load"), e);
                if back {
                    self.net.locked().comm_topic = None;
                }
                return;
            }
            Ok(t) => t,
        };
        back |= crate::pagekit::crumbs(ui, &[forum, tr!("Тема", "Topic Details")]).is_some();
        let all = ui.available_width();
        let side = if all > 720.0 { 250.0 } else { 0.0 };
        let mut right = |ui: &mut egui::Ui, this: &Self| {
            crate::pagekit::dark(ui, |ui| {
                for (k, v) in [(tr!("Дата создания", "Date Posted"), crate::comments::date(t.time)), (tr!("Сообщений", "Posts"), crate::store::group_digits(t.total as u64 + 1))] {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(egui::RichText::new(format!("{k}:")).size(12.5).color(theme::WEAK));
                        ui.label(egui::RichText::new(v).size(12.5).color(theme::TEXT));
                    });
                }
                if !t.owner.is_empty() && net.account.is_some() {
                    ui.add_space(6.0);
                    let name = if t.subscribed { tr!("Не следить за темой", "Unsubscribe") } else { tr!("Следить за темой", "Subscribe to discussion") };
                    if crate::exp::button(ui, name).on_hover_text(tr!("Steam сообщит о новых ответах", "Steam reports new replies")).clicked() {
                        let _ = this.tx.send(Cmd::CommSubscribe(Box::new(t.clone()), !t.subscribed));
                    }
                }
            });
            ui.add_space(8.0);
            crate::pagekit::dark(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 6.0;
                if theme::text_link(ui, tr!("Правила обсуждений", "Discussions Rules and Guidelines")).clicked() {
                    crate::storewin::ask(crate::storewin::UiReq::Link("https://help.steampowered.com/faqs/view/6862-8119-C23E-EA7B".into()));
                }
                if theme::text_link(ui, tr!("Открыть на сайте", "Open on the website")).clicked() {
                    crate::util::open_url(ui.ctx(), &t.url);
                }
            });
            // The list this topic was opened from.
            let more: Vec<&Topic> = match &net.forum {
                Some((k, Ok(l))) if *k == f.key => l.list.iter().filter(|o| o.url != t.url && !o.sticky && !o.title.is_empty()).take(6).collect(),
                _ => Vec::new(),
            };
            if !more.is_empty() {
                ui.add_space(8.0);
                crate::pagekit::side_title(ui, tr!("Другие обсуждения", "More discussions"));
                ui.spacing_mut().item_spacing.y = 2.0;
                for o in more {
                    let (r, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 24.0), egui::Sense::click());
                    ui.painter().rect_filled(r, 0.0, crate::pagekit::slate_color(if resp.hovered() { 0.0 } else { 1.0 }));
                    let n = ui.painter().text(egui::pos2(r.right() - 8.0, r.center().y), egui::Align2::RIGHT_CENTER, o.replies, egui::FontId::proportional(11.5), theme::TEXT2);
                    let g = theme::fit_line(ui, &o.title, egui::FontId::proportional(12.5), egui::Color32::WHITE, n.left() - r.left() - 14.0);
                    ui.painter().galley(egui::pos2(r.left() + 8.0, r.center().y - g.size().y / 2.0), g, egui::Color32::WHITE);
                    if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        other = Some(o.url.clone());
                    }
                }
            }
        };
        let main = |ui: &mut egui::Ui, draft: &mut String, this: &Self| {
            crate::pagekit::slate(ui, |ui| {
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(egui::vec2(36.0, 36.0), egui::Sense::hover());
                    crate::looks::person(ui, r, t.author_id, &t.avatar);
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 1.0;
                        crate::comments::author_name(ui, &t.author, t.author_id, "", true);
                        if t.time > 0 {
                            ui.label(egui::RichText::new(crate::comments::date(t.time)).size(11.5).color(theme::TEXT2));
                        }
                    });
                });
                ui.add_space(8.0);
                let key = edit_key(&t.topic, "");
                let mut edit: Option<(String, String)> = ui.data(|d| d.get_temp(key));
                if let Some((title, text)) = &mut edit {
                    crate::pagekit::field(ui, title, tr!("Название темы", "Title"));
                    if let Some(save) = editor(ui, text, 10) {
                        if let Some((title, text)) = edit.take().filter(|e| save && !e.0.trim().is_empty()) {
                            drop(this.tx.send(Cmd::CommReply { topic: Box::new(t.clone()), post: Post::Topic(title.trim().into(), text.trim().into()), news: false }));
                        }
                    }
                } else {
                    ui.add(egui::Label::new(egui::RichText::new(crate::richtext::fix(ui, &t.title)).font(theme::semibold(21.0)).color(egui::Color32::WHITE)).wrap());
                    ui.add_space(8.0);
                    crate::richtext::show(ui, &t.items);
                    if (t.can_edit && !t.raw.is_empty()) || t.can_delete {
                        ui.add_space(6.0);
                        let sure = key.with("delete");
                        ui.horizontal(|ui| {
                            if t.can_edit && !t.raw.is_empty() && crate::exp::small_button(ui, tr!("Изменить", "Edit")).clicked() {
                                edit = Some((t.title.clone(), t.raw.clone()));
                            }
                            if !t.can_delete {
                                return;
                            }
                            if ui.data(|d| d.get_temp(sure)).unwrap_or(false) {
                                ui.label(tr!("Удалить тему со всеми ответами?", "Delete the topic with all replies?"));
                                if ui.small_button(egui::RichText::new(tr!("Удалить навсегда", "Delete forever")).color(theme::ERROR)).clicked() {
                                    ui.data_mut(|d| d.remove::<bool>(sure));
                                    drop(this.tx.send(Cmd::CommReply { topic: Box::new(t.clone()), post: Post::DropTopic, news: false }));
                                }
                                if ui.small_button(tr!("Нет", "No")).clicked() {
                                    ui.data_mut(|d| d.remove::<bool>(sure));
                                }
                            } else if crate::exp::small_button(ui, tr!("Удалить тему...", "Delete topic...")).clicked() {
                                ui.data_mut(|d| d.insert_temp(sure, true));
                            }
                        });
                    }
                }
                ui.data_mut(|d| match edit {
                    Some(e) => d.insert_temp(key, e),
                    None => d.remove::<(String, String)>(key),
                });
            });
            ui.add_space(10.0);
            give_back(&this.net, net, ui.ctx(), &t.topic, draft);
            match talk(ui, t, tr!("Ответы", "Replies"), net.comm_msg.as_deref(), draft) {
                Some(TalkAct::Page(page)) => drop(this.tx.send(Cmd::CommTopic { url: t.url.clone(), page })),
                Some(TalkAct::Do(post)) => drop(this.tx.send(Cmd::CommReply { topic: Box::new(t.clone()), post, news: false })),
                None => {}
            }
        };
        if side > 0.0 {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 14.0;
                ui.vertical(|ui| {
                    ui.set_width(all - side - 14.0);
                    ui.spacing_mut().item_spacing.x = 8.0;
                    main(ui, draft, self);
                });
                ui.vertical(|ui| {
                    ui.set_width(side);
                    ui.spacing_mut().item_spacing.x = 8.0;
                    right(ui, self);
                });
            });
        } else {
            main(ui, draft, self);
            ui.add_space(10.0);
            right(ui, self);
        }
        ui.add_space(20.0);
        if back {
            self.net.locked().comm_topic = None;
        } else if let Some(url) = other {
            let _ = self.tx.send(Cmd::CommTopic { url, page: 0 });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rights_of_a_topic() {
        let html = r#"<script>InitializeForumTopic( {"feature":"0","permissions":{"can_edit":1,"can_delete":0}}, "https:\/\/steamcommunity.com\/forum\/1\/General\/", "77", {"text":"a [b]b[\/b]\nc"} );</script>"#;
        let mut v = TopicView::default();
        parse_rights(html, &mut v);
        assert!(v.can_edit && !v.can_delete);
        assert_eq!(v.forum_at, ("https://steamcommunity.com/forum/1/General/".to_string(), "0".to_string()));
        assert_eq!(v.raw, "a [b]b[/b]\nc");
        // Requests of an edit go only to the forums of Steam.
        parse_rights(&html.replace("steamcommunity.com", "example.com"), &mut v);
        assert_eq!(v.forum_at.0, "");
        let mut l = [Comment { id: "5".into(), ..Default::default() }, Comment { id: "6".into(), ..Default::default() }];
        put_raw(&mut l, &serde_json::json!({"5": {"text": "x"}, "6": 3}));
        assert_eq!((l[0].raw.as_str(), l[1].raw.as_str()), ("x", ""));
    }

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
