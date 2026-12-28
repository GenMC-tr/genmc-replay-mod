//! A small H.264 encoder (constrained baseline, CAVLC), so a render becomes an MP4 inside the mod,
//! with no FFmpeg to install. Intra 16x16 and inter 16x16 macroblocks with whole-pixel motion, one
//! reference frame, no deblocking. A frame is encoded some macroblocks at a time, because one call
//! into a sandboxed mod may only take a short while.

use super::cavlc::{COEFF_TOKEN, COEFF0_TOKEN, RUN_BEFORE, TOTAL_ZEROS, TOTAL_ZEROS_DC, Vlc};

/// Writes bits, most significant first.
#[derive(Default)]
struct Bits {
    out: Vec<u8>,
    acc: u64,
    n: u32,
}

impl Bits {
    fn put(&mut self, value: u32, len: u32) {
        if len == 0 {
            return;
        }
        self.acc = (self.acc << len) | u64::from(value) & ((1u64 << len) - 1);
        self.n += len;
        while self.n >= 8 {
            self.n -= 8;
            self.out.push((self.acc >> self.n) as u8);
        }
    }
    fn vlc(&mut self, code: Vlc) {
        self.put(code.0.into(), code.1.into());
    }
    fn ue(&mut self, v: u32) {
        let v = v + 1;
        let len = 32 - v.leading_zeros();
        self.put(0, len - 1);
        self.put(v, len);
    }
    fn se(&mut self, v: i32) {
        self.ue(if v > 0 {
            v as u32 * 2 - 1
        } else {
            v.unsigned_abs() * 2
        });
    }
    /// The RBSP stop bit and its alignment.
    fn finish(mut self) -> Vec<u8> {
        self.put(1, 1);
        if self.n > 0 {
            let pad = 8 - self.n;
            self.put(0, pad);
        }
        self.out
    }
}

/// A NAL unit: header byte and payload with emulation prevention bytes.
fn nal(header: u8, rbsp: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(rbsp.len() + rbsp.len() / 64 + 1);
    out.push(header);
    let mut zeros = 0;
    for &b in rbsp {
        if zeros >= 2 && b <= 3 {
            out.push(3);
            zeros = 0;
        }
        out.push(b);
        zeros = if b == 0 { zeros + 1 } else { 0 };
    }
    out
}

/// A 4:2:0 picture whose planes are whole macroblocks.
#[derive(Clone)]
pub struct Picture {
    pub w: usize,
    pub h: usize,
    pub y: Vec<u8>,
    pub u: Vec<u8>,
    pub v: Vec<u8>,
}

impl Picture {
    pub fn new(width: usize, height: usize) -> Self {
        let (w, h) = (width.div_ceil(16) * 16, height.div_ceil(16) * 16);
        Self {
            w,
            h,
            y: vec![16; w * h],
            u: vec![128; w * h / 4],
            v: vec![128; w * h / 4],
        }
    }

    /// Converts rows `row` and `row + 1` of an RGB image `width` by `height` (BT.709, limited
    /// range), repeating the last column and row into the padding.
    pub fn load_rows(&mut self, rgb: &[u8], width: usize, height: usize, row: usize) {
        let mut sum = vec![[0i32; 3]; self.w / 2];
        for dy in 0..2 {
            let sy = (row + dy).min(height - 1);
            let line = &rgb[sy * width * 3..(sy + 1) * width * 3];
            let out = &mut self.y[(row + dy) * self.w..(row + dy + 1) * self.w];
            for (x, out) in out.iter_mut().enumerate() {
                let i = x.min(width - 1) * 3;
                let (r, g, b) = (
                    i32::from(line[i]),
                    i32::from(line[i + 1]),
                    i32::from(line[i + 2]),
                );
                *out = (16 + ((11966 * r + 40254 * g + 4064 * b + 32768) >> 16)) as u8;
                let s = &mut sum[x / 2];
                s[0] += r;
                s[1] += g;
                s[2] += b;
            }
        }
        let c = row / 2 * (self.w / 2);
        for (x, &[r, g, b]) in sum.iter().enumerate() {
            self.u[c + x] = (128 + ((-6596 * r - 22189 * g + 28784 * b + 131_072) >> 18)) as u8;
            self.v[c + x] = (128 + ((28784 * r - 26145 * g - 2639 * b + 131_072) >> 18)) as u8;
        }
    }
}

const ZIGZAG: [usize; 16] = [0, 1, 4, 8, 5, 2, 3, 6, 9, 12, 13, 10, 7, 11, 14, 15];
/// The 4x4 blocks' places in coding order, in blocks.
const BLOCK_XY: [(usize, usize); 16] = [
    (0, 0),
    (1, 0),
    (0, 1),
    (1, 1),
    (2, 0),
    (3, 0),
    (2, 1),
    (3, 1),
    (0, 2),
    (1, 2),
    (0, 3),
    (1, 3),
    (2, 2),
    (3, 2),
    (2, 3),
    (3, 3),
];
const MF: [[i32; 3]; 6] = [
    [13107, 5243, 8066],
    [11916, 4660, 7490],
    [10082, 4194, 6554],
    [9362, 3647, 5825],
    [8192, 3355, 5243],
    [7282, 2893, 4559],
];
const V: [[i32; 3]; 6] = [
    [10, 16, 13],
    [11, 18, 14],
    [13, 20, 16],
    [14, 23, 18],
    [16, 25, 20],
    [18, 29, 23],
];
/// Which of the three scales a coefficient takes.
const KIND: [usize; 16] = [0, 2, 0, 2, 2, 1, 2, 1, 0, 2, 0, 2, 2, 1, 2, 1];
const CHROMA_QP: [i32; 22] = [
    29, 30, 31, 32, 32, 33, 34, 34, 35, 35, 36, 36, 37, 37, 37, 38, 38, 38, 39, 39, 39, 39,
];
/// `coded_block_pattern` of an inter macroblock by its code number.
const INTER_CBP: [u8; 48] = [
    0, 16, 1, 2, 4, 8, 32, 3, 5, 10, 12, 15, 47, 7, 11, 13, 14, 6, 9, 31, 35, 37, 42, 44, 33, 34,
    36, 40, 39, 43, 45, 46, 17, 18, 20, 24, 19, 21, 26, 28, 23, 27, 29, 30, 22, 25, 38, 41,
];
/// Levels past this would need an escape the baseline profile doesn't have.
const MAX_LEVEL: i32 = 2000;

