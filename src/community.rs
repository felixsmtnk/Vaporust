//! Game "Community": discussions (topic list, topic with replies, own reply) and guides.
//! Discussions - Steam community pages (as a browser sees them), replies - via the same
//! comment mechanism as on the site; guides - Web API IPublishedFileService/QueryFiles.

use crate::net::{Cmd, NetState};
use crate::profile_extra::{parse_comments, Comment};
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
    pub replies: Vec<Comment>,
}

#[derive(Clone, Debug, Default)]
pub struct Guide {
    pub id: u64,
    pub title: String,
    pub desc: String,
    pub preview: String,
    pub votes_up: u32,
    pub views: u64,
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

pub async fn load_topic(client: &SteamClient, url: &str) -> Result<TopicView, String> {
    let web = webapi::web_session(client).await?;
    let html = web.get_text(&format!("{url}?l=english")).await.map_err(|e| format!("{e:#}"))?;
    let mut v = parse_topic(&html, url);
    // The rest - the way the site loads them (POST render with the thread data).
    if !v.owner.is_empty() && (v.replies.len() as u32) < v.total {
        let fields = [
            ("start", "0".to_string()),
            ("count", "50".to_string()),
            ("sessionid", web.sessionid().to_string()),
            ("extended_data", v.extended.clone()),
            ("feature2", v.topic.clone()),
            ("oldestfirst", "true".to_string()),
            ("include_raw", "true".to_string()),
        ];
        let r = web
            .post_form(&format!("https://steamcommunity.com/comment/ForumTopic/render/{}/{}/", v.owner, v.forum), &fields, url)
            .await;
        if let Ok((200, t)) = r {
            if let Ok(j) = serde_json::from_str::<serde_json::Value>(&t) {
                let more = parse_comments(j["comments_html"].as_str().unwrap_or(""));
                if more.len() > v.replies.len() {
                    v.replies = more;
                }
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
        .post_form(&format!("https://steamcommunity.com/comment/ForumTopic/post/{}/{}/", t.owner, t.forum), &fields, &t.url)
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

/// Game guides: top rated or by text (in Russian if available, otherwise all languages).
pub async fn load_guides(client: &SteamClient, appid: u32, search: &str) -> Result<Vec<Guide>, String> {
    let mut p = vec![
        ("appid", appid.to_string()),
        ("filetype", "10".to_string()),
        ("numperpage", "40".to_string()),
        ("return_short_description", "true".to_string()),
        ("return_vote_data", "true".to_string()),
        ("return_previews", "true".to_string()),
        ("language", if crate::lang::en() { "0" } else { "8" }.to_string()), // 0 English, 8 Russian
    ];
    if search.trim().is_empty() {
        p.push(("query_type", "0".to_string()));
    } else {
        p.push(("query_type", "12".to_string()));
        p.push(("search_text", search.trim().to_string()));
    }
    let v = webapi::get(client, "IPublishedFileService/QueryFiles/v1", &p).await?;
    let num = |x: &serde_json::Value| x.as_u64().or_else(|| x.as_str()?.parse().ok()).unwrap_or(0);
    Ok(v["publishedfiledetails"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|d| Guide {
            id: num(&d["publishedfileid"]),
            title: d["title"].as_str().unwrap_or("").to_string(),
            desc: text(d["short_description"].as_str().unwrap_or("")),
            preview: d["preview_url"].as_str().unwrap_or("").to_string(),
            votes_up: num(&d["vote_data"]["votes_up"]) as u32,
            views: num(&d["views"]),
        })
        .collect())
}

/// Whole guide: title and sections (heading + text with images).
#[derive(Clone, Debug, Default)]
pub struct GuideView {
    pub id: u64,
    pub title: String,
    pub intro: Vec<crate::richtext::Item>,
    pub sections: Vec<(String, Vec<crate::richtext::Item>)>,
}

/// Parse a guide page (sharedfiles/filedetails).
pub fn parse_guide(html: &str, id: u64) -> GuideView {
    let title = between(html, "class=\"workshopItemTitle\">", "<").map(text).unwrap_or_default();
    let intro = between(html, "class=\"guideTopDescription\">", "</div>").map(crate::richtext::parse).unwrap_or_default();
    let sections = html
        .split("class=\"subSectionTitle\">")
        .skip(1)
        .map(|s| {
            let name = s.split("</div>").next().map(text).unwrap_or_default();
            let desc = s
                .split("class=\"subSectionDesc\">")
                .nth(1)
                .map(|d| d.split("<div class=\"subSection detailBox\"").next().unwrap_or(d))
                .unwrap_or("");
            (name, crate::richtext::parse(desc))
        })
        .collect();
    GuideView { id, title, intro, sections }
}

pub async fn load_guide(client: &SteamClient, id: u64) -> Result<GuideView, String> {
    let web = webapi::web_session(client).await?;
    let html = web
        .get_text(&format!("https://steamcommunity.com/sharedfiles/filedetails/?id={id}&l={lang}", lang = crate::lang::steam()))
        .await
        .map_err(|e| format!("{e:#}"))?;
    let g = parse_guide(&html, id);
    if g.sections.is_empty() && g.intro.is_empty() {
        return Err(tr!("Не удалось прочитать руководство - откройте его в браузере.", "Could not read the guide - open it in the browser.").into());
    }
    Ok(g)
}

#[derive(Default)]
pub struct CommunityUi {
    pub appid: Option<(u32, String)>,
    /// 0 - discussions, 1 - guides.
    pub tab: u8,
    pub page: u32,
    pub asked: Option<(u32, u8, u32)>,
    pub search: String,
    pub draft: String,
}

impl LauncherApp {
    pub(crate) fn open_community(&mut self, appid: u32, name: String) {
        self.close_extras(crate::View::Community);
        self.community_ui = CommunityUi { appid: Some((appid, name)), page: 1, ..Default::default() };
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
        if st.asked != Some(want) && net.account.is_some() {
            st.asked = Some(want);
            let _ = self.tx.send(match st.tab {
                0 => Cmd::CommTopics { appid, page: st.page },
                1 => Cmd::CommGuides { appid, search: st.search.clone() },
                // Screenshots (Steam's file type 4) and artwork (2), trending this week.
                t => Cmd::CommExplore { appid, kind: if t == 2 { 4 } else { 2 } },
            });
        }
        let mut open_url: Option<String> = None;
        let mut open_guide: Option<u64> = None;
        let mut open_topic: Option<String> = None;
        let mut new_topic = false;
        let mut back = false;
        ui.horizontal(|ui| {
            crate::theme::page_title(ui, &trf!("Сообщество: {name}", "Community: {name}"));
            ui.separator();
            if crate::theme::tab(ui, st.tab == 0, tr!("Обсуждения", "Discussions")).clicked() {
                st.tab = 0;
                back = true;
            }
            if crate::theme::tab(ui, st.tab == 1, tr!("Руководства", "Guides")).clicked() {
                st.tab = 1;
            }
            if crate::theme::tab(ui, st.tab == 2, tr!("Скриншоты", "Screenshots")).clicked() {
                st.tab = 2;
            }
            if crate::theme::tab(ui, st.tab == 3, tr!("Иллюстрации", "Artwork")).clicked() {
                st.tab = 3;
            }
            if crate::exp::button(ui, tr!("Новая тема...", "New topic...")).on_hover_text(tr!("Создать тему в «Общем обсуждении» игры", "Create a topic in the game's \"General Discussions\"")).clicked() {
                new_topic = true;
            }
        });
        if let Some(m) = &net.comm_msg {
            ui.weak(m);
        }
        ui.separator();
        // Screenshots and artwork of the game's community (as the Steam hub), popular this week.
        if st.tab >= 2 {
            let kind = if st.tab == 2 { 4 } else { 2 };
            match &net.comm_explore {
                Some(Ok((a, k, list))) if *a == appid && *k == kind => {
                    if list.is_empty() {
                        ui.weak(tr!("За неделю ничего не опубликовали.", "Nothing was published this week."));
                    }
                    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = egui::vec2(8.0, 8.0);
                            for g in list {
                                ui.vertical(|ui| {
                                    ui.set_width(240.0);
                                    let r = ui
                                        .add(egui::Image::new(crate::richtext::ugc_small(&g.preview, 480)).fit_to_exact_size(egui::vec2(240.0, 135.0)).rounding(3.0).sense(egui::Sense::click()))
                                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                                    if r.clicked() {
                                        open_url = Some(format!("https://steamcommunity.com/sharedfiles/filedetails/?id={}", g.id));
                                    }
                                    let cap = if g.title.is_empty() { g.desc.clone() } else { g.title.clone() };
                                    ui.add(egui::Label::new(egui::RichText::new(crate::richtext::fix(ui, &cap)).size(12.0)).truncate());
                                    ui.label(egui::RichText::new(trf!("Нравится: {}", "Likes: {}", g.votes_up)).size(11.0).color(theme::WEAK));
                                });
                            }
                        });
                    });
                }
                Some(Err(e)) => {
                    ui.label(e);
                }
                _ => {
                    crate::spin::spinner(ui);
                }
            }
            if let Some(u) = open_url {
                ui.ctx().open_url(egui::OpenUrl::new_tab(u));
            }
            return;
        }
        // Open topic.
        if st.tab == 0 {
            if let Some(t) = &net.comm_topic {
                if ui.add(egui::Button::new(egui::RichText::new(tr!("< К списку тем", "< Back to topics")).size(12.5).color(theme::TEXT2)).frame(false)).clicked() {
                    back = true;
                }
                match t {
                    Err(e) => {
                        ui.label(trf!("Тема не загрузилась: {e}", "The topic did not load: {e}"));
                    }
                    Ok(t) => {
                        let mut send = None;
                        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                            ui.label(egui::RichText::new(crate::richtext::fix(ui, &t.title)).font(crate::theme::semibold(18.0)).color(egui::Color32::WHITE));
                            ui.horizontal(|ui| {
                                ui.strong(crate::richtext::fix(ui, &t.author));
                                if t.time > 0 {
                                    ui.weak(crate::socialwin::fmt_date(t.time));
                                }
                                if ui.small_button(tr!("Открыть в браузере", "Open in browser")).clicked() {
                                    open_url = Some(t.url.clone());
                                }
                            });
                            ui.add_space(6.0);
                            // The first post in a card, replies as cards under it, as on the Steam forum.
                            egui::Frame::none().fill(theme::CARD()).rounding(2.0).inner_margin(egui::Margin::same(12.0)).show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                crate::richtext::show(ui, &t.items);
                            });
                            ui.add_space(10.0);
                            theme::caps_title(ui, tr!("Ответы", "Replies"), Some(t.total as usize));
                            ui.add_space(4.0);
                            for c in &t.replies {
                                egui::Frame::none().fill(egui::Color32::from_rgb(35, 41, 50)).rounding(2.0).inner_margin(egui::Margin::same(8.0)).show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.horizontal_top(|ui| {
                                    if !c.avatar.is_empty() {
                                        ui.add(egui::Image::new(c.avatar.as_str()).fit_to_exact_size(egui::vec2(32.0, 32.0)).rounding(2.0));
                                    }
                                    ui.vertical(|ui| {
                                        ui.horizontal(|ui| {
                                            ui.label(egui::RichText::new(crate::richtext::fix(ui, &c.author)).font(theme::semibold(13.0)).color(theme::ONLINE));
                                            if c.time > 0 {
                                                ui.label(egui::RichText::new(crate::socialwin::fmt_date(c.time)).size(11.0).color(theme::DIM));
                                            }
                                        });
                                        let txt = crate::richtext::fix(ui, &c.text);
                                        ui.add(egui::Label::new(egui::RichText::new(txt).size(13.0).color(theme::TEXT)).wrap());
                                    });
                                });
                                });
                                ui.add_space(3.0);
                            }
                            if (t.replies.len() as u32) < t.total {
                                ui.weak(tr!("Показаны первые 50 ответов - остальные в браузере.", "The first 50 replies are shown - the rest are in the browser."));
                            }
                            ui.add_space(6.0);
                            if t.can_reply {
                                ui.add(egui::TextEdit::multiline(&mut st.draft).hint_text(tr!("Ваш ответ", "Your reply")).desired_rows(3).desired_width(f32::INFINITY));
                                if ui.add_enabled(!st.draft.trim().is_empty() && crate::exp::on(), egui::Button::new(tr!("Ответить", "Reply"))).on_disabled_hover_text(crate::exp::HINT()).clicked() {
                                    send = Some(st.draft.trim().to_string());
                                }
                            } else {
                                ui.weak(tr!("Отвечать в этой теме нельзя (закрыта или нет прав).", "You cannot reply in this topic (it is locked or you lack permission)."));
                            }
                        });
                        if let Some(m) = send {
                            st.draft.clear();
                            let _ = self.tx.send(Cmd::CommReply { topic: Box::new(t.clone()), text: m });
                        }
                    }
                }
                if back {
                    self.net.lock().unwrap().comm_topic = None;
                }
                if let Some(u) = open_url {
                    ui.ctx().open_url(egui::OpenUrl::new_tab(u));
                }
                return;
            }
        }
        if st.tab == 0 {
            ui.horizontal(|ui| {
                if ui.add_enabled(st.page > 1, egui::Button::new(tr!("< Новее", "< Newer"))).clicked() {
                    st.page -= 1;
                }
                ui.label(trf!("страница {}", "page {}", st.page));
                if ui.button(tr!("Дальше >", "Next >")).clicked() {
                    st.page += 1;
                }
                if crate::theme::text_link(ui, tr!("Обновить", "Refresh")).clicked() {
                    st.asked = None;
                }
            });
            match &net.comm_topics {
                Some(Ok((a, p, list))) if *a == appid && *p == st.page => {
                    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        for t in list {
                            // A topic row as on the Steam forum: title (pinned ones with a mark), author, replies
                            // and the last post on the right; the whole row is clickable.
                            let row = egui::Frame::none().fill(if t.sticky { egui::Color32::from_rgb(39, 50, 64) } else { theme::CARD() }).rounding(2.0).inner_margin(egui::Margin::symmetric(10.0, 6.0)).show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.horizontal(|ui| {
                                    ui.vertical(|ui| {
                                        ui.set_width((ui.available_width() - 150.0).max(120.0));
                                        ui.horizontal(|ui| {
                                            if t.sticky {
                                                ui.label(egui::RichText::new(tr!("Закреплено", "Pinned")).size(11.0).color(egui::Color32::from_rgb(230, 190, 80)));
                                            }
                                            if t.locked {
                                                ui.label(egui::RichText::new(tr!("Закрыта", "Locked")).size(11.0).color(theme::DIM));
                                            }
                                            ui.add(egui::Label::new(egui::RichText::new(crate::richtext::fix(ui, &t.title)).size(13.5).color(theme::LIGHT_BLUE)).truncate());
                                        });
                                        ui.label(egui::RichText::new(crate::richtext::fix(ui, &t.author)).size(11.5).color(theme::DIM));
                                    });
                                    ui.with_layout(egui::Layout::top_down(egui::Align::Max), |ui| {
                                        ui.label(egui::RichText::new(trf!("ответов: {}", "{} replies", t.replies)).size(11.5).color(theme::TEXT2));
                                        if t.last > 0 {
                                            ui.label(egui::RichText::new(crate::socialwin::fmt_date(t.last)).size(11.0).color(theme::DIM));
                                        }
                                    });
                                });
                            });
                            let r = ui.interact(row.response.rect, ui.id().with(("topic", &t.url)), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                            if r.hovered() {
                                ui.painter().rect_stroke(row.response.rect, 2.0, egui::Stroke::new(1.0_f32, theme::BUTTON_HOVER()));
                            }
                            if r.clicked() {
                                open_topic = Some(t.url.clone());
                            }
                        }
                        if list.is_empty() {
                            ui.weak(tr!("Тем нет.", "No topics."));
                        }
                    });
                }
                Some(Err(e)) => {
                    ui.label(trf!("Не удалось загрузить: {e}", "Could not load: {e}"));
                }
                _ => {
                    crate::spin::spinner(ui);
                }
            }
        } else if let Some(g) = &net.comm_guide {
            // Open guide - in full, inside the program.
            let mut back = false;
            ui.horizontal(|ui| {
                if ui.add(egui::Button::new(egui::RichText::new(tr!("< К руководствам", "< Back to guides")).size(12.5).color(theme::TEXT2)).frame(false)).clicked() {
                    back = true;
                }
                if let Ok(g) = g {
                    if ui.button(tr!("Открыть в браузере", "Open in browser")).clicked() {
                        open_url = Some(format!("https://steamcommunity.com/sharedfiles/filedetails/?id={}", g.id));
                    }
                }
            });
            ui.separator();
            match g {
                Err(e) => {
                    ui.label(e);
                }
                Ok(g) => {
                    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| theme::centered(ui, 860.0, |ui| {
                        ui.label(egui::RichText::new(crate::richtext::fix(ui, &g.title)).font(crate::theme::semibold(20.0)).color(egui::Color32::WHITE));
                        ui.add_space(6.0);
                        crate::richtext::show(ui, &g.intro);
                        // Table of contents.
                        if g.sections.len() > 1 {
                            egui::CollapsingHeader::new(tr!("Содержание", "Contents")).default_open(false).show(ui, |ui| {
                                for (name, _) in &g.sections {
                                    ui.label(crate::richtext::fix(ui, name));
                                }
                            });
                        }
                        // Sections as cards, as the guide sections on the Steam community.
                        for (name, items) in &g.sections {
                            ui.add_space(10.0);
                            egui::Frame::none().fill(theme::CARD()).rounding(2.0).inner_margin(egui::Margin::same(12.0)).show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.label(egui::RichText::new(crate::richtext::fix(ui, name)).font(crate::theme::semibold(17.0)).color(egui::Color32::WHITE));
                                ui.add_space(4.0);
                                crate::richtext::show(ui, items);
                            });
                        }
                    }));
                }
            }
            if back {
                self.net.lock().unwrap().comm_guide = None;
            }
        } else {
            ui.horizontal(|ui| {
                let edit = ui.add(egui::TextEdit::singleline(&mut st.search).hint_text(tr!("Поиск руководств", "Search guides")).desired_width(260.0));
                if (edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))) || ui.button(tr!("Найти", "Find")).clicked() {
                    st.asked = None;
                }
            });
            match &net.comm_guides {
                Some(Ok((a, list))) if *a == appid => {
                    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                        for g in list {
                            ui.horizontal_top(|ui| {
                                if !g.preview.is_empty() {
                                    ui.add(egui::Image::new(crate::richtext::ugc_small(&g.preview, 128)).fit_to_exact_size(egui::vec2(64.0, 64.0)));
                                }
                                ui.vertical(|ui| {
                                    if ui.link(egui::RichText::new(&g.title).strong()).on_hover_text(tr!("Читать", "Read")).clicked() {
                                        open_guide = Some(g.id);
                                    }
                                    if !g.desc.is_empty() {
                                        ui.add(egui::Label::new(egui::RichText::new(g.desc.chars().take(220).collect::<String>()).weak()).wrap());
                                    }
                                    ui.weak(trf!("оценок: {}, просмотров: {}", "ratings: {}, views: {}", g.votes_up, crate::store::group_digits(g.views)));
                                });
                            });
                            ui.add_space(6.0);
                        }
                        if list.is_empty() {
                            ui.weak(tr!("Руководств не найдено.", "No guides found."));
                        }
                    });
                }
                Some(Err(e)) => {
                    ui.label(trf!("Не удалось загрузить: {e}", "Could not load: {e}"));
                }
                _ => {
                    crate::spin::spinner(ui);
                }
            }
        }
        if let Some(u) = open_topic {
            let _ = self.tx.send(Cmd::CommTopic(u));
        }
        if let Some(id) = open_guide {
            let _ = self.tx.send(Cmd::CommGuide(id));
        }
        if new_topic {
            self.open_topic(appid, name.clone());
        }
        if let Some(u) = open_url {
            ui.ctx().open_url(egui::OpenUrl::new_tab(u));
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
            let v = load_topic(&c, &t.url).await.unwrap();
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
            let g = load_guides(&c, 550, "").await.unwrap();
            println!("guides: {}, first with votes {}", g.len(), g.first().map_or(0, |x| x.votes_up));
            let s = load_guides(&c, 550, "achievement").await.unwrap();
            println!("guide search: {}", s.len());
        });
    }
}


