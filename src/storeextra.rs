//! More of the Steam store, after SteamInRust (MIT, github.com/madonchik123/SteamInRust):
//! search suggestions while typing, the mature content warning, price history from IsThereAnyDeal
//! (with the user's own free key) and the "can this be gifted to that friend" check.

use std::collections::HashMap;

/// A game suggested while typing in the store search.
#[derive(Clone, Debug)]
pub struct Suggestion {
    pub appid: u32,
    pub name: String,
    /// Price as text ("" - free or unknown).
    pub price: String,
    pub image: String,
}

fn http() -> Result<reqwest::Client, String> {
    steam::core::net::steam_web_client().map_err(|e| format!("{e:#}"))
}

/// Steam's own suggestions endpoint (what the store's search box uses): store.steampowered.com/api/storesearch.
pub async fn suggest(term: &str, cc: &str) -> Result<Vec<Suggestion>, String> {
    let url = format!(
        "https://store.steampowered.com/api/storesearch/?term={}&cc={cc}&l={}",
        crate::util::urlencode(term),
        crate::lang::steam()
    );
    let v: serde_json::Value = http()?.get(url).send().await.map_err(|e| format!("{e:#}"))?.json().await.map_err(|e| format!("{e:#}"))?;
    Ok(parse_suggest(&v))
}

pub fn parse_suggest(v: &serde_json::Value) -> Vec<Suggestion> {
    v["items"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|i| i["type"].as_str() == Some("app"))
        .filter_map(|i| {
            let appid = i["id"].as_u64()? as u32;
            let price = match &i["price"] {
                p if p.is_object() => {
                    let (fin, cur) = (p["final"].as_u64().unwrap_or(0), p["currency"].as_str().unwrap_or(""));
                    money(fin, cur)
                }
                _ => String::new(),
            };
            Some(Suggestion {
                appid,
                name: i["name"].as_str()?.to_string(),
                price,
                image: i["tiny_image"].as_str().unwrap_or("").to_string(),
            })
        })
        .take(8)
        .collect()
}

/// Cents and an ISO currency -> "12,49 USD" (no locale tables: the code is unambiguous).
pub fn money(cents: u64, cur: &str) -> String {
    let whole = cents / 100;
    let frac = cents % 100;
    let sep = if crate::lang::code() == "en" { '.' } else { ',' };
    if frac == 0 { format!("{whole} {cur}") } else { format!("{whole}{sep}{frac:02} {cur}") }
}

/// Content the user may not want to see: adults-only content descriptors or the matching store
/// tags, or an age of 18 (the store page asks first, as Steam does).
pub fn is_mature(a: &steam::steam_client::StoreAppInfo) -> bool {
    // Store tags: 12095 Sexual Content, 6650 Nudity, 24904 NSFW.
    const TAGS: [u32; 3] = [12095, 6650, 24904];
    a.tags.iter().any(|t| TAGS.contains(&t.id)) || a.required_age >= 18
}

// ---------------------------------------------------------------- gifts

/// Steam refuses a gift when the game is much cheaper in the friend's region than in yours.
/// Valve does not document the rule; players consistently report about 10% (compared in a common
/// currency). It is an estimate: Steam decides at checkout.
pub const GIFT_LIMIT: f64 = 0.10;

#[derive(Clone, Debug, PartialEq)]
pub enum Verdict {
    Ok,
    Blocked,
    /// No country on the friend's profile, no price there or no exchange rate.
    Unknown(String),
}

#[derive(Clone, Debug)]
pub struct GiftCheck {
    pub country: Option<String>,
    pub yours: Option<(u64, String)>,
    pub theirs: Option<(u64, String)>,
    /// Their price compared with yours, percent (-25 = 25% cheaper there).
    pub difference: Option<f64>,
    pub verdict: Verdict,
}

/// The two-letter country of a public profile (its flag), if set.
async fn profile_country(steamid: u64) -> Result<Option<String>, String> {
    let html = http()?
        .get(format!("https://steamcommunity.com/profiles/{steamid}/"))
        .send()
        .await
        .map_err(|e| format!("{e:#}"))?
        .text()
        .await
        .map_err(|e| format!("{e:#}"))?;
    Ok(country_from_profile(&html))
}

