//! Items, their prices and the wallet: pages of Steam's community that need its web session.

use crate::web::{ECON_IMAGE_BASE, WebSession};
use anyhow::{Context, Result, bail};
use serde_json::Value;
use std::collections::HashMap;

/// One item of an inventory.
#[derive(Debug, Clone, Default)]
pub struct InventoryItem {
    pub asset_id: String,
    /// The same for equal items.
    pub class_id: String,
    pub name: String,
    /// The name on the market.
    pub market_hash_name: String,
    /// "Trading Card".
    pub item_type: String,
    pub amount: u64,
    pub tradable: bool,
    pub marketable: bool,
    pub icon_url: Option<String>,
    /// The colour of the name: how rare the item is.
    pub name_color: Option<String>,
    pub description: Vec<String>,
    /// The game that gets its part of a sale.
    pub market_fee_app: u32,
    pub can_grind: bool,
    pub is_booster: bool,
    pub context_id: u32,
    /// (group, tag) as Steam names them: ("Rarity", "Common").
    pub tags: Vec<(String, String)>,
}

/// Prices as Steam writes them.
#[derive(Debug, Clone)]
pub struct MarketPrice {
    pub lowest_price: Option<String>,
    pub median_price: Option<String>,
    /// Sold in a day.
    pub volume: Option<String>,
}

#[derive(Debug, Clone)]
pub struct WalletBalance {
    /// In the smallest unit of the money.
    pub balance_cents: i64,
    /// The number Steam gives the currency.
    pub currency: u32,
    pub country: String,
    pub fee_rules: Option<MarketFeeRules>,
}

/// How Steam rounds prices and counts its part, as in its `economy_common.js`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MarketFeeRules {
    /// The least price and the least fee.
    pub market_minimum: i64,
    /// The step of a price.
    pub currency_increment: i64,
    pub steam_fee_percent: f64,
    pub publisher_fee_percent: f64,
}

/// Items come by so many; a bigger number Steam refuses.
const PAGE: usize = 2000;
/// Enough for the biggest inventories; a server that never says "the end" does not hold us forever.
const PAGES: usize = 50;

/// Someone's items of one game. `language` is that of their names.
pub async fn inventory_of(web: &WebSession, steam_id: u64, app: u32, context: u32, language: &str) -> Result<Vec<InventoryItem>> {
    let mut items = Vec::new();
    let mut after = String::new();
    for _ in 0..PAGES {
        let url = format!("https://steamcommunity.com/inventory/{steam_id}/{app}/{context}?l={language}&count={PAGE}{after}");
        let page: Value = serde_json::from_str(&web.get_text(&url).await?).context("Steam did not show the inventory")?;
        items.extend(items_of(&page, context)?);
        match text(&page["last_assetid"]).filter(|_| number(&page["more_items"]) == Some(1)) {
            Some(last) => after = format!("&start_assetid={last}"),
            None => break,
        }
    }
    Ok(items)
}

/// The items of the account itself.
pub async fn inventory_via_lang(web: &WebSession, app: u32, context: u32, language: &str) -> Result<Vec<InventoryItem>> {
    inventory_of(web, web.steam_id(), app, context, language).await
}

/// The wallet, from the page of the own inventory: the page of the market has it no more.
pub async fn wallet_via(web: &WebSession) -> Result<WalletBalance> {
    let page = web.get_text(&format!("https://steamcommunity.com/profiles/{}/inventory/", web.steam_id())).await?;
    wallet_of(&page)
}

/// What an item costs on the market now, in the currency with this number.
pub async fn market_price(app: u32, name: &str, currency: u32) -> Result<MarketPrice> {
    let client = crate::core::net::steam_web_client()?;
    let request = client.get("https://steamcommunity.com/market/priceoverview/").query(&[
        ("appid", app.to_string().as_str()),
        ("currency", &currency.to_string()),
        ("market_hash_name", name),
    ]);
    let answer: Value = crate::core::net::send_with_retry(&client, request).await?.json().await.context("the market does not answer")?;
    if answer["success"] != true {
        bail!("the market has no price for this item");
    }
    Ok(MarketPrice { lowest_price: text(&answer["lowest_price"]), median_price: text(&answer["median_price"]), volume: text(&answer["volume"]) })
}

fn text(v: &Value) -> Option<String> {
    v.as_str().filter(|s| !s.is_empty()).map(str::to_string)
}

