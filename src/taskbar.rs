//! Download progress on the window's taskbar button (Windows ITaskbarList3, as Steam and browsers
//! show it): a green bar under the button while a game downloads. After SteamInRust (MIT).
//!
//! windows-sys has no COM interface wrappers, so the two methods used are called through the
//! interface's table of functions (ITaskbarList3: SetProgressValue is slot 9, SetProgressState 10).
//! A thread of its own owns the object: COM calls do not block the window.

use crate::util::Locked as _;
use std::sync::mpsc;
use std::sync::Mutex;

static TX: Mutex<Option<mpsc::Sender<Option<f32>>>> = Mutex::new(None);

/// The progress (0..1) of the running download, None - no download (the bar disappears).
pub fn set(progress: Option<f32>) {
    let mut tx = TX.locked();
    if tx.is_none() {
        let (t, rx) = mpsc::channel::<Option<f32>>();
        std::thread::Builder::new().name("taskbar".into()).spawn(move || run(rx)).ok();
        *tx = Some(t);
    }
    if let Some(t) = tx.as_ref() {
        let _ = t.send(progress);
    }
}

#[cfg(windows)]
fn run(rx: mpsc::Receiver<Option<f32>>) {
    use windows_sys::core::GUID;
    use windows_sys::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED};
    const CLSID_TASKBARLIST: GUID = GUID::from_u128(0x56fdf344_fd6d_11d0_958a_006097c9a090);
    const IID_ITASKBARLIST3: GUID = GUID::from_u128(0xea1afb91_9e28_4b86_90e9_9e9f8a5eefaf);
    const TBPF_NOPROGRESS: i32 = 0;
    const TBPF_NORMAL: i32 = 2;
    type HrInit = unsafe extern "system" fn(*mut std::ffi::c_void) -> i32;
    type SetValue = unsafe extern "system" fn(*mut std::ffi::c_void, isize, u64, u64) -> i32;
    type SetState = unsafe extern "system" fn(*mut std::ffi::c_void, isize, i32) -> i32;
    // SAFETY: the slots are those of ITaskbarList3; the object is checked and released here, in the thread that made it.
    unsafe {
        // The taskbar object belongs to a single-threaded apartment: created and used in this thread.
        CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32);
        let mut obj: *mut std::ffi::c_void = std::ptr::null_mut();
        if CoCreateInstance(&CLSID_TASKBARLIST, std::ptr::null_mut(), CLSCTX_INPROC_SERVER, &IID_ITASKBARLIST3, &mut obj) != 0 || obj.is_null() {
            return;
        }
        let vtbl = *(obj as *const *const usize);
        let slot = |i: usize| *vtbl.add(i);
        let init: HrInit = std::mem::transmute(slot(3));
        let set_value: SetValue = std::mem::transmute(slot(9));
        let set_state: SetState = std::mem::transmute(slot(10));
        init(obj);
        let mut shown = false;
        while let Ok(mut p) = rx.recv() {
            // Only the latest value counts.
            while let Ok(n) = rx.try_recv() {
                p = n;
            }
            let hwnd = crate::notify::main_hwnd();
            if hwnd == 0 {
                continue;
            }
            match p {
                Some(f) => {
                    set_state(obj, hwnd, TBPF_NORMAL);
                    set_value(obj, hwnd, (f.clamp(0.0, 1.0) * 1000.0) as u64, 1000);
                    shown = true;
                }
                None if shown => {
                    set_state(obj, hwnd, TBPF_NOPROGRESS);
                    shown = false;
                }
                None => {}
            }
        }
    }
}

#[cfg(not(windows))]
fn run(_rx: mpsc::Receiver<Option<f32>>) {}
