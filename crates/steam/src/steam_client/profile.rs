//! People: their profile and what they decorated it with.

use super::*;
use steam_vent_proto::steammessages_clientserver_friends::{
    CMsgClientFriendProfileInfo, CMsgClientFriendProfileInfoResponse, CMsgClientPersonaState, cmsg_client_persona_state,
};
use steam_vent_proto::steammessages_player_steamclient::{
    CPlayer_GetPlayerLinkDetails_Request, CPlayer_GetProfileItemsEquipped_Request,
    cplayer_get_player_link_details_response::PlayerLinkDetails as LinkDetails,
};
use tokio_stream::StreamExt;

/// How long to wait for the status of a person, and when to ask once more.
const STATUS_WAIT: Duration = Duration::from_secs(6);
const STATUS_AGAIN: Duration = Duration::from_secs(3);

#[derive(Debug, Clone, Default)]
pub struct UserProfile {
    pub steam_id: u64,
    pub persona_name: Option<String>,
    pub profile_url: String,
    pub avatar_url: Option<String>,
    pub is_public: bool,
    /// Has not bought anything yet: Steam does not let such accounts do everything.
    pub is_limited: bool,
    pub created: Option<u64>,
    pub real_name: Option<String>,
    pub location: Option<String>,
    pub summary: Option<String>,
    /// 0 offline ... 6 looking to play.
    pub persona_state: Option<u32>,
    pub game_app_id: Option<u32>,
    pub game_name: Option<String>,
}

/// Addresses of what a person wears.
#[derive(Debug, Clone, Default)]
pub struct ProfileItems {
    pub avatar_frame: Option<String>,
    pub animated_avatar: Option<String>,
    /// The moving picture behind the small profile, and the same standing still.
    pub mini_background: Option<String>,
    pub mini_background_still: Option<String>,
}

fn text(s: &str) -> Option<String> {
    Some(s.trim()).filter(|s| !s.is_empty()).map(str::to_string)
}

fn avatar_url(hash: &[u8]) -> Option<String> {
    friends::avatar_hex(hash).map(|hash| format!("https://avatars.fastly.steamstatic.com/{hash}_full.jpg"))
}

/// The end of the address a person chose, or the whole address.
fn profile_url(chosen: &str, steam_id: u64) -> String {
    match chosen.trim() {
        "" => format!("https://steamcommunity.com/profiles/{steam_id}"),
        whole if whole.starts_with("https://") => whole.to_string(),
        end => format!("https://steamcommunity.com/id/{end}"),
    }
}

impl SteamClient {
    /// The names of these people; Steam leaves out those it does not know.
    pub(super) async fn names_of(&self, people: Vec<u64>) -> Result<HashMap<u64, String>> {
        let mut names = HashMap::new();
        for some in people.chunks(100) {
            let mut request = CPlayer_GetPlayerLinkDetails_Request::new();
            request.steamids = some.to_vec();
            let answer = self.require_connection()?.service_method(request).await.context("Steam did not tell the names")?;
            names.extend(answer.accounts.iter().filter_map(|a| {
                let public = a.public_data.as_ref()?;
                Some((public.steamid(), text(public.persona_name())?))
            }));
        }
        Ok(names)
    }

    pub async fn profile_items_equipped(&self, steam_id: u64) -> Result<ProfileItems> {
        let mut request = CPlayer_GetProfileItemsEquipped_Request::new();
        request.set_steamid(steam_id);
        let worn = self.require_connection()?.service_method(request).await.context("Steam did not show the profile items")?;
        let url = |path: &str| (!path.is_empty()).then(|| format!("https://shared.fastly.steamstatic.com/community_assets/images/{path}"));
        Ok(ProfileItems {
            avatar_frame: url(worn.avatar_frame.image_small()),
            animated_avatar: url(worn.animated_avatar.image_small()),
            mini_background: url(worn.mini_profile_background.movie_mp4()),
            mini_background_still: url(worn.mini_profile_background.image_large()),
        })
    }

    /// Everything Steam tells about a person, put together from three answers.
    pub async fn user_profile(&self, steam_id: u64) -> Result<UserProfile> {
        let connection = self.require_connection()?;
        let mut links = CPlayer_GetPlayerLinkDetails_Request::new();
        links.steamids.push(steam_id);
        let mut about = CMsgClientFriendProfileInfo::new();
        about.set_steamid_friend(steam_id);
        let about = tokio::time::timeout(Duration::from_secs(10), connection.job::<_, CMsgClientFriendProfileInfoResponse>(about));
        let (links, about, status) = tokio::join!(connection.service_method(links), about, self.status_of(steam_id));

        let about = about.ok().and_then(|a| a.ok()).filter(|a| a.eresult() == 1);
        let links = match links {
            Ok(mut links) => links.accounts.pop().unwrap_or_default(),
            Err(e) if about.is_none() && status.is_none() => return Err(e).context("Steam did not show the profile"),
            Err(_) => Default::default(),
        };
        let mut profile = UserProfile::new(steam_id, &links, about.as_ref(), status.as_ref());
        if self.steam_id() == Some(steam_id)
            && let Some(own) = self.announced_status()
        {
            profile.persona_state = Some(own);
        }
        Ok(profile)
    }

