//! Community content as on Steam: the community home page (all games) and the feed of one game's hub -
//! screenshots, artwork, videos, workshop, guides and reviews laid out as a mosaic of cards.
//! Read from the same page parts the Steam community itself loads while scrolling.

use crate::net::{Cmd, NetState};
use crate::theme::QuietImage;
use crate::storewin::{ask, UiReq};
use crate::util::{between, html_unescape};
use crate::{theme, webapi, LauncherApp};
use steam::steam_client::SteamClient;
use eframe::egui::{self, Color32};
use std::sync::Arc;

/// Live broadcasts in [`HubUi::sub`].
pub const LIVE: u8 = 13;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Kind {
    #[default]
    Picture,
    Video,
    /// A live broadcast: watched on the website.
    Broadcast,
    Workshop,
    Guide,
    Review,
    Topic,
    News,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Card {
    pub kind: Kind,
    /// "Screenshot", "Artwork"... in the language of the page.
    pub label: String,
    pub id: u64,
    pub url: String,
    pub title: String,
    pub text: String,
    /// Picture address and its height to width ratio.
    pub image: String,
    pub ratio: f32,
    pub app: Option<(u32, String)>,
    pub author: String,
    pub author_id: u64,
    pub avatar: String,
    pub likes: u32,
    pub comments: u32,
    /// Reviews: recommended, hours, "found helpful".
    pub positive: bool,
    pub hours: String,
    pub note: String,
}

/// What is shown: the game (0 - all games), Steam's section number and order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Key {
    pub app: u32,
    pub sub: u8,
    pub order: &'static str,
    /// Language of the reviews (Steam's code); empty - as Steam chooses.
    pub lang: &'static str,
}

#[derive(Clone, Debug, Default)]
pub struct Feed {
    pub key: Key,
    pub cards: Vec<Card>,
    /// The request of the next part; empty - the end.
    pub next: Vec<(String, String)>,
    pub busy: bool,
    pub error: Option<String>,
}

/// A hub from the home page or the search: (appid, name, icon, "484 new guides this week").
pub type Shortcut = (u32, String, String, String);

fn text(s: &str) -> String {
    crate::store::plain_lines(s)
}

fn number(s: &str) -> u32 {
    s.chars().filter(|c| c.is_ascii_digit()).collect::<String>().parse().unwrap_or(0)
}

/// Text after a tag whose class starts with `class`: `<div class="x y">text</div>`.
fn inner<'a>(h: &'a str, class: &str, end: &str) -> Option<&'a str> {
    let at = h.split_once(class)?.1;
    at.split_once('>')?.1.split(end).next()
}

pub fn parse_cards(html: &str) -> Vec<Card> {
    let mut v: Vec<Card> = html.split("class=\"apphub_Card ").skip(1).filter_map(parse_card).collect();
    v.extend(html.split("class=\"Broadcast_Card ").skip(1).filter_map(parse_broadcast));
    v
}

fn parse_broadcast(h: &str) -> Option<Card> {
    let id: u64 = between(h, "steamcommunity.com/broadcast/watch/", "\"")?.parse().ok()?;
    let author = h.split_once("apphub_CardContentAuthorName").and_then(|a| between(a.1.split_once("<a ")?.1, ">", "</a>")).map(text).unwrap_or_default();
    Some(Card {
        kind: Kind::Broadcast,
        id,
        url: format!("https://steamcommunity.com/broadcast/watch/{id}"),
        title: inner(h, "class=\"apphub_CardContentTitle", "</div>").map(text).unwrap_or_default().trim().to_string(),
        label: inner(h, "class=\"apphub_CardContentViewers", "</div>").map(text).unwrap_or_default().replace('\u{a0}', " ").trim().to_string(),
        image: h.split_once("apphub_CardContentPreviewImage\"").and_then(|i| between(i.1, "src=\"", "\"")).map(html_unescape)?,
        ratio: 0.5625,
        author,
        author_id: id,
        avatar: h.split_once("appHubIconHolder").and_then(|i| between(i.1, "src=\"", "\"")).unwrap_or("").to_string(),
        ..Default::default()
    })
}

