//! Friends activity feed (like "Friend Activity" of Steam): who bought and achieved what, who played
//! for the first time, shared things, news of the games. Feed pages go by day
//! (/profiles/<me>/ajaxgetusernews/?start=<time>), each contains ready HTML.

use crate::comments::{Key, Kind as Thread};
use crate::webapi;
use steam::steam_client::SteamClient;

/// A piece of the line of an event.
#[derive(Clone, Debug, PartialEq)]
pub enum Part {
    Text(String),
    /// Text, address, SteamID of the person (0 - not a person).
    Link(String, String, u64),
}

/// What stands under the line.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum What {
    #[default]
    Line,
    /// New games: (game, picture) and the description or the names.
    Games(Vec<(u32, String)>, String),
    /// A shared thing: picture, title, its kind, author.
    Item { url: String, image: String, title: String, kind: String, author: String },
    /// News of a game.
    News { app: u32, game: String, logo: String, title: String, url: String, body: Vec<crate::richtext::Item> },
    /// Pictures (screenshots) with the text.
    Pictures(Vec<String>, String),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Entry {
    /// Day header ("12 ноя").
    pub day: String,
    pub person: u64,
    pub avatar: String,
    pub line: Vec<Part>,
    /// Achievement icons: picture, "Name - what for".
    pub icons: Vec<(String, String)>,
    pub what: What,
    /// The thread of the event: rating and comments.
    pub thread: Option<Key>,
    /// "72 people rated this up".
    pub votes: String,
}

#[derive(Clone, Debug, Default)]
pub struct FeedPage {
    pub entries: Vec<Entry>,
    /// From what time to request the next (older) page.
    pub next: Option<u64>,
}

use crate::util::{between, html_unescape};

/// Text without tags and with &amp; and the like decoded.
fn text(s: &str) -> String {
    let s = crate::util::without_scripts(s);
    let mut out = String::new();
    let mut in_tag = false;
    for ch in s.chars() {
        match ch {
            '<' => {
                in_tag = true;
                out.push(' ');
            }
            '>' if in_tag => in_tag = false,
            c if !in_tag => out.push(c),
            _ => {}
        }
    }
    let out = html_unescape(&out.replace("&nbsp;", " ")).replace('\u{a0}', " ");
    let out = out.split_whitespace().collect::<Vec<_>>().join(" ");
    // Tags were replaced with a space: remove the space before punctuation ("Game ." -> "Game.").
    let mut fixed = String::with_capacity(out.len());
    for ch in out.chars() {
        if matches!(ch, '.' | ',' | ':' | ';' | '!' | '?' | ')') && fixed.ends_with(' ') {
            fixed.pop();
        }
        fixed.push(ch);
    }
    fixed
}

fn account(s: &str) -> u64 {
    between(s, "data-miniprofile=\"", "\"").and_then(|a| a.parse::<u64>().ok()).and_then(|a| a.checked_add(crate::social::STEAMID64_BASE)).unwrap_or(0)
}

/// The line of an event with its links.
fn parts(html: &str) -> Vec<Part> {
    let html = crate::util::without_scripts(html);
    let mut out = Vec::new();
    let mut rest = html.as_str();
    let plain = |out: &mut Vec<Part>, s: &str| {
        let t = text(s);
        if !t.is_empty() {
            out.push(Part::Text(t));
        }
    };
    while let Some((before, link)) = rest.split_once("<a ") {
        plain(&mut out, before);
        let (inside, after) = link.split_once("</a>").unwrap_or((link, ""));
        let (tag, name) = inside.split_once('>').unwrap_or(("", ""));
        let name = text(name);
        if !name.is_empty() {
            out.push(Part::Link(name, between(tag, "href=\"", "\"").map(html_unescape).unwrap_or_default(), account(tag)));
        }
        rest = after;
    }
    plain(&mut out, rest);
    out
}

fn app_of(s: &str) -> u32 {
    s.split("data-appid=\"").nth(1).or_else(|| s.split("/app/").nth(1)).and_then(|r| r.split(|c: char| !c.is_ascii_digit()).next()?.parse().ok()).unwrap_or(0)
}

/// Every <img> of a piece of markup.
fn pictures(s: &str) -> impl Iterator<Item = (String, &str)> {
    s.split("<img").skip(1).filter_map(|p| Some((html_unescape(between(p, "src=\"", "\"")?), p.split('>').next()?)))
}

