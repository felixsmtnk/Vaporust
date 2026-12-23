//! The whole profile: level, avatar frame and animated avatar, profile background, recent games,
//! groups. Web API IPlayerService (GetSteamLevel, GetProfileItemsEquipped), profile in XML (groups).
//! Comments are in comments.rs.


use crate::webapi;
use crate::theme::QuietImage;
use steam::steam_client::SteamClient;
use eframe::egui;

#[derive(Clone, Debug, Default)]
pub struct Group {
    pub name: String,
    pub url: String,
    pub members: u64,
    pub avatar: String,
    pub primary: bool,
}

#[derive(Clone, Debug, Default)]
pub struct ProfileExtra {
    pub level: Option<u32>,
    pub frame: Option<String>,
    pub animated_avatar: Option<String>,
    pub background: Option<String>,
    /// The same background as a video (MP4), if it moves.
    pub background_movie: Option<String>,
    pub groups: Vec<Group>,
    pub showcases: Vec<Showcase>,
    /// Profile right column counters: (caption, number, link) - badges, games, screenshots...
    pub counts: Vec<(String, String, String)>,
    /// What is visible only on the profile page: 3 recent games, badges, friends...
    pub page: PageInfo,
}

pub const ITEMS_CDN: &str = "https://shared.fastly.steamstatic.com/community_assets/images/";

fn item_url(v: &serde_json::Value, key: &str) -> Option<String> {
    let p = v.get(key)?.as_str()?;
    if p.is_empty() {
        return None;
    }
    Some(if p.starts_with("http") { p.to_string() } else { format!("{ITEMS_CDN}{p}") })
}

use crate::util::between;

fn cdata(s: &str) -> String {
    s.trim().trim_start_matches("<![CDATA[").trim_end_matches("]]>").trim().to_string()
}

/// Groups from the XML profile.
pub fn parse_groups(xml: &str) -> Vec<Group> {
    xml.split("<group ")
        .skip(1)
        .filter_map(|g| {
            let name = cdata(between(g, "<groupName>", "</groupName>")?);
            let url = cdata(between(g, "<groupURL>", "</groupURL>").unwrap_or(""));
            let members = between(g, "<memberCount>", "</memberCount>").and_then(|m| m.trim().parse().ok()).unwrap_or(0);
            let avatar = between(g, "<avatarMedium>", "</avatarMedium>").map(cdata).unwrap_or_default();
            let primary = g.starts_with("isPrimary=\"1\"");
            Some(Group { avatar, primary, url: if url.is_empty() { String::new() } else { format!("https://steamcommunity.com/groups/{url}") }, name, members })
        })
        .collect()
}

/// How a showcase is drawn, by its Steam markup.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Kind {
    /// One game with hours and achievements.
    Favorite,
    /// A grid of wide game pictures.
    Games,
    /// Inventory items in coloured frames.
    Items,
    /// One large picture and a column of small ones (screenshots, artwork).
    Art,
    /// Awards with counters.
    Awards,
    #[default]
    Other,
}

/// A picture of a showcase.
#[derive(Clone, Debug, Default)]
pub struct Pic {
    pub url: String,
    pub href: Option<String>,
    /// "Achievements: 13", the number of awards.
    pub caption: String,
    /// Frame of an item (its rarity).
    pub color: Option<[u8; 3]>,
}

/// Achievements of one game, as on the profile page: the line, the bar and the last pictures.
#[derive(Clone, Debug, Default)]
pub struct Progress {
    pub text: String,
    pub rare: String,
    pub done: u32,
    pub total: u32,
    /// (picture, name).
    pub icons: Vec<(String, String)>,
    /// "+13" after the pictures.
    pub more: String,
}

pub fn parse_progress(b: &str) -> Option<Progress> {
    let head = between(b, "game_info_achievement_summary\">", "</span>")?;
    let rare = between(b, "num_rare\">", "</span>").map(strip_tags).unwrap_or_default();
    let mut text = strip_tags(head);
    // The rare ones may stand inside the same line: they are shown apart.
    if let Some(i) = text.find(rare.as_str()).filter(|i| *i > 0 && !rare.is_empty()) {
        text = text[..i].trim().to_string();
    }
    let nums: Vec<u32> = text.split(|c: char| !c.is_ascii_digit()).filter_map(|n| n.parse().ok()).collect();
    let (done, total) = (*nums.first()?, *nums.get(1)?);
    // The rest of the page after this game is not its own.
    let icons = b
        .split("class=\"game_info_achievement\"")
        .skip(1)
        .take(6)
        .filter_map(|i| Some((between(i, "src=\"", "\"")?.to_string(), between(i, "data-tooltip-text=\"", "\"").map(crate::util::html_unescape).unwrap_or_default())))
        .collect();
    let more = between(b, "plus_more\"", "</div>").and_then(|m| m.rsplit_once('>')).map(|m| m.1.trim().to_string()).unwrap_or_default();
    Some(Progress { rare, text, done, total, icons, more })
}

/// Profile showcase: title, pictures and text.
#[derive(Clone, Debug, Default)]
pub struct Showcase {
    pub title: String,
    pub kind: Kind,
    pub images: Vec<Pic>,
    /// Showcase stats, as in Steam: a large number and a caption (2 456 / Hours played).
    pub stats: Vec<(String, String)>,
    /// Text by lines (HTML blocks are separate lines).
    pub text: String,
    pub progress: Option<Progress>,
    /// The game of "Favorite game".
    pub game: String,
}

