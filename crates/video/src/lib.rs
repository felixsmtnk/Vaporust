//! Plays a trailer, a live broadcast or a moving background: HLS (as Steam gives them) or one MP4 file. Windows
//! itself decodes the pictures and the sound; the program gets the current picture as a texture and
//! draws the buttons. Nothing is started and nothing is installed.
//!
//! Threads: a few download, one decodes pictures into a short queue, one decodes sound and feeds the
//! speakers. [`Player::poll`] takes the picture for the current moment and asks egui to come back when
//! the next one is due. A paused player and one that is not on the screen do nothing.

mod engine;
mod load;
mod mf;
mod mp4;
mod plan;
mod speaker;
mod yuv;

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// How the program downloads: the address, the largest answer, "is it still needed?". The program
/// decides which addresses are allowed.
pub type Fetch = Arc<dyn Fn(&str, usize, &dyn Fn() -> bool) -> Result<Vec<u8>, String> + Send + Sync>;

#[derive(Debug, Clone, PartialEq)]
pub enum Source {
    /// A list of qualities or of pieces.
    Hls(String),
    /// The same, but new pieces keep coming: playing starts near the end and stays there.
    Live(String),
    Mp4(String),
}

#[derive(Debug, Clone)]
pub struct Options {
    pub autoplay: bool,
    /// Off - the sound is not even decoded.
    pub sound: bool,
    pub muted: bool,
    /// 0..=1
    pub volume: f32,
    pub looping: bool,
    /// Width on the screen in pixels: chooses the quality.
    pub width: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// Nothing to show yet.
    Loading,
    /// Waiting for data.
    Buffering,
    Playing,
    Paused,
    Ended,
    Failed,
}

/// A player not polled for this long is not on the screen: it stands still.
const UNSEEN: Duration = Duration::from_millis(500);

struct Frame {
    pts: f64,
    image: egui::ColorImage,
}

/// Who keeps the time.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Clock {
    /// Not known yet whether there is sound.
    Unknown,
    Speaker,
    /// No sound: the clock of the computer.
    Wall,
}

struct St {
    stop: bool,
    error: Option<String>,
    /// Why there is no sound.
    silent: Option<String>,

    // What to play and what is downloaded.
    video: Option<Arc<plan::Plan>>,
    sound: Option<Arc<plan::Plan>>,
    with_sound: bool,
    duration: f64,
    variants: Vec<plan::Variant>,
    variant: usize,
    /// Chosen by the user.
    manual: Option<usize>,
    /// Not above this one by itself: it did not load or was too slow.
    cap: usize,
    width: u32,
    /// Lists are being downloaded.
    opening: bool,
    data: HashMap<String, Arc<Vec<u8>>>,
    busy: HashSet<String>,
    /// Pieces that did not load: how many times, when to ask again.
    failed: HashMap<String, (u32, Instant)>,
    /// Times the pictures ran out in this quality.
    stalls: u32,

    live: bool,
    /// The lists of a live stream that are asked for again and again: of the pictures and of the sound.
    lists: (String, Option<String>),
    lists_at: Instant,
    /// Lists in a row without a new piece; downloads in a row that failed.
    same: u32,
    errors: u32,

    /// Grows with every seek and change of quality: the decoders start again at `from`.
    epoch: u64,
    from: f64,
    frames: VecDeque<Frame>,
    has_frame: bool,
    video_end: bool,
    sound_end: bool,

    /// Seconds at the moment `clock_at`; goes on if `running`.
    clock: f64,
    clock_at: Instant,
    keeper: Clock,
    running: bool,

    paused: bool,
    seen: Instant,
    volume: f32,
    muted: bool,
    looping: bool,
}

impl St {
    fn new(source: &Source, o: &Options) -> St {
        let now = Instant::now();
        St {
            stop: false,
            error: None,
            silent: None,
            video: None,
            sound: None,
            with_sound: o.sound,
            duration: 0.0,
            variants: Vec::new(),
            variant: 0,
            manual: None,
            cap: usize::MAX,
            width: o.width,
            opening: false,
            data: HashMap::new(),
            busy: HashSet::new(),
            failed: HashMap::new(),
            stalls: 0,
            live: matches!(source, Source::Live(_)),
            lists: Default::default(),
            lists_at: now,
            same: 0,
            errors: 0,
            epoch: 0,
            from: 0.0,
            frames: VecDeque::new(),
            has_frame: false,
            video_end: false,
            sound_end: false,
            clock: 0.0,
            clock_at: now,
            keeper: if o.sound { Clock::Unknown } else { Clock::Wall },
            running: false,
            paused: !o.autoplay,
            seen: now,
            volume: o.volume.clamp(0.0, 1.0),
            muted: o.muted,
            // A long video is never looped: only the short backgrounds are.
            looping: o.looping && matches!(source, Source::Mp4(_)),
        }
    }

