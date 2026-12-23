//! Stands in for Valve's steamclient64.dll in the games Vaporust starts without Steam.
//!
//! steam_api64.dll of a game does not talk to Steam. It loads the DLL named in the registry
//! (HKCU\Software\Valve\Steam\ActiveProcess, SteamClientDll64), takes the interfaces from it by name
//! (ISteamUser, ISteamUserStats...) and collects messages through a few plain exports. Vaporust puts
//! the path of this DLL there for the start of a game and gives the game the address of its pipe in
//! VAPORUST_IPC; the answers come from Vaporust's own connection to Steam (src/steamdll.rs there).
//!
//! Without VAPORUST_IPC (a game the real Steam has started) every export goes on to Valve's DLL.
//!
//! The idea and the knowledge of the interfaces come from SteamInRust (MIT, see THIRD_PARTY.md).

#[cfg(not(all(windows, target_pointer_width = "64")))]
compile_error!("only for 64-bit Windows");

pub mod protocol;

mod account;
mod cloud;
mod friends;
mod game;
mod layout;
mod missing;
mod pictures;
mod pipe;
mod sockets;
mod stats;
mod web;
mod win;

use game::game;
use std::ffi::{CStr, c_char, c_void};
use std::sync::OnceLock;

/// A line in the file of VAPORUST_STEAMCLIENT_LOG, if there is one. Without names and numbers of people.
#[macro_export]
macro_rules! note {
    ($($a:tt)*) => { $crate::write_note(format_args!($($a)*)) };
}

#[doc(hidden)]
pub fn write_note(text: std::fmt::Arguments) {
    static FILE: OnceLock<Option<std::path::PathBuf>> = OnceLock::new();
    let Some(path) = FILE.get_or_init(|| std::env::var_os(protocol::ENV_LOG).map(Into::into)) else { return };
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        // In one piece: a launcher and its game write to the same file.
        let line = format!("{} {}: {text}\n", game::unix_time(), std::process::id());
        let _ = std::io::Write::write_all(&mut f, line.as_bytes());
    }
}

/// Valve's DLL, when this process is not ours (0 - Steam is not installed).
fn valves() -> Option<usize> {
    static VALVES: OnceLock<Option<usize>> = OnceLock::new();
    *VALVES.get_or_init(|| pipe::target().is_none().then(win::load_valves))
}

type Plain = unsafe extern "C" fn(usize, usize, usize, usize, usize, usize, usize, usize) -> usize;

/// `Name => |arguments| answer`. Eight arguments are taken and go on to Valve's DLL: those a function
/// does not have are not looked at.
macro_rules! exports {
    ($($name:ident => |$all:pat_param| $ours:expr;)*) => {$(
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $name(a: usize, b: usize, c: usize, d: usize, e: usize, f: usize, g: usize, h: usize) -> usize {
            if let Some(module) = valves() {
                return match win::export(module, stringify!($name)) {
                    0 => 0,
                    at => unsafe { std::mem::transmute::<usize, Plain>(at)(a, b, c, d, e, f, g, h) },
                };
            }
            let $all = [a, b, c, d, e, f, g, h];
            $ours
        }
    )*};
}

/// `CallbackMsg_t`.
#[repr(C)]
struct Message {
    user: i32,
    callback: i32,
    data: *mut u8,
    size: i32,
}

fn next_message(pipe: i32, to: *mut Message) -> bool {
    game::run_tasks();
    let Some((user, callback, data, size)) = game().next(pipe) else { return false };
    game::give(to, Message { user, callback, data, size });
    true
}

fn interface(version: usize, error: usize) -> *mut c_void {
    let object = layout::object(version as *const c_char);
    if object.is_null() {
        game::give(error as *mut i32, 1);
    } else {
        game::connect();
    }
    object
}

fn known(version: usize) -> bool {
    version != 0 && layout::known(&unsafe { CStr::from_ptr(version as *const c_char) }.to_string_lossy())
}

exports! {
    CreateInterface => |[version, error, ..]| interface(version, error) as usize;
    Steam_BGetCallback => |[pipe, to, ..]| (to != 0 && next_message(pipe as i32, to as *mut Message)) as usize;
    Steam_FreeLastCallback => |[pipe, ..]| { game().read(pipe as i32); 1 };
    Steam_GetAPICallResult => |[_, call, to, room, callback, failed, ..]| account::collect(call as u64, to as *mut u8, room as i32, callback as i32, failed as *mut bool) as usize;
    Steam_IsKnownInterface => |[version, ..]| known(version) as usize;
    Steam_NotifyMissingInterface => |_| 0;
    Steam_CreateSteamPipe => |_| game().new_pipe() as usize;
    Steam_BReleaseSteamPipe => |_| 1;
    Steam_ConnectToGlobalUser => |_| account::connect_player() as usize;
    Steam_CreateGlobalUser => |[pipe, ..]| { game::give(pipe as *mut i32, 1); account::connect_player() as usize };
    Steam_CreateLocalUser => |[pipe, kind, ..]| account::local_user(pipe as *mut i32, kind as i32) as usize;
    Steam_BConnected => |_| game::connect() as usize;
    Steam_BLoggedOn => |_| game::connect() as usize;
    Steam_ReleaseUser => |_| 0;
    Steam_ReleaseThreadLocalMemory => |_| 0;
    Steam_SetLocalIPBinding => |_| 0;
    Steam_LogOn => |_| 0;
    Steam_LogOff => |_| 0;
    Steam_InitiateGameConnection => |_| 0;
    Steam_TerminateGameConnection => |_| 0;
    Steam_GetGSHandle => |_| 0;
    Steam_GSBLoggedOn => |_| 0;
    Steam_GSBSecure => |_| 0;
    Steam_GSGetSteamID => |_| 0;
    Steam_GSLogOff => |_| 0;
    Steam_GSLogOn => |_| 0;
    Steam_GSRemoveUserConnect => |_| 0;
    Steam_GSSendSteam2UserConnect => |_| 0;
    Steam_GSSendSteam3UserConnect => |_| 0;
    Steam_GSSendUserDisconnect => |_| 0;
    Steam_GSSendUserStatusResponse => |_| 0;
    Steam_GSSetServerType => |_| 0;
    Steam_GSSetSpawnCount => |_| 0;
    Steam_GSUpdateStatus => |_| 0;
    Steam_GSGetSteam2GetEncryptionKeyToSendToNewClient => |_| 0;
    Breakpad_SteamMiniDumpInit => |_| 0;
    Breakpad_SteamSendMiniDump => |_| 0;
    Breakpad_SteamSetAppID => |_| 0;
    Breakpad_SteamSetSteamID => |_| 0;
    Breakpad_SteamWriteMiniDumpSetComment => |_| 0;
    Breakpad_SteamWriteMiniDumpUsingExceptionInfoWithBuildId => |_| 0;
}