fn chroma_qp(qp: i32) -> i32 {
    if qp < 30 {
        qp
    } else {
        CHROMA_QP[(qp - 30) as usize]
    }
}

type Block = [i32; 16];

fn forward(b: &mut Block) {
    for i in 0..4 {
        let r = &mut b[i * 4..i * 4 + 4];
        let (s03, d03, s12, d12) = (r[0] + r[3], r[0] - r[3], r[1] + r[2], r[1] - r[2]);
        r[0] = s03 + s12;
        r[1] = 2 * d03 + d12;
        r[2] = s03 - s12;
        r[3] = d03 - 2 * d12;
    }
    for i in 0..4 {
        let (a, c, d, e) = (b[i], b[i + 4], b[i + 8], b[i + 12]);
        let (s03, d03, s12, d12) = (a + e, a - e, c + d, c - d);
        b[i] = s03 + s12;
        b[i + 4] = 2 * d03 + d12;
        b[i + 8] = s03 - s12;
        b[i + 12] = d03 - 2 * d12;
    }
}

/// The inverse transform, rounded: the residual.
fn inverse(b: &mut Block) {
    for i in 0..4 {
        let r = &mut b[i * 4..i * 4 + 4];
        let (e0, e1) = (r[0] + r[2], r[0] - r[2]);
        let (e2, e3) = ((r[1] >> 1) - r[3], r[1] + (r[3] >> 1));
        r[0] = e0 + e3;
        r[1] = e1 + e2;
        r[2] = e1 - e2;
        r[3] = e0 - e3;
    }
    for i in 0..4 {
        let (e0, e1) = (b[i] + b[i + 8], b[i] - b[i + 8]);
        let (e2, e3) = (
            (b[i + 4] >> 1) - b[i + 12],
            b[i + 4] + (b[i + 12] >> 1),
        );
        b[i] = (e0 + e3 + 32) >> 6;
        b[i + 4] = (e1 + e2 + 32) >> 6;
        b[i + 8] = (e1 - e2 + 32) >> 6;
        b[i + 12] = (e0 - e3 + 32) >> 6;
    }
}

fn hadamard(b: &mut Block) {
    for (step, stride) in [(1, 4), (4, 1)] {
        for i in 0..4 {
            let at = i * stride;
            let (a, c, d, e) = (b[at], b[at + step], b[at + 2 * step], b[at + 3 * step]);
            let (s0, s1, d0, d1) = (a + e, c + d, a - e, c - d);
            b[at] = s0 + s1;
            b[at + step] = d0 + d1;
            b[at + 2 * step] = s0 - s1;
            b[at + 3 * step] = d0 - d1;
        }
    }
}

struct Quant {
    qp: i32,
    bits: i32,
    round: i32,
}

impl Quant {
    fn new(qp: i32, intra: bool) -> Self {
        let bits = 15 + qp / 6;
        Self {
            qp,
            bits,
            round: (1 << bits) / if intra { 3 } else { 6 },
        }
    }
    /// Quantizes coefficients from `first` on; whether any is left.
    fn block(&self, b: &mut Block, first: usize) -> bool {
        let mf = &MF[(self.qp % 6) as usize];
        let mut any = false;
        for (i, c) in b.iter_mut().enumerate().skip(first) {
            let level = ((c.abs() * mf[KIND[i]] + self.round) >> self.bits).min(MAX_LEVEL);
            any |= level != 0;
            *c = if *c < 0 { -level } else { level };
        }
        any
    }
    fn dc(&self, c: i32) -> i32 {
        let mf = i64::from(MF[(self.qp % 6) as usize][0]);
        let level = (i64::from(c.abs()) * mf + 2 * i64::from(self.round)) >> (self.bits + 1);
        let level = (level as i32).min(MAX_LEVEL);
        if c < 0 { -level } else { level }
    }
    fn scale(&self, b: &mut Block, first: usize) {
        let v = &V[(self.qp % 6) as usize];
        for (i, c) in b.iter_mut().enumerate().skip(first) {
            *c = (*c * v[KIND[i]]) << (self.qp / 6);
        }
    }
    fn dc_scale(&self) -> i32 {
        16 * V[(self.qp % 6) as usize][0]
    }
}

