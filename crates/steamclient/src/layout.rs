//! The interfaces a game gets: objects whose first field points to a list of methods, in the order of
//! Valve's C++ headers. The order differs between the versions of an interface and is in interfaces.txt
//! (a line: version, interface, its methods).
//!
//! A method we do not have does nothing and returns zero: false, no object, an empty number.

use std::collections::HashMap;
use std::ffi::{CStr, c_char, c_void};
use std::sync::{LazyLock, Mutex};

pub type Fp = *const c_void;
/// The object a method is called on. All our data is in one place, so it is never looked at.
pub type This = *mut c_void;

/// `"Method" | "Other" => function` into the address of the function.
#[macro_export]
macro_rules! methods {
    ($name:expr, { $($($m:literal)|+ => $f:expr,)* }) => {
        match $name {
            $($($m)|+ => Some($f as $crate::layout::Fp),)*
            _ => None,
        }
    };
}

struct Layout {
    version: &'static str,
    interface: &'static str,
    methods: Vec<&'static str>,
}

static LAYOUTS: LazyLock<Vec<Layout>> = LazyLock::new(|| {
    let line = |l: &'static str| {
        let mut words = l.split(' ');
        Some(Layout { version: words.next()?, interface: words.next()?, methods: words.collect() })
    };
    include_str!("interfaces.txt").lines().filter_map(line).collect()
});

/// "SteamUser023" - "SteamUser" and 23.
fn split(version: &str) -> (&str, u32) {
    let name = version.trim_end_matches(|c: char| c.is_ascii_digit());
    (name, version[name.len()..].parse().unwrap_or(0))
}

/// The list for this version, else for the closest one of the same interface: rather an older one, new
/// methods are mostly added at the end.
fn find(version: &str) -> Option<&'static Layout> {
    // The first controller interface had no number.
    let version = if version.trim_end_matches('_') == "STEAMCONTROLLER_INTERFACE_VERSION" { "SteamController005" } else { version };
    let (name, wanted) = split(version);
    // Version 12 lost a method in the middle: 12-16 are like 17, not like 11.
    let wanted = if name == "SteamClient" && (12..17).contains(&wanted) { 17 } else { wanted };
    let same = || LAYOUTS.iter().filter(|l| split(l.version).0 == name);
    let number = |l: &&Layout| split(l.version).1;
    same().filter(|l| number(l) <= wanted).max_by_key(number).or_else(|| same().min_by_key(number))
}

pub fn known(version: &str) -> bool {
    find(version).is_some()
}

/// Methods after the last known one, in a version newer than ours.
const SPARE: usize = 64;

/// The object for a version, null - no such interface. Made once and kept: the game holds the address.
pub fn object(version: *const c_char) -> *mut c_void {
    if version.is_null() {
        return std::ptr::null_mut();
    }
    static MADE: Mutex<Option<HashMap<String, usize>>> = Mutex::new(None);
    let version = unsafe { CStr::from_ptr(version) }.to_string_lossy();
    let mut made = MADE.lock().unwrap_or_else(|e| e.into_inner());
    let made = made.get_or_insert_default();
    if let Some(at) = made.get(&*version) {
        return *at as *mut c_void;
    }
    let Some(l) = find(&version) else {
        crate::note!("no interface {version}");
        return std::ptr::null_mut();
    };
    let slots = l.methods.iter().map(|m| method(l, m)).chain(std::iter::repeat_n(zero as Fp, SPARE));
    let table = Box::leak(slots.collect::<Box<[Fp]>>()).as_ptr();
    let at = Box::into_raw(Box::new(table));
    made.insert(version.into_owned(), at as usize);
    at.cast()
}

fn method(l: &Layout, name: &str) -> Fp {
    let interface = l.interface;
    if (l.version, name) == ("SteamUtils009", "FilterText") {
        return crate::account::filter_text_009 as Fp;
    }
    crate::account::find(interface, name)
        .or_else(|| crate::friends::find(interface, name))
        .or_else(|| crate::stats::find(interface, name))
        .or_else(|| crate::cloud::find(interface, name))
        .or_else(|| crate::pictures::find(interface, name))
        .or_else(|| crate::web::find(interface, name))
        .or_else(|| crate::sockets::find(interface, name))
        .or_else(|| crate::missing::find(interface, name))
        .unwrap_or_else(|| nothing(interface, name))
}

