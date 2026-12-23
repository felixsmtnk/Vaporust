//! Steam store: data and network requests.
//!
//! Lists (search, discounts, wishlist) store only appids; game details
//! (`StoreAppInfo`: price, description, images...) are loaded lazily - for the games
//! visible in the window, in batches of 50. Everything lives in a separate Arc<Mutex<StoreState>>, not in
//! NetState, which is copied on every frame.

use steam::steam_client::{SteamClient, StoreAppInfo};
use eframe::egui;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

/// Store text language.
fn lang() -> &'static str {
    crate::lang::steam()
}

/// Selectable price regions (country code, name).
#[allow(non_snake_case)]
pub fn COUNTRIES() -> [(&'static str, &'static str); 10] {
    [
    ("UA", tr!("Украина (₴)", "Ukraine (₴)")),
    ("RU", tr!("Россия (₽)", "Russia (₽)")),
    ("KZ", tr!("Казахстан (₸)", "Kazakhstan (₸)")),
    ("BY", tr!("Беларусь", "Belarus")),
    ("GE", tr!("Грузия ($)", "Georgia ($)")),
    ("PL", tr!("Польша (zł)", "Poland (zł)")),
    ("DE", tr!("Германия (€)", "Germany (€)")),
    ("TR", tr!("Турция ($)", "Turkey ($)")),
    ("US", tr!("США ($)", "USA ($)")),
    ("GB", tr!("Великобритания (£)", "United Kingdom (£)")),
]
}

#[derive(Default)]
pub struct Extras {
    pub players: Option<i32>,
    /// News of the game (Steam events), newest first.
    pub feed: Option<Vec<crate::newsfeed::FeedItem>>,
    pub similar: Option<Vec<u32>>,
    /// System requirements of every system the game runs on: (system, minimum, recommended), as text.
    pub requirements: Vec<(&'static str, String, String)>,
    /// Trailer link (video, opens in a browser), genres and the game support page.
    pub trailer: Option<String>,
    pub genres: Vec<String>,
    pub support: Option<String>,
    pub facts: Facts,
    /// Steam Deck: 1 unsupported, 2 playable, 3 verified, 0 - not checked by Valve.
    pub deck: u8,
    pub friends: Option<FriendsPlay>,
    /// Reviews from the community page (loaded on a button click).
    pub reviews: Option<Reviews>,
    /// The newest reviews, for the narrow column.
    pub newest: Option<Vec<Review>>,
    /// What only the web page of the store knows.
    pub page: Option<Arc<crate::storepage::StorePage>>,
}

/// Review request numbers, unique for the run.
static REVIEW_SEQ: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// Grows when the store cache is dropped (language change): the "already asked" marks of the
/// interface include it, so the pages are asked for again.
pub static CACHE_GEN: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// The current cache generation. A background answer is stored only if the generation did not
/// change while it was loading: otherwise it is in the old language (or for the old region).
pub fn gen() -> u32 {
    CACHE_GEN.load(std::sync::atomic::Ordering::Relaxed)
}

/// Game reviews: the chosen order and language, loaded pages.
#[derive(Default, Clone)]
pub struct Reviews {
    /// Order (index in REVIEW_SORTS()).
    pub sort: u8,
    /// 0 - all, 1 - positive, 2 - negative.
    pub kind: u8,
    /// Review language: Steam code from REVIEW_LANGS() ("russian", "all"...). A code, not a list
    /// position: the list order follows the interface language.
    pub lang: &'static str,
    /// Number of the latest request: an answer to an older one is dropped.
    pub seq: u32,
    pub pages: u32,
    pub list: Vec<Review>,
    pub more: bool,
    /// Next page cursor (Steam pages reviews by it).
    pub cursor: Option<String>,
    pub loading: bool,
    pub error: Option<String>,
}

impl Reviews {
    /// Start a request for (order, language, page). Returns the page to fetch and the request
    /// number, or None if the same order and language is already loading.
    /// A changed order or language starts over from page 1 with no cursor: a Steam cursor belongs
    /// to one order and language, and the loaded list must not mix languages.
    pub fn begin(&mut self, sort: u8, kind: u8, lang: &'static str, mut page: u32) -> Option<(u32, u32)> {
        let same = self.sort == sort && self.lang == lang && self.kind == kind;
        if self.loading && same {
            return None;
        }
        // "Next page" of other criteria than the current ones: a request left over from the frame in
        // which the user changed the order or language - it must not switch the choice back.
        if !same && page > 1 {
            return None;
        }
        if !same || page <= 1 {
            page = 1;
            let seq = self.seq;
            *self = Reviews { sort, kind, lang, seq, ..Default::default() };
        }
        // The number is unique for the whole run (not per object): after the cache is dropped (language
        // change) a new object would start from 1 again and accept an old answer as its own.
        self.seq = REVIEW_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
        self.loading = true;
        Some((page, self.seq))
    }
}

#[derive(Clone, Debug)]
pub struct Review {
    pub positive: bool,
    pub hours: String,
    pub date: String,
    pub author: String,
    pub text: String,
    pub url: String,
    pub avatar: String,
    /// How many found it helpful / funny.
    pub helpful_n: u32,
    pub funny_n: u32,
    /// Awards (Steam points reactions): (reaction id, count).
    pub awards: Vec<(u32, u32)>,
    /// "Products on account: N".
    pub products: String,
}

impl StoreState {
    /// true once for each thing: time to ask for it.
    pub fn first_ask(&self, what: impl Into<String>) -> bool {
        self.asked.borrow_mut().insert(what.into())
    }

