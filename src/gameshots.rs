//! Screenshots a game on the own steamclient asks for (ISteamScreenshots): saved where Steam keeps
//! them (`userdata\<account>\760\remote\<game>\screenshots`), so both "My screenshots" here and Steam
//! show them.

use crate::steamdll::protocol::Shot;
use image::RgbImage;
use std::path::{Path, PathBuf};

const THUMBNAIL: u32 = 200;
/// A picture file larger than this is not a screenshot.
const LONGEST_FILE: u64 = 64 << 20;

/// `pid` - the process of the game that asks.
pub fn save(shot: Shot, me: u64, appid: u32, pid: u32) -> Result<PathBuf, String> {
    let steam = crate::local::find_steam().ok_or("no Steam folder")?;
    let picture = match shot {
        Shot::Window => window_of(pid).ok_or("the window of the game was not found")?,
        Shot::Rgb { width, height, data } => RgbImage::from_raw(width, height, data).ok_or("a wrong size")?,
        Shot::File(path) => {
            let data = crate::util::read_limited(Path::new(&path), LONGEST_FILE).map_err(|e| e.to_string())?.ok_or("too large a file")?;
            crate::imgload::decode_limited(&data)?.to_rgb8()
        }
    };
    let account = (me & 0xFFFF_FFFF).to_string();
    let dir = steam.dir.join("userdata").join(account).join("760").join("remote").join(appid.to_string()).join("screenshots");
    save_in(&dir, picture)
}

fn save_in(dir: &Path, picture: RgbImage) -> Result<PathBuf, String> {
    let (w, h) = picture.dimensions();
    if w == 0 || h == 0 {
        return Err("an empty picture".into());
    }
    let thumbnails = dir.join("thumbnails");
    std::fs::create_dir_all(&thumbnails).map_err(|e| e.to_string())?;
    // As Steam names them: the time and a number.
    let time = chrono::Local::now().format("%Y%m%d%H%M%S");
    let name = (1..).map(|n| format!("{time}_{n}.jpg")).find(|n| !dir.join(n).exists()).unwrap_or_default();
    let small_w = THUMBNAIL.min(w);
    let small = image::imageops::thumbnail(&picture, small_w, (h as u64 * small_w as u64 / w as u64).max(1) as u32);
    write_jpeg(&dir.join(&name), &picture)?;
    write_jpeg(&thumbnails.join(&name), &small)?;
    Ok(dir.join(name))
}

fn write_jpeg(path: &Path, picture: &RgbImage) -> Result<(), String> {
    let mut data = Vec::new();
    let encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut data, 92);
    picture.write_with_encoder(encoder).map_err(|e| e.to_string())?;
    crate::util::write_atomic(path, &data).map_err(|e| e.to_string())
}

/// The picture of the largest window of a process, without its frame. Other windows above it do not
/// get into it.
fn window_of(pid: u32) -> Option<RgbImage> {
    use windows_sys::Win32::Foundation::{HWND, LPARAM, RECT};
    use windows_sys::Win32::UI::WindowsAndMessaging::{EnumWindows, GetClientRect, GetWindowThreadProcessId, IsWindowVisible};

    struct Best(u32, HWND, i32, i32);
    unsafe extern "system" fn each(window: HWND, best: LPARAM) -> i32 {
        // SAFETY: `best` is the address given to EnumWindows below, which calls this only while it runs.
        let best = unsafe { &mut *(best as *mut Best) };
        let (mut pid, mut r) = (0, RECT { left: 0, top: 0, right: 0, bottom: 0 });
        // SAFETY: the places for the answers are ours; a window that has closed gives 0.
        let theirs = unsafe { GetWindowThreadProcessId(window, &mut pid) != 0 && pid == best.0 && IsWindowVisible(window) != 0 && GetClientRect(window, &mut r) != 0 };
        if theirs && r.right as i64 * r.bottom as i64 > best.2 as i64 * best.3 as i64 {
            *best = Best(pid, window, r.right, r.bottom);
        }
        1
    }
    let mut best = Best(pid, std::ptr::null_mut(), 0, 0);
    // SAFETY: `best` outlives the call, and nothing else touches it meanwhile.
    unsafe { EnumWindows(Some(each), &raw mut best as LPARAM) };
    let Best(_, window, w, h) = best;
    (w > 0 && h > 0).then(|| capture(window, w, h)).flatten()
}

fn capture(window: windows_sys::Win32::Foundation::HWND, w: i32, h: i32) -> Option<RgbImage> {
    use windows_sys::Win32::Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleBitmap, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, GetDIBits, ReleaseDC, SelectObject,
    };
    use windows_sys::Win32::Storage::Xps::{PW_CLIENTONLY, PrintWindow};
    use windows_sys::Win32::UI::WindowsAndMessaging::PW_RENDERFULLCONTENT;

    let mut points = vec![0_u8; w as usize * h as usize * 4];
    // SAFETY: a plain C structure: all zeros is a valid value of it.
    let mut info: BITMAPINFO = unsafe { std::mem::zeroed() };
    info.bmiHeader = BITMAPINFOHEADER {
        biSize: size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: w,
        // From the top down.
        biHeight: -h,
        biPlanes: 1,
        biBitCount: 32,
        biCompression: BI_RGB,
        ..info.bmiHeader
    };
    // Deleting nothing is allowed, so a failure in the middle needs no steps of its own.
    // SAFETY: `points` holds w * h points of 4 bytes, as the header says; everything made here is freed here.
    let lines = unsafe {
        let screen = GetDC(std::ptr::null_mut());
        let memory = CreateCompatibleDC(screen);
        let bitmap = CreateCompatibleBitmap(screen, w, h);
        let before = SelectObject(memory, bitmap);
        let drawn = PrintWindow(window, memory, PW_CLIENTONLY | PW_RENDERFULLCONTENT) != 0;
        SelectObject(memory, before);
        let lines = if drawn { GetDIBits(memory, bitmap, 0, h as u32, points.as_mut_ptr().cast(), &mut info, DIB_RGB_COLORS) } else { 0 };
        DeleteObject(bitmap);
        DeleteDC(memory);
        ReleaseDC(std::ptr::null_mut(), screen);
        lines
    };
    // Exclusive full screen gives only black.
    if lines != h || points.as_chunks::<4>().0.iter().all(|p| p[..3] == [0, 0, 0]) {
        return None;
    }
    RgbImage::from_raw(w as u32, h as u32, points.as_chunks::<4>().0.iter().flat_map(|p| [p[2], p[1], p[0]]).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_and_its_thumbnail() {
        let dir = std::env::temp_dir().join(format!("vaporust-gameshots-{}", std::process::id()));
        let first = save_in(&dir, RgbImage::new(640, 360)).unwrap();
        let second = save_in(&dir, RgbImage::new(100, 1)).unwrap();
        assert_ne!(first, second);
        let name = first.file_name().unwrap().to_string_lossy().into_owned();
        assert!(name.len() == "20261108142500_1.jpg".len() && name.ends_with("_1.jpg"), "{name}");
        let small = image::open(dir.join("thumbnails").join(&name)).unwrap();
        assert_eq!((small.width(), small.height()), (200, 112));
        assert!(save_in(&dir, RgbImage::new(0, 0)).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(window_of(u32::MAX).is_none());
    }
}