pub fn country_from_profile(html: &str) -> Option<String> {
    html.split("countryflags/")
        .nth(1)
        .and_then(|rest| rest.split('.').next())
        .filter(|c| c.len() == 2 && c.chars().all(|ch| ch.is_ascii_alphabetic()))
        .map(|c| c.to_uppercase())
}

/// The game's price before discounts in a country: (cents, currency).
async fn base_price(appid: u32, cc: &str) -> Result<Option<(u64, String)>, String> {
    let url = format!("https://store.steampowered.com/api/appdetails?appids={appid}&cc={cc}&filters=price_overview");
    let v: serde_json::Value = http()?.get(url).send().await.map_err(|e| format!("{e:#}"))?.json().await.map_err(|e| format!("{e:#}"))?;
    let p = &v[appid.to_string()]["data"]["price_overview"];
    Ok(p["initial"].as_u64().zip(p["currency"].as_str().map(str::to_string)))
}

/// Units of each currency per US dollar (free public services, no key; nothing about the user is sent).
/// The second one is asked only when the first does not answer; it does not know RUB, UAH and KZT.
async fn usd_rates() -> Result<HashMap<String, f64>, String> {
    let mut first = None;
    for url in ["https://open.er-api.com/v6/latest/USD", "https://allratestoday.com/api/open/latest/USD"] {
        match rates_from(url).await {
            Ok(r) => return Ok(r),
            Err(e) => first = first.or(Some(e)),
        }
    }
    Err(first.unwrap_or_default())
}

async fn rates_from(url: &str) -> Result<HashMap<String, f64>, String> {
    let r = http()?.get(url).send().await.and_then(|r| r.error_for_status()).map_err(|e| format!("{e:#}"))?;
    parse_rates(&r.json().await.map_err(|e| format!("{e:#}"))?)
}

fn parse_rates(v: &serde_json::Value) -> Result<HashMap<String, f64>, String> {
    let rates: HashMap<String, f64> = v["rates"].as_object().map(|m| m.iter().filter_map(|(k, r)| r.as_f64().filter(|r| *r > 0.0).map(|r| (k.clone(), r))).collect()).unwrap_or_default();
    if rates.is_empty() {
        return Err(tr!("нет курса валюты", "no exchange rate").into());
    }
    Ok(rates)
}

pub async fn gift_check(appid: u32, my_cc: &str, friend: u64) -> Result<GiftCheck, String> {
    let country = profile_country(friend).await.unwrap_or(None);
    let mut check = GiftCheck { country: country.clone(), yours: None, theirs: None, difference: None, verdict: Verdict::Unknown(String::new()) };
    let Some(cc) = country else {
        check.verdict = Verdict::Unknown(tr!("у друга в профиле не указана страна", "the friend's profile shows no country").into());
        return Ok(check);
    };
    check.yours = base_price(appid, my_cc).await?;
    check.theirs = base_price(appid, &cc).await?;
    let (Some((mine, my_cur)), Some((theirs, their_cur))) = (check.yours.clone(), check.theirs.clone()) else {
        check.verdict = Verdict::Unknown(tr!("нет цены в одном из регионов", "no price in one of the regions").into());
        return Ok(check);
    };
    let rates = if my_cur == their_cur { HashMap::new() } else { usd_rates().await.unwrap_or_default() };
    check.difference = compare(mine, &my_cur, theirs, &their_cur, &rates);
    check.verdict = match check.difference {
        Some(d) if d < -GIFT_LIMIT * 100.0 => Verdict::Blocked,
        Some(_) => Verdict::Ok,
        None => Verdict::Unknown(tr!("нет курса валюты", "no exchange rate").into()),
    };
    Ok(check)
}

