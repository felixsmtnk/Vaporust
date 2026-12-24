//! Downloading: a few threads that take the most needed piece, so the next half a minute is ready.

use crate::plan::{self, Plan, Variant};
use crate::{Fetch, Shared, Source, St, mp4};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Pieces downloaded at the same time.
pub const THREADS: usize = 3;
/// Seconds kept ready ahead of the picture.
const AHEAD: f64 = 30.0;
/// The largest list, piece and whole file. Everything is kept in memory.
const MAX_LIST: usize = 2 << 20;
const MAX_PIECE: usize = 32 << 20;
const MAX_FILE: usize = 128 << 20;
/// A piece is asked for this many times, with growing pauses.
const TRIES: u32 = 4;
/// Pieces between the picture and the newest one of a live stream: about six seconds.
const BEHIND: usize = 3;
/// How often the lists of a live stream are asked for.
const AGAIN: Duration = Duration::from_millis(1500);
/// Lists in a row without anything new, and failures in a row, after which the broadcast is over.
const SAME: u32 = 25;
const ERRORS: u32 = 8;

enum Job {
    Open,
    Quality(usize, Variant),
    Piece(String, usize),
    /// The lists of a live stream again.
    Again(String, Option<String>),
}

/// The quality to play: the chosen one, or the smallest that is not blurry at the shown width.
/// By itself the quality only grows: going back would load the same video again for nothing.
fn quality(st: &St) -> usize {
    let last = st.variants.len().saturating_sub(1);
    let good = st.variants.iter().position(|v| v.width as f32 >= st.width as f32 * 0.75).unwrap_or(last);
    st.manual.unwrap_or(good.max(st.variant).min(st.cap)).min(last)
}

/// The pieces around the current moment, the most needed first.
fn needed(st: &St) -> Vec<&str> {
    let mut all: Vec<(f64, &str)> = st.video.iter().chain(&st.sound).flat_map(|p| p.around(st.clock, AHEAD)).collect();
    all.sort_by(|a, b| a.0.total_cmp(&b.0));
    all.into_iter().map(|p| p.1).collect()
}

fn next_job(st: &mut St) -> Option<Job> {
    if st.video.is_none() {
        return (!std::mem::replace(&mut st.opening, true)).then_some(Job::Open);
    }
    let want = quality(st);
    if want != st.variant && !st.opening {
        st.opening = true;
        return Some(Job::Quality(want, st.variants[want].clone()));
    }
    let now = Instant::now();
    // A paused broadcast is not followed: it goes on from the newest place.
    if st.live && !st.opening && st.playing() && st.lists_at <= now {
        st.opening = true;
        return Some(Job::Again(st.lists.0.clone(), st.lists.1.clone()));
    }
    let free = |u: &&str| !st.data.contains_key(*u) && !st.busy.contains(*u) && st.failed.get(*u).is_none_or(|f| f.1 <= now);
    let url = needed(st).into_iter().find(free)?.to_string();
    st.busy.insert(url.clone());
    let whole = st.video.as_ref().is_some_and(|p| p.whole);
    Some(Job::Piece(url, if whole { MAX_FILE } else { MAX_PIECE }))
}

