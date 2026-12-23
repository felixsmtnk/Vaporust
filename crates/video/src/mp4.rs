//! Reads what a trailer needs from MP4: an H.264 and an AAC track, in a plain file (the sample tables
//! in `moov`) or in the pieces of a stream (`moof`). The data comes from the network: nothing here may
//! panic, hang or take much memory, whatever the numbers in the file say.

/// The largest picture side.
pub const MAX_SIDE: u32 = 4096;
/// Samples of one track in one file: more than an hour of video.
const MAX_SAMPLES: usize = 500_000;

/// How a track is coded.
#[derive(Debug, Clone, PartialEq)]
pub enum Codec {
    /// H.264: bytes in the length of a NAL unit, and the parameter sets, already with start codes.
    Video { nal_len: usize, sets: Vec<u8>, width: u32, height: u32 },
    /// AAC: its AudioSpecificConfig.
    Sound { config: Vec<u8>, rate: u32, channels: u16 },
}

/// One picture or a short run of sound.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sample {
    pub at: usize,
    pub len: usize,
    /// Seconds.
    pub pts: f64,
    pub dur: f64,
    pub key: bool,
}

impl Sample {
    pub fn bytes<'a>(&self, data: &'a [u8]) -> Option<&'a [u8]> {
        data.get(self.at..self.at.checked_add(self.len)?)
    }
}

#[derive(Debug, Clone)]
pub struct Track {
    pub codec: Codec,
    /// Seconds, 0 if the file does not say.
    pub duration: f64,
    /// All samples of a plain file; empty for a stream.
    samples: Vec<Sample>,
    id: u32,
    /// Units in a second.
    scale: u32,
    /// The time where the video starts, in units.
    delay: i64,
    /// Duration, size and flags of samples that do not say theirs.
    usual: [u32; 3],
}

/// Reads big-endian numbers and never goes past the end.
struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn bytes(&mut self, n: usize) -> Option<&'a [u8]> {
        let (a, b) = self.0.split_at_checked(n)?;
        self.0 = b;
        Some(a)
    }
    fn skip(&mut self, n: usize) -> Option<()> {
        self.bytes(n).map(drop)
    }
    fn num(&mut self, bytes: usize) -> Option<u64> {
        Some(self.bytes(bytes)?.iter().fold(0, |n, b| n << 8 | *b as u64))
    }
    fn u8(&mut self) -> Option<u8> {
        self.num(1).map(|n| n as u8)
    }
    fn u16(&mut self) -> Option<u16> {
        self.num(2).map(|n| n as u16)
    }
    fn u32(&mut self) -> Option<u32> {
        self.num(4).map(|n| n as u32)
    }
    /// The version of a box: from version 1 on its times are 64-bit. Gives the size of a time.
    fn version(&mut self) -> Option<usize> {
        let v = self.u8()?;
        self.skip(3)?;
        Some(if v == 0 { 4 } else { 8 })
    }
}

/// The boxes in `d`: kind, contents, where the box starts.
fn boxes(d: &[u8]) -> impl Iterator<Item = (&[u8; 4], &[u8], usize)> {
    let mut at = 0;
    std::iter::from_fn(move || {
        let start = at;
        let all = d.get(start..)?;
        let mut r = Reader(all);
        let size = r.u32()? as u64;
        let kind = r.bytes(4)?.first_chunk()?;
        let size = match size {
            0 => all.len() as u64,
            1 => r.num(8)?,
            n => n,
        };
        // A box cut short still gives what is there.
        let end = usize::try_from(size).unwrap_or(usize::MAX).min(all.len());
        let head = all.len() - r.0.len();
        let body = all.get(head..end)?;
        at = start + end;
        Some((kind, body, start))
    })
}

fn find<'a>(d: &'a [u8], path: &[&[u8; 4]]) -> Option<&'a [u8]> {
    path.iter().try_fold(d, |d, kind| boxes(d).find(|b| b.0 == *kind).map(|b| b.1))
}

