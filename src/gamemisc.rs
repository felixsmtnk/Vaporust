//! Game page extras: own note for a game, a desktop shortcut and launching a game from the shortcut
//! (`vaporust.exe --run <appid>`): if Vaporust is already open, the second instance only passes
//! the game id to it via a request file and exits right away.

use crate::LauncherApp;
use eframe::egui;
use std::path::PathBuf;

/// Shortcut command-line argument: `--run <appid>`.
pub const RUN_ARG: &str = "--run";

/// "Launch the game" request file next to the Vaporust log.
fn request_path() -> Option<PathBuf> {
    Some(crate::errlog::path()?.parent()?.join("run_request.txt"))
}

/// Game id from the command line (`--run 70`).
pub fn run_arg() -> Option<u32> {
    let args: Vec<String> = std::env::args().collect();
    let i = args.iter().position(|a| a == RUN_ARG)?;
    args.get(i + 1)?.parse().ok()
}

/// Call at the start of main. With `--run`: write the request; if Vaporust is already running - true
/// (this instance must exit right away, the open one will launch the game).
pub fn hand_over_run() -> bool {
    let Some(appid) = run_arg() else { return false };
    if let Some(p) = request_path() {
        let _ = std::fs::create_dir_all(p.parent().unwrap_or(&p));
        let _ = crate::util::write_atomic(&p, appid.to_string().as_bytes());
    }
    let running = another_instance();
    if running {
        run_event(true);
    }
    running
}

/// The running Vaporust sleeps when nothing happens (up to 15 s in light mode): the second one wakes
/// it with a named event. `signal` - wake; otherwise wait for a wake-up call (blocks its thread).
#[cfg(windows)]
fn run_event(signal: bool) {
    use windows_sys::Win32::System::Threading::{CreateEventW, SetEvent, WaitForSingleObject, INFINITE};
    let name: Vec<u16> = format!("Local\\Vaporust-run-{}", instance_tag()).encode_utf16().chain(Some(0)).collect();
    unsafe {
        // Resets itself; never closed: used until the process exits.
        let h = CreateEventW(std::ptr::null(), 0, 0, name.as_ptr());
        if h.is_null() {
            return;
        }
        if signal {
            SetEvent(h);
        } else {
            static WAIT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
            WaitForSingleObject(*WAIT.get_or_init(|| h as usize) as _, INFINITE);
        }
    }
}

#[cfg(not(windows))]
fn run_event(_signal: bool) {
    std::thread::sleep(std::time::Duration::from_secs(3600));
}

/// Wake the window when a shortcut asks to start a game.
pub fn watch_requests(ctx: &egui::Context) {
    let ctx = ctx.clone();
    std::thread::spawn(move || loop {
        run_event(false);
        ctx.request_repaint();
    });
}

/// A game chosen in the tray menu (0 - none): started without opening the window.
static FROM_TRAY: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

pub fn run_from_tray(appid: u32) {
    FROM_TRAY.store(appid, std::sync::atomic::Ordering::Relaxed);
    run_event(true);
}

/// One name per data folder: a portable copy has its own run_request.txt, so it must not hand a
/// shortcut request to a normal copy that reads another folder (and the other way round).
fn instance_tag() -> String {
    crate::errlog::path()
        .map(|p| {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            p.to_string_lossy().to_lowercase().hash(&mut h);
            format!("{:x}", h.finish())
        })
        .unwrap_or_default()
}

/// Whether another Vaporust is already running (named mutex per user session).
#[cfg(windows)]
fn another_instance() -> bool {
    use windows_sys::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
    use windows_sys::Win32::System::Threading::CreateMutexW;
    let name: Vec<u16> = format!("Local\\Vaporust-running-{}", instance_tag()).encode_utf16().chain(Some(0)).collect();
    // The mutex lives until the process exits: we do not close it.
    let h = unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
    !h.is_null() && unsafe { GetLastError() } == ERROR_ALREADY_EXISTS
}

#[cfg(not(windows))]
fn another_instance() -> bool {
    false
}

/// Mark this instance as running (so the next one with `--run` passes the request to it).
pub fn mark_running() {
    let _ = another_instance();
}