/// Writes one residual block of zigzag-ordered `levels`; answers how many are not zero.
fn residual(bits: &mut Bits, levels: &[i32], class: usize) -> u8 {
    let mut value = [0i32; 16];
    let mut run = [0usize; 16];
    let mut total = 0;
    let mut zeros = 0;
    // Highest frequency first.
    let mut pending = 0;
    let mut seen = false;
    for &l in levels.iter().rev() {
        if l != 0 {
            if seen {
                run[total - 1] = pending;
            }
            value[total] = l;
            total += 1;
            pending = 0;
            seen = true;
        } else if seen {
            pending += 1;
            zeros += 1;
        }
    }
    if total == 0 {
        bits.vlc(COEFF0_TOKEN[class]);
        return 0;
    }
    run[total - 1] = pending;
    let ones = value[..total]
        .iter()
        .take(3)
        .take_while(|v| v.abs() == 1)
        .count();
    bits.vlc(COEFF_TOKEN[class][total - 1][ones]);
    for v in &value[..ones] {
        bits.put(u32::from(*v < 0), 1);
    }
    let mut suffix = u32::from(total > 10 && ones < 3);
    for (i, &v) in value[..total].iter().enumerate().skip(ones) {
        let size = v.unsigned_abs();
        let mut code = 2 * size - 2 + u32::from(v < 0);
        if i == ones && ones < 3 {
            code -= 2;
        }
        if suffix == 0 {
            if code < 14 {
                bits.put(1, code + 1);
            } else if code < 30 {
                bits.put(1, 15);
                bits.put(code - 14, 4);
            } else {
                bits.put(1, 16);
                bits.put(code - 30, 12);
            }
            suffix = 1;
        } else if code < 15 << suffix {
            bits.put(1, (code >> suffix) + 1);
            bits.put(code & ((1 << suffix) - 1), suffix);
        } else {
            bits.put(1, 16);
            bits.put(code - (15 << suffix), 12);
        }
        if size > 3 << (suffix - 1) && suffix < 6 {
            suffix += 1;
        }
    }
    if total < levels.len() {
        bits.vlc(if class == 4 {
            TOTAL_ZEROS_DC[total - 1][zeros]
        } else {
            TOTAL_ZEROS[total - 1][zeros]
        });
    }
    let mut left = zeros;
    for &r in &run[..total - 1] {
        if left == 0 {
            break;
        }
        bits.vlc(RUN_BEFORE[left.min(7) - 1][r]);
        left -= r;
    }
    total as u8
}

/// What later macroblocks read of one already coded.
#[derive(Clone, Copy, Default)]
struct Mb {
    inter: bool,
    mv: [i32; 2],
    luma: [u8; 16],
    /// Non-zero counts of the 2x2 chroma blocks of U, then V.
    chroma: [u8; 8],
}

struct Slice {
    bits: Bits,
    qp: i32,
    idr: bool,
    skipped: u32,
    next: usize,
}

pub struct Encoder {
    width: usize,
    height: usize,
    fps: u32,
    mbw: usize,
    mbh: usize,
    pub source: Picture,
    current: Picture,
    reference: Picture,
    mbs: Vec<Mb>,
    slice: Option<Slice>,
    frame_num: u32,
    idr_id: u32,
    since_idr: u32,
    qp: f64,
    target_bits: f64,
    debt: f64,
}

/// One encoded frame, its NAL units each behind a 4-byte length as MP4 keeps them.
pub struct Coded {
    pub data: Vec<u8>,
    pub key: bool,
}

impl Encoder {
    /// An encoder of `width` by `height` (both even) at `fps`, aiming for `bitrate` bits a second.
    pub fn new(width: usize, height: usize, fps: u32, bitrate: u32) -> Self {
        let source = Picture::new(width, height);
        let (mbw, mbh) = (source.w / 16, source.h / 16);
        let target = f64::from(bitrate) / f64::from(fps.max(1));
        // A first guess from the bits each pixel gets; the rate control moves it from there.
        let per_pixel = target / (width * height) as f64;
        let qp = (24.0 - 6.0 * (per_pixel / 0.16).log2()).clamp(14.0, 42.0);
        Self {
            width,
            height,
            fps: fps.max(1),
            mbw,
            mbh,
            current: source.clone(),
            reference: source.clone(),
            source,
            mbs: vec![Mb::default(); mbw * mbh],
            slice: None,
            frame_num: 0,
            idr_id: 0,
            since_idr: 0,
            qp,
            target_bits: target,
            debt: 0.0,
        }
    }

    /// The smallest level the picture and rate fit in.
    fn level(&self) -> u8 {
        let mbs = (self.mbw * self.mbh) as u32;
        let rate = mbs * self.fps;
        let levels: [(u8, u32, u32); 9] = [
            (30, 1620, 40_500),
            (31, 3600, 108_000),
            (32, 5120, 216_000),
            (40, 8192, 245_760),
            (42, 8704, 522_240),
            (50, 22_080, 589_824),
            (51, 36_864, 983_040),
            (52, 36_864, 2_073_600),
            (62, 139_264, 16_711_680),
        ];
        levels
            .iter()
            .find(|l| mbs <= l.1 && rate <= l.2)
            .map_or(62, |l| l.0)
    }

