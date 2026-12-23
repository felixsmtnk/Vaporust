//! Game trailers inside Vaporust: a separate window with the player from vendor/video (adapted from
//! SteamInRust, MIT). Steam serves trailers as HLS (fMP4 segments); Windows Media Foundation decodes
//! them, WASAPI plays the sound. No browser and no extra programs. If the system has no decoder
//! (Windows N without the Media Feature Pack), the window offers the browser.

use eframe::egui;
use std::sync::Mutex;

/// A trailer asked from any page: (address, title).
static REQ: Mutex<Option<(String, String)>> = Mutex::new(None);

/// Open the trailer: in the program (setting on) or in the browser.
pub fn open(ctx: &egui::Context, url: &str, title: &str) {
    if IN_APP.load(std::sync::atomic::Ordering::Relaxed) && playable(url) {
        *REQ.lock().unwrap() = Some((url.to_string(), title.to_string()));
        ctx.request_repaint();
    } else {
        crate::util::open_url(ctx, url);
    }
}

static IN_APP: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

pub fn set_in_app(on: bool) {
    IN_APP.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// What the player understands: Steam's HLS playlists and plain MP4 files.
fn playable(url: &str) -> bool {
    let path = url.split(['?', '#']).next().unwrap_or("");
    url.starts_with("https://") && (path.ends_with(".m3u8") || path.ends_with(".mp4"))
}

fn source(url: &str) -> video::Source {
    let path = url.split(['?', '#']).next().unwrap_or("");
    if path.ends_with(".mp4") {
        video::Source::Mp4(url.to_string())
    } else {
        video::Source::Hls(url.to_string())
    }
}

fn runtime() -> &'static tokio::runtime::Runtime {
    static RT: std::sync::OnceLock<tokio::runtime::Runtime> = std::sync::OnceLock::new();
    RT.get_or_init(|| tokio::runtime::Builder::new_multi_thread().worker_threads(1).thread_name("trailer-net").enable_all().build().expect("trailer runtime"))
}

pub struct TrailerWin {
    player: video::Player,
    url: String,
    title: String,
    /// The slider is being dragged: the position it shows (seek on release).
    drag: Option<f64>,
    /// The failure is already in the log.
    logged: bool,
    full: bool,
}

fn clock(t: f64) -> String {
    let s = t.max(0.0) as u64;
    format!("{}:{:02}", s / 60, s % 60)
}

/// Draw the trailer window if one is open (call every frame of the main window).
pub fn tick(ctx: &egui::Context, win: &mut Option<TrailerWin>, volume: &mut f32) {
    if let Some((url, title)) = REQ.lock().unwrap().take() {
        let opts = video::Options { autoplay: true, muted: false, volume: *volume, looping: false, width: 854 };
        *win = Some(TrailerWin { player: video::Player::new(runtime().handle(), ctx, source(&url), opts), url, title, drag: None, logged: false, full: false });
    }
    let Some(w) = win.as_mut() else { return };
    let mut close = false;
    let id = egui::ViewportId::from_hash_of("vaporust_trailer");
    let builder = egui::ViewportBuilder::default()
        .with_title(trf!("Трейлер: {}", "Trailer: {}", w.title))
        .with_inner_size([960.0, 600.0])
        .with_min_inner_size([480.0, 320.0])
        .with_icon(crate::icons::icon(crate::icons::Kind::Launcher));
    ctx.show_viewport_immediate(id, builder, |ctx, _| {
        let (closed, esc, f11, still) =
            ctx.input(|i| (i.viewport().close_requested(), i.key_pressed(egui::Key::Escape), i.key_pressed(egui::Key::F11), i.pointer.time_since_last_movement()));
        let was = w.full;
        // Esc leaves the full screen first, then closes the window.
        if closed || (esc && !w.full) {
            close = true;
        } else if esc || f11 {
            w.full = !w.full;
        }
        w.player.poll(ctx);
        // On the full screen the bar and the mouse hide when the mouse rests.
        let bar = !w.full || still < 2.5 || w.player.is_paused();
        if !bar {
            ctx.set_cursor_icon(egui::CursorIcon::None);
        }
        egui::TopBottomPanel::bottom("trailer_bar").frame(egui::Frame::none().fill(crate::theme::TOP()).inner_margin(egui::Margin::symmetric(10.0, 6.0))).show_animated(ctx, bar, |ui| {
            controls(ui, w, volume);
        });
        egui::CentralPanel::default().frame(egui::Frame::none().fill(egui::Color32::BLACK)).show(ctx, |ui| {
            let area = ui.available_rect_before_wrap();
            let resp = ui.allocate_rect(area, egui::Sense::click());
            match w.player.status() {
                video::Status::Failed => {
                    ui.painter().text(area.center() - egui::vec2(0.0, 14.0), egui::Align2::CENTER_CENTER, tr!("Видео не воспроизводится", "The video does not play"), egui::FontId::proportional(18.0), egui::Color32::WHITE);
                    let why = w.player.error().unwrap_or_default();
                    ui.painter().text(
                        area.center() + egui::vec2(0.0, 12.0),
                        egui::Align2::CENTER_CENTER,
                        tr!("В Windows может не быть видеокодеков (выпуски N). Откройте трейлер в браузере.", "Windows may lack video codecs (N editions). Open the trailer in the browser."),
                        egui::FontId::proportional(13.0),
                        crate::theme::WEAK,
                    );
                    if !why.is_empty() && !std::mem::replace(&mut w.logged, true) {
                        crate::errlog::write(tr!("трейлер", "trailer"), &why);
                    }
                }
                _ => {
                    if let Some((tex, size)) = w.player.texture().filter(|(_, s)| s.x > 0.0 && s.y > 0.0) {
                        // Keep the picture's proportions inside the window.
                        let scale = (area.width() / size.x).min(area.height() / size.y);
                        let r = egui::Rect::from_center_size(area.center(), size * scale);
                        ui.painter().image(tex, r, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), egui::Color32::WHITE);
                    }
                    if matches!(w.player.status(), video::Status::Loading | video::Status::Buffering) {
                        ui.painter().text(area.center(), egui::Align2::CENTER_CENTER, tr!("Загрузка...", "Loading..."), egui::FontId::proportional(16.0), egui::Color32::WHITE);
                        ctx.request_repaint_after(std::time::Duration::from_millis(200));
                    }
                }
            }
            if resp.clicked() {
                w.player.toggle();
            }
            if resp.double_clicked() {
                w.full = !w.full;
            }
        });
        if w.full != was {
            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(w.full));
        }
    });
    if close {
        // Dropping the player stops the download, the decoders and the sound.
        *win = None;
    }
}