/// Votes and comments of an event: "VoteUpCommentThread('UserReceivedNewGame_<person>_<time>')".
fn thread_of(block: &str) -> Option<Key> {
    let id = between(block, "VoteUpCommentThread('", "'")?;
    let mut p = id.split('_');
    let kind = match p.next()? {
        "UserReceivedNewGame" => Thread::NewGame,
        "UserStatusPublished" => Thread::Status,
        _ => return None,
    };
    Some(Key { kind, owner: p.next()?.parse().ok()?, item: p.next()?.parse().ok()? })
}

fn block_entry(block: &str) -> Option<Entry> {
    // News of a game stands in a block without an author.
    if let Some((_, news)) = block.split_once("blotter_group_announcement_header_ogg") {
        let (head, body) = news.split_once("blotter_group_announcement_content")?;
        let title_html = between(body, "blotter_group_announcement_headline\">", "</div>").unwrap_or("");
        let text = body.split_once("group_announcement_auto_collapse\"").map_or("", |t| t.1);
        let text = text.split_once('>').map_or("", |t| t.1);
        // The buttons under the text begin with a <div> of their own.
        let text = text.split_once("blotter_group_announcement_rating_controls").map_or(text, |t| t.0.rsplit_once("<div").map_or(t.0, |x| x.0));
        return Some(Entry {
            what: What::News {
                app: app_of(head),
                game: between(head, "blotter_group_announcement_header_text\">", "</a>").map(self::text).unwrap_or_default(),
                logo: pictures(head).next().map(|p| p.0).unwrap_or_default(),
                title: self::text(title_html),
                url: between(title_html, "href=\"", "\"").map(html_unescape).unwrap_or_default(),
                body: crate::richtext::parse(text),
            },
            ..Default::default()
        });
    }
    let (_, author) = block.split_once("class=\"blotter_author_block\"")?;
    let avatar = between(author, "prefers-reduced-motion: reduce)\" srcset=\"https://avatars.", "\"").map(|a| format!("https://avatars.{a}")).or_else(|| pictures(author).map(|p| p.0).find(|p| p.contains("//avatars."))).unwrap_or_default();
    // After the avatar: the name in one <div>, what happened in the next one.
    let words = author.split_once("</a>").map_or("", |a| a.1);
    let end = ["blotter_gamepurchase_content", "blotter_workshopitem", "blotter_screenshot", "blotter_userstatus_content", "blotter_recommendation", "blotter_control_container", "blotter_comment_thread"]
        .iter()
        .filter_map(|k| words.find(k))
        .min()
        .unwrap_or(words.len());
    let head = &words[..words[..end].rfind('<').unwrap_or(0)];
    let mut e = Entry { person: account(author), avatar, line: parts(head), thread: thread_of(block), votes: between(block, "class=\"blotter_voters_names\"", "</span>").and_then(|v| v.split_once('>')).map(|v| text(v.1)).unwrap_or_default(), ..Default::default() };
    let body = words[end..].split("blotter_control_container").next().unwrap_or("");
    if body.starts_with("blotter_gamepurchase_content") {
        let games: Vec<(u32, String)> = body.split("class=\"blotter_gamepurchase_logo").skip(1).filter_map(|g| Some((app_of(g), pictures(g).next()?.0))).collect();
        let t = between(body, "blotter_gamepurchase_text\">", "</span>").or_else(|| between(body, "blotter_gamepurchase_details\">", "</div>")).map(text).unwrap_or_default();
        e.what = What::Games(games, t);
    } else if let Some((_, item)) = body.split_once("dynamiclink_box") {
        let of = |k: &str, end: &str| between(item, k, end).map(text).unwrap_or_default();
        e.what = What::Item {
            url: between(&words[end..], "<a href=\"", "\"").map(html_unescape).unwrap_or_default(),
            image: pictures(item).next().map(|p| p.0).unwrap_or_default(),
            title: of("dynamiclink_name\">", "</div>"),
            kind: of("dynamiclink_type\">", "</span>"),
            author: of("dynamiclink_authorname\">", "</span>"),
        };
    } else {
        let pics: Vec<String> = pictures(body).map(|p| p.0).filter(|p| p.contains("/ugc/") || p.contains("steamusercontent")).take(6).collect();
        let t = text(body.split_once('>').map_or("", |b| b.1));
        if !pics.is_empty() || !t.is_empty() {
            e.what = What::Pictures(pics, t);
        }
    }
    (!e.line.is_empty() || e.what != What::Line).then_some(e)
}