pub fn run(sh: &Shared, source: &Source, fetch: &Fetch) {
    let mut st = sh.lock();
    while !st.stop && st.error.is_none() {
        let Some(job) = next_job(&mut st) else {
            // The window of needed pieces moves with the clock.
            let idle = if st.playing() { 500 } else { 5_000 };
            let idle = if st.failed.is_empty() && !st.live { idle } else { 300 };
            st = sh.wait(st, idle);
            continue;
        };
        drop(st);
        match job {
            Job::Open => {
                let r = open(sh, source, fetch);
                st = sh.lock();
                st.opening = false;
                match r {
                    Ok((video, sound, variants, variant)) => {
                        let edge = edge(&video, sound.as_deref());
                        st.duration = video.length;
                        (st.video, st.sound, st.variants, st.variant) = (Some(video), sound.filter(|_| st.with_sound), variants, variant);
                        if st.live {
                            st.duration = 0.0;
                            st.restart(edge);
                        }
                    }
                    Err(e) => st.fail(e),
                }
            }
            Job::Quality(i, v) => {
                let r = stream(sh, &v.url, true, fetch);
                st = sh.lock();
                st.opening = false;
                match r {
                    Ok(p) => {
                        if st.live {
                            st.lists = (v.url.clone(), v.sound.clone());
                        }
                        let p = Arc::new(p);
                        if v.sound.is_none() && st.sound.is_some() {
                            st.sound = Some(p.clone());
                        }
                        (st.video, st.variant, st.stalls) = (Some(p), i, 0);
                        let at = st.clock;
                        st.restart(at);
                    }
                    // Stay with what plays.
                    Err(_) => (st.manual, st.cap) = (st.manual.map(|_| st.variant), st.variant),
                }
            }
            Job::Again(video, sound) => {
                let (v, s) = both(sh, &video, sound.as_deref(), fetch);
                st = sh.lock();
                st.opening = false;
                st.lists_at = Instant::now() + AGAIN;
                match v {
                    Ok(v) => {
                        let last = |p: &Option<Arc<Plan>>| p.as_ref().and_then(|p| p.pieces.last()).map(|p| p.seq);
                        let v = Some(Arc::new(v));
                        st.same = if last(&v) == last(&st.video) { st.same + 1 } else { 0 };
                        // The sound stays with its former list if the new one did not come.
                        match s {
                            Some(Ok(s)) => st.sound = st.with_sound.then(|| Arc::new(s)),
                            Some(Err(_)) => {}
                            None => st.sound = v.clone().filter(|_| st.with_sound),
                        }
                        st.video = v;
                        if st.same > SAME {
                            st.fail("the broadcast is over".into());
                        }
                        // After a pause, a slow download or a new start of the broadcast.
                        let (first, end) = st.video.as_ref().map_or((0.0, 0.0), |p| (p.pieces[0].start, p.pieces.last().map_or(0.0, |l| l.start)));
                        if st.clock < first || st.clock > end + 15.0 {
                            let at = edge(&st.video.clone().unwrap_or_else(|| Arc::new(Plan::file(""))), st.sound.clone().as_deref());
                            st.restart(at);
                        }
                    }
                    Err(e) => {
                        st.errors += 1;
                        if st.errors > ERRORS {
                            st.fail(e);
                        }
                    }
                }
            }
            Job::Piece(url, max) => {
                let r = fetch(&url, max, &|| {
                    let st = sh.lock();
                    !st.stop && needed(&st).contains(&url.as_str())
                });
                st = sh.lock();
                st.busy.remove(&url);
                match r {
                    Ok(data) => {
                        st.failed.remove(&url);
                        st.errors = 0;
                        st.data.insert(url, Arc::new(data));
                    }
                    Err(e) if needed(&st).contains(&url.as_str()) => {
                        let f = st.failed.entry(url).or_insert((0, Instant::now()));
                        *f = (f.0 + 1, Instant::now() + Duration::from_millis(400 << f.0));
                        let gone = f.0 >= TRIES;
                        if gone && st.live {
                            // The piece is no longer kept by Steam: go on from the newest place.
                            st.errors += 1;
                            let at = st.video.as_deref().map(|v| edge(v, st.sound.as_deref())).unwrap_or(st.clock);
                            st.restart(at);
                        }
                        if gone && (!st.live || st.errors > ERRORS) {
                            st.fail(format!("download: {e}"));
                        }
                    }
                    // Not needed any more (a seek).
                    Err(_) => {}
                }
            }
        }
        let keep: std::collections::HashSet<String> = needed(&st).into_iter().map(String::from).collect();
        st.data.retain(|u, _| keep.contains(u));
        st.failed.retain(|u, _| keep.contains(u));
        sh.changed();
    }
}

fn text(sh: &Shared, url: &str, fetch: &Fetch) -> Result<String, String> {
    let mut last = String::new();
    for n in 0..TRIES {
        if n > 0 {
            std::thread::sleep(Duration::from_millis(200 << n));
        }
        match fetch(url, MAX_LIST, &|| !sh.lock().stop) {
            Ok(b) => return Ok(String::from_utf8_lossy(&b).into_owned()),
            Err(e) => last = e,
        }
        if sh.lock().stop {
            break;
        }
    }
    Err(format!("list: {last}"))
}

fn media(sh: &Shared, url: &str, fetch: &Fetch) -> Result<Plan, String> {
    plan::parse_media(&text(sh, url, fetch)?, url)
}

/// The list of a live or of an ordinary stream.
fn stream(sh: &Shared, url: &str, video: bool, fetch: &Fetch) -> Result<Plan, String> {
    let plan = media(sh, url, fetch)?;
    if !sh.lock().live {
        return Ok(plan);
    }
    timed(sh, plan, video, fetch)
}