/// Their price vs yours in percent, both converted to dollars.
pub fn compare(mine: u64, my_cur: &str, theirs: u64, their_cur: &str, usd_rates: &HashMap<String, f64>) -> Option<f64> {
    let usd = |cents: u64, cur: &str| -> Option<f64> {
        if cur == "USD" {
            return Some(cents as f64);
        }
        usd_rates.get(cur).filter(|r| **r > 0.0).map(|r| cents as f64 / r)
    };
    let (a, b) = if my_cur == their_cur { (mine as f64, theirs as f64) } else { (usd(mine, my_cur)?, usd(theirs, their_cur)?) };
    (a > 0.0).then(|| (b - a) / a * 100.0)
}

// ---------------------------------------------------------------- price history (IsThereAnyDeal)

const ITAD: &str = "https://api.isthereanydeal.com";
/// IsThereAnyDeal's shop id for Steam.
const ITAD_STEAM: u32 = 61;

#[derive(Clone, Debug)]
pub struct PricePoint {
    pub time: u64,
    pub price: f64,
    pub regular: f64,
    pub cut: u32,
}

#[derive(Clone, Debug, Default)]
pub struct PriceHistory {
    pub points: Vec<PricePoint>,
    pub currency: String,
    /// All-time low on Steam: (price, unix time).
    pub low: Option<(f64, u64)>,
    pub url: Option<String>,
}

pub async fn price_history(key: &str, appid: u32, cc: &str) -> Result<PriceHistory, String> {
    let e = |e: reqwest::Error| format!("{:#}", e.without_url());
    let h = http()?;
    let lookup: serde_json::Value = h
        .get(format!("{ITAD}/games/lookup/v1"))
        .query(&[("key", key), ("appid", &appid.to_string())])
        .send()
        .await
        .map_err(e)?
        .error_for_status()
        .map_err(e)?
        .json()
        .await
        .map_err(e)?;
    if lookup["found"].as_bool() != Some(true) {
        return Err(tr!("IsThereAnyDeal не знает эту игру", "IsThereAnyDeal does not know this game").into());
    }
    let id = lookup["game"]["id"].as_str().unwrap_or_default().to_string();
    let url = lookup["game"]["urls"]["game"].as_str().map(str::to_string);
    let country = cc.to_uppercase();
    let raw: serde_json::Value = h
        .get(format!("{ITAD}/games/history/v2"))
        .query(&[("key", key), ("id", &id), ("country", &country), ("shops", &ITAD_STEAM.to_string()), ("since", "2015-01-01T00:00:00Z")])
        .send()
        .await
        .map_err(e)?
        .error_for_status()
        .map_err(e)?
        .json()
        .await
        .map_err(e)?;
    let lows: serde_json::Value = h
        .post(format!("{ITAD}/games/storelow/v2"))
        .query(&[("key", key), ("country", &country), ("shops", &ITAD_STEAM.to_string())])
        .json(&[&id])
        .send()
        .await
        .map_err(e)?
        .error_for_status()
        .map_err(e)?
        .json()
        .await
        .map_err(e)?;
    let mut hist = parse_history(&raw, &lows);
    hist.url = url;
    Ok(hist)
}

pub fn parse_history(raw: &serde_json::Value, lows: &serde_json::Value) -> PriceHistory {
    let mut currency = String::new();
    let mut points: Vec<PricePoint> = raw
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|r| {
            let d = &r["deal"];
            let price = d["price"]["amount"].as_f64()?;
            currency = d["price"]["currency"].as_str().unwrap_or("").to_string();
            Some(PricePoint {
                time: parse_time(r["timestamp"].as_str()?)?,
                price,
                regular: d["regular"]["amount"].as_f64().unwrap_or(price),
                cut: d["cut"].as_u64().unwrap_or(0) as u32,
            })
        })
        .collect();
    points.sort_by_key(|p| p.time);
    let lowest = lows
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|l| l["lows"].as_array().into_iter().flatten())
        .find(|l| l["shop"]["id"].as_u64() == Some(ITAD_STEAM as u64));
    if currency.is_empty() {
        currency = lowest.and_then(|l| l["price"]["currency"].as_str()).unwrap_or("").to_string();
    }
    let low = lowest.and_then(|l| Some((l["price"]["amount"].as_f64()?, l["timestamp"].as_str().and_then(parse_time).unwrap_or(0))));
    PriceHistory { points, currency, low, url: None }
}