fn parse_card(h: &str) -> Option<Card> {
    let url = html_unescape(between(h, "data-modal-content-url=\"", "\"")?);
    if !url.starts_with("https://steamcommunity.com/") {
        return None;
    }
    let head = h.split('>').next().unwrap_or("");
    let label = inner(h, "class=\"apphub_CardContentType", "<").map(html_unescape).unwrap_or_default();
    let kind = if h.contains("apphub_UserReviewCardContent") {
        Kind::Review
    } else if h.contains("apphub_CardContentType guide") {
        Kind::Guide
    } else if head.contains("Announcement_Card") || h.contains("apphub_CardContentNewsTitle") {
        Kind::News
    } else if h.contains("apphub_CardContentMain discussion") {
        Kind::Topic
    } else if h.contains("apphub_CardBG workshop") {
        Kind::Workshop
    } else if h.contains("PlayVideoIcon") {
        Kind::Video
    } else {
        Kind::Picture
    };
    let mut c = Card { kind, id: url.split("id=").nth(1).and_then(|i| i.split('&').next()).and_then(|i| i.parse().ok()).unwrap_or(0), url, ..Default::default() };
    // On the home page the type goes after the name of the game: "Portal 2: Screenshot".
    let (game, label) = label.rsplit_once(": ").map_or(("", label.as_str()), |(g, l)| (g, l));
    c.label = label.trim().to_string();
    let img_class = if kind == Kind::Guide { "apphub_CardContentGuideImage" } else { "apphub_CardContentPreviewImage\"" };
    if let Some(tag) = h.split_once(img_class).map(|x| x.1.split('>').next().unwrap_or("")) {
        c.image = between(tag, "src=\"", "\"").map(|s| s.replace("&amp;", "&")).unwrap_or_default();
        let size = |k: &str| between(tag, k, "\"").and_then(|n| n.parse::<f32>().ok()).filter(|n| *n > 0.0);
        c.ratio = match (size("width=\""), size("height=\"")) {
            (Some(w), Some(h)) => h / w,
            _ if kind == Kind::Video => 0.75,
            _ => 0.5625,
        };
    }
    c.title = match kind {
        Kind::Guide => h.split_once("apphub_CardContentGuideTitle").and_then(|x| x.1.split_once("apphub_CardContentGuideImage")).and_then(|x| between(x.1, ">", "</div>")).map(text),
        Kind::Topic => inner(h, "apphub_CardContentDiscussionTitle", "</div>").map(text),
        Kind::News => inner(h, "apphub_CardContentNewsTitle", "</div>").map(text),
        _ => inner(h, "class=\"apphub_CardContentTitle", "</div>").map(text),
    }
    .unwrap_or_default()
    .replace('\u{a0}', " ")
    .trim()
    .to_string();
    c.text = match kind {
        Kind::Guide => inner(h, "apphub_CardContentGuideDesc", "</div>").map(text),
        Kind::Topic | Kind::News => inner(h, "class=\"apphub_CardTextContent", "</div>").map(text),
        Kind::Review => {
            c.positive = h.contains("icon_thumbsUp");
            c.hours = inner(h, "class=\"hours", "</div>").map(text).unwrap_or_default();
            c.label = inner(h, "class=\"title", "</div>").map(text).unwrap_or_default();
            let found = inner(h, "class=\"found_helpful", "</div>").unwrap_or("");
            c.note = text(found.split("<div").next().unwrap_or("")).lines().next().unwrap_or("").to_string();
            // The date stands at the beginning of the text, in its own block.
            let body = inner(h, "class=\"apphub_CardTextContent", "UserReviewCardContent_Footer").unwrap_or("");
            let body = body.split_once("date_posted").and_then(|b| b.1.split_once("</div>")).map_or(body, |b| b.1);
            Some(text(body.rsplit_once("</div>").map_or(body, |b| b.0).trim_end().trim_end_matches("</div>")))
        }
        _ => None,
    }
    .unwrap_or_default();
    c.likes = inner(h, "class=\"apphub_CardRating rateUp", "</div>").map_or(0, number);
    c.comments = inner(h, "class=\"apphub_CardCommentCount", "</div>").map_or(0, number);
    if let Some(a) = h.split_once("class=\"apphub_CardContentAppName\"").map(|x| x.1) {
        let id = between(a, "steamcommunity.com/app/", "\"").and_then(|i| i.split('/').next()?.parse().ok());
        c.app = id.map(|i| (i, between(a, "\">", "</a>").map(html_unescape).unwrap_or_default()));
    } else if let Some(id) = between(head, "data-appid=\"", "\"").and_then(|i| i.parse().ok()) {
        c.app = Some((id, game.trim().to_string()));
    }
    if let Some(a) = h.split_once("apphub_friend_block").map(|x| x.1) {
        c.author_id = between(h, "data-miniprofile=\"", "\"").and_then(|m| m.parse::<u64>().ok()).filter(|m| *m > 0).and_then(|m| m.checked_add(crate::social::STEAMID64_BASE)).unwrap_or(0);
        c.avatar = between(a, "<img src=\"", "\"").unwrap_or("").to_string();
        c.author = inner(a, "class=\"apphub_CardContentAuthorName", "</div>").map(text).unwrap_or_default();
    }
    Some(c)
}

/// The hidden fields of the "more content" form: the next request.
fn next_part(html: &str) -> Vec<(String, String)> {
    let Some(form) = html.split_once("MoreContentForm").map(|x| x.1) else { return Vec::new() };
    form.split("<input ")
        .skip(1)
        .filter_map(|i| Some((between(i, "name=\"", "\"")?.to_string(), html_unescape(between(i, "value=\"", "\"")?))))
        .filter(|(n, _)| n != "l")
        .collect()
}

pub async fn load(client: &SteamClient, key: &Key, next: &[(String, String)]) -> Result<(Vec<Card>, Vec<(String, String)>), String> {
    let base = match key.app {
        0 => "https://steamcommunity.com/apps/allcontenthome?".to_string(),
        a => format!("https://steamcommunity.com/app/{a}/homecontent/?"),
    };
    let mut q: Vec<(String, String)> = next.to_vec();
    if q.is_empty() {
        q = [("p", "1"), ("numperpage", "10"), ("browsefilter", key.order)].map(|(a, b)| (a.to_string(), b.to_string())).to_vec();
        for p in ["workshopitemspage", "readytouseitemspage", "mtxitemspage", "itemspage", "screenshotspage", "videospage", "artpage", "allguidepage", "webguidepage", "integratedguidepage", "discussionspage"] {
            q.push((p.to_string(), "1".into()));
        }
        q.push(("appHubSubSection".into(), key.sub.to_string()));
        q.push(("appid".into(), key.app.to_string()));
        if !key.lang.is_empty() {
            q.push(("filterLanguage".into(), key.lang.to_string()));
        }
    }
    let q: Vec<String> = q.iter().map(|(k, v)| format!("{}={}", crate::util::urlencode(k), crate::util::urlencode(v))).collect();
    let web = webapi::web_session(client).await?;
    let html = web.get_text(&format!("{base}{}&l={}", q.join("&"), crate::lang::steam())).await.map_err(|e| format!("{e:#}"))?;
    let cards = parse_cards(&html);
    let next = if cards.is_empty() { Vec::new() } else { next_part(&html) };
    Ok((mix(cards), next))
}