fn attr(tag: &str, name: &str) -> Option<String> {
    let v = between(tag, &format!("{name}=\""), "\"")?;
    Some(v.replace("&amp;", "&"))
}

/// Showcases from the profile page (profile_customization blocks).
pub fn parse_showcases(html: &str) -> Vec<Showcase> {
    let Some(area) = html.split("class=\"profile_customization_area\"").nth(1) else { return Vec::new() };
    // The showcase area ends before the comments block / right column.
    let area = area.split("profile_comment_area").next().unwrap_or(area);
    let area = area.split("profile_rightcol").next().unwrap_or(area);
    // Showcase starts: "<div class="profile_customization"" and "... profile_customization myart""
    // (but not "profile_customization_header" and the like inside a showcase).
    let starts: Vec<usize> = area
        .match_indices("class=\"profile_customization")
        .map(|(i, _)| i)
        .filter(|&i| {
            let next = area.as_bytes().get(i + "class=\"profile_customization".len()).copied();
            next == Some(b'"') || next == Some(b' ')
        })
        .collect();
    let blocks: Vec<&str> =
        starts.iter().enumerate().map(|(n, &s)| &area[s..starts.get(n + 1).copied().unwrap_or(area.len())]).collect();
    blocks
        .into_iter()
        .filter(|b| !b.contains("customization_edit") && !b.contains("recent_game"))
        .filter_map(|b| {
            // The class may carry more words ("... ellipsis" of a custom text).
            let title = between(b, "profile_customization_header", "<").and_then(|t| t.split_once('>')).map(|t| decode(t.1)).unwrap_or_default();
            let kind = if b.contains("favoritegame_showcase") {
                Kind::Favorite
            } else if b.contains("gamecollector") || b.contains("completionist") {
                Kind::Games
            } else if b.contains("item_showcase") {
                Kind::Items
            } else if b.contains("awards_showcase") {
                Kind::Awards
            } else if b.contains("screenshot_showcase") {
                Kind::Art
            } else {
                Kind::Other
            };
            let mut images = Vec::new();
            let mut pos = 0;
            while let Some(i) = b[pos..].find("<img") {
                let at = pos + i;
                let tag_end = b[at..].find('>').map(|e| at + e).unwrap_or(b.len());
                let tag = &b[at..tag_end];
                pos = tag_end;
                let Some(src) = attr(tag, "src").filter(|s| s.starts_with("http")) else { continue };
                // Steam UI icons and placeholders are not needed.
                if src.contains("trans.gif") || (src.contains("/public/images/") && !src.contains("/loyalty/")) || src.contains("/public/shared/images/") {
                    continue;
                }
                let before = &b[..at];
                let open = before.rfind("<a ");
                let close = before.rfind("</a>");
                let href = match (open, close) {
                    (Some(o), c) if c.is_none_or(|c| c < o) => {
                        let a_end = before[o..].find('>').map(|e| o + e).unwrap_or(before.len());
                        attr(&before[o..a_end], "href")
                    }
                    _ => None,
                };
                if src.contains("/community_assets/images/apps/") && matches!(kind, Kind::Favorite | Kind::Games) {
                    continue; // pictures of achievements: they are in the progress
                }
                let after = &b[tag_end..b[tag_end..].find("<img").map_or(b.len(), |e| tag_end + e)];
                let caption = match kind {
                    Kind::Awards => between(after, "showcase_award_count\">", "<").map(decode).unwrap_or_default(),
                    Kind::Games => between(after, "num_achievements\">", "<").map(decode).unwrap_or_default(),
                    Kind::Art => between(after, "screenshot_showcase_itemname\">", "<").map(decode).unwrap_or_default(),
                    _ => String::new(),
                };
                let color = (kind == Kind::Items)
                    .then(|| before.rfind("border-color: #").and_then(|i| u32::from_str_radix(before.get(i + 15..i + 21)?, 16).ok()))
                    .flatten()
                    .map(|c| [(c >> 16) as u8, (c >> 8) as u8, c as u8]);
                // Items may repeat (several equal ones on show), everything else is listed once.
                if images.len() < 24 && (kind == Kind::Items || !images.iter().any(|p: &Pic| p.url == src)) {
                    images.push(Pic { url: src, href, caption, color });
                }
            }
            let body = b.split("<script").next().unwrap_or(b);
            let body = body.split_once("profile_customization_block").map(|x| x.1).unwrap_or(body);
            // The body starts inside the block tag (class="profile_customization_block">) - from its end.
            let body = body.split_once('>').map_or(body, |x| x.1);
            // Achievements are shown apart, not as lines of text.
            let progress = parse_progress(body);
            let game = between(body, "showcase_item_detail_title\">", "</a>").map(strip_tags).unwrap_or_default();
            let body = body.split("class=\"game_info_stats\"").next().unwrap_or(body);
            let (stats, mut text) = stats_and_lines(body);
            if matches!(kind, Kind::Favorite | Kind::Games | Kind::Items | Kind::Art | Kind::Awards) {
                text.clear();
            }
            let text = if text.chars().count() > 400 { format!("{}...", text.chars().take(400).collect::<String>()) } else { text };
            (!images.is_empty() || !text.is_empty() || !stats.is_empty()).then(|| Showcase { title: if title.is_empty() { tr!("Витрина", "Showcase").into() } else { title }, kind, images, stats, text, progress, game })
        })
        .collect()
}

