//! What only the web page of a game in the store knows: the background art, recent reviews, whether
//! the game is followed, the own review, items of the points shop, "More from <maker>", mods.
//! Everything here is an addition: a page that could not be read leaves the game page as it was.

use crate::util::{between, html_unescape, num};
use steam::steam_client::SteamClient;

/// A line of the "at a glance" column: "Recent reviews: Very positive (1 733)".
#[derive(Clone, Default, Debug, PartialEq)]
pub struct Verdict {
    pub label: String,
    pub verdict: String,
    pub count: String,
    pub tip: String,
}

/// The own review as the page announces it.
#[derive(Clone, Default, Debug, PartialEq)]
pub struct MyReview {
    pub title: String,
    pub note: String,
    pub positive: bool,
    pub url: String,
}

/// Reviews in one language (or in all): how many, how many of them positive.
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Count {
    pub all: u64,
    pub good: u64,
}

impl Count {
    pub fn percent(self) -> u64 {
        (self.good * 100).checked_div(self.all).unwrap_or(0)
    }

    fn read(v: &serde_json::Value) -> Self {
        Self { all: num(&v["nReviews"]), good: num(&v["nReviewsPositive"]) }
    }
}

/// A row of games of the page: the title, the games.
#[derive(Clone, Default, Debug, PartialEq)]
pub struct Row {
    pub title: String,
    pub ids: Vec<u32>,
}

#[derive(Clone, Default, Debug, PartialEq)]
pub struct StorePage {
    pub background: String,
    pub verdicts: Vec<Verdict>,
    pub following: bool,
    pub my_review: Option<MyReview>,
    /// Points shop items: (picture, name); and how many there are in all.
    pub points: Vec<(String, String)>,
    pub points_total: u32,
    /// (language, interface, full audio, subtitles).
    pub languages: Vec<(String, [bool; 3])>,
    pub mods: Row,
    pub maker: Row,
    pub similar: Row,
    pub curators: u32,
    pub total: Count,
    pub recent: Count,
    /// Reviews by language: (Steam code, count), the most first.
    pub by_language: Vec<(String, Count)>,
    /// The own tags of this account on the game.
    pub my_tags: Vec<String>,
    /// All reviews, also those of copies not bought on Steam: positive, negative.
    pub kinds: (u64, u64),
}

/// The text after the first '>' of a piece that starts inside of a tag.
fn inner(s: &str) -> String {
    crate::store::plain_text(s.split_once('>').map_or("", |x| x.1)).trim().to_string()
}

fn digits(s: &str) -> u32 {
    s.chars().filter(char::is_ascii_digit).collect::<String>().parse().unwrap_or(0)
}

/// The JSON in `data-props` of the page part with this name (the page holds it for its scripts).
fn props<'a>(html: &'a str, name: &'a str) -> impl Iterator<Item = serde_json::Value> + 'a {
    html.split("data-featuretarget=\"")
        .skip(1)
        .filter(move |p| p.strip_prefix(name).is_some_and(|r| r.starts_with('"')))
        .filter_map(|p| serde_json::from_str(&html_unescape(between(p, "data-props=\"", "\"")?)).ok())
}

fn row(v: &serde_json::Value) -> Row {
    let ids = v["appIDs"].as_array().map(|l| l.iter().map(|x| num(x) as u32).filter(|x| *x > 0).take(40).collect()).unwrap_or_default();
    Row { title: v["title"].as_str().unwrap_or("").to_string(), ids }
}

