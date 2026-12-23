//! The client itself, the signed-in user, their games and the small helpers: ISteamClient, ISteamUser,
//! ISteamApps, ISteamUtils.

use crate::game::{self, Bytes, NO_CONNECTION, NOT_FOUND, OK, PLAYER, SERVER, game, give, give_text, read_text, session};
use crate::layout::{Fp, This, object};
use std::ffi::{c_char, c_void};
use std::path::{Path, PathBuf};

pub fn find(interface: &str, name: &str) -> Option<Fp> {
    match interface {
        "ISteamClient" => crate::methods!(name, {
            "CreateSteamPipe" => create_pipe,
            "BReleaseSteamPipe" => yes,
            "ConnectToGlobalUser" => connect_global,
            "CreateLocalUser" => create_local,
            "GetISteamUtils" => utils_object,
        })
        .or_else(|| name.starts_with("GetISteam").then_some(any_object as Fp)),
        "ISteamUser" => crate::methods!(name, {
            "GetHSteamUser" => one,
            "BLoggedOn" => signed_in,
            "GetSteamID" => my_id,
            "GetUserDataFolder" => data_folder,
            "GetPlayerSteamLevel" => my_level,
            "UserHasLicenseForApp" => has_license,
            "BIsPhoneVerified" | "BIsTwoFactorEnabled" => yes,
            "GetAuthSessionTicket" => no_ticket,
            "GetAuthTicketForWebApi" => no_web_ticket,
            "BeginAuthSession" => begin_auth,
            "GetAvailableVoice" => no_voice_waiting,
            "GetVoice" => no_voice,
            "DecompressVoice" => no_voice_decoded,
            "GetVoiceOptimalSampleRate" => voice_rate,
        }),
        "ISteamApps" => crate::methods!(name, {
            "BIsSubscribed" => signed_in,
            "GetCurrentGameLanguage" | "GetAvailableGameLanguages" => game_language,
            "BIsSubscribedApp" => owns,
            "BIsDlcInstalled" => has_dlc,
            "GetDLCCount" => dlc_count,
            "BGetDLCDataByIndex" => dlc_data,
            "GetCurrentBetaName" => beta_name,
            "GetAppInstallDir" => install_dir,
            "BIsAppInstalled" => is_this_game,
            "GetAppOwner" => my_id,
            "GetAppBuildId" => build,
            "GetFileDetails" => file_details,
            "SetDlcContext" => yes,
        }),
        "ISteamUtils" => crate::methods!(name, {
            "GetSecondsSinceAppActive" | "GetSecondsSinceComputerActive" => seconds,
            "GetConnectedUniverse" => one,
            "GetServerRealTime" => real_time,
            "GetIPCountry" => country,
            "GetCurrentBatteryPower" => on_mains,
            "GetAppID" => app_id,
            "CheckFileSignature" => file_signature,
            "IsAPICallCompleted" => call_done,
            "GetAPICallFailureReason" => call_failure,
            "GetAPICallResult" => call_result,
            "GetSteamUILanguage" => ui_language,
            "InitFilterText" => yes,
            "FilterText" => filter_text,
        }),
        _ => None,
    }
}

pub extern "C" fn one() -> i32 {
    1
}

pub extern "C" fn yes() -> bool {
    true
}

// ---------- The client ----------

extern "C" fn create_pipe(_: This) -> i32 {
    game().new_pipe()
}

/// The user of the player, 0 - Vaporust does not answer.
pub fn connect_player() -> i32 {
    game().has_player = true;
    if game::connect() { PLAYER } else { 0 }
}

extern "C" fn connect_global(_: This, _pipe: i32) -> i32 {
    connect_player()
}

/// EAccountType: a server with a login of its own, and one without.
const SERVER_ACCOUNTS: [i32; 2] = [3, 4];

/// A server in the game takes a user and a pipe of its own.
pub fn local_user(pipe: *mut i32, kind: i32) -> i32 {
    if !SERVER_ACCOUNTS.contains(&kind) {
        give(pipe, 1);
        return PLAYER;
    }
    let given = if pipe.is_null() { 0 } else { unsafe { pipe.read_unaligned() } };
    give(pipe, game().server_pipe(given));
    SERVER
}

extern "C" fn create_local(_: This, pipe: *mut i32, kind: i32) -> i32 {
    local_user(pipe, kind)
}

extern "C" fn any_object(_: This, _user: i32, _pipe: i32, version: *const c_char) -> *mut c_void {
    object(version)
}

extern "C" fn utils_object(_: This, _pipe: i32, version: *const c_char) -> *mut c_void {
    object(version)
}

// ---------- The user ----------

extern "C" fn signed_in(_: This) -> bool {
    game().session.is_some()
}

extern "C" fn my_id(_: This, to: *mut u64) -> *mut u64 {
    give(to, game().me());
    to
}