/// Parse the feed HTML of one request.
pub fn parse(html: &str) -> Vec<Entry> {
    let mut out = Vec::new();
    for day in html.split("class=\"blotter_day\"").skip(1) {
        let day_name = between(day, "blotter_day_header_date\">", "<").map(|d| d.trim().to_string()).unwrap_or_default();
        for block in day.split("class=\"blotter_block\"").skip(1) {
            if block.contains("class=\"blotter_daily_rollup\"") {
                // Short lines: "played for the first time", "achieved ...".
                for line in block.split("class=\"blotter_daily_rollup_line\"").skip(1) {
                    let span = between(line, "<span>", "</span>").unwrap_or("");
                    let after = line.split_once("</span>").map_or("", |a| a.1);
                    let words = parts(span);
                    if !words.is_empty() {
                        out.push(Entry {
                            day: day_name.clone(),
                            person: account(line),
                            avatar: pictures(line).next().map(|p| p.0).unwrap_or_default(),
                            line: words,
                            icons: pictures(after).filter_map(|(u, tag)| Some((u, html_unescape(between(tag, "title=\"", "\"")?).split_whitespace().collect::<Vec<_>>().join(" ")))).collect(),
                            ..Default::default()
                        });
                    }
                }
            } else if let Some(e) = block_entry(block) {
                out.push(Entry { day: day_name.clone(), ..e });
            }
        }
    }
    out
}

/// Feed page: `start` - time (0 - from today).
pub async fn load(client: &SteamClient, me: u64, start: u64) -> Result<FeedPage, String> {
    let web = webapi::web_session(client).await?;
    let mut url = format!("https://steamcommunity.com/profiles/{me}/ajaxgetusernews/?l={lang}", lang = crate::lang::steam());
    if start > 0 {
        url.push_str(&format!("&start={start}"));
    }
    let t = web.get_text(&url).await.map_err(|e| format!("{e:#}"))?;
    let j: serde_json::Value = serde_json::from_str(&t).map_err(|_| tr!("Steam ответил непонятно.", "Steam gave an unclear answer.").to_string())?;
    let next = j["next_request"].as_str().and_then(|u| u.split("start=").nth(1)).and_then(|n| n.parse().ok());
    Ok(FeedPage { entries: parse(j["blotter_html"].as_str().unwrap_or("")), next })
}

/// A status for the friends' feeds, about a game or not (0).
pub async fn post_status(client: &SteamClient, me: u64, text: &str, app: u32) -> Result<(), String> {
    let web = webapi::web_session(client).await?;
    let home = format!("https://steamcommunity.com/profiles/{me}/");
    let fields = [("sessionid", web.sessionid().to_string()), ("status_text", text.to_string()), ("appid", app.to_string())];
    let (code, body) = web.post_form_text(&format!("{home}ajaxpostuserstatus/"), &fields, &format!("{home}home/")).await.map_err(|e| format!("{e:#}"))?;
    let v: serde_json::Value = serde_json::from_str(&body).unwrap_or_default();
    if code == 200 && (v["success"] == 1 || v["success"] == true || v["blotter_html"].is_string()) {
        return Ok(());
    }
    Err(v["message"].as_str().or(v["error"].as_str()).map(str::to_string).unwrap_or_else(|| trf!("Steam не принял статус (код {code})", "Steam did not accept the status (code {code})")))
}

