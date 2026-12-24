//! Soundtracks from the library (like "Music" in Steam): steamapps\music\* folders and "Soundtrack"
//! / "OST" folders inside installed games. MP3, WAV and WMA play right in the program (Windows MCI, no
//! extra libraries); FLAC, OGG and others open in the Windows player.

use crate::LauncherApp;
use eframe::egui;
use std::path::{Path, PathBuf};

const AUDIO: [&str; 7] = ["mp3", "wav", "wma", "flac", "ogg", "m4a", "aac"];
const PLAYABLE: [&str; 3] = ["mp3", "wav", "wma"];

#[derive(Clone, Debug)]
pub struct Album {
    pub name: String,
    pub dir: PathBuf,
    pub tracks: Vec<PathBuf>,
}

#[derive(Default)]
pub struct Music {
    pub albums: Option<Vec<Album>>,
    pub album: usize,
    /// Playing track: (album, number).
    pub playing: Option<(usize, usize)>,
    pub paused: bool,
    pub volume: f32,
    /// The volume was set once (0 is a choice too).
    ready: bool,
    /// The search for albums runs in its own thread: it walks through all libraries.
    scan: Option<std::sync::mpsc::Receiver<Vec<Album>>>,
    /// Position and length, read twice a second.
    pos: Option<(std::time::Instant, Option<(u64, u64)>)>,
}

fn ext(p: &Path) -> String {
    p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default()
}

fn collect(dir: &Path, depth: u32, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut entries: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
    entries.sort();
    for p in entries {
        if p.is_dir() {
            if depth > 0 {
                collect(&p, depth - 1, out);
            }
        } else if AUDIO.contains(&ext(&p).as_str()) {
            out.push(p);
        }
    }
}

/// Find soundtracks in all Steam libraries.
pub fn scan(steam_dir: &Path) -> Vec<Album> {
    let mut albums = Vec::new();
    for lib in crate::local::library_dirs(steam_dir) {
        let apps = lib.join("steamapps");
        // Steam installs soundtrack DLC into steamapps\music\<name>.
        if let Ok(rd) = std::fs::read_dir(apps.join("music")) {
            for e in rd.flatten() {
                let mut tracks = Vec::new();
                collect(&e.path(), 3, &mut tracks);
                if !tracks.is_empty() {
                    albums.push(Album { name: e.file_name().to_string_lossy().into_owned(), dir: e.path(), tracks });
                }
            }
        }
        // "Soundtrack" / "OST" folders inside games (two levels deep).
        if let Ok(rd) = std::fs::read_dir(apps.join("common")) {
            for game in rd.flatten() {
                let mut stack = vec![(game.path(), 0u32)];
                while let Some((d, depth)) = stack.pop() {
                    let Ok(sub) = std::fs::read_dir(&d) else { continue };
                    for s in sub.flatten() {
                        let p = s.path();
                        if !p.is_dir() {
                            continue;
                        }
                        let n = s.file_name().to_string_lossy().to_lowercase();
                        if n.contains("soundtrack") || n == "ost" || n.ends_with(" ost") || n.starts_with("ost ") {
                            let mut tracks = Vec::new();
                            collect(&p, 2, &mut tracks);
                            if !tracks.is_empty() {
                                albums.push(Album { name: format!("{} - {}", game.file_name().to_string_lossy(), s.file_name().to_string_lossy()), dir: p.clone(), tracks });
                            }
                        } else if depth < 1 {
                            stack.push((p, depth + 1));
                        }
                    }
                }
            }
        }
    }
    albums.sort_by_key(|a| a.name.to_lowercase());
    albums
}

#[cfg(windows)]
fn mci(cmd: &str) -> Result<String, String> {
    use windows_sys::Win32::Media::Multimedia::mciSendStringW;
    let w: Vec<u16> = cmd.encode_utf16().chain(std::iter::once(0)).collect();
    let mut buf = [0u16; 256];
    // SAFETY: the command ends with a zero, the length is that of `buf`.
    let r = unsafe { mciSendStringW(w.as_ptr(), buf.as_mut_ptr(), buf.len() as u32, std::ptr::null_mut()) };
    if r != 0 {
        return Err(trf!("ошибка MCI {r}", "MCI error {r}"));
    }
    let len = buf.iter().position(|c| *c == 0).unwrap_or(0);
    Ok(String::from_utf16_lossy(&buf[..len]))
}

#[cfg(not(windows))]
fn mci(_cmd: &str) -> Result<String, String> {
    Err(tr!("только Windows", "Windows only").into())
}

fn stop_all() {
    let _ = mci("close vaporust_music");
}