    pub fn sps(&self) -> Vec<u8> {
        let mut b = Bits::default();
        b.put(66, 8);
        b.put(0xC0, 8);
        b.put(self.level().into(), 8);
        b.ue(0);
        b.ue(4); // frame_num has 8 bits
        b.ue(2); // output order is decoding order
        b.ue(1);
        b.put(0, 1);
        b.ue(self.mbw as u32 - 1);
        b.ue(self.mbh as u32 - 1);
        b.put(0b11, 2);
        let crop = [self.mbw * 16 - self.width, self.mbh * 16 - self.height];
        if crop == [0, 0] {
            b.put(0, 1);
        } else {
            b.put(1, 1);
            b.ue(0);
            b.ue(crop[0] as u32 / 2);
            b.ue(0);
            b.ue(crop[1] as u32 / 2);
        }
        b.put(1, 1); // VUI
        b.put(0, 2);
        b.put(1, 1); // video signal: unspecified format, limited range, BT.709
        b.put(5, 3);
        b.put(0, 1);
        b.put(1, 1);
        b.put(1, 8);
        b.put(1, 8);
        b.put(1, 8);
        b.put(0, 1);
        b.put(1, 1); // timing
        b.put(1, 32);
        b.put(self.fps * 2, 32);
        b.put(1, 1);
        b.put(0, 4); // no HRD, no picture structure, no restrictions
        nal(0x67, &b.finish())
    }

    pub fn pps(&self) -> Vec<u8> {
        let mut b = Bits::default();
        b.ue(0);
        b.ue(0);
        b.put(0, 2);
        b.ue(0);
        b.ue(0);
        b.ue(0);
        b.put(0, 3);
        b.se(0);
        b.se(0);
        b.se(0);
        b.put(0b100, 3); // deblocking control present
        nal(0x68, &b.finish())
    }

    /// Starts the frame in `source`; `key` forces a frame that needs no other.
    pub fn begin(&mut self, key: bool) {
        let idr = key || self.since_idr == 0 || self.since_idr >= self.fps * 2;
        if idr {
            self.frame_num = 0;
            self.idr_id = (self.idr_id + 1) % 16;
            self.since_idr = 0;
        }
        self.since_idr += 1;
        let qp = self.qp.round().clamp(10.0, 44.0) as i32;
        let mut b = Bits::default();
        b.ue(0);
        b.ue(if idr { 7 } else { 5 });
        b.ue(0);
        b.put(self.frame_num & 0xFF, 8);
        if idr {
            b.ue(self.idr_id);
        } else {
            b.put(0, 2); // the default reference count and order
        }
        if idr {
            b.put(0, 2);
        } else {
            b.put(0, 1);
        }
        b.se(qp - 26);
        b.ue(1); // no deblocking
        self.mbs.fill(Mb::default());
        self.slice = Some(Slice {
            bits: b,
            qp,
            idr,
            skipped: 0,
            next: 0,
        });
    }

    /// Encodes up to `count` macroblocks; the finished frame once all are done.
    pub fn step(&mut self, count: usize) -> Option<Coded> {
        let mut slice = self.slice.take()?;
        let all = self.mbw * self.mbh;
        for _ in 0..count {
            if slice.next == all {
                break;
            }
            self.macroblock(&mut slice);
            slice.next += 1;
        }
        if slice.next < all {
            self.slice = Some(slice);
            return None;
        }
        if slice.skipped > 0 {
            slice.bits.ue(slice.skipped);
        }
        let payload = nal(if slice.idr { 0x65 } else { 0x41 }, &slice.bits.finish());
        let mut data = Vec::with_capacity(payload.len() + 4);
        data.extend((payload.len() as u32).to_be_bytes());
        data.extend(payload);
        self.frame_num = (self.frame_num + 1) & 0xFF;
        std::mem::swap(&mut self.current, &mut self.reference);
        self.control(data.len() as f64 * 8.0, slice.idr);
        Some(Coded {
            data,
            key: slice.idr,
        })
    }

    /// Moves the quantizer toward the target rate.
    fn control(&mut self, bits: f64, idr: bool) {
        self.debt += bits - self.target_bits;
        self.debt = self
            .debt
            .clamp(-self.target_bits * 60.0, self.target_bits * 60.0);
        // A key frame is expected to cost several times its share.
        let expected = self.target_bits * if idr { 4.0 } else { 0.9 };
        let now = (bits / expected).max(0.01).log2().clamp(-2.0, 2.0);
        let owed = (self.debt / (self.target_bits * 30.0)).clamp(-1.5, 1.5);
        self.qp = (self.qp + now * 0.6 + owed * 0.5).clamp(12.0, 44.0);
    }

    /// The last finished frame as a decoder sees it.
    #[cfg(test)]
    pub fn decoded(&self) -> &Picture {
        &self.reference
    }

    fn neighbour(&self, x: usize, y: usize, dx: isize, dy: isize) -> Option<&Mb> {
        let nx = x.checked_add_signed(dx).filter(|&n| n < self.mbw)?;
        let ny = y.checked_add_signed(dy)?;
        Some(&self.mbs[ny * self.mbw + nx])
    }

    /// The predicted motion of a 16x16 block, and that of a skipped macroblock.
    fn predict_motion(&self, x: usize, y: usize) -> ([i32; 2], [i32; 2]) {
        let a = self.neighbour(x, y, -1, 0);
        let b = self.neighbour(x, y, 0, -1);
        let c = self
            .neighbour(x, y, 1, -1)
            .or_else(|| self.neighbour(x, y, -1, -1));
        let mv = |m: Option<&Mb>| m.filter(|m| m.inter).map(|m| m.mv);
        let (ma, mb, mc) = (mv(a), mv(b), mv(c));
        let predicted = if b.is_none() && c.is_none() && a.is_some() {
            ma.unwrap_or_default()
        } else {
            match (ma, mb, mc) {
                (Some(m), None, None) | (None, Some(m), None) | (None, None, Some(m)) => m,
                _ => {
                    let (a, b, c) = (
                        ma.unwrap_or_default(),
                        mb.unwrap_or_default(),
                        mc.unwrap_or_default(),
                    );
                    let mid = |i: usize| a[i].min(b[i]).max(a[i].max(b[i]).min(c[i]));
                    [mid(0), mid(1)]
                }
            }
        };
        let still = a.is_none() || b.is_none() || ma == Some([0, 0]) || mb == Some([0, 0]);
        (predicted, if still { [0, 0] } else { predicted })
    }