/// Steam writes numbers both as numbers and in quotes.
fn number(v: &Value) -> Option<i64> {
    v.as_i64().or_else(|| v.as_str()?.trim().parse().ok())
}

fn fraction(v: &Value) -> Option<f64> {
    v.as_f64().or_else(|| v.as_str()?.trim().parse().ok())
}

fn items_of(page: &Value, context: u32) -> Result<Vec<InventoryItem>> {
    if number(&page["success"]) == Some(0) {
        bail!("{}", text(&page["error"]).unwrap_or_else(|| "Steam did not show the inventory".into()));
    }
    let list = |v: &'_ Value| v.as_array().cloned().unwrap_or_default();
    let key = |v: &Value| (text(&v["classid"]).unwrap_or_default(), text(&v["instanceid"]).unwrap_or_else(|| "0".into()));
    let about: HashMap<_, _> = page["descriptions"].as_array().into_iter().flatten().map(|d| (key(d), d)).collect();
    let item = |asset: Value| {
        let id = key(&asset);
        let d = about.get(&id).copied().unwrap_or(&Value::Null);
        let word = |name: &str| text(&d[name]).unwrap_or_default();
        let action = |name: &str| d["owner_actions"].as_array().into_iter().flatten().any(|a| a["link"].as_str().is_some_and(|l| l.contains(name)));
        InventoryItem {
            asset_id: text(&asset["assetid"]).unwrap_or_default(),
            class_id: id.0,
            name: word("name"),
            market_hash_name: word("market_hash_name"),
            item_type: word("type"),
            amount: number(&asset["amount"]).unwrap_or(1).max(0) as u64,
            tradable: number(&d["tradable"]) == Some(1),
            marketable: number(&d["marketable"]) == Some(1),
            icon_url: text(&d["icon_url"]).map(|icon| format!("{ECON_IMAGE_BASE}{icon}")),
            name_color: text(&d["name_color"]),
            description: list(&d["descriptions"]).iter().filter_map(|l| text(&l["value"])).map(|l| without_tags(&l)).filter(|l| !l.is_empty()).collect(),
            market_fee_app: number(&d["market_fee_app"]).and_then(|n| u32::try_from(n).ok()).unwrap_or(0),
            can_grind: action("GetGooValue"),
            is_booster: action("UnpackBooster"),
            context_id: context,
            tags: d["tags"].as_array().into_iter().flatten().filter_map(|t| Some((text(&t["localized_category_name"])?, text(&t["localized_tag_name"])?))).collect(),
        }
    };
    Ok(list(&page["assets"]).into_iter().map(item).collect())
}

/// Only the text of a line of HTML.
fn without_tags(line: &str) -> String {
    let mut in_tag = false;
    let text: String = line
        .chars()
        .filter(|&c| {
            let shown = !in_tag && c != '<';
            in_tag = c == '<' || (in_tag && c != '>');
            shown
        })
        .collect();
    // "&" goes last: "&amp;lt;" is the text "&lt;".
    let signs = [("&quot;", "\""), ("&#39;", "'"), ("&#039;", "'"), ("&lt;", "<"), ("&gt;", ">"), ("&nbsp;", " "), ("&amp;", "&")];
    signs.iter().fold(text, |t, (code, sign)| t.replace(code, sign)).trim().to_string()
}

fn wallet_of(page: &str) -> Result<WalletBalance> {
    const NAME: &str = "g_rgWalletInfo";
    let start = page.find(NAME).and_then(|i| Some(i + page[i..].find('{')?));
    let found = start.and_then(|i| serde_json::Deserializer::from_str(&page[i..]).into_iter::<Value>().next()?.ok());
    let wallet = found.context("Steam did not show the wallet")?;
    Ok(WalletBalance {
        balance_cents: number(&wallet["wallet_balance"]).unwrap_or(0),
        currency: number(&wallet["wallet_currency"]).and_then(|c| u32::try_from(c).ok()).context("Steam did not show the wallet")?,
        country: text(&wallet["wallet_country"]).unwrap_or_default(),
        fee_rules: fee_rules(&wallet),
    })
}

