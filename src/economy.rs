//! Spending on Steam: buying from the Community Market, buy orders, gems, booster packs,
//! pending gifts and new trade offers.
//!
//! Adapted from SteamInRust (crates/client/src/economy.rs and trade.rs, MIT, see THIRD_PARTY.md) for
//! the library's WebSession. Every request matches what Steam's own web pages send. Anything that spends
//! money or gems, or destroys an item, runs only after the user confirmed the exact amounts in a
//! dialog, and only with the experimental switch on (exp::guarded). Nothing retries on its own,
//! except asking again while Steam waits for an approval in the Steam Mobile app (as Steam's page does).

use crate::util::Locked as _;
use steam::web::WebSession;
use serde_json::Value;
use std::collections::HashMap;
use std::time::{Duration, Instant};

const COMMUNITY: &str = "https://steamcommunity.com";
/// How long to wait for an approval in the Steam Mobile app.
const PHONE_WAIT: Duration = Duration::from_secs(120);

fn unknown_result() -> String {
    tr!(
        "Steam не ответил: операция могла пройти. Проверьте историю площадки и кошелек, прежде чем повторять.",
        "Steam did not answer, so this may or may not have gone through. Check your market history and wallet before trying again."
    )
    .to_string()
}

/// Wallet and billing details Steam wants with a purchase. The address is never logged.
#[derive(Clone, Default)]
pub struct PurchaseInfo {
    pub wallet_balance: i64,
    pub wallet_currency: i32,
    pub market_minimum: u64,
    pub requires_billing: bool,
    /// Tax on Steam's fee, percent (0 almost everywhere).
    pub tax_percent: f64,
    pub country: String,
    billing: [String; 7],
}

impl PurchaseInfo {
    /// The lowest price per item Steam accepts for a buy order.
    pub fn min_order_price(&self) -> u64 {
        3 * self.market_minimum.max(1)
    }
}

/// The cheapest listing someone else sells, per single item.
#[derive(Clone, Default, Debug, PartialEq, Eq)]
pub struct Listing {
    pub listing_id: u64,
    pub appid: u32,
    pub hash: String,
    pub name: String,
    pub currency: i32,
    /// What the seller gets, minimal units.
    pub price: u64,
    /// Steam's fee and the game's fee together.
    pub fee: u64,
}

/// The exact sums of a purchase.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Cost {
    pub subtotal: u64,
    pub fee: u64,
    pub tax: u64,
    pub total: u64,
}

impl Listing {
    pub fn cost(&self, tax_percent: f64) -> Cost {
        if self.fee == 0 {
            return Cost { subtotal: self.price, fee: 0, tax: 0, total: self.price };
        }
        let tax = if self.fee > 2 && tax_percent > 0.0 { (self.fee as f64 * tax_percent / 100.0 + 0.5).floor() as u64 } else { 0 };
        Cost { subtotal: self.price, fee: self.fee, tax, total: self.price + self.fee + tax }
    }
}

/// What a buy order holds in the wallet: the items and the tax. None - more than Steam has numbers for.
pub fn order_total(price: u64, quantity: u64, tax_percent: f64) -> Option<(u64, u64)> {
    let items = price.checked_mul(quantity).filter(|t| *t <= 1 << 40)?;
    Some((items, order_tax(items, tax_percent)))
}

/// Tax on a buy order, the way Steam's order dialog works it out.
fn order_tax(total: u64, tax_percent: f64) -> u64 {
    if tax_percent <= 0.0 || total < 3 {
        return 0;
    }
    let mut fee = 0;
    if total - 2 <= 20 {
        fee = 2;
    } else {
        let mut base = total * 100 / 115;
        for _ in 0..3 {
            fee = (base * 10 / 100).max(1) + (base * 5 / 100).max(1);
            if base + fee < total {
                base += 1;
            } else {
                break;
            }
        }
    }
    (fee as f64 * tax_percent / 100.0 + 0.5).floor() as u64
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BoosterGame {
    pub appid: u32,
    pub name: String,
    pub series: u32,
    pub gems: u64,
    pub available: bool,
    pub available_at: String,
}

#[derive(Clone, Default, Debug, PartialEq, Eq)]
pub struct Boosters {
    pub games: Vec<BoosterGame>,
    pub gems: u64,
    pub tradable_gems: u64,
    pub untradable_gems: u64,
}

/// How a pack can be made: Steam's tradability_preference, or why not.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BoosterChoice {
    Make(u8),
    Unavailable,
    NotEnoughGems,
    /// It would spend untradable gems: Steam asks about it on its own page.
    UseSteam,
}