    fn sad(&self, x: usize, y: usize, mv: [i32; 2], limit: u32) -> u32 {
        let (px, py) = (x as i32 * 16 + mv[0], y as i32 * 16 + mv[1]);
        let (w, h) = (self.source.w, self.source.h);
        let inside = px >= 0 && py >= 0 && px + 16 <= w as i32 && py + 16 <= h as i32;
        let mut sum = 0u32;
        // Every other row is enough to compare motions.
        for r in (0..16).step_by(2) {
            let s = (y * 16 + r) * w + x * 16;
            let src = &self.source.y[s..s + 16];
            if inside {
                let at = (py as usize + r) * w + px as usize;
                let old = &self.reference.y[at..at + 16];
                for i in 0..16 {
                    sum += u32::from(src[i].abs_diff(old[i]));
                }
            } else {
                let ry = (py + r as i32).clamp(0, h as i32 - 1) as usize * w;
                for (i, s) in src.iter().enumerate() {
                    let rx = (px + i as i32).clamp(0, w as i32 - 1) as usize;
                    sum += u32::from(s.abs_diff(self.reference.y[ry + rx]));
                }
            }
            if sum >= limit {
                return u32::MAX;
            }
        }
        sum * 2
    }

    /// The best whole-pixel motion found from the neighbours' ones, and its difference.
    fn search(&self, x: usize, y: usize, starts: &[[i32; 2]]) -> ([i32; 2], u32) {
        const RANGE: i32 = 64;
        let mut best = ([0, 0], self.sad(x, y, [0, 0], u32::MAX));
        let visit = |mv: [i32; 2], best: &mut ([i32; 2], u32)| {
            if mv[0].abs() > RANGE || mv[1].abs() > RANGE || mv == best.0 {
                return false;
            }
            let sad = self.sad(x, y, mv, best.1.div_ceil(2));
            let better = sad < best.1;
            if better {
                *best = (mv, sad);
            }
            better
        };
        for &mv in starts {
            visit(mv, &mut best);
        }
        for step in [8, 4, 2, 1] {
            for _ in 0..if step == 1 { 4 } else { 3 } {
                if best.1 < 256 {
                    return best;
                }
                let at = best.0;
                let mut moved = false;
                for d in [[step, 0], [-step, 0], [0, step], [0, -step]] {
                    moved |= visit([at[0] + d[0], at[1] + d[1]], &mut best);
                }
                if !moved {
                    break;
                }
            }
        }
        best
    }

    /// The prediction of macroblock (`x`, `y`) moved by whole pixels `mv`, into `current`.
    fn compensate(&mut self, x: usize, y: usize, mv: [i32; 2]) {
        let (w, h) = (self.source.w as i32, self.source.h as i32);
        let (px, py) = (x as i32 * 16 + mv[0], y as i32 * 16 + mv[1]);
        for r in 0..16 {
            let sy = (py + r).clamp(0, h - 1) * w;
            let to = (y * 16 + r as usize) * w as usize + x * 16;
            if px >= 0 && px + 16 <= w {
                let at = (sy + px) as usize;
                self.current.y[to..to + 16].copy_from_slice(&self.reference.y[at..at + 16]);
            } else {
                for i in 0..16 {
                    let sx = (px + i).clamp(0, w - 1);
                    self.current.y[to + i as usize] = self.reference.y[(sy + sx) as usize];
                }
            }
        }
        // Whole luma pixels are whole or half chroma ones.
        let (cw, ch) = (w / 2, h / 2);
        let (cx, cy) = (x as i32 * 8 + (mv[0] >> 1), y as i32 * 8 + (mv[1] >> 1));
        let (fx, fy) = ((mv[0] & 1) * 4, (mv[1] & 1) * 4);
        for (old, new) in [
            (&self.reference.u, &mut self.current.u),
            (&self.reference.v, &mut self.current.v),
        ] {
            let at = |x: i32, y: i32| {
                i32::from(old[(y.clamp(0, ch - 1) * cw + x.clamp(0, cw - 1)) as usize])
            };
            for r in 0..8 {
                for i in 0..8 {
                    let (sx, sy) = (cx + i, cy + r);
                    let value = if fx | fy == 0 {
                        at(sx, sy)
                    } else {
                        ((8 - fx) * (8 - fy) * at(sx, sy)
                            + fx * (8 - fy) * at(sx + 1, sy)
                            + (8 - fx) * fy * at(sx, sy + 1)
                            + fx * fy * at(sx + 1, sy + 1)
                            + 32)
                            >> 6
                    };
                    new[(y * 8 + r as usize) * cw as usize + x * 8 + i as usize] = value as u8;
                }
            }
        }
    }

