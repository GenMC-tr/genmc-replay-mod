//! Still images: PNG and OpenEXR frames and the thumbnails, compressed some rows at a time.

use miniz_oxide::deflate::core::CompressorOxide;
use miniz_oxide::deflate::stream::deflate;
use miniz_oxide::{DataFormat, MZFlush};

fn crc32(parts: &[&[u8]]) -> u32 {
    static TABLE: std::sync::LazyLock<[u32; 256]> = std::sync::LazyLock::new(|| {
        std::array::from_fn(|i| {
            (0..8).fold(i as u32, |c, _| {
                if c & 1 == 1 {
                    0xEDB8_8320 ^ (c >> 1)
                } else {
                    c >> 1
                }
            })
        })
    });
    !parts.iter().flat_map(|p| p.iter()).fold(!0, |c, &b| {
        TABLE[((c ^ u32::from(b)) & 0xFF) as usize] ^ (c >> 8)
    })
}

fn chunk(out: &mut Vec<u8>, name: &[u8; 4], data: &[u8]) {
    out.extend((data.len() as u32).to_be_bytes());
    out.extend(name);
    out.extend(data);
    out.extend(crc32(&[name, data]).to_be_bytes());
}

/// An RGB PNG being written.
pub struct Png {
    width: usize,
    height: usize,
    row: usize,
    zip: Box<CompressorOxide>,
    data: Vec<u8>,
}

impl Png {
    pub fn new(width: usize, height: usize) -> Self {
        let mut zip = Box::<CompressorOxide>::default();
        zip.set_format_and_level(DataFormat::Zlib, 1);
        Self {
            width,
            height,
            row: 0,
            zip,
            data: Vec::new(),
        }
    }

    /// Compresses up to `rows` more rows of `rgb`; the finished file after the last one.
    pub fn step(&mut self, rgb: &[u8], rows: usize) -> Option<Vec<u8>> {
        let stride = self.width * 3;
        let mut raw = Vec::with_capacity((stride + 1) * rows.min(self.height));
        let to = (self.row + rows).min(self.height);
        for y in self.row..to {
            // The "up" filter: cheap, and good on rendered pictures.
            let line = &rgb[y * stride..(y + 1) * stride];
            if y == 0 {
                raw.push(0);
                raw.extend(line);
            } else {
                raw.push(2);
                let above = &rgb[(y - 1) * stride..y * stride];
                raw.extend(line.iter().zip(above).map(|(a, b)| a.wrapping_sub(*b)));
            }
        }
        self.row = to;
        let last = to == self.height;
        let flush = if last { MZFlush::Finish } else { MZFlush::None };
        pump(&mut self.zip, &raw, flush, &mut self.data);
        if !last {
            return None;
        }
        let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
        let mut head = Vec::new();
        head.extend((self.width as u32).to_be_bytes());
        head.extend((self.height as u32).to_be_bytes());
        head.extend([8, 2, 0, 0, 0]);
        chunk(&mut out, b"IHDR", &head);
        chunk(&mut out, b"sRGB", &[0]);
        chunk(&mut out, b"IDAT", &self.data);
        chunk(&mut out, b"IEND", &[]);
        Some(out)
    }
}

fn pump(zip: &mut CompressorOxide, mut input: &[u8], flush: MZFlush, out: &mut Vec<u8>) {
    let mut buffer = vec![0; 64 << 10];
    loop {
        let r = deflate(zip, input, &mut buffer, flush);
        out.extend(&buffer[..r.bytes_written]);
        input = &input[r.bytes_consumed..];
        let ended = matches!(r.status, Ok(miniz_oxide::MZStatus::StreamEnd));
        let stuck = r.bytes_consumed == 0 && r.bytes_written == 0;
        if ended || stuck || (flush == MZFlush::None && input.is_empty()) {
            return;
        }
    }
}

/// An OpenEXR frame being written: half-float RGB in ZIP blocks of 16 lines.
pub struct Exr {
    width: usize,
    height: usize,
    row: usize,
    blocks: Vec<Vec<u8>>,
}

/// An sRGB byte as linear light in a half float.
fn half(byte: u8) -> u16 {
    static TABLE: std::sync::LazyLock<[u16; 256]> = std::sync::LazyLock::new(|| {
        std::array::from_fn(|i| {
            let c = i as f32 / 255.0;
            let v = if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            };
            if v < 6.2e-5 {
                return (v * 16_777_216.0).round() as u16;
            }
            let bits = v.to_bits();
            let exponent = (bits >> 23) as i32 - 127 + 15;
            let half = ((exponent as u32) << 10) | ((bits >> 13) & 0x3FF);
            (half + ((bits >> 12) & 1)) as u16
        })
    });
    TABLE[byte as usize]
}