    /// The language or the price region changed: texts and prices are loaded anew.
    pub fn forget_texts(&mut self) {
        self.asked.borrow_mut().clear();
        self.apps.clear();
        self.requested.clear();
        self.extras.clear();
        self.charts.clear();
        self.curators.clear();
        self.review_full.clear();
        self.price_hist.clear();
        self.gift.clear();
        self.offers.clear();
        self.curator_info.clear();
        self.curator_picks.clear();
        self.top_curators = None;
        self.suggest = None;
        self.deals = None;
        self.events = None;
        self.browse.clear();
        self.tags.clear();
        self.filters = None;
        self.similar.clear();
        CACHE_GEN.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }
}

#[derive(Default)]
pub struct StoreState {
    /// What pages already asked for ("curator 5", "offer 232"...): lives and dies with the answers, so
    /// after a change of region, language or account everything is asked again.
    asked: std::cell::RefCell<HashSet<String>>,
    /// Price country; empty - not determined yet.
    pub country: String,
    /// Game details by appid (for the current country).
    pub apps: HashMap<u32, StoreAppInfo>,
    /// Details already requested (so we do not ask again).
    pub requested: HashSet<u32>,
    pub deals: Option<Result<Vec<u32>, String>>,
    /// Own wishlist, by priority.
    pub wishlist: Option<Result<Vec<u32>, String>>,
    /// Steam events and sales: (appid, what event, until when).
    pub events: Option<Result<Vec<(u32, String, u64)>, String>>,
    /// Extra game page data: player count, news, reviews, similar games.
    pub extras: HashMap<u32, Extras>,
    /// Error of the last action (for example adding to the wishlist).
    pub error: Option<String>,
    /// A friend's wishlist: (SteamID, name, list by priority).
    pub friend_wishlist: Option<(u64, String, Option<Result<Vec<u32>, String>>)>,
    /// Discounts on wishlisted games (for notifications); sales_gen grows on every check.
    pub sales: Vec<Sale>,
    pub sales_gen: u64,
    /// Paid games that are free to keep right now.
    pub free_now: Vec<Sale>,
    /// Wishlist at the last check: (appid, name, not released yet).
    pub wish_status: Vec<(u32, String, bool)>,
    /// Reviews by URL: full text and id; the vote result.
    pub review_full: HashMap<String, Result<(String, u64, String), String>>,
    /// Own review votes in this session: URL -> 0 helpful, 1 not helpful, 2 funny.
    pub review_mine: HashMap<String, u8>,
    pub review_vote: HashMap<String, String>,
    /// Charts: number -> (appid, label).
    pub charts: HashMap<u8, Result<Vec<(u32, String)>, String>>,
    /// Games hidden from recommendations ("Not interested"); None - the list is not loaded yet.
    pub ignored: Option<HashSet<u32>>,
    pub filters: Option<Result<crate::storesearch::Filters, String>>,
    /// Types and categories of the library games (for its filters).
    pub facts: HashMap<u32, crate::libfacts::Facts>,
    /// Curators followed during this session (Steam does not report the list here).
    pub followed: HashSet<u64>,
    /// Followed games (None - not asked yet).
    pub followed_apps: Option<HashSet<u32>>,
    /// Discovery queue.
    pub discovery: Option<Result<Vec<u32>, String>>,
    /// Curators who reviewed the game.
    pub curators: HashMap<u32, Result<Vec<crate::actions::Curator>, String>>,
    /// Search suggestions: (query, games).
    pub suggest: Option<(String, Vec<crate::storeextra::Suggestion>)>,
    /// Price history by game.
    pub price_hist: HashMap<u32, Result<crate::storeextra::PriceHistory, String>>,
    /// Gift checks: (game, friend) -> result.
    pub gift: HashMap<(u32, u64), Result<crate::storeextra::GiftCheck, String>>,
    /// Bundle and package pages: (bundle, id) -> page.
    pub offers: HashMap<(bool, u32), Result<crate::storeextra::Offer, String>>,
    /// Followed curators by name and, per game, the followed curators who recommend it.
    pub followed_names: HashMap<u64, String>,
    pub curations: HashMap<u32, Vec<u64>>,
    /// Curator pages; their reviews (list, total, loading).
    pub curator_info: HashMap<u64, Result<crate::storeextra::CuratorInfo, String>>,
    pub curator_picks: HashMap<u64, (Vec<crate::storeextra::Pick>, u64, bool)>,
    pub top_curators: Option<Result<Vec<crate::storeextra::CuratorInfo>, String>>,
    /// Store catalogue lists by their query, and the tags to choose from (number, name).
    pub browse: HashMap<String, Browse>,
    pub tags: Vec<(u32, String)>,
    /// Games like this one ("Because you played...").
    pub similar: HashMap<u32, Vec<u32>>,
}

/// A wishlisted game on sale.
#[derive(Clone)]
pub struct Sale {
    pub appid: u32,
    pub name: String,
    pub pct: i32,
    /// Discounted price (as text, in the region currency).
    pub price: String,
    /// End of the discount (unix), 0 - unknown.
    pub end: u64,
}

pub type SharedStore = Arc<Mutex<StoreState>>;

/// Store commands (handled in the network thread).
pub enum StoreCmd {
    /// Games similar to this one, for a shelf of the storefront.
    Similar(u32),
    Deals,
    /// Events and sales (daily/weekend deals, releases, updates).
    Events,
    Wishlist,
    /// Check discounts on wishlisted games (for notifications).
    WishlistSales,
    /// Paid games given away right now.
    FreeNow,
    /// A friend's wishlist (if their privacy settings allow it).
    FriendWishlist(u64),
    /// Game reviews: order (REVIEW_SORTS()), language code (REVIEW_LANGS()), page (from 1).
    Reviews { appid: u32, sort: u8, kind: u8, lang: &'static str, page: u32 },
    /// Full review text (by its URL) and a review vote (0 helpful, 1 not helpful, 2 funny).
    ReviewFull(String),
    ReviewVote { url: String, kind: u8 },
    /// Details for these games (lazily, for those visible in the list).
    Details(Vec<u32>),
    /// Game page: details + player count, news, reviews, similar games.
    Page(u32),
    /// Add to the wishlist (true) or remove.
    WishlistSet(u32, bool),
    /// Change the price region (resets details).
    Country(String),
    /// A Steam chart (index in CHARTS()).
    Charts(u8),
    /// Discovery queue: mark `skip` as viewed, `rebuild` - build a new one.
    Discovery { rebuild: bool, skip: Vec<u32> },
    /// "Ignore": hide a game from store recommendations (true) or bring it back; `elsewhere` - because
    /// it was played on another platform.
    Ignore { appid: u32, on: bool, elsewhere: bool },
    /// Follow the game (its announcements in the activity feed) or stop.
    Follow(u32, bool),
    /// How many play the game now.
    Online(u32),
    /// The newest reviews of the game page.
    NewestReviews(u32, &'static str),
    /// Follow (true) or unfollow a curator (its clan number).
    FollowCurator(u64, bool),
    /// Which games are already hidden from recommendations (once per session).
    IgnoredList,
    /// Suggestions while typing in the store search.
    Suggest(String),
    /// Price history from IsThereAnyDeal (the user's own key).
    PriceHistory { appid: u32, key: String },
    /// Can this game be gifted to that friend (their region price).
    GiftCheck { appid: u32, friend: u64 },
    /// A bundle's (true) or package's page.
    Offer { bundle: bool, id: u32 },
    /// A curator's page and the first reviews; more reviews from `start`.
    Curator(u64),
    CuratorPicks { id: u64, start: u32 },
    /// The most followed curators.
    TopCurators,
    /// A page of the store catalogue: `query` is the filter part of the store search address
    /// ("tags=1663", "filter=popularnew"), `start` - from which game on.
    Browse { query: String, start: u32 },
    /// Names of the popular store tags in the interface language.
    Tags,
    /// Filters of the search page.
    Filters,
    /// Types and categories of the library games.
    Facts(Vec<u32>),
}

/// One opened list of the store catalogue.
#[derive(Clone, Default)]
pub struct Browse {
    pub ids: Vec<u32>,
    pub total: u32,
    /// Where the next page starts: bundles are counted by Steam, but not listed here.
    pub next: u32,
    pub loading: bool,
    pub error: Option<String>,
}

/// Russian name of a Steam event kind (MarketingMessage).
pub fn event_kind(kind: &str) -> String {
    match kind {
        "MidweekDeal" => tr!("скидка середины недели", "midweek deal"),
        "WeekendDeal" => tr!("скидка на выходные", "weekend deal"),
        "DailyDeal" => tr!("скидка дня", "daily deal"),
        "NowAvailable" => tr!("уже вышла", "already released"),
        "Update" => tr!("обновление", "update"),
        "FreeWeekend" => tr!("бесплатные выходные", "free weekend"),
        "FreeToPlay" => tr!("бесплатно", "free"),
        "Sale" | "PublisherSale" | "FranchiseSale" => tr!("распродажа", "sale"),
        "DLCNowAvailable" => tr!("новое дополнение", "new DLC"),
        "PreOrder" | "Preorder" => tr!("предзаказ", "pre-order"),
        other => return other.to_string(),
    }
    .to_string()
}

fn err<E: std::fmt::Display>(e: E) -> String {
    format!("{e:#}")
}

/// Determine the price country if not set yet (by the IP of the Steam connection).
/// Price region: chosen manually, otherwise the Steam wallet country (account region), otherwise the
/// connection country (by IP - different when traveling).
/// The country of the wallet ("" - unknown): what the account really pays with.
pub(crate) async fn wallet_country(client: &SteamClient) -> String {
    let Ok(web) = crate::webapi::web_session(client).await else { return String::new() };
    steam::steam_client::wallet_via(&web).await.map(|w| w.country.to_uppercase()).unwrap_or_default()
}

async fn country(client: &SteamClient, st: &SharedStore) -> String {
    let known = st.lock().unwrap().country.clone();
    if !known.is_empty() {
        return known;
    }
    let mut cc = wallet_country(client).await;
    if cc.is_empty() {
        cc = client.ip_country().unwrap_or("US").to_string();
    }
    let mut s = st.lock().unwrap();
    if s.country.is_empty() {
        s.country = cc;
    }
    s.country.clone()
}

/// Load details for games not in the cache yet (in batches of 50).
async fn load_details(client: &SteamClient, ids: Vec<u32>, st: &SharedStore, ctx: &egui::Context) {
    let cc = country(client, st).await;
    let need: Vec<u32> = {
        let mut s = st.lock().unwrap();
        let need: Vec<u32> = ids
            .into_iter()
            .filter(|id| !s.apps.contains_key(id) && !s.requested.contains(id))
            .collect();
        s.requested.extend(need.iter().copied());
        need
    };
    for chunk in need.chunks(50) {
        let g = gen();
        if let Ok(apps) = client.fetch_store_apps(chunk, lang(), &cc).await {
            if gen() != g {
                return; // the language or region changed meanwhile: these are old
            }
            let mut s = st.lock().unwrap();
            for a in apps {
                s.apps.insert(a.app_id, a);
            }
        }
        ctx.request_repaint();
    }
}

pub fn handle(client: &SteamClient, cmd: StoreCmd, st: &SharedStore, ctx: &egui::Context) {
    let (c, st, ctx) = (client.clone(), st.clone(), ctx.clone());
    crate::net::spawn_session(async move {
        match cmd {
            StoreCmd::Deals => {
                let cc = country(&c, &st).await;
                let res = c.discounted_top_sellers(50, lang(), &cc).await.map_err(err);
                if let Ok(ids) = &res {
                    load_details(&c, ids.iter().take(20).copied().collect(), &st, &ctx).await;
                }
                st.lock().unwrap().deals = Some(res);
            }
            StoreCmd::Charts(kind) => {
                let cc = country(&c, &st).await;
                let g = gen();
                let res = fetch_chart(kind, &cc).await;
                if let Ok(v) = &res {
                    load_details(&c, v.iter().take(20).map(|e| e.0).collect(), &st, &ctx).await;
                }
                if gen() == g {
                    st.lock().unwrap().charts.insert(kind, res);
                }
            }
            StoreCmd::Discovery { rebuild, skip } => {
                let cc = country(&c, &st).await;
                for a in skip {
                    let _ = c.discovery_skip(a).await;
                }
                let res = c.discovery_queue(&cc, rebuild).await.map_err(err);
                if let Ok(v) = &res {
                    load_details(&c, v.clone(), &st, &ctx).await;
                }
                st.lock().unwrap().discovery = Some(res);
            }
            StoreCmd::Events => {
                let cc = country(&c, &st).await;
                let res = c.active_store_events(&cc).await.map_err(err).map(|list| {
                    let mut seen = HashSet::new();
                    list.into_iter()
                        .filter(|e| e.app_id != 0 && seen.insert(e.app_id))
                        .map(|e| (e.app_id, event_kind(&e.kind), e.end))
                        .collect::<Vec<_>>()
                });
                if let Ok(v) = &res {
                    load_details(&c, v.iter().take(20).map(|e| e.0).collect(), &st, &ctx).await;
                }
                st.lock().unwrap().events = Some(res);
            }
            StoreCmd::Wishlist => {
                // Order as in Steam ("your preference"): first games with a position (priority 1, 2...),
                // the rest by date added, oldest first. If that fails - as they come.
                let res = match c.steam_id() {
                    Some(me) => match wishlist_ranked(&c, me).await {
                        Ok(v) => Ok(v),
                        Err(_) => c.wishlist(me).await.map_err(err),
                    },
                    None => Err(tr!("нет входа в Steam", "not logged in to Steam").into()),
                };
                st.lock().unwrap().wishlist = Some(res);
            }
            StoreCmd::FreeNow => {
                let cc = country(&c, &st).await;
                // The search also finds free add-ons of paid games: only a price cut to zero counts.
                let Ok((ids, _)) = browse_page("maxprice=free&specials=1", 0, &cc).await else { return };
                let Ok(apps) = c.fetch_store_apps(&ids, lang(), &cc).await else { return };
                let free = apps
                    .into_iter()
                    .filter(|a| a.discount_pct == 100 && !a.is_free)
                    .map(|a| Sale { appid: a.app_id, name: a.name.clone(), pct: 100, price: String::new(), end: a.discount_end.unwrap_or(0) })
                    .collect();
                st.lock().unwrap().free_now = free;
                ctx.request_repaint();
            }
            StoreCmd::WishlistSales => {
                let Some(me) = c.steam_id() else { return };
                let Ok(ids) = c.wishlist(me).await else { return };
                let cc = country(&c, &st).await;
                let mut sales = Vec::new();
                let mut status = Vec::new();
                // Fresh prices (without the store page cache): discounts change.
                for chunk in ids.chunks(50) {
                    if let Ok(apps) = c.fetch_store_apps(chunk, lang(), &cc).await {
                        for a in apps {
                            status.push((a.app_id, a.name.clone(), a.coming_soon));
                            if a.discount_pct > 0 {
                                sales.push(Sale {
                                    appid: a.app_id,
                                    name: a.name.clone(),
                                    pct: a.discount_pct,
                                    price: a.price.clone().unwrap_or_default(),
                                    end: a.discount_end.unwrap_or(0),
                                });
                            }
                        }
                    }
                }
                let mut s = st.lock().unwrap();
                s.sales = sales;
                s.wish_status = status;
                s.sales_gen += 1;
                drop(s);
                ctx.request_repaint();
            }
            StoreCmd::FriendWishlist(id) => {
                let res = c
                    .wishlist(id)
                    .await
                    .map_err(|e| trf!("список закрыт настройками приватности или недоступен ({})", "the list is closed by privacy settings or unavailable ({})", err(e)));
                if let Ok(ids) = &res {
                    load_details(&c, ids.iter().take(30).copied().collect(), &st, &ctx).await;
                }
                let mut s = st.lock().unwrap();
                if let Some(fw) = s.friend_wishlist.as_mut().filter(|f| f.0 == id) {
                    fw.2 = Some(res);
                }
                drop(s);
                ctx.request_repaint();
            }
            StoreCmd::Details(ids) => load_details(&c, ids, &st, &ctx).await,
            StoreCmd::Similar(appid) => {
                let g = gen();
                let cc = country(&c, &st).await;
                let ids = c.similar_apps(appid, 12, lang(), &cc).await.unwrap_or_default();
                if gen() != g {
                    return;
                }
                load_details(&c, ids.clone(), &st, &ctx).await;
                st.lock().unwrap().similar.insert(appid, ids);
                ctx.request_repaint();
            }
            StoreCmd::Page(appid) => {
                let g = gen();
                st.lock().unwrap().extras.entry(appid).or_default();
                ctx.request_repaint();
                load_details(&c, vec![appid], &st, &ctx).await;
                let cc = country(&c, &st).await;
                let (players, similar, page) = tokio::join!(
                    c.current_players(appid),
                    c.similar_apps(appid, 12, lang(), &cc),
                    crate::storepage::load(&c, appid)
                );
                if gen() != g {
                    return;
                }
                {
                    let mut s = st.lock().unwrap();
                    let e = s.extras.entry(appid).or_default();
                    e.players = players.ok();
                    // The page has a longer list of similar games.
                    e.similar = page.as_ref().ok().map(|p| p.similar.ids.clone()).filter(|l| !l.is_empty()).or(similar.ok());
                    match page {
                        Ok(p) => e.page = Some(Arc::new(p)),
                        Err(e) => crate::errlog::write("store page", &e),
                    }
                }
                ctx.request_repaint();
                // Reviews are not loaded separately: store.steampowered.com/appreviews currently answers
                // with a redirect to the home page (checked 2026-11-12). The review summary comes
                // in StoreAppInfo.review_summary, full reviews - via a link in the browser.
                let name = st.lock().unwrap().apps.get(&appid).map(|a| a.name.clone()).unwrap_or_default();
                let feed = crate::newsfeed::of_game(appid, &name, 6).await.unwrap_or_default();
                if gen() != g {
                    return; // the language changed: the page is asked again in the new one
                }
                st.lock().unwrap().extras.entry(appid).or_default().feed = Some(feed);
                // System requirements - from the public store API (api/appdetails), in Russian.
                if let Some(d) = fetch_appdetails(appid).await.filter(|_| gen() == g) {
                    let mut s = st.lock().unwrap();
                    let e = s.extras.entry(appid).or_default();
                    e.requirements = d.requirements;
                    e.trailer = d.trailer;
                    e.genres = d.genres;
                    e.support = d.support;
                    e.facts = d.facts;
                }
                ctx.request_repaint();
                if let Some(f) = crate::libfacts::load(&c, &[appid], &cc).await.ok().and_then(|mut m| m.remove(&appid)) {
                    st.lock().unwrap().extras.entry(appid).or_default().deck = f.deck;
                }
                // Friends who have the game, how much they played ("Is this game relevant to you?").
                if let Ok(v) = crate::webapi::get(&c, "IPlayerService/GetFriendsGameplayInfo/v1", &[("appid", appid.to_string())]).await {
                    let f = parse_friends_play(&v);
                    st.lock().unwrap().extras.entry(appid).or_default().friends = Some(f);
                }
                // The DLC of the page: names and prices.
                let dlc: Vec<u32> = st.lock().unwrap().extras.get(&appid).map(|e| e.facts.dlc.iter().take(60).copied().collect()).unwrap_or_default();
                if !dlc.is_empty() {
                    load_details(&c, dlc, &st, &ctx).await;
                }
                ctx.request_repaint();
            }
            StoreCmd::Reviews { appid, sort, kind, lang, mut page } => {
                let (seq, cursor) = {
                    let mut s = st.lock().unwrap();
                    let r = s.extras.entry(appid).or_default().reviews.get_or_insert_with(Default::default);
                    let Some((p, seq)) = r.begin(sort, kind, lang, page) else {
                        return;
                    };
                    page = p;
                    (seq, r.cursor.clone())
                };
                ctx.request_repaint();
                let res = fetch_reviews(appid, sort, kind, lang, page, cursor).await;
                let mut s = st.lock().unwrap();
                let r = s.extras.entry(appid).or_default().reviews.get_or_insert_with(Default::default);
                if r.seq != seq {
                    return; // another order, language or page was asked for while loading
                }
                r.loading = false;
                match res {
                    Ok((v, next)) => {
                        // A page of reviews that are all known already: Steam has no more of them.
                        let v: Vec<Review> = v.into_iter().filter(|x| r.list.iter().all(|y| y.url != x.url)).collect();
                        r.more = !v.is_empty() && next.is_some();
                        r.cursor = next;
                        r.pages = page;
                        r.list.extend(v);
                        r.error = None;
                    }
                    Err(e) => r.error = Some(e),
                }
            }
            StoreCmd::ReviewFull(url) => {
                let g = gen();
                let r = review_page(&c, &url).await;
                if gen() == g {
                    st.lock().unwrap().review_full.insert(url, r);
                }
            }
            StoreCmd::ReviewVote { url, kind } => {
                let known = st.lock().unwrap().review_full.get(&url).and_then(|r| r.as_ref().ok().map(|x| x.1));
                let id = match known {
                    Some(id) => Ok(id),
                    None => review_page(&c, &url).await.map(|(t, id, at)| {
                        st.lock().unwrap().review_full.insert(url.clone(), Ok((t, id, at)));
                        id
                    }),
                };
                let msg = match id {
                    Ok(id) => match vote_review(&c, id, kind).await {
                        Ok(()) => {
                            st.lock().unwrap().review_mine.insert(url.clone(), kind);
                            String::new()
                        }
                        Err(e) => e,
                    },
                    Err(e) => e,
                };
                st.lock().unwrap().review_vote.insert(url, msg);
            }
            StoreCmd::WishlistSet(appid, add) => {
                let res = c.wishlist_set(appid, add).await;
                let mut s = st.lock().unwrap();
                match res {
                    Ok(_) => {
                        s.error = None;
                        if let Some(Ok(list)) = s.wishlist.as_mut() {
                            list.retain(|a| *a != appid);
                            if add {
                                list.push(appid);
                            }
                        }
                    }
                    Err(e) => s.error = Some(trf!("Список желаемого не изменен: {}", "Wishlist not changed: {}", err(e))),
                }
            }
            StoreCmd::Online(appid) => {
                let n = c.current_players(appid).await.ok();
                st.lock().unwrap().extras.entry(appid).or_default().players = n;
            }
            StoreCmd::Follow(appid, on) => {
                let res = crate::storepage::follow(&c, appid, on).await;
                let mut s = st.lock().unwrap();
                match res {
                    Ok(()) => {
                        s.error = None;
                        if let Some(p) = s.extras.get_mut(&appid).and_then(|e| e.page.as_mut()) {
                            Arc::make_mut(p).following = on;
                        }
                        if let Some(l) = s.followed_apps.as_mut() {
                            if on {
                                l.insert(appid);
                            } else {
                                l.remove(&appid);
                            }
                        }
                    }
                    Err(e) => s.error = Some(trf!("Подписка не изменена: {e}", "The follow was not changed: {e}")),
                }
            }
            StoreCmd::NewestReviews(appid, lang) => {
                // "Most recent" is the order number 1 of the community page or wherever the list has it.
                let sort = REVIEW_SORTS().iter().position(|s| s.0 == "mostrecent").unwrap_or(0) as u8;
                let list = fetch_reviews(appid, sort, 0, lang, 1, None).await.map(|r| r.0).unwrap_or_default();
                st.lock().unwrap().extras.entry(appid).or_default().newest = Some(list);
            }
            StoreCmd::Ignore { appid, on, elsewhere } => {
                let res = ignore(&c, appid, on, elsewhere).await;
                let mut s = st.lock().unwrap();
                match res {
                    Ok(()) => {
                        s.error = None;
                        let set = s.ignored.get_or_insert_with(Default::default);
                        if on {
                            set.insert(appid);
                        } else {
                            set.remove(&appid);
                        }
                    }
                    Err(e) => s.error = Some(trf!("Не удалось: {e}", "Failed: {e}")),
                }
            }
            StoreCmd::FollowCurator(clan, on) => {
                let res = crate::actions::follow_curator(&c, clan, on).await;
                let mut s = st.lock().unwrap();
                match res {
                    Ok(()) => {
                        s.error = None;
                        if on {
                            s.followed.insert(clan);
                        } else {
                            s.followed.remove(&clan);
                        }
                    }
                    Err(e) => s.error = Some(trf!("Подписка на куратора не изменена: {e}", "Curator follow not changed: {e}")),
                }
            }
            StoreCmd::IgnoredList => {
                if let Ok((set, apps, followed, curations)) = ignored_list(&c).await {
                    let mut s = st.lock().unwrap();
                    s.ignored = Some(set);
                    s.followed_apps = Some(apps);
                    s.followed.extend(followed.keys().copied());
                    s.followed_names = followed;
                    s.curations = curations;
                }
            }
            StoreCmd::Suggest(term) => {
                // Typing goes on: a slow answer for an earlier text must not replace a newer one.
                static LAST: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
                let n = LAST.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
                let cc = country(&c, &st).await;
                if let Ok(list) = crate::storeextra::suggest(&term, &cc).await {
                    let mut s = st.lock().unwrap();
                    if LAST.load(std::sync::atomic::Ordering::Relaxed) == n {
                        s.suggest = Some((term, list));
                    }
                }
            }
            StoreCmd::PriceHistory { appid, key } => {
                let cc = country(&c, &st).await;
                let r = crate::storeextra::price_history(&key, appid, &cc).await;
                if let Err(e) = &r {
                    crate::errlog::write("itad", e);
                }
                st.lock().unwrap().price_hist.insert(appid, r);
            }
            StoreCmd::GiftCheck { appid, friend } => {
                let cc = country(&c, &st).await;
                let r = crate::storeextra::gift_check(appid, &cc, friend).await;
                st.lock().unwrap().gift.insert((appid, friend), r);
            }
            StoreCmd::Curator(id) => {
                let cc = country(&c, &st).await;
                let info = crate::storeextra::curator(id, &cc).await;
                st.lock().unwrap().curator_info.insert(id, info);
                let picks = crate::storeextra::curator_picks(id, 0, &cc).await.unwrap_or_default();
                st.lock().unwrap().curator_picks.insert(id, (picks.0, picks.1, false));
            }
            StoreCmd::CuratorPicks { id, start } => {
                let cc = country(&c, &st).await;
                st.lock().unwrap().curator_picks.entry(id).or_default().2 = true;
                let r = crate::storeextra::curator_picks(id, start, &cc).await;
                let mut s = st.lock().unwrap();
                let e = s.curator_picks.entry(id).or_default();
                e.2 = false;
                if let Ok((more, total)) = r {
                    e.0.extend(more);
                    e.1 = total;
                }
            }
            StoreCmd::Browse { query, start } => {
                {
                    let mut s = st.lock().unwrap();
                    let b = s.browse.entry(query.clone()).or_default();
                    if b.loading {
                        return;
                    }
                    b.loading = true;
                    b.error = None;
                }
                ctx.request_repaint();
                let g = gen();
                let cc = country(&c, &st).await;
                let res = browse_page(&query, start, &cc).await;
                if let Ok((ids, _)) = &res {
                    load_details(&c, ids.clone(), &st, &ctx).await;
                }
                if gen() != g {
                    return;
                }
                let mut s = st.lock().unwrap();
                let b = s.browse.entry(query).or_default();
                b.loading = false;
                match res {
                    Ok((ids, total)) => {
                        b.total = total;
                        b.next = start + BROWSE_PAGE;
                        for id in ids {
                            if !b.ids.contains(&id) {
                                b.ids.push(id);
                            }
                        }
                    }
                    Err(e) => b.error = Some(e),
                }
            }
            StoreCmd::Facts(ids) => {
                let cc = country(&c, &st).await;
                match crate::libfacts::load(&c, &ids, &cc).await {
                    Ok(f) => st.lock().unwrap().facts = f,
                    Err(e) => crate::errlog::write("store", &e),
                }
            }
            StoreCmd::Filters => {
                let g = gen();
                let cc = country(&c, &st).await;
                let r = crate::storesearch::load_filters(&cc).await;
                if gen() == g {
                    st.lock().unwrap().filters = Some(r);
                }
            }
            StoreCmd::Tags => {
                let g = gen();
                let url = format!("https://store.steampowered.com/tagdata/populartags/{}", crate::lang::steam());
                let Ok(http) = steam::core::net::steam_web_client() else { return };
                let Ok(r) = http.get(url).send().await else { return };
                if let Ok(v) = r.json::<serde_json::Value>().await {
                    if gen() == g {
                        st.lock().unwrap().tags = parse_tags(&v);
                    }
                }
            }
            StoreCmd::TopCurators => {
                let cc = country(&c, &st).await;
                let r = crate::storeextra::top_curators(&cc).await;
                st.lock().unwrap().top_curators = Some(r);
            }
            StoreCmd::Offer { bundle, id } => {
                let cc = country(&c, &st).await;
                let r = crate::storeextra::offer(bundle, id, &cc).await;
                st.lock().unwrap().offers.insert((bundle, id), r);
            }
            StoreCmd::Country(cc) => {
                let mut s = st.lock().unwrap();
                s.country = cc;
                s.forget_texts();
            }
        }
        ctx.request_repaint();
    });
}

/// A piece of the game description for display.
#[derive(Debug, PartialEq)]
pub enum Block {
    Heading(String),
    Para(String),
    Bullet(String),
    /// A picture on Steam's servers.
    Image(String),
}

/// The address of a picture in Steam's BBCode or HTML; None - not a Steam server or not a picture.
fn block_image(src: &str) -> Option<String> {
    let u = src
        .trim()
        .trim_matches('"')
        .replace("{STEAM_CLAN_IMAGE}", "https://clan.fastly.steamstatic.com/images")
        .replace("{STEAM_CLAN_LOC_IMAGE}", "https://clan.fastly.steamstatic.com/images");
    let path = u.split('?').next().unwrap_or("").to_lowercase();
    let known = [".png", ".jpg", ".jpeg", ".webp", ".gif"].iter().any(|e| path.ends_with(e));
    (known && crate::chatfmt::trusted_image(&u)).then_some(u)
}

/// Store description into blocks. Understands both HTML (`<h2>`, `<p>`, `<li>`) and Steam BBCode
/// (`[h2]`, `[p]`, `[*]`, `[list]`); pictures only from Steam's servers, videos are skipped.
pub fn description_blocks(src: &str) -> Vec<Block> {
    const KNOWN: &[&str] = &[
        "p", "br", "h1", "h2", "h3", "h4", "h5", "b", "i", "u", "s", "strong", "em", "strike", "list",
        "olist", "ul", "ol", "li", "*", "img", "video", "url", "a", "hr", "quote", "code", "table", "tr",
        "td", "th", "spoiler", "noparse", "span", "div", "sup", "sub", "font", "dynamiclink", "previewyoutube",
        "carousel", "expand", "c", "center",
    ];
    #[derive(PartialEq, Clone, Copy)]
    enum Mode {
        Para,
        Heading,
        Bullet,
    }
    let mut blocks = Vec::new();
    let mut buf = String::new();
    let mut mode = Mode::Para;
    let flush = |buf: &mut String, mode: Mode, blocks: &mut Vec<Block>| {
        let t = decode_entities(buf.trim());
        let t = t.split_whitespace().collect::<Vec<_>>().join(" ");
        if !t.is_empty() {
            blocks.push(match mode {
                Mode::Heading => Block::Heading(t),
                Mode::Bullet => Block::Bullet(t),
                Mode::Para => Block::Para(t),
            });
        }
        buf.clear();
    };
    let mut rest = src;
    loop {
        let next = rest.find(['<', '[']);
        let Some(pos) = next else {
            buf.push_str(rest);
            break;
        };
        buf.push_str(&rest[..pos]);
        let open = rest.as_bytes()[pos] as char;
        let close = if open == '<' { '>' } else { ']' };
        let after = &rest[pos + 1..];
        let Some(end) = after.find(close) else {
            buf.push_str(&rest[pos..]);
            break;
        };
        let tag = after[..end].trim();
        let closing = tag.starts_with('/');
        let name = tag.trim_start_matches('/').split([' ', '=', '/']).next().unwrap_or("").to_lowercase();
        if !KNOWN.contains(&name.as_str()) {
            // Not a tag (for example "[18+]" in the text) - keep as is.
            buf.push(open);
            rest = after;
            continue;
        }
        rest = &after[end + 1..];
        match (closing, name.as_str()) {
            // Images and videos: in BBCode skipped together with the contents up to the closing tag.
            (false, "img" | "video" | "dynamiclink" | "previewyoutube") if open == '[' => {
                let end_tag = format!("[/{name}]");
                let inner = rest.find(&end_tag).map(|p| {
                    let inner = &rest[..p];
                    rest = &rest[p + end_tag.len()..];
                    inner
                });
                if name == "img" {
                    // [img]address[/img] or [img src="address"][/img].
                    let attr = tag.split_once("src=").map(|(_, s)| s.trim_start_matches('"').split(['"', ' ']).next().unwrap_or(""));
                    if let Some(u) = attr.or(inner).and_then(block_image) {
                        flush(&mut buf, mode, &mut blocks);
                        blocks.push(Block::Image(u));
                    }
                }
            }
            (false, "img") => {
                let src = tag.split_once("src=\"").and_then(|(_, s)| s.split('"').next());
                if let Some(u) = src.and_then(block_image) {
                    flush(&mut buf, mode, &mut blocks);
                    blocks.push(Block::Image(u));
                }
            }
            (false, "h1" | "h2" | "h3" | "h4" | "h5") => {
                flush(&mut buf, mode, &mut blocks);
                mode = Mode::Heading;
            }
            (true, "h1" | "h2" | "h3" | "h4" | "h5") => {
                flush(&mut buf, mode, &mut blocks);
                mode = Mode::Para;
            }
            (false, "li" | "*") => {
                flush(&mut buf, mode, &mut blocks);
                mode = Mode::Bullet;
            }
            (true, "li") | (_, "list" | "olist" | "ul" | "ol") => {
                flush(&mut buf, mode, &mut blocks);
                mode = Mode::Para;
            }
            (_, "p" | "br" | "div" | "hr" | "tr") => {
                flush(&mut buf, mode, &mut blocks);
                if mode != Mode::Bullet {
                    mode = Mode::Para;
                }
            }
            _ => {} // formatting (b, i, url...) - drop the tag itself, keep the text
        }
    }
    flush(&mut buf, mode, &mut blocks);
    blocks
}

fn decode_entities(s: &str) -> String {
    crate::util::html_unescape(s).replace('\u{a0}', " ")
}

/// A description or a news item on one line (for short previews).
/// `plain_text` that keeps the line breaks of the page (`<br>`).
pub fn plain_lines(html: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    for l in html.split("<br") {
        // The rest of the tag (">", " />") stands at the start of every piece but the first.
        let l = if out.is_empty() { l } else { l.split_once('>').map_or("", |x| x.1) };
        out.push(plain_text(l).replace('\u{a0}', " ").trim().to_string());
    }
    out.join("\n").trim().to_string()
}

pub fn plain_text(src: &str) -> String {
    description_blocks(src)
        .into_iter()
        .filter_map(|b| match b {
            Block::Heading(t) | Block::Para(t) => Some(t),
            Block::Bullet(t) => Some(format!("• {t}")),
            Block::Image(_) => None,
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Small game image for lists (120x45, ~5 KB).
/// A reduced screenshot (600x338) instead of the full one: ~7 times lighter.
pub fn screenshot_thumb(url: &str) -> String {
    let base = url.split('?').next().unwrap_or(url);
    match base.strip_suffix(".jpg") {
        Some(b) if !b.ends_with(".600x338") => format!("{b}.600x338.jpg"),
        _ => base.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bbcode_description() {
        let src = "[p][img src=\"{STEAM_APP_IMAGE}/extras/a.webp\" width=\"600\"][/img][/p][p]Зовите друзей[/p][h2]Особенности[/h2][list][*]Кооператив[*]Боссы[/list][p]Конец [18+][/p]";
        assert_eq!(
            description_blocks(src),
            vec![
                Block::Para("Зовите друзей".into()),
                Block::Heading("Особенности".into()),
                Block::Bullet("Кооператив".into()),
                Block::Bullet("Боссы".into()),
                Block::Para("Конец [18+]".into()),
            ]
        );
    }

    #[test]
    fn html_description() {
        let src = "<h2 class=\"bb_tag\">Об игре</h2>Строка&nbsp;1<br>Строка 2<ul><li>один</li><li>два</li></ul><img src=\"x.jpg\">";
        assert_eq!(
            description_blocks(src),
            vec![
                Block::Heading("Об игре".into()),
                Block::Para("Строка 1".into()),
                Block::Para("Строка 2".into()),
                Block::Bullet("один".into()),
                Block::Bullet("два".into()),
            ]
        );
    }

    #[test]
    fn thumbs() {
        assert_eq!(
            screenshot_thumb("https://x/apps/70/0000002343.jpg?t=1"),
            "https://x/apps/70/0000002343.600x338.jpg"
        );
    }
}

#[cfg(test)]
mod events_live {
    /// Live test (read only): Steam events and sales for the UA region.
    #[test]
    #[ignore]
    fn store_events_live() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let mut c = steam::steam_client::SteamClient::new();
            c.restore_session().await.unwrap();
            for e in c.active_store_events("UA").await.unwrap() {
                println!("{} | {} | id {} | {}..{}", e.kind, e.title, e.app_id, e.start, e.end);
            }
        });
    }
}

/// Info from the public store API (store.steampowered.com/api/appdetails), in Russian.
#[derive(Default)]
pub(crate) struct AppDetails {
    pub(crate) requirements: Vec<(&'static str, String, String)>,
    pub(crate) trailer: Option<String>,
    pub(crate) genres: Vec<String>,
    pub(crate) support: Option<String>,
    pub(crate) facts: Facts,
}

/// The right column of a Steam store page: features, languages, rating, achievements, DLC.
#[derive(Clone, Default, Debug, PartialEq)]
pub struct Facts {
    /// (Steam category number, its name): "Single-player", "Steam Cloud"...
    pub features: Vec<(u32, String)>,
    /// "full", "partial" or empty.
    pub controller: String,
    /// (language, full audio).
    pub languages: Vec<(String, bool)>,
    pub metacritic: Option<u32>,
    pub note: String,
    pub dlc: Vec<u32>,
    pub achievements: u32,
    /// (name, picture) of the few achievements the store shows.
    pub ach_icons: Vec<(String, String)>,
    pub website: Option<String>,
    /// (name, picture, video).
    pub movies: Vec<(String, String, String)>,
    pub age: u32,
}

/// Friends and the game: who plays now, who played within two weeks (minutes), ever (minutes),
/// who has it, who wants it; and the own time.
#[derive(Clone, Default, Debug, PartialEq)]
pub struct FriendsPlay {
    pub now: Vec<u64>,
    pub recent: Vec<(u64, u32)>,
    pub ever: Vec<(u64, u32)>,
    pub owns: Vec<u64>,
    pub wants: Vec<u64>,
}

pub fn parse_friends_play(v: &serde_json::Value) -> FriendsPlay {
    let list = |k: &str, field: &str| -> Vec<(u64, u32)> {
        let mut l: Vec<(u64, u32)> = v[k]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|x| {
                        let id = x["steamid"].as_str().and_then(|s| s.parse().ok()).or_else(|| x["steamid"].as_u64())?;
                        Some((id, x[field].as_u64().unwrap_or(0) as u32))
                    })
                    .collect()
            })
            .unwrap_or_default();
        l.sort_by_key(|x| std::cmp::Reverse(x.1));
        l
    };
    let ids = |k: &str| list(k, "").into_iter().map(|x| x.0).collect();
    FriendsPlay {
        now: ids("in_game"),
        recent: list("played_recently", "minutes_played"),
        ever: list("played_ever", "minutes_played_forever"),
        owns: ids("owns"),
        wants: ids("in_wishlist"),
    }
}

/// [{"tagid":19,"name":"Action"}...] -> (19, "Action").
fn parse_tags(v: &serde_json::Value) -> Vec<(u32, String)> {
    v.as_array()
        .map(|a| a.iter().filter_map(|t| Some((t["tagid"].as_u64()? as u32, t["name"].as_str()?.to_string()))).collect())
        .unwrap_or_default()
}

/// A page (50 games) of the store search with this filter: (games, how many there are).
const BROWSE_PAGE: u32 = 50;

async fn browse_page(query: &str, start: u32, cc: &str) -> Result<(Vec<u32>, u32), String> {
    let http = steam::core::net::steam_web_client().map_err(err)?;
    let url = format!(
        "https://store.steampowered.com/search/results/?query&start={start}&count={BROWSE_PAGE}&{query}&infinite=1&cc={cc}&l={}",
        crate::lang::steam()
    );
    let v: serde_json::Value = http.get(url).send().await.map_err(err)?.json().await.map_err(err)?;
    parse_browse(&v).ok_or_else(|| tr!("Steam не прислал список", "Steam did not send the list").to_string())
}

fn parse_browse(v: &serde_json::Value) -> Option<(Vec<u32>, u32)> {
    let html = v["results_html"].as_str()?;
    let mut ids: Vec<u32> = Vec::new();
    // Bundles have a list of games here ("1,2,3"): not a game, skipped.
    for id in html.split("data-ds-appid=\"").skip(1).filter_map(|c| c.split('"').next()?.parse().ok()) {
        if !ids.contains(&id) {
            ids.push(id);
        }
    }
    Some((ids, v["total_count"].as_u64().unwrap_or(0) as u32))
}

fn parse_facts(data: &serde_json::Value) -> Facts {
    let s = |v: &serde_json::Value| v.as_str().unwrap_or("").to_string();
    // One feature comes under several numbers (DualShock wired and wireless): one line is enough.
    let mut features: Vec<(u32, String)> = Vec::new();
    for c in data["categories"].as_array().into_iter().flatten() {
        let (id, name) = (c["id"].as_u64().unwrap_or(0) as u32, s(&c["description"]));
        if !name.is_empty() && !features.iter().any(|f| f.1 == name) {
            features.push((id, name));
        }
    }
    // "английский<strong>*</strong>, чешский<br><strong>*</strong>озвучивание доступно на этих языках"
    let langs = s(&data["supported_languages"]);
    let languages = langs
        .split("<br>")
        .next()
        .unwrap_or("")
        .split(", ")
        .map(|l| (plain_text(&l.replace("<strong>*</strong>", "")).trim().to_string(), l.contains("*")))
        .filter(|l| !l.0.is_empty())
        .collect();
    let a = &data["achievements"];
    Facts {
        features,
        controller: s(&data["controller_support"]),
        languages,
        metacritic: data["metacritic"]["score"].as_u64().map(|n| n as u32),
        note: plain_text(&s(&data["content_descriptors"]["notes"])),
        dlc: data["dlc"].as_array().map(|d| d.iter().filter_map(|x| x.as_u64().map(|n| n as u32)).collect()).unwrap_or_default(),
        achievements: a["total"].as_u64().unwrap_or(0) as u32,
        ach_icons: a["highlighted"]
            .as_array()
            .map(|h| h.iter().map(|x| (s(&x["name"]), s(&x["path"]))).filter(|x| x.1.starts_with("http")).collect())
            .unwrap_or_default(),
        website: data["website"].as_str().filter(|u| u.starts_with("http")).map(str::to_string),
        movies: data["movies"]
            .as_array()
            .map(|m| {
                m.iter()
                    .filter_map(|m| Some((s(&m["name"]), s(&m["thumbnail"]), movie_url(m)?)))
                    .collect()
            })
            .unwrap_or_default(),
        age: data["required_age"].as_u64().or_else(|| data["required_age"].as_str().and_then(|x| x.parse().ok())).unwrap_or(0) as u32,
    }
}

/// The video of a store trailer: a stream or a file (mp4, webm).
fn movie_url(m: &serde_json::Value) -> Option<String> {
    [&m["hls_h264"], &m["mp4"]["max"], &m["webm"]["max"], &m["dash_h264"]]
        .into_iter()
        .find_map(|x| x.as_str().filter(|s| s.starts_with("http")).map(str::to_string))
}

#[cfg(test)]
mod facts_tests {
    use super::*;