/// A piece of HTML: text or a tag (lowercase name, whether closing, class attribute).
enum Piece {
    Text(String),
    Tag { name: String, close: bool, class: String },
}

/// Parse HTML into text and tags respecting quotes in attributes (Steam tooltips have
/// "<br>" and ">" inside attributes), without comments and script/style contents.
fn pieces(html: &str) -> Vec<Piece> {
    let mut out = Vec::new();
    let b = html.as_bytes();
    let mut i = 0;
    let mut text = String::new();
    let flush = |text: &mut String, out: &mut Vec<Piece>| {
        if !text.is_empty() {
            out.push(Piece::Text(std::mem::take(text)));
        }
    };
    while i < b.len() {
        if b[i] != b'<' {
            let next = html[i..].find('<').map_or(html.len(), |n| i + n);
            text.push_str(&html[i..next]);
            i = next;
            continue;
        }
        if html[i..].starts_with("<!--") {
            i = html[i..].find("-->").map_or(html.len(), |e| i + e + 3);
            continue;
        }
        // End of the tag - the first ">" outside quotes.
        let mut j = i + 1;
        let mut quote: Option<u8> = None;
        while j < b.len() {
            match (quote, b[j]) {
                (None, b'"') | (None, b'\'') => quote = Some(b[j]),
                (Some(q), c) if c == q => quote = None,
                (None, b'>') => break,
                _ => {}
            }
            j += 1;
        }
        let inner = &html[i + 1..j.min(html.len())];
        i = (j + 1).min(html.len());
        let close = inner.starts_with('/');
        let name: String = inner
            .trim_start_matches('/')
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric())
            .collect::<String>()
            .to_ascii_lowercase();
        if name.is_empty() {
            continue;
        }
        flush(&mut text, &mut out);
        if !close && (name == "script" || name == "style") {
            let end = format!("</{name}");
            i = html[i..].find(&end).map_or(html.len(), |e| i + e);
            continue;
        }
        let class = between(inner, "class=\"", "\"").unwrap_or("").to_string();
        out.push(Piece::Tag { name, close, class });
    }
    flush(&mut text, &mut out);
    out
}

/// Tags without a closing pair.
fn void_tag(name: &str) -> bool {
    matches!(name, "br" | "img" | "input" | "meta" | "hr" | "source" | "link" | "wbr")
}

/// Showcase stats ("showcase_stat": value + label; both div and an "a" link occur) and the text
/// of the rest by lines (blocks are separate lines, empty ones and repeats are removed).
fn stats_and_lines(html: &str) -> (Vec<(String, String)>, String) {
    let ps = pieces(html);
    let mut stats: Vec<(String, String)> = Vec::new();
    let mut lines: Vec<String> = Vec::new();
    let mut line = String::new();
    // Open elements: (name, class).
    let mut stack: Vec<(String, String)> = Vec::new();
    let has = |class: &str, token: &str| class.split_whitespace().any(|c| c == token);
    let push_line = |line: &mut String, lines: &mut Vec<String>| {
        let t = decode(&line.split_whitespace().collect::<Vec<_>>().join(" "));
        line.clear();
        if !t.is_empty() && t != "-->" && lines.last() != Some(&t) {
            lines.push(t);
        }
    };
    for p in ps {
        match p {
            Piece::Tag { name, close: false, class } => {
                if name == "br" {
                    push_line(&mut line, &mut lines);
                }
                if has(&class, "showcase_stat") {
                    push_line(&mut line, &mut lines);
                    stats.push((String::new(), String::new()));
                }
                if !void_tag(&name) {
                    stack.push((name, class));
                }
            }
            Piece::Tag { name, close: true, .. } => {
                if let Some(pos) = stack.iter().rposition(|(n, _)| *n == name) {
                    stack.truncate(pos);
                }
                if matches!(name.as_str(), "div" | "p" | "li" | "tr" | "h1" | "h2" | "h3" | "h4") {
                    push_line(&mut line, &mut lines);
                }
            }
            Piece::Text(t) => {
                let in_stat = stack.iter().any(|(_, c)| has(c, "showcase_stat"));
                if in_stat {
                    let t = decode(&t.split_whitespace().collect::<Vec<_>>().join(" "));
                    if let Some(s) = stats.last_mut() {
                        if stack.iter().any(|(_, c)| has(c, "value")) {
                            s.0.push_str(&t);
                        } else if stack.iter().any(|(_, c)| has(c, "label")) {
                            s.1.push_str(&t);
                        }
                    }
                } else {
                    line.push(' ');
                    line.push_str(&t);
                }
            }
        }
    }
    push_line(&mut line, &mut lines);
    stats.retain(|(v, l)| !v.trim().is_empty() || !l.trim().is_empty());
    for s in &mut stats {
        s.0 = s.0.trim().to_string();
        s.1 = s.1.trim().to_string();
    }
    (stats, lines.join("\n"))
}

/// HTML entities in text.
fn decode(t: &str) -> String {
    crate::util::html_unescape(t).trim().to_string()
}

