//! Image loading for egui: download, decoding with downscaling in the background, memory saving.
//!
//! The usual egui_extras loaders decode the whole image on the main thread and keep
//! three copies in memory at once: the downloaded file, the decoded image and the texture. Here:
//! - HttpLoader downloads at most 6 files at a time (most recently requested first, i.e.
//!   what is visible now) and does not keep files that finished after leaving the section;
//! - SmallLoader decodes on two background threads (not a thread per image: a dozen
//!   4 MB GIFs at once blew memory up by a hundred megabytes) and downscales so that the larger
//!   side is at most max_side(); once egui has made a texture from the image, our own
//!   copy is dropped.
//!
//! Animated GIFs (URL "...gif#frame") and SVG go to the egui_extras loaders.
//!
//! The image cache is cleared when switching sections and when over the limit (budget_tick).

use crate::util::Locked as _;
use eframe::egui;
use egui::load::{Bytes, BytesLoadResult, BytesLoader, BytesPoll, ImageLoadResult, ImageLoader, ImagePoll, LoadError, SizeHint};
use egui::mutex::Mutex;
use egui::ColorImage;
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;

/// Memory saving mode ("Performance" setting): smaller images, smaller cache.
pub static ECONOMY: AtomicBool = AtomicBool::new(false);
/// Animations (stickers, GIFs, chat effects, loading icon). Disabled in settings.
pub static ANIMATIONS: AtomicBool = AtomicBool::new(true);
/// Images no larger than this (avatars, game icons, emoticons) are not unloaded on section change.
const SMALL: usize = 128;
/// Cache of decoded images (for selective unloading).
static SMALL_CACHE: std::sync::OnceLock<Arc<Mutex<HashMap<String, Entry>>>> = std::sync::OnceLock::new();
/// Download state (for selective unloading).
static HTTP_STATE: std::sync::OnceLock<Arc<Mutex<HttpState>>> = std::sync::OnceLock::new();

/// Image cache size at the last check (for the stats.rs measurement log).
pub static LAST_BYTES: AtomicU64 = AtomicU64::new(0);

/// Larger side of an image in memory, pixels, unless its address asks for more (`sized`).
pub fn max_side() -> u32 {
    if ECONOMY.load(Ordering::Relaxed) { 512 } else { 800 }
}

/// Memory limit of the egui image cache, above which the cache is cleared.
fn budget() -> usize {
    if ECONOMY.load(Ordering::Relaxed) { 20 << 20 } else { 48 << 20 }
}

pub fn animations() -> bool {
    ANIMATIONS.load(Ordering::Relaxed)
}

/// Marker at the end of a URL: show a GIF still (egui animates URLs ending with
/// ".gif"). HttpLoader removes it before downloading.
const STILL: &str = "?vaporust-still";
/// Marker "shrink to N points on the larger side" (thumbnails of large images: profile backgrounds).
const MAX: &str = "?vaporust-max=";

/// URL of an image that is enough to show at most `px` points on the larger side.
pub fn sized(url: &str, px: u32) -> String {
    format!("{url}{MAX}{px}")
}

/// Real URL for downloading: without Vaporust markers.
fn strip_markers(uri: &str) -> &str {
    uri.find("?vaporust-").map_or(uri, |i| &uri[..i])
}

/// Side limit from the URL marker (if any).
fn max_from(uri: &str) -> Option<u32> {
    let i = uri.find(MAX)?;
    uri[i + MAX.len()..].split(|c: char| !c.is_ascii_digit()).next()?.parse().ok()
}

/// A GIF by its address, also with a query after it ("a.gif?t=1").
pub fn is_gif(url: &str) -> bool {
    url.split(['?', '#']).next().unwrap_or(url).to_ascii_lowercase().ends_with(".gif")
}

/// URL of a GIF that is always shown still (item grids: dozens of animations at once
/// would take hundreds of megabytes).
pub fn still(url: &str) -> String {
    if is_gif(url) && !url.contains(STILL) {
        format!("{url}{STILL}")
    } else {
        url.to_string()
    }
}

/// Image URL with the animation setting applied: with animations off a GIF is shown still.
pub fn still_if_needed(url: &str) -> String {
    if !animations() && is_gif(url) && !url.contains(STILL) {
        format!("{url}{STILL}")
    } else {
        url.to_string()
    }
}