/// The page gives the kinds one after another (ten screenshots, ten videos...) and Steam shuffles them
/// on screen: here one of each in turn.
fn mix(cards: Vec<Card>) -> Vec<Card> {
    let mut groups: Vec<(String, std::collections::VecDeque<Card>)> = Vec::new();
    for c in cards {
        let k = if c.kind == Kind::Picture { c.label.clone() } else { format!("{:?}", c.kind) };
        match groups.iter_mut().find(|g| g.0 == k) {
            Some(g) => g.1.push_back(c),
            None => groups.push((k, [c].into())),
        }
    }
    let mut out = Vec::new();
    while groups.iter().any(|g| !g.1.is_empty()) {
        out.extend(groups.iter_mut().filter_map(|g| g.1.pop_front()));
    }
    out
}

/// Popular hubs from the community home page.
pub fn parse_shortcuts(html: &str) -> Vec<Shortcut> {
    html.split("class=\"appHubShortcut\"")
        .skip(1)
        .filter_map(|h| {
            Some((
                between(h, "steamcommunity.com/app/", "\"")?.split('/').next()?.parse().ok()?,
                inner(h, "class=\"appHubShortcut_Title", "</a>").map(text)?,
                h.split_once("<img").and_then(|i| between(i.1, "src=\"", "\"")).unwrap_or("").to_string(),
                inner(h, "class=\"new_items_num", "</div>").map(|t| text(t).replace('\u{a0}', " ")).unwrap_or_default(),
            ))
        })
        .collect()
}

pub async fn popular(client: &SteamClient) -> Result<Vec<Shortcut>, String> {
    let web = webapi::web_session(client).await?;
    let html = web.get_text(&format!("https://steamcommunity.com/actions/home/?l={}", crate::lang::steam())).await.map_err(|e| format!("{e:#}"))?;
    Ok(parse_shortcuts(&html))
}

/// Hubs by a part of the name.
pub async fn find(client: &SteamClient, query: &str) -> Result<Vec<Shortcut>, String> {
    let web = webapi::web_session(client).await?;
    let t = web.get_text(&format!("https://steamcommunity.com/actions/SearchApps/{}", crate::util::urlencode(query))).await.map_err(|e| format!("{e:#}"))?;
    Ok(parse_found(&t))
}

fn parse_found(json: &str) -> Vec<Shortcut> {
    let v: serde_json::Value = serde_json::from_str(json).unwrap_or_default();
    let s = |x: &serde_json::Value| x.as_str().unwrap_or("").to_string();
    v.as_array().into_iter().flatten().filter_map(|a| Some((u32::try_from(crate::util::num(&a["appid"])).ok().filter(|i| *i > 0)?, s(&a["name"]), s(&a["icon"]), String::new()))).collect()
}

/// Sections of the community home page: Steam's number and the name.
fn sections() -> Vec<(u8, &'static str)> {
    vec![
        (11, tr!("Все", "All")),
        (2, tr!("Скриншоты", "Screenshots")),
        (4, tr!("Иллюстрации", "Artwork")),
        (3, tr!("Видео", "Videos")),
        (6, tr!("Мастерская", "Workshop")),
        (9, tr!("Руководства", "Guides")),
        (13, tr!("Трансляции", "Broadcasts")),
        (10, tr!("Обзоры", "Reviews")),
    ]
}

fn orders() -> [(&'static str, &'static str); 3] {
    [("trend", tr!("Популярные", "Most popular")), ("mostrecent", tr!("Новые", "Most recent")), ("toprated", tr!("Лучшие", "Top rated"))]
}

/// The order of the feed, on the right of a row.
pub fn order_box(ui: &mut egui::Ui, order: &mut &'static str) {
    theme::wrap_for(ui, 130.0);
    let name = orders().iter().find(|o| o.0 == *order).map_or("", |o| o.1);
    egui::ComboBox::from_id_salt("hub_order").selected_text(name).show_ui(ui, |ui| {
        for (k, n) in orders() {
            ui.selectable_value(order, k, n);
        }
    });
}

/// The language of the reviews, next to the order.
pub fn lang_box(ui: &mut egui::Ui, lang: &mut &'static str) {
    theme::wrap_for(ui, 150.0);
    let langs = crate::store::REVIEW_LANGS();
    let any = tr!("Язык: обычный", "Language: default");
    let name = langs.iter().find(|l| l.0 == *lang).map_or(any, |l| l.1);
    egui::ComboBox::from_id_salt("hub_lang").selected_text(name).show_ui(ui, |ui| {
        ui.selectable_value(lang, "", any);
        for (k, n) in langs {
            ui.selectable_value(lang, k, n);
        }
    });
}

/// State of the community home page.
pub struct HubUi {
    pub lang: &'static str,
    pub sub: u8,
    pub order: &'static str,
    pub query: String,
    /// The text the shown search results are for.
    asked: String,
    home_asked: bool,
}