#[cfg(test)]
mod guide_live {
    /// Live test (read only): the top L4D2 guide opens in the program.
    #[test]
    #[ignore]
    fn guide_live() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let mut c = aurelia::steam_client::SteamClient::new().unwrap();
            c.restore_session().await.unwrap();
            let g = super::load_guides(&c, 550, "").await.unwrap();
            let v = super::load_guide(&c, g[0].id).await.unwrap();
            let imgs: usize = v.sections.iter().map(|s| s.1.iter().filter(|i| matches!(i, crate::richtext::Item::Image(_))).count()).sum();
            println!("guide \"{}\": sections {}, images {}", v.title, v.sections.len(), imgs);
            assert!(!v.sections.is_empty());
        });
    }
}

/// Popular community screenshots or artwork of a game (Community -> Explore).
/// kind: 4 screenshots, 2 artwork (Steam's matching file types); trend over the last week.
pub async fn explore(client: &SteamClient, appid: u32, kind: u32) -> Result<Vec<Guide>, String> {
    let p = vec![
        ("appid", appid.to_string()),
        ("filetype", kind.to_string()),
        ("numperpage", "30".to_string()),
        ("query_type", "3".to_string()),
        ("days", "7".to_string()),
        ("return_short_description", "true".to_string()),
        ("return_vote_data", "true".to_string()),
        ("return_previews", "true".to_string()),
    ];
    let v = webapi::get(client, "IPublishedFileService/QueryFiles/v1", &p).await?;
    let num = |x: &serde_json::Value| x.as_u64().or_else(|| x.as_str()?.parse().ok()).unwrap_or(0);
    Ok(v["publishedfiledetails"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|d| Guide {
            id: num(&d["publishedfileid"]),
            title: d["title"].as_str().unwrap_or("").to_string(),
            desc: text(d["short_description"].as_str().unwrap_or(d["file_description"].as_str().unwrap_or(""))),
            preview: d["preview_url"].as_str().unwrap_or("").to_string(),
            votes_up: num(&d["vote_data"]["votes_up"]) as u32,
            views: num(&d["views"]),
        })
        .filter(|g| !g.preview.is_empty())
        .collect())
}

#[cfg(test)]
mod explore_live {
    /// Live (read only): trending screenshots and artwork of a game.
    #[test]
    #[ignore]
    fn explore_live() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let mut c = aurelia::steam_client::SteamClient::new().unwrap();
            c.restore_session().await.unwrap();
            for kind in [4, 2] {
                let r = super::explore(&c, 550, kind).await;
                match r {
                    Ok(v) => println!("kind {kind}: {} items, first {:?}", v.len(), v.first().map(|g| (&g.title, &g.preview))),
                    Err(e) => println!("kind {kind}: error {e}"),
                }
            }
        });
    }
}