/// The first video or sound track of a file or of a stream's description.
pub fn track(data: &[u8], video: bool) -> Option<Track> {
    let moov = find(data, &[b"moov"])?;
    let movie_scale = find(moov, &[b"mvhd"]).and_then(|b| {
        let mut r = Reader(b);
        let n = r.version()?;
        r.skip(2 * n)?;
        r.u32()
    });
    let mut t = boxes(moov).filter(|b| b.0 == b"trak").find_map(|b| parse_track(b.1, movie_scale.unwrap_or(1000), video))?;
    let usual = boxes(find(moov, &[b"mvex"]).unwrap_or_default()).filter(|b| b.0 == b"trex").find_map(|(_, b, _)| {
        let mut r = Reader(b);
        r.skip(4)?;
        let id = r.u32()?;
        r.skip(4)?;
        (id == t.id).then_some([r.u32()?, r.u32()?, r.u32()?])
    });
    t.usual = usual.unwrap_or_default();
    Some(t)
}

fn parse_track(trak: &[u8], movie_scale: u32, video: bool) -> Option<Track> {
    let mut r = Reader(find(trak, &[b"tkhd"])?);
    let n = r.version()?;
    r.skip(2 * n)?;
    let id = r.u32()?;
    let mut r = Reader(find(trak, &[b"mdia", b"mdhd"])?);
    let n = r.version()?;
    r.skip(2 * n)?;
    let (scale, units) = (r.u32()?.max(1), r.num(n)?);
    let table = find(trak, &[b"mdia", b"minf", b"stbl"])?;
    let codec = parse_codec(find(table, &[b"stsd"])?)?;
    if matches!(codec, Codec::Video { .. }) != video {
        return None;
    }
    let delay = find(trak, &[b"edts", b"elst"]).and_then(|b| parse_edits(b, movie_scale, scale)).unwrap_or(0);
    // All ones - unknown.
    let known = units != u64::MAX >> (64 - 8 * n);
    let mut t = Track { codec, duration: if known { units as f64 / scale as f64 } else { 0.0 }, samples: Vec::new(), id, scale, delay, usual: [0; 3] };
    t.samples = parse_samples(table, &t).unwrap_or_default();
    Some(t)
}

/// The time of the track where the video starts: the first real edit, minus an empty one before it.
fn parse_edits(b: &[u8], movie_scale: u32, scale: u32) -> Option<i64> {
    let mut r = Reader(b);
    let n = r.version()?;
    r.skip(4)?;
    let mut empty = 0i64;
    loop {
        let length = i64::try_from(r.num(n)?).ok()?;
        let from = r.num(n)?;
        let from = if n == 4 { from as u32 as i32 as i64 } else { from as i64 };
        r.skip(4)?;
        if from != -1 {
            return from.checked_sub(empty);
        }
        empty = empty.checked_add(length.checked_mul(scale as i64)? / movie_scale.max(1) as i64)?;
    }
}

fn parse_codec(stsd: &[u8]) -> Option<Codec> {
    let (kind, entry, _) = boxes(stsd.get(8..)?).next()?;
    let mut r = Reader(entry);
    match kind {
        b"avc1" | b"avc3" => {
            r.skip(24)?;
            let (width, height) = (r.u16()? as u32, r.u16()? as u32);
            r.skip(50)?;
            let mut r = Reader(find(r.0, &[b"avcC"])?);
            r.skip(4)?;
            let nal_len = (r.u8()? & 3) as usize + 1;
            let mut sets = Vec::new();
            for mask in [0x1f, 0xff] {
                for _ in 0..r.u8()? & mask {
                    let n = r.u16()? as usize;
                    sets.extend_from_slice(&START);
                    sets.extend_from_slice(r.bytes(n)?);
                }
            }
            let fits = (1..=MAX_SIDE).contains(&width) && (1..=MAX_SIDE).contains(&height);
            fits.then_some(Codec::Video { nal_len, sets, width, height })
        }
        b"mp4a" => {
            r.skip(16)?;
            let channels = r.u16()?;
            r.skip(6)?;
            let rate = r.u32()? >> 16;
            let config = parse_esds(find(r.0, &[b"esds"])?)?;
            // The box holds rates up to 65535; the config of the sound itself is exact.
            let bits = u16::from_be_bytes([*config.first()?, *config.get(1)?]);
            const RATES: [u32; 13] = [96000, 88200, 64000, 48000, 44100, 32000, 24000, 22050, 16000, 12000, 11025, 8000, 7350];
            let rate = RATES.get((bits >> 7 & 15) as usize).copied().unwrap_or(rate);
            let channels = match bits >> 3 & 15 {
                0 => channels,
                7 => 8,
                n => n,
            };
            (rate > 0 && (1..=8).contains(&channels)).then_some(Codec::Sound { config, rate, channels })
        }
        _ => None,
    }
}