extern "C" fn my_level(_: This) -> i32 {
    session(|s| s.level as i32)
}

/// `<Steam>\userdata\<account>\<app>`.
pub fn user_folder(app: u32) -> Option<PathBuf> {
    session(|s| (!s.steam_root.is_empty()).then(|| Path::new(&s.steam_root).join("userdata").join((s.steam_id as u32).to_string()).join(app.to_string())))
}

extern "C" fn data_folder(_: This, to: *mut c_char, room: i32) -> bool {
    let app = game().app();
    let Some(dir) = user_folder(app).map(|d| d.join("local")) else { return false };
    let text = dir.to_string_lossy();
    // A cut path would point somewhere else.
    if text.len() >= room.max(0) as usize || std::fs::create_dir_all(&dir).is_err() {
        return false;
    }
    give_text(to, room as usize, &text) > 0
}

/// EUserHasLicenseForAppResult: 0 yes, 1 no, 2 unknown.
extern "C" fn has_license(_: This, user: u64, app: u32) -> i32 {
    let mine = user == game().me();
    if !mine {
        return 2;
    }
    !owns(std::ptr::null_mut(), app) as i32
}

/// Vaporust gives no tickets for other servers: 0 is "no ticket".
extern "C" fn no_ticket(_: This, _to: *mut u8, _room: i32, len: *mut u32) -> u32 {
    give(len, 0);
    0
}

const WEB_TICKET: i32 = 168;

extern "C" fn no_web_ticket(_: This, _identity: *const c_char) -> u32 {
    let ticket = 1;
    game().post(WEB_TICKET, Bytes::new(2572).u32(0, ticket).i32(4, NO_CONNECTION).done());
    ticket
}

pub const TICKET_CHECKED: i32 = 143;

/// "Not connected to Steam" for the ticket of another player.
pub fn ticket_verdict(user: u64) -> Vec<u8> {
    Bytes::new(24).u64(0, user).i32(8, 1).u64(16, user).done()
}

extern "C" fn begin_auth(_: This, _ticket: *const u8, _len: i32, user: u64) -> i32 {
    game().post(TICKET_CHECKED, ticket_verdict(user));
    0
}

/// EVoiceResult: nothing is recorded, no such codec. Zero would mean "here it is".
const NOT_RECORDING: i32 = 2;
const NO_CODEC: i32 = 6;

extern "C" fn no_voice_waiting(_: This, len: *mut u32) -> i32 {
    give(len, 0);
    NOT_RECORDING
}

extern "C" fn no_voice(_: This, _packed: bool, _to: *mut u8, _room: u32, len: *mut u32) -> i32 {
    give(len, 0);
    NOT_RECORDING
}

extern "C" fn no_voice_decoded(_: This, _from: *const u8, _size: u32, _to: *mut u8, _room: u32, len: *mut u32) -> i32 {
    give(len, 0);
    NO_CODEC
}

extern "C" fn voice_rate(_: This) -> u32 {
    24_000
}

// ---------- The games ----------

extern "C" fn game_language(_: This) -> *const c_char {
    language(session(|s| s.game_language.clone()))
}

extern "C" fn ui_language(_: This) -> *const c_char {
    language(session(|s| s.ui_language.clone()))
}

fn language(l: String) -> *const c_char {
    game().text(if l.is_empty() { "english" } else { &l })
}

extern "C" fn owns(_: This, app: u32) -> bool {
    session(|s| s.app_id == app || s.owned.contains(&app))
}

extern "C" fn has_dlc(_: This, app: u32) -> bool {
    session(|s| s.dlc.iter().any(|d| d.0 == app))
}

extern "C" fn dlc_count(_: This) -> i32 {
    session(|s| s.dlc.len() as i32)
}

extern "C" fn dlc_data(_: This, i: i32, app: *mut u32, available: *mut bool, name: *mut c_char, room: i32) -> bool {
    let Some((id, title)) = session(|s| s.dlc.get(i as usize).cloned()) else { return false };
    give(app, id);
    give(available, true);
    give_text(name, room.max(0) as usize, &title);
    true
}

extern "C" fn beta_name(_: This, to: *mut c_char, room: i32) -> bool {
    let beta = session(|s| s.beta.clone());
    give_text(to, room.max(0) as usize, &beta);
    !beta.is_empty()
}

extern "C" fn install_dir(_: This, app: u32, to: *mut c_char, room: u32) -> u32 {
    match session(|s| (s.app_id == app).then(|| s.install_dir.clone())) {
        Some(dir) => give_text(to, room as usize, &dir) as u32,
        None => 0,
    }
}

extern "C" fn is_this_game(_: This, app: u32) -> bool {
    game().app() == app
}

