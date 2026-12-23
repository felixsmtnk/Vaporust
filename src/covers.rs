//! Game covers and backgrounds for the library.
//!
//! Taken from the local Steam cache (`appcache\librarycache\<appid>\...`) - no internet needed;
//! if missing there - downloaded from the Steam CDN. Images are scaled down to display size:
//! cover 140x210 (~115 KB in memory instead of ~2 MB for 600x900), game page background - up to 960 px.
//! One background thread loads them, in turn, and only what is visible on screen.

use eframe::egui;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc, Mutex};

/// Cover texture size (2:3 ratio, like library_600x900).
pub const W: u32 = 140;
pub const H: u32 = 210;
/// Width of the game page background texture.
const HERO_W: u32 = 960;

#[derive(Clone)]
pub enum Cover {
    Loading,
    Ready(egui::TextureHandle),
    /// The image is neither in the cache nor on the CDN - draw a placeholder.
    Missing,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Kind {
    Cover,
    Hero,
    /// Small game icon for the list on the left (32x32 in the Steam cache).
    Icon,
    /// The game logo with transparency, drawn over the background of the game page (as in Steam).
    Logo,
}

pub struct Covers {
    map: Arc<Mutex<HashMap<(Kind, u32), Cover>>>,
    tx: mpsc::Sender<(Kind, u32)>,
}

impl Covers {
    pub fn new(ctx: &egui::Context, steam_dir: Option<PathBuf>) -> Self {
        let map: Arc<Mutex<HashMap<(Kind, u32), Cover>>> = Default::default();
        let (tx, rx) = mpsc::channel::<(Kind, u32)>();
        let (map2, ctx) = (map.clone(), ctx.clone());
        std::thread::spawn(move || {
            while let Ok((kind, appid)) = rx.recv() {
                let cover = load(&ctx, steam_dir.as_deref(), kind, appid);
                map2.lock().unwrap().insert((kind, appid), cover);
                ctx.request_repaint();
            }
        });
        Self { map, tx }
    }

    fn get_kind(&self, kind: Kind, appid: u32) -> Cover {
        let mut map = self.map.lock().unwrap();
        match map.get(&(kind, appid)) {
            Some(c) => c.clone(),
            None => {
                // Backgrounds are large (~1 MB in memory): keep only the last opened ones.
                if kind == Kind::Hero {
                    let heroes: Vec<u32> = map.keys().filter(|(k, _)| *k == Kind::Hero).map(|(_, a)| *a).collect();
                    if heroes.len() >= 3 {
                        for a in heroes {
                            if !matches!(map.get(&(Kind::Hero, a)), Some(Cover::Loading)) {
                                map.remove(&(Kind::Hero, a));
                            }
                        }
                    }
                }
                // Covers: keep no more than the limit (less in economy mode), visible ones
                // are reloaded from disk right away.
                if kind == Kind::Cover {
                    let limit = if crate::imgload::ECONOMY.load(std::sync::atomic::Ordering::Relaxed) { 48 } else { 120 };
                    if map.keys().filter(|(k, _)| *k == Kind::Cover).count() >= limit {
                        // The ones still loading stay: otherwise every visible tile asked for them again
                        // on the next frame and the loading thread got the same covers many times.
                        map.retain(|(k, _), v| *k != Kind::Cover || matches!(v, Cover::Loading));
                    }
                }
                map.insert((kind, appid), Cover::Loading);
                let _ = self.tx.send((kind, appid));
                Cover::Loading
            }
        }
    }

    /// Game cover; if not loaded yet - queue it for loading.
    pub fn get(&self, appid: u32) -> Cover {
        self.get_kind(Kind::Cover, appid)
    }

    /// Wide background for the game page.
    pub fn hero(&self, appid: u32) -> Cover {
        self.get_kind(Kind::Hero, appid)
    }

    /// Game logo (logo.png) for the game page.
    pub fn logo(&self, appid: u32) -> Cover {
        self.get_kind(Kind::Logo, appid)
    }

    /// Game icon for the list.
    pub fn icon(&self, appid: u32) -> Cover {
        self.get_kind(Kind::Icon, appid)
    }

