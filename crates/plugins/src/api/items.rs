//! The inventory and the market: `inventory`, `item_info`, `tradable_items`, `marketable_items`,
//! `inventory_value`, `market_price`, `market_prices`, `currency`.
//!
//! Prices are cents of the wallet's currency. What a game costs is another thing: `store_price`.

use super::{Map, Res, ToScript, api, app, object};
use crate::host::{Host, Request, Shared, Snapshot};
use rhai::{Array, Dynamic, Engine};

/// Names in one question for prices.
const MAX_NAMES: usize = 500;

#[derive(Debug, Clone, Default)]
pub struct InventoryItem {
    pub asset_id: u64,
    pub class_id: u64,
    pub context_id: u64,
    pub amount: u64,
    pub name: String,
    /// "Trading Card".
    pub kind: String,
    pub name_color: String,
    pub icon: String,
    pub tradable: bool,
    pub marketable: bool,
    pub market_hash_name: String,
    pub description: Vec<String>,
}

impl Snapshot {
    fn price(&self, app_id: u32, name: &str) -> Option<u64> {
        self.prices.get(&(app_id, name.to_string())).copied()
    }

    fn item(&self, app_id: u32, i: &InventoryItem) -> Map {
        let icon = |size: &str| if i.icon.is_empty() { String::new() } else { format!("https://community.akamai.steamstatic.com/economy/image/{}/{size}", i.icon) };
        object! {
            "app_id": app_id,
            // Numbers of items do not fit everywhere, so they are text.
            "context_id": i.context_id.to_string(),
            "asset_id": i.asset_id.to_string(),
            "class_id": i.class_id.to_string(),
            "amount": i.amount,
            "name": &i.name,
            "type": &i.kind,
            "market_hash_name": &i.market_hash_name,
            "tradable": i.tradable,
            "marketable": i.marketable,
            "color": &i.name_color,
            "icon": icon("192x192"),
            "icon_large": icon("512x512"),
            "description": i.description.iter().filter(|l| !l.trim().is_empty()).take(50).collect::<Vec<_>>(),
            "price": self.price(app_id, &i.market_hash_name),
            // Part of the API, but not known here.
            "tags": Array::new().to_script(),
            "trade_hold_days": 0_u32,
            "market_hold_days": 0_u32,
            "commodity": false,
        }
    }
}

/// `f` of a loaded inventory, or nothing after asking for it.
fn with_items(h: &mut Host, app_id: i64, context_id: i64, f: impl FnOnce(&mut Host, u32, &[InventoryItem]) -> Dynamic) -> Res<Dynamic> {
    let key = (app(app_id)?, context_id as u64);
    let all = h.snapshot.inventory.clone();
    if let Some(items) = all.get(&key) {
        return Ok(f(h, key.0, items));
    }
    h.load(Request::LoadInventory(key.0, key.1));
    Ok(Dynamic::UNIT)
}

/// The items `keep` picks, as scripts see them.
fn items_where(h: &mut Host, app_id: i64, context_id: i64, keep: fn(&InventoryItem) -> bool) -> Res<Dynamic> {
    with_items(h, app_id, context_id, |h, app, items| items.iter().filter(|i| keep(i)).map(|i| h.snapshot.item(app, i)).collect::<Vec<_>>().to_script())
}

pub(crate) fn register(e: &mut Engine, host: &Shared) {
    api! { e, host;
        "currency" = |h| -> String { Ok(h.snapshot.currency.clone()) }
        "market_price"[InventoryRead] = |h, app_id: i64, name: &str| -> Dynamic {
            let id = app(app_id)?;
            let price = h.snapshot.price(id, name);
            if price.is_none() {
                h.load(Request::Prices(id, vec![name.into()]));
            }
            Ok(price.to_script())
        }
        "market_prices"[InventoryRead] = |h, app_id: i64, names: Array| -> Map {
            let id = app(app_id)?;
            let known: Map = names.into_iter().take(MAX_NAMES).map(|n| n.to_string()).map(|n| { let p = h.snapshot.price(id, &n); (n.into(), p.to_script()) }).collect();
            let unknown: Vec<String> = known.iter().filter(|(_, p)| p.is_unit()).map(|(n, _)| n.to_string()).collect();
            if !unknown.is_empty() {
                h.load(Request::Prices(id, unknown));
            }
            Ok(known)
        }
        "inventory"[InventoryRead] = |h, app_id: i64, context_id: i64| -> Dynamic { items_where(h, app_id, context_id, |_| true) }
        "tradable_items"[InventoryRead] = |h, app_id: i64, context_id: i64| -> Dynamic { items_where(h, app_id, context_id, |i| i.tradable) }
        "marketable_items"[InventoryRead] = |h, app_id: i64, context_id: i64| -> Dynamic { items_where(h, app_id, context_id, |i| i.marketable) }
        "item_info"[InventoryRead] = |h, app_id: i64, context_id: i64, asset_id: &str| -> Dynamic {
            let asset: u64 = asset_id.parse().map_err(|_| "asset_id must be a number in a string")?;
            with_items(h, app_id, context_id, |h, app, items| items.iter().find(|i| i.asset_id == asset).map(|i| h.snapshot.item(app, i)).to_script())
        }
        // What the inventory is worth by the prices known so far; the rest is asked for.
        "inventory_value"[InventoryRead] = |h, app_id: i64, context_id: i64| -> Dynamic {
            with_items(h, app_id, context_id, |h, app, items| {
                let (mut total, mut priced, mut unpriced) = (0_u64, 0_u32, 0_u32);
                let mut unknown: Vec<String> = Vec::new();
                for i in items.iter().filter(|i| i.marketable) {
                    match h.snapshot.price(app, &i.market_hash_name) {
                        Some(p) => {
                            total = total.saturating_add(p.saturating_mul(i.amount.max(1)));
                            priced += 1;
                        }
                        None => {
                            unpriced += 1;
                            unknown.push(i.market_hash_name.clone());
                        }
                    }
                }
                unknown.sort_unstable();
                unknown.dedup();
                unknown.truncate(MAX_NAMES);
                if !unknown.is_empty() {
                    h.load(Request::Prices(app, unknown));
                }
                object! {"total": total, "priced": priced, "unpriced": unpriced, "currency": &h.snapshot.currency}.into()
            })
        }
    }
}