pub async fn load(client: &SteamClient, id: u64) -> Result<ProfileExtra, String> {
    let sid = id.to_string();
    let mut x = ProfileExtra::default();
    if let Ok(v) = webapi::get(client, "IPlayerService/GetSteamLevel/v1", &[("steamid", sid.clone())]).await {
        x.level = v.get("player_level").and_then(|l| l.as_u64()).map(|l| l as u32);
    }
    if let Ok(v) = webapi::get(client, "IPlayerService/GetProfileItemsEquipped/v1", &[("steamid", sid.clone())]).await {
        x.frame = item_url(&v["avatar_frame"], "image_small");
        x.animated_avatar = item_url(&v["animated_avatar"], "image_small");
        x.background = item_url(&v["profile_background"], "image_large");
        x.background_movie = item_url(&v["profile_background"], "movie_mp4_small").or_else(|| item_url(&v["profile_background"], "movie_mp4"));
    }
    // Recent games come from the profile page itself (page.recent): no separate request.
    let web = webapi::web_session(client).await?;
    if let Ok(xml) = web.get_text(&format!("https://steamcommunity.com/profiles/{id}/?xml=1")).await {
        x.groups = parse_groups(&xml);
    }
    if let Ok(html) = web.get_text(&format!("https://steamcommunity.com/profiles/{id}/?l={lang}", lang = crate::lang::steam())).await {
        x.showcases = parse_showcases(&html);
        x.counts = parse_counts(&html);
        x.page = parse_page(&html);
    }
    Ok(x)
}

pub fn level_badge(ui: &mut egui::Ui, level: u32) {
    level_badge_sized(ui, level, 34.0);
}

/// Level of a given size (small in the friend list). Color by tens, as in Steam.
pub fn level_badge_sized(ui: &mut egui::Ui, level: u32, size: f32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::hover());
    level_circle(ui, rect, level);
}

/// The same drawn in a given place.
pub fn level_circle(ui: &egui::Ui, rect: egui::Rect, level: u32) {
    let size = rect.width();
    let color = match level {
        0..=9 => egui::Color32::from_rgb(154, 154, 154),
        10..=19 => egui::Color32::from_rgb(196, 40, 40),
        20..=29 => egui::Color32::from_rgb(214, 115, 0),
        30..=39 => egui::Color32::from_rgb(201, 172, 0),
        40..=49 => egui::Color32::from_rgb(76, 165, 0),
        50..=59 => egui::Color32::from_rgb(30, 130, 200),
        60..=69 => egui::Color32::from_rgb(130, 70, 200),
        70..=79 => egui::Color32::from_rgb(200, 70, 170),
        80..=89 => egui::Color32::from_rgb(140, 50, 70),
        90..=99 => egui::Color32::from_rgb(160, 125, 80),
        _ => egui::Color32::from_rgb(220, 90, 140),
    };
    let r = size / 2.0 - 2.0;
    ui.painter().circle_stroke(rect.center(), r, egui::Stroke::new(if size > 30.0 { 2.5 } else { 1.8_f32 }, color));
    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, level.to_string(), egui::FontId::proportional(if size > 30.0 { 14.0 } else { 10.5 }), ui.visuals().strong_text_color());
}

/// Avatar with a frame (the Steam frame is about 22% wider than the avatar).
pub fn avatar_with_frame(ui: &mut egui::Ui, avatar: &str, frame: Option<&str>, size: f32) {
    let outer = size * 1.22;
    let (rect, _) = ui.allocate_exact_size(egui::vec2(outer, outer), egui::Sense::hover());
    let inner = egui::Rect::from_center_size(rect.center(), egui::vec2(size, size));
    if !crate::anim::paint(ui, avatar, inner) {
        egui::Image::new(crate::imgload::still(avatar)).paint_quiet(ui, inner);
    }
    crate::looks::frame_url(ui, inner, frame.unwrap_or_default());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_xml_and_comments() {
        let xml = r#"<groups><group isPrimary="1"><groupID64>1</groupID64><groupName><![CDATA[Тест группа]]></groupName><groupURL><![CDATA[testgroup]]></groupURL><memberCount>1234</memberCount></group></groups>"#;
        let g = parse_groups(xml);
        assert_eq!(g.len(), 1);
        assert_eq!(g[0].name, "Тест группа");
        assert_eq!(g[0].url, "https://steamcommunity.com/groups/testgroup");
        assert_eq!(g[0].members, 1234);
        let html = r#"<div class="commentthread_comment responsive_body_text" id="comment_1"><div class="commentthread_comment_avatar"><a href="u"><img src="https://a/x.jpg"></a></div>
        <a class="hoverunderline commentthread_author_link" href="https://steamcommunity.com/id/a" data-miniprofile="1"><bdi>Аня</bdi></a>
        <span class="commentthread_comment_timestamp" data-timestamp="1700000000">x</span>
        <div class="commentthread_comment_text" id="comment_content_1">Привет<br>мир</div></div>"#;
        let c = crate::comments::parse_comments(html);
        assert_eq!(c.len(), 1);
        assert_eq!((c[0].author.as_str(), c[0].time, c[0].avatar.as_str()), ("Аня", 1700000000, "https://a/x.jpg"));
        assert!(c[0].text.contains("Привет") && c[0].text.contains("мир"));
        // Avatar frame and animated avatar (as Steam returns them).
        let html = r#"<div class="commentthread_comment responsive_body_text" id="comment_2"><div class="commentthread_comment_avatar playerAvatar offline"><div class="profile_avatar_frame"><picture><source srcset="https://f/1.png"></source><img src="https://f/1.png"></picture></div><a href="u"><picture><source media="(prefers-reduced-motion: reduce)" srcset="https://a/still.jpg"></source><img srcset="https://a/anim.gif" ></picture></a></div><div class="author_name_group"><a class="hoverunderline commentthread_author_link" href="h"><bdi>Б</bdi></a></div><div class="commentthread_comment_text">т</div></div>"#;
        let c = crate::comments::parse_comments(html);
        assert_eq!((c[0].avatar.as_str(), c[0].frame.as_str()), ("https://a/still.jpg", "https://f/1.png"));
    }

    #[test]
    #[ignore]
    fn profile_extra_live() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let mut c = SteamClient::new();
            c.restore_session().await.unwrap();
            let me = c.steam_id().unwrap();
            let x = load(&c, me).await.unwrap();
            for u in [&x.animated_avatar, &x.frame, &x.background].into_iter().flatten() {
                let r = tokio::task::block_in_place(|| crate::http::get(u, 20 << 20, &|| true));
                println!("{u} -> {:?}", r.map(|(b, mime)| (mime, b.len())));
            }
            println!(
                "level {:?}, frame {}, animated avatar {}, background {}, groups {} (with avatars {})",
                x.level,
                x.frame.is_some(),
                x.animated_avatar.is_some(),
                x.background.is_some(),
                x.groups.len(),
                x.groups.iter().filter(|g| !g.avatar.is_empty()).count()
            );
        });
    }
}