impl Boosters {
    pub fn choice(&self, g: &BoosterGame) -> BoosterChoice {
        if !g.available {
            BoosterChoice::Unavailable
        } else if self.gems < g.gems {
            BoosterChoice::NotEnoughGems
        } else if self.untradable_gems == 0 {
            BoosterChoice::Make(2)
        } else if self.tradable_gems >= g.gems {
            BoosterChoice::Make(1)
        } else {
            BoosterChoice::UseSteam
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Card {
    pub name: String,
    pub image: String,
    pub foil: bool,
}

#[derive(Clone, Default, Debug, PartialEq, Eq)]
pub struct Gift {
    pub id: u64,
    pub name: String,
    pub sender: u64,
    pub sender_name: String,
    pub message: String,
    pub image: String,
    pub can_add_to_library: bool,
    pub can_keep_in_inventory: bool,
}

/// One asset in a trade offer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Asset {
    pub appid: u32,
    pub ctx: u32,
    pub assetid: String,
    pub amount: u64,
}

pub enum EconCmd {
    BillingInfo,
    Listing { appid: u32, hash: String, name: String },
    BuyListing { listing: Listing, info: PurchaseInfo },
    /// `price` per item, with fees.
    BuyOrder { appid: u32, hash: String, name: String, price: u64, quantity: u64, info: PurchaseInfo },
    GooValue { game: u32, ctx: u32, asset: String },
    Grind { game: u32, ctx: u32, asset: String, expected: u64, name: String },
    Boosters,
    MakeBooster { appid: u32, series: u32, preference: u8, name: String },
    OpenBooster { game: u32, asset: String },
    Gifts,
    AnswerGift { id: u64, accept: bool, to_library: bool, sender: u64 },
    /// Someone else's inventory for a new offer.
    PartnerInventory { partner: u64, appid: u32, ctx: u32 },
    SendOffer { partner: u64, token: String, give: Vec<Asset>, get: Vec<Asset>, message: String },
}

impl EconCmd {
    /// Commands that spend money or gems, destroy items or send offers (need the experimental switch).
    pub fn spends(&self) -> bool {
        matches!(
            self,
            EconCmd::BuyListing { .. }
                | EconCmd::BuyOrder { .. }
                | EconCmd::Grind { .. }
                | EconCmd::MakeBooster { .. }
                | EconCmd::OpenBooster { .. }
                | EconCmd::AnswerGift { .. }
                | EconCmd::SendOffer { .. }
        )
    }
}

#[derive(Default)]
pub struct EconState {
    pub info: Option<Result<PurchaseInfo, String>>,
    pub listings: HashMap<(u32, String), Result<Listing, String>>,
    pub goo: HashMap<String, Result<u64, String>>,
    pub boosters: Option<Result<Boosters, String>>,
    pub gifts: Option<Result<Vec<Gift>, String>>,
    /// Cards from the last opened pack.
    pub opened: Option<Result<Vec<Card>, String>>,
    pub partner_inv: HashMap<(u64, u32, u32), Result<Vec<steam::steam_client::InventoryItem>, String>>,
    /// Steam waits for an approval in the Steam Mobile app.
    pub waiting_phone: bool,
    /// Sent offer: its id (Ok) or the error.
    pub offer_sent: Option<Result<String, String>>,
}

type Form = Vec<(&'static str, String)>;

fn num(v: &Value) -> Option<u64> {
    v.as_u64().or_else(|| v.as_str()?.trim().replace(',', "").parse().ok()).or_else(|| v.as_f64().filter(|f| *f >= 0.0).map(|f| f as u64))
}

fn str_of(v: &Value, k: &str) -> String {
    v.get(k).and_then(|x| x.as_str().map(String::from).or_else(|| x.as_u64().map(|n| n.to_string()))).unwrap_or_default()
}

fn truthy(v: Option<&Value>) -> bool {
    v.is_some_and(|b| b.as_bool().unwrap_or(false) || b.as_u64() == Some(1) || b.as_str() == Some("1"))
}

fn message(v: &Value) -> Option<String> {
    ["message", "error", "strError"]
        .iter()
        .map(|k| str_of(v, k))
        .find(|m| !m.trim().is_empty())
        .map(|m| crate::util::html_unescape(&crate::store::plain_text(&m)).trim().to_string())
}

fn profile(web: &WebSession) -> String {
    format!("{COMMUNITY}/profiles/{}", web.steam_id())
}

pub fn listing_url(appid: u32, hash: &str) -> String {
    format!("{COMMUNITY}/market/listings/{appid}/{}", crate::util::urlencode(hash))
}

async fn post(web: &WebSession, url: &str, referer: &str, form: &Form) -> Result<(bool, Value), String> {
    let (status, body) = web.post_form_text(url, form, referer).await.map_err(|e| format!("{e:#}"))?;
    Ok((status < 400, serde_json::from_str(&body).unwrap_or(Value::Null)))
}

// ---------- Buying ----------

pub fn parse_purchase_info(v: &Value) -> Result<PurchaseInfo, String> {
    let no_wallet = || tr!("Steam не прислал данные кошелька. Повторите позже или купите на сайте Steam.", "Steam did not share your wallet details. Try again, or buy on the Steam website.").to_string();
    let w = v.get("wallet_info").filter(|w| w.is_object()).ok_or_else(no_wallet)?;
    let wallet_currency = w.get("wallet_currency").and_then(num).filter(|c| *c > 0).ok_or_else(no_wallet)? as i32;
    let tax = v.get("tax_rate");
    let adds_tax = truthy(tax.and_then(|t| t.get("tradefee_addtax")));
    let rate = tax.and_then(|t| t.get("tradefee_taxrate")).and_then(|r| r.as_f64().or_else(|| r.as_str()?.parse().ok())).unwrap_or(0.0);
    let a = v.get("billing_address");
    let field = |k: &str| a.map(|a| str_of(a, k)).unwrap_or_default();
    Ok(PurchaseInfo {
        wallet_balance: w.get("wallet_balance").and_then(num).unwrap_or(0) as i64,
        wallet_currency,
        market_minimum: w.get("wallet_market_minimum").and_then(num).unwrap_or(1).max(1),
        requires_billing: truthy(v.get("require_billing_info")),
        tax_percent: if adds_tax { rate.max(0.0) } else { 0.0 },
        country: str_of(v, "country_code"),
        billing: [field("firstname"), field("lastname"), field("address1"), field("address2"), field("city"), field("state"), field("postcode")],
    })
}

/// The JSON value starting at `marker` inside a JS string literal (escaped quotes).
fn embedded(body: &str, marker: &str) -> Option<Value> {
    let at = body.find(marker)?;
    let mut text = String::new();
    let mut chars = body[at..].chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next()? {
                'n' => text.push('\n'),
                't' => text.push('\t'),
                'u' => {
                    let hex: String = chars.by_ref().take(4).collect();
                    text.push(char::from_u32(u32::from_str_radix(&hex, 16).ok()?).unwrap_or('?'));
                }
                other => text.push(other),
            }
        } else if c == '"' {
            break;
        } else {
            text.push(c);
        }
    }
    serde_json::Deserializer::from_str(&text).into_iter::<Value>().next()?.ok()
}

/// The cheapest listing on an item's market page that is not your own.
pub fn parse_cheapest_listing(body: &str, appid: u32, hash: &str, name: &str) -> Option<Listing> {
    let list = embedded(body, r#"[{\"listingid\""#)?;
    list.as_array()?
        .iter()
        .filter(|l| l.get("bMine").and_then(|b| b.as_bool()) != Some(true))
        .filter_map(|l| {
            let d = l.get("description");
            Some(Listing {
                listing_id: num(l.get("listingid")?)?,
                appid,
                hash: hash.to_string(),
                name: d.map(|d| str_of(d, "name")).filter(|n| !n.is_empty()).unwrap_or_else(|| name.to_string()),
                currency: l.get("eCurrency").and_then(num)? as i32,
                price: l.get("unPricePerUnit").and_then(num).filter(|p| *p > 0)?,
                fee: l.get("unFeePerUnit").and_then(num).unwrap_or(0),
            })
        })
        .min_by_key(|l| l.price + l.fee)
}

fn billing_fields(info: &PurchaseInfo) -> Form {
    let b = &info.billing;
    vec![
        ("first_name", b[0].clone()),
        ("last_name", b[1].clone()),
        ("billing_address", b[2].clone()),
        ("billing_address_two", b[3].clone()),
        ("billing_country", info.country.clone()),
        ("billing_city", b[4].clone()),
        ("billing_state", b[5].clone()),
        ("billing_postal_code", b[6].clone()),
        ("save_my_address", "0".into()),
    ]
}

pub fn buy_listing_form(session: &str, l: &Listing, info: &PurchaseInfo) -> Form {
    let c = l.cost(info.tax_percent);
    let mut f: Form = vec![
        ("sessionid", session.to_string()),
        ("currency", info.wallet_currency.to_string()),
        ("subtotal", c.subtotal.to_string()),
        ("fee", c.fee.to_string()),
        ("total", c.total.to_string()),
        ("tradefee_tax", c.tax.to_string()),
        ("quantity", "1".into()),
    ];
    f.extend(billing_fields(info));
    f
}

/// None - the sum does not fit (order_total).
pub fn buy_order_form(session: &str, appid: u32, hash: &str, price: u64, quantity: u64, info: &PurchaseInfo) -> Option<Form> {
    let (total, tax) = order_total(price, quantity, info.tax_percent)?;
    let mut f: Form = vec![
        ("sessionid", session.to_string()),
        ("currency", info.wallet_currency.to_string()),
        ("appid", appid.to_string()),
        ("market_hash_name", hash.to_string()),
        ("price_total", total.to_string()),
        ("tradefee_tax", tax.to_string()),
        ("quantity", quantity.to_string()),
    ];
    f.extend(billing_fields(info));
    Some(f)
}

#[derive(Debug, PartialEq, Eq)]
pub enum Step {
    Done,
    /// Steam wants an approval in the Steam Mobile app: ask again with this id.
    Confirm(String),
    Failed(String),
}

/// What an answer to a purchase means. A buy order must also say `success: 1`.
pub fn purchase_step(ok: bool, v: &Value, is_order: bool, waiting: bool) -> Step {
    if !v.is_object() {
        return Step::Failed(unknown_result());
    }
    let done = if is_order { ok && v.get("success").and_then(num) == Some(1) } else { ok };
    if done {
        return match message(v).filter(|_| is_order) {
            Some(m) => Step::Failed(m),
            None => Step::Done,
        };
    }
    if truthy(v.get("need_confirmation")) {
        let id = v
            .get("confirmation")
            .and_then(|c| c.get("confirmation_id"))
            .and_then(|c| c.as_str().map(String::from).or_else(|| c.as_u64().map(|n| n.to_string())));
        return match id {
            Some(id) if !id.is_empty() && id != "0" => Step::Confirm(id),
            _ => Step::Failed(unknown_result()),
        };
    }
    if waiting {
        return Step::Failed(tr!("Подтверждение в мобильном приложении Steam отклонено или не пришло вовремя.", "The approval in the Steam Mobile app was declined or ran out of time.").into());
    }
    Step::Failed(message(v).unwrap_or_else(|| {
        if is_order {
            tr!("Steam не принял заявку.", "Steam did not accept the buy order.").into()
        } else {
            tr!("Steam не провел покупку. Возможно, предмет уже продан.", "Steam could not complete the purchase. The item may already be sold.").into()
        }
    }))
}

async fn submit_purchase(web: &WebSession, url: &str, referer: &str, form: Form, is_order: bool, st: &crate::invent::SharedInv, ctx: &eframe::egui::Context) -> Result<Value, String> {
    let started = Instant::now();
    let mut confirmation: Option<String> = None;
    loop {
        let mut f = form.clone();
        f.push(("confirmation", confirmation.clone().unwrap_or_else(|| "0".into())));
        let (ok, v) = post(web, url, referer, &f).await.map_err(|_| unknown_result())?;
        match purchase_step(ok, &v, is_order, confirmation.is_some()) {
            Step::Done => return Ok(v),
            Step::Failed(e) => return Err(e),
            Step::Confirm(id) => {
                st.locked().trade.econ.waiting_phone = true;
                ctx.request_repaint();
                confirmation = Some(id);
                if started.elapsed() > PHONE_WAIT {
                    return Err(tr!(
                        "Все еще ждем подтверждения. Если подтвердить его в мобильном приложении Steam, покупка пройдет, поэтому отклоните ее там, если передумали.",
                        "Still waiting for your approval. If you approve it in the Steam Mobile app it can still go through, so deny it there if you changed your mind."
                    )
                    .into());
                }
                tokio::time::sleep(Duration::from_millis(1500)).await;
            }
        }
    }
}

// ---------- Gems and boosters ----------

pub fn grind_form(session: &str, game: u32, ctx: u32, asset: &str, expected: u64) -> Form {
    vec![
        ("sessionid", session.into()),
        ("appid", game.to_string()),
        ("assetid", asset.to_string()),
        ("contextid", ctx.to_string()),
        ("goo_value_expected", expected.to_string()),
    ]
}

pub fn parse_grind(ok: bool, v: &Value, expected: u64) -> Result<u64, String> {
    if !v.is_object() {
        return Err(unknown_result());
    }
    if !ok || v.get("success").and_then(num).is_some_and(|s| s != 1) {
        return Err(message(v).unwrap_or_else(|| tr!("Steam не превратил предмет в самоцветы.", "Steam did not turn this item into gems.").into()));
    }
    // Steam's key has had a stray space in it.
    Ok(["goo_value_received", "goo_value_received "].iter().find_map(|k| v.get(*k).and_then(num)).unwrap_or(expected))
}

/// The arguments of `CBoosterCreatorPage.Init( [...], gems, tradable, untradable, ...)`.
pub fn parse_boosters(body: &str) -> Option<Boosters> {
    let at = body.find("CBoosterCreatorPage.Init(")? + "CBoosterCreatorPage.Init(".len();
    let mut rest = body[at..].trim_start();
    let mut stream = serde_json::Deserializer::from_str(rest).into_iter::<Value>();
    let list = stream.next()?.ok()?;
    rest = rest[stream.byte_offset()..].trim_start();
    let mut amounts = [0u64; 3];
    for slot in amounts.iter_mut() {
        rest = rest.strip_prefix(',')?.trim_start();
        // Written as `parseFloat( "60" )`.
        let call = rest.strip_prefix("parseFloat(");
        rest = call.unwrap_or(rest).trim_start();
        let mut s = serde_json::Deserializer::from_str(rest).into_iter::<Value>();
        let v = s.next()?.ok()?;
        rest = rest[s.byte_offset()..].trim_start();
        if call.is_some() {
            rest = rest.strip_prefix(')')?.trim_start();
        }
        *slot = v.as_f64().or_else(|| v.as_str()?.replace(',', "").parse().ok())?.max(0.0) as u64;
    }
    let mut games: Vec<BoosterGame> = list
        .as_array()?
        .iter()
        .filter_map(|g| {
            Some(BoosterGame {
                appid: g.get("appid").and_then(num)? as u32,
                name: crate::util::html_unescape(&str_of(g, "name")),
                series: g.get("series").and_then(num).unwrap_or(1) as u32,
                gems: g.get("price").and_then(num)?,
                available: !truthy(g.get("unavailable")),
                available_at: str_of(g, "available_at_time"),
            })
        })
        .collect();
    games.sort_by_key(|a| a.name.to_lowercase());
    Some(Boosters { games, gems: amounts[0], tradable_gems: amounts[1], untradable_gems: amounts[2] })
}

pub fn parse_made_booster(ok: bool, v: &Value) -> Result<(u64, u64, u64), String> {
    if !v.is_object() {
        return Err(unknown_result());
    }
    if !ok || v.get("purchase_result").is_none() {
        return Err(message(v).unwrap_or_else(|| tr!("Steam сейчас не может создать этот набор.", "Steam could not make this booster pack right now.").into()));
    }
    let n = |k: &str| v.get(k).and_then(num).unwrap_or(0);
    Ok((n("goo_amount"), n("tradable_goo_amount"), n("untradable_goo_amount")))
}

pub fn parse_opened_booster(v: &Value) -> Result<Vec<Card>, String> {
    if !v.is_object() {
        return Err(unknown_result());
    }
    let items = v
        .get("rgItems")
        .and_then(|i| i.as_array())
        .filter(|i| !i.is_empty())
        .ok_or_else(|| message(v).unwrap_or_else(|| tr!("Steam не открыл набор. Возможно, он уже открыт.", "Steam could not open this booster pack. It may already be open.").into()))?;
    Ok(items.iter().map(|c| Card { name: str_of(c, "name"), image: str_of(c, "image"), foil: truthy(c.get("foil")) }).collect())
}

// ---------- Pending gifts ----------

/// Pending gifts on the inventory page: blocks `pending_gift_<id>` with `DoAcceptGift` and
/// `ShowDeclineGiftOptions` buttons.
pub fn parse_gifts(html: &str) -> Vec<Gift> {
    fn clean(s: &str) -> String {
        crate::util::html_unescape(&crate::store::plain_text(s)).split_whitespace().collect::<Vec<_>>().join(" ")
    }
    fn call_args<'a>(s: &'a str, name: &str) -> Vec<Vec<&'a str>> {
        s.match_indices(name)
            .filter_map(|(i, _)| {
                let rest = s[i + name.len()..].trim_start().strip_prefix('(')?;
                let inner = &rest[..rest.find(')')?];
                Some(inner.split(',').map(|a| a.trim().trim_matches(['\'', '"'])).collect())
            })
            .collect()
    }
    fn text_of(block: &str, classes: &[&str]) -> String {
        for class in classes {
            let Some(at) = block.find(class) else { continue };
            let Some(open) = block[at..].find('>') else { continue };
            let start = at + open + 1;
            let end = block[start..].find("</").map_or(block.len(), |e| start + e);
            let text = clean(&block[start..end]);
            if !text.is_empty() {
                return text;
            }
        }
        String::new()
    }
    /// The first heading (the gift's name when no class says so).
    fn first_heading(block: &str) -> String {
        for tag in ["<h1", "<h2", "<h3"] {
            let Some(at) = block.find(tag) else { continue };
            let Some(open) = block[at..].find('>') else { continue };
            let start = at + open + 1;
            let Some(end) = block[start..].find("</h") else { continue };
            let text = clean(&block[start..start + end]);
            if !text.is_empty() {
                return text;
            }
        }
        String::new()
    }
    /// SteamID and text of a profile link (the sender, when the decline button does not say).
    fn profile_link(block: &str) -> Option<(u64, String)> {
        let at = block.find("/profiles/")?;
        let digits: String = block[at + 10..].chars().take_while(char::is_ascii_digit).collect();
        let id = digits.parse().ok().filter(|id| *id > 76561197960265728)?;
        let start = at + block[at..].find('>')? + 1;
        let end = start + block[start..].find("</a")?;
        Some((id, clean(&block[start..end])))
    }
    // A gift is spread over several elements whose ids start with pending_gift_<id> (the gift, its parts,
    // its dialogs): they are read together.
    let mut blocks: Vec<(String, String)> = Vec::new();
    for part in html.split("id=\"pending_gift_").skip(1) {
        let digits: String = part.chars().take_while(char::is_ascii_digit).collect();
        if digits.parse::<u64>().is_err() {
            continue;
        }
        let text = part.replace("&#39;", "'").replace("&quot;", "\"");
        match blocks.iter_mut().find(|(d, _)| *d == digits) {
            Some((_, all)) => all.push_str(&text),
            None => blocks.push((digits, text)),
        }
    }
    let mut out: Vec<Gift> = Vec::new();
    for (digits, block) in &blocks {
        let Ok(id) = digits.parse::<u64>() else { continue };
        let of_this = |args: &Vec<&str>| args.first().is_some_and(|a| *a == digits.as_str());
        let link = profile_link(block);
        let sender = call_args(block, "ShowDeclineGiftOptions").iter().find(|a| of_this(a)).and_then(|a| a.get(1)?.parse().ok()).or(link.as_ref().map(|l| l.0)).unwrap_or(0);
        let accepts = call_args(block, "DoAcceptGift");
        let accept = |wanted: [&str; 2]| accepts.iter().any(|a| of_this(a) && a.get(1).is_some_and(|x| wanted.contains(x)));
        // "Accept gift" that opens Steam's choice (library or inventory): both are offered.
        let offered = !accepts.iter().any(of_this) && call_args(block, "ShowAcceptGiftOptions").iter().any(of_this);
        let image = block.find("<img").and_then(|i| crate::util::between(&block[i..], "src=\"", "\""));
        let name = text_of(block, &["gift_name", "pending_gift_title", "gift_title", "giftname", "pending_gift_name"]);
        let sender_name = text_of(block, &["gift_sender", "persona", "sender_name"]);
        out.push(Gift {
            id,
            name: if name.is_empty() { first_heading(block) } else { name },
            sender,
            sender_name: if sender_name.is_empty() { link.map(|l| l.1).unwrap_or_default() } else { sender_name },
            message: text_of(block, &["gift_message", "gift_note", "giftmessage"]),
            image: image.filter(|s| s.starts_with("https://")).unwrap_or_default().to_string(),
            can_add_to_library: offered || accept(["true", "1"]),
            can_keep_in_inventory: offered || accept(["false", "0"]),
        });
    }
    out
}

