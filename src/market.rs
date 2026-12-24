//! Requests of Steam's new market page (December 2026; the old /market/mylistings, /market/myhistory and
//! /market/userbillinginfo answer 404). Reads: GET /market/actions?q=<action>&qp=[arguments]; changes:
//! POST /market/actions {"m": action, "mp": [arguments]}. Both wrap the answer in {"data": ...}.
//! Adapted from SteamInRust (MIT, see THIRD_PARTY.md).

use crate::util::Locked as _;
use steam::web::WebSession;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Arc;

use crate::invent::{econ_icon, id_str, num, s, Lot, MyMarket, Order};
use crate::trade::HistoryRow;

const ACTIONS: &str = "https://steamcommunity.com/market/actions";
const REFERER: &str = "https://steamcommunity.com/market/";
/// Rows per request and the most rows read (a trader's thousands of listings are not needed here).
const ROWS: usize = 100;
const MAX_ROWS: usize = 2000;

fn unclear() -> String {
    tr!("Steam прислал непонятный ответ", "Steam sent an unclear answer").into()
}

pub(crate) fn answer(status: u16, body: &str) -> Result<Value, String> {
    if status == 429 {
        return Err(tr!("Steam просит подождать (частые запросы)", "Steam asks to wait (too many requests)").into());
    }
    if status != 200 {
        return Err(trf!("Steam ответил {status}", "Steam answered {status}"));
    }
    let mut v: Value = serde_json::from_str(body).map_err(|_| unclear())?;
    Ok(match v.get_mut("data") {
        Some(d) => d.take(),
        None => v,
    })
}

pub fn query_url(action: &str, args: &[Value]) -> String {
    let qp = Value::Array(args.to_vec()).to_string();
    format!("{ACTIONS}?q={action}&qp={}&l={}", crate::util::urlencode(&qp), crate::lang::steam())
}

pub async fn query(web: &WebSession, action: &str, args: &[Value]) -> Result<Value, String> {
    let (status, body) = web
        .get_raw(&query_url(action, args), &[("x-valve-request-type", "queryAction"), ("Referer", REFERER)])
        .await
        .map_err(|e| format!("{e:#}"))?;
    answer(status, &body)
}

/// A change on the market. Never repeated: it writes.
async fn mutate(web: &WebSession, action: &str, id: &str) -> Result<(), String> {
    // Ids are numbers: anything else does not go into the request.
    let id: u64 = id.parse().map_err(|_| unclear())?;
    change(web, action, json!([id])).await
}

async fn change(web: &WebSession, action: &str, args: Value) -> Result<(), String> {
    let body = json!({ "m": action, "mp": args }).to_string().into_bytes();
    let (status, body) = web
        .post_raw(ACTIONS, "application/json; charset=utf-8", body, REFERER, &[("x-valve-request-type", "mutationAction")])
        .await
        .map_err(|e| format!("{e:#}"))?;
    let v = answer(status, &body)?;
    // EResult 1 = done.
    if num(Some(&v)) == 1 || num(v.get("eResult")) == 1 {
        Ok(())
    } else {
        Err(tr!("Steam не подтвердил действие", "Steam did not confirm the action").into())
    }
}

pub async fn cancel_listing(web: &WebSession, id: &str) -> Result<(), String> {
    mutate(web, "CancelSellListing", id).await
}

pub async fn cancel_order(web: &WebSession, id: &str) -> Result<(), String> {
    mutate(web, "CancelBuyOrder", id).await
}

/// Items of a list answer and how many there are in all.
pub(crate) fn items(v: &Value) -> Result<(&[Value], usize), String> {
    if num(v.get("eResult")) != 1 {
        return Err(tr!("Steam отклонил запрос (попробуйте позже)", "Steam rejected the request (try later)").into());
    }
    let list = v.get("rgItems").and_then(Value::as_array).ok_or_else(unclear)?;
    Ok((list, num(v.get("cTotal")).max(0) as usize))
}

/// All pages of a list; `args` makes the arguments for a page start.
async fn all(web: &WebSession, action: &str, args: impl Fn(usize) -> Vec<Value>) -> Result<Vec<Value>, String> {
    let mut out: Vec<Value> = Vec::new();
    loop {
        let v = query(web, action, &args(out.len())).await?;
        let (list, total) = items(&v)?;
        let n = list.len();
        out.extend_from_slice(list);
        if n < ROWS || out.len() >= total.min(MAX_ROWS) {
            return Ok(out);
        }
    }
}