    /// Forget all images (free memory; visible ones will load again).
    pub fn clear(&self) {
        self.map.lock().unwrap().retain(|_, c| matches!(c, Cover::Loading));
    }
}

/// Find a file in the Steam cache: first in the game folder, then in its subfolders
/// (newer Steam versions put files into hash-named subfolders).
fn local_file(steam_dir: &Path, appid: u32, file: &str) -> Option<Vec<u8>> {
    let dir = steam_dir.join("appcache").join("librarycache").join(appid.to_string());
    if let Ok(b) = std::fs::read(dir.join(file)) {
        return Some(b);
    }
    for e in std::fs::read_dir(&dir).ok()?.flatten() {
        let p = e.path();
        if p.is_dir() {
            if let Ok(b) = std::fs::read(p.join(file)) {
                return Some(b);
            }
        }
    }
    None
}

fn cdn_file(appid: u32, file: &str) -> Option<Vec<u8>> {
    let url = format!("https://shared.steamstatic.com/store_item_assets/steam/apps/{appid}/{file}");
    let (bytes, _) = crate::http::get(&url, 8 << 20, &|| true).ok()?;
    (!bytes.is_empty()).then_some(bytes)
}

/// Picture addresses of one game: newer games keep them in folders named by hash, so the plain
/// address (library_600x900.jpg) answers 404 for them.
#[derive(Clone, Default)]
struct Assets {
    cover: String,
    hero: String,
    header: String,
    icon: String,
}

/// The addresses, from the public store method (no account needed); asked once per game.
fn assets(appid: u32) -> Assets {
    static KNOWN: Mutex<Option<HashMap<u32, Assets>>> = Mutex::new(None);
    if let Some(a) = KNOWN.lock().unwrap().get_or_insert_with(HashMap::new).get(&appid) {
        return a.clone();
    }
    let input = serde_json::json!({
        "ids": [{ "appid": appid }],
        "context": { "language": crate::lang::steam(), "country_code": "US" },
        "data_request": { "include_assets": true }
    });
    let url = format!("https://api.steampowered.com/IStoreBrowseService/GetItems/v1/?input_json={}", crate::util::urlencode(&input.to_string()));
    let mut out = Assets::default();
    // Without a connection nothing is remembered: the next try can work.
    let Ok((bytes, _)) = crate::http::get(&url, 2 << 20, &|| true) else { return out };
    if let Ok(v) = serde_json::from_slice::<serde_json::Value>(&bytes) {
        let a = &v["response"]["store_items"][0]["assets"];
        let format = a["asset_url_format"].as_str().unwrap_or_default();
        let full = |k: &str| match a[k].as_str() {
            Some(f) if !f.is_empty() && format.contains("${FILENAME}") => format!("https://shared.steamstatic.com/store_item_assets/{}", format.replace("${FILENAME}", f)),
            _ => String::new(),
        };
        out = Assets { cover: full("library_capsule"), hero: full("library_hero"), header: full("header"), icon: String::new() };
        if let Some(h) = a["community_icon"].as_str().filter(|h| !h.is_empty()) {
            out.icon = format!("https://shared.steamstatic.com/community_assets/images/apps/{appid}/{h}.jpg");
        }
    }
    KNOWN.lock().unwrap().get_or_insert_with(HashMap::new).insert(appid, out.clone());
    out
}

/// The present address of a game picture whose plain address (".../steam/apps/<id>/header.jpg") is gone.
pub fn moved_picture(url: &str) -> Option<String> {
    let (_, rest) = url.split_once("/steam/apps/")?;
    let (id, file) = rest.split_once('/')?;
    let file = file.split('?').next().unwrap_or(file);
    let a = assets(id.parse().ok()?);
    let new = match file {
        "header.jpg" | "capsule_184x69.jpg" | "capsule_231x87.jpg" | "capsule_sm_120.jpg" | "capsule_616x353.jpg" => a.header,
        "library_600x900.jpg" | "library_600x900_2x.jpg" => a.cover,
        "library_hero.jpg" => a.hero,
        _ => return None,
    };
    (!new.is_empty() && new != url).then_some(new)
}

fn fetch(url: &str) -> Option<Vec<u8>> {
    if url.is_empty() {
        return None;
    }
    crate::http::get(url, 8 << 20, &|| true).ok().map(|x| x.0).filter(|b| !b.is_empty())
}

/// Game icon in the Steam cache: a file named by hash (40 hex characters).jpg.
fn local_icon(steam_dir: &Path, appid: u32) -> Option<Vec<u8>> {
    let dir = steam_dir.join("appcache").join("librarycache").join(appid.to_string());
    let is_icon = |p: &Path| {
        p.extension().is_some_and(|e| e == "jpg")
            && p.file_stem().and_then(|s| s.to_str()).is_some_and(|s| s.len() == 40 && s.bytes().all(|b| b.is_ascii_hexdigit()))
    };
    let mut dirs = vec![dir.clone()];
    dirs.extend(std::fs::read_dir(&dir).ok()?.flatten().map(|e| e.path()).filter(|p| p.is_dir()));
    for d in dirs {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let p = e.path();
            if is_icon(&p) {
                return std::fs::read(p).ok();
            }
        }
    }
    None
}

