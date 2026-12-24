//! Friends and chat over a game: a global hot key shows the "Friends & Chat" window above everything.
//! Nothing is injected into the game, so it works over windowed and borderless games only.

use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};

/// Name, modifiers (MOD_ALT 1, MOD_CONTROL 2, MOD_SHIFT 4) and the virtual key.
#[allow(clippy::type_complexity)]
pub const KEYS: [(fn() -> &'static str, u32, u32); 5] = [
    (|| tr!("Выключено", "Off"), 0, 0),
    (|| "Ctrl + Shift + F", 6, 0x46),
    (|| "Ctrl + Shift + Tab", 6, 0x09),
    (|| "Alt + F1", 1, 0x70),
    (|| "Ctrl + F12", 2, 0x7B),
];

static WANTED: AtomicU8 = AtomicU8::new(0);
static FAILED: AtomicBool = AtomicBool::new(false);
static OPEN: AtomicBool = AtomicBool::new(false);

pub fn open() -> bool {
    OPEN.load(Ordering::Relaxed)
}

pub fn close() {
    OPEN.store(false, Ordering::Relaxed);
}

/// The hot key was pressed (tray thread).
pub fn toggle() {
    OPEN.fetch_xor(true, Ordering::Relaxed);
    crate::popup::wake();
}

/// The keys are taken by another program.
pub fn failed() -> bool {
    FAILED.load(Ordering::Relaxed)
}

/// The key from the settings; the tray thread owns the registration (its message loop gets the press).
pub fn set_key(key: u8) {
    if WANTED.swap(key, Ordering::Relaxed) != key {
        crate::tray::hot_key();
    }
}

/// Runs on the thread with the message loop.
#[cfg(windows)]
pub fn register() {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, UnregisterHotKey, MOD_NOREPEAT};
    let (_, mods, vk) = KEYS[(WANTED.load(Ordering::Relaxed) as usize).min(KEYS.len() - 1)];
    // SAFETY: the key belongs to this thread, not to a window.
    unsafe {
        UnregisterHotKey(std::ptr::null_mut(), 1);
        FAILED.store(vk != 0 && RegisterHotKey(std::ptr::null_mut(), 1, mods | MOD_NOREPEAT, vk) == 0, Ordering::Relaxed);
    }
    crate::popup::wake();
}
