//! Vaporust: the few shared types the plugin host needs, in place of SteamInRust's `model` crate
//! (same fields as there, only those the plugin API reads).

#![allow(dead_code)]

pub type AppId = u32;
pub type SteamId = u64;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PersonaState {
    #[default]
    Offline,
    Online,
    Busy,
    Away,
    Snooze,
    LookingToTrade,
    LookingToPlay,
    Invisible,
}

#[derive(Debug, Clone, Default)]
pub struct InventoryItem {
    pub asset_id: u64,
    pub class_id: u64,
    pub amount: u64,
    pub name: String,
    pub kind: String,
    pub name_color: Option<String>,
    pub icon: String,
    pub icon_large: Option<String>,
    pub tradable: bool,
    pub marketable: bool,
    pub market_hash_name: String,
    /// Description lines and their color.
    pub description: Vec<(String, Option<String>)>,
    /// (category, tag, color)
    pub tags: Vec<(String, String, Option<String>)>,
    pub context_id: u64,
    pub trade_hold_days: u32,
    pub market_hold_days: u32,
    pub commodity: bool,
}

#[derive(Debug, Clone, Default)]
pub struct Achievement {
    pub name: String,
    pub description: String,
    pub icon: String,
    pub icon_gray: String,
    pub hidden: bool,
    pub unlocked: bool,
    /// Unix seconds, 0 if locked.
    pub unlock_time: u64,
    /// Share of players who have it, 0..100.
    pub global_percent: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DownloadPhase {
    #[default]
    Queued,
    Preparing,
    Checking,
    Downloading,
    Finishing,
    Verifying,
    Done,
    Failed,
}

#[derive(Debug, Clone, Default)]
pub struct DownloadStatus {
    pub app_id: AppId,
    pub phase: DownloadPhase,
    pub paused: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TradeState {
    #[default]
    Active,
    Accepted,
    Countered,
    Expired,
    Cancelled,
    Declined,
    InvalidItems,
    NeedsConfirmation,
    InEscrow,
    Other,
}

#[derive(Debug, Clone, Default)]
pub struct TradeItem {
    pub app_id: AppId,
    pub item: InventoryItem,
    pub missing: bool,
}

#[derive(Debug, Clone, Default)]
pub struct TradeOffer {
    pub id: u64,
    pub partner: SteamId,
    pub message: String,
    pub created: u64,
    pub updated: u64,
    pub expires: u64,
    pub escrow_end: u64,
    pub state: TradeState,
    pub ours: bool,
    pub give: Vec<TradeItem>,
    pub get: Vec<TradeItem>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TradeAction {
    Accept,
    Decline,
    Cancel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TradeAsset {
    pub app_id: AppId,
    pub context_id: u64,
    pub asset_id: u64,
    pub amount: u64,
}

pub mod art {
    use super::AppId;
    const APPS: &str = "https://shared.akamai.steamstatic.com/store_item_assets/steam/apps";

    pub fn header(id: AppId) -> String {
        format!("{APPS}/{id}/header.jpg")
    }
    pub fn capsule(id: AppId) -> String {
        format!("{APPS}/{id}/library_600x900.jpg")
    }
    pub fn hero(id: AppId) -> String {
        format!("{APPS}/{id}/library_hero.jpg")
    }
    pub fn logo(id: AppId) -> String {
        format!("{APPS}/{id}/logo.png")
    }
    pub fn icon(id: AppId, hash: &str) -> String {
        format!("https://shared.akamai.steamstatic.com/community_assets/images/apps/{id}/{hash}.jpg")
    }
    /// Inventory item image, at most `size` x `size`.
    pub fn econ(icon: &str, size: u32) -> String {
        if icon.starts_with("https://") {
            return icon.to_string();
        }
        format!("https://community.akamai.steamstatic.com/economy/image/{icon}/{size}x{size}")
    }
}
