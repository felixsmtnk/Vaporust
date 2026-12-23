//! The Workshop: items, collections, subscriptions.

use super::*;
use steam_vent_proto::steammessages_publishedfile_steamclient::{
    CPublishedFile_AreFilesInSubscriptionList_Request, CPublishedFile_GetChangeHistory_Request,
    CPublishedFile_GetDetails_Request, CPublishedFile_GetUserFiles_Request, CPublishedFile_GetUserVoteSummary_Request,
    CPublishedFile_Subscribe_Request, CPublishedFile_Unsubscribe_Request, PublishedFileDetails,
};

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub enum WorkshopItemKind {
    #[default]
    Item,
    /// A list of other items.
    Collection,
}

#[derive(Debug, Clone, Default)]
pub struct WorkshopItem {
    pub id: u64,
    pub app_id: u32,
    /// SteamID64 of the author, 0 if Steam does not tell.
    pub creator: u64,
    /// Empty until asked for: see `resolve_workshop_creators`.
    pub creator_name: String,
    pub title: String,
    pub file_size: u64,
    pub time_created: i64,
    pub time_updated: i64,
    pub kind: WorkshopItemKind,
    /// The items of a collection, or those this one needs.
    pub children: Vec<u64>,
    pub preview_url: String,
    pub short_description: String,
    pub tags: Vec<String>,
    pub subscriptions: u32,
    pub favorited: u32,
    pub views: u32,
    pub votes_up: u32,
    pub votes_down: u32,
}

/// A picture, or a video of YouTube.
#[derive(Debug, Clone, PartialEq)]
pub enum WorkshopMedia {
    Picture(String),
    /// Its number on YouTube.
    Video(String),
}

#[derive(Debug, Clone)]
pub struct WorkshopChange {
    pub timestamp: i64,
    /// With the codes of Steam.
    pub description: String,
}

/// Everything the page of an item shows.
#[derive(Debug, Clone, Default)]
pub struct WorkshopItemPage {
    pub item: WorkshopItem,
    /// With the codes of Steam.
    pub description: String,
    pub media: Vec<WorkshopMedia>,
    pub required_items: Vec<WorkshopItem>,
    pub collection_items: Vec<WorkshopItem>,
    /// Whether the user voted for it or against it.
    pub user_vote: Option<bool>,
    pub favorited: bool,
    /// The newest first.
    pub changes: Vec<WorkshopChange>,
    /// How many of them there are in all.
    pub changes_total: u32,
    pub comments_total: i32,
}

/// The lists of the user: Steam's numbers.
const SUBSCRIBED: u32 = 1;
const FAVORITE: u32 = 2;

/// The most Steam gives at once.
const PAGE: usize = 100;
/// Ten thousand subscriptions are enough for anyone, and an endless list does not hold us.
const PAGES: u32 = 100;

/// Steam sent something about the item. Lists have no result for each.
fn found(d: &PublishedFileDetails) -> bool {
    d.publishedfileid() != 0 && (!d.has_result() || d.result() == 1)
}

impl WorkshopItem {
    /// `app` is the game asked about: lists do not always repeat it.
    fn new(d: &PublishedFileDetails, app: u32) -> Self {
        let votes = d.vote_data.get_or_default();
        Self {
            id: d.publishedfileid(),
            app_id: if d.consumer_appid() == 0 { app } else { d.consumer_appid() },
            creator: d.creator(),
            creator_name: String::new(),
            title: d.title().to_string(),
            file_size: d.file_size(),
            time_created: i64::from(d.time_created()),
            time_updated: i64::from(d.time_updated()),
            // EWorkshopFileType. Usual items have children too: those they need.
            kind: if d.file_type() == 2 { WorkshopItemKind::Collection } else { WorkshopItemKind::Item },
            children: d.children.iter().map(|c| c.publishedfileid()).filter(|&id| id != 0).collect(),
            preview_url: d.preview_url().to_string(),
            short_description: d.short_description().to_string(),
            tags: d.tags.iter().map(|t| t.tag().to_string()).filter(|t| !t.is_empty()).collect(),
            subscriptions: d.subscriptions(),
            favorited: d.favorited(),
            views: d.views(),
            votes_up: votes.votes_up(),
            votes_down: votes.votes_down(),
        }
    }
}

/// The main picture, then the others in the order of the author.
fn media(d: &PublishedFileDetails) -> Vec<WorkshopMedia> {
    let mut more: Vec<_> = d.previews.iter().collect();
    more.sort_by_key(|p| p.sortorder());
    let more = more.into_iter().filter_map(|p| match p.preview_type() {
        0 => Some(WorkshopMedia::Picture(p.url().to_string())),
        1 => Some(WorkshopMedia::Video(p.youtubevideoid().to_string())),
        _ => None,
    });
    let has_address = |m: &WorkshopMedia| !matches!(m, WorkshopMedia::Picture(s) | WorkshopMedia::Video(s) if s.is_empty());
    std::iter::once(WorkshopMedia::Picture(d.preview_url().to_string())).chain(more).filter(has_address).collect()
}