    #[test]
    fn reads_the_right_column() {
        let d: serde_json::Value = serde_json::from_str(
            r#"{"categories":[{"id":2,"description":"Solo"},{"id":55,"description":"Pad"},{"id":56,"description":"Pad"}],
            "controller_support":"full","supported_languages":"English<strong>*</strong>, Czech<br><strong>*</strong>full audio",
            "metacritic":{"score":95},"dlc":[323180],"required_age":"18","achievements":{"total":51,"highlighted":[{"name":"A","path":"https://x/a.jpg"}]},
            "movies":[{"name":"T","thumbnail":"https://x/t.jpg","mp4":{"max":"https://x/v.mp4"}}]}"#,
        )
        .unwrap();
        let f = parse_facts(&d);
        assert_eq!(f.features.len(), 2);
        assert_eq!(f.languages, vec![("English".to_string(), true), ("Czech".to_string(), false)]);
        assert_eq!((f.metacritic, f.achievements, f.age, f.dlc.clone()), (Some(95), 51, 18, vec![323180]));
        assert_eq!(f.movies[0].2, "https://x/v.mp4");
        assert_eq!(parse_facts(&serde_json::Value::Null), Facts::default());
    }

    #[test]
    fn reads_the_catalogue() {
        let v = serde_json::json!({"results_html": "<a data-ds-appid=\"620\"></a><a data-ds-appid=\"1,2\"></a><a data-ds-appid=\"70\"></a><a data-ds-appid=\"620\"></a>", "total_count": 7});
        assert_eq!(parse_browse(&v), Some((vec![620, 70], 7)));
        assert_eq!(parse_browse(&serde_json::Value::Null), None);
    }

