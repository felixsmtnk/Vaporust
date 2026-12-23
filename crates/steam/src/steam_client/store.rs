//! The store: games by their numbers, tags, sales, the wishlist, the discovery queue.

use super::rpc::{Numbered, service_storequery as query, service_wishlist as wishlist};
use super::*;
use protobuf::MessageField;
use steam_vent_proto::steammessages_clientserver_2::{
    CMsgClientRequestFreeLicense, CMsgClientRequestFreeLicenseResponse, CMsgDPGetNumberOfCurrentPlayers,
    CMsgDPGetNumberOfCurrentPlayersResponse,
};
use steam_vent_proto::steammessages_marketingmessages_steamclient::CMarketingMessages_GetActiveMarketingMessages_Request;
use steam_vent_proto::steammessages_store_steamclient::{
    CStore_GetDiscoveryQueue_Request, CStore_GetLocalizedNameForTags_Request, CStore_SkipDiscoveryQueueItem_Request,
    EStoreDiscoveryQueueType,
};
use steam_vent_proto::steammessages_storebrowse_steamclient::{
    CStoreBrowse_GetItems_Request, StoreBrowseContext, StoreBrowseItemDataRequest, StoreItemID,
};

/// A sale or an event of the whole store.
#[derive(Debug, Clone, Default)]
pub struct StoreEvent {
    pub title: String,
    /// The type as Steam calls it: "WeekendDeal".
    pub kind: String,
    pub start: u64,
    pub end: u64,
    /// The app it is about.
    pub app_id: u32,
}

/// Names of tags learned from Steam, by language. They hardly ever change.
static TAGS: std::sync::Mutex<Vec<(String, HashMap<u32, String>)>> = std::sync::Mutex::new(Vec::new());

fn known_tags<T>(language: &str, f: impl FnOnce(&mut HashMap<u32, String>) -> T) -> T {
    let mut all = TAGS.lock().unwrap_or_else(|e| e.into_inner());
    let i = all.iter().position(|(l, _)| l == language).unwrap_or_else(|| {
        all.push((language.to_string(), HashMap::new()));
        all.len() - 1
    });
    f(&mut all[i].1)
}

impl SteamClient {
    /// The store pages of these apps. Those the store does not have are left out.
    pub async fn fetch_store_apps(&self, apps: &[u32], language: &str, country: &str) -> Result<Vec<StoreAppInfo>> {
        if apps.is_empty() {
            return Ok(Vec::new());
        }
        let mut data = StoreBrowseItemDataRequest::new();
        data.set_include_basic_info(true);
        data.set_include_release(true);
        data.set_include_platforms(true);
        data.set_include_reviews(true);
        data.set_include_all_purchase_options(true);
        data.set_include_full_description(true);
        data.set_include_assets(true);
        data.set_include_tag_count(20);
        data.set_include_screenshots(true);
        data.set_include_ratings(true);
        let mut context = StoreBrowseContext::new();
        context.set_language(language.to_string());
        context.set_country_code(country.to_string());
        let mut request = CStoreBrowse_GetItems_Request::new();
        request.context = MessageField::some(context);
        request.data_request = MessageField::some(data);
        for &app in apps {
            let mut id = StoreItemID::new();
            id.set_appid(app);
            request.ids.push(id);
        }
        let answer = self.require_connection()?.service_method(request).await.context("the store does not answer")?;
        let mut infos: Vec<StoreAppInfo> = answer.store_items.iter().filter(|i| i.appid() != 0).map(|i| StoreAppInfo::new(i, country)).collect();
        let names = self.tag_names(infos.iter().flat_map(|a| a.tags.iter().map(|t| t.id)).collect(), language).await;
        for tag in infos.iter_mut().flat_map(|a| &mut a.tags) {
            tag.name = names.get(&tag.id).cloned();
        }
        Ok(infos)
    }

