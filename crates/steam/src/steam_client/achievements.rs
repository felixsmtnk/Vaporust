//! Achievements of a game and when someone got them.

use super::*;
use steam_vent_proto::steammessages_clientserver_userstats::{CMsgClientGetUserStats, CMsgClientGetUserStatsResponse};
use steam_vent_proto::steammessages_player_steamclient::CPlayer_GetGameAchievements_Request;

#[derive(Debug, Clone, Default)]
pub struct GameAchievement {
    /// The name inside the game ("ACH_WIN_ONE_GAME").
    pub api_name: String,
    pub name: String,
    pub description: String,
    /// Not to be shown before it is unlocked.
    pub hidden: bool,
    pub icon_unlocked: String,
    pub icon_locked: String,
    /// How many of all players have it, in percent.
    pub global_percent: f32,
    pub unlocked: bool,
    pub unlock_time: Option<u32>,
}

fn icon_url(app: u32, icon: &str) -> String {
    if icon.is_empty() || icon.starts_with("https://") {
        icon.to_string()
    } else {
        format!("https://shared.steamstatic.com/community_assets/images/apps/{app}/{icon}")
    }
}

/// Where the time of each achievement is: the number of the block and the place in it. Names are in
/// lower case, because they differ by it between the two answers.
fn places(schema: &[u8]) -> HashMap<String, (u32, usize)> {
    let mut out = HashMap::new();
    let Ok(tree) = crate::core::kv::parse(schema) else { return out };
    let root = tree.value();
    let inside = || root.as_obj().and_then(|o| o.values().find_map(|v| v.get("stats")));
    let stats = root.get("stats").or_else(inside).and_then(|v| v.as_obj());
    for (block, stat) in stats.into_iter().flat_map(|s| s.iter()) {
        // Other numbers of the game have no "bits".
        let bits = stat.get("bits").and_then(|v| v.as_obj());
        for (bit, achievement) in bits.into_iter().flat_map(|b| b.iter()) {
            if let (Ok(block), Ok(bit), Some(name)) = (block.parse(), bit.parse(), achievement.get("name").and_then(|v| v.as_str())) {
                out.insert(name.to_ascii_lowercase(), (block, bit));
            }
        }
    }
    out
}

impl SteamClient {
    /// The achievements of a game with the times `steam_id` got them. Someone who never played or
    /// hides it has none unlocked.
    pub async fn fetch_achievements(&self, app: u32, language: &str, steam_id: u64) -> Result<Vec<GameAchievement>> {
        let connection = self.require_connection()?;
        let mut all = CPlayer_GetGameAchievements_Request::new();
        all.set_appid(app);
        all.set_language(language.to_string());
        let mut got = CMsgClientGetUserStats::new();
        got.set_game_id(u64::from(app));
        got.set_steam_id_for_user(steam_id);
        let (all, got) = tokio::join!(connection.service_method(all), connection.job::<_, CMsgClientGetUserStatsResponse>(got));
        let all = all.context("Steam did not list the achievements")?;
        let got = got.context("Steam did not tell what is unlocked")?;

        let places = places(got.schema());
        let times: HashMap<u32, &Vec<u32>> = got.achievement_blocks.iter().map(|b| (b.achievement_id(), &b.unlock_time)).collect();
        let time_of = |name: &str| {
            let (block, bit) = places.get(&name.to_ascii_lowercase())?;
            times.get(block)?.get(*bit).copied().filter(|&t| t > 0)
        };
        let achievement = |a: &steam_vent_proto::steammessages_player_steamclient::cplayer_get_game_achievements_response::Achievement| {
            let unlock_time = time_of(a.internal_name());
            GameAchievement {
                api_name: a.internal_name().to_string(),
                name: a.localized_name().to_string(),
                description: a.localized_desc().to_string(),
                hidden: a.hidden(),
                icon_unlocked: icon_url(app, a.icon()),
                icon_locked: icon_url(app, a.icon_gray()),
                global_percent: a.player_percent_unlocked().parse().unwrap_or(0.0),
                unlocked: unlock_time.is_some(),
                unlock_time,
            }
        };
        Ok(all.achievements.iter().map(achievement).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_of_achievements() {
        let schema = br#""440" { "stats" { "1" { "type" "4" "bits" { "0" { "name" "ACH_A" } "31" { "name" "Ach_B" } } } "2" { "name" "kills" } } }"#;
        assert_eq!(places(schema), HashMap::from([("ach_a".into(), (1, 0)), ("ach_b".into(), (1, 31))]));
        assert!(places(b"").is_empty() && places(b"\x00\x00\x00\x00").is_empty());
    }

    #[test]
    fn icons() {
        assert_eq!(icon_url(440, "a.jpg"), "https://shared.steamstatic.com/community_assets/images/apps/440/a.jpg");
        assert_eq!((icon_url(440, ""), icon_url(440, "https://x/i.png")), (String::new(), "https://x/i.png".into()));
    }
}
