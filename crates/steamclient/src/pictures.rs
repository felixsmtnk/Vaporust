//! Avatars (ISteamFriends hands out numbers, ISteamUtils the pictures) and ISteamScreenshots.
//! Vaporust reads and writes the picture files: this DLL does not have to know their formats.

use crate::game::{Bytes, FAIL, OK, game, give, give_bytes, read_bytes, read_text};
use crate::layout::{Fp, This};
use crate::protocol::{Reply, Request, Shot};
use std::collections::HashMap;
use std::ffi::c_char;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard};

pub fn find(interface: &str, name: &str) -> Option<Fp> {
    match interface {
        "ISteamFriends" => crate::methods!(name, {
            "GetSmallFriendAvatar" => small,
            "GetMediumFriendAvatar" => medium,
            "GetLargeFriendAvatar" => large,
        }),
        "ISteamUtils" => crate::methods!(name, {
            "GetImageSize" => size,
            "GetImageRGBA" => rgba,
        }),
        "ISteamScreenshots" => crate::methods!(name, {
            "WriteScreenshot" => write,
            "AddScreenshotToLibrary" => add,
            "AddVRScreenshotToLibrary" => add_vr,
            "TriggerScreenshot" => trigger,
            "HookScreenshots" => hook,
            "IsScreenshotsHooked" => hooked,
            "SetLocation" | "TagUser" | "TagPublishedFile" => crate::account::yes,
        }),
        _ => None,
    }
}

const AVATAR_LOADED: i32 = 334;
const SHOT_READY: i32 = 2301;
const SHOT_WANTED: i32 = 2302;

struct Picture {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}

#[derive(Default)]
struct Pictures {
    /// The number of a picture by the player and the size.
    avatars: HashMap<(u64, u8), i32>,
    /// By the number, from 1.
    all: Vec<Picture>,
}

fn pictures() -> MutexGuard<'static, Pictures> {
    static PICTURES: LazyLock<Mutex<Pictures>> = LazyLock::new(Mutex::default);
    PICTURES.lock().unwrap_or_else(|e| e.into_inner())
}

/// The number, or `meanwhile` with a message once the picture is here.
fn avatar(user: u64, size: u8, meanwhile: i32) -> i32 {
    if user == 0 {
        return 0;
    }
    if let Some(n) = pictures().avatars.get(&(user, size)) {
        return *n;
    }
    pictures().avatars.insert((user, size), meanwhile);
    crate::pipe::ask_later(Request::Avatar { steam_id: user, size }, move |r| {
        let picture = match r {
            Some(Reply::Image { width, height, rgba }) if rgba.len() as u64 == width as u64 * height as u64 * 4 => Picture { width, height, rgba },
            _ => {
                // None: 0.
                pictures().avatars.insert((user, size), 0);
                return;
            }
        };
        let about = Bytes::new(24).u64(0, user).u32(12, picture.width).u32(16, picture.height);
        let n = {
            let mut p = pictures();
            p.all.push(picture);
            let n = p.all.len() as i32;
            p.avatars.insert((user, size), n);
            n
        };
        game().post(AVATAR_LOADED, about.i32(8, n).done());
    });
    meanwhile
}

extern "C" fn small(_: This, user: u64) -> i32 {
    avatar(user, 0, 0)
}

extern "C" fn medium(_: This, user: u64) -> i32 {
    avatar(user, 1, 0)
}

/// Only for the large one Steam says "wait" (-1).
extern "C" fn large(_: This, user: u64) -> i32 {
    avatar(user, 2, -1)
}

fn picture<R>(n: i32, f: impl FnOnce(&Picture) -> R) -> Option<R> {
    pictures().all.get((n as usize).wrapping_sub(1)).map(f)
}

extern "C" fn size(_: This, n: i32, width: *mut u32, height: *mut u32) -> bool {
    let Some((w, h)) = picture(n, |p| (p.width, p.height)) else { return false };
    give(width, w);
    give(height, h);
    true
}

extern "C" fn rgba(_: This, n: i32, to: *mut u8, room: i32) -> bool {
    picture(n, |p| give_bytes(to, room.max(0) as usize, &p.rgba)).unwrap_or(false)
}

// ---------- Screenshots ----------

/// The game makes them itself when asked to.
static HOOKED: AtomicBool = AtomicBool::new(false);

/// Hands it to Vaporust; the number is for the message that it is saved.
fn send(shot: Shot) -> u32 {
    static N: AtomicU32 = AtomicU32::new(1);
    let n = N.fetch_add(1, Ordering::Relaxed);
    crate::pipe::ask_later(Request::Screenshot(shot), move |r| {
        let result = if matches!(r, Some(Reply::Ok)) { OK } else { FAIL };
        game().post(SHOT_READY, Bytes::new(8).u32(0, n).i32(4, result).done());
    });
    n
}

extern "C" fn write(_: This, rgb: *const u8, len: u32, width: i32, height: i32) -> u32 {
    let needed = width.max(0) as u64 * height.max(0) as u64 * 3;
    if rgb.is_null() || needed == 0 || needed > len as u64 {
        return 0;
    }
    send(Shot::Rgb { width: width as u32, height: height as u32, data: read_bytes(rgb, needed as usize).to_vec() })
}

extern "C" fn add(_: This, file: *const c_char) -> u32 {
    // Vaporust runs in another folder.
    match std::path::absolute(read_text(file)) {
        Ok(p) if p.is_file() => send(Shot::File(p.to_string_lossy().into_owned())),
        _ => 0,
    }
}

extern "C" fn add_vr(this: This, _kind: i32, file: *const c_char) -> u32 {
    add(this, file)
}

extern "C" fn trigger(_: This) {
    if HOOKED.load(Ordering::Relaxed) {
        game().post(SHOT_WANTED, vec![0]);
    } else {
        send(Shot::Window);
    }
}

extern "C" fn hook(_: This, on: bool) {
    HOOKED.store(on, Ordering::Relaxed);
}

extern "C" fn hooked(_: This) -> bool {
    HOOKED.load(Ordering::Relaxed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ptr::null_mut;

    #[test]
    fn a_picture_by_its_number() {
        let n = {
            let mut p = pictures();
            p.all.push(Picture { width: 1, height: 1, rgba: vec![1, 2, 3, 4] });
            p.all.len() as i32
        };
        let (mut w, mut h, mut to) = (0, 0, [0; 4]);
        assert!(size(null_mut(), n, &mut w, &mut h) && (w, h) == (1, 1));
        assert!(!rgba(null_mut(), n, to.as_mut_ptr(), 3) && rgba(null_mut(), n, to.as_mut_ptr(), 4) && to == [1, 2, 3, 4]);
        assert!(!size(null_mut(), 0, &mut w, &mut h) && !size(null_mut(), -1, &mut w, &mut h));
    }

    #[test]
    fn a_screenshot_smaller_than_it_says() {
        assert_eq!(write(null_mut(), [0; 11].as_ptr(), 11, 2, 2), 0);
        assert_eq!(write(null_mut(), [0; 11].as_ptr(), 11, -2, -2), 0);
        assert_eq!(add(null_mut(), c"no such file.png".as_ptr()), 0);
    }
}