// ---------- Trade offers ----------

pub fn offer_json(give: &[Asset], get: &[Asset]) -> Value {
    let assets = |list: &[Asset]| -> Vec<Value> {
        list.iter()
            .map(|a| serde_json::json!({ "appid": a.appid, "contextid": a.ctx.to_string(), "amount": a.amount.max(1), "assetid": a.assetid }))
            .collect()
    };
    serde_json::json!({
        "newversion": true,
        "version": give.len() + get.len() + 1,
        "me": { "assets": assets(give), "currency": [], "ready": false },
        "them": { "assets": assets(get), "currency": [], "ready": false },
    })
}

/// A trade URL (`https://steamcommunity.com/tradeoffer/new/?partner=<account id>&token=<token>`):
/// (SteamID64, token).
pub fn parse_trade_url(s: &str) -> Option<(u64, String)> {
    let u = url::Url::parse(s.trim()).ok()?;
    if u.host_str() != Some("steamcommunity.com") || !u.path().starts_with("/tradeoffer/new") {
        return None;
    }
    let mut partner = None;
    let mut token = String::new();
    for (k, v) in u.query_pairs() {
        match &*k {
            "partner" => partner = v.parse::<u64>().ok(),
            "token" => token = v.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').collect(),
            _ => {}
        }
    }
    let account = partner.filter(|a| *a > 0 && *a < (1 << 32))?;
    Some((account.checked_add(76561197960265728)?, token))
}