impl Exr {
    pub fn new(width: usize, height: usize) -> Self {
        Self {
            width,
            height,
            row: 0,
            blocks: Vec::new(),
        }
    }

    /// Compresses the next 16 rows; the finished file after the last ones.
    pub fn step(&mut self, rgb: &[u8]) -> Option<Vec<u8>> {
        let to = (self.row + 16).min(self.height);
        let mut raw = Vec::with_capacity(self.width * 6 * 16);
        for y in self.row..to {
            // Channels in alphabetical order: B, G, R.
            for c in [2, 1, 0] {
                for x in 0..self.width {
                    raw.extend(half(rgb[(y * self.width + x) * 3 + c]).to_le_bytes());
                }
            }
        }
        // OpenEXR's predictor: low bytes, then high ones, each as a difference.
        let mut split: Vec<u8> = raw.iter().step_by(2).copied().collect();
        split.extend(raw.iter().skip(1).step_by(2));
        let mut before = split[0];
        for b in split.iter_mut().skip(1) {
            let now = *b;
            *b = now.wrapping_sub(before).wrapping_add(128);
            before = now;
        }
        let zipped = miniz_oxide::deflate::compress_to_vec_zlib(&split, 1);
        let data = if zipped.len() < raw.len() { zipped } else { raw };
        let mut block = (self.row as i32).to_le_bytes().to_vec();
        block.extend((data.len() as i32).to_le_bytes());
        block.extend(data);
        self.blocks.push(block);
        self.row = to;
        (to == self.height).then(|| self.file())
    }

    fn file(&self) -> Vec<u8> {
        let mut out = vec![0x76, 0x2f, 0x31, 0x01, 2, 0, 0, 0];
        let mut attribute = |name: &str, kind: &str, value: &[u8]| {
            out.extend(name.as_bytes());
            out.push(0);
            out.extend(kind.as_bytes());
            out.push(0);
            out.extend((value.len() as i32).to_le_bytes());
            out.extend(value);
        };
        let mut channels = Vec::new();
        for name in [b"B", b"G", b"R"] {
            channels.extend(name);
            channels.push(0);
            for v in [1i32, 0, 1, 1] {
                channels.extend(v.to_le_bytes());
            }
        }
        channels.push(0);
        let window: Vec<u8> = [0, 0, self.width as i32 - 1, self.height as i32 - 1]
            .iter()
            .flat_map(|v| v.to_le_bytes())
            .collect();
        attribute("channels", "chlist", &channels);
        attribute("compression", "compression", &[3]);
        attribute("dataWindow", "box2i", &window);
        attribute("displayWindow", "box2i", &window);
        attribute("lineOrder", "lineOrder", &[0]);
        attribute("pixelAspectRatio", "float", &1f32.to_le_bytes());
        attribute("screenWindowCenter", "v2f", &[0; 8]);
        attribute("screenWindowWidth", "float", &1f32.to_le_bytes());
        out.push(0);
        let mut at = (out.len() + self.blocks.len() * 8) as u64;
        for b in &self.blocks {
            out.extend(at.to_le_bytes());
            at += b.len() as u64;
        }
        for b in &self.blocks {
            out.extend(b);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(w: usize, h: usize) -> Vec<u8> {
        (0..w * h * 3).map(|i| (i * 7 % 251) as u8).collect()
    }

    fn decode(name: &str, file: &[u8]) -> Vec<u8> {
        let path = std::env::temp_dir().join(name);
        std::fs::write(&path, file).unwrap();
        let out = std::process::Command::new("ffmpeg")
            .args(["-v", "error", "-i"])
            .arg(&path)
            .args("-f rawvideo -pix_fmt rgb24 -".split(' '))
            .output()
            .unwrap();
        assert!(out.stderr.is_empty(), "{}", String::from_utf8_lossy(&out.stderr));
        out.stdout
    }

    #[test]
    fn a_png_reads_back() {
        let (w, h) = (200, 91);
        let rgb = picture(w, h);
        let mut png = Png::new(w, h);
        let file = loop {
            if let Some(f) = png.step(&rgb, 13) {
                break f;
            }
        };
        assert_eq!(decode("genmc-replay-test.png", &file), rgb);
    }

    #[test]
    fn an_exr_opens() {
        let (w, h) = (64, 40);
        let rgb = vec![255; w * h * 3];
        let mut exr = Exr::new(w, h);
        let file = loop {
            if let Some(f) = exr.step(&rgb) {
                break f;
            }
        };
        let back = decode("genmc-replay-test.exr", &file);
        assert_eq!(back.len(), w * h * 3);
        assert!(back.iter().all(|&v| v > 250));
    }

    #[test]
    fn halves_are_linear_light() {
        assert_eq!([half(0), half(255)], [0, 0x3C00]);
        assert!(half(128) > half(127));
    }
}