/// Own listings, those waiting for confirmation and buy orders.
pub async fn my_market(web: &WebSession) -> Result<MyMarket, String> {
    let of = |category: &'static str| move |start: usize| vec![json!(start), json!(ROWS), json!({ "category": category, "bGetAllData": true })];
    let mut out = MyMarket::default();
    for category in ["active", "onhold"] {
        for x in all(web, "QueryMyListings", of(category)).await? {
            // Status 17 - waiting for confirmation.
            if num(x.get("listing").unwrap_or(&x).get("status")) == 17 {
                out.to_confirm += 1;
            } else {
                out.lots.extend(lot(&x));
            }
        }
    }
    out.to_confirm += all(web, "QueryMyListings", of("pendingconfirmation")).await?.len();
    // The third argument: only the count.
    out.orders = all(web, "QueryMyBuyOrders", |start| vec![json!(start), json!(ROWS), json!(false)]).await?.iter().filter_map(order).collect();
    Ok(out)
}

/// {"listing": {...}, "description": {...}}.
fn lot(x: &Value) -> Option<Lot> {
    let l = x.get("listing").unwrap_or(x);
    let d = x.get("description").or_else(|| l.get("asset"))?;
    let receive = num(l.get("original_price").or_else(|| l.get("price")));
    let fee = match l.get("fee") {
        Some(f) => num(Some(f)),
        None => num(l.get("steam_fee")) + num(l.get("publisher_fee")),
    };
    Some(Lot {
        id: Some(id_str(l.get("listingid"))).filter(|i| !i.is_empty())?,
        appid: num(d.get("appid")) as u32,
        // market_name - with wear/quality, as on the market.
        name: Some(s(d.get("market_name"))).filter(|n| !n.is_empty()).unwrap_or_else(|| s(d.get("name"))),
        hash_name: s(d.get("market_hash_name")),
        icon: econ_icon(d.get("icon_url")),
        receive,
        pay: receive + fee,
        currency: currency(l.get("currencyid")),
    })
}

/// Listing currency code: 2000 + Steam currency.
fn currency(v: Option<&Value>) -> u32 {
    let c = num(v).max(0) as u32;
    if c > 2000 { c - 2000 } else { c }
}

fn order(x: &Value) -> Option<Order> {
    let o = x.get("order").unwrap_or(x);
    let d = x.get("description").or_else(|| o.get("description"));
    let of = |k: &str| d.map(|d| s(d.get(k))).filter(|n| !n.is_empty());
    let hash = Some(s(o.get("hash_name"))).filter(|h| !h.is_empty()).or_else(|| of("market_hash_name")).unwrap_or_default();
    Some(Order {
        id: Some(id_str(o.get("buy_orderid"))).filter(|i| !i.is_empty())?,
        appid: num(o.get("appid").or_else(|| d.and_then(|d| d.get("appid")))) as u32,
        name: of("name").unwrap_or_else(|| hash.clone()),
        icon: econ_icon(d.and_then(|d| d.get("icon_url"))),
        price: num(o.get("price")),
        // What is left to buy; without that field - the whole order.
        quantity: num(o.get("quantity_remaining").or_else(|| o.get("quantity"))).max(0) as u64,
        hash_name: hash,
    })
}

/// A page of own market history (new first) and the number of rows in all.
pub async fn history(web: &WebSession, start: u32) -> Result<(Vec<HistoryRow>, u32), String> {
    let v = query(web, "QueryMyHistory", &[json!(start), json!(50)]).await?;
    let (list, total) = items(&v)?;
    Ok((list.iter().map(history_row).collect(), total as u32))
}