impl Default for HubUi {
    fn default() -> Self {
        HubUi { lang: "", sub: 11, order: "trend", query: String::new(), asked: String::new(), home_asked: false }
    }
}

/// Likes and comments of a card.
fn counts(ui: &mut egui::Ui, c: &Card) {
    if c.likes > 0 {
        let (r, _) = ui.allocate_exact_size(egui::vec2(13.0, 13.0), egui::Sense::hover());
        icon_thumb(ui.painter(), r, theme::LIGHT_BLUE, true);
        ui.label(egui::RichText::new(crate::store::group_digits(c.likes as u64)).size(11.5).color(theme::TEXT2));
    }
    if c.comments > 0 {
        let (r, _) = ui.allocate_exact_size(egui::vec2(13.0, 13.0), egui::Sense::hover());
        theme::icon_chat(ui.painter(), r, theme::WEAK);
        ui.label(egui::RichText::new(crate::store::group_digits(c.comments as u64)).size(11.5).color(theme::TEXT2));
    }
}

/// A thumb up or down, drawn with lines.
pub fn icon_thumb(p: &egui::Painter, r: egui::Rect, c: Color32, up: bool) {
    let at = |x: f32, y: f32| egui::pos2(r.left() + r.width() * x, if up { r.top() + r.height() * y } else { r.bottom() - r.height() * y });
    p.rect_filled(egui::Rect::from_two_pos(at(0.02, 0.45), at(0.22, 0.98)), 0.5, c);
    // The hand is not convex: the thumb and the fist are separate shapes.
    p.add(egui::Shape::convex_polygon(vec![at(0.3, 0.45), at(0.92, 0.42), at(0.98, 0.52), at(0.86, 0.95), at(0.3, 0.95)], c, egui::Stroke::NONE));
    p.add(egui::Shape::convex_polygon(vec![at(0.3, 0.47), at(0.5, 0.05), at(0.64, 0.08), at(0.64, 0.45)], c, egui::Stroke::NONE));
}