pub fn parse(html: &str) -> StorePage {
    let mut p = StorePage {
        background: html
            .split("<img ")
            .find(|i| i.contains("class=\"gameColor\""))
            .and_then(|i| between(i, "src=\"", "\""))
            .map(html_unescape)
            .filter(|u| crate::chatfmt::trusted_image(u))
            .unwrap_or_default(),
        ..Default::default()
    };
    let glance = between(html, "id=\"userReviews\"", "class=\"release_date\"").unwrap_or("");
    for part in glance.split("user_reviews_summary_row").skip(1) {
        let verdict = between(part, "<span class=\"game_review_summary", "</span>").map(inner).unwrap_or_default();
        if verdict.is_empty() {
            continue;
        }
        p.verdicts.push(Verdict {
            label: between(part, "<div class=\"subtitle column", "</div>").map(inner).unwrap_or_default(),
            verdict,
            count: between(part, "<span class=\"responsive_hidden", "</span>").map(inner).unwrap_or_default(),
            tip: between(part, "data-tooltip-html=\"", "\"").map(|t| crate::store::plain_text(&html_unescape(t))).unwrap_or_default(),
        });
    }
    // The page holds both buttons and hides one: a followed game has "Follow" hidden.
    let follow = html.split_once("id=\"queueBtnFollow\"").map_or("", |x| x.1);
    p.following = between(follow, "queue_btn_inactive", ">").is_some_and(|b| b.contains("display: none") || b.contains("display:none"));

    if let Some(mine) = between(html, "id=\"recommendation_success\"", "id=\"purchaseOptionsContent\"") {
        let title = between(mine, "class=\"reviewDate\"", "</div>").map(inner).unwrap_or_default();
        if title.chars().any(|c| c.is_ascii_digit()) {
            p.my_review = Some(MyReview {
                // "...2019 г.(Обновлено: ..." - the page has no space there.
                title: title.replace("(", " (").replace("  (", " ("),
                note: between(mine, "class=\"reviewPostedDescription\"", "</div>").map(inner).unwrap_or_default(),
                positive: mine.contains("icon_thumbsUp"),
                url: mine
                    .split("href=\"")
                    .filter_map(|h| h.split('"').next())
                    .find(|h| h.starts_with("https://steamcommunity.com/") && h.contains("/recommended/"))
                    .map(|h| h.split('?').next().unwrap_or(h).to_string())
                    .unwrap_or_default(),
            });
        }
    }
    let shop = between(html, "class=\"communitylink_points_shop_images\"", "</div>").unwrap_or("");
    for a in shop.split("<a class=\"communitylink_points_shop_item").skip(1) {
        match between(a, "src=\"", "\"").map(html_unescape).filter(|u| crate::chatfmt::trusted_image(u)) {
            Some(img) => p.points.push((img, between(a, "title=\"", "\"").map(html_unescape).unwrap_or_default())),
            None => p.points_total = digits(&inner(a)),
        }
    }
    p.my_tags = my_tags(html);
    let table = between(html, "class=\"game_language_options\"", "</table>").unwrap_or("");
    for tr in table.split("<tr").skip(1) {
        let cells: Vec<&str> = tr.split("<td").skip(1).collect();
        if let [name, a, b, c, ..] = cells[..] {
            let on = |s: &str| s.contains("&#10004;") || s.contains('✔');
            p.languages.push((inner(name), [on(a), on(b), on(c)]));
        }
    }
    for v in props(html, "storeitems-carousel") {
        match v["navKey"].as_str().unwrap_or("") {
            "more_mods_from_game" => p.mods = row(&v),
            "more_like_this_carousel" => p.similar = row(&v),
            _ => {}
        }
    }
    if let Some(v) = props(html, "creatorhome-carousel").next() {
        p.maker = row(&v);
    }
    p.curators = between(html, "class=\"no_curators_followed\"", "<a").map(|s| digits(&inner(s))).unwrap_or(0);
    if let Some(v) = props(html, "appreviews").next() {
        let s = &v["summary_options"];
        p.total = Count::read(&s["summaryGlobalNoOutliers"]);
        p.recent = Count::read(&s["summaryRecent"]);
        let f = &v["filter_options"];
        p.kinds = (num(&f["nReviewsPositive"]), num(&f["nReviewsNegative"]));
        for l in f["rgLanguageOutliers"].as_array().into_iter().flatten() {
            p.by_language.push((l["strLanguage"].as_str().unwrap_or("").to_string(), Count::read(l)));
        }
        p.by_language.sort_by_key(|l| std::cmp::Reverse(l.1.all));
    }
    p
}