/// {event_type, time_event, time_listing, listing, purchase: {paid_amount, paid_fee, added_tax, currencyid},
/// description}. Event types: 1 listed, 2 listing removed, 3 sold, 4 bought.
fn history_row(x: &Value) -> HistoryRow {
    let null = Value::Null;
    let d = x.get("description").unwrap_or(&null);
    let kind = num(x.get("event_type"));
    let day = |k: &str| {
        let t = num(x.get(k));
        // Milliseconds in the new answers, seconds before.
        let t = if t > 100_000_000_000 { t / 1000 } else { t };
        chrono::DateTime::from_timestamp(t, 0).filter(|_| t > 0).map(|t| t.with_timezone(&chrono::Local).format("%d.%m.%Y").to_string()).unwrap_or_default()
    };
    let price = x.get("purchase").filter(|p| p.is_object()).map(|p| {
        let paid = num(p.get("paid_amount"));
        // The seller gets the amount, the buyer pays it with the fees and the tax.
        let cents = if kind == 3 { paid } else { paid + num(p.get("paid_fee")) + num(p.get("added_tax")) };
        crate::invent::money(cents, currency(p.get("currencyid")))
    });
    HistoryRow {
        sign: match kind {
            3 => "-",
            4 => "+",
            _ => "",
        }
        .into(),
        name: Some(s(d.get("name"))).filter(|n| !n.is_empty()).unwrap_or_else(|| s(d.get("market_hash_name"))),
        game: s(d.get("type")),
        price: price.unwrap_or_default(),
        acted: day("time_event"),
        listed: day("time_listing"),
        who: match kind {
            1 => tr!("Лот выставлен", "Listing created"),
            2 => tr!("Лот снят", "Listing canceled"),
            3 => tr!("Продано", "Sold"),
            4 => tr!("Куплено", "Bought"),
            _ => "",
        }
        .into(),
        icon: econ_icon(d.get("icon_url")).map(|i| format!("{i}/62fx62f")).unwrap_or_default(),
    }
}

// ---------- Browsing: search, games, filters, recent sales, the page of an item ----------

/// Orders of the search.
pub const BY_NAME: u8 = 1;
pub const BY_AMOUNT: u8 = 2;
pub const BY_PRICE: u8 = 3;
pub const POPULAR: u8 = 5;

/// Results on a page (the size is Steam's).
pub const PAGE: u32 = 30;

/// One search: everything its answer depends on.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Find {
    /// 0 - items of all games.
    pub app: u32,
    pub text: String,
    pub sort: u8,
    pub asc: bool,
    /// (category, tag), as in `Facet`.
    pub filters: Vec<(String, String)>,
    /// In minimal units of the wallet currency; 0 - no limit.
    pub min: i64,
    pub max: i64,
    /// From 0.
    pub page: u32,
}

impl Default for Find {
    fn default() -> Self {
        Find { app: 0, text: String::new(), sort: POPULAR, asc: false, filters: Vec::new(), min: 0, max: 0, page: 0 }
    }
}

/// An item of a search result.
#[derive(Clone, Debug, Default)]
pub struct Hit {
    pub appid: u32,
    pub name: String,
    pub hash_name: String,
    pub app_name: String,
    /// "Rifle, Classified".
    pub kind: String,
    /// The color of the name (rarity), RRGGBB.
    pub color: String,
    pub icon: Option<String>,
    /// The cheapest listing as the buyer pays it, in the wallet currency.
    pub price_text: String,
    pub listings: u64,
}

#[derive(Clone, Debug, Default)]
pub struct Sale {
    pub hit: Hit,
    pub time: i64,
}

#[derive(Clone, Debug, Default)]
pub struct Facet {
    pub id: String,
    pub name: String,
    /// (id, name, how many, color).
    pub tags: Vec<(String, String, u64, String)>,
}

/// A game with items on the market.
#[derive(Clone, Debug, Default)]
pub struct Game {
    pub id: u32,
    pub name: String,
    pub icon: String,
}

/// What the page of an item says about it.
#[derive(Clone, Debug, Default)]
pub struct About {
    pub hit: Hit,
    pub text: String,
    /// All units are the same: bought by orders, not by single listings.
    pub commodity: bool,
}

/// A single listing of an item.
#[derive(Clone, Debug)]
pub struct Unit {
    pub lot: crate::economy::Listing,
    pub mine: bool,
    pub price_text: String,
    pub icon: Option<String>,
    /// Counter-Strike: wear 0..1 and the number of the pattern.
    pub wear: Option<f64>,
    pub pattern: Option<i64>,
    /// Pictures and names of the stickers on it.
    pub extras: Vec<(Option<String>, String)>,
}

/// A line of the watchlist.
#[derive(Clone, Debug, Default)]
pub struct Watch {
    pub id: String,
    pub name: String,
    /// The item; no hash_name - it is a saved search.
    pub hit: Hit,
    pub find: Option<Find>,
}