    /// Start again from `t`.
    fn restart(&mut self, t: f64) {
        let last = if self.duration > 0.0 { (self.duration - 0.05).max(0.0) } else { f64::MAX };
        self.epoch += 1;
        self.from = t.clamp(0.0, last);
        self.frames.clear();
        (self.has_frame, self.video_end, self.sound_end) = (false, false, false);
        self.set_clock(self.from, false);
    }

    fn set_clock(&mut self, t: f64, running: bool) {
        (self.clock, self.clock_at, self.running) = (t, Instant::now(), running);
    }

    /// The current moment. The speakers say theirs a few times in a second; between them the clock of
    /// the computer goes on, but not far.
    fn now(&mut self) -> f64 {
        let mut t = self.clock;
        if self.running {
            let gone = self.clock_at.elapsed().as_secs_f64();
            t += if self.by_wall() { gone } else { gone.min(0.12) };
            if self.by_wall() {
                self.set_clock(t, true);
            }
        }
        t
    }

    /// The computer keeps the time: there is no sound, or it is over before the pictures.
    fn by_wall(&self) -> bool {
        self.keeper == Clock::Wall || self.sound_end
    }

    fn playing(&self) -> bool {
        !self.paused && self.seen.elapsed() < UNSEEN
    }

    /// Too late for a picture of this moment.
    fn late(&self, pts: f64) -> bool {
        self.running && self.has_frame && pts + 0.15 < self.clock + self.clock_at.elapsed().as_secs_f64().min(0.12)
    }

    fn fail(&mut self, why: String) {
        self.error.get_or_insert(why);
    }
}

struct Shared {
    st: Mutex<St>,
    /// Something changed: a seek, a pause, new data.
    changed: Condvar,
    /// A picture was taken from the queue.
    room: Condvar,
    ctx: egui::Context,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, St> {
        self.st.lock().unwrap_or_else(|e| e.into_inner())
    }
    fn changed(&self) {
        self.changed.notify_all();
        self.room.notify_all();
    }
    fn repaint(&self) {
        self.ctx.request_repaint_of(egui::ViewportId::ROOT);
    }
    fn wait<'a>(&self, st: MutexGuard<'a, St>, ms: u64) -> MutexGuard<'a, St> {
        self.changed.wait_timeout(st, Duration::from_millis(ms)).map_or_else(|e| e.into_inner().0, |r| r.0)
    }
    fn wait_room<'a>(&self, st: MutexGuard<'a, St>) -> MutexGuard<'a, St> {
        self.room.wait(st).unwrap_or_else(|e| e.into_inner())
    }
    /// Wait for what `f` looks for. None - the player is gone or failed.
    fn until<T>(&self, mut f: impl FnMut(&St) -> Option<T>) -> Option<T> {
        let mut st = self.lock();
        loop {
            if st.stop || st.error.is_some() {
                return None;
            }
            if let Some(x) = f(&st) {
                return Some(x);
            }
            st = self.wait(st, 5_000);
        }
    }
    /// The number and the address of the piece of pictures after `last`. None - the end, or not needed
    /// any more. In a live stream waits for the next one.
    fn next_piece(&self, epoch: u64, last: Option<u64>, from: f64) -> Option<(u64, String)> {
        self.until(|st| {
            let plan = st.video.as_ref().filter(|_| st.epoch == epoch);
            match plan.map(|p| (p.next(last, from), p.live)) {
                Some((Some(p), _)) => Some(Some((p.seq, p.url.clone()))),
                Some((None, true)) => None,
                _ => Some(None),
            }
        })
        .flatten()
    }
    /// The bytes of a piece for the pictures. None - not needed any more.
    fn data(&self, url: &str, epoch: u64) -> Option<Arc<Vec<u8>>> {
        let mut waited = false;
        self.until(|st| {
            if st.epoch != epoch {
                return Some(None);
            }
            let found = st.data.get(url).cloned().map(Some);
            waited |= found.is_none() && st.has_frame && st.playing();
            found
        })
        .flatten()
        .inspect(|_| {
            if waited {
                let mut st = self.lock();
                st.stalls += 1;
                // The connection is too slow: one quality lower.
                if st.stalls >= 2 && st.manual.is_none() && st.variant > 0 {
                    st.cap = st.variant - 1;
                }
            }
        })
    }
}