    #[test]
    fn friends_by_time() {
        let v = serde_json::json!({"played_ever": [{"steamid": "2", "minutes_played_forever": 5}, {"steamid": "1", "minutes_played_forever": 50}], "owns": [{"steamid": "3"}]});
        let f = parse_friends_play(&v);
        assert_eq!((f.ever, f.owns), (vec![(1, 50), (2, 5)], vec![3]));
    }
}

async fn fetch_appdetails(appid: u32) -> Option<AppDetails> {
    let http = steam::core::net::steam_web_client().ok()?;
    let url = format!("https://store.steampowered.com/api/appdetails?appids={appid}&l={}", crate::lang::steam());
    let text = http.get(url).send().await.ok()?.text().await.ok()?;
    let v: serde_json::Value = serde_json::from_str(&text).ok()?;
    Some(parse_appdetails(&v, appid))
}

pub(crate) fn parse_appdetails(v: &serde_json::Value, appid: u32) -> AppDetails {
    let Some(data) = v.get(appid.to_string()).and_then(|a| a.get("data")) else { return AppDetails::default() };
    // Systems the game does not run on have requirements too (often a copy): `platforms` decides.
    // No requirements - Steam sends an empty array instead of an object.
    let requirements = [("Windows", "pc_requirements", "windows"), ("macOS", "mac_requirements", "mac"), ("SteamOS + Linux", "linux_requirements", "linux")]
        .into_iter()
        .filter(|(_, _, p)| *p == "windows" || data["platforms"][p].as_bool() == Some(true))
        .filter_map(|(os, key, _)| {
            let get = |k: &str| data[key].get(k).and_then(|x| x.as_str()).map(plain_text).unwrap_or_default();
            let (min, rec) = (get("minimum"), get("recommended"));
            (!min.is_empty() || !rec.is_empty()).then_some((os, min, rec))
        })
        .collect();
    // Trailer: the first video, a file link (mp4 or webm), otherwise a stream (hls).
    let trailer = data["movies"].as_array().and_then(|m| m.first()).and_then(movie_url);
    let genres = data["genres"]
        .as_array()
        .map(|g| g.iter().filter_map(|x| x["description"].as_str().map(str::to_string)).collect())
        .unwrap_or_default();
    let support = data["support_info"]["url"].as_str().filter(|s| s.starts_with("http")).map(str::to_string);
    AppDetails {
        requirements,
        trailer,
        genres,
        support,
        facts: parse_facts(data),
    }
}

/// Review order, as on the Steam site: (browsefilter, caption).
#[allow(non_snake_case)]
pub fn REVIEW_SORTS() -> [(&'static str, &'static str); 8] {
    [
    ("toprated", tr!("Полезные за все время", "Most helpful of all time")),
    ("trendyear", tr!("Полезные за год", "Most helpful this year")),
    ("trendsixmonths", tr!("Полезные за полгода", "Most helpful in 6 months")),
    ("trendthreemonths", tr!("Полезные за 3 месяца", "Most helpful in 3 months")),
    ("trendmonth", tr!("Полезные за месяц", "Most helpful this month")),
    ("trendweek", tr!("Полезные за неделю", "Most helpful this week")),
    ("mostrecent", tr!("Новые", "Newest")),
    ("funny", tr!("Забавные", "Funny")),
]
}

/// Review languages: (Steam code, name).
#[allow(non_snake_case)]
pub fn REVIEW_LANGS() -> Vec<(&'static str, &'static str)> {
    let mut all = vec![
        ("all", tr!("На всех языках", "All languages")),
        ("english", tr!("Английский", "English")),
        ("russian", tr!("Русский", "Russian")),
        ("ukrainian", tr!("Украинский", "Ukrainian")),
        ("german", tr!("Немецкий", "German")),
        ("french", tr!("Французский", "French")),
        ("spanish", tr!("Испанский", "Spanish")),
        ("polish", tr!("Польский", "Polish")),
        ("brazilian", tr!("Португальский (Бразилия)", "Portuguese (Brazil)")),
        ("turkish", tr!("Турецкий", "Turkish")),
        ("schinese", tr!("Китайский", "Chinese")),
        ("japanese", tr!("Японский", "Japanese")),
        ("koreana", tr!("Корейский", "Korean")),
    ];
    // The first entry (the default) is the interface language.
    if let Some(i) = all.iter().position(|l| l.0 == crate::lang::steam()) {
        let own = all.remove(i);
        all.insert(0, own);
    }
    all
}

/// Reviews page from the Steam community (the way the site loads it on scroll): 10 reviews each.
/// Next pages - by the cursor from the MoreContentForm of the previous response.
/// The kind is Steam's own section: 10 - all, 16 - positive, 17 - negative.
async fn fetch_reviews(
    appid: u32,
    sort: u8,
    kind: u8,
    lang: &str,
    page: u32,
    cursor: Option<String>,
) -> Result<(Vec<Review>, Option<String>), String> {
    let http = steam::core::net::steam_web_client().map_err(err)?;
    let filter = REVIEW_SORTS().get(sort as usize).map_or("toprated", |s| s.0);
    // Only a code from the list goes into the address.
    let lang = REVIEW_LANGS().iter().find(|l| l.0 == lang).map_or(crate::lang::steam(), |l| l.0);
    let p = page.max(1);
    let cursor = match (p, cursor) {
        (1, _) => String::new(),
        (_, Some(c)) => format!("&userreviewscursor={}", urlenc(&c)),
        (_, None) => return Ok((Vec::new(), None)),
    };
    let url = format!(
        "https://steamcommunity.com/app/{appid}/homecontent/?userreviewsoffset={off}&p={p}{cursor}&numperpage=10\
         &browsefilter={filter}&appid={appid}&appHubSubSection={section}&l={ui}&filterLanguage={lang}&searchText=\
         &maxInappropriateScore=50",
        off = (p - 1) * 10,
        section = [10, 16, 17][kind.min(2) as usize],
        // The page in the interface language (hours, dates); the parser knows both.
        ui = crate::lang::steam()
    );
    let resp = http.get(url).send().await.map_err(err)?;
    if !resp.status().is_success() {
        return Err(trf!("Steam ответил {}", "Steam answered {}", resp.status()));
    }
    let html = resp.text().await.map_err(err)?;
    let next = between(&html, "name=\"userreviewscursor\" value=\"", "\"").map(str::to_string);
    Ok((parse_reviews(&html), next))
}

/// Review page: full text and review id (for votes).
pub async fn review_page(client: &SteamClient, url: &str) -> Result<(String, u64, String), String> {
    let web = crate::webapi::web_session(client).await?;
    let html = web.get_text(&format!("{}?l={}", url.trim_end_matches('/'), crate::lang::steam())).await.map_err(err)?;
    parse_review_page(&html)
}

/// Parsing a review page: (full text, review id, hours at review time).
pub fn parse_review_page(html: &str) -> Result<(String, u64, String), String> {
    let text = between(html, "id=\"ReviewText\">", "</div>").map(strip_html).unwrap_or_default();
    let id = between(html, "RecommendationVoteUpBtn", "\"")
        .and_then(|n| n.parse().ok())
        .ok_or(tr!("Steam не дал номер отзыва", "Steam did not give the review number"))?;
    Ok((text, id, hours_at_review(html)))
}

/// "(42.0 ч. в момент написания)" / "(42.0 hrs at review time)" from the review page
/// -> "42.0 ч. на момент отзыва" / "42.0 hrs at review time".
pub fn hours_at_review(html: &str) -> String {
    let Some(pos) = html.find("в момент написания").or_else(|| html.find("at review time")) else { return String::new() };
    let before = &html[..pos];
    let start = before.rfind('(').map(|i| i + 1).unwrap_or(pos);
    let h = before[start..].trim();
    if h.is_empty() || h.len() > 40 { String::new() } else { trf!("{h} на момент отзыва", "{h} at review time") }
}

/// Vote on a review: 0 - helpful, 1 - not helpful, 2 - funny.
pub async fn vote_review(client: &SteamClient, id: u64, kind: u8) -> Result<(), String> {
    let web = crate::webapi::web_session(client).await?;
    let (url, mut fields) = if kind == 2 {
        (format!("https://steamcommunity.com/userreviews/votetag/{id}"), vec![("tagid", "1".to_string()), ("rateup", "true".to_string())])
    } else {
        (format!("https://steamcommunity.com/userreviews/rate/{id}"), vec![("rateup", if kind == 0 { "true" } else { "false" }.to_string())])
    };
    fields.push(("sessionid", web.sessionid().to_string()));
    let (status, body) = web.post_form_text(&url, &fields, "https://steamcommunity.com/").await.map_err(err)?;
    let ok = status == 200
        && serde_json::from_str::<serde_json::Value>(&body).ok().and_then(|v| v.get("success")?.as_i64()) == Some(1);
    if ok {
        Ok(())
    } else {
        Err(trf!("Steam не принял оценку (код {status})", "Steam did not accept the vote (code {status})"))
    }
}

use crate::util::urlencode as urlenc;

/// &quot; &amp; and the like -> characters.
fn entities(s: &str) -> String {
    crate::util::html_unescape(s)
}

/// HTML piece -> text: <br> -> line break, tags removed.
pub(crate) fn strip_html(s: &str) -> String {
    let s = s.replace("<br>", "\n").replace("<br/>", "\n").replace("<br />", "\n");
    let mut out = String::new();
    let mut tag = false;
    for c in s.chars() {
        match c {
            '<' => tag = true,
            '>' if tag => tag = false,
            _ if !tag => out.push(c),
            _ => {}
        }
    }
    let lines: Vec<String> = entities(&out).lines().map(|l| l.trim().to_string()).collect();
    lines.join("\n").trim().to_string()
}

use crate::util::between;

/// Parsing review cards (apphub_Card) from the community page.
pub fn parse_reviews(html: &str) -> Vec<Review> {
    html.split("apphub_Card modalContentLink")
        .skip(1)
        .filter_map(|card| {
            let url = between(card, "data-modal-content-url=\"", "\"").unwrap_or("").to_string();
            let positive = between(card, "<div class=\"thumb\">", "</div>").is_some_and(|t| t.contains("thumbsUp"));
            let hours = between(card, "<div class=\"hours\">", "</div>").map(strip_html).unwrap_or_default();
            let body = between(card, "<div class=\"apphub_CardTextContent\">", "<div class=\"UserReviewCardContent_Footer\"")?;
            let date = between(body, "<div class=\"date_posted\">", "</div>").map(strip_html).unwrap_or_default();
            let text = body.split_once("</div>").map(|(_, t)| t).unwrap_or(body);
            // Card tail: the closing </div> of the text and the card.
            let text = strip_html(text.trim_end().trim_end_matches("</div>"));
            let author = between(card, "apphub_CardContentAuthorName", "</a>")
                .and_then(|a| a.rsplit_once('>').map(|(_, n)| entities(n.trim())))
                .unwrap_or_default();
            let num_after = |key: &str| -> u32 {
                card.split(key).nth(1).map(|s| s.trim_start().chars().take_while(|c| c.is_ascii_digit() || *c == ',').filter(|c| c.is_ascii_digit()).collect::<String>()).and_then(|n| n.parse().ok()).unwrap_or(0)
            };
            // English page: "12 people found this review helpful" - the number comes before the words.
            let num_before = |key: &str| -> u32 {
                let Some(pos) = card.find(key) else { return 0 };
                let head = card[..pos].trim_end_matches(|c: char| c.is_alphabetic() || c.is_whitespace());
                let digits: String = head.chars().rev().take_while(|c| c.is_ascii_digit() || *c == ',').collect();
                digits.chars().rev().filter(|c| c.is_ascii_digit()).collect::<String>().parse().unwrap_or(0)
            };
            // Russian has two forms: "Пользователей, посчитавших обзор полезным: 2" and for one vote
            // "1 пользователь посчитал этот обзор полезным" (the number before the words, as in English).
            let helpful_n = [num_after("полезным:"), num_before("посчитал этот обзор полезным"), num_before("found this review helpful")]
                .into_iter()
                .find(|n| *n > 0)
                .unwrap_or(0);
            let funny_n = [num_after("забавным:"), num_before("посчитал этот обзор забавным"), num_before("found this review funny")]
                .into_iter()
                .find(|n| *n > 0)
                .unwrap_or(0);
            let mut awards = Vec::new();
            for part in card.split("data-reaction=&quot;").skip(1) {
                let id: u32 = part.split('&').next().and_then(|n| n.parse().ok()).unwrap_or(0);
                let cnt: u32 = part.split("data-reactioncount=&quot;").nth(1).and_then(|s| s.split('&').next()).and_then(|n| n.parse().ok()).unwrap_or(0);
                if id > 0 && !awards.iter().any(|(a, _)| *a == id) {
                    awards.push((id, cnt));
                }
            }
            awards.sort_by_key(|a| std::cmp::Reverse(a.1));
            let avatar = between(card, "appHubIconHolder", "</div>").and_then(|h| between(h, "<img src=\"", "\"")).unwrap_or("").to_string();
            let products = between(card, "apphub_CardContentMoreLink ellipsis\">", "<").map(|s| s.trim().to_string()).unwrap_or_default();
            Some(Review { positive, hours, date, author, text, url, avatar, helpful_n, funny_n, awards, products })
        })
        .collect()
}

#[cfg(test)]
mod reviews_tests {
    /// VAPORUST_DUMP=a saved reviews page - card parsing.
    #[test]
    #[ignore]
    fn parse_saved_reviews() {
        let html = std::fs::read_to_string(std::env::var("VAPORUST_DUMP").unwrap()).unwrap();
        let v = super::parse_reviews(&html);
        for r in &v {
            println!("{} | {} | {} | {} | {}\n  {}", r.positive, r.author, r.hours, r.date, r.helpful_n, r.text.chars().take(120).collect::<String>());
        }
        assert_eq!(v.len(), 10);
    }
}

#[cfg(test)]
mod reviews_live {
    /// Three pages of "Most helpful this year" (Half-Life) - reviews must not repeat.
    #[test]
    #[ignore]
    fn reviews_paging_live() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let mut cursor = None;
            let mut seen = std::collections::HashSet::new();
            for page in 1..=3 {
                let (v, next) = super::fetch_reviews(70, 1, 0, "russian", page, cursor.clone()).await.unwrap();
                println!("page {page}: {} reviews, first - {}", v.len(), v.first().map(|r| r.author.clone()).unwrap_or_default());
                for r in &v {
                    assert!(seen.insert(r.url.clone()), "repeat: {}", r.url);
                }
                cursor = next;
            }
        });
    }
}