/// The list of a live stream gives only the lengths of its pieces, rounded; the time of a piece is written
/// in the piece itself. One of them tells it, the others follow from there.
fn timed(sh: &Shared, mut plan: Plan, video: bool, fetch: &Fetch) -> Result<Plan, String> {
    plan.live = true;
    let get = |url: &str| -> Result<Arc<Vec<u8>>, String> {
        if let Some(d) = sh.lock().data.get(url) {
            return Ok(d.clone());
        }
        let d = Arc::new(fetch(url, MAX_PIECE, &|| !sh.lock().stop)?);
        sh.lock().data.insert(url.to_string(), d.clone());
        Ok(d)
    };
    let track = mp4::track(&get(&plan.head)?, video).ok_or("a stream of an unknown kind")?;
    // The newest one that is here already, else the one the playing starts with.
    let i = {
        let st = sh.lock();
        plan.pieces.iter().rposition(|p| st.data.contains_key(&p.url)).unwrap_or(plan.pieces.len().saturating_sub(1 + BEHIND))
    };
    let (seq, url) = (plan.pieces[i].seq, plan.pieces[i].url.clone());
    let start = track.piece(&get(&url)?).iter().map(|s| s.pts).min_by(f64::total_cmp).ok_or("an empty piece")?;
    plan.move_to(seq, start);
    Ok(plan)
}

/// The place where a live stream starts: both the pictures and the sound are there already.
fn edge(video: &Plan, sound: Option<&Plan>) -> f64 {
    let of = |p: &Plan| p.pieces[p.pieces.len().saturating_sub(1 + BEHIND)].start;
    sound.map_or(of(video), |s| of(s).min(of(video)))
}

/// The lists of the pictures and of the sound at the same time.
fn both(sh: &Shared, video: &str, sound: Option<&str>, fetch: &Fetch) -> (Result<Plan, String>, Option<Result<Plan, String>>) {
    std::thread::scope(|s| {
        let sound = sound.map(|u| s.spawn(|| stream(sh, u, false, fetch)));
        (stream(sh, video, true, fetch), sound.map(|t| t.join().unwrap_or_else(|_| Err("the list of the sound".into()))))
    })
}

type Opened = (Arc<Plan>, Option<Arc<Plan>>, Vec<Variant>, usize);

