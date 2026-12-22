//! Install Vaporust as an ordinary Windows program (after SteamInRust's installer, MIT): the exe goes
//! to %LOCALAPPDATA%\Programs\Vaporust (only for this user, no administrator rights), a shortcut to
//! the Start menu, and an entry in "Settings -> Apps" to remove it. The zip from the releases keeps
//! working as before; settings and logins stay in %APPDATA%\Vaporust either way.

use std::path::PathBuf;

const UNINSTALL_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Vaporust";

/// Where the installed copy lives.
pub fn install_dir() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA").map(|d| PathBuf::from(d).join("Programs").join("Vaporust"))
}

/// This copy runs from the install folder.
pub fn is_installed_copy() -> bool {
    let (Some(dir), Ok(exe)) = (install_dir(), std::env::current_exe()) else { return false };
    exe.parent().is_some_and(|p| crate::local::full_form(p).to_string_lossy().eq_ignore_ascii_case(&crate::local::full_form(&dir).to_string_lossy()))
}

/// An installed copy exists (maybe not this one).
pub fn installed_exe() -> Option<PathBuf> {
    install_dir().map(|d| d.join("vaporust.exe")).filter(|p| p.is_file())
}

/// Copy this exe (and the experimental steamclient DLL next to it) to the install folder, add the
/// Start menu shortcut and the uninstall entry. Returns the installed exe (the caller restarts from it).
#[cfg(windows)]
pub fn install() -> Result<PathBuf, String> {
    let dir = install_dir().ok_or_else(|| tr!("Нет папки LOCALAPPDATA", "No LOCALAPPDATA folder").to_string())?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    let target = dir.join("vaporust.exe");
    put(&me, &target).map_err(|e| trf!("Не удалось скопировать: {e}", "Could not copy: {e}"))?;
    let dll = crate::steamdll::DLL_NAME;
    if let Some(from) = me.parent().map(|p| p.join(dll)).filter(|p| p.is_file()) {
        // A running game may hold the old one: the program works without it.
        if let Err(e) = put(&from, &dir.join(dll)) {
            crate::errlog::write("install", &format!("{dll}: {e}"));
        }
    }
    start_menu_shortcut(&target)?;
    register(&target, &dir)?;
    // Start with Windows pointed at the archive copy: now at the installed one.
    if crate::autostart::enabled() {
        crate::autostart::set_exe(Some(&target))?;
    }
    Ok(target)
}

/// Replace `to` with a copy of `from`: the copy is made first, so a full disk leaves the old file in
/// place. A running exe can be renamed but not overwritten (as the updater does).
#[cfg(windows)]
fn put(from: &std::path::Path, to: &std::path::Path) -> std::io::Result<()> {
    let with = |ext: &str| PathBuf::from(format!("{}.{ext}", to.display()));
    let (new, old) = (with("new"), with("old"));
    if let Err(e) = std::fs::copy(from, &new) {
        let _ = std::fs::remove_file(&new);
        return Err(e);
    }
    let had = to.exists();
    if had {
        let _ = std::fs::remove_file(&old);
        if let Err(e) = std::fs::rename(to, &old) {
            let _ = std::fs::remove_file(&new);
            return Err(e);
        }
    }
    if let Err(e) = std::fs::rename(&new, to) {
        if had {
            let _ = std::fs::rename(&old, to);
        }
        let _ = std::fs::remove_file(&new);
        return Err(e);
    }
    Ok(())
}

#[cfg(windows)]
fn start_menu_shortcut(target: &std::path::Path) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let script = "$d=[Environment]::GetFolderPath('Programs'); \
                  $s=(New-Object -ComObject WScript.Shell).CreateShortcut((Join-Path $d 'Vaporust.lnk')); \
                  $s.TargetPath=$env:VP_TARGET; $s.IconLocation=$env:VP_TARGET + ',0'; \
                  $s.WorkingDirectory=(Split-Path $env:VP_TARGET); $s.Save()";
    let out = crate::http::command(crate::util::system_exe("powershell.exe"))
        .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", script])
        .env("VP_TARGET", target)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().chars().take(300).collect())
    }
}

#[cfg(windows)]
fn register(exe: &std::path::Path, dir: &std::path::Path) -> Result<(), String> {
    use winreg::{enums::HKEY_CURRENT_USER, RegKey};
    let (key, _) = RegKey::predef(HKEY_CURRENT_USER).create_subkey(UNINSTALL_KEY).map_err(|e| e.to_string())?;
    let exe_s = exe.to_string_lossy().to_string();
    let set = |n: &str, v: &str| key.set_value(n, &v.to_string()).map_err(|e| e.to_string());
    set("DisplayName", "Vaporust")?;
    set("DisplayVersion", env!("CARGO_PKG_VERSION"))?;
    set("Publisher", "Vaporust contributors")?;
    set("InstallLocation", &dir.to_string_lossy())?;
    set("DisplayIcon", &exe_s)?;
    set("UninstallString", &format!("\"{exe_s}\" --uninstall"))?;
    set("URLInfoAbout", "https://github.com/felixsmtnk/Vaporust")?;
    key.set_value("NoModify", &1u32).map_err(|e| e.to_string())?;
    key.set_value("NoRepair", &1u32).map_err(|e| e.to_string())?;
    Ok(())
}

/// `vaporust.exe --uninstall` (from "Settings -> Apps"): remove the shortcut, the start with Windows
/// and the entry, then our files (after this process exits). Settings and logins in
/// %APPDATA%\Vaporust stay, and so does anything else found in the folder.
#[cfg(windows)]
pub fn uninstall() {
    use std::os::windows::process::CommandExt;
    use winreg::{enums::HKEY_CURRENT_USER, RegKey};
    let _ = RegKey::predef(HKEY_CURRENT_USER).delete_subkey_all(UNINSTALL_KEY);
    if let Some(p) = crate::util::start_menu().map(|a| a.join("Vaporust.lnk")) {
        let _ = std::fs::remove_file(p);
    }
    if crate::autostart::enabled() {
        let _ = crate::autostart::set(false);
    }
    // The files are removed by cmd: the exe cannot delete itself while it runs. Tried for a minute,
    // in case Vaporust is still closing. rmdir without /S only takes an empty folder.
    if let Some(dir) = install_dir().filter(|d| d.is_dir()) {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let _ = crate::http::command(crate::util::system_exe("cmd.exe"))
            .raw_arg(format!(
                "/D /C for /L %i in (1,1,30) do (ping -n 3 127.0.0.1 >nul & del /F /Q vaporust.exe vaporust.exe.* {dll} {dll}.* 2>nul & if not exist vaporust.exe (cd .. & rmdir \"{name}\" & exit))",
                dll = crate::steamdll::DLL_NAME,
                name = dir.file_name().unwrap_or_default().to_string_lossy(),
            ))
            .current_dir(&dir)
            .creation_flags(CREATE_NO_WINDOW)
            .spawn();
    }
}

#[cfg(not(windows))]
pub fn install() -> Result<PathBuf, String> {
    Err("Windows only".into())
}

#[cfg(not(windows))]
pub fn uninstall() {}
