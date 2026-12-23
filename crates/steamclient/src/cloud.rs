//! ISteamRemoteStorage: the saves a game keeps "in the cloud". They are files in
//! `<Steam>\userdata\<account>\<game>\remote`, the same place the real Steam uses.

use crate::game::{Bytes, FAIL, NOT_FOUND, OK, game, give, give_bytes, read_bytes, read_text};
use crate::layout::{Fp, This};
use std::collections::HashMap;
use std::ffi::c_char;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard};

pub fn find(interface: &str, name: &str) -> Option<Fp> {
    if interface != "ISteamRemoteStorage" {
        return None;
    }
    crate::methods!(name, {
        "FileWrite" => write,
        "FileRead" => read,
        "FileWriteAsync" => write_later,
        "FileReadAsync" => read_later,
        "FileReadAsyncComplete" => read_result,
        "FileDelete" => delete,
        "FileForget" | "SetSyncPlatforms" | "IsCloudEnabledForAccount" | "IsCloudEnabledForApp" | "BeginFileWriteBatch" | "EndFileWriteBatch" => crate::account::yes,
        "FileWriteStreamOpen" => stream_open,
        "FileWriteStreamWriteChunk" => stream_write,
        "FileWriteStreamClose" => stream_close,
        "FileWriteStreamCancel" => stream_cancel,
        "FileExists" | "FilePersisted" => exists,
        "GetFileSize" => size,
        "GetFileTimestamp" => time,
        "GetSyncPlatforms" => all_platforms,
        "GetFileCount" => count,
        "GetFileNameAndSize" => name_and_size,
        "GetQuota" => quota,
    })
}

const WRITTEN: i32 = 1331;
const READ: i32 = 1332;
/// Steam does not take larger files.
const LONGEST: usize = 100 << 20;
/// Files that are being written. Vaporust does not send files with this ending to the cloud.
const UNFINISHED: &str = "vaporust-tmp";
const NO_STREAM: u64 = u64::MAX;

#[derive(Default)]
struct Cloud {
    /// The list a game goes through by numbers.
    files: Vec<(String, u64)>,
    /// Read, not yet collected.
    read: HashMap<u64, Vec<u8>>,
    streams: HashMap<u64, (PathBuf, Vec<u8>)>,
    stream: u64,
}

fn cloud() -> MutexGuard<'static, Cloud> {
    static CLOUD: LazyLock<Mutex<Cloud>> = LazyLock::new(Mutex::default);
    CLOUD.lock().unwrap_or_else(|e| e.into_inner())
}

fn folder() -> Option<PathBuf> {
    let app = game().app();
    crate::account::user_folder(app).map(|d| d.join("remote"))
}

/// The parts of a name that stays inside the folder: no way up, no other disk, no device.
fn inside(name: &str) -> Option<PathBuf> {
    let part = |p: &str| {
        let stem = p.split('.').next().unwrap_or_default().trim_end().to_ascii_uppercase();
        let device = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL") || (stem.len() == 4 && (stem.starts_with("COM") || stem.starts_with("LPT")) && stem.ends_with(|c: char| c.is_ascii_digit()));
        !p.is_empty() && !device && !p.ends_with(['.', ' ']) && !p.contains(|c: char| c.is_control() || "<>:\"|?*".contains(c))
    };
    let parts: Vec<&str> = name.split(['/', '\\']).collect();
    parts.iter().all(|p| part(p)).then(|| parts.iter().collect())
}

fn path_of(name: *const c_char) -> Option<PathBuf> {
    Some(folder()?.join(inside(&read_text(name))?))
}