/// One card; returns true when its main part was clicked.
/// `even` - all cards of the page are of one height: one shape of pictures and always a line for the name.
fn card(ui: &mut egui::Ui, c: &Card, home: bool, even: bool) -> bool {
    let w = ui.available_width();
    let mut clicked = false;
    let back = ui.painter().add(egui::Shape::Noop);
    let start = ui.cursor().min;
    ui.spacing_mut().item_spacing = egui::vec2(6.0, 0.0);
    let pad = 10.0;
    let padded = |ui: &mut egui::Ui, add: &mut dyn FnMut(&mut egui::Ui)| {
        egui::Frame::none().inner_margin(egui::Margin::symmetric(pad, 0.0)).show(ui, |ui| {
            ui.set_width(w - pad * 2.0);
            add(ui);
        });
    };
    match c.kind {
        Kind::Picture | Kind::Video | Kind::Workshop | Kind::Broadcast => {
            // Very tall artwork is cut: the viewer shows it whole.
            let h = w * if even { 0.5625 } else { c.ratio.clamp(0.3, 1.5) };
            let (r, resp) = ui.allocate_exact_size(egui::vec2(w, h), egui::Sense::click());
            if ui.is_rect_visible(r) {
                ui.painter().rect_filled(r, 0.0, Color32::from_black_alpha(90));
                crate::newsfeed::cover_image(ui, r, &crate::richtext::ugc_small(c.image.split('?').next().unwrap_or(""), 512));
                if matches!(c.kind, Kind::Video | Kind::Broadcast) {
                    let b = egui::Rect::from_center_size(r.center(), egui::vec2(46.0, 46.0));
                    ui.painter().circle_filled(b.center(), 23.0, Color32::from_black_alpha(170));
                    theme::icon_play(ui.painter(), b.shrink(13.0), Color32::WHITE);
                }
                // The kind over the picture, as in Steam.
                if !c.label.is_empty() {
                    let g = ui.painter().layout_no_wrap(c.label.clone(), egui::FontId::proportional(11.0), theme::TEXT);
                    let t = egui::Rect::from_min_size(r.min, g.size() + egui::vec2(12.0, 6.0));
                    ui.painter().rect_filled(t, 0.0, Color32::from_black_alpha(170));
                    ui.painter().galley(t.min + egui::vec2(6.0, 3.0), g, theme::TEXT);
                }
                if resp.hovered() {
                    ui.painter().rect_stroke(r.shrink(0.5), 0.0, egui::Stroke::new(1.0_f32, theme::LINK));
                }
            }
            clicked |= resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked();
            ui.add_space(7.0);
            let name_line = ui.fonts(|f| f.row_height(&egui::FontId::proportional(13.0)));
            if !c.title.is_empty() {
                padded(ui, &mut |ui| {
                    ui.add(egui::Label::new(egui::RichText::new(crate::richtext::fix(ui, &c.title)).size(13.0).color(Color32::WHITE)).truncate());
                });
                ui.add_space(4.0);
            } else if even {
                ui.add_space(name_line + 4.0);
            }
        }
        Kind::Guide | Kind::Topic | Kind::News => {
            ui.add_space(9.0);
            padded(ui, &mut |ui| {
                let label = match c.kind {
                    Kind::Topic => tr!("Обсуждение", "Discussion"),
                    Kind::News => tr!("Новость", "News"),
                    _ => c.label.as_str(),
                };
                ui.label(egui::RichText::new(label).size(11.0).color(theme::WEAK));
                ui.add_space(5.0);
                ui.horizontal_top(|ui| {
                    if !c.image.is_empty() {
                        let (r, _) = ui.allocate_exact_size(egui::vec2(56.0, 56.0), egui::Sense::hover());
                        if ui.is_rect_visible(r) {
                            egui::Image::new(c.image.as_str()).paint_quiet(ui, r);
                        }
                    }
                    ui.add(egui::Label::new(egui::RichText::new(crate::richtext::fix(ui, &c.title)).font(theme::semibold(14.0)).color(Color32::WHITE)).wrap());
                });
                ui.add_space(5.0);
                ui.add(egui::Label::new(egui::RichText::new(crate::richtext::fix(ui, &crate::util::excerpt(&c.text, 320))).size(12.5).color(theme::TEXT2)).wrap());
                ui.add_space(8.0);
            });
        }
        Kind::Review => {
            ui.add_space(8.0);
            padded(ui, &mut |ui| {
                if !c.note.is_empty() {
                    ui.add(egui::Label::new(egui::RichText::new(&c.note).size(11.0).color(theme::WEAK)).wrap());
                    ui.add_space(4.0);
                }
                let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 38.0), egui::Sense::hover());
                let color = if c.positive { theme::LINK } else { theme::ERROR };
                ui.painter().rect_filled(r, 2.0, Color32::from_black_alpha(80));
                let t = egui::Rect::from_min_size(r.min, egui::vec2(38.0, 38.0));
                ui.painter().rect_filled(t, 2.0, color.gamma_multiply(0.25));
                icon_thumb(ui.painter(), t.shrink(10.0), color, c.positive);
                ui.painter().text(egui::pos2(t.right() + 9.0, r.top() + 5.0), egui::Align2::LEFT_TOP, &c.label, theme::semibold(13.5), Color32::WHITE);
                ui.painter().text(egui::pos2(t.right() + 9.0, r.bottom() - 4.0), egui::Align2::LEFT_BOTTOM, &c.hours, egui::FontId::proportional(11.0), theme::WEAK);
                ui.add_space(7.0);
                let t = crate::util::excerpt(&c.text, 420);
                ui.add(egui::Label::new(egui::RichText::new(crate::richtext::fix(ui, &t)).size(12.5).color(theme::TEXT)).wrap());
                ui.add_space(8.0);
            });
        }
    }
    // The body of a text card is clickable as a whole.
    if !matches!(c.kind, Kind::Picture | Kind::Video | Kind::Workshop | Kind::Broadcast) {
        let r = egui::Rect::from_min_max(start, egui::pos2(start.x + w, ui.cursor().min.y));
        let resp = ui.interact(r, ui.id().with("body"), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        clicked |= resp.clicked();
    }
    // The bottom: the author or the game, likes and comments.
    let (r, _) = ui.allocate_exact_size(egui::vec2(w, 40.0), egui::Sense::hover());
    ui.painter().rect_filled(r, 0.0, Color32::from_black_alpha(55));
    ui.allocate_new_ui(egui::UiBuilder::new().max_rect(r.shrink2(egui::vec2(pad, 4.0))).layout(egui::Layout::right_to_left(egui::Align::Center)), |ui| {
        ui.spacing_mut().item_spacing.x = 5.0;
        // Right to left: the comments stand at the edge.
        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center).with_main_align(egui::Align::Max), |_| {});
        let n = [c.likes, c.comments].iter().filter(|n| **n > 0).map(|n| 24.0 + 7.0 * crate::store::group_digits(*n as u64).len() as f32).sum::<f32>();
        let right = egui::Rect::from_min_max(egui::pos2(ui.max_rect().right() - n, ui.max_rect().top()), ui.max_rect().max);
        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(right).layout(egui::Layout::left_to_right(egui::Align::Center)), |ui| counts(ui, c));
        let left = egui::Rect::from_min_max(ui.max_rect().min, egui::pos2(right.left() - 6.0, ui.max_rect().bottom()));
        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(left).layout(egui::Layout::left_to_right(egui::Align::Center)), |ui| {
            let link = |ui: &mut egui::Ui, t: &str, color: Color32| ui.add(egui::Label::new(egui::RichText::new(crate::richtext::fix(ui, t)).size(12.5).color(color)).truncate().sense(egui::Sense::click())).on_hover_cursor(egui::CursorIcon::PointingHand);
            if !c.author.is_empty() {
                if !c.avatar.is_empty() {
                    let (a, _) = ui.allocate_exact_size(egui::vec2(28.0, 28.0), egui::Sense::hover());
                    if ui.is_rect_visible(a) {
                        egui::Image::new(c.avatar.as_str()).rounding(2.0).paint_quiet(ui, a);
                    }
                }
                if link(ui, &c.author, theme::TEXT).clicked() && c.author_id != 0 {
                    ask(UiReq::PersonPage(c.author_id, None));
                }
            } else if let Some((id, name)) = c.app.as_ref().filter(|a| home && !a.1.is_empty()) {
                if link(ui, name, theme::LIGHT_BLUE).clicked() {
                    ask(UiReq::Link(format!("https://steamcommunity.com/app/{id}")));
                }
            }
        });
    });
    let r = egui::Rect::from_min_max(start, egui::pos2(start.x + w, ui.cursor().min.y));
    let hovered = ui.rect_contains_pointer(r);
    ui.painter().set(back, egui::Shape::rect_filled(r, 2.0, theme::CARD()));
    if hovered {
        ui.painter().rect_stroke(r, 2.0, egui::Stroke::new(1.0_f32, theme::BUTTON_HOVER()));
    }
    clicked
}