/// What there is to play: the video, the sound, the qualities and the one to start with.
fn open(sh: &Shared, source: &Source, fetch: &Fetch) -> Result<Opened, String> {
    let url = match source {
        Source::Mp4(url) => {
            let p = Arc::new(Plan::file(url));
            return Ok((p.clone(), Some(p), Vec::new(), 0));
        }
        Source::Hls(url) | Source::Live(url) => url,
    };
    let list = text(sh, url, fetch)?;
    if !plan::is_master(&list) {
        let mut p = plan::parse_media(&list, url)?;
        if sh.lock().live {
            sh.lock().lists = (url.clone(), None);
            p = timed(sh, p, true, fetch)?;
        }
        let p = Arc::new(p);
        return Ok((p.clone(), Some(p), Vec::new(), 0));
    }
    let variants = plan::parse_master(&list, url)?;
    let first = {
        let mut st = sh.lock();
        st.variants = variants.clone();
        quality(&st)
    };
    let v = &variants[first];
    let (video, sound) = both(sh, &v.url, v.sound.as_deref(), fetch);
    sh.lock().lists = (v.url.clone(), v.sound.clone());
    let video = Arc::new(video?);
    let sound = match sound {
        // The sound is in the pieces of the video.
        None => Some(video.clone()),
        // Without its sound a trailer still plays.
        Some(s) => s.ok().map(Arc::new),
    };
    Ok((video, sound, variants, first))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Options;
    use std::sync::Mutex;

    const MASTER: &str = "#EXTM3U\n#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"a\",URI=\"sound.m3u8\"\n#EXT-X-STREAM-INF:RESOLUTION=640x360,AUDIO=\"a\"\nlow.m3u8\n#EXT-X-STREAM-INF:RESOLUTION=1280x720,AUDIO=\"a\"\nhigh.m3u8\n";

    struct Test {
        sh: Arc<Shared>,
        asked: Arc<Mutex<Vec<String>>>,
    }

    /// The downloading threads with a made-up Steam: `answer` gives the bytes of an address.
    fn start(width: u32, answer: impl Fn(&str, &dyn Fn() -> bool) -> Result<Vec<u8>, String> + Send + Sync + 'static) -> Test {
        let source = Source::Hls("https://x/master.m3u8".into());
        let o = Options { autoplay: true, sound: true, muted: false, volume: 1.0, looping: false, width };
        let sh = Arc::new(Shared { st: Mutex::new(St::new(&source, &o)), changed: Default::default(), room: Default::default(), ctx: Default::default() });
        let asked = Arc::new(Mutex::new(Vec::new()));
        let log = asked.clone();
        let fetch: Fetch = Arc::new(move |url, _, go| {
            let name = url.trim_start_matches("https://x/");
            log.lock().unwrap().push(name.to_string());
            match name {
                "master.m3u8" => Ok(MASTER.into()),
                n if n.ends_with(".m3u8") => {
                    let kind = n.trim_end_matches(".m3u8");
                    let pieces: String = (0..60).map(|i| format!("#EXTINF:5,\n{kind}/{i}\n")).collect();
                    answer(name, go).map(|_| format!("#EXT-X-MAP:URI=\"{kind}/head\"\n{pieces}").into_bytes())
                }
                _ => answer(name, go),
            }
        });
        for _ in 0..THREADS {
            let (sh, source, fetch) = (sh.clone(), source.clone(), fetch.clone());
            std::thread::spawn(move || run(&sh, &source, &fetch));
        }
        Test { sh, asked }
    }

    impl Test {
        fn until(&self, what: &str, f: impl Fn(&St) -> bool) {
            let started = Instant::now();
            while !f(&self.sh.lock()) {
                assert!(started.elapsed().as_secs() < 10, "{what}: {:?}", self.asked.lock().unwrap());
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        fn asked(&self, name: &str) -> usize {
            self.asked.lock().unwrap().iter().filter(|n| *n == name).count()
        }
        fn change(&self, f: impl FnOnce(&mut St)) {
            f(&mut self.sh.lock());
            self.sh.changed();
        }
    }

    impl Drop for Test {
        fn drop(&mut self) {
            self.change(|st| st.stop = true);
        }
    }

    #[test]
    fn half_a_minute_ahead_and_a_seek() {
        let t = start(600, |_, _| Ok(vec![1]));
        t.until("start", |st| st.data.len() == 16);
        assert_eq!(t.asked("low/7"), 0, "not further than half a minute");
        t.change(|st| st.restart(200.0));
        t.until("seek", |st| st.data.contains_key("https://x/low/46") && st.data.contains_key("https://x/sound/46") && st.busy.is_empty());
        assert!(!t.sh.lock().data.contains_key("https://x/low/3"), "old pieces are dropped");
        assert_eq!(t.asked("low/20"), 0);
        assert_eq!(t.asked("low/40"), 1);
    }

    #[test]
    fn quality_follows_the_width() {
        let t = start(600, |_, _| Ok(vec![1]));
        t.until("low", |st| st.video.is_some() && st.variant == 0);
        t.change(|st| st.width = 1366);
        t.until("high", |st| st.variant == 1 && st.epoch == 1 && st.data.contains_key("https://x/high/1"));
        t.change(|st| st.cap = 0);
        t.until("too slow", |st| st.variant == 0 && st.epoch == 2);
    }

    /// A quality that does not load: the old one plays on, and the list is not asked for again and again.
    #[test]
    fn broken_quality() {
        let t = start(600, |n, _| if n == "high.m3u8" { Err("404".into()) } else { Ok(vec![1]) });
        t.until("low", |st| st.data.len() == 16);
        t.change(|st| st.manual = Some(1));
        t.until("back", |st| st.manual == Some(0) && !st.opening);
        std::thread::sleep(Duration::from_millis(100));
        let st = t.sh.lock();
        assert_eq!((t.asked("high.m3u8"), &st.error, st.epoch), (TRIES as usize, &None, 0));
    }

    #[test]
    fn a_piece_that_is_gone() {
        let t = start(600, |n, _| if n == "low/0" { Err("404".into()) } else { Ok(vec![1]) });
        t.until("error", |st| st.error.is_some());
        assert_eq!(t.asked("low/0"), TRIES as usize);
        assert_eq!(t.sh.lock().error.as_deref(), Some("download: 404"));
    }

    /// A download that hangs is left as soon as a seek makes it useless.
    #[test]
    fn a_seek_stops_downloads() {
        let t = start(600, |n, go| {
            while n == "low/0" && go() {
                std::thread::sleep(Duration::from_millis(5));
            }
            if n == "low/0" { Err("cancelled".into()) } else { Ok(vec![1]) }
        });
        t.until("hangs", |st| st.busy.contains("https://x/low/0") && st.data.len() == 15);
        t.change(|st| st.restart(100.0));
        t.until("left", |st| st.busy.is_empty() && st.data.contains_key("https://x/low/20"));
        assert!(t.sh.lock().failed.is_empty());
    }
}
