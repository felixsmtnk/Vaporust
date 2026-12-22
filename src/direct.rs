//! Launching games without Steam - for games without Steam protection (DRM-free).
//!
//! What to launch comes from Steam's launch table (PICS config/launch via Aurelia):
//! exe, arguments, working folder, OS. The table is remembered in settings so that
//! the game also starts without internet. Achievements, cloud and playtime do not work
//! without Steam - the "Properties" window warns about this.

use crate::net::{Cmd, NetState};
use crate::{launchopts, LauncherApp};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

/// How to launch the game directly (from Steam's launch table).
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct LaunchSpec {
    /// Exe relative to the game folder.
    pub exe: String,
    pub args: String,
    /// Working folder relative to the game folder (empty - the exe folder).
    pub workdir: String,
}

/// One way to start a game from Steam's launch table.
#[derive(Clone, Debug)]
pub struct Choice {
    pub id: String,
    pub label: String,
    pub spec: LaunchSpec,
}

/// The Windows entries of Steam's launch table, the best one (the main "0") first.
pub fn choices(options: &[aurelia::steam_client::LaunchOptionInfo]) -> Vec<Choice> {
    let mine = if cfg!(target_pointer_width = "64") { "64" } else { "32" };
    // Smaller is better: own bitness, unspecified, 32 bit; 64 bit on a 32-bit system is not allowed.
    let arch_rank = |a: &str| match a {
        a if a == mine => Some(0),
        "" => Some(1),
        "32" => Some(2),
        _ => None,
    };
    let mut fit: Vec<_> = options
        .iter()
        .filter(|o| {
            !o.executable.is_empty()
                && (o.oslist.is_empty() || o.oslist.contains("windows"))
                && o.executable.to_lowercase().ends_with(".exe")
        })
        .filter_map(|o| arch_rank(&o.osarch).map(|r| (r, o)))
        .collect();
    // Normal launch (type default/empty) comes before special modes; Steam's order is kept.
    fit.sort_by_key(|(r, o)| (*r, !(o.launch_type.is_empty() || o.launch_type == "default")));
    let mut out: Vec<Choice> = Vec::new();
    for (_, o) in fit {
        let spec = LaunchSpec { exe: o.executable.clone(), args: o.arguments.clone(), workdir: o.working_dir.clone() };
        if out.iter().any(|c| c.spec == spec) {
            continue;
        }
        let command = format!("{} {}", spec.exe, spec.args).trim().to_string();
        let label = if o.description.trim().is_empty() { command } else { format!("{} ({command})", o.description.trim()) };
        out.push(Choice { id: o.id.clone(), label, spec });
    }
    out
}

/// The entry chosen in "Properties", otherwise the main one.
pub fn chosen(choices: &[Choice], id: Option<&String>) -> Option<LaunchSpec> {
    choices.iter().find(|c| Some(&c.id) == id).or(choices.first()).map(|c| c.spec.clone())
}

/// Path inside the game folder (Steam writes paths with both \ and /).
fn join(dir: &Path, rel: &str) -> PathBuf {
    // ".", ".." and drive letters are dropped: a path from the launch table never leaves the game folder.
    rel.split(['\\', '/']).filter(|p| !p.is_empty() && *p != "." && *p != ".." && !p.contains(':')).fold(dir.to_path_buf(), |p, s| p.join(s))
}

