//! Your games: `library`, `game_info`, `installed_games`, `recent_games`, `launch`.

use super::{Map, ToScript, api, app, object};
use crate::host::{Request, Shared};
use rhai::{Array, Dynamic, Engine};

/// A game of the account or one found on the disk.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct GameInfo {
    pub app_id: u32,
    pub name: String,
    pub installed: bool,
    /// On the account, not only on the disk or in the family.
    pub owned: bool,
    pub playtime_minutes: u64,
    /// Unix seconds.
    pub last_played: Option<u64>,
    pub size_on_disk: Option<u64>,
    pub update_required: bool,
}

fn game(g: &GameInfo) -> Map {
    let id = g.app_id;
    let art = |file: &str| format!("https://shared.akamai.steamstatic.com/store_item_assets/steam/apps/{id}/{file}");
    object! {
        "app_id": id,
        "name": &g.name,
        "installed": g.installed,
        "owned": g.owned,
        "playtime_minutes": g.playtime_minutes,
        "last_played": g.last_played,
        "size_on_disk": g.size_on_disk,
        "update_required": g.update_required,
        "store_url": format!("https://store.steampowered.com/app/{id}/"),
        "art": object! {
            "header": art("header.jpg"),
            "capsule": art("library_600x900.jpg"),
            "hero": art("library_hero.jpg"),
            "logo": art("logo.png"),
            "icon": Dynamic::UNIT,
        },
        // Part of the API, but not known here.
        "type": "game",
        "playtime_2weeks": Dynamic::UNIT,
        "last_updated": Dynamic::UNIT,
        "genres": Array::new().to_script(),
        "categories": Array::new().to_script(),
        "deck": "unknown",
        "platforms": Array::new().to_script(),
    }
}

pub(crate) fn register(e: &mut Engine, host: &Shared) {
    api! { e, host;
        // The short form, for walks over the whole library.
        "library"[LibraryRead] = |h| -> Array {
            let short = |g: &GameInfo| object! {"app_id": g.app_id, "name": &g.name, "installed": g.installed, "playtime_minutes": g.playtime_minutes}.into();
            Ok(h.snapshot.library.iter().map(short).collect())
        }
        "game_info"[LibraryRead] = |h, app_id: i64| -> Dynamic {
            Ok(h.snapshot.library.iter().find(|g| g.app_id as i64 == app_id).map(game).to_script())
        }
        "installed_games"[LibraryRead] = |h| -> Array {
            Ok(h.snapshot.library.iter().filter(|g| g.installed).map(|g| game(g).into()).collect())
        }
        "recent_games"[LibraryRead] = |h, count: i64| -> Array {
            let mut played: Vec<_> = h.snapshot.library.iter().filter(|g| g.last_played.is_some()).collect();
            played.sort_by_key(|g| std::cmp::Reverse(g.last_played));
            Ok(played.into_iter().take(count.clamp(1, 100) as usize).map(|g| game(g).into()).collect())
        }
        "launch"[GamesLaunch] = |h, app_id: i64| -> () {
            let id = app(app_id)?;
            if !h.snapshot.library.iter().any(|g| g.app_id == id && g.installed) {
                return Err("that game isn't installed".into());
            }
            h.act(Request::Launch(id))
        }
    }
}
