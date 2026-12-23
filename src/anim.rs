//! Animated Steam pictures: stickers and avatar frames (APNG), animated avatars (GIF). The egui loader shows only the first frame of an APNG,
//! so we lay out the frames ourselves: the bytes come from the same egui http loader
//! (ctx.try_load_bytes), decoded with the image crate, frames become textures.

use eframe::egui;
use std::collections::HashMap;

/// Maximum number of frames read from a file.
const MAX_FRAMES: usize = 300;
/// How many frames we keep (each 150x150 ≈ 90 KB): 64 frames ≈ 5.5 MB per sticker.
const KEEP_FRAMES: usize = 64;
/// We do not repaint more often than this for animation.
const MAX_FPS: f64 = 12.0;

pub struct Anim {
    frames: Vec<(egui::TextureHandle, f64)>, // texture and frame duration, s
    total: f64,
}

pub enum State {
    Ready(Anim),
    /// Not an animation or failed to parse - draw as a plain image.
    Static,
}

/// How many unpacked stickers are kept (each up to about 5.5 MB): the longest unseen one goes first.
const KEEP_ANIMS: usize = 24;

/// Frames unpacked in another thread: image, duration in seconds.
type Frames = Option<Vec<(egui::ColorImage, f64)>>;

#[derive(Default)]
pub struct Cache {
    map: HashMap<String, State>,
    /// When each one was last drawn (egui time).
    seen: HashMap<String, f64>,
    work: HashMap<String, crate::util::Later<Frames>>,
}

impl Cache {
    fn trim(&mut self) {
        while self.map.len() > KEEP_ANIMS {
            let Some(old) = self.map.keys().min_by(|a, b| self.seen.get(*a).unwrap_or(&0.0).total_cmp(self.seen.get(*b).unwrap_or(&0.0))).cloned() else { return };
            self.map.remove(&old);
            self.seen.remove(&old);
        }
    }
}

impl Cache {
    /// Draw the image at the URL with size `size`, animated if it is an APNG.
    pub fn show(&mut self, ui: &mut egui::Ui, url: &str, size: egui::Vec2) -> egui::Response {
        // Animations disabled in settings: first frame, without decoding all frames.
        if !crate::imgload::animations() {
            return ui.add(egui::Image::new(url).fit_to_exact_size(size));
        }
        self.seen.insert(url.to_string(), ui.input(|i| i.time));
        if let Some(frames) = self.work.get(url).and_then(|w| w.get()).cloned() {
            self.work.remove(url);
            let st = frames.map_or(State::Static, |f| State::Ready(textures(ui.ctx(), url, f)));
            self.map.insert(url.to_string(), st);
            self.trim();
        }
        if !self.map.contains_key(url) {
            let bytes = if self.work.contains_key(url) { Ok(egui::load::BytesPoll::Pending { size: None }) } else { ui.ctx().try_load_bytes(url) };
            let bytes = match bytes {
                Ok(egui::load::BytesPoll::Ready { bytes, .. }) => {
                    // Unpacking a sticker takes tens of milliseconds: the window does not wait.
                    self.work.insert(url.to_string(), crate::util::Later::new(ui.ctx(), move || decode(&bytes)));
                    Ok(egui::load::BytesPoll::Pending { size: None })
                }
                other => other,
            };
            match bytes {
                Ok(_) => {
                    let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::hover());
                    ui.painter().circle_stroke(rect.center(), size.x * 0.15, ui.visuals().widgets.noninteractive.fg_stroke);
                    // The loader wakes only the main window, so the chat window checks by itself.
                    ui.ctx().request_repaint_after(std::time::Duration::from_millis(250));
                    return resp;
                }
                Err(_) => {
                    self.map.insert(url.to_string(), State::Static);
                }
            }
        }
        match self.map.get(url) {
            Some(State::Ready(a)) => {
                let t = ui.input(|i| i.time) % a.total;
                let mut acc = 0.0;
                let mut idx = 0;
                for (i, (_, d)) in a.frames.iter().enumerate() {
                    acc += d;
                    if t < acc {
                        idx = i;
                        break;
                    }
                }
                let resp = ui.add(egui::Image::new((a.frames[idx].0.id(), size)));
                // Saving the GPU: animate only when the sticker is visible and the window is active
                // (or hovered), and no faster than MAX_FPS. Otherwise the current frame stays.
                let active = ui.ctx().input(|i| i.focused || i.pointer.has_pointer());
                if active && ui.is_rect_visible(resp.rect) {
                    let wait = (acc - t).max(1.0 / MAX_FPS);
                    ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(wait));
                }
                resp
            }
            _ => ui.add(egui::Image::new(url).fit_to_exact_size(size)),
        }
    }
}

// ---------- Small moving pictures: avatars and frames ----------

/// Frames kept of one avatar or frame (a large one, on a profile, moves smoothly), and the memory all
/// of them may take.
const SMALL_FRAMES: usize = 36;
const LARGE_FRAMES: usize = 90;
const SMALL_BYTES: usize = 40 << 20;
/// Pictures wider than this are large.
const LARGE: u32 = 128;
/// Repaints per second for the large ones.
const LARGE_FPS: f64 = 30.0;
/// How many are unpacked at the same time.
const SMALL_WORK: usize = 2;

