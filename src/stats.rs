//! Load diagnostics (only with the VAPORUST_STATS=1 environment variable): every 10 s writes to
//! %TEMP%\vaporust_stats.log how many frames there were, how long they took and how many times
//! the process list was polled. For measurements on an old PC; does nothing without the variable.

use crate::util::Locked as _;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::OnceLock;
use std::time::Instant;

static FRAMES: AtomicU64 = AtomicU64::new(0);
static FRAME_US: AtomicU64 = AtomicU64::new(0);
static PROC_SCANS: AtomicU64 = AtomicU64::new(0);
static PROC_US: AtomicU64 = AtomicU64::new(0);
static ON: OnceLock<bool> = OnceLock::new();
static LAST: std::sync::Mutex<Option<Instant>> = std::sync::Mutex::new(None);

pub fn on() -> bool {
    *ON.get_or_init(|| std::env::var_os("VAPORUST_STATS").is_some())
}

pub fn frame(started: Instant) {
    if !on() {
        return;
    }
    FRAMES.fetch_add(1, Ordering::Relaxed);
    FRAME_US.fetch_add(started.elapsed().as_micros() as u64, Ordering::Relaxed);
    let mut last = LAST.locked();
    let t = *last.get_or_insert_with(Instant::now);
    if t.elapsed().as_secs() >= 10 {
        *last = Some(Instant::now());
        let line = trf!(
            "{} кадров, {:.1} мс на кадры; опросов процессов {}, {:.1} мс; кэш картинок {:.1} МБ\n", "{} frames, {:.1} ms on frames; process polls {}, {:.1} ms; image cache {:.1} MB\n",
            FRAMES.swap(0, Ordering::Relaxed),
            FRAME_US.swap(0, Ordering::Relaxed) as f64 / 1000.0,
            PROC_SCANS.swap(0, Ordering::Relaxed),
            PROC_US.swap(0, Ordering::Relaxed) as f64 / 1000.0,
            crate::imgload::LAST_BYTES.load(Ordering::Relaxed) as f64 / 1048576.0,
        );
        use std::io::Write;
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(std::env::temp_dir().join("vaporust_stats.log"))
        {
            let _ = f.write_all(line.as_bytes());
        }
    }
}

pub fn proc_scan(started: Instant) {
    if on() {
        PROC_SCANS.fetch_add(1, Ordering::Relaxed);
        PROC_US.fetch_add(started.elapsed().as_micros() as u64, Ordering::Relaxed);
    }
}

/// Own process memory: (what Task Manager shows - the private working set,
/// committed private memory), bytes. On old Windows 10 builds without the needed counter the
/// first number is the whole working set.
pub fn memory() -> (u64, u64) {
    use windows_sys::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX, PROCESS_MEMORY_COUNTERS_EX2};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    // SAFETY: a plain C structure: all zeros is a valid value of it.
    let mut c: PROCESS_MEMORY_COUNTERS_EX2 = unsafe { std::mem::zeroed() };
    c.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32;
    // SAFETY: the size given is that of the structure; the handle of this very process is always valid.
    let ok = unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut c as *mut _ as *mut PROCESS_MEMORY_COUNTERS, c.cb) };
    if ok != 0 {
        return (c.PrivateWorkingSetSize as u64, c.PrivateUsage as u64);
    }
    // SAFETY: a plain C structure: all zeros is a valid value of it.
    let mut c: PROCESS_MEMORY_COUNTERS_EX = unsafe { std::mem::zeroed() };
    c.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
    // SAFETY: the size given is that of the structure; the handle of this very process is always valid.
    let ok = unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut c as *mut _ as *mut PROCESS_MEMORY_COUNTERS, c.cb) };
    if ok == 0 {
        return (0, 0);
    }
    (c.WorkingSetSize as u64, c.PrivateUsage as u64)
}

/// How much this program has written to disks since it started (Windows counts it for every process).
pub fn bytes_written() -> u64 {
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetProcessIoCounters, IO_COUNTERS};
    // SAFETY: a plain C structure: all zeros is a valid value of it.
    let mut c: IO_COUNTERS = unsafe { std::mem::zeroed() };
    // SAFETY: the handle of this very process is always valid.
    if unsafe { GetProcessIoCounters(GetCurrentProcess(), &mut c) } == 0 {
        return 0;
    }
    c.WriteTransferCount
}

/// Private working set of another process (what Task Manager shows in "Memory"), bytes.
/// None when the process is gone or not accessible.
pub fn memory_of(pid: u32) -> Option<u64> {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX, PROCESS_MEMORY_COUNTERS_EX2};
    use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
    // SAFETY: the handle is checked and closed; the counters structs are local and sized.
    unsafe {
        // Reading memory counters needs only the "limited information" right.
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return None;
        }
        let mut c: PROCESS_MEMORY_COUNTERS_EX2 = std::mem::zeroed();
        c.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32;
        let mut out = (K32GetProcessMemoryInfo(h, &mut c as *mut _ as *mut PROCESS_MEMORY_COUNTERS, c.cb) != 0).then_some(c.PrivateWorkingSetSize as u64);
        if out.is_none() {
            // Old Windows 10 builds without the private working set: the whole working set, as memory() does.
            let mut c: PROCESS_MEMORY_COUNTERS_EX = std::mem::zeroed();
            c.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
            out = (K32GetProcessMemoryInfo(h, &mut c as *mut _ as *mut PROCESS_MEMORY_COUNTERS, c.cb) != 0).then_some(c.WorkingSetSize as u64);
        }
        CloseHandle(h);
        out
    }
}