/// The AudioSpecificConfig inside an `esds` box.
fn parse_esds(b: &[u8]) -> Option<Vec<u8>> {
    let mut r = Reader(b.get(4..)?);
    loop {
        let tag = r.u8()?;
        let mut len = 0;
        for _ in 0..4 {
            let b = r.u8()?;
            len = len << 7 | (b & 127) as usize;
            if b < 128 {
                break;
            }
        }
        match tag {
            // The first two hold the next one inside.
            3 => {
                r.skip(2)?;
                let flags = r.u8()?;
                r.skip(if flags & 0x80 != 0 { 2 } else { 0 })?;
                let link = if flags & 0x40 != 0 { r.u8()? as usize } else { 0 };
                r.skip(link + if flags & 0x20 != 0 { 2 } else { 0 })?;
            }
            4 => r.skip(13)?,
            5 => return Some(r.bytes(len)?.to_vec()),
            _ => r.skip(len)?,
        }
    }
}

/// The samples of a plain file.
fn parse_samples(table: &[u8], t: &Track) -> Option<Vec<Sample>> {
    // The rows of a table, as many as it says and really has.
    let rows = |kind: &[u8; 4], width: usize| {
        let mut r = Reader(find(table, &[kind])?.get(4..)?);
        let count = r.u32()? as usize;
        Some(r.0.chunks_exact(width).take(count))
    };
    let num = |b: &[u8]| b.iter().fold(0u64, |n, x| n << 8 | *x as u64);
    // (count, value) rows, one value per sample.
    let runs = |kind| rows(kind, 8).into_iter().flatten().flat_map(|b| std::iter::repeat_n(num(&b[4..]) as u32, num(&b[..4]) as usize));

    let mut r = Reader(find(table, &[b"stsz"])?.get(4..)?);
    let (same, count) = (r.u32()?, r.u32()? as usize);
    if count > MAX_SAMPLES || (same == 0 && r.0.len() / 4 < count) {
        return None;
    }
    let mut sizes = r.0.chunks_exact(4).map(num);
    let chunks = rows(b"stco", 4).or_else(|| rows(b"co64", 8))?;
    let mut per_chunk = rows(b"stsc", 12)?.map(|b| (num(&b[..4]) as usize, num(&b[4..8]))).peekable();
    let mut durations = runs(b"stts");
    // Version 0 has unsigned shifts, but files with negative ones say 0 too: players read them as signed.
    let mut shifts = runs(b"ctts").map(|n| n as i32 as i64);
    let mut keys = rows(b"stss", 4).map(|k| k.map(num).peekable());

    let mut out = Vec::with_capacity(count);
    let (mut time, mut per) = (0i64, 1);
    for (i, chunk) in chunks.enumerate() {
        while let Some((_, n)) = per_chunk.next_if(|c| c.0 <= i + 1) {
            per = n;
        }
        let mut at = usize::try_from(num(chunk)).ok()?;
        for _ in 0..per {
            if out.len() == count {
                return Some(out);
            }
            let len = if same != 0 { same as usize } else { sizes.next()? as usize };
            let dur = durations.next().unwrap_or(0);
            let number = out.len() as u64 + 1;
            // Without the list every sample is a key one.
            let key = keys.as_mut().is_none_or(|k| {
                while k.next_if(|n| *n < number).is_some() {}
                k.peek() == Some(&number)
            });
            out.push(t.sample(at, len, time, shifts.next().unwrap_or(0), dur, key));
            at = at.checked_add(len)?;
            time = time.checked_add(dur as i64)?;
        }
    }
    Some(out)
}

