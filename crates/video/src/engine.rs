//! The decoding threads: pictures go into a short queue, sound to the speakers (which keep the time).

use crate::mp4::{self, Codec, Sample, Track};
use crate::plan::Plan;
use crate::speaker::{CHANNELS, Speaker};
use crate::{Clock, Frame, Shared, mf, yuv};
use std::collections::VecDeque;
use std::sync::Arc;

/// Pictures ready ahead.
const FRAMES: usize = 4;

/// Samples of a downloaded piece.
fn samples(track: &Track, whole: bool, data: &[u8], from: f64) -> Vec<Sample> {
    if whole { track.from(from).to_vec() } else { track.piece(data) }
}

// ---------- Pictures ----------

struct Video {
    head: String,
    track: Track,
    decoder: mf::Decoder<mf::Picture>,
}

pub fn video(sh: &Shared) {
    if let Err(e) = play_video(sh) {
        sh.lock().fail(e);
        sh.changed();
    }
}

fn play_video(sh: &Shared) -> Result<(), String> {
    let _session = mf::Session::new().map_err(|e| format!("Media Foundation: {e}"))?;
    let mut now: Option<Video> = None;
    let mut done = None;
    // One turn for every start, seek and change of quality.
    while let Some((epoch, from, plan)) = sh.until(|st| st.video.clone().filter(|_| done != Some(st.epoch)).map(|p| (st.epoch, st.from, p))) {
        done = Some(epoch);
        if let Some(v) = now.as_mut().filter(|v| v.head == plan.head) {
            v.decoder.flush();
        } else {
            let Some(head) = sh.data(&plan.head, epoch) else { continue };
            let track = mp4::track(&head, true).ok_or("no H.264 video in the file")?;
            let Codec::Video { width, height, .. } = track.codec else { continue };
            let decoder = mf::video(width, height).map_err(|e| format!("H.264 decoder: {e}"))?;
            now = Some(Video { head: plan.head.clone(), track, decoder });
        }
        let Some(v) = now.as_mut() else { continue };
        if plan.whole {
            sh.lock().duration = v.track.duration;
        }
        turn(sh, v, plan.whole, epoch, from)?;
    }
    Ok(())
}

/// From one seek to the next one, or to the end of the video.
fn turn(sh: &Shared, v: &mut Video, whole: bool, epoch: u64, from: f64) -> Result<(), String> {
    let Codec::Video { nal_len, sets, width, height } = &v.track.codec else { return Ok(()) };
    let size = (*width as usize, *height as usize);
    let (mut unit, mut bad) = (Vec::new(), 0);
    let mut last = f64::NEG_INFINITY;
    let mut show = |f: &mf::Picture, pts: f64, data: &[u8]| {
        // Pictures between the key one and the moment asked for are only decoded. On a slow computer
        // late ones are not converted either, but a few in a second are always shown.
        if pts < from - 0.02 || (pts < last + 0.25 && sh.lock().late(pts)) {
            return;
        }
        last = pts;
        push(sh, epoch, picture(f, pts, data, size));
    };
    let mut played = None;
    while let Some((seq, url)) = sh.next_piece(epoch, played, from) {
        played = Some(seq);
        let Some(data) = sh.data(&url, epoch) else { return Ok(()) };
        for s in samples(&v.track, whole, &data, from) {
            {
                let st = sh.lock();
                if st.stop || st.epoch != epoch {
                    return Ok(());
                }
            }
            let Some(bytes) = s.bytes(&data) else { continue };
            mp4::start_codes(bytes, *nal_len, if s.key { &sets[..] } else { &[] }, &mut unit);
            let dur = if s.dur > 0.0 { s.dur } else { 1.0 / 30.0 };
            bad = match v.decoder.feed(&unit, s.pts, dur, &mut show) {
                Ok(()) => 0,
                Err(e) if bad > 100 => return Err(format!("H.264 decoder: {e}")),
                Err(_) => bad + 1,
            };
        }
    }
    if sh.lock().epoch != epoch {
        return Ok(());
    }
    let _ = v.decoder.finish(&mut show);
    let mut st = sh.lock();
    if st.epoch == epoch {
        st.video_end = true;
        drop(st);
        sh.changed();
        sh.repaint();
    }
    Ok(())
}

fn picture(f: &mf::Picture, pts: f64, data: &[u8], (width, height): (usize, usize)) -> Frame {
    // A buffer smaller than the format says: the rows are without the added ones.
    let rows = if data.len() >= f.stride * f.rows * 3 / 2 { f.rows } else { data.len() * 2 / 3 / f.stride };
    let (width, height) = (width.min(f.stride), height.min(f.rows));
    let (y, uv) = data.split_at(f.stride * rows);
    Frame { pts, image: egui::ColorImage { size: [width, height], pixels: yuv::to_rgb(y, uv, f.stride, width, height, f.colors) } }
}