impl LauncherApp {
    /// The tray menu: the last played games, and the start of one chosen there.
    pub(crate) fn tray_recent_tick(&mut self, ctx: &egui::Context, net: &crate::net::NetState) {
        let asked = FROM_TRAY.swap(0, std::sync::atomic::Ordering::Relaxed);
        if asked != 0 {
            self.start(asked, ctx);
        }
        let key = self.row_map_key();
        if self.tray_recent_key == Some(key) {
            return;
        }
        self.tray_recent_key = Some(key);
        let hidden: Vec<u32> = net.collections.as_deref().and_then(|l| l.iter().find(|c| c.id == "hidden")).map(|c| c.apps.clone()).unwrap_or_default();
        let map = self.row_map(net);
        let mut last: Vec<_> = map.values().filter(|r| r.ready && r.last_played > 0 && !hidden.contains(&r.appid)).collect();
        last.sort_by_key(|r| (std::cmp::Reverse(r.last_played), r.appid));
        crate::tray::set_recent(last.iter().take(5).map(|r| (r.appid, r.name.clone())).collect());
    }

    /// Once per second: there is a request to launch a game (from a shortcut) - show the window and launch.
    pub(crate) fn run_request_tick(&mut self, ctx: &egui::Context) {
        let due = self.run_check.is_none_or(|t| t.elapsed() >= std::time::Duration::from_millis(300));
        if !due {
            // A wake-up call may have come right after the last look.
            ctx.request_repaint_after(std::time::Duration::from_millis(300));
        }
        // Waits for the first scan of Steam games; with none at all, non-Steam shortcuts work anyway.
        if !due || (self.games.is_empty() && self.settings.custom_games.is_empty()) {
            return;
        }
        self.run_check = Some(std::time::Instant::now());
        let Some(p) = request_path() else { return };
        let Ok(text) = std::fs::read_to_string(&p) else { return };
        let _ = std::fs::remove_file(&p);
        let Ok(appid) = text.trim().parse::<u32>() else { return };
        crate::tray::show_main();
        self.close_extras(crate::View::Library);
        self.view = crate::View::Library;
        self.lib_page = Some(appid);
        self.start(appid, ctx);
        ctx.request_repaint_after(std::time::Duration::from_secs(1));
    }

    /// Window for the own note to a game.
    pub(crate) fn note_dialog(&mut self, ctx: &egui::Context) {
        let Some((appid, name, mut text)) = self.note_edit.take() else { return };
        let mut keep = !crate::theme::esc(ctx); // Esc - cancel
        crate::theme::win(trf!("Заметка: {name}", "Note: {name}"), 440.0)
            .show(ctx, |ui| {
                ui.weak(tr!("Видна только вам: например, где вы остановились или настройки. Хранится открытым текстом в файле настроек - не пишите сюда пароли.", "Only you see it: for example where you stopped or settings. Kept as plain text in the settings file - do not put passwords here."));
                ui.add(egui::TextEdit::multiline(&mut text).desired_rows(4).desired_width(360.0));
                crate::theme::dialog_buttons(ui, |ui| {
                    if crate::theme::accent_button(ui, tr!("Сохранить", "Save")).clicked() {
                        if text.trim().is_empty() {
                            self.settings.game_notes.remove(&appid);
                        } else {
                            self.settings.game_notes.insert(appid, text.trim().to_string());
                        }
                        keep = false;
                    }
                    if ui.button(tr!("Отмена", "Cancel")).clicked() {
                        keep = false;
                    }
                });
            });
        if keep {
            self.note_edit = Some((appid, name, text));
        }
    }

    /// "Custom artwork": the game's cover, background, logo and icon from your own files (like
    /// Steam's "Set custom artwork"). Pictures set in Steam itself (its grid folder) are used too,
    /// when Vaporust has none of its own.
    pub(crate) fn art_dialog(&mut self, ctx: &egui::Context) {
        let Some((appid, name)) = self.art_edit.clone() else { return };
        let mut keep = !crate::theme::esc(ctx);
        let mut changed = false;
        crate::theme::win(trf!("Свои картинки: {name}", "Custom artwork: {name}"), 440.0)
            .show(ctx, |ui| {
                changed = art_grid(ui, &mut self.settings.custom_art, appid);
                ui.add_space(6.0);
                if ui.button(tr!("Готово", "Done")).clicked() {
                    keep = false;
                }
            });
        if changed {
            crate::covers::sync_custom(&self.settings.custom_art);
            self.covers.forget(appid);
        }
        if !keep {
            self.art_edit = None;
        }
    }

