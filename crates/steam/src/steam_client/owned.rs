//! The games of the account and of its Steam Family.

use super::*;
use crate::core::models::OwnedGame;
use steam_vent_proto::steammessages_familygroups_steamclient::{
    CFamilyGroupsClient_NotifyRunningApps_Notification, CFamilyGroups_GetFamilyGroupForUser_Request,
    CFamilyGroups_GetFamilyGroup_Request, CFamilyGroups_GetSharedLibraryApps_Request,
    CFamilyGroups_GetSharedLibraryApps_Response,
};
use steam_vent_proto::steammessages_player_steamclient::CPlayer_GetOwnedGames_Request;
use tokio_stream::{Stream, StreamExt};

/// A game someone of the family shares.
#[derive(Debug, Clone)]
pub struct SharedApp {
    pub app_id: u32,
    pub name: String,
    /// SteamID64 of the first owner, if Steam names one.
    pub owner_steamid: Option<u64>,
    pub last_played: Option<u32>,
}

/// SteamID64 of family members by game: the owners of its copies, or those who play it now.
pub type FamilyApps = HashMap<u32, Vec<u64>>;

fn name_or_number(name: &str, app: u32) -> String {
    if name.is_empty() { format!("App {app}") } else { name.to_string() }
}

fn owned_request(steam_id: u64, with_names: bool) -> CPlayer_GetOwnedGames_Request {
    let mut request = CPlayer_GetOwnedGames_Request::new();
    request.set_steamid(steam_id);
    request.set_include_appinfo(with_names);
    request.set_include_played_free_games(true);
    // Free games taken but never played.
    request.set_include_free_sub(true);
    request.set_skip_unvetted_apps(false);
    request
}

impl SteamClient {
    /// The games of the account with the time played.
    pub async fn fetch_owned_games(&self) -> Result<Vec<OwnedGame>> {
        let connection = self.require_connection()?;
        let me = u64::from(connection.steam_id());
        // With names Steam leaves some games out, so it is asked without them too.
        let (named, all) = tokio::join!(connection.service_method(owned_request(me, true)), connection.service_method(owned_request(me, false)));
        let mut games = named.context("Steam did not list the games")?.games;
        match all {
            Ok(all) => {
                let known: HashSet<i32> = games.iter().map(|g| g.appid()).collect();
                games.extend(all.games.into_iter().filter(|g| !known.contains(&g.appid())));
            }
            Err(e) => tracing::warn!("some games may be missing: {e}"),
        }
        let game = |g: &steam_vent_proto::steammessages_player_steamclient::cplayer_get_owned_games_response::Game| OwnedGame {
            app_id: g.appid() as u32,
            name: name_or_number(g.name(), g.appid() as u32),
            playtime_forever_minutes: g.playtime_forever().max(0) as u32,
            last_played: Some(g.rtime_last_played()).filter(|&t| t != 0),
        };
        Ok(games.iter().map(game).collect())
    }

    /// The number of the family of the account.
    async fn family(&self) -> Result<Option<u64>> {
        let connection = self.require_connection()?;
        let mut request = CFamilyGroups_GetFamilyGroupForUser_Request::new();
        request.set_steamid(u64::from(connection.steam_id()));
        let answer = connection.service_method(request).await.context("Steam did not tell about the family")?;
        Ok(Some(answer.family_groupid()).filter(|&id| id != 0))
    }

    /// What the others of the family share.
    async fn shared_with_me(&self, family: u64) -> Result<CFamilyGroups_GetSharedLibraryApps_Response> {
        let connection = self.require_connection()?;
        let mut request = CFamilyGroups_GetSharedLibraryApps_Request::new();
        request.set_family_groupid(family);
        request.set_steamid(u64::from(connection.steam_id()));
        request.set_include_own(false);
        request.set_include_excluded(false);
        request.set_include_non_games(false);
        request.set_max_apps(10_000);
        request.set_language("english".into());
        connection.service_method(request).await.context("Steam did not list the family games")
    }

    /// The games of the family the account can play. None of them if there is no family.
    pub async fn fetch_family_shared_apps(&self) -> Result<Vec<SharedApp>> {
        let Some(family) = self.family().await? else { return Ok(Vec::new()) };
        let shared = self.shared_with_me(family).await?;
        let app = |a: &steam_vent_proto::steammessages_familygroups_steamclient::cfamily_groups_get_shared_library_apps_response::SharedApp| SharedApp {
            app_id: a.appid(),
            name: name_or_number(a.name(), a.appid()),
            owner_steamid: a.owner_steamids.first().copied(),
            last_played: Some(a.rt_last_played()).filter(|&t| t != 0),
        };
        Ok(shared.apps.iter().map(app).collect())
    }

    /// The owners of the family games, and who plays what, again on every change: a game has as many
    /// copies as owners, and when all are taken Steam lets nobody else in. None without a family.
    pub async fn family_running(&self) -> Result<Option<(FamilyApps, impl Stream<Item = FamilyApps> + 'static + use<>)>> {
        let Some(family) = self.family().await? else { return Ok(None) };
        let owners = self.shared_with_me(family).await?.apps.iter().map(|a| (a.appid(), a.owner_steamids.clone())).collect();

        let (to, from) = tokio::sync::mpsc::unbounded_channel();
        let (ready, listening) = tokio::sync::oneshot::channel();
        let listener = self.require_connection_owned()?;
        tokio::spawn(async move {
            let mut news = std::pin::pin!(listener.on_notification::<CFamilyGroupsClient_NotifyRunningApps_Notification>());
            let _ = ready.send(());
            loop {
                let n = tokio::select! {
                    _ = to.closed() => return,
                    n = news.next() => n,
                };
                let Some(n) = n else { return };
                let Some(n) = n.ok().filter(|n| n.family_groupid() == family) else { continue };
                let players = |a: &steam_vent_proto::steammessages_familygroups_steamclient::cfamily_groups_client_notify_running_apps_notification::RunningApp| {
                    (a.appid(), a.playing_members.iter().map(|m| m.member_steamid()).collect::<Vec<_>>())
                };
                let _ = to.send(n.running_apps.iter().map(players).filter(|(_, who)| !who.is_empty()).collect());
            }
        });
        // The first list comes the same way as the others: somebody has to listen already.
        let _ = listening.await;
        let mut request = CFamilyGroups_GetFamilyGroup_Request::new();
        request.set_family_groupid(family);
        request.set_send_running_apps(true);
        self.require_connection()?.service_method(request).await.context("Steam did not tell who plays")?;
        Ok(Some((owners, tokio_stream::wrappers::UnboundedReceiverStream::new(from))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn free_and_unvetted_games_are_asked_for() {
        let request = owned_request(5, true);
        assert!(request.include_appinfo() && request.include_played_free_games() && request.include_free_sub() && !request.skip_unvetted_apps());
        assert_eq!((name_or_number("", 7), name_or_number("Game", 7)), ("App 7".into(), "Game".into()));
    }
}