    /// Predicts the luma from the coded neighbours into `current`; the mode and its difference.
    fn intra_luma(&mut self, x: usize, y: usize) -> (u32, u32) {
        let w = self.source.w;
        let at = y * 16 * w + x * 16;
        let top: Option<[u8; 16]> =
            (y > 0).then(|| std::array::from_fn(|i| self.current.y[at - w + i]));
        let left: Option<[u8; 16]> =
            (x > 0).then(|| std::array::from_fn(|i| self.current.y[at + i * w - 1]));
        let sum = |s: &[u8; 16]| s.iter().map(|&v| u32::from(v)).sum::<u32>();
        let dc = match (&top, &left) {
            (Some(t), Some(l)) => (sum(t) + sum(l) + 16) >> 5,
            (Some(s), None) | (None, Some(s)) => (sum(s) + 8) >> 4,
            _ => 128,
        } as u8;
        let mut cost = [0u32, 0, 0];
        for r in 0..16 {
            let src = &self.source.y[at + r * w..at + r * w + 16];
            for i in 0..16 {
                cost[2] += u32::from(src[i].abs_diff(dc));
                if let Some(t) = &top {
                    cost[0] += u32::from(src[i].abs_diff(t[i]));
                }
                if let Some(l) = &left {
                    cost[1] += u32::from(src[i].abs_diff(l[r]));
                }
            }
        }
        let mut mode = 2;
        if top.is_some() && cost[0] < cost[mode] {
            mode = 0;
        }
        if left.is_some() && cost[1] < cost[mode] {
            mode = 1;
        }
        for r in 0..16 {
            let row = &mut self.current.y[at + r * w..at + r * w + 16];
            match (mode, &top, &left) {
                (0, Some(t), _) => row.copy_from_slice(t),
                (1, _, Some(l)) => row.fill(l[r]),
                _ => row.fill(dc),
            }
        }
        (mode as u32, cost[mode])
    }

