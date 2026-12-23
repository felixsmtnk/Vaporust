//! ISteamFriends: the friends of the player with their games and rich presence, and the player's own.

use crate::game::{Bytes, game, give, give_bytes, read_text, session};
use crate::layout::{Fp, This};
use crate::protocol::{Friend, Reply, Request};
use std::ffi::c_char;
use std::sync::Mutex;
use std::time::Duration;

pub fn find(interface: &str, name: &str) -> Option<Fp> {
    if interface != "ISteamFriends" {
        return None;
    }
    crate::methods!(name, {
        "GetPersonaName" => my_name,
        "GetPersonaState" => crate::account::one,
        "GetFriendCount" => count,
        "GetFriendByIndex" => by_index,
        "GetFriendRelationship" => relationship,
        "GetFriendPersonaState" => state,
        "GetFriendPersonaName" => name_of,
        "GetFriendGamePlayed" => game_played,
        "GetFriendSteamLevel" => level,
        "HasFriend" => has,
        "ActivateGameOverlayToWebPage" => open_page,
        "ActivateGameOverlayToStore" => open_store,
        "SetRichPresence" => set_rich,
        "ClearRichPresence" => clear_rich,
        "GetFriendRichPresence" => rich_value,
        "GetFriendRichPresenceKeyCount" => rich_count,
        "GetFriendRichPresenceKeyByIndex" => rich_key,
        "RequestFriendRichPresence" => rich_again,
    })
}

const PERSONA_CHANGED: i32 = 304;
const RICH_CHANGED: i32 = 336;

/// The player's own rich presence.
static MINE: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());

fn mine() -> std::sync::MutexGuard<'static, Vec<(String, String)>> {
    MINE.lock().unwrap_or_else(|e| e.into_inner())
}

fn friend<R: Default>(id: u64, f: impl FnOnce(&Friend) -> R) -> R {
    session(|s| s.friends.iter().find(|x| x.steam_id == id).map(f).unwrap_or_default())
}

/// EFriendFlags for a relationship: a friend, or blocked, asks to be one, was asked, ignored.
fn wanted(f: &Friend, flags: i32) -> bool {
    let flag = match f.relationship {
        1 => 0x01,
        2 => 0x02,
        3 => 0x04,
        4 => 0x80,
        5 => 0x200,
        6 => 0x400,
        _ => 0,
    };
    flag & flags != 0
}

extern "C" fn my_name(_: This) -> *const c_char {
    let n = session(|s| s.persona_name.clone());
    game().text(&n)
}

extern "C" fn count(_: This, flags: i32) -> i32 {
    session(|s| s.friends.iter().filter(|f| wanted(f, flags)).count() as i32)
}

extern "C" fn by_index(_: This, to: *mut u64, i: i32, flags: i32) -> *mut u64 {
    give(to, session(|s| s.friends.iter().filter(|f| wanted(f, flags)).nth(i as usize).map_or(0, |f| f.steam_id)));
    to
}

extern "C" fn relationship(_: This, id: u64) -> i32 {
    friend(id, |f| f.relationship as i32)
}

extern "C" fn state(_: This, id: u64) -> i32 {
    if id == game().me() { 1 } else { friend(id, |f| f.state as i32) }
}

extern "C" fn name_of(this: This, id: u64) -> *const c_char {
    if id == game().me() {
        return my_name(this);
    }
    let n = friend(id, |f| f.name.clone());
    game().text(&n)
}

/// FriendGameInfo_t: the game, the address, the ports of the game and of queries, the lobby.
extern "C" fn game_played(_: This, id: u64, to: *mut u8) -> bool {
    let (app, me) = {
        let g = game();
        (g.app(), g.me())
    };
    let f = if id == me { Friend { game: app, ..Default::default() } } else { friend(id, Friend::clone) };
    if f.game == 0 {
        return false;
    }
    let port = f.server_port as u32;
    give_bytes(to, 24, &Bytes::new(24).u64(0, f.game as u64).u32(8, f.server_ip).u32(12, port | port << 16).u64(16, f.lobby).done());
    true
}

extern "C" fn level(_: This, id: u64) -> i32 {
    session(|s| if s.steam_id == id { s.level as i32 } else { 0 })
}

extern "C" fn has(_: This, id: u64, flags: i32) -> bool {
    friend(id, |f| wanted(f, flags))
}

/// There is no overlay: the browser instead.
extern "C" fn open_page(_: This, url: *const c_char) {
    crate::win::open_page(&read_text(url));
}

extern "C" fn open_store(_: This, app: u32) {
    if app != 0 {
        crate::win::open_page(&format!("https://store.steampowered.com/app/{app}/"));
    }
}

// ---------- Rich presence ----------

/// Steam's limits.
const MOST_KEYS: usize = 30;
const LONGEST_KEY: usize = 64;
const LONGEST_VALUE: usize = 256;

extern "C" fn set_rich(_: This, key: *const c_char, value: *const c_char) -> bool {
    let (k, v) = (read_text(key), read_text(value));
    if k.is_empty() || k.len() >= LONGEST_KEY || v.len() >= LONGEST_VALUE {
        return false;
    }
    let mut m = mine();
    let known = m.iter().position(|p| p.0 == k);
    match known {
        // Many games repeat the same text every second.
        Some(i) if m[i].1 == v => return true,
        Some(i) if v.is_empty() => drop(m.remove(i)),
        Some(i) => m[i].1 = v,
        None if v.is_empty() => return true,
        None if m.len() >= MOST_KEYS => return false,
        None => m.push((k, v)),
    }
    drop(m);
    send_rich();
    true
}

extern "C" fn clear_rich(_: This) {
    let had = !std::mem::take(&mut *mine()).is_empty();
    if had {
        send_rich();
    }
}

