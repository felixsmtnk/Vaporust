//! Small helpers shared by many modules: Windows folders, system programs,
//! text pieces of web pages, numbers from JSON, URL encoding, safe file names, links.

use std::path::PathBuf;

/// Locks that outlive a panic: a thread that failed while it held one must not take the window and every
/// other thread with it. The data behind them is whole values, so what was there last is still good.
pub trait Locked {
    type Data;
    fn locked(&self) -> std::sync::MutexGuard<'_, Self::Data>;
}

impl<T> Locked for std::sync::Mutex<T> {
    type Data = T;
    fn locked(&self) -> std::sync::MutexGuard<'_, T> {
        self.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

/// The same for locks with many readers.
pub trait Shared {
    type Data;
    fn reading(&self) -> std::sync::RwLockReadGuard<'_, Self::Data>;
    fn writing(&self) -> std::sync::RwLockWriteGuard<'_, Self::Data>;
}

impl<T> Shared for std::sync::RwLock<T> {
    type Data = T;
    fn reading(&self) -> std::sync::RwLockReadGuard<'_, T> {
        self.read().unwrap_or_else(std::sync::PoisonError::into_inner)
    }
    fn writing(&self) -> std::sync::RwLockWriteGuard<'_, T> {
        self.write().unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

/// A Windows "known folder" (Documents, Pictures...) where the user really has it:
/// it may be moved to OneDrive or another disk, so "%USERPROFILE%\Documents" is not enough.
#[cfg(windows)]
fn known_folder(id: &windows_sys::core::GUID) -> Option<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::System::Com::CoTaskMemFree;
    use windows_sys::Win32::UI::Shell::SHGetKnownFolderPath;
    let mut p: windows_sys::core::PWSTR = std::ptr::null_mut();
    // SAFETY: the function writes a buffer allocated by the shell; we read it up to the zero and free it.
    unsafe {
        let hr = SHGetKnownFolderPath(id, 0, std::ptr::null_mut(), &mut p);
        if hr < 0 || p.is_null() {
            if !p.is_null() {
                CoTaskMemFree(p as _);
            }
            return None;
        }
        let mut n = 0;
        while *p.add(n) != 0 {
            n += 1;
        }
        let s = std::ffi::OsString::from_wide(std::slice::from_raw_parts(p, n));
        CoTaskMemFree(p as _);
        Some(PathBuf::from(s))
    }
}

fn home_sub(name: &str) -> PathBuf {
    std::env::var_os("USERPROFILE").map(PathBuf::from).unwrap_or_default().join(name)
}

/// The "Documents" folder.
pub fn documents() -> PathBuf {
    #[cfg(windows)]
    if let Some(p) = known_folder(&windows_sys::Win32::UI::Shell::FOLDERID_Documents) {
        return p;
    }
    home_sub("Documents")
}

/// The desktop (may be moved, as to OneDrive).
pub fn desktop() -> Option<PathBuf> {
    #[cfg(windows)]
    return known_folder(&windows_sys::Win32::UI::Shell::FOLDERID_Desktop);
    #[cfg(not(windows))]
    None
}

/// The Start menu "Programs" folder (may be moved, as by company settings).
pub fn start_menu() -> Option<PathBuf> {
    #[cfg(windows)]
    return known_folder(&windows_sys::Win32::UI::Shell::FOLDERID_Programs);
    #[cfg(not(windows))]
    None
}

/// A value worked out in its own thread (folder sizes, archives): the window draws on and repaints
/// when it is ready.
pub struct Later<T>(std::sync::Arc<std::sync::OnceLock<T>>);

impl<T: Send + Sync + 'static> Later<T> {
    pub fn new(ctx: &eframe::egui::Context, f: impl FnOnce() -> T + Send + 'static) -> Self {
        let slot = std::sync::Arc::new(std::sync::OnceLock::new());
        let (s, ctx) = (slot.clone(), ctx.clone());
        std::thread::spawn(move || {
            let _ = s.set(f());
            ctx.request_repaint();
        });
        Later(slot)
    }

    pub fn get(&self) -> Option<&T> {
        self.0.get()
    }
}

/// The "Pictures" folder.
pub fn pictures() -> PathBuf {
    #[cfg(windows)]
    if let Some(p) = known_folder(&windows_sys::Win32::UI::Shell::FOLDERID_Pictures) {
        return p;
    }
    home_sub("Pictures")
}

/// Full path of a Windows program (cmd.exe, explorer.exe...). Started by a short name, Windows
/// would first look in the folder of Vaporust itself (often "Downloads", where anything may lie).
pub fn system_exe(name: &str) -> PathBuf {
    let win = std::env::var_os("SystemRoot").or_else(|| std::env::var_os("windir")).map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    if name.eq_ignore_ascii_case("explorer.exe") {
        return win.join(name);
    }
    if name.eq_ignore_ascii_case("powershell.exe") {
        return win.join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
    }
    win.join("System32").join(name)
}

