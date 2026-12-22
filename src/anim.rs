//! Animated Steam stickers (APNG). The egui loader shows only the first frame of an APNG,
//! so we lay out the frames ourselves: the bytes come from the same egui http loader
//! (ctx.try_load_bytes), decoded with image::codecs::png::ApngDecoder, frames become textures.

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
    /// VAPORUST_APNG=<sticker file> cargo test apng_frames -- --ignored --nocapture
    #[test]
    #[ignore]
    fn apng_frames() {
        let bytes = std::fs::read(std::env::var("VAPORUST_APNG").unwrap()).unwrap();
        let a = super::decode(&bytes).expect("must be an animation");
        println!("frames={}", a.len());
    }
}
