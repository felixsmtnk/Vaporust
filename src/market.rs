//! Requests of Steam's new market page (December 2026; the old /market/mylistings, /market/myhistory and
//! /market/userbillinginfo answer 404). Reads: GET /market/actions?q=<action>&qp=[arguments]; changes:
//! POST /market/actions {"m": action, "mp": [arguments]}. Both wrap the answer in {"data": ...}.
//! Adapted from SteamInRust (MIT, see THIRD_PARTY.md).

use aurelia::web::web_session::WebSession;
use serde_json::{json, Value};

use crate::invent::{econ_icon, id_str, num, s, Lot, MyMarket, Order};
use crate::trade::HistoryRow;

const ACTIONS: &str = "https://steamcommunity.com/market/actions";
const REFERER: &str = "https://steamcommunity.com/market/";
/// Rows per request and the most rows read (a trader's thousands of listings are not needed here).
const PAGE: usize = 100;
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
    let body = json!({ "m": action, "mp": [id] }).to_string().into_bytes();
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
        if n < PAGE || out.len() >= total.min(MAX_ROWS) {
            return Ok(out);
        }
    }
}

/// Own listings, those waiting for confirmation and buy orders.
pub async fn my_market(web: &WebSession) -> Result<MyMarket, String> {
    let of = |category: &'static str| move |start: usize| vec![json!(start), json!(PAGE), json!({ "category": category, "bGetAllData": true })];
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
    out.orders = all(web, "QueryMyBuyOrders", |start| vec![json!(start), json!(PAGE), json!(false)]).await?.iter().filter_map(order).collect();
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

    /// Live (read only): counts and the names of the fields, no items and no money.
    #[test]
    #[ignore]
    fn new_market_live() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let mut c = aurelia::steam_client::SteamClient::new().unwrap();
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