/// The beginning of a text, at most `max` characters: cut between words, with "..." at the end.
pub fn excerpt(text: &str, max: usize) -> String {
    let Some((cut, _)) = text.char_indices().nth(max) else { return text.to_string() };
    let head = &text[..cut];
    // A text without spaces (Japanese, a long link) is cut where the limit is.
    let head = head.rfind(char::is_whitespace).filter(|i| *i > cut / 2).map_or(head, |i| &head[..i]);
    format!("{}...", head.trim_end_matches(|c: char| c.is_whitespace() || ",.;:-".contains(c)))
}

/// A page without its scripts and styles: they are code, not text.
pub fn without_scripts(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    loop {
        let next = ["<script", "<style"].iter().filter_map(|t| rest.find(t).map(|i| (i, *t))).min();
        let Some((i, tag)) = next else { break };
        out.push_str(&rest[..i]);
        // Two neighbouring words must not stick together.
        out.push(' ');
        let close = if tag == "<script" { "</script>" } else { "</style>" };
        rest = rest[i..].find(close).map_or("", |e| &rest[i + e + close.len()..]);
    }
    out.push_str(rest);
    out
}

/// The inside of a <div> whose opening tag has just ended: up to its own closing tag, not the first one.
pub fn div_inside(html: &str) -> &str {
    let (mut depth, mut at) = (1i32, 0);
    while let Some(i) = html[at..].find('<').map(|i| at + i) {
        let rest = &html[i..];
        if rest.starts_with("<div") {
            depth += 1;
        } else if rest.starts_with("</div") {
            depth -= 1;
            if depth == 0 {
                return &html[..i];
            }
        }
        at = i + 1;
    }
    html
}

/// Text between two markers (first occurrence).
pub fn between<'a>(s: &'a str, start: &str, end: &str) -> Option<&'a str> {
    let i = s.find(start)? + start.len();
    let j = s[i..].find(end)? + i;
    Some(&s[i..j])
}

/// The value of an attribute of an HTML tag, with its codes read: `attr("<a href=\"x\"", "href")`.
pub fn attr(tag: &str, name: &str) -> Option<String> {
    let key = format!("{name}=\"");
    // The name must begin a word: "src" is also the end of "data-src".
    let i = tag.match_indices(&key).map(|m| m.0).find(|i| *i == 0 || tag[..*i].ends_with(|c: char| c.is_whitespace()))? + key.len();
    Some(html_unescape(&tag[i..i + tag[i..].find('"')?]))
}

/// A number from JSON: Steam gives numbers both as numbers and as strings.
pub fn num(v: &serde_json::Value) -> u64 {
    v.as_u64().or_else(|| v.as_str().and_then(|s| s.trim().parse().ok())).unwrap_or(0)
}

/// Open a web address in the browser. Addresses often come from other people's pages: Windows would
/// just as well start a program or open a network folder for "file:", "search-ms:" and the like, so
/// only http(s) goes through.
pub fn open_url(ctx: &eframe::egui::Context, url: impl AsRef<str>) {
    let url = url.as_ref();
    if let Some(u) = web_url(url) {
        ctx.open_url(eframe::egui::OpenUrl::new_tab(u));
    } else if !url.is_empty() {
        crate::errlog::write("link", "refused an address that is not http(s)");
    }
}

fn web_url(url: &str) -> Option<String> {
    let u = url::Url::parse(url.trim()).ok()?;
    (matches!(u.scheme(), "http" | "https") && u.has_host()).then(|| u.to_string())
}

/// A file or folder name made from any text (a game's name): no characters Windows forbids, no dots
/// or spaces at the end, no device names (CON, NUL, COM1...), a reasonable length.
pub fn safe_filename(name: &str) -> String {
    let s: String = name.chars().map(|c| if "<>:\"/\\|?*".contains(c) || c.is_control() { '_' } else { c }).take(120).collect();
    let s = s.trim().trim_end_matches(['.', ' ']);
    if s.is_empty() {
        return "game".into();
    }
    let stem = s.split('.').next().unwrap_or(s).trim_end().to_ascii_uppercase();
    let port = |p: &str| stem.strip_prefix(p).is_some_and(|n| n.chars().count() == 1 && n.chars().all(|c| c.is_ascii_digit() || "¹²³".contains(c)));
    if matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$") || port("COM") || port("LPT") {
        return format!("_{s}");
    }
    s.to_string()
}

/// URL-encode a value (everything but letters, digits and -_.~).
/// "25.12.2026" by the clock of the computer.
pub fn fmt_date(unix: u64) -> String {
    use chrono::{Local, TimeZone};
    Local.timestamp_opt(unix as i64, 0).single().map(|t| t.format("%d.%m.%Y").to_string()).unwrap_or_default()
}

/// Seconds since 1970.
pub fn unix_now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