/// Into the queue, when there is room.
fn push(sh: &Shared, epoch: u64, frame: Frame) {
    let mut st = sh.lock();
    while st.epoch == epoch && !st.stop && st.frames.len() >= FRAMES {
        st = sh.wait_room(st);
    }
    if st.epoch != epoch || st.stop {
        return;
    }
    st.frames.push_back(frame);
    let first = st.frames.len() == 1;
    let started = !std::mem::replace(&mut st.has_frame, true);
    drop(st);
    if started {
        sh.changed();
    }
    if first {
        sh.repaint();
    }
}

// ---------- Sound ----------

pub fn sound(sh: &Shared) {
    if let Err(why) = play_sound(sh) {
        let mut st = sh.lock();
        // The pictures go on by the clock of the computer.
        st.now();
        (st.keeper, st.running, st.silent) = (Clock::Wall, false, Some(why));
        drop(st);
        sh.changed();
        sh.repaint();
    }
}

/// Decoded stereo sound waiting for the speakers.
#[derive(Default)]
struct Waiting {
    sound: VecDeque<f32>,
    /// The moment of the first one.
    pts: f64,
}

impl Waiting {
    fn seconds(&self, rate: u32) -> f64 {
        (self.sound.len() / CHANNELS) as f64 / rate as f64
    }

    /// Add decoded sound; what is before `from` is dropped.
    fn add(&mut self, f: &mf::Wave, pts: f64, data: &[u8], from: f64) {
        let width = if f.float { 4 } else { 2 };
        let value = |b: &[u8]| match *b {
            [a, b, c, d] => f32::from_le_bytes([a, b, c, d]),
            [a, b] => i16::from_le_bytes([a, b]) as f32 / 32768.0,
            _ => 0.0,
        };
        let skip = ((from - pts) * f.rate as f64 - 0.01).ceil().max(0.0) as usize;
        for (i, moment) in data.chunks_exact(width * f.channels).enumerate().skip(skip) {
            if self.sound.is_empty() {
                self.pts = pts + i as f64 / f.rate as f64;
            }
            let mut c = [0.0; 8];
            c.iter_mut().zip(moment.chunks_exact(width)).for_each(|(c, b)| *c = value(b));
            self.sound.extend(stereo(&c, f.channels));
        }
    }
}

/// Left, right, center, bass, then the ones behind: the voice in the center must not be lost.
fn stereo(c: &[f32; 8], channels: usize) -> [f32; 2] {
    match channels {
        1 => [c[0], c[0]],
        2 => [c[0], c[1]],
        n => {
            let (left, right) = match n {
                6.. => (c[4] + c[6], c[5] + c[7]),
                5 => (c[3], c[4]),
                _ => (c[3], c[3]),
            };
            let mix = |front: f32, back: f32| (0.6 * front + 0.45 * c[2] + 0.4 * back).clamp(-1.0, 1.0);
            [mix(c[0], left), mix(c[1], right)]
        }
    }
}

fn play_sound(sh: &Shared) -> Result<(), String> {
    let _session = mf::Session::new().map_err(|e| format!("Media Foundation: {e}"))?;
    // A video with the sound inside has another description in every quality.
    while let Some(plan) = sh.until(|st| st.video.as_ref().map(|_| st.sound.clone())) {
        let plan = plan.ok_or("the video has no sound")?;
        play_plan(sh, plan)?;
    }
    Ok(())
}