/// A video being played. Dropping it stops everything.
pub struct Player {
    sh: Arc<Shared>,
    texture: Option<egui::TextureHandle>,
    /// The epoch of the picture in `texture`.
    shown: Option<u64>,
    at: f64,
    status: Status,
    ended: bool,
}

impl Player {
    pub fn new(ctx: &egui::Context, fetch: Fetch, source: Source, o: &Options) -> Player {
        let sh = Arc::new(Shared { st: Mutex::new(St::new(&source, o)), changed: Condvar::new(), room: Condvar::new(), ctx: ctx.clone() });
        let start = |name: &str, f: Box<dyn FnOnce(&Shared) + Send>| {
            let shared = sh.clone();
            if std::thread::Builder::new().name(name.into()).spawn(move || f(&shared)).is_err() {
                sh.lock().fail("cannot start a thread".into());
            }
        };
        for _ in 0..load::THREADS {
            let (source, fetch) = (source.clone(), fetch.clone());
            start("video-load", Box::new(move |sh| load::run(sh, &source, &fetch)));
        }
        start("video-pictures", Box::new(engine::video));
        if o.sound {
            start("video-sound", Box::new(engine::sound));
        }
        Player { sh, texture: None, shown: None, at: 0.0, status: Status::Loading, ended: false }
    }

    /// Take the picture for this moment. Call in every frame in which the video is on the screen.
    pub fn poll(&mut self, ctx: &egui::Context) {
        let mut st = self.sh.lock();
        let back = st.seen.elapsed() > UNSEEN;
        if back && st.by_wall() {
            // Nobody was watching: the time did not go.
            let (t, on) = (st.clock, st.running);
            st.set_clock(t, on);
        }
        st.seen = Instant::now();
        let now = st.now();
        if st.by_wall() {
            let on = !st.paused && st.has_frame && (!st.frames.is_empty() || (st.running && st.video_end));
            if on != st.running {
                st.set_clock(now, on);
            }
        }

        // The newest picture that is due. After a seek the first one is shown at once.
        let fresh = self.shown != Some(st.epoch);
        let due = st.frames.iter().take_while(|f| f.pts <= now + 0.004).count();
        let take = if fresh { due.max(1).min(st.frames.len()) } else { due };
        let picture = st.frames.drain(..take).next_back();
        if picture.is_some() {
            self.shown = Some(st.epoch);
            self.sh.room.notify_all();
        }
        let next = st.frames.front().map(|f| f.pts - now);

        let over = st.video_end && st.frames.is_empty() && st.by_wall();
        if over && st.looping {
            st.restart(0.0);
            self.sh.changed();
        } else if over && self.status != Status::Ended {
            self.ended = true;
        }
        self.at = if st.duration > 0.0 && (over || now > st.duration) { st.duration } else { now };
        self.status = if st.error.is_some() && (!st.has_frame || (st.frames.is_empty() && !st.running && !over)) {
            Status::Failed
        } else if over && !st.looping {
            Status::Ended
        } else if self.texture.is_none() && picture.is_none() {
            Status::Loading
        } else if st.paused {
            Status::Paused
        } else if !st.running {
            Status::Buffering
        } else {
            Status::Playing
        };
        drop(st);
        if back {
            self.sh.changed();
        }

        if let Some(f) = picture {
            let look = egui::TextureOptions::LINEAR;
            match &mut self.texture {
                // The same size: into the memory the graphics card already has for it.
                Some(t) if t.size() == f.image.size => t.set_partial([0, 0], f.image, look),
                Some(t) => t.set(f.image, look),
                None => self.texture = Some(ctx.load_texture("video", f.image, look)),
            }
        }
        let after = match self.status {
            Status::Playing => next.unwrap_or(0.03).clamp(0.004, 0.05),
            Status::Loading | Status::Buffering => 0.1,
            _ => return,
        };
        ctx.request_repaint_after_for(Duration::from_secs_f64(after), egui::ViewportId::ROOT);
    }

    /// The current picture and its size in pixels.
    pub fn texture(&self) -> Option<(egui::TextureId, egui::Vec2)> {
        self.texture.as_ref().map(|t| (t.id(), t.size_vec2()))
    }
    pub fn status(&self) -> Status {
        self.status
    }
    pub fn error(&self) -> Option<String> {
        self.sh.lock().error.clone()
    }
    /// Why the video is silent, once it is known.
    pub fn silent(&self) -> Option<String> {
        self.sh.lock().silent.clone()
    }
    /// Seconds from the start.
    pub fn position(&self) -> f64 {
        self.at
    }
    pub fn duration(&self) -> f64 {
        self.sh.lock().duration
    }
    pub fn has_audio(&self) -> bool {
        self.sh.lock().keeper != Clock::Wall
    }