/// None inside - on its way.
pub type Loaded<T> = Option<Result<Arc<T>, String>>;

/// Everything loaded for the pages of the market. None inside - on its way.
#[derive(Default)]
pub struct Browse {
    /// All games and the ones Steam suggests.
    pub games: Option<Loaded<(Vec<Game>, Vec<u32>)>>,
    pub finds: HashMap<Find, Loaded<(Vec<Hit>, u32)>>,
    pub facets: HashMap<u32, Loaded<Vec<Facet>>>,
    pub sales: Option<Loaded<Vec<Sale>>>,
    pub watch: Option<Loaded<Vec<Watch>>>,
    pub about: HashMap<(u32, String), Loaded<About>>,
    /// Listings of an item: page from 0 -> (listings, how many in all).
    pub units: HashMap<(u32, String, u32), Loaded<(Vec<Unit>, u32)>>,
}

#[derive(Clone, Debug)]
pub enum BrowseCmd {
    Games,
    Find(Find),
    Facets(u32),
    Sales,
    Watch,
    /// Put an item on the watchlist / take the line with this id off it.
    WatchAdd { appid: u32, hash: String },
    WatchRemove(String),
    About { appid: u32, hash: String },
    Units { appid: u32, hash: String, page: u32 },
}

fn hit(d: &Value, app: Option<&Value>) -> Hit {
    let t = |k: &str| s(d.get(k));
    let first = |a: String, b: String| if a.is_empty() { b } else { a };
    Hit {
        appid: num(d.get("appid")) as u32,
        name: first(t("market_name"), t("name")),
        hash_name: t("market_hash_name"),
        app_name: s(app.and_then(|a| a.get("strName"))),
        kind: t("type"),
        color: t("name_color"),
        icon: econ_icon(d.get("icon_url")),
        price_text: String::new(),
        listings: 0,
    }
}

fn find_json(f: &Find, currency: u32) -> Value {
    let mut filters = serde_json::Map::new();
    for (k, v) in &f.filters {
        if let Some(a) = filters.entry(k.clone()).or_insert_with(|| json!([])).as_array_mut() {
            a.push(json!(v));
        }
    }
    let mut price = json!({ "eCurrency": currency });
    if f.min > 0 {
        price["unMin"] = json!(f.min);
    }
    if f.max > 0 {
        price["unMax"] = json!(f.max);
    }
    let mut q = json!({
        "strQuery": f.text,
        "filters": filters,
        "price": price,
        "accessoryFilters": {},
        "sort": f.sort,
        "direction": u8::from(f.asc),
        "start": f.page * PAGE,
    });
    if f.app != 0 {
        q["appid"] = json!(f.app);
    }
    q
}

/// The address of a search (the header `x-valve-request-type: queryAction` goes with it).
#[cfg(test)]
pub fn find_url(f: &Find, currency: u32) -> String {
    query_url("Search", &[find_json(f, currency)])
}

/// A search answer: the items and how many there are in all.
pub fn parse_find(v: &Value) -> Result<(Vec<Hit>, u32), String> {
    if num(v.get("eResult")) != 1 {
        return Err(tr!("Steam отклонил запрос (попробуйте позже)", "Steam rejected the request (try later)").into());
    }
    let list = v.get("results").and_then(Value::as_array).ok_or_else(unclear)?;
    let hits = list
        .iter()
        .map(|r| {
            let mut h = hit(&r["asset_description"], r.get("app"));
            h.hash_name = s(r.get("strHash"));
            if h.name.is_empty() {
                h.name = h.hash_name.clone();
            }
            h.price_text = s(r.get("strMinSellSubtotal"));
            h.listings = num(r.get("cSellOrders")).max(0) as u64;
            h
        })
        .collect();
    Ok((hits, num(v.get("total_count")).max(0) as u32))
}

fn parse_facets(body: &str) -> Result<Vec<Facet>, String> {
    let v: Value = serde_json::from_str(body).map_err(|_| unclear())?;
    let f = v["facets"].as_object().ok_or_else(unclear)?;
    Ok(f.values()
        .map(|c| {
            let mut tags: Vec<_> = c["tags"]
                .as_object()
                .into_iter()
                .flatten()
                .map(|(id, t)| (id.clone(), s(t.get("localized_name")), num(t.get("matches")).max(0) as u64, s(t.get("color"))))
                .collect();
            tags.sort_by_key(|t| std::cmp::Reverse(t.2));
            Facet { id: s(c.get("name")), name: s(c.get("localized_name")), tags }
        })
        .filter(|c| !c.id.is_empty() && !c.tags.is_empty())
        .collect())
}

