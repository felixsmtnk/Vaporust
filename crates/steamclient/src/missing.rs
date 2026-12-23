//! What Vaporust does not give to games: lobbies, the Workshop, items, leaderboards, game servers,
//! controllers through Steam.
//!
//! "No" has to be said in full. A game that starts a call waits for its answer, some of them for ever:
//! the call is answered at once, with a failure.

use crate::account::{TICKET_CHECKED, one, ticket_verdict, yes};
use crate::game::{self, Bytes, FAIL, NO_CONNECTION, game, give};
use crate::layout::{Fp, This};
use std::collections::HashSet;
use std::sync::Mutex;
use std::sync::atomic::{AtomicI32, AtomicUsize, Ordering};

/// No place for it in the answer.
const NO: usize = usize::MAX;

/// A call that fails at once. The answer has `SIZE` bytes, the EResult at `RESULT`, the first argument
/// of the call (a file, a player, a leaderboard) at `ABOUT`.
extern "C" fn fails<const CALLBACK: i32, const SIZE: usize, const RESULT: usize, const ABOUT: usize>(_: This, about: u64) -> u64 {
    game().answered(CALLBACK, failure::<SIZE, RESULT, ABOUT>(about))
}

/// The same for the server's side.
extern "C" fn server_fails<const CALLBACK: i32, const SIZE: usize, const RESULT: usize, const ABOUT: usize>(_: This, about: u64) -> u64 {
    game().answered_server(CALLBACK, failure::<SIZE, RESULT, ABOUT>(about))
}

fn failure<const SIZE: usize, const RESULT: usize, const ABOUT: usize>(about: u64) -> Vec<u8> {
    let b = Bytes::new(SIZE);
    let b = if RESULT == NO { b } else { b.i32(RESULT, FAIL) };
    if ABOUT == NO { b.done() } else { b.u64(ABOUT, about).done() }
}