fn controls(ui: &mut egui::Ui, w: &mut TrailerWin, volume: &mut f32) {
    ui.horizontal(|ui| {
        let playing = !w.player.is_paused() && w.player.status() != video::Status::Ended;
        let text = if playing { tr!("Пауза", "Pause") } else { tr!("Играть", "Play") };
        if ui.button(text).clicked() {
            if w.player.status() == video::Status::Ended {
                w.player.seek(0.0);
                w.player.play();
            } else {
                w.player.toggle();
            }
        }
        let dur = w.player.duration();
        let pos = w.drag.unwrap_or_else(|| w.player.position());
        ui.label(egui::RichText::new(format!("{} / {}", clock(pos), clock(dur))).monospace().size(12.0));
        // Right side first, then the slider fills what is left.
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let text = if w.full { tr!("Обычный размер", "Exit full screen") } else { tr!("На весь экран", "Full screen") };
            if ui.small_button(text).on_hover_text("F11").clicked() {
                w.full = !w.full;
            }
            if ui.small_button(tr!("В браузере", "In the browser")).clicked() {
                crate::util::open_url(ui.ctx(), &w.url);
            }
            let q = w.player.qualities();
            if q.len() > 1 {
                let (cur, auto) = w.player.quality();
                let label = if auto { tr!("Авто", "Auto").to_string() } else { q.get(cur).map(|x| format!("{}p", x.height)).unwrap_or_default() };
                egui::ComboBox::from_id_salt("trailer_q").selected_text(label).width(70.0).show_ui(ui, |ui| {
                    if ui.selectable_label(auto, tr!("Авто", "Auto")).clicked() {
                        w.player.set_quality(None);
                    }
                    for (i, x) in q.iter().enumerate() {
                        if ui.selectable_label(!auto && cur == i, format!("{}p", x.height)).clicked() {
                            w.player.set_quality(Some(i));
                        }
                    }
                });
            }
            if w.player.has_audio() {
                if ui.add(egui::Slider::new(volume, 0.0..=1.0).show_value(false)).changed() {
                    w.player.set_volume(*volume);
                    w.player.set_muted(false);
                }
                let muted = w.player.muted();
                if ui.small_button(if muted { tr!("Звук выкл.", "Muted") } else { tr!("Звук", "Sound") }).clicked() {
                    w.player.set_muted(!muted);
                }
            }
            if dur > 0.0 {
                ui.spacing_mut().slider_width = ui.available_width().max(60.0);
                let mut p = pos;
                let r = ui.add(egui::Slider::new(&mut p, 0.0..=dur).show_value(false));
                if r.dragged() || r.changed() {
                    w.drag = Some(p);
                }
                if r.drag_stopped() || (r.changed() && !r.dragged()) {
                    w.player.seek(p);
                    w.drag = None;
                }
            }
        });
    });
}

#[cfg(test)]
mod tests {
    #[test]
    fn what_plays() {
        assert!(super::playable("https://video.akamai.steamstatic.com/a/hls_264_master.m3u8?t=1"));
        assert!(super::playable("https://x/movie_max.mp4"));
        assert!(!super::playable("https://x/dash_h264.mpd?t=1"));
        assert!(!super::playable("http://x/a.m3u8"));
        assert!(matches!(super::source("https://x/movie.mp4?t=2"), video::Source::Mp4(_)));
    }
}

#[cfg(test)]
mod live {
    /// Live: a real Steam trailer (Hades) plays muted for a few seconds and gives frames.
    #[test]
    #[ignore]
    fn trailer_plays_live() {
        let ctx = eframe::egui::Context::default();
        let url = "https://video.akamai.steamstatic.com/store_trailers/1145360/312686/b0312c49135823cc34946e98148abfb8da71f0fb/1750627549/hls_264_master.m3u8?t=1600353465";
        let opts = video::Options { autoplay: true, muted: true, volume: 0.0, looping: false, width: 640 };
        let mut p = video::Player::new(super::runtime().handle(), &ctx, super::source(url), opts);
        let started = std::time::Instant::now();
        let mut frames = 0;
        let mut last = -1.0;
        while started.elapsed() < std::time::Duration::from_secs(15) {
            let _ = ctx.run(Default::default(), |ctx| p.poll(ctx));
            if p.texture().is_some() && p.position() != last {
                frames += 1;
                last = p.position();
            }
            std::thread::sleep(std::time::Duration::from_millis(30));
        }
        println!("status {:?}, error {:?}, position {:.1} of {:.1}, frames {frames}, qualities {:?}", p.status(), p.error(), p.position(), p.duration(), p.qualities());
        assert!(frames > 30, "too few frames");
    }
}