fn parse_games(v: &Value) -> Result<(Vec<Game>, Vec<u32>), String> {
    let data = v["appData"].as_object().ok_or_else(unclear)?;
    let ids = |k: &str| v[k].as_array().into_iter().flatten().map(|x| num(Some(x)) as u32).collect::<Vec<_>>();
    let mut games: Vec<Game> = data.values().map(|g| Game { id: num(g.get("appid")) as u32, name: s(g.get("name")), icon: s(g.get("icon")) }).filter(|g| g.id > 0 && !g.name.is_empty()).collect();
    games.sort_by_cached_key(|g| g.name.to_lowercase());
    let top: Vec<u32> = ids("rgApps").into_iter().filter(|id| games.iter().any(|g| g.id == *id)).take(12).collect();
    Ok((games, top))
}

fn parse_sales(v: &Value) -> Result<Vec<Sale>, String> {
    let list = v["rgSales"].as_array().ok_or_else(unclear)?;
    Ok(list
        .iter()
        .map(|x| {
            let mut h = hit(&x["description"], x.get("app"));
            h.price_text = s(x.get("strSoldPrice"));
            Sale { hit: h, time: num(x.get("rtSold")) }
        })
        .filter(|x| !x.hit.hash_name.is_empty())
        .collect())
}

fn parse_about(v: &Value) -> About {
    let lines: Vec<String> = v["descriptions"].as_array().into_iter().flatten().map(|d| crate::store::plain_text(d["value"].as_str().unwrap_or(""))).collect();
    let mut text = String::new();
    for l in lines {
        let l = l.trim();
        if !l.is_empty() {
            if !text.is_empty() {
                text.push('\n');
            }
            text.push_str(l);
        }
    }
    About { hit: hit(v, None), text, commodity: v["commodity"].as_bool().unwrap_or(false) }
}

fn parse_units(v: &Value, appid: u32, hash: &str) -> Result<(Vec<Unit>, u32), String> {
    if num(v.get("eResult")) != 1 {
        return Err(tr!("Steam отклонил запрос (попробуйте позже)", "Steam rejected the request (try later)").into());
    }
    let list = v["listings"].as_array().ok_or_else(unclear)?;
    let units = list
        .iter()
        .filter_map(|l| {
            let d = &l["description"];
            let prop = |id: i64| l["asset"]["asset_properties"].as_array().into_iter().flatten().find(|p| num(p.get("propertyid")) == id);
            Some(Unit {
                lot: crate::economy::Listing {
                    listing_id: u64::try_from(num(l.get("listingid"))).ok().filter(|i| *i > 0)?,
                    appid,
                    hash: hash.to_string(),
                    name: hit(d, None).name,
                    currency: num(l.get("eCurrency")) as i32,
                    price: u64::try_from(num(l.get("unPricePerUnit"))).ok().filter(|p| *p > 0)?,
                    fee: num(l.get("unFeePerUnit")).max(0) as u64,
                },
                mine: l["bMine"].as_bool().unwrap_or(false),
                price_text: s(l.get("strSubtotal")),
                icon: econ_icon(d.get("icon_url")),
                wear: prop(2).and_then(|p| p["float_value"].as_f64()).filter(|_| appid == 730),
                pattern: prop(1).map(|p| num(p.get("int_value"))).filter(|_| appid == 730),
                extras: l["asset"]["asset_accessories"].as_array().into_iter().flatten().map(|a| (econ_icon(a["description"].get("icon_url")), s(a["description"].get("name")))).collect(),
            })
        })
        .collect();
    Ok((units, num(v.get("total_count")).max(0) as u32))
}