#[cfg(test)]
mod showcase_tests {
    /// Parsing a saved friend profile page (VAPORUST_DUMP/profile_friend.html).
    #[test]
    #[ignore]
    fn showcases_dump() {
        let dir = std::env::var("VAPORUST_DUMP").unwrap();
        let html = std::fs::read_to_string(format!("{dir}/profile_friend.html")).unwrap();
        let v = super::parse_showcases(&html);
        for s in &v {
            println!("{} | images {} (with a link {}) | text {} chars", s.title, s.images.len(), s.images.iter().filter(|i| i.href.is_some()).count(), s.text.chars().count());
            if s.title == "Витрина" { println!("   {}", s.text.chars().take(160).collect::<String>()); }
        }
        assert!(v.len() >= 5);
    }
}

/// Profile right column counters (badges, games, inventory, screenshots, reviews, friends,
/// groups): (caption, number, link).
pub fn parse_counts(html: &str) -> Vec<(String, String, String)> {
    let mut out = Vec::new();
    // Only the counters themselves ("profile_count_link ellipsis"), not _total, _preview and the like.
    let key = "class=\"profile_count_link";
    let starts: Vec<usize> = html
        .match_indices(key)
        .map(|(i, _)| i)
        .filter(|&i| matches!(html.as_bytes().get(i + key.len()), Some(b' ' | b'"')))
        .collect();
    for i in starts {
        let b = &html[i..];
        let b = b.split("</a>").next().unwrap_or(b);
        let Some(label) = between(b, "count_link_label\">", "<") else { continue };
        let href = between(b, "href=\"", "\"").unwrap_or("").to_string();
        let total = between(b, "profile_count_link_total\">", "<").map(|t| t.replace("&nbsp;", "").trim().to_string()).unwrap_or_default();
        let label = crate::store::plain_text(label);
        if !label.is_empty() && !out.iter().any(|(l, _, _): &(String, String, String)| *l == label) {
            out.push((label, total, href));
        }
    }
    out
}

#[cfg(test)]
mod counts_live {
    /// Live test (read only): own profile counters.
    #[test]
    #[ignore]
    fn counts_live() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let mut c = super::SteamClient::new();
            c.restore_session().await.unwrap();
            let me = c.steam_id().unwrap();
            let x = super::load(&c, me).await.unwrap();
            println!("counters: {:?}", x.counts.iter().map(|(l, n, _)| format!("{l}={n}")).collect::<Vec<_>>());
        });
    }
}

#[cfg(test)]
mod counts_dump {
    #[test]
    #[ignore]
    fn counts_dump() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let mut c = super::SteamClient::new();
            c.restore_session().await.unwrap();
            let me = c.steam_id().unwrap();
            let web = super::webapi::web_session(&c).await.unwrap();
            let html = web.get_text(&format!("https://steamcommunity.com/profiles/{me}/?l=russian")).await.unwrap();
            let dir = std::env::var("VAPORUST_DUMP").unwrap();
            std::fs::write(format!("{dir}/profile_me.html"), html.replace(&me.to_string(), "ID")).unwrap();
            println!("saved {} bytes", html.len());
        });
    }
}

/// A recent game from the profile page (as Steam shows it: 3 of them).
#[derive(Clone, Debug, Default)]
pub struct PageGame {
    pub appid: u32,
    pub name: String,
    pub capsule: String,
    /// "519 ч. всего", "последний запуск 12 ноя".
    pub details: Vec<String>,
    pub progress: Option<Progress>,
    /// Badge of the game: picture, name, XP.
    pub badge: Option<(String, String, String)>,
}

/// A friend in the profile's right column.
#[derive(Clone, Debug, Default)]
pub struct PageFriend {
    pub steamid: u64,
    pub name: String,
    pub status: String,
    pub avatar: String,
    pub level: Option<u32>,
    pub online: bool,
    pub in_game: bool,
}