pub fn find(interface: &str, name: &str) -> Option<Fp> {
    match interface {
        "ISteamUser" => crate::methods!(name, {
            "RequestEncryptedAppTicket" => fails::<154, 4, 0, NO>,
            "RequestStoreAuthURL" => fails::<165, 512, NO, NO>,
            "GetMarketEligibility" => fails::<166, 24, NO, NO>,
            "GetDurationControl" => fails::<167, 32, 0, NO>,
        }),
        "ISteamFriends" => crate::methods!(name, {
            "RequestClanOfficerList" => fails::<335, 16, NO, 0>,
            "JoinClanChatRoom" => join_chat,
            "DownloadClanActivityCounts" => fails::<341, 1, NO, NO>,
            "GetFollowerCount" => fails::<344, 24, 0, 8>,
            "IsFollowing" => fails::<345, 24, 0, 8>,
            "EnumerateFollowingList" => fails::<346, 416, 0, NO>,
            "SetPersonaName" => fails::<347, 8, 4, NO>,
            "RequestEquippedProfileItems" => fails::<351, 24, 0, 8>,
        }),
        "ISteamUserStats" => crate::methods!(name, {
            "FindOrCreateLeaderboard" | "FindLeaderboard" => fails::<1104, 16, NO, NO>,
            "DownloadLeaderboardEntries" | "DownloadLeaderboardEntriesForUsers" => fails::<1105, 24, NO, 0>,
            "UploadLeaderboardScore" => fails::<1106, 32, NO, 8>,
            "AttachLeaderboardUGC" => fails::<1111, 16, 8, 0>,
            "RequestGlobalStats" => fails::<1112, 16, 8, NO>,
        }),
        "ISteamMatchmaking" => crate::methods!(name, {
            "RequestLobbyList" => fails::<510, 4, NO, NO>,
            "CreateLobby" => fails::<513, 16, 0, NO>,
            "JoinLobby" => join_lobby,
        }),
        "ISteamMatchmakingServers" => crate::methods!(name, {
            "RequestInternetServerList" | "RequestFriendsServerList" | "RequestFavoritesServerList" | "RequestHistoryServerList" | "RequestSpectatorServerList" => no_servers,
            "RequestLANServerList" => no_lan_servers,
            "ReleaseRequest" | "CancelQuery" => forget_list,
            "PingServer" | "PlayerDetails" | "ServerRules" => no_server,
            "CancelServerQuery" => forget_query,
        }),
        "ISteamParties" => crate::methods!(name, {
            "JoinParty" => fails::<5301, 280, 0, 8>,
            "CreateBeacon" => fails::<5302, 16, 0, NO>,
            "ChangeNumOpenSlots" => fails::<5304, 4, 0, NO>,
        }),
        "ISteamHTMLSurface" => crate::methods!(name, {
            "CreateBrowser" => fails::<4501, 4, NO, NO>,
        }),
        "ISteamRemoteStorage" => crate::methods!(name, {
            "FileShare" => fails::<1307, 280, 0, NO>,
            "EnumerateUserPublishedFiles" => fails::<1312, 416, 0, NO>,
            "SubscribePublishedFile" => fails::<1313, 16, 0, 8>,
            "EnumerateUserSubscribedFiles" => fails::<1314, 616, 0, NO>,
            "UnsubscribePublishedFile" => fails::<1315, 16, 0, 8>,
            "UGCDownload" | "UGCDownloadToLocation" => fails::<1317, 296, 0, 8>,
        }),
        "ISteamUGC" => crate::methods!(name, {
            "CreateQueryUserUGCRequest" | "CreateQueryAllUGCRequest" | "CreateQueryAllUGCRequestPage" | "CreateQueryAllUGCRequestCursor" | "CreateQueryUGCDetailsRequest" => query,
            "SendQueryUGCRequest" => fails::<3401, 280, 8, 0>,
            "ReleaseQueryUGCRequest" | "AddRequiredTag" | "AddRequiredTagGroup" | "AddExcludedTag" | "AddRequiredKeyValueTag" => yes,
            "SetReturnOnlyIDs" | "SetReturnKeyValueTags" | "SetReturnLongDescription" | "SetReturnMetadata" | "SetReturnChildren" | "SetReturnAdditionalPreviews" | "SetReturnTotalOnly"
                | "SetReturnPlaytimeStats" | "SetLanguage" | "SetAllowCachedResponse" | "SetAdminQuery" | "SetCloudFileNameFilter" | "SetMatchAnyTag" | "SetSearchText" | "SetRankedByTrendDays"
                | "SetTimeCreatedDateRange" | "SetTimeUpdatedDateRange" => yes,
            "StartItemUpdate" => no_update,
            // SteamUGCDetails_t with what new versions have added, and "from the cache".
            "RequestUGCDetails" => fails::<3402, 9792, 8, 0>,
            "CreateItem" => fails::<3403, 24, 0, NO>,
            "SubmitItemUpdate" => fails::<3404, 16, 0, NO>,
            "AddItemToFavorites" | "RemoveItemFromFavorites" => favorite,
            "SetUserItemVote" => fails::<3408, 16, 8, 0>,
            "GetUserItemVote" => fails::<3409, 16, 8, 0>,
            "StartPlaytimeTracking" => fails::<3410, 4, 0, NO>,
            "StopPlaytimeTracking" | "StopPlaytimeTrackingForAllItems" => fails::<3411, 4, 0, NO>,
            "SubscribeItem" => fails::<1313, 16, 0, 8>,
            "UnsubscribeItem" => fails::<1315, 16, 0, 8>,
            "AddDependency" => fails::<3412, 24, 0, 8>,
            "RemoveDependency" => fails::<3413, 24, 0, 8>,
            "AddAppDependency" => fails::<3414, 24, 0, 8>,
            "RemoveAppDependency" => fails::<3415, 24, 0, 8>,
            "GetAppDependencies" => fails::<3416, 152, 0, 8>,
            "DeleteItem" => fails::<3417, 16, 0, 8>,
            "GetWorkshopEULAStatus" => fails::<3420, 20, 0, NO>,
        }),
        "ISteamInventory" => crate::methods!(name, {
            "GetAllItems" | "GetItemsByID" | "GenerateItems" | "GrantPromoItems" | "AddPromoItem" | "AddPromoItems" | "ConsumeItem" | "ExchangeItems" | "TransferItemQuantity" | "TriggerItemDrop" => no_items,
            "GetResultStatus" => items_status,
            "RequestEligiblePromoItemDefinitionsIDs" => fails::<4703, 24, 0, 8>,
            "StartPurchase" => fails::<4704, 24, 0, NO>,
            "RequestPrices" => fails::<4705, 8, 0, NO>,
        }),
        "ISteamGameServer" => crate::methods!(name, {
            "InitGameServer" => yes,
            "LogOn" | "LogOnAnonymous" => server_log_on,
            "BeginAuthSession" => server_begin_auth,
            "UserHasLicenseForApp" => license_unknown,
            "GetServerReputation" => server_fails::<209, 40, 0, NO>,
            "AssociateWithClan" => server_fails::<210, 4, 0, NO>,
            "ComputeNewPlayerCompatibility" => server_fails::<211, 24, 0, 16>,
        }),
        "ISteamGameServerStats" => crate::methods!(name, {
            "RequestUserStats" => server_fails::<1800, 16, 0, 8>,
            "StoreUserStats" => server_fails::<1801, 16, 0, 8>,
        }),
        // No controllers through Steam: the game reads them itself.
        "ISteamInput" | "ISteamController" => crate::methods!(name, {
            "Init" | "Shutdown" => one,
        }),
        _ => None,
    }
}

/// k_EChatRoomEnterResponseError.
const NOT_LET_IN: i32 = 5;

extern "C" fn join_lobby(_: This, lobby: u64) -> u64 {
    game().answered(504, Bytes::new(24).u64(0, lobby).i32(16, NOT_LET_IN).done())
}

extern "C" fn join_chat(_: This, clan: u64) -> u64 {
    game().answered(342, Bytes::new(16).u64(0, clan).i32(8, NOT_LET_IN).done())
}

// ---------- The Workshop, items ----------

/// Any number but "none" (all ones): the question fails when it is sent.
extern "C" fn query(_: This) -> u64 {
    1
}

extern "C" fn no_update(_: This) -> u64 {
    u64::MAX
}

