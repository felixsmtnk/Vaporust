//! What Steam's servers do for us: signing in, games and their files, the store, people.

use crate::core::config::LauncherConfig;
use crate::core::models::SessionState;
use anyhow::{Context, Result, anyhow, bail};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use steam_vent::auth::{
    ClientInfo, ConfirmationMethod, DeviceConfirmationHandler,
    FileGuardDataStore, RefreshToken, UserProvidedAuthConfirmationHandler,
};
use steam_vent::connection::Connection;
use steam_vent::{ConnectionError, ConnectionTrait, LoginError, NetworkError, ServerList};

mod account;
mod achievements;
mod appinfo;
mod appmanifest;
mod builds;
mod cdn;
mod chat;
mod client;
mod cloud;
mod cloud_paths;
mod collections;
mod connection;
mod depots;
mod friends;
mod groups;
mod in_place;
mod install;
mod inventory;
mod job;
mod licence_list;
mod manage;
mod owned;
mod parental;
mod private_beta;
mod profile;
mod rpc;
mod screenshots;
mod stage;
mod steam_files;
mod store;
mod store_info;
mod workshop;

pub use account::GuardDetails;
pub use achievements::GameAchievement;
pub use appinfo::{AppInfo, Branch, Depot, Eula, LaunchOptionInfo};
pub use cdn::set_download_limit_now;
pub use chat::{ChatItems, HistoryMessage, RawChatEvent, RawChatKind, SentChatMessage};
pub use client::SteamGuardReq;
pub use cloud::{CloudSave, OnConflict, SyncDirection, SyncReport};
pub use cloud_paths::{CloudRules, SavePaths};
pub use collections::{Collection, CollectionChange};
pub use friends::{Friend, JoinInfo, Roster};
pub use groups::{ChatChannel, ChatGroup, GroupEvent, GroupMessage};
pub use parental::{ParentalAsk, ParentalRules, PlayDay};
pub use install::InstallOptions;
pub use inventory::{
    InventoryItem, MarketFeeRules, MarketPrice, WalletBalance, currency_code, format_currency, inventory_of, inventory_via_lang,
    market_price, wallet_via,
};
pub use job::{Job, Phase};
pub use owned::{FamilyApps, SharedApp};
pub use private_beta::{OpenedBeta, beta_is_open, set_opened_betas};
pub use profile::{ProfileItems, UserProfile};
pub use screenshots::CloudScreenshot;
pub use steam_files::Lease;
pub use store::StoreEvent;
pub use store_info::{StoreAppAssets, StoreAppInfo, StorePurchaseOption, StoreTag};
pub use workshop::{WorkshopChange, WorkshopItem, WorkshopItemKind, WorkshopItemPage, WorkshopMedia};

use connection::{CM_CONNECT_TIMEOUT, DISCOVER_TIMEOUT, connect_with_token, logon_id};

/// One login to Steam. Copies share the connection.
#[derive(Clone, Default)]
pub struct SteamClient {
    connection: Option<Connection>,
    /// The saved login is good, but Steam cannot be reached.
    offline: bool,
    server_list: Option<ServerList>,
    /// What the user has to confirm for the login under way.
    pending_confirmations: Vec<SteamGuardReq>,
}

impl SteamClient {
    pub(crate) fn require_connection(&self) -> Result<&Connection> {
        use crate::core::error::{ErrorKind, TypedError};
        self.connection.as_ref().ok_or_else(|| TypedError::new(ErrorKind::AuthRequired, "not signed in to Steam").into())
    }

    /// For tasks that outlive the call.
    pub(crate) fn require_connection_owned(&self) -> Result<Connection> {
        self.require_connection().cloned()
    }
}