/// Split an argument string (quotes are respected).
pub(crate) fn split_args(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let (mut cur, mut quoted) = (String::new(), false);
    for c in s.chars() {
        match c {
            '"' => quoted = !quoted,
            c if c.is_whitespace() && !quoted => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            c => cur.push(c),
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// Arguments: from Steam's table plus the user's launch options. "%command%"
/// (Steam's form "something %command% more") - we take the part after it.
pub fn build_args(spec_args: &str, user: &str) -> Vec<String> {
    let user = match user.split_once("%command%") {
        Some((_, after)) => after,
        None => user,
    };
    let mut v = split_args(spec_args);
    v.extend(split_args(user));
    v
}

// ---------- Protection check (can it run without Steam) ----------

/// What was found in the game files and on the store page.
#[derive(Clone, Debug, Default)]
pub struct DrmReport {
    /// Exes wrapped with Steam protection (SteamStub: a ".bind" section in the file) - will not run without Steam.
    pub steamstub: Vec<String>,
    /// The folder has steam_api(64).dll: the game talks to Steam (may relaunch through
    /// it, run without achievements, or not start).
    pub steam_api: bool,
    /// How many exes were checked.
    pub exes: usize,
    /// Store note about third-party protection (Denuvo and the like).
    pub drm_notice: Option<String>,
    /// Requires a third-party account (EA, Ubisoft...).
    pub account_notice: Option<String>,
}

impl DrmReport {
    /// Summary in one line and whether it works without Steam (Some(true) - yes, Some(false) - no, None - maybe).
    pub fn verdict(&self) -> (Option<bool>, String) {
        if !self.steamstub.is_empty() {
            return (Some(false), tr!("Защита Steam (SteamStub): без Steam игра не запустится.", "Steam protection (SteamStub): the game will not start without Steam.").into());
        }
        if self.drm_notice.is_some() {
            return (Some(false), tr!("Сторонняя защита: она проверяет покупку через Steam, без Steam игра не запустится.", "Third-party protection: it checks the purchase through Steam, the game will not start without Steam.").into());
        }
        if self.account_notice.is_some() {
            return (None, tr!("Игре нужен сторонний аккаунт или лаунчер: без Steam может не запуститься. Попробуйте.", "The game needs a third-party account or launcher: it may not start without Steam. Try it.").into());
        }
        if self.steam_api {
            return (
                None,
                tr!("Защиты Steam нет, но игра обращается к Steam (steam_api.dll): может перезапуститься \
                 через Steam, запуститься без достижений или не запуститься. Попробуйте.", "No Steam protection, but the game talks to Steam (steam_api.dll): it may restart through Steam, run without achievements or not start. Try it.")
                    .into(),
            );
        }
        (Some(true), tr!("Защиты не найдено: игра должна запускаться без Steam.", "No protection found: the game should run without Steam.").into())
    }
}

/// Whether the exe has a ".bind" section (SteamStub wrapper). Only the file header is read.
pub fn has_steamstub(exe: &Path) -> bool {
    use std::io::Read;
    let Ok(mut f) = std::fs::File::open(exe) else { return false };
    let mut buf = vec![0u8; 8192];
    let Ok(n) = f.read(&mut buf) else { return false };
    let b = &buf[..n];
    let u16_at = |o: usize| b.get(o..o + 2).map(|s| u16::from_le_bytes([s[0], s[1]]) as usize);
    let u32_at = |o: usize| b.get(o..o + 4).map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]) as usize);
    if b.get(0..2) != Some(b"MZ") {
        return false;
    }
    let Some(pe) = u32_at(0x3C) else { return false };
    if b.get(pe..pe + 4) != Some(b"PE\0\0") {
        return false;
    }
    let (Some(count), Some(opt)) = (u16_at(pe + 6), u16_at(pe + 20)) else { return false };
    let table = pe + 24 + opt;
    (0..count.min(96)).any(|i| b.get(table + i * 40..table + i * 40 + 8).is_some_and(|name| name.starts_with(b".bind")))
}

/// Check the game files: all exes up to 4 folders deep and steam_api.
pub fn scan_drm(dir: &Path) -> DrmReport {
    fn walk(base: &Path, d: &Path, depth: u32, r: &mut DrmReport) {
        let Ok(rd) = std::fs::read_dir(d) else { return };
        for e in rd.flatten() {
            let p = e.path();
            let name = e.file_name().to_string_lossy().to_lowercase();
            if p.is_dir() {
                if depth < 4 {
                    walk(base, &p, depth + 1, r);
                }
            } else if name == "steam_api.dll" || name == "steam_api64.dll" {
                r.steam_api = true;
            } else if name.ends_with(".exe") && r.exes < 400 {
                r.exes += 1;
                if has_steamstub(&p) {
                    r.steamstub.push(p.strip_prefix(base).unwrap_or(&p).display().to_string());
                }
            }
        }
    }
    let mut r = DrmReport::default();
    walk(dir, dir, 0, &mut r);
    r
}