/// Steam charts: (name, explanation).
#[allow(non_snake_case)]
pub fn CHARTS() -> [(&'static str, &'static str); 3] {
    [
    (tr!("Лидеры продаж", "Top sellers"), tr!("Самые продаваемые сейчас в вашем регионе (по выручке, как на странице Steam).", "The best sellers right now in your region (by revenue, as on the Steam page).")),
    (tr!("Больше всего игроков", "Most played"), tr!("Игры, в которые прямо сейчас играет больше всего людей.", "Games that the most people are playing right now.")),
    (tr!("Популярные новинки", "Popular new releases"), tr!("Лидеры продаж, вышедшие за последние 3 месяца.", "Top sellers released in the last 3 months.")),
]
}

/// appid from a store image URL (.../steam/apps/<appid>/...); None for bundles and packages.
fn appid_from_logo(url: &str) -> Option<u32> {
    let rest = url.split("/apps/").nth(1)?;
    rest.split('/').next()?.parse().ok()
}

/// Chart list: (appid, label). Public Steam store requests, no login.
pub async fn fetch_chart(kind: u8, cc: &str) -> Result<Vec<(u32, String)>, String> {
    let http = steam::core::net::steam_web_client().map_err(err)?;
    if kind == 1 {
        let url = "https://api.steampowered.com/ISteamChartsService/GetGamesByConcurrentPlayers/v1/";
        let v: serde_json::Value = http.get(url).send().await.map_err(err)?.json().await.map_err(err)?;
        let ranks = v.pointer("/response/ranks").and_then(|r| r.as_array()).ok_or(tr!("Steam не прислал чарт", "Steam did not send the chart"))?;
        return Ok(ranks
            .iter()
            .filter_map(|r| {
                let id = r.get("appid")?.as_u64()? as u32;
                let now = r.get("concurrent_in_game").and_then(|x| x.as_u64()).unwrap_or(0);
                Some((id, trf!("сейчас играют {}", "{} playing now", group_digits(now))))
            })
            .collect());
    }
    if kind == 2 {
        // Steam search does not apply the "new releases" filter - take top sellers released within 3 months.
        let since = chrono::Utc::now().timestamp() - 92 * 86_400;
        let mut out = Vec::new();
        for start in [0, 100, 200] {
            for (id, date) in topsellers_with_dates(cc, start).await? {
                if let Some(date) = date.filter(|d| *d >= since && !out.iter().any(|(a, _)| *a == id)) {
                    use chrono::TimeZone;
                    let when = chrono::Utc.timestamp_opt(date, 0).single().map(|t| t.format("%d.%m.%Y").to_string());
                    out.push((id, trf!("вышла {}", "released {}", when.unwrap_or_default())));
                }
            }
        }
        return Ok(out);
    }
    let filter = "topsellers";
    let url = format!("https://store.steampowered.com/search/results/?filter={filter}&json=1&cc={cc}&l={}&count=100", crate::lang::steam());
    let v: serde_json::Value = http.get(url).send().await.map_err(err)?.json().await.map_err(err)?;
    let items = v.get("items").and_then(|i| i.as_array()).ok_or(tr!("Steam не прислал чарт", "Steam did not send the chart"))?;
    let mut seen = HashSet::new();
    Ok(items
        .iter()
        .filter_map(|i| appid_from_logo(i.get("logo")?.as_str()?))
        .filter(|id| seen.insert(*id))
        .enumerate()
        .map(|(n, id)| (id, format!("№ {}", n + 1)))
        .collect())
}

