//! What the store says about an app.

use crate::core::time::unix_to_ymd;
use steam_vent_proto::steammessages_storebrowse_steamclient::{EStoreAppType, StoreItem, store_item};

#[derive(Debug, Clone, Default)]
pub struct StoreAppInfo {
    pub app_id: u32,
    pub name: String,
    /// "Game", "DLC", "Demo" and so on.
    pub app_type: String,
    pub is_free: bool,
    pub is_early_access: bool,
    pub short_description: String,
    /// With the codes of Steam ([h2], [list]).
    pub full_description: String,
    pub developers: Vec<String>,
    pub publishers: Vec<String>,
    pub franchises: Vec<String>,
    /// 2024-05-01, or the words of the developer: "Coming soon".
    pub release_date: Option<String>,
    pub coming_soon: bool,
    pub platforms: Vec<String>,
    /// "Very Positive (93% positive, 1200 reviews)", the first part in the language asked for.
    pub review_summary: Option<String>,
    pub assets: StoreAppAssets,
    /// The country of the prices.
    pub country: String,
    /// As it is written there; "Free" if it costs nothing.
    pub price: Option<String>,
    /// In the smallest unit of the money.
    pub price_cents: Option<i64>,
    /// Before the discount, if there is one.
    pub original_price: Option<String>,
    pub discount_pct: i32,
    pub discount_end: Option<u64>,
    /// Not sold in the country.
    pub region_locked: bool,
    pub purchase_options: Vec<StorePurchaseOption>,
    /// The most fitting first.
    pub tags: Vec<StoreTag>,
    /// Those for all ages first.
    pub screenshots: Vec<String>,
    /// 0 - no limit is told.
    pub required_age: u32,
}

#[derive(Debug, Clone, Default)]
pub struct StoreTag {
    pub id: u32,
    pub name: Option<String>,
}

/// A package or a bundle with the app.
#[derive(Debug, Clone, Default)]
pub struct StorePurchaseOption {
    /// `package` or `bundle`.
    pub kind: String,
    pub id: u32,
    pub name: String,
    pub price: Option<String>,
    pub price_cents: Option<i64>,
    pub original_price: Option<String>,
    pub discount_pct: i32,
    /// What the bundle itself takes off.
    pub bundle_discount_pct: i32,
    pub included_games: u32,
}

/// Addresses of pictures.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct StoreAppAssets {
    pub header: Option<String>,
    /// 616x353.
    pub main_capsule: Option<String>,
}

fn text(s: &str) -> Option<String> {
    (!s.is_empty()).then(|| s.to_string())
}

/// The address of a file of the store. `pattern` tells where the files of the app lie; some names are
/// already whole paths.
fn file_url(pattern: &str, name: &str) -> Option<String> {
    let path = if name.starts_with("steam/") { name.to_string() } else { pattern.replace("${FILENAME}", name) };
    if name.is_empty() || path.is_empty() {
        return None;
    }
    Some(if path.starts_with("https://") { path } else { format!("https://shared.steamstatic.com/store_item_assets/{path}") })
}

fn option(p: &store_item::PurchaseOption) -> StorePurchaseOption {
    let bundle = p.bundleid() > 0;
    let price = p.final_price_in_cents();
    StorePurchaseOption {
        kind: if bundle { "bundle" } else { "package" }.to_string(),
        id: if bundle { p.bundleid() } else { p.packageid() }.max(0) as u32,
        name: p.purchase_option_name().to_string(),
        price: text(p.formatted_final_price()),
        price_cents: Some(price).filter(|&c| c > 0),
        original_price: text(p.formatted_original_price()).filter(|_| p.original_price_in_cents() > price),
        discount_pct: p.discount_pct(),
        bundle_discount_pct: p.bundle_discount_pct(),
        included_games: p.included_game_count().max(0) as u32,
    }
}

impl StoreAppInfo {
    pub(super) fn new(item: &StoreItem, country: &str) -> Self {
        let basic = item.basic_info.get_or_default();
        let creators = |list: &[store_item::basic_info::CreatorHomeLink]| list.iter().filter_map(|c| text(c.name())).collect();
        let release = item.release.get_or_default();
        let date = Some(release.steam_release_date()).filter(|&t| t > 0).map(|t| unix_to_ymd(i64::from(t)));
        let on = item.platforms.get_or_default();
        let platforms = [(on.windows(), "Windows"), (on.mac(), "macOS"), (on.steamos_linux(), "Linux")];
        let reviews = item.reviews.get_or_default().summary_filtered.get_or_default();
        let best = item.best_purchase_option.as_ref().filter(|p| !item.is_free() && !p.formatted_final_price().is_empty());
        let assets = item.assets.get_or_default();
        let file = |name: &str| file_url(assets.asset_url_format(), name);
        let shots = item.screenshots.get_or_default();
        let mut tags: Vec<_> = item.tags.iter().filter(|t| t.tagid() != 0).collect();
        tags.sort_by_key(|t| (std::cmp::Reverse(t.weight()), t.tagid()));
        Self {
            app_id: item.appid(),
            name: item.name().to_string(),
            app_type: type_name(item.type_()).to_string(),
            is_free: item.is_free(),
            is_early_access: item.is_early_access(),
            short_description: basic.short_description().to_string(),
            full_description: item.full_description().to_string(),
            developers: creators(&basic.developers),
            publishers: creators(&basic.publishers),
            franchises: creators(&basic.franchises),
            release_date: text(release.custom_release_date_message()).or(date),
            coming_soon: release.is_coming_soon(),
            platforms: platforms.into_iter().filter(|p| p.0).map(|p| p.1.to_string()).collect(),
            review_summary: text(reviews.review_score_label())
                .map(|label| format!("{label} ({}% positive, {} reviews)", reviews.percent_positive(), reviews.review_count())),
            assets: StoreAppAssets {
                header: file(assets.header())
                    .or_else(|| Some(format!("https://shared.steamstatic.com/store_item_assets/steam/apps/{}/header.jpg", item.appid()))),
                main_capsule: file(assets.main_capsule()),
            },
            country: country.to_string(),
            price: if item.is_free() { Some("Free".into()) } else { best.and_then(|p| text(p.formatted_final_price())) },
            price_cents: best.map(|p| p.final_price_in_cents()),
            original_price: best.and_then(|p| option(p).original_price),
            discount_pct: best.map_or(0, |p| p.discount_pct()),
            discount_end: best.and_then(|p| p.active_discounts.iter().map(|d| u64::from(d.discount_end_date())).max()).filter(|&t| t > 0),
            region_locked: item.unvailable_for_country_restriction(),
            purchase_options: item.purchase_options.iter().map(option).collect(),
            required_age: u32::try_from(item.game_rating.required_age()).unwrap_or(0),
            tags: tags.iter().map(|t| StoreTag { id: t.tagid(), name: None }).collect(),
            screenshots: shots.all_ages_screenshots.iter().chain(&shots.mature_content_screenshots).filter_map(|s| file(s.filename())).collect(),
        }
    }
}

