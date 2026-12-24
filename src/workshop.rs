//! Steam Workshop data: lists of a game's mods and collections with every filter of the site, the
//! categories with their counts, the list of all workshops. The pages are in workshopui.rs.

use crate::util::Locked as _;
use crate::util::{between, num};
use crate::webapi;
use steam::steam_client::{WorkshopItem, WorkshopItemKind};
use steam::steam_client::SteamClient;
use eframe::egui;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// What kind of list it is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Kind {
    #[default]
    Items,
    Collections,
    /// Own lists.
    Subscribed,
    Favorites,
    Posted,
    MyCollections,
}

/// Steam's order of a list (EPublishedFileQueryType).
pub const TOP: u32 = 0;
pub const NEW: u32 = 1;
pub const TREND: u32 = 3;
pub const SUBSCRIBED: u32 = 9;
pub const PLAYTIME: u32 = 14;
const BY_TEXT: u32 = 12;
pub const UPDATED: u32 = 21;

/// Items on a page, as on the site.
pub const PAGE: u32 = 30;

/// One list: everything it depends on.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Key {
    pub app: u32,
    pub kind: Kind,
    pub text: String,
    pub sort: u32,
    /// Days of "most popular"; 0 - of all time.
    pub days: u32,
    pub tags: Vec<String>,
    pub not: Vec<String>,
    /// Steam's special filter: 0 none, 2 friends' favorites, 3 made by friends, 4 made by followed
    /// authors, 6 required by other items, 7 in collections.
    pub special: u32,
    /// From 1.
    pub page: u32,
}

impl Key {
    pub fn new(app: u32, kind: Kind) -> Self {
        Key { app, kind, text: String::new(), sort: TREND, days: 90, tags: Vec::new(), not: Vec::new(), special: 0, page: 1 }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Page {
    pub items: Vec<WorkshopItem>,
    pub total: u32,
}

/// Tags of a Workshop by groups ("Game Modes": Co-op 13696, ...).
pub type Groups = Vec<(String, Vec<(String, u64)>)>;

/// A line of the list of all workshops.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shop {
    pub app: u32,
    pub name: String,
    pub items: u64,
    pub picture: String,
    /// Preview of one of its items.
    pub item: String,
    pub new: bool,
}

/// The head of a Workshop: what its developers wrote and drew.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Banner {
    pub title: String,
    pub text: String,
    pub picture: String,
    /// "Learn More".
    pub link: String,
    /// The game counts the time played with items.
    pub playtime: bool,
}

#[derive(Default)]
pub struct Data {
    pub banners: HashMap<u32, Option<Arc<Banner>>>,
    pub lists: HashMap<Key, Option<Result<Arc<Page>, String>>>,
    pub groups: HashMap<u32, Option<Arc<Groups>>>,
    pub shops: HashMap<(String, u32), Option<Result<(Vec<Shop>, u32), String>>>,
}

pub type Shared = Arc<Mutex<Data>>;

#[derive(Clone, Debug)]
pub enum WsCmd {
    List(Key),
    Groups(u32),
    /// All workshops: order of the site, page from 1.
    Shops(String, u32),
}

fn flag(k: &'static str) -> (&'static str, String) {
    (k, "true".to_string())
}

fn item(v: &Value) -> Option<WorkshopItem> {
    let id = num(&v["publishedfileid"]);
    // "result" is not 1 for removed and hidden ones.
    if id == 0 || v["result"].as_u64().is_some_and(|r| r != 1) {
        return None;
    }
    let s = |k: &str| v[k].as_str().unwrap_or("").to_string();
    let n = |k: &str| u32::try_from(num(&v[k])).unwrap_or(u32::MAX);
    let votes = &v["vote_data"];
    Some(WorkshopItem {
        id,
        app_id: n("consumer_appid"),
        creator: num(&v["creator"]),
        title: s("title"),
        file_size: num(&v["file_size"]),
        time_created: num(&v["time_created"]) as i64,
        time_updated: num(&v["time_updated"]) as i64,
        children: v["children"].as_array().into_iter().flatten().map(|c| num(&c["publishedfileid"])).filter(|c| *c > 0).collect(),
        preview_url: s("preview_url"),
        short_description: s("short_description"),
        tags: v["tags"].as_array().into_iter().flatten().filter_map(|t| t["display_name"].as_str().or(t["tag"].as_str())).map(str::to_string).collect(),
        // A collection has followers, not subscribers.
        subscriptions: n("subscriptions").max(n("followers")),
        favorited: n("favorited"),
        views: n("views"),
        votes_up: num(&votes["votes_up"]) as u32,
        votes_down: num(&votes["votes_down"]) as u32,
        kind: if num(&v["file_type"]) == 2 { WorkshopItemKind::Collection } else { WorkshopItemKind::Item },
        creator_name: String::new(),
    })
}

