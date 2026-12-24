//! What to download: the qualities of an HLS trailer and the pieces of one quality (RFC 8216), or one
//! plain MP4 file. Steam's trailers are fMP4 pieces with the sound in a list of its own.

/// More qualities and pieces than any trailer has.
const MAX_VARIANTS: usize = 64;
const MAX_PIECES: usize = 5_000;
/// The shortest piece in seconds: broken lists say 0, negative or endless.
const MIN_PIECE: f64 = 0.05;
const MAX_PIECE: f64 = 600.0;

/// One quality of a trailer.
#[derive(Debug, Clone, PartialEq)]
pub struct Variant {
    pub url: String,
    pub width: u32,
    pub height: u32,
    pub bandwidth: u64,
    /// The list of the separate sound.
    pub sound: Option<String>,
}

#[derive(Debug, PartialEq)]
pub struct Piece {
    pub url: String,
    pub start: f64,
    /// The number in the stream: a live list drops old pieces and gets new ones, the numbers go on.
    pub seq: u64,
}

/// The pieces of one stream.
#[derive(Debug, PartialEq)]
pub struct Plan {
    /// Where the tracks are described.
    pub head: String,
    /// Never empty.
    pub pieces: Vec<Piece>,
    /// Seconds; 0 - said by the file itself.
    pub length: f64,
    /// One MP4 file with everything in it.
    pub whole: bool,
    /// More pieces will come.
    pub live: bool,
}

impl Plan {
    pub fn file(url: &str) -> Plan {
        Plan { head: url.into(), pieces: vec![Piece { url: url.into(), start: 0.0, seq: 0 }], length: 0.0, whole: true, live: false }
    }

    /// The piece playing at `t`.
    pub fn at(&self, t: f64) -> usize {
        self.pieces.partition_point(|p| p.start <= t + 1e-3).saturating_sub(1)
    }

    /// The piece to play after number `last`; the first one is that at `from`.
    pub fn next(&self, last: Option<u64>, from: f64) -> Option<&Piece> {
        match last {
            None => self.pieces.get(self.at(from)),
            Some(n) => self.pieces.get(self.pieces.partition_point(|p| p.seq <= n)),
        }
    }

    /// Moves the whole list so that piece `seq` starts at `start`.
    pub fn move_to(&mut self, seq: u64, start: f64) {
        let Some(by) = self.pieces.iter().find(|p| p.seq == seq).map(|p| start - p.start) else { return };
        self.pieces.iter_mut().for_each(|p| p.start += by);
    }

    /// What is needed around `t`: the description, the piece before `t`, and the pieces up to `ahead`
    /// seconds further.
    pub fn around(&self, t: f64, ahead: f64) -> impl Iterator<Item = (f64, &str)> {
        let pieces = self.pieces[self.at(t).saturating_sub(1)..].iter().take_while(move |p| p.start <= t + ahead);
        std::iter::once((f64::MIN, self.head.as_str())).chain(pieces.map(|p| (p.start, p.url.as_str())))
    }
}

/// An address from a list: only https, wherever the list itself points.
fn join(base: &url::Url, uri: &str) -> Option<String> {
    base.join(uri.trim()).ok().filter(|u| u.scheme() == "https").map(String::from)
}

/// The value of `key` in `KEY=value,KEY="quoted, value"`.
fn attr<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    let mut rest = line;
    while let Some((k, after)) = rest.split_once('=') {
        let (value, next) = match after.strip_prefix('"') {
            Some(q) => q.split_once('"').unwrap_or((q, "")),
            None => after.split_once(',').unwrap_or((after, "")),
        };
        if k.trim_matches([' ', ',']) == key {
            return Some(value);
        }
        rest = next;
    }
    None
}

pub fn is_master(text: &str) -> bool {
    text.contains("#EXT-X-STREAM-INF:")
}