/// "12 Nov, 2026" -> unix time (midnight UTC); None if the date is not exact ("Coming soon", "Q1 2027").
pub(crate) fn parse_en_date(s: &str) -> Option<i64> {
    let s = s.replace(',', "");
    let mut it = s.split_whitespace();
    let day: u32 = it.next()?.parse().ok()?;
    let m = it.next()?;
    let mon = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"]
        .iter()
        .position(|x| *x == m)? as u32
        + 1;
    let year: i32 = it.next()?.parse().ok()?;
    let d = chrono::NaiveDate::from_ymd_opt(year, mon, day)?;
    Some(d.and_hms_opt(0, 0, 0)?.and_utc().timestamp())
}

/// Top sellers with release dates (store search HTML results): (appid, release date).
async fn topsellers_with_dates(cc: &str, start: u32) -> Result<Vec<(u32, Option<i64>)>, String> {
    let http = steam::core::net::steam_web_client().map_err(err)?;
    let url = format!(
        "https://store.steampowered.com/search/results/?filter=topsellers&infinite=1&cc={cc}&l=english&count=100&start={start}"
    );
    let v: serde_json::Value = http.get(url).send().await.map_err(err)?.json().await.map_err(err)?;
    let html = v.get("results_html").and_then(|h| h.as_str()).ok_or(tr!("Steam не прислал список", "Steam did not send the list"))?;
    Ok(html
        .split("data-ds-appid=\"")
        .skip(1)
        .filter_map(|chunk| {
            let id: u32 = chunk.split('"').next()?.parse().ok()?; // bundles have a comma-separated list here
            let date = chunk
                .split("search_released")
                .nth(1)
                .and_then(|r| r.split('>').nth(1))
                .and_then(|r| r.split('<').next())
                .and_then(|d| parse_en_date(d.trim()));
            Some((id, date))
        })
        .collect())
}