// ---------------------------------------------------------------- downloading

#[derive(Clone)]
enum Http {
    Queued,
    Running,
    Ready(Arc<[u8]>, Option<String>),
    Failed(String),
}

#[derive(Default)]
struct HttpState {
    cache: HashMap<String, Http>,
    queue: VecDeque<String>,
    running: usize,
}

#[derive(Default)]
pub struct HttpLoader {
    st: Arc<Mutex<HttpState>>,
}

impl HttpLoader {
    pub const ID: &'static str = egui::generate_loader_id!(HttpLoader);
}

const MAX_DOWNLOADS: usize = 6;

/// Start downloads from the queue (most recently requested first).
fn pump(st: &Arc<Mutex<HttpState>>, ctx: &egui::Context) {
    let mut s = st.lock();
    while s.running < MAX_DOWNLOADS {
        let Some(uri) = s.queue.pop_back() else { break };
        if !matches!(s.cache.get(&uri), Some(Http::Queued)) {
            continue; // forgotten while it waited in the queue
        }
        s.cache.insert(uri.clone(), Http::Running);
        s.running += 1;
        let fetch = strip_markers(&uri).to_string();
        let (st2, ctx2) = (st.clone(), ctx.clone());
        std::thread::spawn(move || {
            // Stop early when the section was closed and the picture is no longer wanted.
            let alive = || matches!(st2.lock().cache.get(&uri), Some(Http::Running));
            // Games of the last years keep pictures under hashed addresses: a missing plain one is
            // looked up in the store.
            let got = crate::http::get(&fetch, MAX_DOWNLOAD, &alive).or_else(|e| match crate::covers::moved_picture(&fetch) {
                Some(url) if alive() => crate::http::get(&url, MAX_DOWNLOAD, &alive),
                _ => Err(e),
            });
            let entry = match got {
                Ok((bytes, mime)) => Http::Ready(bytes.into(), mime),
                Err(e) => Http::Failed(e),
            };
            {
                let mut s = st2.lock();
                s.running -= 1;
                // The section was closed while downloading: the file is no longer needed, do not keep it.
                if matches!(s.cache.get(&uri), Some(Http::Running)) {
                    s.cache.insert(uri, entry);
                }
            }
            pump(&st2, &ctx2);
            ctx2.request_repaint();
        });
    }
}

impl BytesLoader for HttpLoader {
    fn id(&self) -> &str {
        Self::ID
    }

    fn load(&self, ctx: &egui::Context, uri: &str) -> BytesLoadResult {
        if !(uri.starts_with("http://") || uri.starts_with("https://")) {
            return Err(LoadError::NotSupported);
        }
        {
            let mut s = self.st.lock();
            match s.cache.get(uri).cloned() {
                Some(Http::Ready(bytes, mime)) => return Ok(BytesPoll::Ready { size: None, bytes: Bytes::Shared(bytes), mime }),
                Some(Http::Failed(e)) => return Err(LoadError::Loading(e)),
                Some(Http::Queued) => {
                    // Needed again: move to the front of the queue.
                    if let Some(i) = s.queue.iter().position(|u| u == uri) {
                        if i + 1 != s.queue.len() {
                            let u = s.queue.remove(i).unwrap();
                            s.queue.push_back(u);
                        }
                    }
                    return Ok(BytesPoll::Pending { size: None });
                }
                Some(Http::Running) => return Ok(BytesPoll::Pending { size: None }),
                None => {
                    s.cache.insert(uri.to_string(), Http::Queued);
                    s.queue.push_back(uri.to_string());
                }
            }
        }
        pump(&self.st, ctx);
        Ok(BytesPoll::Pending { size: None })
    }

    fn forget(&self, uri: &str) {
        let mut s = self.st.lock();
        // A download in progress is not dropped: it would start again on the next frame for the same
        // address. When it finishes, the next cleanup takes it.
        if !matches!(s.cache.get(uri), Some(Http::Running)) {
            s.cache.remove(uri);
        }
        s.queue.retain(|u| u != uri);
    }

    fn forget_all(&self) {
        let mut s = self.st.lock();
        s.cache.clear();
        s.queue.clear();
    }

    fn byte_size(&self) -> usize {
        self.st
            .lock()
            .cache
            .values()
            .map(|e| match e {
                Http::Ready(b, _) => b.len(),
                _ => 0,
            })
            .sum()
    }
}