    /// The status of a person by its own message. Steam does not always answer.
    async fn status_of(&self, steam_id: u64) -> Option<cmsg_client_persona_state::Friend> {
        let connection = self.require_connection().ok()?;
        let mut answers = connection.on::<CMsgClientPersonaState>();
        let end = tokio::time::Instant::now() + STATUS_WAIT;
        let mut ask = tokio::time::interval(STATUS_AGAIN);
        loop {
            tokio::select! {
                _ = tokio::time::sleep_until(end) => return None,
                _ = ask.tick() => {
                    if !self.ask_status(&[steam_id]).await.ok()? {
                        return None;
                    }
                }
                answer = answers.next() => {
                    if let Ok(answer) = answer?
                        && let Some(person) = answer.friends.into_iter().find(|f| f.friendid() == steam_id)
                    {
                        return Some(person);
                    }
                }
            }
        }
    }
}

impl UserProfile {
    /// From the freshest to the oldest: the status, the page of the profile, the summary.
    fn new(
        steam_id: u64,
        links: &LinkDetails,
        about: Option<&CMsgClientFriendProfileInfoResponse>,
        status: Option<&cmsg_client_persona_state::Friend>,
    ) -> Self {
        let public = links.public_data.get_or_default();
        // Only what friends may see; empty for strangers.
        let private = links.private_data.as_ref();
        let place = about.map(|a| [a.city_name(), a.state_name(), a.country_name()].into_iter().filter_map(text).collect::<Vec<_>>().join(", "));
        let time = |t: u32| Some(u64::from(t)).filter(|&t| t != 0);
        let app = match status.filter(|s| s.has_game_played_app_id()) {
            Some(s) => s.game_played_app_id(),
            None => private.map_or(0, |p| p.game_id() as u32),
        };
        Self {
            steam_id,
            persona_name: status.and_then(|s| text(s.player_name())).or_else(|| text(public.persona_name())),
            profile_url: profile_url(public.profile_url(), steam_id),
            avatar_url: avatar_url(public.sha_digest_avatar()).or_else(|| avatar_url(status?.avatar_hash())),
            // ECommunityVisibilityState: 3 is everyone.
            is_public: public.visibility_state() == 3,
            // EAccountFlags: LimitedUser.
            is_limited: public.account_flags() & 0x1000 != 0,
            created: private.and_then(|p| time(p.time_created())).or_else(|| time(about?.time_created())),
            real_name: about.and_then(|a| text(a.real_name())),
            location: place.filter(|p| !p.is_empty()),
            summary: about.and_then(|a| text(a.summary())),
            persona_state: status.filter(|s| s.has_persona_state()).map(|s| s.persona_state()).or_else(|| private.map(|p| p.persona_state().max(0) as u32)),
            game_app_id: Some(app).filter(|&app| app != 0),
            game_name: status.and_then(|s| text(s.game_name())).or_else(|| text(private?.game_extra_info())).filter(|_| app != 0),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses() {
        assert_eq!(profile_url("", 7), "https://steamcommunity.com/profiles/7");
        assert_eq!(profile_url("me", 7), "https://steamcommunity.com/id/me");
        assert_eq!(profile_url("https://steamcommunity.com/id/me", 7), "https://steamcommunity.com/id/me");
        assert_eq!(avatar_url(&[0; 20]), None);
        assert_eq!(avatar_url(&[1, 255]).unwrap(), "https://avatars.fastly.steamstatic.com/01ff_full.jpg");
    }

    #[test]
    fn fresher_answers_win() {
        let mut links = LinkDetails::new();
        links.public_data.mut_or_insert_default().set_persona_name("Old".into());
        let private = links.private_data.mut_or_insert_default();
        private.set_game_id(5);
        private.set_game_extra_info("Five".into());
        private.set_persona_state(1);
        let p = UserProfile::new(7, &links, None, None);
        assert_eq!((p.persona_name.as_deref(), p.game_app_id, p.game_name.as_deref(), p.persona_state), (Some("Old"), Some(5), Some("Five"), Some(1)));

        let mut status = cmsg_client_persona_state::Friend::new();
        status.set_player_name("New".into());
        status.set_persona_state(0);
        status.set_game_played_app_id(0);
        let mut about = CMsgClientFriendProfileInfoResponse::new();
        about.set_city_name("Kyiv".into());
        about.set_country_name("Ukraine".into());
        let p = UserProfile::new(7, &links, Some(&about), Some(&status));
        assert_eq!((p.persona_name.as_deref(), p.game_app_id, p.game_name, p.persona_state), (Some("New"), None, None, Some(0)));
        assert_eq!(p.location.as_deref(), Some("Kyiv, Ukraine"));
    }
}
