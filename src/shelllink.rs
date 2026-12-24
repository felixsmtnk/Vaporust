//! Shortcuts (.lnk) through the Windows shell itself (IShellLinkW + IPersistFile).
//!
//! WScript.Shell from PowerShell writes the file name in the old code page of Windows, so a game with
//! a Russian name got no shortcut on an English Windows. These calls take Unicode everywhere.
//! windows-sys has no COM interface wrappers: the methods are called through the table of functions.

use std::path::Path;

#[cfg(windows)]
pub fn create(link: &Path, target: &Path, args: &str, icon: &Path) -> Result<(), String> {
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::core::GUID;
    use windows_sys::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED};
    const CLSID_SHELL_LINK: GUID = GUID::from_u128(0x00021401_0000_0000_c000_000000000046);
    const IID_ISHELL_LINK_W: GUID = GUID::from_u128(0x000214f9_0000_0000_c000_000000000046);
    const IID_IPERSIST_FILE: GUID = GUID::from_u128(0x0000010b_0000_0000_c000_000000000046);
    type Query = unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> i32;
    type Release = unsafe extern "system" fn(*mut c_void) -> u32;
    type SetText = unsafe extern "system" fn(*mut c_void, *const u16) -> i32;
    type SetIcon = unsafe extern "system" fn(*mut c_void, *const u16, i32) -> i32;
    type Save = unsafe extern "system" fn(*mut c_void, *const u16, i32) -> i32;

    /// An owned COM object, released when dropped.
    struct Com(*mut c_void);
    impl Com {
        /// # Safety
        /// `n` must be a slot of the interface of this object.
        unsafe fn slot(&self, n: usize) -> usize {
            // SAFETY: the object is alive while `self` is, and starts with the address of its table.
            unsafe { *(*(self.0 as *const *const usize)).add(n) }
        }
    }
    impl Drop for Com {
        fn drop(&mut self) {
            // SAFETY: slot 2 of every COM object is Release; the pointer is ours and used last here.
            unsafe { std::mem::transmute::<usize, Release>(self.slot(2))(self.0) };
        }
    }
    /// Undoes a successful CoInitializeEx of this thread.
    struct Apartment(bool);
    impl Drop for Apartment {
        fn drop(&mut self) {
            if self.0 {
                // SAFETY: pairs with the successful CoInitializeEx in the same thread.
                unsafe { CoUninitialize() };
            }
        }
    }
    let wide = |s: &std::ffi::OsStr| s.encode_wide().chain([0]).collect::<Vec<u16>>();
    let ok = |hr: i32| if hr >= 0 { Ok(()) } else { Err(std::io::Error::from_raw_os_error(hr).to_string()) };

    // SAFETY: slots and signatures are those of IShellLinkW and IPersistFile from the Windows SDK;
    // every string is zero-terminated and lives until its call returns; the objects are dropped
    // before the apartment (declared later - dropped earlier).
    unsafe {
        // Fails when the thread already has another apartment: the shell link works there as well.
        let _apartment = Apartment(CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32) >= 0);
        let mut p: *mut c_void = std::ptr::null_mut();
        ok(CoCreateInstance(&CLSID_SHELL_LINK, std::ptr::null_mut(), CLSCTX_INPROC_SERVER, &IID_ISHELL_LINK_W, &mut p))?;
        let lnk = Com(p);
        let text = |n: usize| std::mem::transmute::<usize, SetText>(lnk.slot(n));
        ok(text(20)(lnk.0, wide(target.as_os_str()).as_ptr()))?; // SetPath
        ok(text(11)(lnk.0, wide(args.as_ref()).as_ptr()))?; // SetArguments
        if let Some(dir) = target.parent() {
            ok(text(9)(lnk.0, wide(dir.as_os_str()).as_ptr()))?; // SetWorkingDirectory
        }
        ok(std::mem::transmute::<usize, SetIcon>(lnk.slot(17))(lnk.0, wide(icon.as_os_str()).as_ptr(), 0))?;
        let mut p: *mut c_void = std::ptr::null_mut();
        ok(std::mem::transmute::<usize, Query>(lnk.slot(0))(lnk.0, &IID_IPERSIST_FILE, &mut p))?;
        let file = Com(p);
        ok(std::mem::transmute::<usize, Save>(file.slot(6))(file.0, wide(link.as_os_str()).as_ptr(), 1))
    }
}

#[cfg(not(windows))]
pub fn create(_link: &Path, _target: &Path, _args: &str, _icon: &Path) -> Result<(), String> {
    Err(tr!("только Windows", "Windows only").into())
}