pub async fn load(c: &SteamClient, k: &Key) -> Result<Page, String> {
    let own = match k.kind {
        Kind::Subscribed => Some(("mysubscriptions", false)),
        Kind::Favorites => Some(("myfavorites", false)),
        Kind::Posted => Some(("myfiles", false)),
        Kind::MyCollections => Some(("myfiles", true)),
        Kind::Items | Kind::Collections => None,
    };
    if let Some((list, collections)) = own {
        // The Web API refuses this method to our kind of login; the connection does not.
        let (mut items, total) = c.my_workshop_list(list, collections, k.app, k.page, PAGE).await.map_err(|e| format!("{e:#}"))?;
        c.resolve_workshop_creators(&mut items).await;
        return Ok(Page { items, total });
    }
    let sort = if k.text.is_empty() { k.sort } else { BY_TEXT };
    let mut p = vec![
        ("appid", k.app.to_string()),
        ("page", k.page.max(1).to_string()),
        ("numperpage", PAGE.to_string()),
        flag("return_previews"),
        flag("return_tags"),
        flag("return_vote_data"),
        flag("return_children"),
        flag("return_short_description"),
        flag("strip_description_bbcode"),
    ];
    p.extend([flag("return_details"), ("query_type", sort.to_string()), ("filetype", if k.kind == Kind::Collections { "1" } else { "0" }.to_string())]);
    if !k.text.is_empty() {
        p.push(("search_text", k.text.clone()));
    }
    if sort == TREND && k.days > 0 {
        p.extend([("days", k.days.to_string()), flag("include_recent_votes_only")]);
    }
    if k.special > 0 {
        p.push(("special_filter", k.special.to_string()));
    }
    let lists: Vec<(String, &String)> =
        k.tags.iter().enumerate().map(|(i, t)| (format!("requiredtags[{i}]"), t)).chain(k.not.iter().enumerate().map(|(i, t)| (format!("excludedtags[{i}]"), t))).collect();
    p.extend(lists.iter().map(|(n, t)| (n.as_str(), t.to_string())));
    let v = webapi::get(c, "IPublishedFileService/QueryFiles/v1", &p).await?;
    let mut page = Page { items: v["publishedfiledetails"].as_array().into_iter().flatten().filter_map(item).collect(), total: num(&v["total"]) as u32 };
    c.resolve_workshop_creators(&mut page.items).await;
    Ok(page)
}

/// Categories from the home page of a Workshop (Steam has no other list of them for programs).
/// The page's class names change with every release, so only the texts and their order are used:
/// "Game Modes", "Co-op", "(13,696)", "Versus", "(4,775)", ...
fn parse_groups(html: &str) -> Groups {
    let mut texts: Vec<(String, bool)> = Vec::new();
    let mut button = false;
    let mut rest = html;
    let mut text = String::new();
    while let Some(i) = rest.find('<') {
        text.push_str(&rest[..i]);
        rest = &rest[i..];
        // A comment does not end the text: "(<!-- -->17,102<!-- -->)".
        if rest.starts_with("<!--") {
            rest = rest.find("-->").map_or("", |e| &rest[e + 3..]);
            continue;
        }
        let t = crate::util::html_unescape(text.trim());
        text.clear();
        if !t.is_empty() {
            texts.push((t, button));
            button = false;
        }
        for skip in ["script", "style", "svg"] {
            if rest[1..].starts_with(skip) {
                rest = rest.find(&format!("</{skip}")).map_or("", |e| &rest[e..]);
            }
        }
        let end = rest.find('>').map_or(rest.len(), |e| e + 1);
        if rest[..end].contains("role=\"button\"") {
            button = true;
        } else if rest.starts_with("</div") {
            // A button without a text (the gear next to the search) says nothing about the next one.
            button = false;
        }
        rest = &rest[end..];
    }
    let count = |i: usize| -> Option<u64> {
        let t = texts.get(i)?.0.strip_prefix('(')?.strip_suffix(')')?;
        let d: String = t.chars().filter(char::is_ascii_digit).collect();
        t.chars().all(|c| c.is_ascii_digit() || c == ',' || c == '.' || c.is_whitespace()).then(|| d.parse().ok())?
    };
    let mut out: Groups = Vec::new();
    for i in 0..texts.len() {
        let (t, button) = &texts[i];
        if count(i).is_some() {
            continue;
        }
        if *button {
            if let (Some(n), Some(g)) = (count(i + 1), out.last_mut()) {
                g.1.push((t.clone(), n));
            }
        } else if count(i + 1).is_none() && count(i + 2).is_some() && texts[i + 1].1 {
            out.push((t.clone(), Vec::new()));
        }
    }
    // These are games, not tags.
    out.retain(|g| !g.1.is_empty() && !g.0.eq_ignore_ascii_case("required dlc"));
    out
}