/// Next to it first, then in its place: a crash never leaves half a save.
fn save(path: &Path, data: &[u8]) -> bool {
    static N: AtomicU32 = AtomicU32::new(0);
    if data.len() > LONGEST {
        return false;
    }
    let Some(name) = path.file_name() else { return false };
    let unfinished = path.with_file_name(format!("{}.{}-{}.{UNFINISHED}", name.to_string_lossy(), std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
    let done = path.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|_| std::fs::write(&unfinished, data)).and_then(|_| std::fs::rename(&unfinished, path));
    if let Err(e) = &done {
        crate::note!("a save was not written: {e}");
        let _ = std::fs::remove_file(&unfinished);
    }
    done.is_ok()
}

extern "C" fn write(_: This, name: *const c_char, data: *const u8, len: i32) -> bool {
    len >= 0 && path_of(name).is_some_and(|p| save(&p, read_bytes(data, len as usize)))
}

extern "C" fn write_later(_: This, name: *const c_char, data: *const u8, len: u32) -> u64 {
    let done = path_of(name).is_some_and(|p| save(&p, read_bytes(data, len as usize)));
    game().answered(WRITTEN, Bytes::new(4).i32(0, if done { OK } else { FAIL }).done())
}

/// A part of a file, less at its end.
fn part(path: Option<PathBuf>, from: u64, len: u64) -> Option<Vec<u8>> {
    use std::io::{Read, Seek, SeekFrom};
    let mut f = std::fs::File::open(path?).ok()?;
    let size = f.metadata().ok()?.len();
    if from > size {
        return None;
    }
    f.seek(SeekFrom::Start(from)).ok()?;
    let mut data = Vec::new();
    f.take(len).read_to_end(&mut data).ok()?;
    Some(data)
}

extern "C" fn read(_: This, name: *const c_char, to: *mut u8, room: i32) -> i32 {
    let Some(data) = part(path_of(name), 0, room.max(0) as u64) else { return 0 };
    if give_bytes(to, room as usize, &data) { data.len() as i32 } else { 0 }
}

extern "C" fn read_later(_: This, name: *const c_char, from: u32, len: u32) -> u64 {
    let data = part(path_of(name), from as u64, len as u64);
    let call = game().new_call();
    let b = Bytes::new(24).u64(0, call);
    let b = match data {
        Some(d) => {
            let b = b.i32(8, OK).u32(12, from).u32(16, d.len() as u32);
            cloud().read.insert(call, d);
            b
        }
        None => b.i32(8, NOT_FOUND),
    };
    game().answer(call, READ, b.done());
    call
}

extern "C" fn read_result(_: This, call: u64, to: *mut u8, room: u32) -> bool {
    cloud().read.remove(&call).is_some_and(|d| give_bytes(to, room as usize, &d))
}

extern "C" fn delete(_: This, name: *const c_char) -> bool {
    path_of(name).is_some_and(|p| std::fs::remove_file(p).is_ok())
}

extern "C" fn stream_open(_: This, name: *const c_char) -> u64 {
    let Some(path) = path_of(name) else { return NO_STREAM };
    let mut c = cloud();
    c.stream += 1;
    let h = c.stream;
    c.streams.insert(h, (path, Vec::new()));
    h
}

extern "C" fn stream_write(_: This, h: u64, data: *const u8, len: i32) -> bool {
    let mut c = cloud();
    let Some((_, all)) = c.streams.get_mut(&h) else { return false };
    if len < 0 || all.len() + len as usize > LONGEST {
        return false;
    }
    all.extend_from_slice(read_bytes(data, len as usize));
    true
}

extern "C" fn stream_close(_: This, h: u64) -> bool {
    let stream = cloud().streams.remove(&h);
    stream.is_some_and(|(path, data)| save(&path, &data))
}

extern "C" fn stream_cancel(_: This, h: u64) -> bool {
    cloud().streams.remove(&h).is_some()
}

fn about(name: *const c_char) -> Option<std::fs::Metadata> {
    std::fs::metadata(path_of(name)?).ok().filter(|m| m.is_file())
}

extern "C" fn exists(_: This, name: *const c_char) -> bool {
    about(name).is_some()
}

fn short(size: u64) -> i32 {
    size.min(i32::MAX as u64) as i32
}

extern "C" fn size(_: This, name: *const c_char) -> i32 {
    about(name).map_or(0, |m| short(m.len()))
}

extern "C" fn time(_: This, name: *const c_char) -> i64 {
    let when = about(name).and_then(|m| m.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok());
    when.map_or(0, |d| d.as_secs() as i64)
}

extern "C" fn all_platforms(_: This) -> u32 {
    u32::MAX
}

/// Everything in a folder. Links are not followed: they may lead in a circle.
fn list(dir: &Path, before: &str, out: &mut Vec<(String, u64)>) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = format!("{before}{}", e.file_name().to_string_lossy());
        match e.file_type() {
            Ok(t) if t.is_dir() => list(&e.path(), &format!("{name}/"), out),
            Ok(t) if t.is_file() && !name.ends_with(UNFINISHED) => out.push((name, e.metadata().map_or(0, |m| m.len()))),
            _ => {}
        }
    }
}