/// The qualities, smallest first.
pub fn parse_master(text: &str, base: &str) -> Result<Vec<Variant>, String> {
    let base = url::Url::parse(base).map_err(|e| e.to_string())?;
    let sound = |group: &str| {
        let of_group = |l: &&str| attr(l, "TYPE") == Some("AUDIO") && attr(l, "GROUP-ID") == Some(group) && attr(l, "URI").is_some();
        let all = || text.lines().filter_map(|l| l.trim().strip_prefix("#EXT-X-MEDIA:")).filter(of_group);
        all().find(|l| attr(l, "DEFAULT") == Some("YES")).or_else(|| all().next()).and_then(|l| join(&base, attr(l, "URI")?))
    };
    let mut out = Vec::new();
    let mut info = None;
    for line in text.lines().map(str::trim) {
        if let Some(a) = line.strip_prefix("#EXT-X-STREAM-INF:") {
            info = Some(a);
        } else if !line.is_empty() && !line.starts_with('#') {
            let (Some(a), Some(url)) = (info.take(), join(&base, line)) else { continue };
            let size = attr(a, "RESOLUTION").and_then(|r| r.split_once('x')).and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)));
            let (width, height) = size.unwrap_or((0, 0));
            let bandwidth = attr(a, "BANDWIDTH").and_then(|b| b.parse().ok()).unwrap_or(0);
            out.push(Variant { url, width, height, bandwidth, sound: attr(a, "AUDIO").and_then(sound) });
            if out.len() == MAX_VARIANTS {
                break;
            }
        }
    }
    if out.is_empty() {
        return Err("the list of qualities is empty".into());
    }
    out.sort_by_key(|v| (v.height, v.bandwidth));
    Ok(out)
}

/// The pieces of one quality or of the sound.
pub fn parse_media(text: &str, base: &str) -> Result<Plan, String> {
    let base = url::Url::parse(base).map_err(|e| e.to_string())?;
    let (mut head, mut pieces, mut t, mut length, mut seq) = (None, Vec::new(), 0.0, MIN_PIECE, 0u64);
    for line in text.lines().map(str::trim) {
        if let Some(a) = line.strip_prefix("#EXT-X-MAP:") {
            head = attr(a, "URI").and_then(|u| join(&base, u));
        } else if let Some(n) = line.strip_prefix("#EXT-X-MEDIA-SEQUENCE:") {
            seq = n.trim().parse().unwrap_or(0);
        } else if let Some(d) = line.strip_prefix("#EXTINF:") {
            // NaN and infinity do not pass the clamp: they become the shortest piece.
            length = d.split(',').next().and_then(|d| d.trim().parse::<f64>().ok()).filter(|d| d.is_finite()).map_or(MIN_PIECE, |d| d.clamp(MIN_PIECE, MAX_PIECE));
        } else if line.starts_with("#EXT-X-BYTERANGE") || (line.starts_with("#EXT-X-KEY:") && !line.contains("METHOD=NONE")) {
            return Err("this kind of list is not supported".into());
        } else if !line.is_empty() && !line.starts_with('#') {
            let url = join(&base, line).ok_or("a piece with a wrong address")?;
            pieces.push(Piece { url, start: t, seq });
            seq = seq.saturating_add(1);
            t += std::mem::replace(&mut length, MIN_PIECE);
            if pieces.len() == MAX_PIECES {
                break;
            }
        }
    }
    let head = head.or_else(|| pieces.first().map(|p| p.url.clone())).filter(|_| !pieces.is_empty()).ok_or("the list has no pieces")?;
    Ok(Plan { head, pieces, length: t, whole: false, live: false })
}

#[cfg(test)]
mod tests {
    use super::*;

    const MASTER: &str = r#"#EXTM3U
#EXT-X-VERSION:7
#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID="audio",NAME="Other, quiet",DEFAULT=NO,URI="other.m3u8"
#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID="audio",NAME="Default",AUTOSELECT=YES,DEFAULT=YES,URI="hls_264_4_audio.m3u8"
#EXT-X-STREAM-INF:BANDWIDTH=5800000,CODECS="avc1.640029,mp4a.40.2",RESOLUTION=1920x1080,FRAME-RATE=30,AUDIO="audio"
hls_264_0_video.m3u8
#EXT-X-STREAM-INF:BANDWIDTH=1000000,CODECS="avc1.640029,mp4a.40.2",RESOLUTION=640x360,FRAME-RATE=30,AUDIO="audio"
hls_264_3_video.m3u8
#EXT-X-STREAM-INF:BANDWIDTH=1,RESOLUTION=1x1
http://192.168.0.1/admin
"#;