    /// Up to which second everything is downloaded.
    pub fn buffered(&self) -> f64 {
        let st = self.sh.lock();
        let Some(v) = &st.video else { return 0.0 };
        if v.whole {
            return if st.data.contains_key(&v.head) { st.duration } else { 0.0 };
        }
        let sound = |t: f64| st.sound.as_ref().is_none_or(|p| st.data.contains_key(&p.pieces[p.at(t)].url));
        v.pieces[v.at(self.at)..].iter().find(|p| !st.data.contains_key(&p.url) || !sound(p.start)).map_or(v.length, |p| p.start.max(self.at))
    }

    /// True once, when the end is reached.
    pub fn take_ended(&mut self) -> bool {
        std::mem::take(&mut self.ended)
    }
    pub fn is_paused(&self) -> bool {
        self.sh.lock().paused
    }
    pub fn play(&mut self) {
        let mut st = self.sh.lock();
        if self.status == Status::Ended {
            st.restart(0.0);
        }
        st.paused = false;
        drop(st);
        self.wake();
    }
    pub fn pause(&mut self) {
        self.sh.lock().paused = true;
        self.wake();
    }
    pub fn toggle(&mut self) {
        if self.status == Status::Ended || self.is_paused() { self.play() } else { self.pause() }
    }
    pub fn seek(&mut self, t: f64) {
        self.sh.lock().restart(t);
        (self.ended, self.at) = (false, t);
        self.wake();
    }
    fn wake(&self) {
        self.sh.changed();
        self.sh.repaint();
    }

    pub fn volume(&self) -> f32 {
        self.sh.lock().volume
    }
    pub fn muted(&self) -> bool {
        self.sh.lock().muted
    }
    pub fn set_volume(&mut self, v: f32) {
        self.sh.lock().volume = v.clamp(0.0, 1.0);
    }
    pub fn set_muted(&mut self, on: bool) {
        self.sh.lock().muted = on;
    }

    /// Heights of the qualities, smallest first; empty if there is no choice.
    pub fn qualities(&self) -> Vec<u32> {
        self.sh.lock().variants.iter().map(|v| v.height).collect()
    }
    /// The quality being played, and whether the user chose it.
    pub fn quality(&self) -> (usize, bool) {
        let st = self.sh.lock();
        (st.variant, st.manual.is_some())
    }
    /// None - by the size on the screen.
    pub fn set_quality(&mut self, q: Option<usize>) {
        let mut st = self.sh.lock();
        (st.manual, st.stalls) = (q, 0);
        if q.is_none() {
            st.cap = usize::MAX;
        }
        drop(st);
        self.sh.changed();
    }
    /// The width on the screen in pixels: a larger one takes a better quality.
    pub fn set_width(&mut self, px: u32) {
        let mut st = self.sh.lock();
        if st.width != px {
            st.width = px;
            drop(st);
            self.sh.changed();
        }
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.sh.lock().stop = true;
        self.sh.changed();
    }
}

#[cfg(test)]
mod live {
    use super::*;

    /// VAPORUST_STREAM=<address of a live list> cargo test live_stream_plays -- --ignored: 40 seconds of a
    /// broadcast without a window; the pictures come at an even pace and the clock goes on.
    #[test]
    #[ignore]
    fn live_stream_plays() {
        let Ok(url) = std::env::var("VAPORUST_STREAM") else { return };
        let fetch: Fetch = Arc::new(|url, _, _| {
            let out = std::process::Command::new("curl").args(["-sf", "--compressed", "-m", "20", url]).output().map_err(|e| e.to_string())?;
            if out.status.success() { Ok(out.stdout) } else { Err(format!("curl {}", out.status)) }
        });
        let ctx = egui::Context::default();
        let o = Options { autoplay: true, sound: true, muted: true, volume: 0.0, looping: false, width: 1280 };
        let mut p = Player::new(&ctx, fetch, Source::Live(url), &o);
        let (mut pictures, mut last, started) = (0, 0.0, Instant::now());
        while started.elapsed().as_secs() < 40 {
            p.poll(&ctx);
            if p.at != last && p.texture().is_some() {
                pictures += 1;
                last = p.at;
            }
            if pictures % 200 == 1 || started.elapsed().as_millis() % 5000 < 6 {
                println!("{:5.1} s: {:?} at {:.1}, epoch {:?}, quality {:?}, error {:?}, silent {:?}", started.elapsed().as_secs_f32(), p.status(), p.position(), p.shown, p.quality(), p.error(), p.silent());
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(p.error().is_none() && p.texture().is_some());
    }
}