impl Track {
    fn sample(&self, at: usize, len: usize, time: i64, shift: i64, dur: u32, key: bool) -> Sample {
        let scale = self.scale as f64;
        Sample { at, len, pts: time.saturating_add(shift).saturating_sub(self.delay) as f64 / scale, dur: dur as f64 / scale, key }
    }

    /// The samples of a plain file from the last key one before `t`.
    pub fn from(&self, t: f64) -> &[Sample] {
        let start = self.samples.iter().rposition(|s| s.key && s.pts <= t + 1e-3).unwrap_or(0);
        &self.samples[start..]
    }

    /// The samples of this track in one piece of a stream.
    pub fn piece(&self, data: &[u8]) -> Vec<Sample> {
        let mut out = Vec::new();
        for (_, moof, at) in boxes(data).filter(|b| b.0 == b"moof") {
            for (_, traf, _) in boxes(moof).filter(|b| b.0 == b"traf") {
                self.run(traf, at, &mut out);
            }
        }
        out
    }

    fn run(&self, traf: &[u8], moof_at: usize, out: &mut Vec<Sample>) -> Option<()> {
        let mut r = Reader(find(traf, &[b"tfhd"])?);
        let flags = r.u32()?;
        if r.u32()? != self.id {
            return None;
        }
        let base = if flags & 1 != 0 { i64::try_from(r.num(8)?).ok()? } else { moof_at as i64 };
        r.skip(if flags & 2 != 0 { 4 } else { 0 })?;
        let mut usual = self.usual;
        for (i, u) in usual.iter_mut().enumerate() {
            if flags & 8 << i != 0 {
                *u = r.u32()?;
            }
        }
        let mut time = find(traf, &[b"tfdt"]).and_then(|b| {
            let mut r = Reader(b);
            let n = r.version()?;
            i64::try_from(r.num(n)?).ok()
        });
        let time = time.get_or_insert(0);
        for (_, run, _) in boxes(traf).filter(|b| b.0 == b"trun") {
            let mut r = Reader(run);
            let flags = r.u32()?;
            let count = r.u32()? as usize;
            let mut at = if flags & 1 != 0 { base.checked_add(r.u32()? as i32 as i64)? } else { base };
            let first = if flags & 4 != 0 { Some(r.u32()?) } else { None };
            // Samples that say nothing about themselves take no room in the file: their number is checked.
            if count > MAX_SAMPLES - out.len() {
                return None;
            }
            for i in 0..count {
                let mut own = |bit: u32, or: u32| if flags & bit != 0 { r.u32() } else { Some(or) };
                let dur = own(0x100, usual[0])?;
                let len = own(0x200, usual[1])?;
                let about = own(0x400, first.filter(|_| i == 0).unwrap_or(usual[2]))?;
                let shift = own(0x800, 0)? as i32 as i64;
                out.push(self.sample(usize::try_from(at).ok()?, len as usize, *time, shift, dur, about & 0x1_0000 == 0));
                at = at.checked_add(len as i64)?;
                *time = time.checked_add(dur as i64)?;
            }
        }
        Some(())
    }
}

const START: [u8; 4] = [0, 0, 0, 1];