/// Store notes about protection: (third-party DRM, third-party account). Public store API.
pub fn store_drm_notes(appid: u32) -> (Option<String>, Option<String>) {
    let url = format!("https://store.steampowered.com/api/appdetails?appids={appid}&l={lang}&filters=basic", lang = crate::lang::steam());
    let Ok((body, _)) = crate::http::get(&url, 4 << 20, &|| true) else { return (None, None) };
    let Ok(v) = serde_json::from_slice::<serde_json::Value>(&body) else { return (None, None) };
    let data = v.get(appid.to_string()).and_then(|x| x.get("data"));
    let get = |k: &str| {
        data.and_then(|d| d.get(k)).and_then(|x| x.as_str()).map(crate::store::plain_text).filter(|s| !s.trim().is_empty())
    };
    (get("drm_notice"), get("ext_user_account_notice"))
}

/// Full check (files and store) - for a background thread.
pub fn check_drm(appid: u32, dir: &Path) -> DrmReport {
    let mut r = scan_drm(dir);
    let (drm, acc) = store_drm_notes(appid);
    r.drm_notice = drm;
    r.account_notice = acc;
    r
}

/// Prepare a launch with Vaporust's own steamclient. Err - why the game starts without it.
fn own_steamclient(cmd: &mut std::process::Command, appid: u32, dir: &Path, exe: &Path, me: Option<u64>, account: &str) -> Result<crate::steamdll::Finish, String> {
    let me = me.ok_or(tr!("нужен вход в аккаунт", "sign in first"))?;
    if let Some(why) = crate::steamdll::unsuitable(dir, exe) {
        return Err(why);
    }
    let (env, token) = crate::steamdll::register(appid, dir);
    // From here on a failure forgets the token too.
    let finish = crate::steamdll::Finish(token.clone());
    let dll = crate::steamdll::dll_path().unwrap_or_default();
    crate::steamdll::swap_begin(&token, &dll, (me & 0xFFFF_FFFF) as u32).map_err(|e| {
        crate::errlog::write("steamclient", &format!("registry: {e}"));
        trf!("нет доступа к реестру: {e}", "no access to the registry: {e}")
    })?;
    cmd.env(crate::steamdll::protocol::ENV_IPC, env)
        .env("SteamOverlayGameId", appid.to_string())
        .env("SteamClientLaunch", "1")
        .env("SteamEnv", "1")
        .env("SteamAppUser", account)
        .env("SteamUser", account);
    // For games that look for steamclient64.dll by name.
    if let Some(path) = crate::steamdll::bare_name_dir().and_then(|d| crate::steamdll::path_with(&d, std::env::var_os("PATH").as_deref())) {
        cmd.env("PATH", path);
    }
    crate::steamdll::watchdog(token);
    Ok(finish)
}

impl LauncherApp {
    /// "Play" for a game with the "without Steam" checkbox: ask for the launch table (or use
    /// the remembered one) - the launch continues in direct_tick.
    pub(crate) fn direct_launch(&mut self, appid: u32, net: &NetState) {
        if self.launching.load(Ordering::Relaxed) {
            return;
        }
        if net.account.is_some() {
            *self.launch_status.lock().unwrap() = tr!("Готовлю запуск без Steam...", "Preparing to launch without Steam...").into();
            let _ = self.tx.send(Cmd::DirectSpec(appid));
        } else if let Some(spec) = self.settings.direct_specs.get(&appid).cloned() {
            self.direct_run(appid, spec);
        } else {
            *self.launch_status.lock().unwrap() =
                tr!("Для первого запуска без Steam нужен вход в аккаунт (узнать, какой файл запускать).", "The first launch without Steam needs an account login (to find out which file to run).").into();
        }
    }