fn parse_watch(v: &Value) -> Result<Vec<Watch>, String> {
    let list = v["items"].as_array().ok_or_else(unclear)?;
    let mut rows: Vec<(i64, Watch)> = list
        .iter()
        .map(|x| {
            let d = [&x["description"], &x["asset_description"], &x["listing"]["description"]].into_iter().find(|d| d.is_object()).unwrap_or(&Value::Null);
            let q = &x["query"];
            let mut h = hit(d, x.get("app"));
            // A line about an item gives its address itself, the description may be missing.
            let own = |k: &str| Some(s(x.get(k))).filter(|t| !t.is_empty()).unwrap_or_else(|| s(q.get(k)));
            if h.hash_name.is_empty() {
                h.hash_name = own("strItemName");
            }
            if h.appid == 0 {
                h.appid = num(x.get("appid").or(q.get("appid"))) as u32;
            }
            h.price_text = [s(x.get("strMinSellSubtotal")), s(x["listing"].get("strSubtotal"))].into_iter().find(|t| !t.is_empty()).unwrap_or_default();
            let find = (x["type"] == "search").then(|| Find {
                app: h.appid,
                text: own("strQuery"),
                filters: [&x["filters"], &q["filters"]].into_iter().filter_map(Value::as_object).flatten().flat_map(|(k, v)| v.as_array().into_iter().flatten().filter_map(|t| Some((k.clone(), t.as_str()?.to_string())))).collect(),
                ..Default::default()
            });
            let name = [s(x.get("name")), h.name.clone(), h.hash_name.clone(), own("strQuery")].into_iter().find(|n| !n.is_empty()).unwrap_or_default();
            let id = x.get("id").map(|i| i.as_str().map_or_else(|| i.to_string(), str::to_string)).unwrap_or_default();
            (num(x.get("priority")), Watch { id, name, hit: h, find })
        })
        .collect();
    rows.sort_by_key(|r| std::cmp::Reverse(r.0));
    Ok(rows.into_iter().map(|r| r.1).collect())
}

/// Runs a request for the pages of the market. Returns the message about a change that did not work.
pub async fn browse(web: &WebSession, cmd: BrowseCmd, currency: u32, st: &crate::invent::SharedInv) -> Option<String> {
    let put = |f: &mut dyn FnMut(&mut Browse)| f(&mut st.locked().trade.browse);
    match cmd {
        BrowseCmd::Games => {
            let r = match web.get_raw(&format!("https://steamcommunity.com/market/advancedsearchdata?q=Load&qp=[]&l={}", crate::lang::steam()), &[("x-valve-request-type", "queryAction"), ("Referer", REFERER)]).await {
                Ok((status, body)) => answer(status, &body).and_then(|v| parse_games(&v)),
                Err(e) => Err(format!("{e:#}")),
            };
            put(&mut |b| b.games = Some(Some(r.clone().map(Arc::new))));
        }
        BrowseCmd::Find(f) => {
            let r = query(web, "Search", &[find_json(&f, currency)]).await.and_then(|v| parse_find(&v));
            put(&mut |b| {
                b.finds.insert(f.clone(), Some(r.clone().map(Arc::new)));
            });
        }
        BrowseCmd::Facets(app) => {
            let r = web.get_text(&format!("https://steamcommunity.com/market/appfacets/{app}?l={}", crate::lang::steam())).await.map_err(|e| format!("{e:#}")).and_then(|t| parse_facets(&t));
            put(&mut |b| {
                b.facets.insert(app, Some(r.clone().map(Arc::new)));
            });
        }
        BrowseCmd::Sales => {
            let r = query(web, "QueryRecentSales", &[]).await.and_then(|v| parse_sales(&v));
            put(&mut |b| b.sales = Some(Some(r.clone().map(Arc::new))));
        }
        BrowseCmd::Watch => watchlist(web, st).await,
        BrowseCmd::WatchAdd { appid, hash } => {
            let done = change(web, "AddListingsQueryToMarketWatchlist", json!([{ "appid": appid, "strItemName": hash }, ""])).await;
            watchlist(web, st).await;
            return done.err();
        }
        BrowseCmd::WatchRemove(id) => {
            // The id goes back as it came: a number or a text.
            let v = id.parse::<u64>().ok().filter(|n| *n < 1 << 53).map_or_else(|| json!(id), |n| json!(n));
            let done = change(web, "RemoveMarketWatchlistItem", json!([v])).await;
            watchlist(web, st).await;
            return done.err();
        }
        BrowseCmd::About { appid, hash } => {
            let r = query(web, "QueryDescription", &[json!(appid), json!(hash)]).await.map(|v| parse_about(&v));
            put(&mut |b| {
                b.about.insert((appid, hash.clone()), Some(r.clone().map(Arc::new)));
            });
        }
        BrowseCmd::Units { appid, hash, page } => {
            let q = json!({ "appid": appid, "strItemName": hash, "disableGrouping": true, "filters": {}, "accessoryFilters": {}, "price": { "eCurrency": currency }, "start": page * UNITS });
            let r = query(web, "QueryListingsForItem", &[q]).await.and_then(|v| parse_units(&v, appid, &hash));
            put(&mut |b| {
                b.units.insert((appid, hash.clone(), page), Some(r.clone().map(Arc::new)));
            });
        }
    }
    None
}