/// The mosaic: each next card goes to the shortest column. Returns true when more is wanted
/// (the end of the feed is near).
pub fn mosaic(ui: &mut egui::Ui, feed: &Feed) -> bool {
    let home = feed.key.app == 0;
    // Screenshots, videos and broadcasts are of one shape; artwork keeps its own.
    let even = matches!(feed.key.sub, 2 | 3 | LIVE);
    let gap = 12.0;
    let w = ui.available_width();
    let cols = ((w + gap) / (250.0 + gap)).floor().clamp(1.0, 6.0) as usize;
    let cw = (w + gap) / cols as f32 - gap;
    let origin = ui.cursor().min;
    let mut y = vec![0.0f32; cols];
    for (i, c) in feed.cards.iter().enumerate() {
        let col = (0..cols).min_by(|a, b| y[*a].total_cmp(&y[*b])).unwrap_or(0);
        let rect = egui::Rect::from_min_size(origin + egui::vec2(col as f32 * (cw + gap), y[col]), egui::vec2(cw, 10.0));
        let mut child = ui.new_child(egui::UiBuilder::new().id_salt(("hub_card", i)).max_rect(rect).layout(egui::Layout::top_down(egui::Align::Min)));
        child.set_width(cw);
        if card(&mut child, c, home, even) {
            open_card(ui.ctx(), feed, c);
        }
        y[col] = child.min_rect().bottom() - origin.y + gap;
    }
    let h = y.iter().cloned().fold(0.0, f32::max);
    ui.allocate_rect(egui::Rect::from_min_size(origin, egui::vec2(w, h)), egui::Sense::hover());
    !feed.next.is_empty() && !feed.busy && feed.error.is_none() && ui.clip_rect().bottom() + 700.0 > origin.y + h
}

pub fn open_card(ctx: &egui::Context, feed: &Feed, c: &Card) {
    match c.kind {
        Kind::Review => crate::reviewpage::open(&c.url),
        Kind::Picture => {
            let pics: Vec<&Card> = feed.cards.iter().filter(|c| c.kind == Kind::Picture).collect();
            let at = pics.iter().position(|p| p.id == c.id).unwrap_or(0);
            let pic = |c: &&Card| crate::viewer::Pic {
                url: c.image.split('?').next().unwrap_or("").to_string(),
                caption: c.title.clone(),
                file: Some((c.author_id, c.id)).filter(|f| f.0 != 0 && f.1 != 0),
                author: c.author.clone(),
                avatar: c.avatar.clone(),
                likes: c.likes,
                ..Default::default()
            };
            crate::viewer::open_pics(ctx, pics.iter().map(pic).collect(), at);
        }
        Kind::Video => {
            // The videos are on YouTube.
            if let Some(v) = between(&c.image, "/vi/", "/") {
                crate::util::open_url(ctx, format!("https://www.youtube.com/watch?v={}", crate::util::urlencode(v)));
            }
        }
        _ => ask(UiReq::Link(c.url.clone())),
    }
}

/// "Community Content" of the library page: equal small tiles in a few rows, up to seven side by side.
pub fn tiles(ui: &mut egui::Ui, feed: &Feed) {
    let (gap, full) = (8.0, ui.available_width());
    let cols = (((full + gap) / (140.0 + gap)).floor() as usize).clamp(2, 7);
    let w = ((full + gap) / cols as f32 - gap).floor();
    let size = egui::vec2(w, (w * 0.82).round());
    let n = (feed.cards.len() / cols).clamp(1, 3) * cols;
    let list: Vec<&Card> = feed.cards.iter().take(n).collect();
    for row in list.chunks(cols) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for c in row {
                let (r, resp) = ui.allocate_exact_size(size, egui::Sense::click());
                if !ui.is_rect_visible(r) {
                    continue;
                }
                let p = ui.painter_at(r);
                p.rect_filled(r, 2.0, theme::CARD());
                let text = if c.title.is_empty() { &c.text } else { &c.title };
                if c.image.is_empty() {
                    let mut j = egui::text::LayoutJob::simple(crate::richtext::fix(ui, if c.text.is_empty() { &c.title } else { &c.text }), egui::FontId::proportional(11.5), theme::TEXT2, w - 16.0);
                    j.wrap.max_rows = ((size.y - 40.0) / 15.0).max(1.0) as usize;
                    p.galley(r.min + egui::vec2(8.0, 10.0), p.layout_job(j), theme::TEXT2);
                } else {
                    crate::newsfeed::cover_image(ui, r, &c.image);
                }
                // The kind on a dark strip at the bottom, the whole name under the mouse.
                let strip = egui::Rect::from_min_max(egui::pos2(r.left(), r.bottom() - 22.0), r.max);
                p.rect_filled(strip, 0.0, egui::Color32::from_black_alpha(170));
                let g = theme::fit_line(ui, if text.trim().is_empty() || c.image.is_empty() { &c.label } else { text }, egui::FontId::proportional(11.5), theme::TEXT, w - 12.0);
                p.galley(egui::pos2(strip.left() + 6.0, strip.center().y - g.size().y / 2.0), g, theme::TEXT);
                if resp.hovered() {
                    p.rect_stroke(r.shrink(1.0), 2.0, egui::Stroke::new(2.0_f32, theme::ACCENT()));
                }
                let tip = if c.author.is_empty() { c.label.clone() } else { format!("{} · {}", c.label, c.author) };
                if resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tip).clicked() {
                    open_card(ui.ctx(), feed, c);
                }
            }
        });
        ui.add_space(gap - 4.0);
    }
}