/// None without the fee: a guessed one would show a wrong sum of a sale.
fn fee_rules(wallet: &Value) -> Option<MarketFeeRules> {
    let least = |name: &str| number(&wallet[name]).unwrap_or(1).max(1);
    Some(MarketFeeRules {
        market_minimum: least("wallet_market_minimum"),
        currency_increment: least("wallet_currency_increment"),
        steam_fee_percent: fraction(&wallet["wallet_fee_percent"])?,
        publisher_fee_percent: fraction(&wallet["wallet_publisher_fee_percent_default"]).unwrap_or(0.10),
    })
}

/// Money as a number and the letters of the currency: "12.34 EUR".
pub fn format_currency(cents: i64, currency: u32) -> String {
    let code = currency_code(currency).map_or_else(|| format!("(currency {currency})"), str::to_string);
    format!("{:.2} {code}", cents as f64 / 100.0)
}

/// The letters of a currency by the number Steam gives it.
pub fn currency_code(currency: u32) -> Option<&'static str> {
    const CODES: [&str; 41] = [
        "USD", "GBP", "EUR", "CHF", "RUB", "PLN", "BRL", "JPY", "NOK", "IDR", "MYR", "PHP", "SGD", "THB", "VND", "KRW", "TRY", "UAH",
        "MXN", "CAD", "AUD", "NZD", "CNY", "INR", "CLP", "PEN", "COP", "ZAR", "HKD", "TWD", "SAR", "AED", "SEK", "ARS", "ILS", "BYN",
        "KZT", "KWD", "QAR", "CRC", "UYU",
    ];
    CODES.get(usize::try_from(currency).ok()?.checked_sub(1)?).copied()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn items_get_their_descriptions() {
        let page = json!({
            "assets": [{"assetid": "1", "classid": "10", "instanceid": "0", "amount": "3"}, {"assetid": "2", "classid": "99"}],
            "descriptions": [{
                "classid": "10", "instanceid": "0", "name": "Card", "market_hash_name": "440-Card", "type": "Trading Card",
                "tradable": 1, "marketable": 0, "icon_url": "abc", "name_color": "ff0000", "market_fee_app": "440",
                "descriptions": [{"value": "<b>Rare</b> &amp;lt;3"}, {"value": " "}],
                "owner_actions": [{"link": "javascript:GetGooValue('%contextid%')"}]
            }],
            "success": 1
        });
        let items = items_of(&page, 6).unwrap();
        let card = &items[0];
        assert_eq!((card.name.as_str(), card.amount, card.tradable, card.marketable, card.market_fee_app, card.context_id), ("Card", 3, true, false, 440, 6));
        assert_eq!((card.description.as_slice(), card.can_grind, card.is_booster), (&["Rare &lt;3".to_string()][..], true, false));
        assert!(card.icon_url.as_deref().unwrap().ends_with("/economy/image/abc"));
        assert_eq!((items[1].asset_id.as_str(), items[1].amount, items[1].name.as_str()), ("2", 1, ""));
        assert!(items_of(&json!({"success": 1}), 6).unwrap().is_empty());
        assert_eq!(items_of(&json!({"success": 0, "error": "This profile is private."}), 6).unwrap_err().to_string(), "This profile is private.");
    }

    #[test]
    fn the_wallet_is_in_the_page() {
        let page = r#"<script>var g_rgWalletInfo = {"wallet_currency":18,"wallet_country":"UA","wallet_balance":"1234","note":"};",
            "wallet_fee_percent":"0.05","wallet_market_minimum":100,"wallet_currency_increment":"100"};</script>"#;
        let wallet = wallet_of(page).unwrap();
        assert_eq!((wallet.balance_cents, wallet.currency, wallet.country.as_str()), (1234, 18, "UA"));
        assert_eq!(wallet.fee_rules, Some(MarketFeeRules { market_minimum: 100, currency_increment: 100, steam_fee_percent: 0.05, publisher_fee_percent: 0.10 }));
        assert!(wallet_of("<html>g_rgWalletInfo</html>").is_err() && wallet_of("var g_rgWalletInfo = {").is_err());
        assert_eq!(fee_rules(&json!({"wallet_market_minimum": 1})), None);
    }

    #[test]
    fn currencies() {
        assert_eq!((currency_code(1), currency_code(3), currency_code(18), currency_code(37), currency_code(41)), (Some("USD"), Some("EUR"), Some("UAH"), Some("KZT"), Some("UYU")));
        assert_eq!((currency_code(0), currency_code(42)), (None, None));
        assert_eq!((format_currency(1234, 3), format_currency(5, 99)), ("12.34 EUR".into(), "0.05 (currency 99)".into()));
    }
}
