//! The few calls to Windows.

use std::ffi::{CString, c_void};

#[link(name = "kernel32")]
unsafe extern "system" {
    fn LoadLibraryExW(name: *const u16, file: *mut c_void, flags: u32) -> *mut c_void;
    fn GetProcAddress(module: *mut c_void, name: *const std::ffi::c_char) -> *mut c_void;
}

#[link(name = "advapi32")]
unsafe extern "system" {
    fn RegGetValueW(key: isize, sub: *const u16, value: *const u16, flags: u32, kind: *mut u32, data: *mut c_void, len: *mut u32) -> i32;
}

#[link(name = "shell32")]
unsafe extern "system" {
    fn ShellExecuteW(window: *mut c_void, verb: *const u16, file: *const u16, args: *const u16, dir: *const u16, show: i32) -> *mut c_void;
}

const HKEY_CURRENT_USER: isize = 0x8000_0001_u32 as i32 as isize;
const RRF_RT_REG_SZ: u32 = 2;
/// The DLL's own dependencies are looked for next to it.
const LOAD_WITH_ALTERED_SEARCH_PATH: u32 = 8;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

fn steam_folder() -> Option<String> {
    let (key, value) = (wide(r"Software\Valve\Steam"), wide("SteamPath"));
    let mut buf = [0_u16; 1024];
    let mut len = size_of_val(&buf) as u32;
    let r = unsafe { RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), value.as_ptr(), RRF_RT_REG_SZ, std::ptr::null_mut(), buf.as_mut_ptr().cast(), &mut len) };
    let text = buf.split(|c| *c == 0).next()?;
    (r == 0 && !text.is_empty()).then(|| String::from_utf16_lossy(text))
}

/// Valve's steamclient64.dll, 0 - there is none.
pub fn load_valves() -> usize {
    let Some(dir) = steam_folder() else { return 0 };
    let path = wide(&format!(r"{}\steamclient64.dll", dir.replace('/', r"\")));
    unsafe { LoadLibraryExW(path.as_ptr(), std::ptr::null_mut(), LOAD_WITH_ALTERED_SEARCH_PATH) as usize }
}

/// The address of an export, 0 - there is none.
pub fn export(module: usize, name: &str) -> usize {
    match CString::new(name) {
        Ok(name) if module != 0 => unsafe { GetProcAddress(module as *mut c_void, name.as_ptr()) as usize },
        _ => 0,
    }
}

/// Pages do not follow one another faster: a game that asks in a loop must not fill the browser.
const BETWEEN_PAGES: std::time::Duration = std::time::Duration::from_secs(3);

/// A page in the browser. Only sites: anything else would start a program.
pub fn open_page(url: &str) {
    static LAST: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return;
    }
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if last.is_some_and(|t| t.elapsed() < BETWEEN_PAGES) {
        return;
    }
    *last = Some(std::time::Instant::now());
    // Tests call every method there is: the browser stays closed.
    if cfg!(not(test)) {
        let (verb, url) = (wide("open"), wide(url));
        unsafe { ShellExecuteW(std::ptr::null_mut(), verb.as_ptr(), url.as_ptr(), std::ptr::null(), std::ptr::null(), 1) };
    }
}