/// "2022-12-27T11:21:08+01:00" -> unix seconds (UTC).
pub fn parse_time(s: &str) -> Option<u64> {
    chrono::DateTime::parse_from_rfc3339(s).ok().map(|t| t.timestamp().max(0) as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Both sources of rates answer with "rates"; zeros and text are not rates.
    #[test]
    fn exchange_rates() {
        let r = parse_rates(&serde_json::json!({ "result": "success", "rates": { "EUR": 0.9, "UAH": 42, "BAD": 0, "TXT": "1" } })).unwrap();
        assert_eq!((r.len(), r["EUR"], r["UAH"]), (2, 0.9, 42.0));
        assert!(parse_rates(&serde_json::json!({ "error": "limit" })).is_err());
        assert!(parse_rates(&serde_json::json!({ "rates": {} })).is_err());
    }

    #[test]
    fn suggestions() {
        let v: serde_json::Value = serde_json::from_str(
            r#"{"total":2,"items":[{"type":"app","name":"Half-Life","id":70,"price":{"currency":"USD","initial":999,"final":249},"tiny_image":"https://x/70.jpg"},
            {"type":"sub","name":"Pack","id":1},{"type":"app","name":"Free","id":5}]}"#,
        )
        .unwrap();
        let s = parse_suggest(&v);
        assert_eq!(s.len(), 2);
        assert_eq!((s[0].appid, s[0].image.as_str()), (70, "https://x/70.jpg"));
        assert!(s[0].price.starts_with("2") && s[0].price.ends_with("49 USD"));
        assert_eq!(s[1].price, "");
    }

    #[test]
    fn ten_percent_rule() {
        let rates: HashMap<String, f64> = [("KZT".to_string(), 500.0)].into();
        assert!(compare(500_000, "KZT", 1000, "USD", &rates).unwrap().abs() < 0.01);
        let d = compare(1000, "USD", 600, "USD", &rates).unwrap();
        assert!((d + 40.0).abs() < 0.01);
        assert_eq!(compare(1000, "USD", 100, "XYZ", &rates), None);
    }

    #[test]
    fn flag_country() {
        assert_eq!(country_from_profile(r#"<img class="profile_flag" src="https://x/images/countryflags/ua.gif">"#).as_deref(), Some("UA"));
        assert_eq!(country_from_profile("no flag here"), None);
    }

    #[test]
    fn itad_times_and_history() {
        assert_eq!(parse_time("1970-01-01T00:00:00+00:00"), Some(0));
        assert_eq!(parse_time("2022-12-27T11:21:08+01:00"), Some(1_672_136_468));
        let raw: serde_json::Value = serde_json::from_str(
            r#"[{"timestamp":"2023-01-02T00:00:00+00:00","deal":{"price":{"amount":5.0,"currency":"USD"},"regular":{"amount":10.0},"cut":50}},
               {"timestamp":"2022-01-01T00:00:00+00:00","deal":{"price":{"amount":10.0,"currency":"USD"},"regular":{"amount":10.0},"cut":0}},
               {"timestamp":"2022-06-01T00:00:00+00:00","deal":null}]"#,
        )
        .unwrap();
        let lows: serde_json::Value = serde_json::from_str(r#"[{"lows":[{"shop":{"id":61},"price":{"amount":4.0},"timestamp":"2021-01-01T00:00:00+00:00"}]}]"#).unwrap();
        let h = parse_history(&raw, &lows);
        assert_eq!(h.points.len(), 2);
        assert!(h.points[0].time < h.points[1].time);
        assert_eq!(h.currency, "USD");
        assert_eq!(h.low.map(|l| l.0), Some(4.0));
    }
}

// ---------------------------------------------------------------- bundles and packages

const GET_ITEMS: &str = "https://api.steampowered.com/IStoreBrowseService/GetItems/v1/";
const ASSETS: &str = "https://shared.akamai.steamstatic.com/store_item_assets/";

/// One thing in a bundle (a package) or in a package (a game).
#[derive(Clone, Debug, Default)]
pub struct OfferPart {
    pub apps: Vec<u32>,
    pub name: String,
    pub art: String,
    pub price: String,
}

/// A bundle's or package's page: what is in it and what it costs.
#[derive(Clone, Debug, Default)]
pub struct Offer {
    pub bundle: bool,
    pub id: u32,
    pub name: String,
    pub art: String,
    pub parts: Vec<OfferPart>,
    pub price: String,
    /// The price before the discount ("" - no discount).
    pub before: String,
    pub discount_pct: u32,
    /// Sold only whole, even to someone who owns part of it.
    pub as_set: bool,
}

/// The full address of a store picture.
pub(crate) fn asset(path: &str, file: &str) -> String {
    format!("{ASSETS}{}", path.replace("${FILENAME}", file))
}

fn header_art(appid: u32) -> String {
    format!("https://cdn.akamai.steamstatic.com/steam/apps/{appid}/header.jpg")
}

fn art_of(i: &serde_json::Value) -> Option<String> {
    let a = &i["assets"];
    let file = a["main_capsule"].as_str().or(a["header"].as_str())?;
    Some(asset(a["asset_url_format"].as_str()?, file))
}

pub(crate) async fn store_items(ids: serde_json::Value, data: serde_json::Value, cc: &str) -> Result<Vec<serde_json::Value>, String> {
    let input = serde_json::json!({
        "ids": ids,
        "context": { "language": crate::lang::steam(), "country_code": cc.to_uppercase() },
        "data_request": data,
    });
    let v: serde_json::Value = http()?
        .get(GET_ITEMS)
        .query(&[("input_json", input.to_string())])
        .send()
        .await
        .map_err(|e| format!("{e:#}"))?
        .json()
        .await
        .map_err(|e| format!("{e:#}"))?;
    Ok(v["response"]["store_items"].as_array().cloned().unwrap_or_default())
}

pub async fn offer(bundle: bool, id: u32, cc: &str) -> Result<Offer, String> {
    let key = if bundle { "bundleid" } else { "packageid" };
    let items = store_items(
        serde_json::json!([{ key: id }]),
        serde_json::json!({ "include_assets": true, "include_basic_info": true, "include_all_purchase_options": true, "include_included_items": true }),
        cc,
    )
    .await?;
    let item = items.into_iter().next().filter(|i| i["name"].as_str().is_some_and(|n| !n.is_empty())).ok_or_else(|| tr!("Steam не отдал этот набор (возможно, он не продается в вашем регионе)", "Steam did not return this item (it may not be sold in your region)").to_string())?;
    let mut o = parse_offer(bundle, id, &item);
    // Included items come without pictures: ask for the games' own art (the page works without it).
    let apps: Vec<u32> = o.parts.iter().filter_map(|p| p.apps.first().copied()).collect();
    for chunk in apps.chunks(100) {
        let ids: Vec<_> = chunk.iter().map(|a| serde_json::json!({ "appid": a })).collect();
        let Ok(found) = store_items(serde_json::Value::Array(ids), serde_json::json!({ "include_assets": true }), cc).await else { break };
        for p in &mut o.parts {
            let Some(first) = p.apps.first() else { continue };
            if let Some(art) = found.iter().find(|i| i["id"].as_u64() == Some(*first as u64)).and_then(|i| {
                let a = &i["assets"];
                Some(asset(a["asset_url_format"].as_str()?, a["header"].as_str()?))
            }) {
                p.art = art;
            }
        }
    }
    Ok(o)
}

pub fn parse_offer(bundle: bool, id: u32, i: &serde_json::Value) -> Offer {
    let first_app = i["included_appids"].as_array().and_then(|a| a.first()).and_then(|x| x.as_u64()).unwrap_or(0) as u32;
    let part = |p: &serde_json::Value, in_bundle: bool| -> OfferPart {
        let mut apps: Vec<u32> = p["included_appids"].as_array().into_iter().flatten().filter_map(|x| x.as_u64()).map(|x| x as u32).collect();
        if apps.is_empty() {
            if let Some(a) = p["appid"].as_u64().filter(|a| *a != 0) {
                apps.push(a as u32);
            } else if !in_bundle {
                if let Some(a) = p["id"].as_u64().filter(|a| *a != 0) {
                    apps.push(a as u32);
                }
            }
        }
        OfferPart {
            art: apps.first().map(|a| header_art(*a)).unwrap_or_default(),
            apps,
            name: p["name"].as_str().unwrap_or("").to_string(),
            price: p["best_purchase_option"]["formatted_final_price"].as_str().unwrap_or("").to_string(),
        }
    };
    let inc = &i["included_items"];
    let packages = inc["included_packages"].as_array().cloned().unwrap_or_default();
    let parts: Vec<OfferPart> = if bundle && !packages.is_empty() {
        // Steam also lists a bundle's packages for other regions, without a name or price.
        packages.iter().map(|p| part(p, true)).filter(|p| !p.name.is_empty()).collect()
    } else {
        inc["included_apps"].as_array().into_iter().flatten().map(|p| part(p, false)).collect()
    };
    let o = &i["best_purchase_option"];
    let pct = |k: &str| o[k].as_u64().unwrap_or(0) as u32;
    let discount_pct = [pct("combined_discount_pct"), pct("discount_pct"), pct("bundle_discount_pct")].into_iter().find(|d| *d > 0).unwrap_or(0);
    let before = o["formatted_price_before_bundle_discount"].as_str().or(o["formatted_original_price"].as_str()).unwrap_or("").to_string();
    Offer {
        bundle,
        id,
        name: i["name"].as_str().unwrap_or("").to_string(),
        art: art_of(i).unwrap_or_else(|| if first_app > 0 { header_art(first_app) } else { String::new() }),
        parts,
        price: o["formatted_final_price"].as_str().unwrap_or("").to_string(),
        before: if discount_pct > 0 { before } else { String::new() },
        discount_pct,
        as_set: o["must_purchase_as_set"].as_bool().unwrap_or(false),
    }
}

#[cfg(test)]
mod offer_tests {
    #[test]
    fn bundle_parts() {
        let v: serde_json::Value = serde_json::from_str(
            r#"{"id":232,"name":"Valve Complete","included_appids":[10,70],
            "assets":{"asset_url_format":"steam/bundles/232/${FILENAME}?t=1","header":"header.jpg"},
            "best_purchase_option":{"formatted_final_price":"$50.00","formatted_price_before_bundle_discount":"$100.00","bundle_discount_pct":50,"must_purchase_as_set":false},
            "included_items":{"included_packages":[{"id":7,"name":"Half-Life","included_appids":[70],"best_purchase_option":{"formatted_final_price":"$9.99"}},{"id":8,"name":""}]}}"#,
        )
        .unwrap();
        let o = super::parse_offer(true, 232, &v);
        assert_eq!(o.parts.len(), 1);
        assert_eq!(o.parts[0].apps, vec![70]);
        assert_eq!((o.discount_pct, o.before.as_str(), o.price.as_str()), (50, "$100.00", "$50.00"));
        assert!(o.art.ends_with("steam/bundles/232/header.jpg?t=1"));
    }
}