/// The page carries its data as a string with JSON inside, so quotes are escaped once or more.
fn parse_banner(html: &str, app: u32) -> Banner {
    let Some(i) = html.find("workshop_header") else { return Banner::default() };
    let part = html[i..].chars().take(6000).collect::<String>().replace('\\', "\u{1}");
    let plain = part.replace("\u{1}\"", "\"");
    let get = |k: &str| {
        let v = plain.split_once(&format!("{k}\":\""))?.1;
        // An escaped quote inside the text is left with its mark.
        let mut out = String::new();
        let mut it = v.chars().peekable();
        while let Some(c) = it.next() {
            match c {
                '"' => return Some(out),
                '\u{1}' => {
                    while it.peek() == Some(&'\u{1}') {
                        it.next();
                    }
                    match it.next()? {
                        'n' => out.push(' '),
                        'u' => {
                            let h: String = it.by_ref().take(4).collect();
                            out.extend(u32::from_str_radix(&h, 16).ok().and_then(char::from_u32));
                        }
                        c => out.push(c),
                    }
                }
                c => out.push(c),
            }
        }
        None
    };
    let hash = plain.split_once(":\"").and_then(|x| x.1.split_once('"')).map_or("", |x| x.0);
    let ok = hash.len() > 20 && hash.chars().all(|c| c.is_ascii_alphanumeric());
    Banner {
        title: get("workshop_title").unwrap_or_default(),
        text: get("workshop_desc").unwrap_or_default(),
        picture: if ok { format!("https://shared.fastly.steamstatic.com/community_assets/images/apps/{app}/{hash}.jpg") } else { String::new() },
        link: get("instructionsURL").filter(|l| l.starts_with("https://") || l.starts_with("http://")).unwrap_or_default(),
        playtime: plain.contains("feature_playtime_tracking\":true"),
    }
}

fn parse_shops(html: &str) -> (Vec<Shop>, u32) {
    let list = html
        .split("class=\"app\" onClick=\"top.location.href='https://steamcommunity.com/app/")
        .skip(1)
        .filter_map(|b| {
            Some(Shop {
                app: b.split('/').next()?.parse().ok()?,
                name: between(b, " alt=\"", "\"").map(crate::util::html_unescape).unwrap_or_default(),
                items: between(b, "class=\"appNumItems\">", "<").map_or(0, |t| t.chars().filter(char::is_ascii_digit).collect::<String>().parse().unwrap_or(0)),
                picture: between(b, "class=\"appLogo\" src=\"", "\"").unwrap_or("").replace("&amp;", "&"),
                item: between(b, "background: url('", "'").unwrap_or("").replace("&amp;", "&").replace("&&", "&"),
                new: b.contains("class=\"appNew\""),
            })
        })
        .collect();
    // Showing 1-8 of <span id="workshop_apps_total">2,713</span> entries
    let total = between(html, "id=\"workshop_apps_total\">", "<").map_or(0, |t| t.chars().filter(char::is_ascii_digit).collect::<String>().parse().unwrap_or(0));
    (list, total)
}

pub const SHOPS_PAGE: u32 = 8;

