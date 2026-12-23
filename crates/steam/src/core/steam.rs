//! What Windows knows about the installed Steam client: its folder, its language, whether it runs.

use std::path::PathBuf;
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::{CloseHandle, ERROR_SUCCESS, INVALID_HANDLE_VALUE};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_SZ, RegGetValueW};

const STEAM_KEY: &str = r"Software\Valve\Steam";

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

/// A text value of a key of the current user.
fn read_string(key: &str, name: &str) -> Option<String> {
    let (key, name) = (wide(key), wide(name));
    let read = |buf: *mut u16, bytes: &mut u32| {
        // SAFETY: both names end with NUL; `buf` is null (then only the size is asked) or holds `bytes` bytes.
        let status = unsafe {
            RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), RRF_RT_REG_SZ, null_mut(), buf.cast(), bytes)
        };
        status == ERROR_SUCCESS
    };
    let mut bytes = 0u32;
    if !read(null_mut(), &mut bytes) || bytes == 0 {
        return None;
    }
    let mut buf = vec![0u16; (bytes as usize).div_ceil(2)];
    if !read(buf.as_mut_ptr(), &mut bytes) {
        return None;
    }
    let text = buf.get(..bytes as usize / 2)?;
    String::from_utf16(text.strip_suffix(&[0]).unwrap_or(text)).ok()
}

/// Steam's own folder.
pub fn steam_dir() -> Option<PathBuf> {
    let raw = read_string(STEAM_KEY, "SteamPath")?;
    let dir = PathBuf::from(raw.trim().replace('/', "\\"));
    dir.is_dir().then_some(dir)
}

/// The language of the Steam client, in Steam's own words ("russian").
pub fn client_language() -> Option<String> {
    let language = read_string(STEAM_KEY, "Language")?.trim().to_ascii_lowercase();
    (!language.is_empty()).then_some(language)
}

/// Whether the Steam client runs. The number it leaves in the registry outlives a crash, so the
/// list of processes is asked instead.
pub fn is_running() -> bool {
    process_running("steam.exe")
}

fn process_running(exe: &str) -> bool {
    // SAFETY: plain calls of the ToolHelp API; the entry says its own size, the handle is closed once.
    unsafe {
        let list = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if list == INVALID_HANDLE_VALUE {
            return false;
        }
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
        let mut found = false;
        let mut more = Process32FirstW(list, &mut entry) != 0;
        while more && !found {
            let len = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(entry.szExeFile.len());
            found = String::from_utf16_lossy(&entry.szExeFile[..len]).eq_ignore_ascii_case(exe);
            more = Process32NextW(list, &mut entry) != 0;
        }
        CloseHandle(list);
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_this_process_and_no_made_up_one() {
        let me = std::env::current_exe().unwrap();
        let me = me.file_name().unwrap().to_string_lossy().to_uppercase();
        assert!(process_running(&me));
        assert!(!process_running("vaporust-no-such-program.exe"));
    }

    #[test]
    fn a_missing_value_is_none() {
        assert_eq!(read_string(r"Software\VaporustNoSuchKey", "Nothing"), None);
        assert_eq!(read_string("Environment", "VaporustNoSuchValue"), None);
    }
}