/// `InitAppTagModal( <appid>, [popular tags], [own tags], ...`
fn my_tags(html: &str) -> Vec<String> {
    let Some(rest) = html.split("InitAppTagModal(").nth(1).and_then(|t| t.find('[').map(|i| &t[i..])) else { return Vec::new() };
    // Two lists one after another: the reader stops at the end of each.
    let mut lists = serde_json::Deserializer::from_str(rest).into_iter::<serde_json::Value>();
    let _ = lists.next();
    let rest = rest[lists.byte_offset()..].trim_start_matches([',', ' ', '\t', '\r', '\n']);
    let own = serde_json::Deserializer::from_str(rest).into_iter::<serde_json::Value>().next().and_then(Result::ok).unwrap_or_default();
    own.as_array().into_iter().flatten().filter_map(|t| t["name"].as_str().or(t.as_str())).map(str::to_string).collect()
}

/// Put an own tag on the game or take it off; the name as Steam wrote it down.
pub async fn tag(c: &SteamClient, appid: u32, name: &str, id: Option<u32>, on: bool) -> Result<String, String> {
    let web = crate::webapi::web_session(c).await?;
    let mut fields = vec![("appid", appid.to_string()), ("sessionid", web.sessionid().to_string()), ("tag", name.to_string())];
    if let Some(id) = id {
        fields.push(("tagid", id.to_string()));
    }
    if !on {
        fields.push(("withdraw", "1".to_string()));
    }
    match web.post_form_text("https://store.steampowered.com/tagdata/tagapp", &fields, &format!("https://store.steampowered.com/app/{appid}/")).await {
        Ok((200, body)) => {
            let v: serde_json::Value = serde_json::from_str(&body).unwrap_or_default();
            v["name"].as_str().filter(|n| !n.is_empty()).map(str::to_string).ok_or_else(|| tr!("Steam не принял метку", "Steam did not accept the tag").to_string())
        }
        Ok((status, _)) => Err(trf!("Steam ответил кодом {status}", "Steam answered with code {status}")),
        Err(e) => Err(trf!("нет связи со Steam: {e:#}", "no connection to Steam: {e:#}")),
    }
}

pub async fn load(c: &SteamClient, appid: u32) -> Result<StorePage, String> {
    let web = crate::webapi::web_session(c).await?;
    let html = web
        .get_text(&format!("https://store.steampowered.com/app/{appid}/?l={}", crate::lang::steam()))
        .await
        .map_err(|e| format!("{e:#}"))?;
    Ok(parse(&html))
}