// ---------- Running ----------

pub async fn run(web: &WebSession, cmd: EconCmd, st: &crate::invent::SharedInv, ctx: &eframe::egui::Context) -> Option<String> {
    let session = web.sessionid().to_string();
    let inv_url = format!("{}/inventory/", profile(web));
    match cmd {
        EconCmd::BillingInfo => {
            let r = crate::market::query(web, "QueryUserBillingInfo", &[]).await.and_then(|v| parse_purchase_info(&v));
            st.locked().trade.econ.info = Some(r);
            None
        }
        EconCmd::Listing { appid, hash, name } => {
            let r = match web.get_raw(&listing_url(appid, &hash), &[]).await {
                Ok((429, _)) => Err(tr!("Площадка занята, попробуйте через минуту.", "The market is busy. Try again in a minute.").to_string()),
                Ok((_, b)) => parse_cheapest_listing(&b, appid, &hash, &name).ok_or_else(|| tr!("Сейчас этот предмет никто не продает.", "Nobody is selling this item right now.").to_string()),
                Err(e) => Err(format!("{e:#}")),
            };
            st.locked().trade.econ.listings.insert((appid, hash), r);
            None
        }
        EconCmd::BuyListing { listing, info } => {
            if listing.currency != info.wallet_currency {
                return Some(tr!("Цена лота не в валюте кошелька. Откройте предмет еще раз, чтобы получить свежую цену.", "This listing's price is not in your wallet currency. Open it again to get a fresh price.").into());
            }
            let url = format!("{COMMUNITY}/market/buylisting/{}", listing.listing_id);
            let r = submit_purchase(web, &url, &listing_url(listing.appid, &listing.hash), buy_listing_form(&session, &listing, &info), false, st, ctx).await;
            let mut s = st.locked();
            s.trade.econ.waiting_phone = false;
            s.trade.econ.listings.clear();
            // The balance changed: the next purchase asks for it again.
            s.trade.econ.info = None;
            Some(match r {
                Ok(_) => trf!("Куплено: «{}». Предмет появится в инвентаре.", "Bought: \"{}\". The item will appear in the inventory.", listing.name),
                Err(e) => trf!("Не куплено: {e}", "Not bought: {e}"),
            })
        }
        EconCmd::BuyOrder { appid, hash, name, price, quantity, info } => {
            let url = format!("{COMMUNITY}/market/createbuyorder/");
            let Some(form) = buy_order_form(&session, appid, &hash, price, quantity, &info) else {
                return Some(tr!("Слишком большая сумма заявки.", "The order sum is too large.").into());
            };
            let r = submit_purchase(web, &url, &listing_url(appid, &hash), form, true, st, ctx).await;
            {
                let mut s = st.locked();
                s.trade.econ.waiting_phone = false;
                s.trade.econ.info = None;
            }
            Some(match r {
                Ok(v) => {
                    if v.get("buy_orderid").and_then(num).is_some() {
                        trf!("Заявка на «{name}» создана. Деньги зарезервированы в кошельке.", "Buy order for \"{name}\" placed. The money is held in the wallet.")
                    } else {
                        trf!("Заявка на «{name}» отправлена.", "Buy order for \"{name}\" sent.")
                    }
                }
                Err(e) => trf!("Заявка не создана: {e}", "Buy order not placed: {e}"),
            })
        }
        EconCmd::GooValue { game, ctx, asset } => {
            let url = format!("{}/ajaxgetgoovalue/?sessionid={session}&appid={game}&assetid={asset}&contextid={ctx}", profile(web));
            let r = match web.get_text(&url).await {
                Ok(b) => {
                    let v: Value = serde_json::from_str(&b).unwrap_or(Value::Null);
                    v.get("goo_value").and_then(num).filter(|n| *n > 0).ok_or_else(|| message(&v).unwrap_or_else(|| tr!("Steam не сказал, сколько самоцветов дадут за предмет.", "Steam did not say what this item is worth in gems.").into()))
                }
                Err(e) => Err(format!("{e:#}")),
            };
            st.locked().trade.econ.goo.insert(asset, r);
            None
        }
        EconCmd::Grind { game, ctx, asset, expected, name } => {
            let r = match post(web, &format!("{}/ajaxgrindintogoo/", profile(web)), &inv_url, &grind_form(&session, game, ctx, &asset, expected)).await {
                Ok((ok, v)) => parse_grind(ok, &v, expected),
                Err(_) => Err(unknown_result()),
            };
            st.locked().trade.econ.goo.remove(&asset);
            Some(match r {
                Ok(n) => trf!("«{name}» превращен в самоцветы: +{n}.", "\"{name}\" turned into gems: +{n}."),
                Err(e) => trf!("Не получилось: {e}", "Failed: {e}"),
            })
        }
        EconCmd::Boosters => {
            let r = match web.get_text(&format!("{COMMUNITY}/tradingcards/boostercreator/")).await {
                Ok(b) => parse_boosters(&b).ok_or_else(|| tr!("Не удалось прочитать страницу наборов карточек Steam.", "Could not read Steam's booster pack page.").to_string()),
                Err(e) => Err(format!("{e:#}")),
            };
            st.locked().trade.econ.boosters = Some(r);
            None
        }
        EconCmd::MakeBooster { appid, series, preference, name } => {
            let form: Form = vec![("sessionid", session), ("appid", appid.to_string()), ("series", series.to_string()), ("tradability_preference", preference.to_string())];
            let r = match post(web, &format!("{COMMUNITY}/tradingcards/ajaxcreatebooster/"), &format!("{COMMUNITY}/tradingcards/boostercreator/"), &form).await {
                Ok((ok, v)) => parse_made_booster(ok, &v),
                Err(_) => Err(unknown_result()),
            };
            let mut s = st.locked();
            Some(match r {
                Ok((gems, tradable, untradable)) => {
                    if let Some(Ok(b)) = &mut s.trade.econ.boosters {
                        (b.gems, b.tradable_gems, b.untradable_gems) = (gems, tradable, untradable);
                        if let Some(g) = b.games.iter_mut().find(|g| g.appid == appid) {
                            g.available = false;
                        }
                    }
                    trf!("Набор карточек «{name}» создан, он в инвентаре Steam.", "Booster pack \"{name}\" made, it is in the Steam inventory.")
                }
                Err(e) => trf!("Набор не создан: {e}", "The pack was not made: {e}"),
            })
        }
        EconCmd::OpenBooster { game, asset } => {
            let form: Form = vec![("appid", game.to_string()), ("communityitemid", asset), ("sessionid", session)];
            let r = match post(web, &format!("{}/ajaxunpackbooster/", profile(web)), &inv_url, &form).await {
                Ok((_, v)) => parse_opened_booster(&v),
                Err(_) => Err(unknown_result()),
            };
            let msg = match &r {
                Ok(c) => trf!("Набор открыт: {} карточки.", "Pack opened: {} cards.", c.len()),
                Err(e) => trf!("Набор не открыт: {e}", "The pack was not opened: {e}"),
            };
            st.locked().trade.econ.opened = Some(r);
            Some(msg)
        }
        EconCmd::Gifts => {
            let r = web.get_text(&inv_url).await.map(|b| parse_gifts(&b)).map_err(|e| format!("{e:#}"));
            st.locked().trade.econ.gifts = Some(r);
            None
        }
        EconCmd::AnswerGift { id, accept, to_library, sender } => {
            let (url, form): (String, Form) = if accept {
                (format!("{COMMUNITY}/gifts/{id}/{}", if to_library { "acceptunpack" } else { "accept" }), vec![("sessionid", session)])
            } else {
                (format!("{COMMUNITY}/gifts/{id}/decline"), vec![("sessionid", session), ("steamid_sender", sender.to_string()), ("note", String::new())])
            };
            let r = match post(web, &url, &inv_url, &form).await {
                Ok((ok, v)) if v.is_object() => {
                    if ok && v.get("success").and_then(num) == Some(1) {
                        Ok(())
                    } else {
                        Err(message(&v).unwrap_or_else(|| tr!("Steam не принял ответ на подарок. Возможно, он уже получен.", "Steam did not take the answer. The gift may already be answered.").into()))
                    }
                }
                _ => Err(unknown_result()),
            };
            let mut s = st.locked();
            if r.is_ok() {
                if let Some(Ok(g)) = &mut s.trade.econ.gifts {
                    g.retain(|x| x.id != id);
                }
            }
            Some(match (r, accept) {
                (Ok(()), true) => tr!("Подарок принят.", "Gift accepted.").into(),
                (Ok(()), false) => tr!("Подарок отклонен, отправитель получит деньги обратно.", "Gift declined, the sender gets a refund.").into(),
                (Err(e), _) => trf!("Не получилось: {e}", "Failed: {e}"),
            })
        }
        EconCmd::PartnerInventory { partner, appid, ctx } => {
            let r = steam::steam_client::inventory_of(web, partner, appid, ctx, crate::lang::steam()).await.map_err(|e| {
                let t = format!("{e:#}");
                if t.contains("403") || t.contains("null") {
                    tr!("инвентарь скрыт настройками приватности", "the inventory is hidden by privacy settings").to_string()
                } else {
                    t
                }
            });
            st.locked().trade.econ.partner_inv.insert((partner, appid, ctx), r);
            None
        }
        EconCmd::SendOffer { partner, token, give, get, message: text } => {
            let params = if token.is_empty() { serde_json::json!({}) } else { serde_json::json!({ "trade_offer_access_token": token }) };
            let form: Form = vec![
                ("sessionid", session),
                ("serverid", "1".into()),
                ("partner", partner.to_string()),
                ("tradeoffermessage", text),
                ("json_tradeoffer", offer_json(&give, &get).to_string()),
                ("captcha", String::new()),
                ("trade_offer_create_params", params.to_string()),
            ];
            let account = partner.saturating_sub(76561197960265728);
            let referer = if token.is_empty() {
                format!("{COMMUNITY}/tradeoffer/new/?partner={account}")
            } else {
                format!("{COMMUNITY}/tradeoffer/new/?partner={account}&token={token}")
            };
            let r = match post(web, &format!("{COMMUNITY}/tradeoffer/new/send"), &referer, &form).await {
                Ok((_, v)) => match v.get("tradeofferid").and_then(num) {
                    Some(id) => Ok((id.to_string(), truthy(v.get("needs_mobile_confirmation")) || truthy(v.get("needs_email_confirmation")))),
                    None => Err(message(&v).unwrap_or_else(|| tr!("Steam не отправил предложение.", "Steam did not send the offer.").into())),
                },
                Err(_) => Err(unknown_result()),
            };
            let msg = match &r {
                Ok((_, true)) => tr!("Предложение создано: подтвердите его в мобильном приложении Steam.", "Offer made: confirm it in the Steam Mobile app.").to_string(),
                Ok((_, false)) => tr!("Предложение обмена отправлено.", "Trade offer sent.").to_string(),
                Err(e) => trf!("Предложение не отправлено: {e}", "The offer was not sent: {e}"),
            };
            st.locked().trade.econ.offer_sent = Some(r.map(|x| x.0));
            Some(msg)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn get<'a>(f: &'a Form, k: &str) -> &'a str {
        f.iter().find(|(n, _)| *n == k).map(|(_, v)| v.as_str()).unwrap_or("")
    }

    #[test]
    fn listing_and_order_forms() {
        let info = PurchaseInfo { wallet_currency: 3, market_minimum: 1, country: "DE".into(), ..Default::default() };
        let l = Listing { listing_id: 1, appid: 730, hash: "Case".into(), name: "Case".into(), currency: 3, price: 53, fee: 7 };
        let f = buy_listing_form("s", &l, &info);
        for (k, v) in [("subtotal", "53"), ("fee", "7"), ("total", "60"), ("quantity", "1"), ("currency", "3"), ("billing_country", "DE")] {
            assert_eq!(get(&f, k), v, "{k}");
        }
        assert!(buy_order_form("s", 730, "Chroma Case", u64::MAX / 2, 4, &info).is_none());
        assert_eq!(order_total(1000, 1000, 0.0), Some((1_000_000, 0)));
        assert!(order_total(1000, 2, 10.0).unwrap().1 > 0);
        let f = buy_order_form("s", 730, "Chroma Case", 25, 4, &info).unwrap();
        for (k, v) in [("price_total", "100"), ("quantity", "4"), ("tradefee_tax", "0")] {
            assert_eq!(get(&f, k), v, "{k}");
        }
        assert_eq!(info.min_order_price(), 3);
    }

    #[test]
    fn purchase_answers() {
        assert_eq!(purchase_step(true, &json!({"wallet_info":{}}), false, false), Step::Done);
        assert_eq!(purchase_step(true, &json!({"success":1,"buy_orderid":"5"}), true, false), Step::Done);
        assert_eq!(purchase_step(false, &json!({"need_confirmation":true,"confirmation":{"confirmation_id":"77"}}), false, false), Step::Confirm("77".into()));
        assert!(matches!(purchase_step(true, &Value::Null, false, false), Step::Failed(_)));
        assert!(matches!(purchase_step(false, &json!({"message":"sold"}), false, false), Step::Failed(m) if m == "sold"));
    }

    #[test]
    fn cheapest_listing_not_mine() {
        let page = r#"x = "[{\"listingid\":\"10\",\"bMine\":true,\"eCurrency\":3,\"unPricePerUnit\":1,\"unFeePerUnit\":1},{\"listingid\":\"11\",\"eCurrency\":3,\"unPricePerUnit\":40,\"unFeePerUnit\":6},{\"listingid\":\"12\",\"eCurrency\":3,\"unPricePerUnit\":30,\"unFeePerUnit\":4}]";"#;
        let l = parse_cheapest_listing(page, 730, "h", "n").unwrap();
        assert_eq!((l.listing_id, l.price, l.fee), (12, 30, 4));
        assert!(parse_cheapest_listing("<html></html>", 730, "h", "n").is_none());
    }

    #[test]
    fn boosters_and_gems() {
        let page = r#"CBoosterCreatorPage.Init( [{"appid":440,"name":"Team Fortress 2","series":1,"price":"400","unavailable":false},{"appid":70,"name":"Half-Life","series":1,"price":"600","unavailable":true,"available_at_time":"23 Nov"}], 1000, "900", 100, "x" );"#;
        let b = parse_boosters(page).unwrap();
        assert_eq!((b.gems, b.tradable_gems, b.untradable_gems), (1000, 900, 100));
        assert_eq!(b.games[0].name, "Half-Life");
        let now = parse_boosters(r#"CBoosterCreatorPage.Init( [{"appid":220,"name":"Half-Life 2","series":1,"price":"750"}], parseFloat( "60" ), parseFloat( "50" ), parseFloat( "10" ), 1 );"#).unwrap();
        assert_eq!((now.gems, now.tradable_gems, now.untradable_gems), (60, 50, 10));
        assert_eq!(b.choice(&b.games[0]), BoosterChoice::Unavailable);
        assert_eq!(b.choice(&b.games[1]), BoosterChoice::Make(1));
        assert_eq!(parse_grind(true, &json!({"success":1,"goo_value_received ":"40"}), 30), Ok(40));
        assert!(parse_grind(true, &json!({"success":2}), 30).is_err());
        let cards = parse_opened_booster(&json!({"success":1,"rgItems":[{"name":"Scout","image":"https://x","foil":1}]})).unwrap();
        assert!(cards[0].foil);
    }

    #[test]
    fn gifts_and_trade_url() {
        let html = r#"<div id="pending_gift_123"><img src="https://cdn/x.jpg"><div class="gift_name">Portal 2</div><div class="gift_sender">Bob</div>
            <a onclick="DoAcceptGift( '123', true )"></a><a onclick="ShowDeclineGiftOptions( '123', '76561198000000000' )"></a></div>"#;
        let g = parse_gifts(html);
        assert_eq!(g.len(), 1);
        assert_eq!((g[0].id, g[0].sender, g[0].name.as_str()), (123, 76561198000000000, "Portal 2"));
        assert!(g[0].can_add_to_library && !g[0].can_keep_in_inventory);
        // One gift spread over several elements: an empty wrapper, a heading, a profile link, one "accept" button.
        let split = r#"<div id="pending_gift_333"></div><div id="pending_gift_333_l"><img src="https://cdn/h.jpg"></div>
            <div id="pending_gift_333_r"><h2>Hollow Knight</h2><a href="https://steamcommunity.com/profiles/76561198000000000">Ann</a>
            <div onclick="ShowAcceptGiftOptions( '333' );"></div></div>"#;
        let g = parse_gifts(split);
        assert_eq!(g.len(), 1);
        assert_eq!((g[0].name.as_str(), g[0].sender, g[0].sender_name.as_str(), g[0].image.as_str()), ("Hollow Knight", 76561198000000000, "Ann", "https://cdn/h.jpg"));
        assert!(g[0].can_add_to_library && g[0].can_keep_in_inventory);
        assert_eq!(parse_trade_url("https://steamcommunity.com/tradeoffer/new/?partner=39734272&token=Ab-c_9"), Some((76561198000000000, "Ab-c_9".into())));
        assert_eq!(parse_trade_url("https://evil.example/tradeoffer/new/?partner=1"), None);
        let j = offer_json(&[Asset { appid: 753, ctx: 6, assetid: "5".into(), amount: 1 }], &[]);
        assert_eq!(j["version"], 2);
        assert_eq!(j["me"]["assets"][0]["contextid"], "6");
    }
}