/// One sender at a time, always with the newest state: a game sets its keys one after another.
fn send_rich() {
    #[derive(PartialEq, Clone, Copy)]
    enum Sender {
        Idle,
        Busy,
        Again,
    }
    static SENDER: Mutex<Sender> = Mutex::new(Sender::Idle);
    let turn = |to: Sender| std::mem::replace(&mut *SENDER.lock().unwrap_or_else(|e| e.into_inner()), to);
    if turn(Sender::Again) != Sender::Idle {
        return;
    }
    std::thread::spawn(move || {
        loop {
            std::thread::sleep(Duration::from_millis(200));
            turn(Sender::Busy);
            let pairs = mine().clone();
            crate::pipe::ask(Request::RichPresence { pairs });
            let mut s = SENDER.lock().unwrap_or_else(|e| e.into_inner());
            if *s == Sender::Busy {
                *s = Sender::Idle;
                return;
            }
        }
    });
}

fn rich_of<R>(id: u64, f: impl FnOnce(&[(String, String)]) -> R) -> R {
    if id == game().me() { f(&mine()) } else { f(&friend(id, |x| x.rich.clone())) }
}

extern "C" fn rich_value(_: This, id: u64, key: *const c_char) -> *const c_char {
    let k = read_text(key);
    let v = rich_of(id, |r| r.iter().find(|p| p.0.eq_ignore_ascii_case(&k)).map(|p| p.1.clone()).unwrap_or_default());
    game().text(&v)
}

extern "C" fn rich_count(_: This, id: u64) -> i32 {
    rich_of(id, |r| r.len() as i32)
}

extern "C" fn rich_key(_: This, id: u64, i: i32) -> *const c_char {
    let k = rich_of(id, |r| r.get(i as usize).map(|p| p.0.clone()).unwrap_or_default());
    game().text(&k)
}

/// It is always up to date here.
extern "C" fn rich_again(_: This, id: u64) {
    let mut g = game();
    let app = g.app();
    g.post(RICH_CHANGED, Bytes::new(16).u64(0, id).u32(8, app).done());
}

// ---------- News ----------

/// Hears from Vaporust which friends have changed, for as long as the game runs.
pub fn watch() {
    let _ = std::thread::Builder::new().name("vaporust friends".into()).spawn(|| {
        loop {
            match crate::pipe::ask(Request::Poll) {
                Some(Reply::Friends { changed }) => changed.into_iter().for_each(news),
                // Vaporust is closed.
                _ => std::thread::sleep(Duration::from_secs(30)),
            }
        }
    });
}

/// EPersonaChange: the game, its server, rich presence.
const WHAT_CHANGED: u32 = 0x10 | 0x20 | 0x4000;

fn news(f: Friend) {
    let mut g = game();
    let (id, app) = (f.steam_id, g.app());
    if let Some(s) = g.session.as_mut() {
        match s.friends.iter_mut().find(|x| x.steam_id == id) {
            Some(old) => *old = f,
            None => s.friends.push(f),
        }
    }
    g.post(PERSONA_CHANGED, Bytes::new(16).u64(0, id).u32(8, WHAT_CHANGED).done());
    g.post(RICH_CHANGED, Bytes::new(16).u64(0, id).u32(8, app).done());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::tests::{alone, i32_at, mail, u64_at};
    use crate::protocol::Session;
    use std::ptr::null_mut;

    #[test]
    fn a_friend_in_the_same_game() {
        let _one = alone();
        mail();
        let f = Friend { steam_id: 7, name: "Ann".into(), relationship: 3, ..Default::default() };
        game().session = Some(Session { steam_id: 1, app_id: 480, friends: vec![f.clone(), Friend { steam_id: 8, relationship: 2, ..Default::default() }], ..Default::default() });
        assert_eq!((count(null_mut(), 0x04), count(null_mut(), 0xFFFF)), (1, 2));
        let mut id = 0;
        by_index(null_mut(), &mut id, 0, 0x02);
        assert_eq!(id, 8);
        by_index(null_mut(), &mut id, -1, 0x04);
        assert_eq!(id, 0);
        let mut info = [0; 24];
        assert!(!game_played(null_mut(), 7, info.as_mut_ptr()));
        news(Friend { game: 480, lobby: 99, server_port: 7777, rich: vec![("connect".into(), "+join".into())], ..f });
        assert!(game_played(null_mut(), 7, info.as_mut_ptr()));
        assert_eq!((u64_at(&info, 0), i32_at(&info, 12), u64_at(&info, 16)), (480, 7777 << 16 | 7777, 99));
        assert_eq!(read_text(rich_value(null_mut(), 7, c"CONNECT".as_ptr())), "+join");
        assert_eq!(mail().iter().map(|m| m.0).collect::<Vec<_>>(), [PERSONA_CHANGED, RICH_CHANGED]);
        game().session = None;
    }

    #[test]
    fn own_rich_presence_has_limits() {
        let _one = alone();
        let long = std::ffi::CString::new("x".repeat(LONGEST_VALUE)).unwrap();
        assert!(!set_rich(null_mut(), c"status".as_ptr(), long.as_ptr()) && !set_rich(null_mut(), c"".as_ptr(), c"a".as_ptr()));
        for i in 0..MOST_KEYS {
            mine().push((i.to_string(), "v".into()));
        }
        assert!(!set_rich(null_mut(), c"one more".as_ptr(), c"v".as_ptr()));
        assert!(set_rich(null_mut(), c"5".as_ptr(), c"v".as_ptr()), "the same again");
        assert!(set_rich(null_mut(), c"5".as_ptr(), std::ptr::null()), "an empty value takes the key away");
        assert_eq!(mine().len(), MOST_KEYS - 1);
        mine().clear();
    }
}