fn play_file(p: &Path, volume: f32) -> Result<(), String> {
    stop_all();
    // One device type for MP3, WMA and WAV: "mpegvideo" (DirectShow) also plays WAV and, unlike
    // "waveaudio", has a volume control.
    mci(&format!("open \"{}\" type mpegvideo alias vaporust_music", p.display()))?;
    let _ = mci(&format!("setaudio vaporust_music volume to {}", (volume * 1000.0) as u32));
    mci("play vaporust_music").map(|_| ())
}

/// Position and length of the current track, ms.
fn position() -> Option<(u64, u64)> {
    let _ = mci("set vaporust_music time format milliseconds");
    let pos = mci("status vaporust_music position").ok()?.trim().parse().ok()?;
    let len = mci("status vaporust_music length").ok()?.trim().parse().ok()?;
    Some((pos, len))
}

fn mmss(ms: u64) -> String {
    format!("{}:{:02}", ms / 60000, ms / 1000 % 60)
}

impl LauncherApp {
    pub(crate) fn open_music(&mut self) {
        self.close_extras(crate::View::Music);
        self.view = crate::View::Music;
        if !self.music.ready {
            self.music.ready = true;
            self.music.volume = 0.8;
        }
    }

    /// Look for albums again (in the background).
    fn find_music(&mut self, ctx: &egui::Context) {
        let Some(dir) = self.steam.as_ref().map(|s| s.dir.clone()) else {
            self.music.albums = Some(Vec::new());
            return;
        };
        let (tx, rx) = std::sync::mpsc::channel();
        self.music.scan = Some(rx);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(scan(&dir));
            ctx.request_repaint();
        });
    }

    pub(crate) fn music_contents(&mut self, ui: &mut egui::Ui) {
        if let Some(found) = self.music.scan.as_ref().and_then(|r| r.try_recv().ok()) {
            // The playing track may have another number now.
            let track = self.music.playing.and_then(|(a, t)| self.music.albums.as_ref()?.get(a)?.tracks.get(t).cloned());
            self.music.playing = track.and_then(|p| found.iter().enumerate().find_map(|(a, al)| Some((a, al.tracks.iter().position(|x| *x == p)?))));
            if self.music.playing.is_none() {
                stop_all();
            }
            self.music.albums = Some(found);
            self.music.scan = None;
        }
        if self.music.albums.is_none() && self.music.scan.is_none() {
            self.find_music(ui.ctx());
        }
        let mut again = false;
        let m = &mut self.music;
        let albums = m.albums.clone().unwrap_or_default();
        crate::theme::page_head(ui, None, tr!("Саундтреки", "Soundtracks"), |ui| {
            if crate::theme::text_link(ui, tr!("Найти заново", "Search again")).clicked() {
                again = true;
            }
            if m.scan.is_some() {
                crate::spin::spinner(ui);
            }
        });
        if again && m.scan.is_none() {
            return self.find_music(ui.ctx());
        }
        if m.albums.is_none() {
            return;
        }
        if albums.is_empty() {
            crate::theme::empty(
                ui,
                crate::theme::icon_play_circle,
                tr!("Саундтреков пока нет", "No soundtracks yet"),
                tr!("Здесь появится музыка, купленная в Steam, и папки «Soundtrack» установленных игр.", "Music bought on Steam and \"Soundtrack\" folders of installed games appear here."),
            );
            return;
        }
        // Player on top: track, position, pause, stop, volume.
        if let Some((a, t)) = m.playing {
            let name = albums.get(a).and_then(|al| al.tracks.get(t)).and_then(|p| p.file_stem()).map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            if m.pos.is_none_or(|p| p.0.elapsed().as_millis() >= 450) {
                m.pos = Some((std::time::Instant::now(), position()));
            }
            let pos = m.pos.and_then(|p| p.1);
            egui::Frame::none().fill(crate::theme::CARD()).rounding(4.0).inner_margin(egui::Margin::same(8.0)).show(ui, |ui| {
                ui.horizontal(|ui| {
                    if ui.button(if m.paused { tr!("Играть", "Play") } else { tr!("Пауза", "Pause") }).clicked() {
                        let _ = mci(if m.paused { "resume vaporust_music" } else { "pause vaporust_music" });
                        m.paused = !m.paused;
                    }
                    if ui.button(tr!("Стоп", "Stop")).clicked() {
                        stop_all();
                        m.playing = None;
                    }
                    if ui.button(tr!("Следующий", "Next")).clicked() {
                        play_next(m, &albums, a, t);
                    }
                    ui.label(egui::RichText::new(crate::richtext::fix(ui, &name)).strong());
                    if let Some((p, l)) = pos {
                        ui.weak(format!("{} / {}", mmss(p), mmss(l)));
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.add(egui::Slider::new(&mut m.volume, 0.0..=1.0).show_value(false)).changed() {
                            let _ = mci(&format!("setaudio vaporust_music volume to {}", (m.volume * 1000.0) as u32));
                        }
                        ui.weak(tr!("Громкость", "Volume"));
                    });
                });
            });
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(500));
            ui.add_space(6.0);
        }
        let album = m.album.min(albums.len() - 1);
        egui::SidePanel::left("music_albums").resizable(true).default_width(240.0).frame(egui::Frame::none().fill(crate::theme::SIDEBAR()).inner_margin(egui::Margin::same(6.0))).show_inside(ui, |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                for (i, al) in albums.iter().enumerate() {
                    if crate::theme::side_item(ui, i == album, &format!("{} ({})", al.name, al.tracks.len()), None).clicked() {
                        m.album = i;
                    }
                }
            });
        });
        egui::CentralPanel::default().show_inside(ui, |ui| {
            let al = &albums[album];
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(crate::richtext::fix(ui, &al.name)).font(crate::theme::semibold(16.0)).color(egui::Color32::WHITE));
                if ui.small_button(tr!("Папка", "Folder")).clicked() {
                    crate::local::open_folder(&al.dir);
                }
            });
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                for (i, p) in al.tracks.iter().enumerate() {
                    let e = ext(p);
                    let name = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                    let on = m.playing == Some((album, i));
                    ui.horizontal(|ui| {
                        let playable = PLAYABLE.contains(&e.as_str());
                        let label = if playable { tr!("играть", "play") } else { tr!("открыть", "open") };
                        if ui.small_button(label).on_hover_text(if playable { tr!("Играть в Vaporust", "Play in Vaporust") } else { tr!("Этот формат играет проигрыватель Windows", "This format is played by Windows Media Player") }).clicked() {
                            if playable {
                                if play_file(p, m.volume).is_ok() {
                                    m.playing = Some((album, i));
                                    m.paused = false;
                                }
                            } else {
                                let _ = crate::http::command(crate::util::system_exe("explorer.exe")).arg(p).spawn();
                            }
                        }
                        let text = egui::RichText::new(format!("{:>2}. {}", i + 1, crate::richtext::fix(ui, &name)));
                        ui.label(if on { text.color(crate::theme::PLAY_TEXT).strong() } else { text });
                        ui.weak(e.to_uppercase());
                    });
                }
            });
        });
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn scan_temp_library() {
        let root = std::env::temp_dir().join(format!("vaporust_music_{}", std::process::id()));
        let album = root.join("steamapps").join("music").join("Тест OST");
        std::fs::create_dir_all(&album).unwrap();
        std::fs::write(album.join("01 Начало.mp3"), b"x").unwrap();
        std::fs::write(album.join("cover.jpg"), b"x").unwrap();
        let mut v = Vec::new();
        super::collect(&album, 1, &mut v);
        assert_eq!(v.len(), 1);
        let _ = std::fs::remove_dir_all(&root);
    }
}