/// An answer for a part of the page: the page shows without it too.
fn or_none<T: Default>(part: &str, answer: Result<T>) -> T {
    answer.unwrap_or_else(|e| {
        tracing::debug!("no {part} of a Workshop item: {e:#}");
        T::default()
    })
}

impl SteamClient {
    /// Write the names of the authors, if Steam tells them.
    pub async fn resolve_workshop_creators(&self, items: &mut [WorkshopItem]) {
        let authors: HashSet<u64> = items.iter().map(|i| i.creator).filter(|&c| c != 0).collect();
        let names = or_none("authors", self.names_of(authors.into_iter().collect()).await);
        for item in items {
            if let Some(name) = names.get(&item.creator) {
                item.creator_name.clone_from(name);
            }
        }
    }

    /// The items with these numbers. Deleted and hidden ones are left out.
    pub async fn fetch_published_file_details(&self, ids: &[u64]) -> Result<Vec<WorkshopItem>> {
        let mut items = Vec::with_capacity(ids.len());
        for some in ids.chunks(PAGE) {
            let details = self.details(some, true).await?;
            items.extend(details.iter().map(|d| WorkshopItem::new(d, 0)));
        }
        Ok(items)
    }

    async fn details(&self, ids: &[u64], short: bool) -> Result<Vec<PublishedFileDetails>> {
        let mut request = CPublishedFile_GetDetails_Request::new();
        request.publishedfileids = ids.to_vec();
        request.set_includechildren(true);
        request.set_includetags(true);
        request.set_includeadditionalpreviews(true);
        request.set_includevotes(true);
        request.set_short_description(short);
        request.set_strip_description_bbcode(short);
        let mut answer = self.require_connection()?.service_method(request).await.context("Steam did not show the Workshop items")?;
        answer.publishedfiledetails.retain(found);
        Ok(answer.publishedfiledetails)
    }

    /// The page of an item. What Steam does not give of it is left empty.
    pub async fn workshop_item_page(&self, id: u64) -> Result<WorkshopItemPage> {
        let d = self.details(&[id], false).await?.pop().with_context(|| format!("Workshop item {id} is not there or is hidden"))?;
        let item = WorkshopItem::new(&d, 0);
        let (children, vote, favorited, changes) = tokio::join!(
            self.fetch_published_file_details(&item.children),
            self.workshop_vote(id),
            self.is_workshop_favorite(id, item.app_id),
            self.workshop_changes(id),
        );
        let mut everyone = vec![item];
        everyone.extend(or_none("children", children));
        self.resolve_workshop_creators(&mut everyone).await;
        let item = everyone.remove(0);
        let (collection_items, required_items) =
            if item.kind == WorkshopItemKind::Collection { (everyone, Vec::new()) } else { (Vec::new(), everyone) };
        let (changes, changes_total) = or_none("changes", changes);
        Ok(WorkshopItemPage {
            item,
            description: d.file_description().to_string(),
            media: media(&d),
            required_items,
            collection_items,
            user_vote: or_none("vote", vote),
            favorited: or_none("place in the favorites", favorited),
            changes,
            changes_total,
            comments_total: d.num_comments_public(),
        })
    }

    async fn workshop_changes(&self, id: u64) -> Result<(Vec<WorkshopChange>, u32)> {
        let mut request = CPublishedFile_GetChangeHistory_Request::new();
        request.set_publishedfileid(id);
        request.set_count(20);
        let answer = self.require_connection()?.service_method(request).await?;
        let change = |c: &steam_vent_proto::steammessages_publishedfile_steamclient::cpublished_file_get_change_history_response::ChangeLog| {
            WorkshopChange { timestamp: i64::from(c.timestamp()), description: c.change_description().to_string() }
        };
        Ok((answer.changes.iter().map(change).collect(), answer.total()))
    }

    async fn workshop_vote(&self, id: u64) -> Result<Option<bool>> {
        let mut request = CPublishedFile_GetUserVoteSummary_Request::new();
        request.publishedfileids = vec![id];
        let answer = self.require_connection()?.service_method(request).await?;
        let vote = answer.summaries.iter().find(|v| v.publishedfileid() == id && (v.vote_for() || v.vote_against()));
        Ok(vote.map(|v| v.vote_for()))
    }

    async fn is_workshop_favorite(&self, id: u64, app: u32) -> Result<bool> {
        let mut request = CPublishedFile_AreFilesInSubscriptionList_Request::new();
        request.set_appid(app);
        request.publishedfileids = vec![id];
        request.set_listtype(FAVORITE);
        let answer = self.require_connection()?.service_method(request).await?;
        Ok(answer.files.iter().any(|f| f.publishedfileid() == id && f.inlist()))
    }