/// Several days in a row (the feed can be empty on some days).
pub async fn load_days(client: &SteamClient, me: u64, start: u64, min_entries: usize) -> Result<FeedPage, String> {
    let mut page = load(client, me, start).await?;
    let mut tries = 0;
    while page.entries.len() < min_entries && tries < 6 {
        let Some(n) = page.next else { break };
        let more = load(client, me, n).await?;
        page.entries.extend(more.entries);
        page.next = more.next;
        tries += 1;
    }
    Ok(page)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scripts_are_not_text() {
        assert_eq!(super::text("<b>Hi</b><script>$J( function() { InitializeCommentThread(1); } );</script> there"), "Hi there");
        assert_eq!(super::text("a<style>.x{color:red}</style>b"), "a b");
    }

    #[test]
    fn parse_rollup() {
        let html = r#"<div class="blotter_day" id="d"><div class="blotter_day_header_date">11 ноя</div>
        <div class="blotter_block"><div class="blotter_daily_rollup">
        <div class="blotter_daily_rollup_line"><img src="https://avatars/a.jpg"><span><a href="p">Друг</a> впервые сыграл в <a href="https://steamcommunity.com/app/945360">Among Us</a>.</span></div>
        </div></div></div>"#;
        let v = parse(html);
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].day, "11 ноя");
        assert_eq!(v[0].line[2], Part::Link("Among Us".into(), "https://steamcommunity.com/app/945360".into(), 0));
        assert_eq!(v[0].line[3], Part::Text(".".into()));
    }

    #[test]
    fn parse_blocks() {
        let html = r#"<div class="blotter_day"><div class="blotter_day_header_date">20 Dec</div>
        <div class="blotter_block"><div class="blotter_gamepurchase"><div class="blotter_author_block"><div class="blotter_avatar_holder"><a href="p"><div class="playerAvatar offline"><img src="https://avatars.x/a.jpg"></div></a></div><div><a href="p" data-miniprofile="7">Bob</a></div><div>now owns <a href="https://store.steampowered.com/app/70/HL">Half-Life</a></div></div>
        <div class="blotter_gamepurchase_content"><a href="x" class="blotter_gamepurchase_logo single_item" data-appid="70"><img src="https://s/c.jpg"></a><span class="blotter_gamepurchase_text"> A game. </span></div>
        <div class="blotter_control_container"><a onclick="return VoteUpCommentThread('UserReceivedNewGame_76561198000000000_55');"></a><span class="blotter_voters_names" id="v"> 2 people </span></div></div></div>
        <div class="blotter_block"><div class="blotter_userstatus"><div class="blotter_group_announcement_header_ogg"><div class="gameLogoHolder_default" data-appid="381210"><img src="https://s/l.jpg"/></div><div class="blotter_group_announcement_header_text"> <a href="g">Dead by Daylight</a></div></div>
        <div class="blotter_group_announcement_content"><div class="blotter_group_announcement_headline"> <a href="https://steamcommunity.com/ogg/381210/announcements/detail/1">Holiday!</a> </div><div class="group_announcement_auto_collapse"><div class="bb_paragraph">Hello</div></div></div></div></div></div>"#;
        let v = parse(html);
        assert_eq!(v.len(), 2);
        assert_eq!((v[0].person, v[0].avatar.as_str(), v[0].votes.as_str()), (76561197960265735, "https://avatars.x/a.jpg", "2 people"));
        assert_eq!(v[0].line.len(), 3, "{:?}", v[0].line);
        assert_eq!(v[0].what, What::Games(vec![(70, "https://s/c.jpg".into())], "A game.".into()));
        assert_eq!(v[0].thread, Some(Key { kind: Thread::NewGame, owner: 76561198000000000, item: 55 }));
        match &v[1].what {
            What::News { app, game, title, body, .. } => {
                assert_eq!((*app, game.as_str(), title.as_str()), (381210, "Dead by Daylight", "Holiday!"));
                assert_eq!(body, &[crate::richtext::Item::Text("Hello".into())]);
            }
            w => panic!("{w:?}"),
        }
        assert!(parse("blotter_day class=\"blotter_day\" class=\"blotter_block\" class=\"blotter_author_block\"").is_empty());
    }

    #[test]
    #[ignore]
    fn feed_live() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let mut c = SteamClient::new();
            c.restore_session().await.unwrap();
            let me = c.steam_id().unwrap();
            let p = load_days(&c, me, 0, 20).await.unwrap();
            let days: std::collections::BTreeSet<&str> = p.entries.iter().map(|e| e.day.as_str()).collect();
            println!(
                "events {}, days {}, of people {}, large {}, next {}",
                p.entries.len(),
                days.len(),
                p.entries.iter().filter(|e| e.person != 0).count(),
                p.entries.iter().filter(|e| e.what != What::Line).count(),
                p.next.is_some()
            );
            for e in p.entries.iter().filter(|e| e.what != What::Line) {
                println!("LARGE: {}", format!("{e:?}").chars().take(500).collect::<String>());
            }
            assert!(!p.entries.is_empty());
        });
    }
}

#[cfg(test)]
mod dump {
    /// VAPORUST_DUMP=<file> cargo test feed_dump -- --ignored: raw feed HTML (for parsing).
    #[test]
    #[ignore]
    fn feed_parse_file() {
        let html = std::fs::read_to_string(std::env::var("VAPORUST_DUMP").unwrap()).unwrap();
        for e in super::parse(&html).iter().take(12) {
            println!("{}", format!("{e:?}").chars().take(400).collect::<String>());
        }
    }

    #[test]
    #[ignore]
    fn feed_dump() {
        let path = std::env::var("VAPORUST_DUMP").unwrap();
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let mut c = steam::steam_client::SteamClient::new();
            c.restore_session().await.unwrap();
            let me = c.steam_id().unwrap();
            let web = crate::webapi::web_session(&c).await.unwrap();
            let t = web.get_text(&format!("https://steamcommunity.com/profiles/{me}/ajaxgetusernews/?l=russian")).await.unwrap();
            let j: serde_json::Value = serde_json::from_str(&t).unwrap();
            std::fs::write(path, j["blotter_html"].as_str().unwrap_or("")).unwrap();
        });
    }
}