struct Small {
    state: State,
    bytes: usize,
    seen: f64,
}

#[derive(Default)]
struct Smalls {
    map: HashMap<String, Small>,
    work: HashMap<String, crate::util::Later<Frames>>,
}

thread_local! {
    static SMALLS: std::cell::RefCell<Smalls> = std::cell::RefCell::new(Smalls::default());
}

/// Draws the current frame of a GIF or APNG in `r`. The frames are kept in the size they are shown in,
/// so an avatar in a list costs little. False - animations are off, the picture is not an animation or
/// is not ready yet: the caller draws a still one.
pub fn paint(ui: &egui::Ui, url: &str, r: egui::Rect) -> bool {
    if url.is_empty() || !crate::imgload::animations() {
        return false;
    }
    let ctx = ui.ctx();
    // Exactly the size on the screen: a picture stretched even a little is blurred.
    let px = (r.width() * ctx.pixels_per_point()).round().clamp(16.0, 448.0) as u32;
    let key = format!("{url}@{px}");
    let now = ui.input(|i| i.time);
    SMALLS.with(|s| {
        let s = &mut *s.borrow_mut();
        if let Some(frames) = s.work.get(&key).and_then(|w| w.get()).cloned() {
            s.work.remove(&key);
            let bytes = frames.iter().flatten().map(|f| f.0.pixels.len() * 4).sum();
            let state = frames.map_or(State::Static, |f| State::Ready(textures(ctx, &key, f)));
            s.map.insert(key.clone(), Small { state, bytes, seen: now });
            // The longest unseen ones go first.
            while s.map.values().map(|x| x.bytes).sum::<usize>() > SMALL_BYTES {
                let Some(old) = s.map.iter().filter(|(k, x)| **k != key && x.bytes > 0).min_by(|a, b| a.1.seen.total_cmp(&b.1.seen)).map(|x| x.0.clone()) else { break };
                s.map.remove(&old);
            }
        }
        let Some(x) = s.map.get_mut(&key) else {
            if !s.work.contains_key(&key) && s.work.len() < SMALL_WORK {
                match ctx.try_load_bytes(url) {
                    Ok(egui::load::BytesPoll::Ready { bytes, .. }) => {
                        s.work.insert(key, crate::util::Later::new(ctx, move || decode_small(&bytes, px)));
                    }
                    Ok(_) => {}
                    Err(_) => {
                        s.map.insert(key, Small { state: State::Static, bytes: 0, seen: now });
                        return false;
                    }
                }
            }
            ctx.request_repaint_after(std::time::Duration::from_millis(300));
            return false;
        };
        x.seen = now;
        let State::Ready(a) = &x.state else { return false };
        let t = now % a.total;
        let mut end = 0.0;
        let mut i = 0;
        for (n, f) in a.frames.iter().enumerate() {
            end += f.1;
            if t < end {
                i = n;
                break;
            }
        }
        ui.painter().image(a.frames[i].0.id(), r, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), egui::Color32::WHITE);
        // Another program is in front: the picture stays.
        if ui.is_rect_visible(r) && ctx.input(|i| i.focused || i.pointer.has_pointer()) {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64((end - t).max(1.0 / if px > LARGE { LARGE_FPS } else { MAX_FPS })));
        }
        true
    })
}

/// Frames of a GIF or APNG no bigger than `px`.
fn decode_small(bytes: &[u8], px: u32) -> Frames {
    use image::AnimationDecoder;
    let cur = std::io::Cursor::new(bytes);
    let size = |(w, h): (u32, u32)| w > 0 && h > 0 && w <= 1024 && h <= 1024;
    let mut it: Box<dyn Iterator<Item = image::ImageResult<image::Frame>>> = if bytes.starts_with(b"GIF8") {
        let d = image::codecs::gif::GifDecoder::new(cur).ok()?;
        if !size(image::ImageDecoder::dimensions(&d)) {
            return None;
        }
        Box::new(d.into_frames())
    } else {
        let d = image::codecs::png::PngDecoder::new(cur).ok()?;
        if !size(image::ImageDecoder::dimensions(&d)) || !d.is_apng().ok()? {
            return None;
        }
        Box::new(d.apng().ok()?.into_frames())
    };
    let mut raw: Vec<(egui::ColorImage, f64)> = Vec::new();
    // A broken end of the file does not take away the frames before it.
    while let Some(Ok(f)) = it.next() {
        let (n, d) = f.delay().numer_denom_ms();
        let secs = if n == 0 { 0.1 } else { n as f64 / d.max(1) as f64 / 1000.0 }.max(0.02);
        let mut b = f.into_buffer();
        // Multiplied by the opacity before it is made smaller: otherwise the hidden colour of clear
        // points gets into the edges as a dark fringe.
        for p in b.pixels_mut() {
            let a = p.0[3] as u16;
            for c in &mut p.0[..3] {
                *c = (*c as u16 * a / 255) as u8;
            }
        }
        let k = (px as f32 / b.width().max(b.height()) as f32).min(1.0);
        let (w, h) = (((b.width() as f32 * k) as u32).max(1), ((b.height() as f32 * k) as u32).max(1));
        let b = if k < 1.0 { image::imageops::thumbnail(&b, w, h) } else { b };
        raw.push((egui::ColorImage { size: [w as usize, h as usize], pixels: b.pixels().map(|p| egui::Color32::from_rgba_premultiplied(p.0[0], p.0[1], p.0[2], p.0[3])).collect() }, secs));
        if raw.len() >= MAX_FRAMES {
            break;
        }
    }
    if raw.len() < 2 {
        return None;
    }
    let step = raw.len().div_ceil(if px > LARGE { LARGE_FRAMES } else { SMALL_FRAMES });
    let mut out: Vec<(egui::ColorImage, f64)> = Vec::new();
    for (i, (img, secs)) in raw.into_iter().enumerate() {
        match out.last_mut() {
            Some(l) if i % step != 0 => l.1 += secs,
            _ => out.push((img, secs)),
        }
    }
    Some(out)
}