    async fn tag_names(&self, wanted: HashSet<u32>, language: &str) -> HashMap<u32, String> {
        let unknown: Vec<u32> = known_tags(language, |known| wanted.iter().copied().filter(|id| !known.contains_key(id)).collect());
        if !unknown.is_empty() {
            match self.ask_tag_names(unknown, language).await {
                Ok(new) => known_tags(language, |known| known.extend(new)),
                Err(e) => tracing::warn!("no names of tags: {e:#}"),
            }
        }
        known_tags(language, |known| wanted.iter().filter_map(|id| Some((*id, known.get(id)?.clone()))).collect())
    }

    async fn ask_tag_names(&self, ids: Vec<u32>, language: &str) -> Result<HashMap<u32, String>> {
        let mut request = CStore_GetLocalizedNameForTags_Request::new();
        request.set_language(language.to_string());
        request.tagids = ids;
        let answer = self.require_connection()?.service_method(request).await?;
        let name = |t: &steam_vent_proto::steammessages_store_steamclient::cstore_get_localized_name_for_tags_response::Tag| {
            [t.name(), t.english_name()].into_iter().find(|n| !n.is_empty()).map(|n| (t.tagid(), n.to_string()))
        };
        Ok(answer.tags.iter().filter_map(name).collect())
    }

    /// The most sold games of the country that are on sale.
    pub async fn discounted_top_sellers(&self, count: i32, language: &str, country: &str) -> Result<Vec<u32>> {
        let mut games = query::CStoreQueryFilters_TypeFilters::new();
        games.set_include_apps(true);
        games.set_include_games(true);
        let mut on_sale = query::CStoreQueryFilters_PriceFilters::new();
        on_sale.set_min_discount_percent(1);
        let mut filters = query::CStoreQueryFilters::new();
        filters.set_released_only(true);
        filters.set_regional_top_n_sellers(500);
        filters.type_filters = MessageField::some(games);
        filters.price_filters = MessageField::some(on_sale);
        let mut params = query::CStoreQueryParams::new();
        params.set_count(count);
        params.filters = MessageField::some(filters);
        let mut request = query::CStoreQuery_Query_Request::new();
        request.set_query_name("vaporust-deals".into());
        request.query = MessageField::some(params);
        request.context = MessageField::some(query_context(language, country));
        let answer = self.require_connection()?.service_method(request).await.context("the store did not list the sales")?;
        Ok(apps_of(&answer.ids))
    }

    /// Games like this one.
    pub async fn similar_apps(&self, app: u32, count: i32, language: &str, country: &str) -> Result<Vec<u32>> {
        let mut like = query::StoreItemID::new();
        like.set_appid(app);
        let mut request = query::CStoreQuery_MoreLikeThis_Request::new();
        request.set_query_name("vaporust-similar".into());
        request.context = MessageField::some(query_context(language, country));
        request.item_id = MessageField::some(like);
        request.set_count(count);
        let answer = self.require_connection()?.service_method(request).await.context("the store did not find similar games")?;
        Ok(apps_of(&answer.ids))
    }

    /// What the store is promoting in the country now, those that end first go first.
    pub async fn active_store_events(&self, country: &str) -> Result<Vec<StoreEvent>> {
        let mut request = CMarketingMessages_GetActiveMarketingMessages_Request::new();
        request.set_country(country.to_string());
        let answer = self.require_connection()?.service_method(request).await.context("the store did not list the events")?;
        let mut events: Vec<StoreEvent> = answer
            .messages
            .iter()
            .map(|m| StoreEvent {
                title: m.title().to_string(),
                kind: format!("{:?}", m.type_()).trim_start_matches("k_EMarketingMessage").to_string(),
                start: u64::from(m.start_date()),
                end: u64::from(m.end_date()),
                app_id: m.associated_id(),
            })
            .collect();
        events.sort_by_key(|e| e.end);
        Ok(events)
    }

