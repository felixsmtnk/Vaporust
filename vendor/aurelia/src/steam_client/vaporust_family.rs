//! vaporust: which games of the Steam Family are being played right now (idea: SteamInRust 0.24.1).
//! A shared game has as many copies as there are owners in the family; when others play all of them,
//! Steam does not let one more person in.

use super::*;
use std::collections::HashMap;
use steam_vent_proto::steammessages_familygroups_steamclient::{
    CFamilyGroupsClient_NotifyRunningApps_Notification, CFamilyGroups_GetFamilyGroupForUser_Request, CFamilyGroups_GetFamilyGroupForUser_Response,
    CFamilyGroups_GetFamilyGroup_Request, CFamilyGroups_GetFamilyGroup_Response, CFamilyGroups_GetSharedLibraryApps_Request,
    CFamilyGroups_GetSharedLibraryApps_Response,
};

/// SteamID64 of family members by game: the owners of its copies, or those who play it now.
pub type FamilyApps = HashMap<u32, Vec<u64>>;

impl SteamClient {
    /// The owners of the shared games and a stream of who plays what (Steam sends the whole list on
    /// every change, the first one in answer to our request). None - the account is not in a family.
    pub async fn family_running(&self) -> Result<Option<(FamilyApps, impl tokio_stream::Stream<Item = FamilyApps> + 'static + use<>)>> {
        use tokio_stream::StreamExt;
        let connection = self.require_connection_owned()?;
        let me = u64::from(connection.steam_id());
        let mut req = CFamilyGroups_GetFamilyGroupForUser_Request::new();
        req.set_steamid(me);
        let group: CFamilyGroups_GetFamilyGroupForUser_Response = connection.service_method(req).await.context("FamilyGroups.GetFamilyGroupForUser")?;
        let id = group.family_groupid();
        if id == 0 {
            return Ok(None);
        }
        let mut req = CFamilyGroups_GetSharedLibraryApps_Request::new();
        req.set_family_groupid(id);
        req.set_steamid(me);
        req.set_include_own(false);
        req.set_include_excluded(false);
        req.set_include_non_games(false);
        req.set_max_apps(10_000);
        let apps: CFamilyGroups_GetSharedLibraryApps_Response = connection.service_method(req).await.context("FamilyGroups.GetSharedLibraryApps")?;
        let owners = apps.apps.iter().map(|a| (a.appid(), a.owner_steamids.clone())).collect();
        // Listen first, then ask: the answer comes as a notification.
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        let listener = connection.clone();
        tokio::spawn(async move {
            let mut events = std::pin::pin!(listener.on_notification::<CFamilyGroupsClient_NotifyRunningApps_Notification>());
            loop {
                let n = tokio::select! {
                    _ = tx.closed() => break,
                    n = events.next() => n,
                };
                let Some(n) = n else { break };
                let Ok(n) = n else { continue }; // missed notifications - keep listening
                if n.family_groupid() != id {
                    continue;
                }
                let now: FamilyApps = n
                    .running_apps
                    .iter()
                    .map(|a| (a.appid(), a.playing_members.iter().map(|m| m.member_steamid()).collect::<Vec<_>>()))
                    .filter(|(_, m)| !m.is_empty())
                    .collect();
                if tx.send(now).is_err() {
                    break;
                }
            }
        });
        tokio::task::yield_now().await;
        let mut req = CFamilyGroups_GetFamilyGroup_Request::new();
        req.set_family_groupid(id);
        req.set_send_running_apps(true);
        let _: CFamilyGroups_GetFamilyGroup_Response = connection.service_method(req).await.context("FamilyGroups.GetFamilyGroup")?;
        Ok(Some((owners, tokio_stream::wrappers::UnboundedReceiverStream::new(rx))))
    }
}