pub async fn handle(c: SteamClient, cmd: WsCmd, st: Arc<crate::net::SharedNet>, ctx: egui::Context) {
    let data = st.locked().ws.clone();
    let page = |url: String| {
        let c = &c;
        async move { webapi::web_session(c).await?.get_text(&url).await.map_err(|e| format!("{e:#}")) }
    };
    match cmd {
        WsCmd::List(k) => {
            let r = load(&c, &k).await.map(Arc::new);
            data.locked().lists.insert(k, Some(r));
        }
        WsCmd::Groups(app) => {
            let h = page(format!("https://steamcommunity.com/app/{app}/workshop/?l=english")).await.unwrap_or_default();
            let (groups, mut banner) = (parse_groups(&h), parse_banner(&h, app));
            // The text of the banner in the language of the program, if the developers wrote one.
            if crate::lang::steam() != "english" && !banner.title.is_empty() {
                if let Ok(h) = page(format!("https://steamcommunity.com/app/{app}/workshop/?l={}", crate::lang::steam())).await {
                    let own = parse_banner(&h, app);
                    if !own.title.is_empty() {
                        banner = own;
                    }
                }
            }
            let mut d = data.locked();
            d.groups.insert(app, Some(Arc::new(groups)));
            d.banners.insert(app, Some(Arc::new(banner)));
        }
        WsCmd::Shops(sort, n) => {
            let r = page(format!("https://steamcommunity.com/workshop/?l=english&browsesort={sort}&browsefilter={sort}&p={n}")).await.map(|h| parse_shops(&h));
            data.locked().shops.insert((sort, n), Some(r));
        }
    }
    ctx.request_repaint();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn categories() {
        let html = r#"<a>Your Items</a><div tabindex="0" role="button"><svg></svg></div><div class="x">Game &amp; Modes</div><div><div tabindex="0" role="button"><span>Co-op</span><span>(<!-- -->13,696<!-- -->)</span></div>
            <div role="button"><svg><rect></rect></svg><span>Versus</span><span>(<!-- -->4 775<!-- -->)</span></div></div>
            <div>Survivors</div><div><div role="button"><span>Bill</span><span>(5)</span></div></div>
            <div>Required DLC</div><div><div role="button"><span>Some game</span><span>(5)</span></div></div>"#;
        let want: Groups = vec![("Game & Modes".into(), vec![("Co-op".into(), 13696), ("Versus".into(), 4775)]), ("Survivors".into(), vec![("Bill".into(), 5)])];
        assert_eq!(parse_groups(html), want);
        assert!(parse_groups("(5)<div role=\"button\">").is_empty());
    }

    #[test]
    fn banner() {
        let page = r#"{\"workshopConfig\":{\"workshop_header\":\"ce32e5bb088b585c6505ba01f16ccfb9c416ac2f\",\"workshop_title\":\"Your \\\"own\\\" game\",\"workshop_desc\":\"New maps\\n& more\",\"instructionsURL\":\"https://a.b/c\",\"feature_playtime_tracking\":false}"#;
        let b = parse_banner(page, 550);
        assert_eq!((b.title.as_str(), b.text.as_str(), b.link.as_str(), b.playtime), ("Your \"own\" game", "New maps & more", "https://a.b/c", false));
        assert!(b.picture.ends_with("/apps/550/ce32e5bb088b585c6505ba01f16ccfb9c416ac2f.jpg"));
        assert_eq!(parse_banner("workshop_header", 1), Banner::default());
    }

    #[test]
    fn item_fields() {
        let v: Value = serde_json::from_str(r#"{"result":1,"publishedfileid":"12","creator":"34","consumer_appid":550,"title":"M","file_size":"10","subscriptions":7,"tags":[{"tag":"ui","display_name":"UI"}],"vote_data":{"score":0.9,"votes_up":9,"votes_down":1},"children":[{"publishedfileid":"5"}]}"#).unwrap();
        let i = item(&v).unwrap();
        assert_eq!((i.id, i.creator, i.app_id, i.file_size, i.subscriptions, i.votes_up, i.children.as_slice()), (12, 34, 550, 10, 7, 9, &[5u64][..]));
        assert_eq!(i.tags, ["UI"]);
        assert!(item(&serde_json::json!({"publishedfileid": "1", "result": 9})).is_none());
    }

    #[test]
    #[ignore]
    fn workshop_live() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let mut c = SteamClient::new();
            c.restore_session().await.unwrap();
            let base = Key::new(550, Kind::Items);
            let web = webapi::web_session(&c).await.unwrap();
            let g = parse_groups(&web.get_text("https://steamcommunity.com/app/550/workshop/?l=english").await.unwrap());
            println!("groups: {:?}", g.iter().map(|g| format!("{} {}", g.0, g.1.len())).collect::<Vec<_>>());
            for (name, k) in [
                ("week", Key { days: 7, ..base.clone() }),
                ("quarter", base.clone()),
                ("all time", Key { sort: TOP, ..base.clone() }),
                ("tag", Key { tags: vec!["Campaigns".into()], ..base.clone() }),
                ("not", Key { tags: vec!["Campaigns".into()], not: vec!["Versus".into()], ..base.clone() }),
                ("required", Key { sort: TOP, special: 6, ..base.clone() }),
                ("friends", Key { sort: TOP, special: 2, ..base.clone() }),
                ("text", Key { text: "helms deep".into(), page: 2, ..base.clone() }),
                ("collections", Key { kind: Kind::Collections, ..base.clone() }),
                ("subscribed", Key { kind: Kind::Subscribed, ..base.clone() }),
                ("favorites", Key { kind: Kind::Favorites, ..base.clone() }),
                ("posted", Key { kind: Kind::Posted, ..base.clone() }),
                ("my collections", Key { kind: Kind::MyCollections, ..base.clone() }),
            ] {
                match load(&c, &k).await {
                    Ok(p) => println!("{name}: {} of {} | {}", p.items.len(), p.total, p.items.iter().take(2).map(|i| format!("{} / {}", i.title, i.subscriptions)).collect::<Vec<_>>().join("; ")),
                    Err(e) => println!("{name}: {e}"),
                }
            }
            for s in ["MostRecent", "Alphabetical", "MyRecentPlaytime", "Owned"] {
                let (l, n) = parse_shops(&web.get_text(&format!("https://steamcommunity.com/workshop/?l=english&browsesort={s}&browsefilter={s}&p=1")).await.unwrap());
                println!("{s}: {} of {n}: {:?}", l.len(), l.first());
            }
        });
    }
}
