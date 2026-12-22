//! Start with Windows: value "Vaporust" in HKCU\Software\Microsoft\Windows\CurrentVersion\Run
//! (like other programs, no admin rights). Started with --tray - goes straight to the tray.

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const NAME: &str = "Vaporust";
pub const TRAY_ARG: &str = "--tray";

/// Whether Vaporust was started with the "straight to tray" flag.
pub fn started_in_tray() -> bool {
    std::env::args().any(|a| a == TRAY_ARG)
}

#[cfg(windows)]
pub fn enabled() -> bool {
    use winreg::{enums::HKEY_CURRENT_USER, RegKey};
    RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(RUN)
        .and_then(|k| k.get_value::<String, _>(NAME))
        .is_ok_and(|v| current_exe_quoted().is_some_and(|exe| v.to_lowercase().starts_with(&exe.to_lowercase())))
}

#[cfg(windows)]
fn current_exe_quoted() -> Option<String> {
    std::env::current_exe().ok().map(|p| format!("\"{}\"", p.display()))
}

/// Enable or disable autostart (to the tray). Writes the path to this exe.
#[cfg(windows)]
pub fn set(on: bool) -> Result<(), String> {
    let exe = std::env::current_exe().ok();
    if on && exe.is_none() {
        return Err(tr!("не найден путь к программе", "program path not found").into());
    }
    set_exe(exe.as_deref().filter(|_| on))
}

/// Start this exe with Windows (None - nothing starts).
#[cfg(windows)]
pub fn set_exe(exe: Option<&std::path::Path>) -> Result<(), String> {
    use winreg::{enums::HKEY_CURRENT_USER, RegKey};
    let (key, _) = RegKey::predef(HKEY_CURRENT_USER).create_subkey(RUN).map_err(|e| e.to_string())?;
    if let Some(exe) = exe {
        key.set_value(NAME, &format!("\"{}\" {TRAY_ARG}", exe.display())).map_err(|e| e.to_string())
    } else {
        match key.delete_value(NAME) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e.to_string()),
        }
    }
}

#[cfg(not(windows))]
pub fn enabled() -> bool {
    false
}

#[cfg(not(windows))]
pub fn set(_on: bool) -> Result<(), String> {
    Err(tr!("Только для Windows", "Windows only").into())
}