extern "C" fn favorite(_: This, _app: u32, file: u64) -> u64 {
    game().answered(3407, Bytes::new(16).u64(0, file).i32(8, FAIL).done())
}

const ITEMS_READY: i32 = 4700;

extern "C" fn no_items(_: This, to: *mut i32) -> bool {
    static N: AtomicI32 = AtomicI32::new(1);
    let n = N.fetch_add(1, Ordering::Relaxed);
    give(to, n);
    game().post(ITEMS_READY, Bytes::new(8).i32(0, n).i32(4, FAIL).done());
    true
}

extern "C" fn items_status(_: This, _result: i32) -> i32 {
    FAIL
}

// ---------- A server in the game ----------

/// The game hears that its server is not on Steam's list; playing alone works without.
extern "C" fn server_log_on(_: This) {
    game().post_server(102, Bytes::new(8).i32(0, NO_CONNECTION).done());
}

extern "C" fn server_begin_auth(_: This, _ticket: *const u8, _len: i32, user: u64) -> i32 {
    game().post_server(TICKET_CHECKED, ticket_verdict(user));
    0
}

extern "C" fn license_unknown(_: This) -> i32 {
    2
}

// ---------- The list of servers ----------

/// Lists and questions the game still waits for: it may free its object right after cancelling.
static WAITING: Mutex<Option<HashSet<usize>>> = Mutex::new(None);

fn waiting<R>(f: impl FnOnce(&mut HashSet<usize>) -> R) -> R {
    f(WAITING.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_default())
}

/// Calls a method of the game's object by its place, unless it was cancelled.
fn answer_object(object: usize, call: impl FnOnce(usize, *const usize) + Send + 'static) -> usize {
    static N: AtomicUsize = AtomicUsize::new(1);
    if object == 0 {
        return 0;
    }
    let n = N.fetch_add(1, Ordering::Relaxed);
    waiting(|w| w.insert(n));
    game::on_game_thread(move || {
        if waiting(|w| w.remove(&n)) {
            // Its first field is the list of methods.
            call(n, unsafe { *(object as *const *const usize) });
        }
    });
    n
}

fn empty_list(object: usize) -> usize {
    /// eNoServersListedOnMasterServer.
    const NONE_LISTED: i32 = 2;
    answer_object(object, move |list, methods| {
        // RefreshComplete is the third one.
        let done: extern "C" fn(usize, usize, i32) = unsafe { std::mem::transmute(*methods.add(2)) };
        done(object, list, NONE_LISTED);
    })
}

extern "C" fn no_servers(_: This, _app: u32, _filters: usize, _n: u32, object: usize) -> usize {
    empty_list(object)
}

extern "C" fn no_lan_servers(_: This, _app: u32, object: usize) -> usize {
    empty_list(object)
}

extern "C" fn no_server(_: This, _ip: u32, _port: u16, object: usize) -> i32 {
    answer_object(object, move |_, methods| {
        // The second one is "failed to respond" in all three.
        let failed: extern "C" fn(usize) = unsafe { std::mem::transmute(*methods.add(1)) };
        failed(object);
    }) as i32
}

extern "C" fn forget_list(_: This, list: usize) {
    waiting(|w| w.remove(&list));
}

extern "C" fn forget_query(_: This, query: i32) {
    waiting(|w| w.remove(&(query as usize)));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::tests::{alone, i32_at, mail, u64_at};
    use std::ptr::null_mut;

    #[test]
    fn a_failure_says_what_failed() {
        let _one = alone();
        mail();
        let call = fails::<1313, 16, 0, 8>(null_mut(), 77);
        let d = game().collect(call, 1313).unwrap();
        assert_eq!((i32_at(&d, 0), u64_at(&d, 8)), (FAIL, 77));
        let call = favorite(null_mut(), 480, 78);
        assert_eq!(u64_at(&game().collect(call, 3407).unwrap(), 0), 78);
        let mut result = 0;
        assert!(no_items(null_mut(), &mut result) && result > 0);
        let last = mail().pop().unwrap();
        assert_eq!((last.0, i32_at(&last.1, 0), i32_at(&last.1, 4)), (ITEMS_READY, result, FAIL));
    }

    static HEARD: AtomicI32 = AtomicI32::new(0);

    extern "C" fn heard(_this: usize, _list: usize, response: i32) {
        HEARD.fetch_add(response, Ordering::Relaxed);
    }

    #[test]
    fn a_cancelled_list_is_not_answered() {
        let _one = alone();
        let methods = [0, 0, heard as extern "C" fn(usize, usize, i32) as usize];
        let object = &raw const methods;
        let at = &raw const object as usize;
        no_servers(null_mut(), 480, 0, 0, at);
        let cancelled = no_lan_servers(null_mut(), 480, at);
        forget_list(null_mut(), cancelled);
        assert_eq!(HEARD.load(Ordering::Relaxed), 0, "only on the thread of the game");
        game::run_tasks();
        assert_eq!(HEARD.load(Ordering::Relaxed), 2);
        assert_eq!(no_servers(null_mut(), 480, 0, 0, 0), 0);
    }
}