// ---------------------------------------------------------------- curators

/// A Steam curator: its group (clan) number, name, picture, how many follow it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CuratorInfo {
    pub id: u64,
    pub name: String,
    pub avatar: String,
    pub description: String,
    pub followers: u64,
    pub reviews: u64,
}

/// One game a curator wrote about. verdict: 0 recommended, 1 not recommended, 2 informational.
#[derive(Clone, Debug, PartialEq)]
pub struct Pick {
    pub appid: u32,
    pub name: String,
    pub art: String,
    pub verdict: u8,
    pub blurb: String,
    pub date: String,
    pub price: String,
}

fn between<'a>(s: &'a str, start: &str, end: &str) -> Option<&'a str> {
    let rest = &s[s.find(start)? + start.len()..];
    Some(&rest[..rest.find(end)?])
}

fn digits(s: &str) -> u64 {
    s.chars().filter(char::is_ascii_digit).collect::<String>().parse().unwrap_or(0)
}

fn text(s: &str) -> String {
    crate::store::plain_text(s).trim().to_string()
}

async fn get_text(url: &str) -> Result<String, String> {
    http()?.get(url).send().await.map_err(|e| format!("{e:#}"))?.text().await.map_err(|e| format!("{e:#}"))
}

/// The most followed curators (Steam's list page carries them as a script variable).
pub async fn top_curators(cc: &str) -> Result<Vec<CuratorInfo>, String> {
    let url = format!("https://store.steampowered.com/curators/ajaxgetcurators/render/?start=0&count=50&l={}&cc={cc}", crate::lang::steam());
    let v: serde_json::Value = serde_json::from_str(&get_text(&url).await?).map_err(|e| e.to_string())?;
    Ok(parse_top(v["results_html"].as_str().unwrap_or("")))
}