/// What exists only on the profile page (as Steam shows it).
#[derive(Clone, Debug, Default)]
pub struct PageInfo {
    pub recent: Vec<PageGame>,
    /// "2,9 ч. за последние 2 недели".
    pub recent_total: String,
    pub awards: Vec<String>,
    pub badges: Vec<String>,
    pub friends: Vec<PageFriend>,
    /// Favorite badge: image, name, XP.
    pub fav_badge: Option<(String, String, String)>,
    /// Status in the right column header ("В сети", "В игре") and the game.
    pub status: String,
    pub status_game: String,
    /// Colour theme of the profile ("Cosmic", "Midnight"...).
    pub theme: String,
    /// "1 VAC ban on record", days since it.
    pub bans: String,
}

/// Remove HTML tags and comments, collapse spaces.
pub fn strip_tags(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('<') {
        out.push_str(&rest[..i]);
        out.push(' ');
        let after = &rest[i..];
        let end = if after.starts_with("<!--") { after.find("-->").map(|e| e + 3) } else { after.find('>').map(|e| e + 1) };
        match end {
            Some(e) => rest = &after[e..],
            None => {
                rest = "";
                break;
            }
        }
    }
    out.push_str(rest);
    let t = out
        .replace("&nbsp;", " ")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&");
    t.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn parse_page(html: &str) -> PageInfo {
    let mut p = PageInfo::default();
    for b in html.split("class=\"recent_game\"").skip(1).take(3) {
        let b = b.split("class=\"recent_game\"").next().unwrap_or(b);
        let appid = between(b, "steamcommunity.com/app/", "\"").and_then(|a| a.trim_end_matches('/').parse().ok()).unwrap_or(0);
        let capsule = between(b, "class=\"game_capsule\" src=\"", "\"").unwrap_or("").to_string();
        let details = between(b, "game_info_details\">", "</div>")
            .map(|d| d.split("<br>").map(strip_tags).filter(|x| !x.is_empty()).collect())
            .unwrap_or_default();
        let name = between(b, "class=\"game_name\">", "</div>").map(strip_tags).unwrap_or_default();
        if appid != 0 || !name.is_empty() {
            let badge = b.split_once("class=\"game_info_badge_icon").map(|x| x.1).and_then(|g| {
                let text = |c: &str| between(g, c, "</div>").map(strip_tags).unwrap_or_default();
                Some((between(g, "src=\"", "\"")?.to_string(), text("class=\"name\">"), text("class=\"xp\">")))
            });
            p.recent.push(PageGame { appid, name, capsule, details, progress: parse_progress(b), badge });
        }
    }
    p.recent_total = between(html, "recentgame_recentplaytime\">", "</div>\n").map(strip_tags).or_else(|| between(html, "recentgame_recentplaytime\">", "</div> </div>").map(strip_tags)).unwrap_or_default();
    if p.recent_total.len() > 80 {
        p.recent_total.clear();
    }
    // Awards and badges - images under the counters.
    let mut pos = 0;
    while let Some(i) = html[pos..].find("class=\"award_icon") {
        let at = pos + i;
        let tag_start = html[..at].rfind("<img").unwrap_or(at);
        // The address may stand before the class or after it: the whole tag is looked at.
        let tag_end = html[at..].find('>').map_or(html.len(), |e| at + e);
        if let Some(src) = attr(&html[tag_start..tag_end], "src") {
            if !p.awards.contains(&src) && p.awards.len() < 6 {
                p.awards.push(src);
            }
        }
        pos = at + 10;
    }
    let mut pos = 0;
    while let Some(i) = html[pos..].find("class=\"badge_icon") {
        let at = pos + i;
        let tag_start = html[..at].rfind("<img").unwrap_or(at);
        let tag_end = html[at..].find('>').map_or(html.len(), |e| at + e);
        if let Some(src) = attr(&html[tag_start..tag_end], "src") {
            if !p.badges.contains(&src) && p.badges.len() < 6 {
                p.badges.push(src);
            }
        }
        pos = at + 10;
    }
    // Friends in the right column.
    for b in html.split("class=\"friendBlock persona").skip(1).take(8) {
        let state = b.split('"').next().unwrap_or("").trim().to_string();
        let account: u64 = between(b, "data-miniprofile=\"", "\"").and_then(|a| a.parse().ok()).unwrap_or(0);
        let name = between(b, "friendBlockContent\">", "<br>").map(strip_tags).unwrap_or_default();
        let status = between(b, "friendSmallText\">", "</span>").map(strip_tags).unwrap_or_default();
        let avatar = between(b, "<img src=\"", "\"").unwrap_or("").to_string();
        let level = between(b, "friendPlayerLevelNum\">", "<").and_then(|l| l.trim().parse().ok());
        if !name.is_empty() {
            p.friends.push(PageFriend {
                steamid: if account > 0 { account.checked_add(crate::social::STEAMID64_BASE).unwrap_or(0) } else { 0 },
                name,
                status,
                avatar,
                level,
                online: state.starts_with("online") || state.starts_with("in-game"),
                in_game: state.starts_with("in-game"),
            });
        }
    }
    // Favorite badge in the header.
    if let Some(b) = between(html, "class=\"favorite_badge\"", "profile_header_actions") {
        let icon = between(b, "<img src=\"", "\"").unwrap_or("").to_string();
        let name = between(b, "class=\"name ellipsis\">", "</div>").map(strip_tags).unwrap_or_default();
        let xp = between(b, "class=\"xp\">", "</div>").map(strip_tags).unwrap_or_default();
        if !icon.is_empty() {
            p.fav_badge = Some((icon, name, xp));
        }
    }
    p.theme = between(html, "<body class=\"", "\"").and_then(|c| c.split_whitespace().find_map(|w| w.strip_suffix("Theme"))).unwrap_or_default().to_string();
    p.bans = ban_text(html);
    p.status = between(html, "profile_in_game_header\">", "</div>").map(strip_tags).unwrap_or_default();
    p.status_game = between(html, "profile_in_game_name\">", "</div>").map(strip_tags).unwrap_or_default();
    p
}

/// "1 game ban on record / 2108 days since last ban" without the links to the help pages.
fn ban_text(html: &str) -> String {
    let Some(rest) = html.split_once("class=\"profile_ban_status\">").map(|x| x.1) else { return String::new() };
    let end = ["responsive_count_link_area", "class=\"profile_leftcol", "class=\"responsive"].iter().filter_map(|m| rest.find(m)).min().unwrap_or(rest.len());
    let mut b = rest[..end].rsplit_once('<').map_or(&rest[..end], |x| x.0);
    let mut out = String::new();
    while let Some((before, link)) = b.split_once("<a ") {
        out.push_str(before);
        b = link.split_once("</a>").map_or("", |x| x.1);
    }
    out.push_str(b);
    let t = strip_tags(&out).lines().map(|l| l.trim().trim_end_matches('|').trim()).filter(|l| !l.is_empty()).collect::<Vec<_>>().join("\n");
    if t.chars().count() < 200 { t } else { String::new() }
}

#[cfg(test)]
mod page_tests {
    /// Parsing a saved own profile page (VAPORUST_DUMP/profile_me.html).
    #[test]
    #[ignore]
    fn page_dump() {
        let dir = std::env::var("VAPORUST_DUMP").unwrap();
        let html = std::fs::read_to_string(format!("{dir}/profile_me.html")).unwrap();
        let p = super::parse_page(&html);
        for g in &p.recent {
            println!("game {} {} {:?} image {}", g.appid, g.name, g.details, !g.capsule.is_empty());
        }
        println!("2 weeks: {:?}", p.recent_total);
        println!("awards {}, badges {}, friends {}", p.awards.len(), p.badges.len(), p.friends.len());
        for f in &p.friends {
            println!("friend: {} / {} / lvl {:?} / online {} / has id {}", f.name, f.status, f.level, f.online, f.steamid != 0);
        }
        println!("status {:?} {:?}, favorite badge {:?}", p.status, p.status_game, p.fav_badge.as_ref().map(|b| &b.1));
        let s = super::parse_showcases(&html);
        println!("showcases {}", s.len());
    }

    #[test]
    fn strips_tags() {
        assert_eq!(super::strip_tags("<!-- x --> 1 313 Предметов <div data-panel=\"{}\">"), "1 313 Предметов");
        assert_eq!(super::strip_tags("a<br>b &amp; c <div"), "a b & c");
    }
}

#[cfg(test)]
mod comment_html_live {
    /// Start of the HTML of the first comments on own profile (avatar and frame). VAPORUST_DUMP - a folder.
    #[test]
    #[ignore]
    fn comment_avatar_html() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let mut c = steam::steam_client::SteamClient::new();
            c.restore_session().await.unwrap();
            let me = c.steam_id().unwrap_or(0);
            let web = crate::webapi::web_session(&c).await.unwrap();
            let t = web.get_text(&format!("https://steamcommunity.com/comment/Profile/render/{me}/-1/?start=0&count=10")).await.unwrap();
            let j: serde_json::Value = serde_json::from_str(&t).unwrap();
            let html = j["comments_html"].as_str().unwrap_or("");
            for part in html.split("class=\"commentthread_comment ").skip(1).take(3) {
                let head = part;
                println!("-----\n{}", head.chars().take(2200).collect::<String>());
            }
        });
    }
}