/// 1234567 -> «1 234 567».
pub fn group_digits(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(' ');
        }
        out.push(ch);
    }
    out
}

#[cfg(test)]
mod chart_tests {
    use super::*;

    #[test]
    fn logo_and_digits() {
        assert_eq!(appid_from_logo("https://x/store_item_assets/steam/apps/227300/da84/capsule_sm_120.jpg?t=1"), Some(227300));
        assert_eq!(appid_from_logo("https://x/steam/bundles/123/capsule.jpg"), None);
        assert_eq!(group_digits(1234567), "1 234 567");
        assert_eq!(group_digits(999), "999");
    }

    #[test]
    #[ignore]
    fn charts_live() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            for k in 0..3u8 {
                let v = fetch_chart(k, "GE").await.unwrap();
                println!("{} : {} games, first {:?}", CHARTS()[k as usize].0, v.len(), v.first());
                assert!(v.len() >= 5, "{}", v.len());
            }
            let mut c = steam::steam_client::SteamClient::new();
            c.restore_session().await.unwrap();
            let q = c.discovery_queue("GE", false).await.unwrap();
            println!("discovery queue: {} games", q.len());
            assert!(!q.is_empty());
        });
    }
}

#[cfg(test)]
mod date_tests {
    #[test]
    fn en_dates() {
        assert!(super::parse_en_date("12 Nov, 2026").is_some());
        assert!(super::parse_en_date("Coming soon").is_none());
        assert!(super::parse_en_date("Q1 2027").is_none());
    }
}