/// Listings on a page.
pub const UNITS: u32 = 20;

async fn watchlist(web: &WebSession, st: &crate::invent::SharedInv) {
    let r = query(web, "QueryMyWatchlist", &[]).await.and_then(|v| parse_watch(&v));
    st.locked().trade.browse.watch = Some(Some(r.map(Arc::new)));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn listing_and_order() {
        let x: Value = serde_json::from_str(
            r#"{"listing":{"listingid":"123","price":"100","steam_fee":"5","publisher_fee":"10","currencyid":"2018","status":1},
            "description":{"appid":730,"name":"Case","market_hash_name":"Case","icon_url":"abc"}}"#,
        )
        .unwrap();
        let l = lot(&x).unwrap();
        assert_eq!((l.id.as_str(), l.appid, l.receive, l.pay, l.currency, l.name.as_str()), ("123", 730, 100, 115, 18, "Case"));
        // No id - the row cannot be acted on, it is left out.
        assert!(lot(&json!({ "listing": {}, "description": {} })).is_none());
        let x: Value = serde_json::from_str(
            r#"{"order":{"buy_orderid":77,"price":"250","quantity":"5","quantity_remaining":"3"},
            "description":{"appid":570,"name":"Item","market_hash_name":"Item"}}"#,
        )
        .unwrap();
        let o = order(&x).unwrap();
        assert_eq!((o.id.as_str(), o.appid, o.price, o.quantity, o.hash_name.as_str()), ("77", 570, 250, 3, "Item"));
    }

    #[test]
    fn history_rows() {
        let v: Value = serde_json::from_str(
            r#"{"eResult":1,"cTotal":2,"rgItems":[
            {"event_type":4,"time_event":1795392000000,"listing":{"listingid":"12"},
             "purchase":{"added_tax":"0","currencyid":"2018","paid_amount":"900","paid_fee":"300"},
             "description":{"name":"Chroma Case","type":"Container","icon_url":"abc"}},
            {"event_type":2,"time_event":1730000000,"description":{"market_hash_name":"570-Card","icon_url":""}}]}"#,
        )
        .unwrap();
        let (list, total) = items(&v).unwrap();
        assert_eq!((list.len(), total), (2, 2));
        let r = history_row(&list[0]);
        assert_eq!((r.sign.as_str(), r.price), ("+", crate::invent::money(1200, 18)));
        assert!(r.acted.ends_with(".2026") && r.listed.is_empty() && r.icon.ends_with("abc/62fx62f"));
        let r = history_row(&list[1]);
        assert_eq!((r.sign.as_str(), r.name.as_str(), r.price.as_str(), r.icon.as_str()), ("", "570-Card", "", ""));
        // A refusal is an error, not an empty list.
        assert!(items(&json!({ "eResult": 2 })).is_err());
        assert!(answer(404, "<html>").is_err() && answer(200, "<html>").is_err());
    }

    #[test]
    fn browsing() {
        let f = Find { app: 730, filters: vec![("Rarity".into(), "A".into()), ("Rarity".into(), "B".into())], min: 100, page: 2, ..Default::default() };
        let q = find_json(&f, 5);
        assert_eq!((&q["filters"]["Rarity"], &q["price"], &q["start"], &q["appid"]), (&json!(["A", "B"]), &json!({"eCurrency": 5, "unMin": 100}), &json!(60), &json!(730)));
        assert!(find_json(&Find::default(), 5).get("appid").is_none());
        // Categories come sorted by how many items they have; empty ones are left out.
        let c = parse_facets(r#"{"success":true,"facets":{"Q":{"name":"Q","localized_name":"Quality","tags":{"a":{"localized_name":"A","matches":"5"},"b":{"localized_name":"B","matches":"9","color":"ff0000"}}},"E":{"name":"E","localized_name":"E","tags":{}}}}"#).unwrap();
        assert_eq!((c.len(), c[0].tags[0].1.as_str(), c[0].tags[0].2), (1, "B", 9));
        let v = json!({"eResult": 1, "total_count": 1, "listings": [
            {"listingid": "7", "eCurrency": 5, "unPricePerUnit": 100, "unFeePerUnit": 15, "strSubtotal": "1,15", "bMine": false, "description": {"name": "AK"},
             "asset": {"asset_properties": [{"propertyid": 1, "int_value": "904"}, {"propertyid": 2, "float_value": 0.25}], "asset_accessories": []}},
            {"listingid": "x", "unPricePerUnit": 100}]});
        let (u, n) = parse_units(&v, 730, "AK").unwrap();
        assert_eq!((u.len(), n, u[0].lot.price + u[0].lot.fee, u[0].wear, u[0].pattern), (1, 1, 115, Some(0.25), Some(904)));
        let w = parse_watch(&json!({"items": [{"id": "1", "type": "bucket", "appid": 440, "strItemName": "Key", "priority": 1}, {"id": 2, "type": "search", "strQuery": "knife", "priority": 5}]})).unwrap();
        assert_eq!((w[0].id.as_str(), w[0].name.as_str(), w[0].find.is_some()), ("2", "knife", true));
        assert_eq!((w[1].hit.appid, w[1].hit.hash_name.as_str(), w[1].name.as_str()), (440, "Key", "Key"));
        assert!(parse_watch(&json!({})).is_err() && parse_games(&json!({})).is_err() && parse_sales(&json!({})).is_err() && parse_facets("<").is_err());
    }

    /// Read only: answers of the actions from the VAPORUST_ASK file ("Action|[arguments]" lines), saved to VAPORUST_DUMP.
    #[test]
    #[ignore]
    fn market_ask_live() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let mut c = steam::steam_client::SteamClient::new();
            c.restore_session().await.unwrap();
            let web = crate::webapi::web_session(&c).await.unwrap();
            let dir = std::path::PathBuf::from(std::env::var("VAPORUST_DUMP").unwrap());
            for l in std::fs::read_to_string(std::env::var("VAPORUST_ASK").unwrap()).unwrap().lines() {
                let (action, args) = l.split_once('|').unwrap();
                assert!(action.starts_with("Query") || action.starts_with("Search"));
                let args: Vec<Value> = serde_json::from_str(args).unwrap();
                match query(&web, action, &args).await {
                    Ok(v) => {
                        let t = v.to_string();
                        println!("{action}: {} bytes", t.len());
                        std::fs::write(dir.join(format!("{action}.json")), t).unwrap();
                    }
                    Err(e) => println!("{action}: {e}"),
                }
            }
        });
    }

    /// Live (read only): counts and the names of the fields, no items and no money.
    #[test]
    #[ignore]
    fn new_market_live() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let mut c = steam::steam_client::SteamClient::new();
            c.restore_session().await.unwrap();
            let web = crate::webapi::web_session(&c).await.unwrap();
            let keys = |v: &Value| v.as_object().map(|o| o.keys().cloned().collect::<Vec<_>>().join(",")).unwrap_or_else(|| "-".into());
            let info = query(&web, "QueryUserBillingInfo", &[]).await;
            println!("billing: {:?}", info.as_ref().map(keys));
            println!("billing parses: {}", info.is_ok_and(|v| crate::economy::parse_purchase_info(&v).is_ok()));
            match my_market(&web).await {
                Ok(m) => println!("listings {} to confirm {} orders {} currency {:?}", m.lots.len(), m.to_confirm, m.orders.len(), m.lots.first().map(|l| l.currency)),
                Err(e) => println!("my market: {e}"),
            }
            match query(&web, "QueryMyHistory", &[json!(0), json!(50)]).await {
                Ok(v) => {
                    let first = &v["rgItems"][0];
                    println!("history: {} | row {} | purchase {} | description {}", keys(&v), keys(first), keys(&first["purchase"]), keys(&first["description"]));
                    let (rows, total) = history(&web, 0).await.unwrap();
                    println!("rows {} of {total}, no name {}, no price {}, no date {}", rows.len(), rows.iter().filter(|r| r.name.is_empty()).count(), rows.iter().filter(|r| r.price.is_empty()).count(), rows.iter().filter(|r| r.acted.is_empty()).count());
                }
                Err(e) => println!("history: {e}"),
            }
        });
    }
}