pub fn urlencode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// Decode HTML entities: &amp; &lt; &gt; &quot; &#39; &#NNN; &#xHH; &nbsp;.
pub fn html_unescape(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        // The ';' within the next 12 characters (by characters: a byte cut could split a letter).
        let Some(semi) = rest.char_indices().take(12).find(|(_, c)| *c == ';').map(|(i, _)| i) else {
            out.push('&');
            rest = &rest[1..];
            continue;
        };
        let ent = &rest[1..semi];
        let ch = match ent {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "nbsp" => Some(' '),
            _ if ent.starts_with("#x") || ent.starts_with("#X") => u32::from_str_radix(&ent[2..], 16).ok().and_then(char::from_u32),
            _ if ent.starts_with('#') => ent[1..].parse().ok().and_then(char::from_u32),
            _ => None,
        };
        match ch {
            Some(c) => {
                out.push(c);
                rest = &rest[semi + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// Read a file the user chose, at most `max` bytes: Ok(None) - it is larger (a video dropped into the
/// chat must not be read into memory whole just to be refused).
pub fn read_limited(path: &std::path::Path, max: u64) -> std::io::Result<Option<Vec<u8>>> {
    use std::io::Read;
    let mut data = Vec::new();
    std::fs::File::open(path)?.take(max + 1).read_to_end(&mut data)?;
    Ok((data.len() as u64 <= max).then_some(data))
}

/// Write a file via a temporary neighbor and rename: a crash or a power cut never leaves
/// a half-written file (Steam would stop seeing the game, settings would be lost).
/// The temporary name is unique (process number + counter, created only new), so two writers
/// never share it, and the data is flushed to the disk before the rename.
pub fn write_atomic(path: &std::path::Path, data: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    write_atomic_with(path, |f| f.write_all(data))
}

/// Copy `src` over `path` the same safe way as [`write_atomic`], without loading it into memory.
pub fn copy_atomic(src: &std::path::Path, path: &std::path::Path) -> std::io::Result<()> {
    let mut from = std::fs::File::open(src)?;
    write_atomic_with(path, |f| std::io::copy(&mut from, f).map(|_| ()))
}

/// The common part: a unique temporary neighbor, filled by `fill`, flushed to the disk, renamed.
fn write_atomic_with(path: &std::path::Path, fill: impl FnOnce(&mut std::fs::File) -> std::io::Result<()>) -> std::io::Result<()> {
    static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(format!(".vaporust-tmp-{}-{n}", std::process::id()));
    let tmp = PathBuf::from(tmp);
    let res = (|| {
        let mut f = std::fs::OpenOptions::new().write(true).create_new(true).open(&tmp)?;
        fill(&mut f)?;
        f.sync_all()?;
        drop(f);
        std::fs::rename(&tmp, path)
    })();
    if res.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    res
}

#[cfg(test)]
mod tests {
    #[test]
    fn large_files_are_refused() {
        let p = std::env::temp_dir().join(format!("vaporust_read_limited_{}", std::process::id()));
        std::fs::write(&p, [7u8; 100]).unwrap();
        assert_eq!(super::read_limited(&p, 100).unwrap().map(|d| d.len()), Some(100));
        assert!(super::read_limited(&p, 99).unwrap().is_none());
        std::fs::remove_file(&p).unwrap();
        assert!(super::read_limited(&p, 99).is_err());
    }

    use super::*;

    #[test]
    fn helpers() {
        assert_eq!(between("a<b>c</b>", "<b>", "</b>"), Some("c"));
        assert_eq!(num(&serde_json::json!("42")), 42);
        assert_eq!(num(&serde_json::json!(7)), 7);
        assert_eq!(urlencode("a b&ж"), "a%20b%26%D0%B6");
        assert_eq!(html_unescape("a &amp; b &quot;c&quot; &#39;d&#39; &#x41; &unknown; &"), "a & b \"c\" 'd' A &unknown; &");
        // Russian letters right after '&': no cut inside a letter.
        assert_eq!(html_unescape("&жжжжжжжжжжжж; ж&amp;"), "&жжжжжжжжжжжж; ж&");
        for (from, to) in [("Half-Life: Source", "Half-Life_ Source"), ("..", "game"), ("S.T.A.L.K.E.R.", "S.T.A.L.K.E.R"), ("nul", "_nul"), ("Com1.txt", "_Com1.txt"), ("Console", "Console"), ("a/b\\c", "a_b_c")] {
            assert_eq!(safe_filename(from), to);
        }
        assert!(web_url("https://steamcommunity.com/x").is_some());
        for bad in ["file:///C:/x", r"\\server\share", "ms-msdt:/id", "C:\\x.exe", "javascript:alert(1)", "/relative", ""] {
            assert_eq!(web_url(bad), None, "{bad}");
        }
        assert!(system_exe("cmd.exe").ends_with(r"System32\cmd.exe"));
        assert!(documents().is_absolute());
    }
}