    /// Start the game exe and watch the process in a separate thread.
    fn direct_run(&mut self, appid: u32, spec: LaunchSpec) {
        let Some(game) = self.games.iter().find(|g| g.appid == appid).cloned() else { return };
        let exe = join(&game.dir, &spec.exe);
        if !exe.exists() {
            *self.launch_status.lock().unwrap() = trf!("Не найден файл игры: {}", "Game file not found: {}", exe.display());
            return;
        }
        let cwd = if spec.workdir.is_empty() {
            exe.parent().map(Path::to_path_buf).unwrap_or(game.dir.clone())
        } else {
            join(&game.dir, &spec.workdir)
        };
        let user = self
            .steam
            .as_ref()
            .and_then(|s| launchopts::find_localconfig(&s.dir))
            .and_then(|p| launchopts::read(&p, appid).ok())
            .unwrap_or_default();
        let args = build_args(&spec.args, &user);
        let mut cmd = crate::http::command(&exe);
        cmd.args(&args).current_dir(&cwd);
        // Many games without Steam look for steam_appid.txt; the variable is for those that read it.
        cmd.env("SteamAppId", appid.to_string()).env("SteamGameId", appid.to_string());
        // Experimental: Vaporust's own steamclient (account, achievements, stats, playtime) for this launch.
        let own = (crate::exp::on() && self.settings.own_steamclient).then(|| {
            let n = self.net.lock().unwrap();
            (n.my_id, n.account.clone().unwrap_or_default())
        });
        let script = self.settings.scripts.get(&appid).cloned().unwrap_or_default();
        let (status, launching, rescan) = (self.launch_status.clone(), self.launching.clone(), self.rescan_needed.clone());
        let cancel = self.cancel.clone();
        cancel.store(false, Ordering::Relaxed);
        launching.store(true, Ordering::Relaxed);
        // In a separate thread: the pre-launch command may take a long time.
        std::thread::spawn(move || {
            if !script.before.trim().is_empty() {
                *status.lock().unwrap() = tr!("Выполняю команду перед запуском...", "Running the pre-launch command...").into();
            }
            let warn = crate::scripts::run_before(&script, appid, &game.name, &game.dir, &cancel);
            if cancel.load(Ordering::Relaxed) {
                // Cancelled while the command ran: the game is not started.
                *status.lock().unwrap() = tr!("Запуск отменен.", "Launch cancelled.").into();
                launching.store(false, Ordering::Relaxed);
                return;
            }
            // Right before the start: the command above may take minutes, and other games must not find
            // our DLL in the registry meanwhile. It goes back and "playing" stops when `dll` is dropped.
            let (dll, note) = match own.map(|(me, account)| own_steamclient(&mut cmd, appid, &game.dir, &exe, me, &account)) {
                Some(Ok(f)) => (Some(f), None),
                Some(Err(why)) => (None, Some(trf!("Свой steamclient не используется: {why}.", "The own steamclient is not used: {why}."))),
                None => (None, None),
            };
            match cmd.spawn() {
                Ok(mut child) => {
                    let started = trf!("Игра запущена без Steam: {}", "Game started without Steam: {}", game.name);
                    *status.lock().unwrap() = match note {
                        Some(n) => format!("{started}. {n}"),
                        None => started,
                    };
                    {
                        let _running = crate::local::RunningGuard::set(appid, &game.name, &game.dir);
                        // "Stop tracking the game" ends the wait (the game itself keeps running).
                        let stop = || cancel.load(Ordering::Relaxed);
                        while !stop() && matches!(child.try_wait(), Ok(None)) {
                            std::thread::sleep(std::time::Duration::from_millis(500));
                        }
                        // The exe may be a launcher that starts the game itself: wait until no processes
                        // are left in the game folder.
                        while !stop() && crate::local::game_alive(&game.dir) {
                            std::thread::sleep(std::time::Duration::from_secs(2));
                        }
                        if stop() {
                            // The game is still answered (achievements, stats) until it closes.
                            if let Some(dll) = dll {
                                std::thread::spawn(move || {
                                    let _ = child.wait();
                                    while crate::local::game_alive(&game.dir) {
                                        std::thread::sleep(std::time::Duration::from_secs(5));
                                    }
                                    drop(dll);
                                });
                            }
                            *status.lock().unwrap() = tr!("Лаунчер больше не следит за игрой.", "The launcher no longer follows the game.").into();
                            launching.store(false, Ordering::Relaxed);
                            rescan.store(true, Ordering::Relaxed);
                            return;
                        }
                    }
                    let after = crate::scripts::run_after(&script, appid, &game.name, &game.dir);
                    *status.lock().unwrap() = match warn.or(after) {
                        Some(w) => trf!("Готово. {w}", "Done. {w}"),
                        None => tr!("Готово.", "Done.").into(),
                    };
                }
                Err(e) => *status.lock().unwrap() = trf!("Не удалось запустить игру: {e}", "Could not start the game: {e}"),
            }
            launching.store(false, Ordering::Relaxed);
            rescan.store(true, Ordering::Relaxed);
        });
    }