fn textures(ctx: &egui::Context, url: &str, frames: Vec<(egui::ColorImage, f64)>) -> Anim {
    let total = frames.iter().map(|f| f.1).sum();
    let frames = frames.into_iter().enumerate().map(|(i, (img, secs))| (ctx.load_texture(format!("{url}#{i}"), img, Default::default()), secs)).collect();
    Anim { frames, total }
}

fn decode(bytes: &[u8]) -> Frames {
    use image::codecs::png::PngDecoder;
    use image::AnimationDecoder;
    let dec = PngDecoder::new(std::io::Cursor::new(bytes)).ok()?;
    if !dec.is_apng().ok()? {
        return None;
    }
    // Stickers are a few hundred pixels: a huge animation is not decoded at all, and the frames kept
    // in memory before thinning stay within about 128 MB.
    let (w, h) = image::ImageDecoder::dimensions(&dec);
    let frame_bytes = (w as usize).saturating_mul(h as usize).saturating_mul(4);
    if w == 0 || h == 0 || w > 1024 || h > 1024 {
        return None;
    }
    let max_frames = (128 * 1024 * 1024 / frame_bytes).clamp(2, MAX_FRAMES);
    // First all frames (ApngDecoder already composes full images), then thinning.
    let mut raw = Vec::new();
    for f in dec.apng().ok()?.into_frames().take(max_frames) {
        let f = f.ok()?;
        let (n, d) = f.delay().numer_denom_ms();
        // Browsers show zero-delay frames for ~0.1 s.
        let secs = if n == 0 { 0.1 } else { n as f64 / d.max(1) as f64 / 1000.0 }.max(0.02);
        raw.push((f.into_buffer(), secs));
    }
    if raw.len() < 2 {
        return None;
    }
    // At most KEEP_FRAMES frames: skipped frames add their time to the kept one.
    let step = raw.len().div_ceil(KEEP_FRAMES);
    let mut frames = Vec::new();
    for chunk in raw.chunks(step) {
        let secs: f64 = chunk.iter().map(|(_, s)| s).sum();
        let buf = &chunk[0].0;
        let img = egui::ColorImage::from_rgba_unmultiplied(
            [buf.width() as usize, buf.height() as usize],
            buf.as_raw(),
        );
        frames.push((img, secs));
    }
    Some(frames)
}

#[cfg(test)]
mod tests {
    #[test]
    fn small_frames_of_a_gif() {
        use image::codecs::gif::GifEncoder;
        let mut bytes = Vec::new();
        {
            let mut e = GifEncoder::new(&mut bytes);
            for i in 0..80u8 {
                let img = image::RgbaImage::from_pixel(100, 50, image::Rgba([i * 3, 0, 0, 255]));
                e.encode_frame(image::Frame::from_parts(img, 0, 0, image::Delay::from_numer_denom_ms(50, 1))).unwrap();
            }
        }
        let f = super::decode_small(&bytes, 48).expect("an animation");
        assert!(f.len() <= super::SMALL_FRAMES && f.len() > 20);
        assert_eq!(f[0].0.size, [48, 24]);
        assert!((f.iter().map(|x| x.1).sum::<f64>() - 4.0).abs() < 0.01);
        assert!(super::decode_small(b"not a picture", 48).is_none());
        // A cut file still gives its first frames.
        assert!(super::decode_small(&bytes[..bytes.len() / 2], 48).is_some());
    }

    /// VAPORUST_APNG=<sticker file> cargo test apng_frames -- --ignored --nocapture
    #[test]
    #[ignore]
    fn apng_frames() {
        let bytes = std::fs::read(std::env::var("VAPORUST_APNG").unwrap()).unwrap();
        let a = super::decode(&bytes).expect("must be an animation");
        println!("frames={}", a.len());
    }
}