extern "C" fn build(_: This) -> i32 {
    session(|s| s.build_id as i32)
}

/// FileDetailsResult_t: the size is right, the hash from Steam's list is not known here.
extern "C" fn file_details(_: This, name: *const c_char) -> u64 {
    let given = PathBuf::from(read_text(name));
    // The name is inside the folder of the game; an absolute path stays as it is.
    let path = session(|s| Some(Path::new(&s.install_dir).join(&given))).unwrap_or(given);
    let d = Bytes::new(40);
    let d = match std::fs::metadata(path) {
        Ok(m) if m.is_file() => d.i32(0, OK).u64(8, m.len()),
        _ => d.i32(0, NOT_FOUND),
    };
    game().answered(1023, d.done())
}

// ---------- Helpers ----------

extern "C" fn seconds(_: This) -> u32 {
    game().started.elapsed().as_secs() as u32
}

extern "C" fn real_time(_: This) -> u32 {
    game::unix_time()
}

extern "C" fn country(_: This) -> *const c_char {
    let c = session(|s| s.country.clone());
    game().text(&c)
}

extern "C" fn on_mains(_: This) -> u8 {
    255
}

extern "C" fn app_id(_: This) -> u32 {
    game().app()
}

/// CheckFileSignature_t: 1 a valid signature, 2 no such file. Source games stand still until it comes.
extern "C" fn file_signature(_: This, name: *const c_char) -> u64 {
    let found = Path::new(&read_text(name)).is_file();
    game().answered(705, Bytes::new(4).i32(0, if found { 1 } else { 2 }).done())
}

extern "C" fn call_done(_: This, call: u64, failed: *mut bool) -> bool {
    let done = game().has_answer(call);
    if done {
        give(failed, false);
    }
    done
}

/// ESteamAPICallFailure: -1 none, 2 an unknown call.
extern "C" fn call_failure(_: This, call: u64) -> i32 {
    if game().has_answer(call) { -1 } else { 2 }
}

extern "C" fn call_result(_: This, call: u64, to: *mut u8, room: i32, callback: i32, failed: *mut bool) -> bool {
    collect(call, to, room, callback, failed)
}

/// The answer to a call. A game made with an older SDK has less room than the answer is long: the new
/// fields are at the end.
pub fn collect(call: u64, to: *mut u8, room: i32, callback: i32, failed: *mut bool) -> bool {
    let Some(data) = game().collect(call, callback) else {
        give(failed, true);
        return false;
    };
    game::give_bytes(to, room.max(0) as usize, &data[..data.len().min(room.max(0) as usize)]);
    give(failed, false);
    true
}

/// Nothing is filtered.
extern "C" fn filter_text(_: This, _context: i32, _from: u64, text: *const c_char, to: *mut c_char, room: u32) -> i32 {
    give_text(to, room as usize, &read_text(text));
    0
}

/// SteamUtils009 has the same method with other arguments.
pub extern "C" fn filter_text_009(_: This, to: *mut c_char, room: u32, text: *const c_char, _legal_only: bool) -> i32 {
    give_text(to, room as usize, &read_text(text));
    0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::tests::{alone, i32_at, mail, u64_at};
    use std::ptr::null_mut;

    #[test]
    fn calls_about_files_are_answered() {
        let _one = alone();
        let dir = std::env::temp_dir().join(format!("vaporust-files-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("client.dll"), b"12345").unwrap();
        let name = |n: &str| std::ffi::CString::new(dir.join(n).to_string_lossy().into_owned()).unwrap();
        let (here, gone) = (name("client.dll"), name("gone.dll"));
        let mut out = [0_u8; 40];
        let mut failed = true;
        let mut result = |call, callback| {
            assert!(collect(call, out.as_mut_ptr(), 40, callback, &mut failed) && !failed);
            (i32_at(&out, 0), u64_at(&out, 8))
        };
        assert_eq!(result(file_signature(null_mut(), here.as_ptr()), 705).0, 1);
        assert_eq!(result(file_signature(null_mut(), gone.as_ptr()), 705).0, 2);
        assert_eq!(result(file_details(null_mut(), here.as_ptr()), 1023), (OK, 5));
        assert_eq!(result(file_details(null_mut(), gone.as_ptr()), 1023).0, NOT_FOUND);
        std::fs::remove_dir_all(&dir).unwrap();
        mail();
    }

    #[test]
    fn text_goes_through_in_both_versions() {
        let mut to = [0 as c_char; 8];
        filter_text(null_mut(), 0, 0, c"hello".as_ptr(), to.as_mut_ptr(), 8);
        assert_eq!(read_text(to.as_ptr()), "hello");
        filter_text_009(null_mut(), to.as_mut_ptr(), 3, c"other".as_ptr(), true);
        assert_eq!(read_text(to.as_ptr()), "ot");
    }
}