    /// Once per frame: the launch table arrived - remember it and launch.
    pub(crate) fn direct_tick(&mut self) {
        let done = self.net.lock().unwrap().direct_spec.take();
        let Some((appid, res)) = done else { return };
        let spec = match res.ok().and_then(|c| chosen(&c, self.settings.direct_choice.get(&appid))) {
            Some(s) => {
                self.settings.direct_specs.insert(appid, s.clone());
                Some(s)
            }
            // No connection - try the remembered one.
            None => self.settings.direct_specs.get(&appid).cloned(),
        };
        match spec {
            Some(s) => self.direct_run(appid, s),
            None => {
                *self.launch_status.lock().unwrap() =
                    tr!("Steam не сообщил, какой файл запускать у этой игры. Запустите ее через Steam.", "Steam did not say which file to run for this game. Start it through Steam.").into()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use aurelia::steam_client::LaunchOptionInfo;

    fn opt(id: &str, exe: &str, os: &str, arch: &str) -> LaunchOptionInfo {
        LaunchOptionInfo { id: id.into(), executable: exe.into(), oslist: os.into(), osarch: arch.into(), ..Default::default() }
    }

    #[test]
    fn picks_windows_exe() {
        let v = vec![opt("0", "game.sh", "linux", ""), opt("1", "bin\\win32\\game.exe", "windows", "32"), opt("2", "bin\\win64\\game.exe", "windows", "64")];
        let s = chosen(&choices(&v), None).unwrap();
        let want = if cfg!(target_pointer_width = "64") { "bin\\win64\\game.exe" } else { "bin\\win32\\game.exe" };
        assert_eq!(s.exe, want);
        // Without bitness specified - that one is taken.
        assert_eq!(choices(&[opt("0", "hl.exe", "", "")])[0].spec.exe, "hl.exe");
        assert!(choices(&[opt("0", "game.sh", "linux", "")]).is_empty());
        // Another entry can be chosen; one that is gone from the table falls back to the main one.
        let list = choices(&[opt("0", "a.exe", "", ""), opt("1", "b.exe", "", ""), opt("2", "a.exe", "", "")]);
        assert_eq!(list.len(), 2, "the same command once");
        assert_eq!(chosen(&list, Some(&"1".to_string())).unwrap().exe, "b.exe");
        assert_eq!(chosen(&list, Some(&"9".to_string())).unwrap().exe, "a.exe");
    }

    #[test]
    fn args() {
        assert_eq!(build_args("-game cstrike", "-novid \"-w 1280\""), vec!["-game", "cstrike", "-novid", "-w 1280"]);
        assert_eq!(build_args("", "PROTON=1 %command% -fullscreen"), vec!["-fullscreen"]);
        assert_eq!(join(Path::new("C:\\g"), "bin\\x/y.exe"), Path::new("C:\\g").join("bin").join("x").join("y.exe"));
    }
}

#[cfg(test)]
mod live {
    /// Live test (read only): what installed games will start without Steam.
    #[test]
    #[ignore]
    fn direct_specs_live() {
        let steam = crate::local::find_steam().unwrap();
        let games = crate::local::scan_games(&steam.dir);
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let mut c = aurelia::steam_client::SteamClient::new().unwrap();
            c.restore_session().await.unwrap();
            for g in games.iter().filter(|g| g.ready) {
                let spec = c.fetch_launch_options(g.appid).await.ok().and_then(|o| super::choices(&o).into_iter().next().map(|c| c.spec));
                let exists = spec.as_ref().map(|s| super::join(&g.dir, &s.exe).exists());
                println!("{} | steam_api: {} | {:?} | exe exists: {:?}", g.name, super::scan_drm(&g.dir).steam_api, spec.map(|s| s.exe), exists);
            }
        });
    }
}

#[cfg(test)]
mod drm_live {
    /// Live test (read only): protection of installed games.
    #[test]
    #[ignore]
    fn drm_scan_live() {
        let steam = crate::local::find_steam().unwrap();
        for g in crate::local::scan_games(&steam.dir).iter().filter(|g| g.ready) {
            let r = super::check_drm(g.appid, &g.dir);
            println!("{} | exe {} | stub {:?} | api {} | {:?} | {:?} | {}", g.name, r.exes, r.steamstub, r.steam_api, r.drm_notice, r.account_notice, r.verdict().1);
        }
    }
}