pub fn parse_top(page: &str) -> Vec<CuratorInfo> {
    let Some(i) = page.find("g_rgTopCurators") else { return Vec::new() };
    let Some(eq) = page[i..].find('=') else { return Vec::new() };
    let json = page[i + eq + 1..].trim_start();
    let Some(Ok(list)) = serde_json::Deserializer::from_str(json).into_iter::<Vec<serde_json::Value>>().next() else { return Vec::new() };
    list.into_iter()
        .filter_map(|c| {
            let id = match &c["clanID"] {
                serde_json::Value::String(s) => s.parse().ok()?,
                v => v.as_u64()?,
            };
            let hash = c["strAvatarHash"].as_str().unwrap_or("");
            Some(CuratorInfo {
                id,
                name: text(c["name"].as_str().unwrap_or("")),
                avatar: if hash.is_empty() { String::new() } else { format!("https://avatars.fastly.steamstatic.com/{hash}_full.jpg") },
                description: text(c["curator_description"].as_str().unwrap_or("")),
                followers: c["total_followers"].as_u64().unwrap_or(0),
                reviews: c["total_reviews"].as_u64().unwrap_or(0),
            })
        })
        .collect()
}

pub async fn curator(id: u64, cc: &str) -> Result<CuratorInfo, String> {
    let page = get_text(&format!("https://store.steampowered.com/curator/{id}/?l={}&cc={cc}", crate::lang::steam())).await?;
    parse_curator(&page, id).ok_or_else(|| tr!("Страница куратора не открылась", "The curator page did not open").to_string())
}