fn files() -> Vec<(String, u64)> {
    let mut out = Vec::new();
    if let Some(dir) = folder() {
        list(&dir, "", &mut out);
    }
    out.sort();
    out
}

extern "C" fn count(_: This) -> i32 {
    let f = files();
    let n = f.len() as i32;
    cloud().files = f;
    n
}

extern "C" fn name_and_size(this: This, i: i32, size: *mut i32) -> *const c_char {
    let none = cloud().files.is_empty();
    if none {
        count(this);
    }
    let (name, n) = cloud().files.get(i as usize).cloned().unwrap_or_default();
    give(size, short(n));
    game().text(&name)
}

extern "C" fn quota(_: This, total: *mut u64, free: *mut u64) -> bool {
    let all = 1_u64 << 30;
    give(total, all);
    give(free, all.saturating_sub(files().iter().map(|f| f.1).sum()));
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::tests::{alone, i32_at, mail};
    use crate::protocol::Session;
    use std::ptr::null_mut;

    #[test]
    fn names_stay_inside_the_folder() {
        for good in ["save.dat", "slots/1/save.dat", r"slots\1.dat", "сохранение 1.sav", "console.txt", ".hidden"] {
            assert!(inside(good).is_some(), "{good}");
        }
        for bad in ["", "../x", r"a\..\..\x", "/x", r"\x", "C:x", r"C:\x", "a//b", "a/.", "NUL", "nul.txt", "a/com1", "x.dat:stream", "x.", "x ", "a\nb", "a*"] {
            assert!(inside(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn a_save_from_writing_to_deleting() {
        let _one = alone();
        let root = std::env::temp_dir().join(format!("vaporust-cloud-{}", std::process::id()));
        game().session = Some(Session { app_id: 480, steam_id: 76561198000000000, steam_root: root.to_string_lossy().into_owned(), ..Default::default() });
        let (this, name) = (null_mut(), c"slots/one.dat".as_ptr());
        assert!(!exists(this, name) && write(this, name, b"hello".as_ptr(), 5));
        assert!(!write(this, c"../out.dat".as_ptr(), b"x".as_ptr(), 1));
        let mut to = [0_u8; 16];
        assert_eq!((read(this, name, to.as_mut_ptr(), 16), &to[..5], size(this, name)), (5, &b"hello"[..], 5));
        assert_eq!(read(this, name, to.as_mut_ptr(), 3), 3, "as much as there is room for");
        let call = read_later(this, name, 1, 100);
        let d = game().collect(call, READ).unwrap();
        assert_eq!((i32_at(&d, 8), i32_at(&d, 12), i32_at(&d, 16)), (OK, 1, 4));
        assert!(read_result(this, call, to.as_mut_ptr(), 4) && &to[..4] == b"ello");
        let h = stream_open(this, c"two.dat".as_ptr());
        assert!(stream_write(this, h, b"ab".as_ptr(), 2) && stream_write(this, h, b"c".as_ptr(), 1) && stream_close(this, h) && !stream_close(this, h));
        assert_eq!(count(this), 2);
        let mut n = 0;
        assert_eq!((read_text(name_and_size(this, 1, &mut n)).as_str(), n), ("two.dat", 3));
        assert!(delete(this, name) && !delete(this, name));
        assert_eq!(files().len(), 1, "no unfinished files are left");
        std::fs::remove_dir_all(&root).unwrap();
        game().session = None;
        mail();
    }
}