    /// A page of an own list of a game: "mysubscriptions", "myfavorites" or "myfiles", and how many
    /// there are in all.
    pub async fn my_workshop_list(&self, list: &str, collections: bool, app: u32, page: u32, per_page: u32) -> Result<(Vec<WorkshopItem>, u32)> {
        let connection = self.require_connection()?;
        let mut request = CPublishedFile_GetUserFiles_Request::new();
        request.set_steamid(u64::from(connection.steam_id()));
        request.set_appid(app);
        request.set_type(list.to_string());
        request.set_filetype(u32::from(collections));
        request.set_page(page.max(1));
        request.set_numperpage(per_page.clamp(1, PAGE as u32));
        request.set_return_previews(true);
        request.set_return_tags(true);
        request.set_return_vote_data(true);
        request.set_return_children(true);
        request.set_return_short_description(true);
        request.set_strip_description_bbcode(true);
        let answer = connection.service_method(request).await.context("Steam did not show the list of the Workshop")?;
        Ok((answer.publishedfiledetails.iter().filter(|d| found(d)).map(|d| WorkshopItem::new(d, app)).collect(), answer.total()))
    }

    /// The numbers of all items of a game the user is subscribed to.
    pub async fn fetch_subscribed_items(&self, app: u32) -> Result<Vec<u64>> {
        let connection = self.require_connection()?;
        let mut ids: Vec<u64> = Vec::new();
        let mut seen = HashSet::new();
        for page in 1..=PAGES {
            let mut request = CPublishedFile_GetUserFiles_Request::new();
            request.set_steamid(u64::from(connection.steam_id()));
            request.set_appid(app);
            request.set_type("mysubscriptions".into());
            request.set_page(page);
            request.set_numperpage(PAGE as u32);
            let answer = connection.service_method(request).await.context("Steam did not list the subscriptions")?;
            let before = ids.len();
            ids.extend(answer.publishedfiledetails.iter().map(|d| d.publishedfileid()).filter(|&id| id != 0 && seen.insert(id)));
            if ids.len() == before || ids.len() >= answer.total() as usize {
                break;
            }
        }
        Ok(ids)
    }

    /// Steam itself downloads the item later.
    pub async fn subscribe_published_file(&self, id: u64, app: u32) -> Result<()> {
        let mut request = CPublishedFile_Subscribe_Request::new();
        request.set_publishedfileid(id);
        // Without the list Steam agrees and does nothing.
        request.set_list_type(SUBSCRIBED);
        request.set_appid(app as i32);
        request.set_notify_client(true);
        self.require_connection()?.service_method(request).await.context("Steam did not subscribe to the item").map(|_| ())
    }

    pub async fn unsubscribe_published_file(&self, id: u64, app: u32) -> Result<()> {
        let mut request = CPublishedFile_Unsubscribe_Request::new();
        request.set_publishedfileid(id);
        request.set_list_type(SUBSCRIBED);
        request.set_appid(app as i32);
        request.set_notify_client(true);
        self.require_connection()?.service_method(request).await.context("Steam did not unsubscribe from the item").map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use steam_vent_proto::steammessages_publishedfile_steamclient::published_file_details::{Child, Preview};

    #[test]
    fn children_do_not_make_a_collection() {
        let mut d = PublishedFileDetails::new();
        d.set_publishedfileid(5);
        for id in [7, 0] {
            let mut child = Child::new();
            child.set_publishedfileid(id);
            d.children.push(child);
        }
        let item = WorkshopItem::new(&d, 550);
        assert_eq!((item.kind, item.children.as_slice(), item.app_id), (WorkshopItemKind::Item, &[7][..], 550));
        d.set_file_type(2);
        d.set_consumer_appid(4000);
        let item = WorkshopItem::new(&d, 550);
        assert_eq!((item.kind, item.app_id), (WorkshopItemKind::Collection, 4000));
    }

    #[test]
    fn only_found_items_are_shown() {
        let mut d = PublishedFileDetails::new();
        assert!(!found(&d));
        d.set_publishedfileid(5);
        assert!(found(&d));
        d.set_result(9);
        assert!(!found(&d));
    }

    #[test]
    fn pictures_keep_the_order_of_the_author() {
        let mut d = PublishedFileDetails::new();
        d.set_preview_url("main".into());
        for (order, kind, url, video) in [(2, 0, "b", ""), (1, 1, "", "yt"), (3, 0, "", ""), (0, 0, "a", ""), (4, 9, "c", "")] {
            let mut p = Preview::new();
            p.set_sortorder(order);
            p.set_preview_type(kind);
            p.set_url(url.into());
            p.set_youtubevideoid(video.into());
            d.previews.push(p);
        }
        let picture = |s: &str| WorkshopMedia::Picture(s.into());
        assert_eq!(media(&d), [picture("main"), picture("a"), WorkshopMedia::Video("yt".into()), picture("b")]);
    }
}