fn load(ctx: &egui::Context, steam_dir: Option<&Path>, kind: Kind, appid: u32) -> Cover {
    // Own pictures first (chosen in Vaporust), then Steam's custom artwork (userdata\<acc>\config\grid).
    if let Some(bytes) = custom_bytes(kind, appid) {
        if let Some(c) = decode(ctx, kind, appid, &bytes) {
            return c;
        }
    }
    // Non-Steam game: Steam has no images, the icon comes from its exe.
    if crate::custom::is_custom(appid) {
        if kind != Kind::Icon {
            return Cover::Missing;
        }
        let Some((side, px)) = crate::custom::exe_of(appid).and_then(|e| crate::custom::exe_icon(&e)) else {
            return Cover::Missing;
        };
        let Some(img) = image::RgbaImage::from_raw(side as u32, side as u32, px) else { return Cover::Missing };
        let small = image::imageops::resize(&img, 32, 32, image::imageops::FilterType::Triangle);
        let color = egui::ColorImage::from_rgba_unmultiplied([32, 32], small.as_raw());
        return Cover::Ready(ctx.load_texture(format!("icon{appid}"), color, egui::TextureOptions::LINEAR));
    }
    if kind == Kind::Icon {
        let Some(bytes) = steam_dir.and_then(|d| local_icon(d, appid)).or_else(|| fetch(&assets(appid).icon)) else { return Cover::Missing };
        let Ok(img) = crate::imgload::decode_limited(&bytes) else { return Cover::Missing };
        let small = image::imageops::resize(&img.to_rgba8(), 32, 32, image::imageops::FilterType::Triangle);
        let color = egui::ColorImage::from_rgba_unmultiplied([32, 32], small.as_raw());
        return Cover::Ready(ctx.load_texture(format!("icon{appid}"), color, egui::TextureOptions::LINEAR));
    }
    let file = match kind {
        Kind::Cover => "library_600x900.jpg",
        Kind::Logo => "logo.png",
        _ => "library_hero.jpg",
    };
    let bytes = steam_dir.and_then(|d| local_file(d, appid, file)).or_else(|| cdn_file(appid, file)).or_else(|| {
        let a = match kind {
            Kind::Cover => assets(appid).cover,
            Kind::Hero => {
                let a = assets(appid);
                if a.hero.is_empty() { a.header } else { a.hero }
            }
            _ => String::new(),
        };
        fetch(&a)
    });
    let Some(bytes) = bytes else { return Cover::Missing };
    decode(ctx, kind, appid, &bytes).unwrap_or(Cover::Missing)
}

/// Decode and scale a picture for its place (cover, background, logo, icon).
fn decode(ctx: &egui::Context, kind: Kind, appid: u32, bytes: &[u8]) -> Option<Cover> {
    let img = crate::imgload::decode_limited(bytes).ok()?;
    if kind == Kind::Icon {
        let small = image::imageops::resize(&img.to_rgba8(), 32, 32, image::imageops::FilterType::Triangle);
        let color = egui::ColorImage::from_rgba_unmultiplied([32, 32], small.as_raw());
        return Some(Cover::Ready(ctx.load_texture(format!("icon{appid}"), color, egui::TextureOptions::LINEAR)));
    }
    let rgba = img.to_rgba8();
    let (w, h) = match kind {
        Kind::Logo => {
            let w = 480.min(rgba.width());
            (w, (rgba.height() as f32 * w as f32 / rgba.width() as f32) as u32)
        }
        Kind::Cover => {
            // The tile stretches with the window (up to ~200 points): cover 180x270, 140x210 in economy mode.
            if crate::imgload::ECONOMY.load(std::sync::atomic::Ordering::Relaxed) { (W, H) } else { (180, 270) }
        }
        _ => {
            let hw = if crate::imgload::ECONOMY.load(std::sync::atomic::Ordering::Relaxed) { 640 } else { HERO_W };
            let w = hw.min(rgba.width());
            (w, (rgba.height() as f32 * w as f32 / rgba.width() as f32) as u32)
        }
    };
    let small = image::imageops::resize(&rgba, w, h.max(1), image::imageops::FilterType::Triangle);
    let color = egui::ColorImage::from_rgba_unmultiplied([w as usize, h.max(1) as usize], small.as_raw());
    let name = format!("{}{appid}", match kind { Kind::Cover => "cover", Kind::Logo => "logo", _ => "hero" });
    Some(Cover::Ready(ctx.load_texture(name, color, egui::TextureOptions::LINEAR)))
}