    /// Predicts both chroma planes by the DC mode, into `current`.
    fn intra_chroma(&mut self, x: usize, y: usize) {
        let w = self.source.w / 2;
        let at = y * 8 * w + x * 8;
        for plane in [&mut self.current.u, &mut self.current.v] {
            for (bx, by) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let top = (y > 0).then(|| {
                    (0..4)
                        .map(|i| u32::from(plane[at - w + bx * 4 + i]))
                        .sum::<u32>()
                });
                let left = (x > 0).then(|| {
                    (0..4)
                        .map(|i| u32::from(plane[at + (by * 4 + i) * w - 1]))
                        .sum::<u32>()
                });
                // The off-diagonal blocks take the edge they touch when there is one.
                let value = match (bx, by) {
                    (1, 0) => top.or(left).map_or(128, |s| (s + 2) >> 2),
                    (0, 1) => left.or(top).map_or(128, |s| (s + 2) >> 2),
                    _ => match (top, left) {
                        (Some(t), Some(l)) => (t + l + 4) >> 3,
                        (Some(s), None) | (None, Some(s)) => (s + 2) >> 2,
                        _ => 128,
                    },
                };
                for r in 0..4 {
                    let to = at + (by * 4 + r) * w + bx * 4;
                    plane[to..to + 4].fill(value as u8);
                }
            }
        }
    }

    fn macroblock(&mut self, slice: &mut Slice) {
        let (x, y) = (slice.next % self.mbw, slice.next / self.mbw);
        let mut mb = Mb::default();
        let mut predicted = [0; 2];
        let mut skip = [0; 2];
        if !slice.idr {
            // Vectors are kept in quarter pixels, and searched in whole ones.
            (predicted, skip) = self.predict_motion(x, y);
            let whole = |mv: [i32; 2]| [mv[0] / 4, mv[1] / 4];
            let above = self.neighbour(x, y, 0, -1).map_or([0, 0], |m| m.mv);
            let (mv, sad) = self.search(x, y, &[whole(predicted), whole(skip), whole(above)]);
            let (_, intra) = self.intra_luma(x, y);
            if sad <= intra + 512 {
                mb.inter = true;
                mb.mv = [mv[0] * 4, mv[1] * 4];
                self.compensate(x, y, mv);
            }
        }
        let mut mode = 0;
        if !mb.inter {
            mode = self.intra_luma(x, y).0;
            self.intra_chroma(x, y);
        }

        let w = self.source.w;
        let at = y * 16 * w + x * 16;
        let quant = Quant::new(slice.qp, !mb.inter);
        let mut luma = [[0i32; 16]; 16];
        let mut dc = [0i32; 16];
        let mut coded = [false; 16];
        for (i, &(bx, by)) in BLOCK_XY.iter().enumerate() {
            let from = at + by * 4 * w + bx * 4;
            difference(&self.source.y, &self.current.y, from, w, &mut luma[i]);
            forward(&mut luma[i]);
            if mb.inter {
                coded[i] = quant.block(&mut luma[i], 0);
            } else {
                dc[by * 4 + bx] = luma[i][0];
                luma[i][0] = 0;
                coded[i] = quant.block(&mut luma[i], 1);
            }
        }
        let mut cbp = 0u32;
        for part in 0..4 {
            if coded[part * 4..part * 4 + 4].contains(&true) {
                cbp |= 1 << part;
            }
        }
        if !mb.inter {
            hadamard(&mut dc);
            for c in &mut dc {
                // The halving belongs to the transform.
                *c = quant.dc(*c >> 1);
            }
            if cbp != 0 {
                cbp = 15;
            }
        }

        let cquant = Quant::new(chroma_qp(slice.qp), !mb.inter);
        let (cw, cat) = (w / 2, y * 8 * (w / 2) + x * 8);
        let mut chroma = [[[0i32; 16]; 4]; 2];
        let mut cdc = [[0i32; 4]; 2];
        let mut chroma_cbp = 0u32;
        for p in 0..2 {
            let (src, new) = match p {
                0 => (&self.source.u, &self.current.u),
                _ => (&self.source.v, &self.current.v),
            };
            for i in 0..4 {
                let from = cat + (i / 2) * 4 * cw + (i % 2) * 4;
                let b = &mut chroma[p][i];
                difference(src, new, from, cw, b);
                forward(b);
                cdc[p][i] = b[0];
                b[0] = 0;
                if cquant.block(b, 1) {
                    chroma_cbp = 2;
                }
            }
            cdc[p] = hadamard2(cdc[p]).map(|c| cquant.dc(c));
            if chroma_cbp == 0 && cdc[p] != [0; 4] {
                chroma_cbp = 1;
            }
        }
        let cbp = cbp | chroma_cbp << 4;

        if mb.inter && cbp == 0 && mb.mv == skip {
            slice.skipped += 1;
            self.mbs[slice.next] = mb;
            return;
        }
        let bits = &mut slice.bits;
        if !slice.idr {
            bits.ue(slice.skipped);
            slice.skipped = 0;
        }
        if mb.inter {
            bits.ue(0);
            bits.se(mb.mv[0] - predicted[0]);
            bits.se(mb.mv[1] - predicted[1]);
            let code = INTER_CBP.iter().position(|&c| u32::from(c) == cbp);
            bits.ue(code.unwrap_or(0) as u32);
            if cbp != 0 {
                bits.se(0);
            }
        } else {
            let kind = 1 + mode + 4 * chroma_cbp + if cbp & 15 != 0 { 12 } else { 0 };
            bits.ue(kind + if slice.idr { 0 } else { 5 });
            bits.ue(0); // chroma by its DC
            bits.se(0);
        }

        // Luma.
        let left = x.checked_sub(1).map(|_| self.mbs[slice.next - 1].luma);
        let above = y.checked_sub(1).map(|_| self.mbs[slice.next - self.mbw].luma);
        let class = |own: &[u8; 16], bx: usize, by: usize| {
            let a = if bx > 0 {
                Some(own[by * 4 + bx - 1])
            } else {
                left.map(|l| l[by * 4 + 3])
            };
            let b = if by > 0 {
                Some(own[by * 4 - 4 + bx])
            } else {
                above.map(|t| t[12 + bx])
            };
            class_of(a, b)
        };
        if !mb.inter {
            let scan: [i32; 16] = ZIGZAG.map(|z| dc[z]);
            residual(bits, &scan, class(&mb.luma, 0, 0));
        }
        for (i, &(bx, by)) in BLOCK_XY.iter().enumerate() {
            if cbp >> (i / 4) & 1 == 0 {
                continue;
            }
            let scan: [i32; 16] = ZIGZAG.map(|z| luma[i][z]);
            let c = class(&mb.luma, bx, by);
            mb.luma[by * 4 + bx] = residual(bits, &scan[usize::from(!mb.inter)..], c);
        }
        // Chroma.
        if chroma_cbp > 0 {
            for c in &cdc {
                residual(bits, c, 4);
            }
        }
        if chroma_cbp == 2 {
            let left = x.checked_sub(1).map(|_| self.mbs[slice.next - 1].chroma);
            let above = y
                .checked_sub(1)
                .map(|_| self.mbs[slice.next - self.mbw].chroma);
            for p in 0..2 {
                for i in 0..4 {
                    let o = p * 4;
                    let a = if i % 2 == 1 {
                        Some(mb.chroma[o + i - 1])
                    } else {
                        left.map(|l| l[o + i + 1])
                    };
                    let b = if i >= 2 {
                        Some(mb.chroma[o + i - 2])
                    } else {
                        above.map(|t| t[o + i + 2])
                    };
                    let scan: [i32; 16] = ZIGZAG.map(|z| chroma[p][i][z]);
                    mb.chroma[o + i] = residual(bits, &scan[1..], class_of(a, b));
                }
            }
        }
        self.mbs[slice.next] = mb;

        // What the decoder will see.
        if !mb.inter {
            hadamard(&mut dc);
            let (scale, q) = (quant.dc_scale(), quant.qp / 6);
            for c in &mut dc {
                *c = if q >= 6 {
                    (*c * scale) << (q - 6)
                } else {
                    (*c * scale + (1 << (5 - q))) >> (6 - q)
                };
            }
        }
        for (i, &(bx, by)) in BLOCK_XY.iter().enumerate() {
            let b = &mut luma[i];
            if cbp >> (i / 4) & 1 == 0 {
                *b = [0; 16];
            }
            quant.scale(b, usize::from(!mb.inter));
            if !mb.inter {
                b[0] = dc[by * 4 + bx];
            }
            if *b != [0; 16] {
                inverse(b);
                add(&mut self.current.y, at + by * 4 * w + bx * 4, w, b);
            }
        }
        for p in 0..2 {
            let scaled = hadamard2(cdc[p])
                .map(|c| ((c * cquant.dc_scale()) << (cquant.qp / 6)) >> 5);
            let plane = match p {
                0 => &mut self.current.u,
                _ => &mut self.current.v,
            };
            for i in 0..4 {
                let b = &mut chroma[p][i];
                if chroma_cbp < 2 {
                    *b = [0; 16];
                }
                cquant.scale(b, 1);
                b[0] = if chroma_cbp > 0 { scaled[i] } else { 0 };
                if *b != [0; 16] {
                    inverse(b);
                    add(plane, cat + (i / 2) * 4 * cw + (i % 2) * 4, cw, b);
                }
            }
        }
    }
}