/// The stand-in for a method we do not have. A class or structure is returned through an address the
/// game passes right after the object, text must not be a null address.
fn nothing(interface: &str, name: &str) -> Fp {
    let pad = matches!(interface, "ISteamInput" | "ISteamController");
    match name {
        "GetSteamID" | "GetAppOwner" | "GetFriendByIndex" | "GetClanByIndex" | "GetFriendFromSourceByIndex" | "GetClanOwner" | "GetClanOfficerByIndex" | "GetCoplayFriend"
        | "GetChatMemberByIndex" | "GetLobbyByIndex" | "GetLobbyMemberByIndex" | "GetLobbyOwner" | "GetSessionSteamID" | "CreateUnauthenticatedUserConnection" => zeros::<8> as Fp,
        "GetPublicIP" => zeros::<20> as Fp,
        "GetDigitalActionData" if pad => zeros::<2> as Fp,
        "GetAnalogActionData" if pad => zeros::<16> as Fp,
        "GetMotionData" if pad => zeros::<40> as Fp,
        "GetClanName" | "GetClanTag" | "GetFriendsGroupName" | "GetFriendPersonaNameHistory" | "GetProfileItemPropertyString" | "GetLaunchQueryParam" | "GetLobbyData" | "GetLobbyMemberData"
        | "GetLeaderboardName" | "GetSessionClientName" | "GetStringForActionOrigin" | "GetStringForXboxOrigin" | "GetStringForDigitalActionName" | "GetStringForAnalogActionName"
        | "GetGlyphForActionOrigin" | "GetGlyphForActionOrigin_Legacy" | "GetGlyphForXboxOrigin" | "GetGlyphPNGForActionOrigin" | "GetGlyphSVGForActionOrigin" => no_text as Fp,
        _ => zero as Fp,
    }
}

extern "C" fn zero() -> usize {
    0
}

extern "C" fn no_text() -> *const c_char {
    c"".as_ptr()
}

extern "C" fn zeros<const N: usize>(_: This, out: *mut u8) -> *mut u8 {
    if !out.is_null() {
        unsafe { out.write_bytes(0, N) };
    }
    out
}

/// Which method is where (the tests call through the lists as a game does).
#[cfg(test)]
pub fn slot(version: &str, name: &str) -> usize {
    find(version).unwrap().methods.iter().position(|m| *m == name).unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_and_their_neighbours() {
        assert_eq!(slot("SteamUser023", "GetSteamID"), 2);
        // The Microsoft compiler puts methods of one name in reverse order.
        assert_eq!(find("STEAMUSERSTATS_INTERFACE_VERSION013").unwrap().methods[..2], ["GetStatFloat", "GetStatInt32"]);
        assert_eq!(find("SteamUser022").unwrap().version, "SteamUser021");
        assert_eq!(find("SteamUser099").unwrap().version, "SteamUser023");
        assert_eq!(find("SteamUser001").unwrap().version, "SteamUser018");
        // Before version 12 there was one more method in the middle.
        assert_eq!(find("SteamClient009").unwrap().version, "SteamClient011");
        assert_eq!(find("SteamClient012").unwrap().version, "SteamClient017");
        assert_eq!(slot("SteamClient011", "GetISteamMasterServerUpdater"), 11);
        assert_eq!(slot("SteamClient011", "RunFrame"), 20);
        assert_eq!(find("STEAMCONTROLLER_INTERFACE_VERSION").unwrap().interface, "ISteamController");
        assert!(!known("NotAnInterface001") && !known("") && !known("007"));
    }

    /// A game may call anything, in any order, with nothing in its hands.
    #[test]
    fn every_method_lives_through_a_call() {
        let _one = crate::game::tests::alone();
        let root = std::env::temp_dir().join(format!("vaporust-every-{}", std::process::id()));
        for (n, l) in LAYOUTS.iter().chain(LAYOUTS.iter()).enumerate() {
            // The second time with someone signed in.
            if n == LAYOUTS.len() {
                let steam_root = root.to_string_lossy().into_owned();
                crate::game::game().session = Some(crate::protocol::Session { app_id: 480, steam_id: 5, steam_root, ..Default::default() });
            }
            let version = std::ffi::CString::new(l.version).unwrap();
            let object = object(version.as_ptr());
            for i in 0..l.methods.len() + 1 {
                type Any = extern "C" fn(This, usize, usize, usize, usize, usize, usize, usize, usize) -> usize;
                let f: Any = unsafe { std::mem::transmute(*(*object.cast::<*const usize>()).add(i)) };
                f(object, 0, 0, 0, 0, 0, 0, 0, 0);
            }
        }
        // What was asked of Vaporust fails on threads of its own: the other tests must not get that mail.
        std::thread::sleep(std::time::Duration::from_millis(300));
        crate::game::run_tasks();
        crate::game::tests::mail();
        crate::game::game().session = None;
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn every_interface_can_be_made() {
        for l in LAYOUTS.iter() {
            assert!(l.interface.starts_with("ISteam") && !l.methods.is_empty(), "{}", l.version);
            let version = std::ffi::CString::new(l.version).unwrap();
            let at = object(version.as_ptr());
            assert!(!at.is_null());
            assert_eq!(at, object(version.as_ptr()), "one object for a version");
        }
        assert!(object(c"NotAnInterface001".as_ptr()).is_null() && object(std::ptr::null()).is_null());
    }
}