/// "Follow" on the game page: its announcements come to the activity feed.
pub async fn follow(c: &SteamClient, appid: u32, on: bool) -> Result<(), String> {
    let web = crate::webapi::web_session(c).await?;
    let mut fields = vec![("sessionid", web.sessionid().to_string()), ("appid", appid.to_string())];
    if !on {
        fields.push(("unfollow", "1".to_string()));
    }
    let page = format!("https://store.steampowered.com/app/{appid}/");
    match web.post_form_text("https://store.steampowered.com/explore/followgame/", &fields, &page).await {
        Ok((200, body)) if body.trim() != "false" => Ok(()),
        Ok((200, _)) => Err(tr!("Steam отказал", "Steam refused").into()),
        Ok((status, _)) => Err(trf!("Steam ответил кодом {status}", "Steam answered with code {status}")),
        Err(e) => Err(trf!("нет связи со Steam: {e:#}", "no connection to Steam: {e:#}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: &str = r##"<img src="https://shared.akamai.steamstatic.com/a/page_bg_raw.jpg?t=1" class="gameColor" alt="">
<div id="userReviews" class="user_reviews">
<a class="user_reviews_summary_row" href="#" data-tooltip-html="98% of 1,733"><div class="subtitle column">Recent Reviews:</div>
<div class="summary column"><span class="game_review_summary positive">Overwhelmingly Positive</span>
<span class="responsive_hidden"> (1,733) </span></div></a>
<a class="user_reviews_summary_row" href="#"><div class="subtitle column all">English Reviews:</div>
<div class="summary column"><span class="game_review_summary mixed">Mixed</span><span class="responsive_hidden">(5)</span></div></a></div>
<div class="release_date"></div>
<div id="queueBtnFollow"><button class="btn queue_btn_inactive" style="display: none;"><span>Follow</span></button>
<button class="btn queue_btn_active" style=""><span>Following</span></button></div>
<div class="recommendation_area" id="recommendation_success"><div class="reviewDate">You reviewed this game on 28 Nov, 2019(Updated: 29 Nov, 2019)</div>
<img src="https://store.akamai.steamstatic.com/icon_thumbsUp.png"><div class="reviewPostedDescription"> Visible. </div>
<a href="https://steamcommunity.com/profiles/76561198000000000/recommended/620?snr=1"><span>View</span></a></div>
<div id="purchaseOptionsContent"></div>
<div class="communitylink_points_shop_images"><a class="communitylink_points_shop_item" href="x"><img class="" title=":cube:" src="https://shared.akamai.steamstatic.com/i.png"></a>
<a class="communitylink_points_shop_item communitylink_achivement_plusmore" href="x">View all (17)</a></div>
<table class="game_language_options"><tr><th></th></tr><tr><td class="e">English</td><td><span>&#10004;</span></td><td></td><td><span>&#10004;</span></td></tr></table>
<div data-featuretarget="storeitems-carousel" data-props="{&quot;title&quot;:&quot;Mods&quot;,&quot;appIDs&quot;:[1,2],&quot;navKey&quot;:&quot;more_mods_from_game&quot;}"></div>
<div data-featuretarget="creatorhome-carousel" data-props="{&quot;title&quot;:&quot;More from Valve&quot;,&quot;appIDs&quot;:[400,570]}"></div>
<div class="no_curators_followed">4,354 Curators have reviewed this product. Click <a href="x">here</a></div>
<div data-featuretarget="appreviews" data-props="{&quot;summary_options&quot;:{&quot;summaryRecent&quot;:{&quot;nReviews&quot;:200,&quot;nReviewsPositive&quot;:150}},&quot;filter_options&quot;:{&quot;nReviewsPositive&quot;:9,&quot;nReviewsNegative&quot;:1,&quot;rgLanguageOutliers&quot;:[{&quot;strLanguage&quot;:&quot;english&quot;,&quot;nReviews&quot;:10,&quot;nReviewsPositive&quot;:9}]}}"></div>"##;

    #[test]
    fn reads_the_page() {
        let p = parse(PAGE);
        assert!(p.background.ends_with("page_bg_raw.jpg?t=1"));
        assert_eq!(p.verdicts.len(), 2);
        assert_eq!((p.verdicts[0].label.as_str(), p.verdicts[0].verdict.as_str(), p.verdicts[0].count.as_str()), ("Recent Reviews:", "Overwhelmingly Positive", "(1,733)"));
        assert!(p.following);
        let m = p.my_review.unwrap();
        assert!(m.positive && m.title.contains("2019 (Updated") && m.url.ends_with("/recommended/620"));
        assert_eq!((p.points.len(), p.points_total), (1, 17));
        assert_eq!(p.languages, vec![("English".to_string(), [true, false, true])]);
        assert_eq!((p.mods.ids.len(), p.maker.title.as_str(), p.curators), (2, "More from Valve", 4354));
        assert_eq!((p.recent.percent(), p.kinds, p.by_language[0].1.all), (75, (9, 1), 10));
    }

    #[test]
    fn garbage_gives_an_empty_page() {
        assert_eq!(parse(""), StorePage::default());
        for cut in (0..PAGE.len()).step_by(37).filter(|i| PAGE.is_char_boundary(*i)) {
            parse(&PAGE[..cut]);
        }
        assert!(!parse(&PAGE.replace("style=\"display: none;\"", "style=\"\"")).following);
    }

    #[tokio::test]
    #[ignore]
    async fn store_page_live() {
        let mut c = SteamClient::new();
        c.restore_session().await.unwrap();
        for id in [620, 1_145_360, 730] {
            let p = load(&c, id).await.unwrap();
            println!(
                "{id}: background {}, verdicts {:?}, following {}, own review {}, points {}/{}, languages {}, mods {}, maker {:?} {}, similar {}, curators {}, total {:?}, languages of reviews {}",
                !p.background.is_empty(), p.verdicts.iter().map(|v| (&v.verdict, &v.count)).collect::<Vec<_>>(), p.following, p.my_review.is_some(),
                p.points.len(), p.points_total, p.languages.len(), p.mods.ids.len(), p.maker.title, p.maker.ids.len(), p.similar.ids.len(), p.curators, p.total, p.by_language.len()
            );
            assert!(!p.background.is_empty() && !p.verdicts.is_empty());
        }
    }
}