/// Play the next playable track of the album after `t` (FLAC, OGG and the like are skipped);
/// nothing left - stop.
fn play_next(m: &mut Music, albums: &[Album], a: usize, t: usize) {
    let next = albums
        .get(a)
        .and_then(|al| al.tracks.iter().enumerate().skip(t + 1).find(|(_, p)| PLAYABLE.contains(&ext(p).as_str())))
        .map(|(i, p)| (i, p.clone()));
    match next {
        Some((i, p)) if play_file(&p, m.volume).is_ok() => {
            m.playing = Some((a, i));
            m.paused = false;
        }
        _ => {
            stop_all();
            m.playing = None;
        }
    }
}

impl LauncherApp {
    /// Every frame, whatever section is open (and in the tray): a finished track goes on to the next.
    /// The end is "stopped" mode (variable bitrate MP3 can stop a little before its length) or the length.
    pub(crate) fn music_tick(&mut self, ctx: &egui::Context) {
        let Some((a, t)) = self.music.playing else { return };
        // Paused - nothing to watch, no repaints.
        if self.music.paused {
            return;
        }
        ctx.request_repaint_after(std::time::Duration::from_secs(1));
        if self.music_checked.is_some_and(|c| c.elapsed() < std::time::Duration::from_millis(700)) {
            return;
        }
        self.music_checked = Some(std::time::Instant::now());
        let stopped = mci("status vaporust_music mode").is_ok_and(|s| s.trim() == "stopped");
        let ended = position().is_some_and(|(p, l)| l > 0 && p >= l);
        if stopped || ended {
            let albums = self.music.albums.clone().unwrap_or_default();
            play_next(&mut self.music, &albums, a, t);
        }
    }
}
