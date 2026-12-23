//! The decoder's pictures (NV12: brightness, then colors at half size) to the pixels of egui.

use egui::Color32;

/// How the colors of a video are written.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Colors {
    /// BT.709 (HD); otherwise BT.601.
    pub hd: bool,
    /// Brightness 0..=255; otherwise 16..=235.
    pub full: bool,
}

/// Pixels counted together. Plain loops over small arrays of 16-bit numbers: the compiler turns them
/// into vector instructions that every 64-bit processor has.
const N: usize = 16;

/// How much each part of a pixel weighs; the products have 5 bits after the point.
struct Weights {
    dark: i16,
    light: i16,
    rv: i16,
    gu: i16,
    gv: i16,
    bu: i16,
}

impl Weights {
    fn new(c: Colors) -> Weights {
        let (red, blue) = if c.hd { (0.2126, 0.0722) } else { (0.299, 0.114) };
        let green = 1.0 - red - blue;
        let (light, tint, dark) = if c.full { (1.0, 1.0, 0) } else { (255.0 / 219.0, 255.0 / 224.0, 16) };
        let (rv, bu) = (2.0 * (1.0 - red) * tint, 2.0 * (1.0 - blue) * tint);
        // Brightness is multiplied as y << 7 and colors as u << 8, and the upper 16 bits are taken.
        let k = |v: f32, bits: f32| (v * bits).round() as i16;
        Weights { dark, light: k(light, 16384.0), rv: k(rv, 8192.0), gu: k(bu * blue / green, 8192.0), gv: k(rv * red / green, 8192.0), bu: k(bu, 8192.0) }
    }

    #[inline(always)]
    fn block(&self, y: &[u8; N], uv: &[u8; N], out: &mut [Color32; N]) {
        let high = |a: i16, b: i16| ((a as i32 * b as i32) >> 16) as i16;
        let (mut l, mut u, mut v) = ([0i16; N], [0i16; N], [0i16; N]);
        for i in 0..N {
            l[i] = high((y[i] as i16 - self.dark) << 7, self.light) + 16;
        }
        for i in 0..N / 2 {
            let (a, b) = ((uv[2 * i] as i16 - 128) << 8, (uv[2 * i + 1] as i16 - 128) << 8);
            (u[2 * i], u[2 * i + 1], v[2 * i], v[2 * i + 1]) = (a, a, b, b);
        }
        let mut c = [[0u8; N]; 3];
        for i in 0..N {
            c[0][i] = ((l[i] + high(v[i], self.rv)) >> 5).clamp(0, 255) as u8;
        }
        for i in 0..N {
            c[1][i] = ((l[i] - high(u[i], self.gu) - high(v[i], self.gv)) >> 5).clamp(0, 255) as u8;
        }
        for i in 0..N {
            c[2][i] = ((l[i] + high(u[i], self.bu)) >> 5).clamp(0, 255) as u8;
        }
        for i in 0..N {
            out[i] = Color32::from_rgb(c[0][i], c[1][i], c[2][i]);
        }
    }
}

/// `y` and `uv` have `stride` bytes in a row; the missing ones are black and grey.
pub fn to_rgb(y: &[u8], uv: &[u8], stride: usize, width: usize, height: usize, colors: Colors) -> Vec<Color32> {
    let w = Weights::new(colors);
    let mut out = vec![Color32::BLACK; width * height];
    for (row, line) in out.chunks_exact_mut(width.max(1)).enumerate() {
        let from = |d: &'_ [u8], row: usize| (row * stride).min(d.len());
        let ys = &y[from(y, row)..];
        let cs = &uv[from(uv, row / 2)..];
        let (blocks, rest) = line.as_chunks_mut::<N>();
        let (yb, _) = ys.as_chunks::<N>();
        let (cb, _) = cs.as_chunks::<N>();
        let done = blocks.len().min(yb.len()).min(cb.len());
        for ((o, y), c) in blocks.iter_mut().zip(yb).zip(cb) {
            w.block(y, c, o);
        }
        // The end of the row, or a buffer cut short.
        for (i, o) in blocks[done..].iter_mut().map(|b| &mut b[..]).chain([rest]).enumerate() {
            let at = (done + i) * N;
            let (mut y, mut c, mut full) = ([w.dark as u8; N], [128; N], [Color32::BLACK; N]);
            y.iter_mut().zip(ys.iter().skip(at)).for_each(|(a, b)| *a = *b);
            c.iter_mut().zip(cs.iter().skip(at)).for_each(|(a, b)| *a = *b);
            w.block(&y, &c, &mut full);
            o.copy_from_slice(&full[..o.len()]);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const HD: Colors = Colors { hd: true, full: false };

    #[test]
    fn colors() {
        let out = to_rgb(&[16, 235, 126, 126], &[128, 128], 2, 2, 2, HD);
        assert_eq!(out[..2], [Color32::BLACK, Color32::WHITE]);
        assert!(out[2].r().abs_diff(128) <= 1 && out[2].r() == out[2].g());
        // Pure red of both standards.
        for (c, yuv) in [(HD, [63, 102, 240]), (Colors { hd: false, full: false }, [81, 90, 240]), (Colors { hd: false, full: true }, [76, 85, 255])] {
            let p = to_rgb(&[yuv[0]; 4], &[yuv[1], yuv[2]], 2, 2, 2, c)[0];
            assert!(p.r() >= 252 && p.g() <= 3 && p.b() <= 3, "{c:?}: {p:?}");
        }
    }

    #[test]
    fn short_and_odd() {
        assert_eq!(to_rgb(&[16; 9], &[128; 6], 3, 3, 3, HD), vec![Color32::BLACK; 9]);
        assert_eq!(to_rgb(&[235; 5], &[128; 1], 4, 4, 4, HD).len(), 16);
        assert!(to_rgb(&[], &[], 0, 0, 0, HD).is_empty());
        // Every width gives the same picture as a wide one.
        let (y, uv): (Vec<u8>, Vec<u8>) = ((0..200).map(|i| (i * 7) as u8).collect(), (0..100).map(|i| (i * 13) as u8).collect());
        let wide = to_rgb(&y, &uv, 100, 100, 2, HD);
        for w in 1..100 {
            let p = to_rgb(&y, &uv, 100, w, 2, HD);
            assert!(p[..w] == wide[..w] && p[w..] == wide[100..100 + w], "{w}");
        }
    }

    /// `cargo test --release -p vaporust-video speed -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn speed() {
        let (y, uv) = (vec![100; 1920 * 1088], vec![90; 1920 * 544]);
        let t = std::time::Instant::now();
        for _ in 0..100 {
            std::hint::black_box(to_rgb(&y, &uv, 1920, 1920, 1080, HD));
        }
        println!("1080p: {:?} a picture", t.elapsed() / 100);
    }
}