fn type_name(t: EStoreAppType) -> &'static str {
    match t {
        EStoreAppType::k_EStoreAppType_Game => "Game",
        EStoreAppType::k_EStoreAppType_Demo => "Demo",
        EStoreAppType::k_EStoreAppType_Mod => "Mod",
        EStoreAppType::k_EStoreAppType_Movie => "Movie",
        EStoreAppType::k_EStoreAppType_DLC => "DLC",
        EStoreAppType::k_EStoreAppType_Guide => "Guide",
        EStoreAppType::k_EStoreAppType_Software => "Software",
        EStoreAppType::k_EStoreAppType_Video => "Video",
        EStoreAppType::k_EStoreAppType_Series => "Series",
        EStoreAppType::k_EStoreAppType_Episode => "Episode",
        EStoreAppType::k_EStoreAppType_Hardware => "Hardware",
        EStoreAppType::k_EStoreAppType_Music => "Soundtrack",
        EStoreAppType::k_EStoreAppType_Beta => "Beta",
        EStoreAppType::k_EStoreAppType_Tool => "Tool",
        EStoreAppType::k_EStoreAppType_Advertising => "Advertising",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use steam_vent_proto::steammessages_storebrowse_steamclient::store_item::purchase_option::Discount;

    fn on_sale() -> store_item::PurchaseOption {
        let mut p = store_item::PurchaseOption::new();
        p.set_packageid(5);
        p.set_formatted_final_price("5,00".into());
        p.set_final_price_in_cents(500);
        p.set_formatted_original_price("10,00".into());
        p.set_original_price_in_cents(1000);
        p.set_discount_pct(50);
        for end in [3, 9] {
            let mut d = Discount::new();
            d.set_discount_end_date(end);
            p.active_discounts.push(d);
        }
        p
    }

    #[test]
    fn prices() {
        let mut item = StoreItem::new();
        item.best_purchase_option = Some(on_sale()).into();
        let a = StoreAppInfo::new(&item, "UA");
        assert_eq!((a.price.as_deref(), a.price_cents, a.original_price.as_deref()), (Some("5,00"), Some(500), Some("10,00")));
        assert_eq!((a.discount_pct, a.discount_end, a.country.as_str()), (50, Some(9), "UA"));
        item.set_is_free(true);
        let a = StoreAppInfo::new(&item, "UA");
        assert_eq!((a.price.as_deref(), a.price_cents, a.discount_pct), (Some("Free"), None, 0));
        assert_eq!(StoreAppInfo::new(&StoreItem::new(), "").price, None);
    }

    #[test]
    fn an_old_price_shows_only_with_a_discount() {
        let mut p = on_sale();
        p.set_original_price_in_cents(500);
        assert_eq!(option(&p).original_price, None);
        p.set_bundleid(7);
        assert_eq!((option(&p).kind.as_str(), option(&p).id), ("bundle", 7));
    }

    #[test]
    fn pictures() {
        let base = "https://shared.steamstatic.com/store_item_assets/";
        let pattern = "steam/apps/7/${FILENAME}?t=1";
        assert_eq!(file_url(pattern, "ab/header.jpg"), Some(format!("{base}steam/apps/7/ab/header.jpg?t=1")));
        assert_eq!(file_url(pattern, "steam/apps/7/shot.jpg"), Some(format!("{base}steam/apps/7/shot.jpg")));
        assert_eq!((file_url(pattern, ""), file_url("", "a.jpg")), (None, None));
        let mut item = StoreItem::new();
        item.set_appid(10);
        let assets = StoreAppInfo::new(&item, "").assets;
        assert_eq!(assets, StoreAppAssets { header: Some(format!("{base}steam/apps/10/header.jpg")), main_capsule: None });
    }

    #[test]
    fn heavy_tags_go_first() {
        let mut item = StoreItem::new();
        for (id, weight) in [(1, 5), (2, 9), (0, 99), (3, 5)] {
            let mut t = store_item::Tag::new();
            t.set_tagid(id);
            t.set_weight(weight);
            item.tags.push(t);
        }
        assert_eq!(StoreAppInfo::new(&item, "").tags.iter().map(|t| t.id).collect::<Vec<_>>(), [2, 1, 3]);
    }
}