#[cfg(test)]
mod reviews_rich_live {
    /// Live test (read only): reviews with awards, counters and avatars; full text and review id.
    #[test]
    #[ignore]
    fn reviews_rich_live() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let (v, _) = super::fetch_reviews(550, 0, 0, "russian", 1, None).await.unwrap();
            println!(
                "reviews {}, with avatar {}, with awards {}, first helpful {}, funny {}",
                v.len(),
                v.iter().filter(|r| !r.avatar.is_empty()).count(),
                v.iter().filter(|r| !r.awards.is_empty()).count(),
                v[0].helpful_n,
                v[0].funny_n
            );
            let mut c = steam::steam_client::SteamClient::new();
            c.restore_session().await.unwrap();
            let (text, id, at) = super::review_page(&c, &v[0].url).await.unwrap();
            println!("hours at review time: {at}");
            println!("full text {} chars (in the list {}), has id: {}", text.chars().count(), v[0].text.chars().count(), id > 0);
            let (en, _) = super::fetch_reviews(550, 7, 0, "english", 1, None).await.unwrap();
            println!("funny in English: {}", en.len());
        });
    }
}

/// "Not interested" in the Steam store: hide a game from recommendations (on) or bring it back.
async fn ignore(c: &SteamClient, appid: u32, on: bool, elsewhere: bool) -> Result<(), String> {
    let web = crate::webapi::web_session(c).await?;
    let fields = [
        ("sessionid", web.sessionid().to_string()),
        ("appid", appid.to_string()),
        ("remove", if on { "0" } else { "1" }.to_string()),
        ("ignore_reason", if elsewhere { "2" } else { "0" }.to_string()),
        ("snr", "1_5_9__403".to_string()),
    ];
    match web
        .post_form_text(
            "https://store.steampowered.com/recommended/ignorerecommendation/",
            &fields,
            &format!("https://store.steampowered.com/app/{appid}/"),
        )
        .await
    {
        Ok((200, _)) => Ok(()),
        Ok((status, _)) => Err(trf!("Steam ответил кодом {status}", "Steam answered with code {status}")),
        Err(e) => Err(trf!("нет связи со Steam: {e:#}", "no connection to Steam: {e:#}")),
    }
}

/// Hidden games, followed games, followed curators, what they recommend.
type UserData = (HashSet<u32>, HashSet<u32>, HashMap<u64, String>, HashMap<u32, Vec<u64>>);

/// The store's own list of what the account did there (dynamicstore/userdata).
async fn ignored_list(c: &SteamClient) -> Result<UserData, String> {
    let web = crate::webapi::web_session(c).await?;
    let text = web
        .get_text("https://store.steampowered.com/dynamicstore/userdata/")
        .await
        .map_err(|e| format!("{e:#}"))?;
    let v: serde_json::Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    let (followed, curations) = crate::storeextra::parse_followed(&v);
    Ok((app_set(&v["rgIgnoredApps"]), app_set(&v["rgFollowedApps"]), followed, curations))
}

/// Steam writes a list of games as an object {"appid": 0} or as an array.
fn app_set(v: &serde_json::Value) -> HashSet<u32> {
    match v {
        serde_json::Value::Object(m) => m.keys().filter_map(|k| k.parse().ok()).collect(),
        serde_json::Value::Array(a) => a.iter().filter_map(|x| x.as_u64().map(|n| n as u32)).collect(),
        _ => HashSet::new(),
    }
}

#[cfg(test)]
mod ignored_tests {
    #[test]
    fn parses_both_forms() {
        let v: serde_json::Value = serde_json::from_str(r#"{"rgIgnoredApps":{"10":0,"20":0}}"#).unwrap();
        assert_eq!(super::app_set(&v["rgIgnoredApps"]).len(), 2);
        let v: serde_json::Value = serde_json::from_str(r#"{"rgIgnoredApps":[30]}"#).unwrap();
        assert!(super::app_set(&v["rgIgnoredApps"]).contains(&30));
    }

    #[test]
    fn appdetails_extras() {
        let v: serde_json::Value = serde_json::from_str(
            r#"{"70":{"success":true,"data":{"pc_requirements":[],"genres":[{"id":"1","description":"Экшены"}],
            "support_info":{"url":"https://help.example.com","email":""},
            "movies":[{"id":1,"mp4":{"480":"http://x/480.mp4","max":"http://x/max.mp4"}}]}}}"#,
        )
        .unwrap();
        let d = super::parse_appdetails(&v, 70);
        assert_eq!(d.genres, vec!["Экшены"]);
        assert_eq!(d.trailer.as_deref(), Some("http://x/max.mp4"));
        assert_eq!(d.support.as_deref(), Some("https://help.example.com"));
        assert!(d.requirements.is_empty());
    }
}

/// When the games of the last loaded own wishlist were added (unix time), for plugins.
pub static WISH_ADDED: std::sync::LazyLock<Mutex<HashMap<u32, u64>>> = std::sync::LazyLock::new(Default::default);

/// Wishlist in Steam's order: (priority > 0 ascending), then by date added.
pub async fn wishlist_ranked(c: &SteamClient, me: u64) -> Result<Vec<u32>, String> {
    let v = crate::webapi::get(c, "IWishlistService/GetWishlist/v1", &[("steamid", me.to_string())]).await?;
    let num = |x: &serde_json::Value| x.as_u64().or_else(|| x.as_str()?.parse().ok()).unwrap_or(0);
    let mut items: Vec<(u64, u64, u32)> = v["items"]
        .as_array()
        .ok_or(tr!("нет списка", "no list"))?
        .iter()
        .map(|i| (num(&i["priority"]), num(&i["date_added"]), num(&i["appid"]) as u32))
        .collect();
    items.sort_by_key(|(p, d, _)| (*p == 0, *p, *d));
    *WISH_ADDED.lock().unwrap() = items.iter().map(|(_, d, a)| (*a, *d)).collect();
    Ok(items.into_iter().map(|(_, _, a)| a).collect())
}

#[cfg(test)]
mod review_paging_tests {
    use super::{Review, Reviews};

    fn review(text: &str) -> Review {
        Review {
            positive: true,
            hours: String::new(),
            date: String::new(),
            author: String::new(),
            text: text.into(),
            url: String::new(),
            avatar: String::new(),
            helpful_n: 0,
            funny_n: 0,
            awards: Vec::new(),
            products: String::new(),
        }
    }

    /// A language change starts over: no old cursor, no old reviews, older answers dropped.
    #[test]
    fn language_change_resets_paging() {
        let mut r = Reviews::default();
        let (p, first) = r.begin(0, 0, "russian", 1).unwrap();
        assert_eq!(p, 1);
        // The Russian page arrived.
        r.loading = false;
        r.pages = 1;
        r.cursor = Some("ru-cursor".into());
        r.list.push(review("in Russian"));
        // A "next page" of other criteria (left over from the frame where English was chosen) is
        // dropped: it must not switch the choice back.
        assert!(r.begin(0, 0, "english", 2).is_none());
        assert_eq!(r.lang, "russian");
        // English chosen: page 1 of English, without the old cursor.
        let (p, second) = r.begin(0, 0, "english", 1).unwrap();
        assert_eq!(p, 1);
        assert!(r.cursor.is_none() && r.list.is_empty());
        assert_eq!(r.lang, "english");
        assert_ne!(first, second, "an answer to the Russian request is dropped");
        // While English loads, the same request is not repeated, but a switch back is a new one.
        assert!(r.begin(0, 0, "english", 1).is_none());
        let (_, third) = r.begin(0, 0, "russian", 1).unwrap();
        assert_ne!(third, second);
    }

    /// Request numbers are unique for the run: after the cache is dropped (a language change), a new
    /// object does not start from 1 again and cannot take an old answer for its own.
    #[test]
    fn numbers_survive_cache_drop() {
        let mut old = Reviews::default();
        let (_, a) = old.begin(0, 0, "russian", 1).unwrap();
        let mut fresh = Reviews::default();
        let (_, b) = fresh.begin(0, 0, "english", 1).unwrap();
        assert_ne!(a, b);
    }

    /// The next page of the same order and language keeps the list and the cursor.
    #[test]
    fn next_page_keeps_cursor() {
        let mut r = Reviews::default();
        r.begin(1, 0, "all", 1).unwrap();
        r.loading = false;
        r.pages = 1;
        r.cursor = Some("c".into());
        r.list.push(review("a"));
        let (p, _) = r.begin(1, 0, "all", 2).unwrap();
        assert_eq!(p, 2);
        assert_eq!(r.cursor.as_deref(), Some("c"));
        assert_eq!(r.list.len(), 1);
    }
}

#[cfg(test)]
mod review_kinds {
    /// cargo test reviews_kinds_live -- --ignored: Steam's own sections of positive and negative reviews.
    #[tokio::test]
    #[ignore]
    async fn reviews_kinds_live() {
        for (kind, up) in [(1u8, true), (2, false)] {
            let (first, next) = super::fetch_reviews(550, 0, kind, "all", 1, None).await.unwrap();
            let (second, _) = super::fetch_reviews(550, 0, kind, "all", 2, next).await.unwrap();
            println!("kind {kind}: {} + {}", first.len(), second.len());
            assert!(!first.is_empty() && first.iter().chain(&second).all(|r| r.positive == up));
        }
    }
}