impl LauncherApp {
    pub(crate) fn open_hub(&mut self) {
        self.close_extras(crate::View::Hub);
        self.view = crate::View::Hub;
    }

    /// Ask for the feed when it is not the one shown; true - it is ready to draw.
    pub(crate) fn hub_feed(&mut self, ui: &mut egui::Ui, net: &NetState, key: Key) {
        if net.hub.key != key && net.account.is_some() {
            // Asked once: the answer (or the mark of the request) comes with this key.
            let mut s = self.net.locked();
            if s.hub.key != key {
                s.hub = Arc::new(Feed { key: key.clone(), busy: true, ..Default::default() });
                drop(s);
                let _ = self.tx.send(Cmd::Hub { key, more: false });
            }
            crate::spin::spinner(ui);
            return;
        }
        let f = &net.hub;
        if f.cards.is_empty() {
            match (&f.error, f.busy) {
                (Some(e), _) => theme::empty(ui, theme::icon_picture, tr!("Не удалось загрузить", "Could not load"), e),
                (None, true) => {
                    crate::spin::spinner(ui);
                }
                _ => theme::empty(ui, theme::icon_picture, tr!("Здесь пока пусто", "Nothing here yet"), tr!("Попробуйте другой раздел или порядок.", "Try another section or order.")),
            }
            return;
        }
        if mosaic(ui, f) {
            let mut s = self.net.locked();
            if s.hub.key == key && !s.hub.busy {
                Arc::make_mut(&mut s.hub).busy = true;
                drop(s);
                let _ = self.tx.send(Cmd::Hub { key, more: true });
            }
        }
        if f.busy {
            ui.vertical_centered(crate::spin::spinner);
        }
        ui.add_space(16.0);
    }

