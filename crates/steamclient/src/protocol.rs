//! What the DLL inside a game and Vaporust say to each other. Vaporust includes this very file
//! (src/steamdll.rs), so both sides always agree.
//!
//! One question - one connection to the pipe: a line of JSON there ([`Envelope`]), a line back
//! ([`Reply`]). The token from the game's environment names the launch; without a known one nothing is
//! answered.

use serde::{Deserialize, Serialize};

/// `<pipe>|<token>` in the environment of a game that Vaporust started.
pub const ENV_IPC: &str = "VAPORUST_IPC";
/// A file for the notes of the DLL (to look into a problem).
pub const ENV_LOG: &str = "VAPORUST_STEAMCLIENT_LOG";

/// Bytes as base64: a list of numbers would be 3-4 times longer.
mod b64 {
    use base64::{Engine, engine::general_purpose::STANDARD};
    use serde::{Deserialize, Deserializer, Serializer, de::Error};

    pub fn serialize<S: Serializer>(v: &[u8], s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&STANDARD.encode(v))
    }

    pub fn deserialize<'d, D: Deserializer<'d>>(d: D) -> Result<Vec<u8>, D::Error> {
        STANDARD.decode(String::deserialize(d)?).map_err(D::Error::custom)
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Envelope {
    pub token: String,
    pub pid: u32,
    pub req: Request,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "t")]
pub enum Request {
    /// The first question: who is signed in, what this game is.
    Hello,
    /// Stats and achievements of a player.
    UserStats { steam_id: u64 },
    /// Save the changed stats (id, raw 32 bits).
    StoreStats { stats: Vec<(u32, u32)>, crc: u32, reset: bool },
    /// All of our rich presence.
    RichPresence { pairs: Vec<(String, String)> },
    CurrentPlayers,
    GlobalPercentages,
    /// Size: 0 small, 1 medium, 2 large.
    Avatar { steam_id: u64, size: u8 },
    Http(Http),
    Screenshot(Shot),
    /// Wait for friends to change (answered after some seconds in any case).
    Poll,
}

/// ISteamHTTP: a request of the game.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Http {
    /// EHTTPMethod: 1 GET, 2 HEAD, 3 POST, 4 PUT, 5 DELETE, 6 OPTIONS, 7 PATCH.
    pub method: i32,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub params: Vec<(String, String)>,
    /// The type of the body, None - no body of its own.
    pub content_type: Option<String>,
    #[serde(with = "b64")]
    pub body: Vec<u8>,
    /// 0 - not set.
    pub timeout_ms: u32,
}

/// What goes into the screenshots of the game.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum Shot {
    /// The window of the game as it is now.
    Window,
    /// A picture the game has saved.
    File(String),
    /// Three bytes for a point.
    Rgb {
        width: u32,
        height: u32,
        #[serde(with = "b64")]
        data: Vec<u8>,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "t")]
pub enum Reply {
    Hello(Box<Session>),
    Stats(Stats),
    Stored { eresult: i32, crc: u32 },
    Players { count: i32 },
    Percentages { list: Vec<(String, f32)> },
    Image {
        width: u32,
        height: u32,
        #[serde(with = "b64")]
        rgba: Vec<u8>,
    },
    /// Status 0 - the server was not reached.
    Http {
        status: i32,
        headers: Vec<(String, String)>,
        #[serde(with = "b64")]
        body: Vec<u8>,
        timed_out: bool,
    },
    /// Friends whose game, lobby or rich presence has changed.
    Friends { changed: Vec<Friend> },
    Ok,
    Err { message: String },
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Session {
    pub app_id: u32,
    pub steam_id: u64,
    pub persona_name: String,
    /// Two letters by the address of the connection ("UA").
    pub country: String,
    /// Steam's names of languages ("english").
    pub ui_language: String,
    pub game_language: String,
    pub level: u32,
    /// Games and DLC of the account.
    pub owned: Vec<u32>,
    /// DLC of this game that the account has: number, name.
    pub dlc: Vec<(u32, String)>,
    pub friends: Vec<Friend>,
    pub install_dir: String,
    /// The folder of Steam: `userdata\<account>\<game>` is there.
    pub steam_root: String,
    pub build_id: u32,
    /// Empty - the usual branch.
    pub beta: String,
    pub stats: Option<Stats>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Friend {
    pub steam_id: u64,
    pub name: String,
    /// EPersonaState: 0 offline, 1 online, 2 busy, 3 away...
    pub state: u32,
    /// EFriendRelationship: 3 a friend, 2 asks to be one, 4 was asked.
    pub relationship: u32,
    /// 0 - does not play.
    pub game: u32,
    pub lobby: u64,
    pub server_ip: u32,
    pub server_port: u16,
    pub rich: Vec<(String, String)>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Stats {
    pub crc: u32,
    pub stats: Vec<Stat>,
    pub achievements: Vec<Achievement>,
}

/// The kinds of [`Stat`].
pub const KIND_INT: u8 = 1;
pub const KIND_FLOAT: u8 = 2;
pub const KIND_RATE: u8 = 3;
/// 32 achievements, one bit each.
pub const KIND_BLOCK: u8 = 4;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Stat {
    pub id: u32,
    pub name: String,
    pub kind: u8,
    /// Raw 32 bits, also of a fraction.
    pub value: u32,
    pub default: u32,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub increment_only: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Achievement {
    /// "ACH_WIN_ONE_GAME".
    pub name: String,
    /// The stat with its bit, and the bit.
    pub block: u32,
    pub bit: u32,
    pub display_name: String,
    pub description: String,
    pub hidden: bool,
    pub unlocked: bool,
    pub unlock_time: u32,
}