// ---------------------------------------------------------------- decoding

#[derive(Clone)]
enum Entry {
    Pending,
    Ready(Arc<ColorImage>),
    /// Handed to egui (it made a texture) - own copy dropped. small - a small one (avatar, icon).
    Delivered { small: bool },
    Failed(String),
}

struct Job {
    uri: String,
    bytes: Bytes,
    big: bool,
    /// Limit of the larger side.
    max: u32,
}

pub struct SmallLoader {
    cache: Arc<Mutex<HashMap<String, Entry>>>,
    jobs: Arc<Mutex<VecDeque<Job>>>,
    wake: std::sync::mpsc::Sender<()>,
}

impl SmallLoader {
    pub const ID: &'static str = egui::generate_loader_id!(SmallLoader);

    fn new(ctx: &egui::Context) -> Self {
        let cache: Arc<Mutex<HashMap<String, Entry>>> = Default::default();
        let jobs: Arc<Mutex<VecDeque<Job>>> = Default::default();
        let (wake, rx) = std::sync::mpsc::channel::<()>();
        let rx = Arc::new(std::sync::Mutex::new(rx));
        for _ in 0..2 {
            let (cache, jobs, ctx, rx) = (cache.clone(), jobs.clone(), ctx.clone(), rx.clone());
            std::thread::Builder::new()
                .name("vaporust-images".into())
                .spawn(move || loop {
                    // Most recently requested first (visible now).
                    let job = jobs.lock().pop_back();
                    let Some(job) = job else {
                        if rx.locked().recv().is_err() {
                            return;
                        }
                        continue;
                    };
                    if !matches!(cache.lock().get(&job.uri), Some(Entry::Pending)) {
                        continue; // no longer needed
                    }
                    let e = match decode_max(&job.bytes, job.max) {
                        Ok(img) => Entry::Ready(Arc::new(img)),
                        Err(err) => Entry::Failed(err),
                    };
                    drop(job.bytes);
                    {
                        let mut c = cache.lock();
                        if matches!(c.get(&job.uri), Some(Entry::Pending)) {
                            c.insert(job.uri.clone(), e);
                        }
                    }
                    // The large source file is no longer needed (the image is already decoded and downscaled).
                    if job.big {
                        for l in ctx.loaders().bytes.lock().iter() {
                            l.forget(&job.uri);
                        }
                    }
                    ctx.request_repaint();
                })
                .expect(tr!("поток картинок", "image stream"));
        }
        let _ = SMALL_CACHE.set(cache.clone());
        SmallLoader { cache, jobs, wake }
    }
}