/// Own artwork chosen in Vaporust: (kind, appid) -> file. Kinds: 0 cover, 1 background, 2 logo, 3 icon.
pub static CUSTOM: Mutex<Option<HashMap<(u8, u32), PathBuf>>> = Mutex::new(None);
/// Steam's custom artwork folder of the signed-in account (userdata\<acc>\config\grid).
pub static GRID: Mutex<Option<PathBuf>> = Mutex::new(None);

fn kind_no(kind: Kind) -> u8 {
    match kind {
        Kind::Cover => 0,
        Kind::Hero => 1,
        Kind::Logo => 2,
        Kind::Icon => 3,
    }
}

/// The file names Steam uses in its grid folder (as the "Set custom artwork" menu writes them).
pub fn grid_names(kind: u8, appid: u32) -> Vec<String> {
    let base = match kind {
        0 => format!("{appid}p"),
        1 => format!("{appid}_hero"),
        2 => format!("{appid}_logo"),
        _ => format!("{appid}_icon"),
    };
    ["png", "jpg", "jpeg", "webp"].iter().map(|e| format!("{base}.{e}")).collect()
}

fn custom_bytes(kind: Kind, appid: u32) -> Option<Vec<u8>> {
    let k = kind_no(kind);
    let own = CUSTOM.lock().unwrap().as_ref().and_then(|m| m.get(&(k, appid)).cloned());
    if let Some(b) = own.and_then(|p| std::fs::read(p).ok()) {
        return Some(b);
    }
    let grid = GRID.lock().unwrap().clone()?;
    grid_names(k, appid).into_iter().find_map(|n| std::fs::read(grid.join(n)).ok())
}

impl Covers {
    /// Forget one game's pictures (after its artwork changed).
    pub fn forget(&self, appid: u32) {
        self.map.lock().unwrap().retain(|(_, a), _| *a != appid);
    }
}

static LAST_ACC: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(u64::MAX);

/// Keep the artwork sources current: own pictures from settings (once, then on every change) and
/// Steam's grid folder of the signed-in account. Cheap: called every frame.
pub fn tick(covers: &Covers, steam_dir: Option<&Path>, art: &std::collections::BTreeMap<u32, [Option<String>; 4]>) {
    if CUSTOM.lock().unwrap().is_none() {
        sync_custom(art);
    }
    let acc = crate::launchopts::ACCOUNT.load(std::sync::atomic::Ordering::Relaxed);
    if LAST_ACC.swap(acc, std::sync::atomic::Ordering::Relaxed) != acc {
        let grid = steam_dir.and_then(crate::launchopts::find_localconfig).and_then(|p| p.parent().map(|c| c.join("grid")));
        let grid = grid.filter(|g| g.is_dir());
        let old = std::mem::replace(&mut *GRID.lock().unwrap(), grid.clone());
        if old != grid {
            // Another account: its own artwork instead of the previous one's.
            covers.clear();
        }
    }
}

/// Settings -> the map the loader reads.
pub fn sync_custom(art: &std::collections::BTreeMap<u32, [Option<String>; 4]>) {
    let mut m = HashMap::new();
    for (appid, files) in art {
        for (k, f) in files.iter().enumerate() {
            if let Some(f) = f {
                m.insert((k as u8, *appid), PathBuf::from(f));
            }
        }
    }
    *CUSTOM.lock().unwrap() = Some(m);
}