    /// Desktop shortcut: launches the game through Vaporust (`vaporust.exe --run <appid>`),
    /// the icon comes from the game's exe (if found), otherwise Vaporust's.
    pub(crate) fn make_shortcut(&mut self, appid: u32, name: &str) {
        self.make_shortcuts(appid, name, DESKTOP_LINK, true);
    }

    /// The same in the chosen places. `tell` - also when it went well.
    pub(crate) fn make_shortcuts(&mut self, appid: u32, name: &str, places: u8, tell: bool) {
        let Ok(exe) = std::env::current_exe() else { return };
        // Icon: exe of a non-Steam game or the first exe in the Steam game folder.
        let icon = if crate::custom::is_custom(appid) {
            crate::custom::exe_of(appid).map(PathBuf::from)
        } else {
            self.games.iter().find(|g| g.appid == appid).and_then(|g| first_exe(&g.dir))
        }
        .unwrap_or_else(|| exe.clone());
        let file_name = crate::util::safe_filename(name);
        // PowerShell takes a second or more to start: not in the window's thread.
        std::thread::spawn(move || {
            let args = format!("{RUN_ARG} {appid}");
            let made = link_folders(places).iter().try_for_each(|dir| create_lnk(dir, &exe, &args, &icon, &file_name));
            let text = match made {
                Ok(()) if !tell => return,
                Ok(()) => trf!("Ярлык «{file_name}» создан на рабочем столе.", "Shortcut \"{file_name}\" created on the desktop."),
                Err(e) => {
                    crate::errlog::write(tr!("ярлык", "shortcut"), &e);
                    trf!("Не удалось создать ярлык: {e}", "Could not create the shortcut: {e}")
                }
            };
            // Right away (also while a game runs, when the status line is launch progress).
            crate::popup::push(crate::popup::Kind::Info, "Vaporust", text);
        });
    }
}

/// Places for a shortcut.
pub const DESKTOP_LINK: u8 = 1;
pub const MENU_LINK: u8 = 2;

/// The desktop and the "Steam" folder of the Start menu, where Steam puts its own ones.
fn link_folders(places: u8) -> Vec<PathBuf> {
    let desktop = crate::util::desktop().filter(|_| places & DESKTOP_LINK != 0);
    let menu = crate::util::start_menu().filter(|_| places & MENU_LINK != 0).map(|m| m.join("Steam"));
    desktop.into_iter().chain(menu).collect()
}

/// Whether a shortcut file starts this game through Vaporust. A .lnk keeps its arguments as UTF-16.
fn is_our_link(lnk: &[u8], appid: u32) -> bool {
    let want: Vec<u8> = format!("{RUN_ARG} {appid}").encode_utf16().flat_map(u16::to_le_bytes).collect();
    lnk.windows(want.len()).enumerate().any(|(i, w)| w == want && !lnk.get(i + want.len()).is_some_and(|b| b.is_ascii_digit()))
}

/// The shortcuts of an uninstalled game go with it (only those made by Vaporust).
pub fn remove_shortcuts(appid: u32, name: &str) {
    let file = format!("{}.lnk", crate::util::safe_filename(name));
    for p in link_folders(DESKTOP_LINK | MENU_LINK).iter().map(|d| d.join(&file)) {
        if std::fs::metadata(&p).is_ok_and(|m| m.len() < 65536) && std::fs::read(&p).is_ok_and(|b| is_our_link(&b, appid)) {
            let _ = std::fs::remove_file(&p);
        }
    }
}

/// First .exe in the root of the game folder (for the shortcut icon), excluding service installers.
fn first_exe(dir: &std::path::Path) -> Option<PathBuf> {
    let mut exes: Vec<PathBuf> = std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("exe")))
        .filter(|p| {
            let n = p.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
            !["unins", "setup", "crash", "redist", "vc_redist", "dxsetup", "launcherpatch"].iter().any(|s| n.contains(s))
        })
        .collect();
    // The largest exe is usually the game itself.
    exes.sort_by_key(|p| std::cmp::Reverse(std::fs::metadata(p).map(|m| m.len()).unwrap_or(0)));
    exes.into_iter().next()
}