pub fn parse_curator(page: &str, id: u64) -> Option<CuratorInfo> {
    let head = &page[page.find("curator_name")?..];
    let name = text(between(&head[head.find("<a")?..], ">", "</a>")?);
    if name.is_empty() {
        return None;
    }
    Some(CuratorInfo {
        id,
        name,
        avatar: between(page, "class=\"curator_avatar\" src=\"", "\"").unwrap_or_default().to_string(),
        description: between(page, "og:description\" content=\"", "\"").map(text).unwrap_or_default(),
        followers: between(page, &format!("CuratorNumFollowers_{id}\">"), "<").map(digits).unwrap_or(0),
        reviews: between(page, "\"total_count\":", ",").map(digits).unwrap_or(0),
    })
}

/// A curator's reviews, newest first: `count` from `start`, and how many there are.
pub async fn curator_picks(id: u64, start: u32, cc: &str) -> Result<(Vec<Pick>, u64), String> {
    let url = format!(
        "https://store.steampowered.com/curator/{id}/ajaxgetfilteredrecommendations/render/?query=&start={start}&count=20&tagids=&sort=recent&types=0&l={}&cc={cc}",
        crate::lang::steam()
    );
    let v: serde_json::Value = serde_json::from_str(&get_text(&url).await?).map_err(|e| e.to_string())?;
    Ok((parse_picks(v["results_html"].as_str().unwrap_or("")), v["total_count"].as_u64().unwrap_or(0)))
}

