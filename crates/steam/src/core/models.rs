//! Data kept in files or shared by several parts.

use serde::{Deserialize, Serialize};

/// The saved login.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SessionState {
    pub account_name: Option<String>,
    /// The name others see.
    pub persona_name: Option<String>,
    pub steam_id: Option<u64>,
    pub refresh_token: Option<crate::core::secret::Secret>,
    pub client_instance_id: Option<u64>,
}

/// A game of the account; the list is also kept in a file for work without a connection.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct OwnedGame {
    pub app_id: u32,
    pub name: String,
    pub playtime_forever_minutes: u32,
    pub last_played: Option<u32>,
}

/// An addition to a game.
#[derive(Debug, Clone, Default)]
pub struct DlcState {
    pub app_id: u32,
    pub owned: bool,
    /// Its files are on the disk.
    pub installed: bool,
    /// Switched off by the user.
    pub disabled: bool,
}

/// The steps of a login with a QR code.
#[derive(Debug, Clone, Copy)]
pub enum QrEvent<'a> {
    /// The address to show as a code: at first and every time Steam changes it.
    Challenge(&'a str),
    /// The phone has read it; the user has to agree there.
    Scanned,
}