/// Create a .lnk in a folder via WScript.Shell (PowerShell without a window). Paths and the name
/// are passed via environment variables - so quotes and Russian letters need no escaping.
#[cfg(windows)]
fn create_lnk(dir: &std::path::Path, target: &std::path::Path, args: &str, icon: &std::path::Path, name: &str) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let script = "$s=(New-Object -ComObject WScript.Shell).CreateShortcut((Join-Path $env:VP_DIR ($env:VP_NAME + '.lnk'))); \
                  $s.TargetPath=$env:VP_TARGET; $s.Arguments=$env:VP_ARGS; \
                  if (-not $env:VP_ICON.Contains(',')) { $s.IconLocation=$env:VP_ICON + ',0' }; \
                  $s.WorkingDirectory=(Split-Path $env:VP_TARGET); $s.Save()";
    let out = crate::http::command(crate::util::system_exe("powershell.exe"))
        .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", script])
        .env("VP_DIR", dir)
        .env("VP_NAME", name)
        .env("VP_TARGET", target)
        .env("VP_ARGS", args)
        .env("VP_ICON", icon)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().chars().take(300).collect())
    }
}

#[cfg(not(windows))]
fn create_lnk(_d: &std::path::Path, _t: &std::path::Path, _a: &str, _i: &std::path::Path, _n: &str) -> Result<(), String> {
    Err(tr!("только Windows", "Windows only").into())
}

/// The rows of "Custom artwork": a dialog and a section of the game properties. True - something changed.
pub(crate) fn art_grid(ui: &mut egui::Ui, art: &mut std::collections::BTreeMap<u32, [Option<String>; 4]>, appid: u32) -> bool {
    let mut changed = false;
    ui.weak(tr!(
        "Файлы PNG, JPG или WEBP с вашего компьютера. Картинки, заданные в самом Steam, тоже подхватываются.",
        "PNG, JPG or WEBP files from your computer. Pictures set in Steam itself are picked up too."
    ));
    ui.add_space(6.0);
    let kinds = [
        (tr!("Обложка", "Cover"), tr!("600x900", "600x900")),
        (tr!("Фон страницы", "Background"), tr!("3840x1240", "3840x1240")),
        (tr!("Логотип", "Logo"), tr!("прозрачный PNG", "transparent PNG")),
        (tr!("Значок", "Icon"), tr!("квадратный", "square")),
    ];
    for (k, (label, size)) in kinds.iter().enumerate() {
        let cur = art.get(&appid).and_then(|a| a[k].clone());
        let shown = cur
            .as_deref()
            .and_then(|p| std::path::Path::new(p).file_name())
            .map(|f| f.to_string_lossy().to_string())
            .unwrap_or_else(|| tr!("как в Steam", "as in Steam").to_string());
        crate::settingsui::item(ui, label, &format!("{shown} · {}", trf!("лучший размер: {size}", "best size: {size}")), |ui| {
            if ui.button(tr!("Выбрать...", "Choose...")).clicked() {
                if let Some(f) = rfd::FileDialog::new().add_filter(tr!("Картинки", "Pictures"), &["png", "jpg", "jpeg", "webp"]).pick_file() {
                    let e = art.entry(appid).or_default();
                    e[k] = Some(f.to_string_lossy().to_string());
                    changed = true;
                }
            }
            if cur.is_some() && ui.button(tr!("Сбросить", "Reset")).clicked() {
                if let Some(e) = art.get_mut(&appid) {
                    e[k] = None;
                    if e.iter().all(Option::is_none) {
                        art.remove(&appid);
                    }
                }
                changed = true;
            }
        });
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn shortcut_is_known_as_ours() {
        let dir = std::env::temp_dir().join(format!("vaporust_lnk_{}", std::process::id()));
        let exe = std::env::current_exe().unwrap();
        create_lnk(&dir, &exe, &format!("{RUN_ARG} 48000"), &exe, "Игра").unwrap();
        let lnk = std::fs::read(dir.join("Игра.lnk")).unwrap();
        assert!(is_our_link(&lnk, 48000));
        assert!(!is_our_link(&lnk, 4800), "a part of the number is another game");
        assert!(!is_our_link(&lnk, 70));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