#[cfg(test)]
mod friend_pages_live {
    /// What is parsed from friends' profile pages (friends from the right column of own profile).
    #[test]
    #[ignore]
    fn friend_pages() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let mut c = steam::steam_client::SteamClient::new();
            c.restore_session().await.unwrap();
            let me = c.steam_id().unwrap();
            let mine = super::load(&c, me).await.unwrap();
            let mut ids = vec![me];
            ids.extend(mine.page.friends.iter().map(|f| f.steamid));
            for id in ids {
                let x = super::load(&c, id).await.unwrap();
                let name = mine.page.friends.iter().find(|f| f.steamid == id).map(|f| f.name.clone()).unwrap_or("me".into());
                println!(
                    "{name}: level {:?}, counters {}, recent {}, awards {}, badges {}, friends {}, showcases {}, groups {}",
                    x.level,
                    x.counts.len(),
                    x.page.recent.len(),
                    x.page.awards.len(),
                    x.page.badges.len(),
                    x.page.friends.len(),
                    x.showcases.len(),
                    x.groups.len()
                );
            }
        });
    }
}

#[cfg(test)]
mod pages_dump_live {
    /// Saves community pages (VAPORUST_URLS - a file with lines "name address", {me} - own SteamID) to VAPORUST_DUMP.
    #[test]
    #[ignore]
    fn urls_dump() {
        let dir = std::path::PathBuf::from(std::env::var("VAPORUST_DUMP").unwrap());
        let list = std::fs::read_to_string(std::env::var("VAPORUST_URLS").unwrap()).unwrap();
        tokio::runtime::Runtime::new().unwrap().block_on(async {
            let mut c = steam::steam_client::SteamClient::new();
            c.restore_session().await.unwrap();
            let me = c.steam_id().unwrap().to_string();
            let web = crate::webapi::web_session(&c).await.unwrap();
            for (name, url) in list.lines().filter_map(|l| l.split_once(' ')) {
                match web.get_text(&url.replace("{me}", &me)).await {
                    Ok(h) => {
                        println!("{name}: {}", h.len());
                        std::fs::write(dir.join(name), h).unwrap();
                    }
                    Err(e) => println!("{name}: {e:#}"),
                }
            }
        });
    }