    pub(crate) fn hub_contents(&mut self, ui: &mut egui::Ui, net: &NetState) {
        if !self.hub_ui.home_asked && net.account.is_some() {
            self.hub_ui.home_asked = true;
            let _ = self.tx.send(Cmd::HubPopular);
        }
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            theme::centered(ui, 1240.0, |ui| {
                theme::page_head(ui, None, tr!("Активность сообщества", "Community activity"), |_| {});
                ui.label(egui::RichText::new(tr!("Работы и обсуждения игроков и разработчиков всех игр Steam.", "Community and official content for all games on Steam.")).size(12.5).color(theme::WEAK));
                ui.add_space(10.0);
                self.hub_shortcuts(ui, net, crate::community::FEED + 1);
                ui.add_space(14.0);
                ui.horizontal_wrapped(|ui| {
                    for (n, name) in sections() {
                        theme::tab_value(ui, &mut self.hub_ui.sub, n, name);
                    }
                    ui.add_space(8.0);
                    order_box(ui, &mut self.hub_ui.order);
                    if self.hub_ui.sub == 10 {
                        lang_box(ui, &mut self.hub_ui.lang);
                    }
                });
                ui.add_space(8.0);
                let key = Key { app: 0, sub: self.hub_ui.sub, order: self.hub_ui.order, lang: if self.hub_ui.sub == 10 { self.hub_ui.lang } else { "" } };
                self.hub_feed(ui, net, key);
            });
        });
    }

    /// Search and hubs: found ones, or the games played last and the popular ones. A hub opens on `tab`.
    pub(crate) fn hub_shortcuts(&mut self, ui: &mut egui::Ui, net: &NetState, tab: u8) {
        let q = self.hub_ui.query.trim().to_string();
        let workshop = tab == crate::community::WORKSHOP;
        ui.horizontal(|ui| {
            let hint = if workshop { tr!("Найти мастерскую игры", "Find a game's workshop") } else { tr!("Найти центр сообщества игры", "Find a game's hub") };
            let e = theme::search_field(ui, &mut self.hub_ui.query, hint, 300.0);
            if (e.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))) && !q.is_empty() {
                self.hub_ui.asked = q.clone();
                let _ = self.tx.send(Cmd::HubFind(q.clone()));
            }
            if !workshop && theme::text_link(ui, tr!("Найти людей", "Find people")).clicked() {
                self.open_add_friend();
            }
        });
        ui.add_space(10.0);
        let found = !q.is_empty() && self.hub_ui.asked == q;
        // Recent games may have no Workshop: that page lists own workshops itself.
        if workshop && !found {
            return;
        }
        let list: Vec<Shortcut> = if found {
            match &net.hub_found {
                Some((asked, l)) if *asked == q => l.clone(),
                _ => {
                    crate::spin::spinner(ui);
                    return;
                }
            }
        } else {
            let mut last: Vec<(u32, u64)> = self.last_played.iter().filter(|(id, t)| **t > 0 && **id < crate::custom::BASE).map(|(id, t)| (*id, *t)).collect();
            last.sort_by_key(|l| std::cmp::Reverse(l.1));
            let rows = self.row_map(net);
            let mut l: Vec<Shortcut> = last.into_iter().filter_map(|(id, _)| Some((id, rows.get(&id)?.name.clone(), String::new(), tr!("вы играли недавно", "played recently").to_string()))).take(4).collect();
            for p in &net.hub_popular {
                if !l.iter().any(|x| x.0 == p.0) {
                    l.push(p.clone());
                }
            }
            l
        };
        theme::caps_title(ui, if workshop { tr!("Найденные игры", "Games found") } else if found { tr!("Найденные центры", "Hubs found") } else { tr!("Центры сообщества", "Community hubs") }, None);
        ui.add_space(4.0);
        if list.is_empty() && found {
            ui.label(egui::RichText::new(tr!("Ничего не найдено.", "Nothing found.")).color(theme::WEAK));
        }
        let gap = 8.0;
        let cols = ((ui.available_width() + gap) / (240.0 + gap)).floor().max(1.0) as usize;
        let w = (ui.available_width() + gap) / cols as f32 - gap;
        for line in list.chunks(cols).take(if found { 6 } else { 2 }) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for (id, name, _, info) in line {
                    let (r, resp) = ui.allocate_exact_size(egui::vec2(w, 48.0), egui::Sense::click());
                    ui.painter().rect_filled(r, 2.0, if resp.hovered() { theme::BUTTON() } else { theme::CARD() });
                    let pic = egui::Rect::from_min_size(r.min, egui::vec2(103.0, 48.0));
                    theme::game_pic(ui, pic, &format!("https://cdn.akamai.steamstatic.com/steam/apps/{id}/capsule_184x69.jpg"), name);
                    let line = |t: &str, f: egui::FontId, c: Color32| {
                        let mut j = egui::text::LayoutJob::simple_singleline(crate::richtext::fix(ui, t), f, c);
                        j.wrap = egui::text::TextWrapping::truncate_at_width(r.right() - pic.right() - 16.0);
                        ui.painter().layout_job(j)
                    };
                    let two = !info.is_empty();
                    ui.painter().galley(egui::pos2(pic.right() + 9.0, r.top() + if two { 6.0 } else { 15.0 }), line(name, theme::semibold(13.0), Color32::WHITE), Color32::WHITE);
                    if two {
                        ui.painter().galley(egui::pos2(pic.right() + 9.0, r.top() + 26.0), line(info, egui::FontId::proportional(11.0), theme::WEAK), theme::WEAK);
                    }
                    if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        if workshop {
                            self.open_workshop(*id, name.clone(), false);
                        } else {
                            self.open_community(*id, name.clone());
                            self.community_ui.tab = tab;
                        }
                    }
                }
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cards_of_every_kind() {
        let html = r##"
<div class="apphub_Card modalContentLink interactable ugc" data-modal-content-url="https://steamcommunity.com/sharedfiles/filedetails/?id=11" data-appid="70" data-publishedfileid="11">
 <div class="apphub_CardContentType">Half-Life: Source: Screenshot</div><img class="apphub_CardContentPreviewImage" src="https://images.steamusercontent.com/ugc/1/A/?imw=1024&amp;x=1" width="1000" height="500">
 <div class="apphub_CardRating rateUp withRateButtons"> 1,156 </div><div class="apphub_CardCommentCount">12</div><div class="apphub_CardContentTitle ellipsis">A &amp; B&nbsp;</div>
 <div class="apphub_friend_block_container"><a><div class="apphub_friend_block" data-miniprofile="5"><div class="appHubIconHolder"><img src="https://a/x.jpg"></div><div class="apphub_CardContentAuthorName online ellipsis"><a href="u">Name</a></div></div>
<div class="apphub_Card modalContentLink interactable" data-modal-content-url="https://steamcommunity.com/id/x/recommended/70/"><div class="apphub_UserReviewCardContent"><div class="found_helpful"> 5 people<br>1 funny <div>0</div></div>
 <img src="icon_thumbsUp.png"><div class="title">Recommended</div><div class="hours">2.1 hrs</div><div class="apphub_CardTextContent"><div class="date_posted">Posted: 1</div> Good<br>game </div></div><div class="UserReviewCardContent_Footer"></div>
 <div class="apphub_CardContentAppName"><a href="https://steamcommunity.com/app/70">Half-Life</a></div></div>
<div class="apphub_Card x" data-modal-content-url="https://evil.com/"></div>
<form id="MoreContentForm2" name="MoreContentForm2"><input type="hidden" name="p" value="2"><input type="hidden" name="l" value="english"></form>"##;
        let c = parse_cards(html);
        assert_eq!(c.len(), 2, "{c:?}");
        assert_eq!((c[0].kind, c[0].id, c[0].label.as_str(), c[0].title.as_str()), (Kind::Picture, 11, "Screenshot", "A & B"));
        assert_eq!((c[0].likes, c[0].comments, c[0].ratio), (1156, 12, 0.5));
        assert_eq!(c[0].app, Some((70, "Half-Life: Source".into())));
        assert_eq!((c[0].author.as_str(), c[0].author_id), ("Name", crate::social::STEAMID64_BASE + 5));
        assert_eq!((c[1].kind, c[1].positive, c[1].hours.as_str(), c[1].note.as_str()), (Kind::Review, true, "2.1 hrs", "5 people"));
        assert_eq!(c[1].text, "Good\ngame");
        assert_eq!(c[1].app, Some((70, "Half-Life".into())));
        assert_eq!(next_part(html), vec![("p".to_string(), "2".to_string())]);
        assert!(parse_cards("<html>").is_empty() && next_part("").is_empty());
    }

    #[test]
    fn kinds_take_turns() {
        let k = |kind| Card { kind, ..Default::default() };
        let m: Vec<Kind> = mix(vec![k(Kind::Video), k(Kind::Video), k(Kind::Guide), k(Kind::Guide), k(Kind::Review)]).iter().map(|c| c.kind).collect();
        assert_eq!(m, [Kind::Video, Kind::Guide, Kind::Review, Kind::Video, Kind::Guide]);
    }
}