/// A picture as the decoder wants it: start codes instead of lengths, `sets` in front of a key one.
pub fn start_codes(sample: &[u8], nal_len: usize, sets: &[u8], out: &mut Vec<u8>) {
    out.clear();
    out.extend_from_slice(sets);
    let mut r = Reader(sample);
    while let Some(n) = r.num(nal_len) {
        let n = usize::try_from(n).unwrap_or(usize::MAX).min(r.0.len());
        out.extend_from_slice(&START);
        out.extend_from_slice(r.bytes(n).unwrap_or_default());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bx(kind: &[u8; 4], parts: &[&[u8]]) -> Vec<u8> {
        let body = parts.concat();
        [&(body.len() as u32 + 8).to_be_bytes()[..], kind, &body].concat()
    }
    fn nums(n: &[u32]) -> Vec<u8> {
        n.iter().flat_map(|n| n.to_be_bytes()).collect()
    }

    fn stsd(width: u16) -> Vec<u8> {
        let avcc = bx(b"avcC", &[&[1, 0x64, 0, 0x1f, 0xff, 0xe1, 0, 1, 0x67, 1, 0, 1, 0x68]]);
        let entry = bx(b"avc1", &[&[0; 24], &width.to_be_bytes(), &180u16.to_be_bytes(), &[0; 50], &avcc]);
        bx(b"stsd", &[&[0; 8], &entry])
    }

    /// A file with one track, 1000 units in a second.
    fn movie(table: &[Vec<u8>], edits: &[u8]) -> Vec<u8> {
        let table: Vec<&[u8]> = table.iter().map(Vec::as_slice).collect();
        let mdia = bx(b"mdia", &[&bx(b"mdhd", &[&nums(&[0, 0, 0, 1000, 2000])]), &bx(b"minf", &[&bx(b"stbl", &table)])]);
        let trak = bx(b"trak", &[&bx(b"tkhd", &[&nums(&[0, 0, 0, 7])]), edits, &mdia]);
        bx(b"moov", &[&trak, &bx(b"mvex", &[&bx(b"trex", &[&nums(&[0, 7, 1, 40, 3, 0])])])])
    }

    #[test]
    fn plain_file() {
        let table = [
            stsd(320),
            bx(b"stsz", &[&nums(&[0, 0, 5, 10, 20, 30, 40, 50])]),
            bx(b"stco", &[&nums(&[0, 2, 1000, 2000])]),
            bx(b"stsc", &[&nums(&[0, 2, 1, 3, 1, 2, 2, 1])]),
            bx(b"stts", &[&nums(&[0, 1, 5, 40])]),
            bx(b"ctts", &[&nums(&[0, 2, 1, 80, 4, -40i32 as u32])]),
            bx(b"stss", &[&nums(&[0, 2, 1, 4])]),
        ];
        let edits = bx(b"edts", &[&bx(b"elst", &[&nums(&[0, 2, 500, u32::MAX, 0, 1000, 80, 0])])]);
        let t = track(&movie(&table, &edits), true).unwrap();
        assert_eq!(t.codec, Codec::Video { nal_len: 4, sets: vec![0, 0, 0, 1, 0x67, 0, 0, 0, 1, 0x68], width: 320, height: 180 });
        assert_eq!((t.duration, t.delay, t.usual), (2.0, 80 - 500, [40, 3, 0]));
        let all = t.from(0.0);
        assert_eq!(all.iter().map(|s| (s.at, s.len, s.key)).collect::<Vec<_>>(), [(1000, 10, true), (1010, 20, false), (1030, 30, false), (2000, 40, true), (2040, 50, false)]);
        assert_eq!((all[0].pts, all[1].pts, all[1].dur), (0.5, 0.42, 0.04));
        assert_eq!(t.from(0.6).len(), 2, "from the last key picture");
        assert!(track(&movie(&table, &[]), false).is_none(), "there is no sound");
    }

    #[test]
    fn piece_of_a_stream() {
        let t = track(&movie(&[stsd(320)], &[]), true).unwrap();
        let run = |offset: u32| {
            let run = [nums(&[0x0100_0f05, 2, offset, 0]), nums(&[1000, 5, 0, 2000]), nums(&[1000, 3, 0x1_0000, -1000i32 as u32])].concat();
            let time = [nums(&[0x0100_0000, 0]), nums(&[3000])].concat();
            bx(b"moof", &[&bx(b"traf", &[&bx(b"tfhd", &[&nums(&[0x02_0000, 7])]), &bx(b"tfdt", &[&time]), &bx(b"trun", &[&run])])])
        };
        let at = run(0).len() + 8;
        let data = [run(at as u32), bx(b"mdat", &[&[1, 2, 3, 4, 5, 6, 7, 8]])].concat();
        let s = t.piece(&data);
        assert_eq!(s, [Sample { at, len: 5, pts: 5.0, dur: 1.0, key: true }, Sample { at: at + 5, len: 3, pts: 3.0, dur: 1.0, key: false }]);
        assert_eq!(s[1].bytes(&data), Some(&[6u8, 7, 8][..]));
        // Another track, and samples cut off at the end of the file.
        let cut = &data[..data.len() - 2];
        assert_eq!(t.piece(cut)[1].bytes(cut), None);
        assert!(Track { id: 8, ..t }.piece(&data).is_empty());
    }

    #[test]
    fn sound() {
        // 48 kHz in the config, 0 in the box; six channels.
        let esds = [&[0u8; 4][..], &[3, 0x80, 0x80, 25, 0, 0, 0, 4, 17], &[0; 13], &[5, 2, 0x11, 0xb0]].concat();
        let entry = bx(b"mp4a", &[&[0; 16], &2u16.to_be_bytes(), &[0; 6], &[0; 4], &bx(b"esds", &[&esds])]);
        let t = track(&movie(&[bx(b"stsd", &[&[0; 8], &entry])], &[]), false).unwrap();
        assert_eq!(t.codec, Codec::Sound { config: vec![0x11, 0xb0], rate: 48000, channels: 6 });
    }

    #[test]
    fn rewrites_lengths() {
        let mut out = Vec::new();
        start_codes(&[0, 0, 0, 2, 0x65, 1, 0, 0, 0, 1, 0x41, 0, 0, 0, 200, 9], 4, &[7], &mut out);
        assert_eq!(out, [7, 0, 0, 0, 1, 0x65, 1, 0, 0, 0, 1, 0x41, 0, 0, 0, 1, 9]);
    }

    #[test]
    fn huge_numbers() {
        assert!(track(&movie(&[stsd(65535)], &[]), true).is_none());
        let many = |count| [stsd(320), bx(b"stsz", &[&nums(&[0, 16, count])]), bx(b"stco", &[&nums(&[0, 1, 0])]), bx(b"stsc", &[&nums(&[0, 1, 1, u32::MAX, 1])]), bx(b"stts", &[&nums(&[0, 1, u32::MAX, u32::MAX])])];
        assert!(track(&movie(&many(MAX_SAMPLES as u32 + 1), &[]), true).unwrap().from(0.0).is_empty());
        assert_eq!(track(&movie(&many(MAX_SAMPLES as u32), &[]), true).unwrap().from(0.0).len(), MAX_SAMPLES);
        // Many chunks with many descriptions: found one after another, not by a search for each.
        let n = 300_000u32;
        let chunks: Vec<u32> = [0, n].into_iter().chain((0..n).map(|i| i * 16)).collect();
        let desc: Vec<u32> = [0, n].into_iter().chain((1..=n).flat_map(|i| [i, 1, 1])).collect();
        let started = std::time::Instant::now();
        let table = [stsd(320), bx(b"stsz", &[&nums(&[0, 16, n])]), bx(b"stco", &[&nums(&chunks)]), bx(b"stsc", &[&nums(&desc)])];
        assert_eq!(track(&movie(&table, &[]), true).unwrap().samples.len(), n as usize);
        assert!(started.elapsed().as_secs() < 5);
        // A stream piece that promises millions of samples without data.
        let t = track(&movie(&[stsd(320)], &[]), true).unwrap();
        let bad = bx(b"moof", &[&bx(b"traf", &[&bx(b"tfhd", &[&nums(&[0, 7])]), &bx(b"trun", &[&nums(&[0, u32::MAX])])])]);
        assert!(t.piece(&bad).is_empty());
    }

    /// Any byte broken and any length cut: no panic.
    #[test]
    fn garbage() {
        let table = [stsd(320), bx(b"stsz", &[&nums(&[0, 0, 2, 10, 20])]), bx(b"stco", &[&nums(&[0, 1, 1000])]), bx(b"stsc", &[&nums(&[0, 1, 1, 2, 1])]), bx(b"stts", &[&nums(&[0, 1, 2, 40])])];
        let good = movie(&table, &bx(b"edts", &[&bx(b"elst", &[&nums(&[0, 1, 500, 80, 0])])]));
        for i in 0..good.len() {
            track(&good[..i], true);
            for v in [0, 1, 0x7f, 0x80, 0xff] {
                let mut d = good.clone();
                d[i] = v;
                if let Some(t) = track(&d, true) {
                    t.piece(&d);
                    t.from(1.0);
                }
            }
        }
    }
}