    #[test]
    fn master() {
        assert!(is_master(MASTER));
        let v = parse_master(MASTER, "https://cdn/x/1/hls_264_master.m3u8?t=5").unwrap();
        assert_eq!(v.len(), 2, "an address without https is dropped");
        assert_eq!((v[0].width, v[0].height, v[0].bandwidth), (640, 360, 1_000_000));
        assert_eq!(v[0].url, "https://cdn/x/1/hls_264_3_video.m3u8");
        assert_eq!(v[1].sound.as_deref(), Some("https://cdn/x/1/hls_264_4_audio.m3u8"));
        assert!(parse_master("#EXTM3U\n", "https://cdn/a").is_err());
    }

    #[test]
    fn media() {
        let p = parse_media("#EXTM3U\n#EXT-X-MAP:URI=\"d/init.m4s\"\n#EXTINF:3,\nd/a.m4s\n#EXTINF:1.5\nd/b.m4s\n#EXT-X-ENDLIST\n", "https://cdn/x/v.m3u8").unwrap();
        assert_eq!(p.head, "https://cdn/x/d/init.m4s");
        assert_eq!(p.pieces, [Piece { url: "https://cdn/x/d/a.m4s".into(), start: 0.0, seq: 0 }, Piece { url: "https://cdn/x/d/b.m4s".into(), start: 3.0, seq: 1 }]);
        assert_eq!((p.length, p.at(-1.0), p.at(2.9), p.at(3.0), p.at(100.0)), (4.5, 0, 0, 1, 1));
        assert_eq!(p.around(3.2, 30.0).count(), 3);
        assert_eq!(p.around(0.0, 1.0).count(), 2);
    }

    #[test]
    fn live_lists_go_on() {
        let list = |first: u64| format!("#EXTM3U\n#EXT-X-MEDIA-SEQUENCE:{first}\n#EXT-X-MAP:URI=\"i\"\n#EXTINF:2,\ns{first}\n#EXTINF:2,\ns{}\n#EXTINF:2,\ns{}\n", first + 1, first + 2);
        let mut p = parse_media(&list(10), "https://cdn/x/v.m3u8").unwrap();
        p.move_to(12, 500.0);
        assert_eq!((p.pieces[0].start, p.at(499.0), p.next(None, 499.0).unwrap().seq), (496.0, 1, 11));
        assert_eq!((p.next(Some(11), 0.0).unwrap().seq, p.next(Some(12), 0.0).is_none()), (12, true));
        // Two lists later: the pieces between are gone, the first there is follows.
        let p = parse_media(&list(20), "https://cdn/x/v.m3u8").unwrap();
        assert_eq!(p.next(Some(12), 0.0).unwrap().seq, 20);
        assert_eq!(parse_media("#EXT-X-MEDIA-SEQUENCE:18446744073709551615\n#EXTINF:2,\na\n#EXTINF:2,\nb\n", "https://cdn/x").unwrap().pieces.len(), 2);
    }

    #[test]
    fn broken_lists() {
        for bad in ["", "#EXTM3U\n#EXTINF:3,\n", "#EXTINF:1,\nhttp://a/b", "#EXTINF:1,\nfile:///c:/x", "#EXT-X-BYTERANGE:5@0\na", "#EXT-X-KEY:METHOD=AES-128,URI=\"k\"\na"] {
            assert!(parse_media(bad, "https://cdn/x/v.m3u8").is_err(), "{bad}");
        }
        let mut list = String::from("#EXTINF:-5,\na\n#EXTINF:0,\nb\n#EXTINF:NaN,\nc\n#EXTINF:inf,\nd\n#EXTINF:1e300,\ne\nf\n");
        (0..5_100).for_each(|i| list.push_str(&format!("#EXTINF:1.0,\ns{i}\n")));
        let p = parse_media(&list, "https://cdn/x/v.m3u8").unwrap();
        assert_eq!(p.pieces.len(), MAX_PIECES);
        assert!(p.length.is_finite() && p.pieces.windows(2).all(|w| w[1].start >= w[0].start + MIN_PIECE - 1e-9));
    }
}