pub fn parse_picks(fragment: &str) -> Vec<Pick> {
    fragment
        .split("class=\"recommendation\"")
        .skip(1)
        .filter_map(|c| {
            let appid = between(c, "data-ds-appid=\"", "\"")?.parse().ok()?;
            let verdict = if c.contains("ico_curator_up") || c.contains("color_recommended") {
                0
            } else if c.contains("ico_curator_down") || c.contains("color_not_recommended") {
                1
            } else {
                2
            };
            Some(Pick {
                appid,
                name: between(c, "alt=\"", "\"").map(text).unwrap_or_default(),
                art: between(c, "<img src=\"", "\"").unwrap_or_default().to_string(),
                verdict,
                blurb: between(c, "recommendation_desc\">", "</div>").map(text).unwrap_or_default(),
                date: between(c, "curator_review_date\">", "<").map(text).unwrap_or_default(),
                price: between(c, "discount_final_price\">", "<").map(text).unwrap_or_default(),
            })
        })
        .collect()
}

/// From the store's dynamicstore/userdata: the curators you follow (id -> name) and, per game,
/// the followed curators who recommend it (Steam's 0 = recommended).
pub fn parse_followed(v: &serde_json::Value) -> (HashMap<u64, String>, HashMap<u32, Vec<u64>>) {
    let followed = v["rgCurators"]
        .as_object()
        .map(|m| m.iter().filter_map(|(k, c)| Some((k.parse().ok()?, c["name"].as_str().unwrap_or("").to_string()))).collect())
        .unwrap_or_default();
    let mut recommends = HashMap::new();
    if let Some(apps) = v["rgCurations"].as_object() {
        for (app, curators) in apps {
            let (Ok(app), Some(curators)) = (app.parse::<u32>(), curators.as_object()) else { continue };
            let who: Vec<u64> = curators.iter().filter(|(_, k)| k.as_i64() == Some(0)).filter_map(|(c, _)| c.parse().ok()).collect();
            if !who.is_empty() {
                recommends.insert(app, who);
            }
        }
    }
    (followed, recommends)
}

#[cfg(test)]
mod curator_tests {
    #[test]
    fn picks_and_followed() {
        let f = r#"<div class="recommendation" ><div data-ds-appid="264380"><div class="capsule"><img src="https://img/264380/header.jpg" alt="Narcissu 1st &amp; 2nd"></div></div>
        <img src='https://x/ico_curator_up.png'> <span class='color_recommended'>Recommended</span>
        <div class="recommendation_desc">A short &amp; sweet story.</div><span class="curator_review_date">3 May, 2015</span></div>"#;
        let p = super::parse_picks(f);
        assert_eq!(p.len(), 1);
        assert_eq!((p[0].appid, p[0].verdict, p[0].name.as_str()), (264380, 0, "Narcissu 1st & 2nd"));
        assert_eq!(p[0].blurb, "A short & sweet story.");
        let v: serde_json::Value = serde_json::from_str(r#"{"rgCurators":{"1850":{"name":"PC Gamer"}},"rgCurations":{"620":{"1850":0,"33":2},"440":{"33":1}}}"#).unwrap();
        let (fol, rec) = super::parse_followed(&v);
        assert_eq!(fol.get(&1850).map(String::as_str), Some("PC Gamer"));
        assert_eq!(rec.get(&620), Some(&vec![1850]));
        assert!(!rec.contains_key(&440));
        let v: serde_json::Value = serde_json::from_str(r#"{"rgCurators":[],"rgCurations":[]}"#).unwrap();
        assert!(super::parse_followed(&v).0.is_empty());
    }

    #[test]
    fn top_list() {
        let page = r#"<script>var g_rgTopCurators = [{"clanID":"1850","name":"PC Gamer","strAvatarHash":"34d4","total_followers":5,"total_reviews":7,"curator_description":"News"}];</script>"#;
        let t = super::parse_top(page);
        assert_eq!(t.len(), 1);
        assert_eq!(t[0].avatar, "https://avatars.fastly.steamstatic.com/34d4_full.jpg");
    }
}