    /// Someone's wishlist in their order; games without a place go last, the newest of them first.
    pub async fn wishlist(&self, steam_id: u64) -> Result<Vec<u32>> {
        let mut request = wishlist::CWishlist_GetWishlist_Request::new();
        request.set_steamid(steam_id);
        let mut answer = self.require_connection()?.service_method(request).await.context("Steam did not show the wishlist")?;
        answer.items.sort_by_key(|i| (i.priority() == 0, i.priority(), std::cmp::Reverse(i.date_added())));
        Ok(answer.items.iter().map(|i| i.appid()).filter(|&app| app != 0).collect())
    }

    /// Put a game on the wishlist of the account or take it off.
    pub async fn wishlist_set(&self, app: u32, on: bool) -> Result<()> {
        let connection = self.require_connection()?;
        if on {
            let mut request = wishlist::CWishlist_AddToWishlist_Request::new();
            request.set_appid(app);
            connection.service_method(request).await.map(|_| ())
        } else {
            let mut request = wishlist::CWishlist_RemoveFromWishlist_Request::new();
            request.set_appid(app);
            connection.service_method(request).await.map(|_| ())
        }
        .context("Steam did not change the wishlist")
    }

    /// Games Steam picked for the account. `again` asks for new ones.
    pub async fn discovery_queue(&self, country: &str, again: bool) -> Result<Vec<u32>> {
        let mut request = CStore_GetDiscoveryQueue_Request::new();
        request.set_queue_type(EStoreDiscoveryQueueType::k_EStoreDiscoveryQueueTypeNew);
        request.set_country_code(country.to_string());
        request.set_rebuild_queue(again);
        request.set_rebuild_queue_if_stale(true);
        Ok(self.require_connection()?.service_method(request).await.context("Steam picked no games")?.appids)
    }

    /// A game of the queue is seen.
    pub async fn discovery_skip(&self, app: u32) -> Result<()> {
        let mut request = CStore_SkipDiscoveryQueueItem_Request::new();
        request.set_queue_type(EStoreDiscoveryQueueType::k_EStoreDiscoveryQueueTypeNew);
        request.set_appid(app);
        self.require_connection()?.service_method(request).await.context("Steam did not go on with the queue").map(|_| ())
    }

    /// How many play it now.
    pub async fn current_players(&self, app: u32) -> Result<i32> {
        let mut request = CMsgDPGetNumberOfCurrentPlayers::new();
        request.set_appid(app);
        let answer: Numbered<CMsgDPGetNumberOfCurrentPlayersResponse, 5593> =
            self.require_connection()?.job(Numbered::<_, 5592>(request)).await.context("Steam did not count the players")?;
        match answer.0.eresult() {
            1 => Ok(answer.0.player_count()),
            code => bail!("Steam did not count the players of app {app} (code {code})"),
        }
    }

    /// Take a free game. False: Steam gave nothing, because it is not free here or already taken.
    pub async fn request_free_license(&self, app: u32) -> Result<bool> {
        let mut request = CMsgClientRequestFreeLicense::new();
        request.appids.push(app);
        let answer = self.require_connection()?.job::<_, Numbered<CMsgClientRequestFreeLicenseResponse, 5573>>(request);
        let answer = tokio::time::timeout(Duration::from_secs(20), answer).await.context("Steam does not answer")??.0;
        match answer.eresult() {
            1 => Ok(!answer.granted_appids.is_empty() || !answer.granted_packageids.is_empty()),
            code => bail!("Steam did not give the game (code {code})"),
        }
    }
}

fn query_context(language: &str, country: &str) -> query::StoreBrowseContext {
    let mut context = query::StoreBrowseContext::new();
    context.set_language(language.to_string());
    context.set_country_code(country.to_string());
    context
}

fn apps_of(ids: &[query::StoreItemID]) -> Vec<u32> {
    ids.iter().map(|i| i.appid()).filter(|&id| id != 0).collect()
}