    /// Saves the profile pages of all friends to VAPORUST_DUMP/prof (to look at the kinds of showcases).
    #[test]
    #[ignore]
    fn pages_dump() {
        let dir = std::path::PathBuf::from(std::env::var("VAPORUST_DUMP").unwrap()).join("prof");
        std::fs::create_dir_all(&dir).unwrap();
        tokio::runtime::Runtime::new().unwrap().block_on(async {
            let mut c = steam::steam_client::SteamClient::new();
            c.restore_session().await.unwrap();
            let v = crate::webapi::get(&c, "ISteamUserOAuth/GetFriendList/v1", &[]).await.unwrap_or_default();
            let mut ids: Vec<u64> = v["friends"].as_array().into_iter().flatten().filter_map(|f| f["steamid"].as_str()?.parse().ok()).collect();
            ids.insert(0, c.steam_id().unwrap());
            println!("{} people", ids.len());
            let web = crate::webapi::web_session(&c).await.unwrap();
            for (i, id) in ids.iter().take(30).enumerate() {
                if let Ok(h) = web.get_text(&format!("https://steamcommunity.com/profiles/{id}/?l=russian")).await {
                    std::fs::write(dir.join(format!("{i:02}.html")), h).unwrap();
                }
            }
        });
    }
}

#[cfg(test)]
mod showcase_html_live {
    /// Raw HTML of a friend's showcases (VAPORUST_NAME - a name from the right column of own profile).
    #[test]
    #[ignore]
    fn showcase_html() {
        let want = std::env::var("VAPORUST_NAME").unwrap_or_default();
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let mut c = steam::steam_client::SteamClient::new();
            c.restore_session().await.unwrap();
            let me = c.steam_id().unwrap();
            let mine = super::load(&c, me).await.unwrap();
            let f = mine.page.friends.iter().find(|f| f.name == want).expect("no such friend");
            let web = crate::webapi::web_session(&c).await.unwrap();
            let html = web.get_text(&format!("https://steamcommunity.com/profiles/{}/?l=russian", f.steamid)).await.unwrap();
            let area = html.split("profile_customization_area").nth(1).unwrap_or("");
            for part in area.split("class=\"profile_customization").skip(1) {
                let t: String = part.chars().take(200000).collect();
                println!("=====\n{}", t.split_whitespace().collect::<Vec<_>>().join(" "));
            }
        });
    }
}

#[cfg(test)]
mod showcase_parse_tests {
    #[test]
    fn stats_and_lines() {
        let html = r#"<div class="profile_customization_area"><div class="profile_customization"><div class="profile_customization_header">Любимая игра</div><div class="profile_customization_block"><div class="favoritegame_showcase"><div class="showcase_item_detail_title"><a class="whiteLink" href="x"> Counter-Strike 2 </a></div><div class="showcase_stats_row"><div class="showcase_stat"> <div class="value">2 456</div> <div class="label">Часов сыграно</div> </div><div class="showcase_stat"> <div class="value">1</div> <div class="label">Достижений</div> </div></div><div class="name"><a>Global Sentinel</a></div> <div class="xp">500 ед. опыта</div></div></div></div><div class="profile_rightcol"></div>"#;
        let s = super::parse_showcases(html);
        assert_eq!(s.len(), 1);
        assert_eq!(s[0].stats, vec![("2 456".to_string(), "Часов сыграно".to_string()), ("1".to_string(), "Достижений".to_string())]);
        // The favorite game has its own place, its lines are not repeated as text.
        assert_eq!((s[0].kind, s[0].game.as_str(), s[0].text.as_str()), (super::Kind::Favorite, "Counter-Strike 2", ""));
        let s = super::parse_showcases(&html.replace("favoritegame_showcase", "customtext_showcase"));
        assert_eq!(s[0].text, "Counter-Strike 2\nGlobal Sentinel\n500 ед. опыта");
        // Awards keep their pictures although they lie among the site's own images.
        let s = super::parse_showcases(r#"<div class="profile_customization_area"><div class="profile_customization"><div class="profile_customization_header">Awards</div><div class="profile_customization_block"><div class="awards_showcase"><img class="showcase_award_icon" src="https://store.akamai.steamstatic.com/public/images/loyalty/reactions/still/19.png?v=5"/><span class="showcase_award_count">3</span></div></div></div><div class="profile_rightcol"></div>"#);
        assert_eq!((s[0].kind, s[0].images.len(), s[0].images[0].caption.as_str()), (super::Kind::Awards, 1, "3"));
    }
}