fn class_of(a: Option<u8>, b: Option<u8>) -> usize {
    let n = match (a, b) {
        (Some(a), Some(b)) => (a + b).div_ceil(2),
        (Some(n), None) | (None, Some(n)) => n,
        _ => 0,
    };
    match n {
        0..2 => 0,
        2..4 => 1,
        4..8 => 2,
        _ => 3,
    }
}

fn hadamard2(c: [i32; 4]) -> [i32; 4] {
    let (s0, d0, s1, d1) = (c[0] + c[1], c[0] - c[1], c[2] + c[3], c[2] - c[3]);
    [s0 + s1, d0 + d1, s0 - s1, d0 - d1]
}

fn difference(src: &[u8], prediction: &[u8], at: usize, stride: usize, out: &mut Block) {
    for r in 0..4 {
        for i in 0..4 {
            let p = at + r * stride + i;
            out[r * 4 + i] = i32::from(src[p]) - i32::from(prediction[p]);
        }
    }
}

fn add(plane: &mut [u8], at: usize, stride: usize, b: &Block) {
    for r in 0..4 {
        for i in 0..4 {
            let p = &mut plane[at + r * stride + i];
            *p = (i32::from(*p) + b[r * 4 + i]).clamp(0, 255) as u8;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::process::{Command, Stdio};

    /// A moving, noisy scene that takes every path of the encoder.
    fn scene(w: usize, h: usize, t: usize) -> Vec<u8> {
        let mut rgb = vec![0; w * h * 3];
        let mut seed = 7u32 + t as u32 * 13;
        for y in 0..h {
            for x in 0..w {
                let (sx, sy) = (x + t * 3, y + t);
                let tile = ((sx / 12) * 7 + (sy / 9) * 13) % 23 * 11;
                seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
                let noise = if x > w / 2 && y > h / 2 { (seed >> 16) % 90 } else { 0 } as usize;
                let flat = y < h / 4;
                let p = &mut rgb[(y * w + x) * 3..][..3];
                p[0] = if flat { 120 } else { (tile + noise).min(255) as u8 };
                p[1] = if flat { 170 } else { ((sx * 2) % 256) as u8 };
                p[2] = if flat { 250 } else { ((sy * 3 + noise) % 256) as u8 };
            }
        }
        rgb
    }

    fn decode_and_compare(w: usize, h: usize, bitrate: u32) {
        let mut e = Encoder::new(w, h, 30, bitrate);
        let mut stream = Vec::new();
        for n in [e.sps(), e.pps()] {
            stream.extend([0, 0, 0, 1]);
            stream.extend(n);
        }
        let mut expected: Vec<u8> = Vec::new();
        for t in 0..70 {
            let rgb = scene(w, h, if t > 30 && t < 40 { 30 } else { t });
            for row in (0..e.source.h).step_by(2) {
                e.source.load_rows(&rgb, w, h, row);
            }
            e.begin(false);
            let coded = loop {
                if let Some(c) = e.step(37) {
                    break c;
                }
            };
            stream.extend([0, 0, 0, 1]);
            stream.extend(&coded.data[4..]);
            let p = e.decoded();
            for r in 0..h {
                expected.extend(&p.y[r * p.w..r * p.w + w]);
            }
            for plane in [&p.u, &p.v] {
                for r in 0..h / 2 {
                    expected.extend(&plane[r * p.w / 2..r * p.w / 2 + w / 2]);
                }
            }
        }
        let args = "-v error -f h264 -i - -f rawvideo -pix_fmt yuv420p -fps_mode passthrough -";
        let mut child = Command::new("ffmpeg")
            .args(args.split(' '))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("the tests need ffmpeg to check the encoder against");
        let mut stdin = child.stdin.take().unwrap();
        let feed = std::thread::spawn(move || stdin.write_all(&stream));
        let out = child.wait_with_output().unwrap();
        let _ = feed.join().unwrap();
        let errors = String::from_utf8_lossy(&out.stderr);
        assert!(errors.is_empty(), "{errors}");
        assert_eq!(out.stdout.len(), expected.len());
        let wrong = out.stdout.iter().zip(&expected).position(|(a, b)| a != b);
        let frame = w * h * 3 / 2;
        assert_eq!(wrong.map(|p| (p / frame, p % frame)), None, "{w}x{h} {bitrate}");
    }

    /// FFmpeg must decode exactly the picture the encoder predicts the next frame from.
    #[test]
    fn a_real_decoder_agrees_bit_for_bit() {
        decode_and_compare(320, 180, 300_000);
        decode_and_compare(320, 176, 4_000_000);
        decode_and_compare(242, 130, 60_000_000);
    }

    #[test]
    fn the_rate_control_nears_its_target() {
        let mut e = Encoder::new(640, 360, 30, 3_000_000);
        let mut bytes = 0;
        for t in 0..90 {
            let rgb = scene(640, 360, t);
            for row in (0..e.source.h).step_by(2) {
                e.source.load_rows(&rgb, 640, 360, row);
            }
            e.begin(false);
            bytes += e.step(usize::MAX).unwrap().data.len();
        }
        let rate = bytes as f64 * 8.0 / 3.0;
        assert!((1_000_000.0..6_000_000.0).contains(&rate), "{rate}");
    }
}