/// egui requests a GIF frame as "url#number" - that is not ours.
fn is_frame_uri(uri: &str) -> bool {
    uri.rsplit_once('#').is_some_and(|(_, n)| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

/// Decode and downscale (larger side at most max_side()).
#[cfg(test)]
pub fn decode_small(bytes: &[u8]) -> Result<ColorImage, String> {
    decode_max(bytes, max_side())
}

/// Decode with limits: a "decompression bomb" (a tiny file that unpacks into
/// gigabytes) is refused instead of filling the memory.
pub(crate) fn decode_limited(bytes: &[u8]) -> Result<image::DynamicImage, String> {
    let mut r = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().map_err(|e| e.to_string())?;
    let mut lim = image::Limits::default();
    lim.max_image_width = Some(8192);
    lim.max_image_height = Some(8192);
    lim.max_alloc = Some(256 * 1024 * 1024);
    r.limits(lim);
    r.decode().map_err(|e| e.to_string())
}

/// A downloaded file larger than this is not decoded (a chat image is a few MB at most).
const MAX_DOWNLOAD: usize = 25 * 1024 * 1024;

/// A file:// address that points to another computer (\\server\share): Windows would
/// connect to that server and send it the hash of the account password. Never loaded.
pub(crate) fn is_network_file(uri: &str) -> bool {
    let Some(rest) = uri.get(..5).filter(|p| p.eq_ignore_ascii_case("file:")).map(|_| &uri[5..]) else { return false };
    let p = rest.trim_start_matches('/');
    let slashes = rest.len() - p.len();
    rest.starts_with("\\") || rest.starts_with("//\\") || p.starts_with("\\") || (slashes >= 4) || (slashes == 2 && !p.get(1..2).is_some_and(|c| c == ":"))
}

/// Decode and downscale to `side` on the larger side.
fn decode_max(bytes: &[u8], side: u32) -> Result<ColorImage, String> {
    let img = decode_limited(bytes)?;
    let img = if img.width().max(img.height()) > side {
        img.resize(side, side, image::imageops::FilterType::Triangle)
    } else {
        img
    };
    let rgba = img.to_rgba8();
    Ok(ColorImage::from_rgba_unmultiplied([rgba.width() as usize, rgba.height() as usize], rgba.as_raw()))
}

impl ImageLoader for SmallLoader {
    fn id(&self) -> &str {
        Self::ID
    }

    fn load(&self, ctx: &egui::Context, uri: &str, _: SizeHint) -> ImageLoadResult {
        if is_network_file(uri) {
            // An error (not NotSupported): no other loader may try it either.
            return Err(LoadError::Loading("network paths are not loaded".into()));
        }
        if !(uri.starts_with("http://") || uri.starts_with("https://") || uri.starts_with("file://")) || is_frame_uri(uri) {
            return Err(LoadError::NotSupported);
        }
        if uri.to_ascii_lowercase().split('?').next().is_some_and(|p| p.ends_with(".svg")) {
            return Err(LoadError::NotSupported);
        }
        {
            let mut c = self.cache.lock();
            match c.get(uri).cloned() {
                Some(Entry::Pending) => return Ok(ImagePoll::Pending { size: None }),
                Some(Entry::Ready(image)) => {
                    // egui will make a texture from it and keep it itself: we do not keep our copy.
                    let small = image.size[0].max(image.size[1]) <= SMALL;
                    c.insert(uri.to_string(), Entry::Delivered { small });
                    return Ok(ImagePoll::Ready { image });
                }
                Some(Entry::Failed(err)) => return Err(LoadError::Loading(err)),
                // The texture was forgotten (or is needed with other settings) - decode again.
                Some(Entry::Delivered { .. }) | None => {}
            }
        }
        match ctx.try_load_bytes(uri) {
            Ok(BytesPoll::Ready { bytes, mime, .. }) => {
                if mime.as_deref().is_some_and(|m| m.contains("svg")) {
                    return Err(LoadError::NotSupported);
                }
                // A GIF without "#frame" in the URL is shown still: take the first frame (Workshop
                // previews can be 4 MB GIFs). Animation (URL "...gif#N") is handled by egui_extras.
                if image::guess_format(&bytes).is_err() {
                    return Err(LoadError::NotSupported);
                }
                self.cache.lock().insert(uri.to_string(), Entry::Pending);
                let max = max_from(uri).map_or(max_side(), |m| if ECONOMY.load(Ordering::Relaxed) { m.min(max_side()) } else { m.min(2560) });
                // A large source is not kept, also when it is only for a thumbnail. The chat (sticker
                // animation, anim.rs) needs the bytes again - it downloads them itself.
                let big = bytes.len() > 200_000 || max_from(uri).is_some();
                self.jobs.lock().push_back(Job { uri: uri.to_string(), bytes, big, max });
                let _ = self.wake.send(());
                Ok(ImagePoll::Pending { size: None })
            }
            Ok(BytesPoll::Pending { size }) => Ok(ImagePoll::Pending { size }),
            Err(err) => Err(err),
        }
    }

    fn forget(&self, uri: &str) {
        self.cache.lock().remove(uri);
        self.jobs.lock().retain(|j| j.uri != uri);
    }

    fn forget_all(&self) {
        self.cache.lock().clear();
        self.jobs.lock().clear();
    }

    fn byte_size(&self) -> usize {
        let c: usize = self
            .cache
            .lock()
            .values()
            .map(|e| match e {
                Entry::Ready(i) => i.pixels.len() * 4,
                _ => 0,
            })
            .sum();
        c + self.jobs.lock().iter().map(|j| j.bytes.len()).sum::<usize>()
    }
}

/// Install the loaders (after egui_extras::install_image_loaders: the last added one
/// is asked first).
pub fn install(ctx: &egui::Context) {
    let http = HttpLoader::default();
    let _ = HTTP_STATE.set(http.st.clone());
    ctx.add_bytes_loader(Arc::new(http));
    ctx.add_image_loader(Arc::new(SmallLoader::new(ctx)));
}

/// How much memory the egui image caches take: downloaded files, images, textures.
pub fn cache_bytes(ctx: &egui::Context) -> usize {
    let l = ctx.loaders();
    let b: usize = l.bytes.lock().iter().map(|x| x.byte_size()).sum();
    let i: usize = l.image.lock().iter().map(|x| x.byte_size()).sum();
    let t: usize = l.texture.lock().iter().map(|x| x.byte_size()).sum();
    b + i + t
}

/// Every few seconds: if the image cache grew over the limit - clear it
/// (visible ones reload right away, one image at a time).
pub fn budget_tick(ctx: &egui::Context) {
    thread_local! {
        static LAST: std::cell::Cell<f64> = const { std::cell::Cell::new(0.0) };
    }
    let now = ctx.input(|i| i.time);
    if LAST.with(|l| now - l.get() < 5.0) {
        return;
    }
    LAST.with(|l| l.set(now));
    let bytes = cache_bytes(ctx);
    LAST_BYTES.store(bytes as u64, Ordering::Relaxed);
    if bytes > budget() {
        forget_large(ctx);
        if cache_bytes(ctx) > budget() {
            ctx.forget_all_images();
        }
    }
}

/// Give back to the system the memory Vaporust is not using now (window in the tray, a game is running):
/// pages leave the working set and come back by themselves when needed.
pub fn trim_working_set() {
    // SAFETY: the handle of this very process is always valid.
    unsafe {
        windows_sys::Win32::System::ProcessStatus::K32EmptyWorkingSet(
            windows_sys::Win32::System::Threading::GetCurrentProcess(),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_uri() {
        assert!(is_frame_uri("https://x/a.gif#0"));
        assert!(is_frame_uri("https://x/a.gif#12"));
        assert!(!is_frame_uri("https://x/a.png"));
        assert!(!is_frame_uri("https://x/a#top"));
    }

    #[test]
    fn shrinks_big_image() {
        let big = image::RgbaImage::from_pixel(1920, 1080, image::Rgba([10, 20, 30, 255]));
        let mut buf = std::io::Cursor::new(Vec::new());
        big.write_to(&mut buf, image::ImageFormat::Png).unwrap();
        let img = decode_small(&buf.into_inner()).unwrap();
        assert_eq!(img.size, [800, 450]);
    }

    #[test]
    fn still_marker() {
        ANIMATIONS.store(false, Ordering::Relaxed);
        assert_eq!(still_if_needed("https://x/a.gif"), "https://x/a.gif?vaporust-still");
        assert_eq!(still_if_needed("https://x/a.png"), "https://x/a.png");
        ANIMATIONS.store(true, Ordering::Relaxed);
        assert_eq!(still_if_needed("https://x/a.gif"), "https://x/a.gif");
    }
}

/// On section change: unload large images, but keep small ones (friend avatars, game icons,
/// emoticons) - they are needed almost everywhere and take little space.
pub fn forget_large(ctx: &egui::Context) {
    let mut keep = std::collections::HashSet::new();
    let mut drop: Vec<String> = Vec::new();
    if let Some(c) = SMALL_CACHE.get() {
        for (uri, e) in c.lock().iter() {
            match e {
                Entry::Delivered { small: true } => {
                    keep.insert(uri.clone());
                }
                Entry::Ready(i) if i.size[0].max(i.size[1]) <= SMALL => {
                    keep.insert(uri.clone());
                }
                _ => drop.push(uri.clone()),
            }
        }
    }
    if let Some(h) = HTTP_STATE.get() {
        drop.extend(h.lock().cache.keys().filter(|u| !keep.contains(*u)).cloned());
    }
    drop.sort();
    drop.dedup();
    for uri in drop {
        ctx.forget_image(&uri);
    }
}

#[cfg(test)]
mod network_path_tests {
    #[test]
    fn network_file_paths() {
        assert!(super::is_network_file("file://server/share/a.png"));
        assert!(super::is_network_file("file:////server/share/a.png"));
        assert!(super::is_network_file(r"file://\\server\share\a.png"));
        assert!(super::is_network_file(r"file:\\server\share\a.png"));
        assert!(!super::is_network_file("file:///C:/Users/a.png"));
        assert!(!super::is_network_file(r"file://C:\Users\a.png"));
        assert!(!super::is_network_file("https://x/a.png"));
    }
}