/// Plays until the player stops or another description is needed.
fn play_plan(sh: &Shared, mut plan: Arc<Plan>) -> Result<(), String> {
    let Some(head) = sh.until(|st| match &st.sound {
        Some(p) if p.head == plan.head => st.data.get(&plan.head).cloned().map(Some),
        _ => Some(None),
    }) else {
        return Ok(());
    };
    let Some(head) = head else { return Ok(()) };
    let track = mp4::track(&head, false).ok_or("no AAC sound in the file")?;
    let Codec::Sound { config, rate, channels } = &track.codec else { return Ok(()) };
    let mut decoder = mf::sound(config, *rate, *channels).map_err(|e| format!("AAC decoder: {e}"))?;
    let device = |e| format!("sound device: {e}");
    let mut speaker = Speaker::new(decoder.format.rate).map_err(device)?;
    sh.lock().keeper = Clock::Speaker;
    sh.changed();

    let mut epoch = None;
    let mut from = 0.0;
    let mut played: Option<u64> = None;
    let mut data = Arc::new(Vec::new());
    let mut queue = VecDeque::new();
    let mut waiting = Waiting::default();
    // The moment of the first sound given to the speakers since their clock started.
    let mut first: Option<f64> = None;
    let (mut running, mut end, mut over, mut volume, mut lost) = (false, false, false, -1.0, 0);
    loop {
        let (want, level, pictures) = {
            let st = sh.lock();
            if st.stop {
                return Ok(());
            }
            if epoch != Some(st.epoch) {
                match &st.sound {
                    Some(p) if p.head == plan.head => plan = p.clone(),
                    _ => return Ok(()),
                }
                (epoch, from, played, first, end, running) = (Some(st.epoch), st.from, None, None, false, false);
                queue.clear();
                waiting.sound.clear();
                decoder.flush();
                let _ = speaker.reset();
            }
            // Loudness is heard as the square.
            (st.playing(), if st.muted { 0.0 } else { st.volume * st.volume }, st.has_frame || st.video_end)
        };

        // One second ahead is enough.
        while !end && waiting.seconds(decoder.format.rate) < 1.0 {
            let mut got = |f: &mf::Wave, pts: f64, d: &[u8]| waiting.add(f, pts, d, from);
            if let Some(s) = queue.pop_front() {
                let s: Sample = s;
                if let Some(b) = s.bytes(&data) {
                    // One broken bit of sound is only a click.
                    let _ = decoder.feed(b, s.pts, s.dur, &mut got);
                }
                continue;
            }
            let st = sh.lock();
            match st.sound.as_ref().map(|p| (p.next(played, from), p.live)) {
                Some((Some(p), _)) => {
                    let Some(d) = st.data.get(&p.url).cloned() else { break };
                    played = Some(p.seq);
                    queue = samples(&track, plan.whole, &d, from).into();
                    data = d;
                }
                // The next piece of a live stream is not there yet.
                Some((None, true)) => break,
                _ => {
                    drop(st);
                    let _ = decoder.finish(&mut got);
                    end = true;
                }
            }
        }

        let fed = (|| {
            if decoder.format.rate != speaker.rate {
                speaker = Speaker::new(decoder.format.rate)?;
                (first, running, volume) = (None, false, -1.0);
            }
            if volume != level {
                speaker.set_volume(level)?;
                volume = level;
            }
            let n = speaker.free()?.min(waiting.sound.len() / CHANNELS);
            if n > 0 {
                first.get_or_insert(waiting.pts);
                let part: Vec<f32> = waiting.sound.drain(..n * CHANNELS).collect();
                speaker.write(&part)?;
                waiting.pts += n as f64 / speaker.rate as f64;
            }
            let ready = speaker.queued()? as f64 / speaker.rate as f64 + waiting.seconds(speaker.rate);
            // Without data the clock stands until there is some again.
            over = end && ready == 0.0;
            let on = want && !over && if running { end || ready > 0.02 } else { pictures && (end || ready > 0.2) };
            if on != running {
                speaker.run(on)?;
                running = on;
            }
            let heard = first.map(|f| speaker.heard().map(|h| f + h)).transpose()?;
            let mut st = sh.lock();
            if Some(st.epoch) == epoch && !st.sound_end {
                let t = heard.unwrap_or(st.clock);
                // Pictures longer than the sound go on by the clock of the computer.
                st.set_clock(t, running || (over && want));
                st.sound_end = over;
                if over {
                    drop(st);
                    sh.repaint();
                }
            }
            Ok::<_, windows::core::Error>(())
        })();
        match fed {
            Ok(()) => lost = 0,
            // Usually the device is gone (unplugged, another one chosen): take the new one.
            Err(e) => {
                lost += 1;
                if lost > 3 {
                    return Err(device(e));
                }
                speaker = Speaker::new(decoder.format.rate).map_err(device)?;
                (first, running, volume) = (None, false, -1.0);
                continue;
            }
        }
        drop(sh.wait(sh.lock(), if want && !over { 40 } else { 5_000 }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sound_is_cut_and_mixed() {
        let f = mf::Wave { rate: 10, channels: 1, float: false };
        let data: Vec<u8> = [0i16, 8192, 16384, -16384].iter().flat_map(|v| v.to_le_bytes()).collect();
        let mut w = Waiting::default();
        w.add(&f, 1.0, &data, 1.1);
        assert_eq!((w.pts, w.sound.make_contiguous().to_vec()), (1.1, vec![0.25, 0.25, 0.5, 0.5, -0.5, -0.5]));
        w.add(&f, 1.4, &data[..3], 0.0);
        assert_eq!(w.sound.len(), 8);
        assert_eq!(w.seconds(10), 0.4);
        // The voice of a 5.1 video is in the center.
        let c = [0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0];
        assert_eq!(stereo(&c, 6), [0.45, 0.45]);
        assert_eq!(stereo(&[1.0; 8], 8), [1.0, 1.0]);
    }

    /// The decoders of this Windows open and take garbage without a crash.
    #[test]
    fn garbage_in_the_decoders() {
        // Windows Server and the "N" editions come without the decoders.
        let Ok(_s) = mf::Session::new() else { return };
        let Ok(mut v) = mf::video(320, 180) else { return };
        for i in 0..200u32 {
            let unit: Vec<u8> = [0, 0, 0, 1, 0x65].into_iter().chain((0..500).map(|n| (n * i) as u8)).collect();
            let _ = v.feed(&unit, i as f64 / 30.0, 1.0 / 30.0, &mut |f, t, d| drop(picture(f, t, d, (320, 180))));
        }
        let _ = v.finish(&mut |_, _, _| {});
        let Ok(mut a) = mf::sound(&[0x11, 0x90], 48000, 2) else { return };
        for i in 0..50u32 {
            let _ = a.feed(&[i as u8; 200], i as f64 * 0.02, 0.02, &mut |f, t, d| Waiting::default().add(f, t, d, 0.0));
        }
    }
}
