//! The store: `app_details`, `store_price`, `store_search`, `wishlist`, `wishlist_items`.
//!
//! Prices are in cents of the store's currency and never mixed with those of the market.

use super::{Map, Res, ToScript, api, app, object, within_a_minute};
use crate::HostEvent;
use crate::host::{Host, Request, Shared};
use rhai::{Array, Dynamic, Engine};
use std::time::Instant;

/// New questions to the store a plugin may ask in a minute.
pub(crate) const LOOKUPS_PER_MINUTE: usize = 30;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct StorePrice {
    /// Cents without a discount.
    pub initial: Option<u64>,
    /// Cents to pay now.
    pub final_: Option<u64>,
    /// Percent off.
    pub discount: u8,
    /// "USD", "EUR"...
    pub currency: String,
    /// As the store writes it: "$9.99".
    pub text: Option<String>,
}

/// The store page of a game.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct StoreApp {
    pub app_id: u32,
    pub name: String,
    pub kind: String,
    pub short_description: String,
    pub developers: Vec<String>,
    pub publishers: Vec<String>,
    pub genres: Vec<String>,
    pub categories: Vec<String>,
    pub release_date: String,
    pub coming_soon: bool,
    pub is_free: bool,
    pub price: Option<StorePrice>,
    pub metacritic: Option<u32>,
    pub recommendations: Option<u64>,
    /// "windows", "macos", "linux".
    pub platforms: Vec<&'static str>,
    pub website: Option<String>,
    pub header: String,
    pub background: String,
    pub dlc: Vec<u32>,
    pub demo: Option<u32>,
}

/// One result of a search.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct StoreHit {
    pub app_id: u32,
    pub name: String,
    pub header: String,
    pub price: StorePrice,
}

fn price(p: &StorePrice, free: bool) -> Map {
    object! {"initial": p.initial, "final": p.final_, "discount": p.discount, "currency": &p.currency, "text": &p.text, "free": free}
}

fn details(a: &StoreApp) -> Map {
    object! {
        "app_id": a.app_id,
        "name": &a.name,
        "type": &a.kind,
        "short_description": &a.short_description,
        "developers": &a.developers,
        "publishers": &a.publishers,
        "genres": &a.genres,
        "categories": &a.categories,
        "release_date": &a.release_date,
        "coming_soon": a.coming_soon,
        "free": a.is_free,
        "price": a.price.as_ref().map(|p| price(p, a.is_free)),
        "metacritic": a.metacritic,
        "recommendations": a.recommendations,
        "platforms": a.platforms.clone(),
        "website": &a.website,
        "header": &a.header,
        "background": &a.background,
        "dlc": &a.dlc,
        "demo": a.demo,
        "store_url": format!("https://store.steampowered.com/app/{}/", a.app_id),
    }
}

/// What the game costs. A free one costs 0, one that cannot be bought says so.
fn cost(a: &StoreApp) -> Map {
    match (&a.price, a.is_free) {
        (p, true) => price(&StorePrice { initial: Some(0), final_: Some(0), ..p.clone().unwrap_or_default() }, true),
        (Some(p), false) => price(p, false),
        (None, false) => failed("not for sale"),
    }
}

fn failed(why: &str) -> Map {
    object! {"error": why}
}

/// Ask the store, unless the same is asked already. The store itself allows only so many questions,
/// so a plugin gets its share; the rest waits until the script asks again.
fn look_up(h: &mut Host, r: Request) {
    let key = format!("{r:?}");
    h.lookups.retain(|_, t| within_a_minute(t));
    if h.lookups.contains_key(&key) {
        return;
    }
    if h.lookups.len() >= LOOKUPS_PER_MINUTE {
        if !std::mem::replace(&mut h.lookups_logged, true) {
            h.log(&format!("store lookups are limited to {LOOKUPS_PER_MINUTE} a minute; the rest come later"));
        }
        return;
    }
    h.lookups_logged = false;
    if h.load(r) {
        h.lookups.insert(key, Instant::now());
    }
}

/// `f` of a store page, or nothing after asking for it.
fn with_page(h: &mut Host, app_id: i64, f: fn(&StoreApp) -> Map) -> Res<Dynamic> {
    let id = app(app_id)?;
    if let Some(page) = h.snapshot.store.get(&id) {
        return Ok(page.as_ref().map_or_else(|e| failed(e), f).into());
    }
    look_up(h, Request::StoreDetails(id));
    Ok(Dynamic::UNIT)
}

/// A search as it is asked and remembered.
fn search_key(term: &str) -> String {
    term.trim().to_lowercase().chars().take(100).collect()
}

pub(crate) fn register(e: &mut Engine, host: &Shared) {
    api! { e, host;
        "app_details"[StoreRead] = |h, app_id: i64| -> Dynamic { with_page(h, app_id, details) }
        "store_price"[StoreRead] = |h, app_id: i64| -> Dynamic { with_page(h, app_id, cost) }
        "store_search"[StoreRead] = |h, term: &str| -> Dynamic {
            let key = search_key(term);
            if key.is_empty() {
                return Ok(Array::new().into());
            }
            let hit = |x: &StoreHit| object! {"app_id": x.app_id, "name": &x.name, "header": &x.header, "price": price(&x.price, x.price.final_ == Some(0))};
            match h.snapshot.searches.get(&key) {
                Some(Ok(hits)) => Ok(hits.iter().map(hit).collect::<Vec<_>>().to_script()),
                Some(Err(e)) => Ok(failed(e).into()),
                None => {
                    look_up(h, Request::StoreSearch(key));
                    Ok(Dynamic::UNIT)
                }
            }
        }
        "wishlist"[StoreRead] = |h| -> Array { Ok(h.snapshot.wishlist.iter().map(|(id, _)| id.to_script()).collect()) }
        "wishlist_items"[StoreRead] = |h| -> Array {
            let names = &h.snapshot.app_names;
            Ok(h.snapshot.wishlist.iter().enumerate().map(|(i, (id, added))| object! {
                "app_id": *id,
                "name": names.get(id).map_or("", String::as_str),
                "added": *added,
                "rank": i + 1,
            }.into()).collect())
        }
    }
}

/// The event for what came to the wishlist and what left it. A new order is no change.
pub fn wishlist_changes(before: &[u32], after: &[u32]) -> Option<HostEvent> {
    let missing = |from: &[u32], in_: &[u32]| -> Vec<u32> { from.iter().copied().filter(|id| !in_.contains(id)).collect() };
    let (added, removed) = (missing(after, before), missing(before, after));
    (!added.is_empty() || !removed.is_empty()).then_some(HostEvent::WishlistChanged { added, removed })
}
