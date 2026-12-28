//! Writes finished MP4 files: one H.264 track, the index in front so players start at once, and
//! the spherical metadata 360° players look for.

use super::h264::Coded;

/// Frames gathered for one MP4 file.
#[derive(Default)]
pub struct Mp4 {
    data: Vec<u8>,
    sizes: Vec<u32>,
    keys: Vec<u32>,
}

/// How a 360° video's picture is laid out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spherical {
    Mono,
    /// The left eye over the right one.
    TopBottom,
}

pub struct Track<'a> {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub sps: &'a [u8],
    pub pps: &'a [u8],
    pub spherical: Option<Spherical>,
}

struct Boxes(Vec<u8>);

impl Boxes {
    fn u8(&mut self, v: &[u8]) {
        self.0.extend(v);
    }
    fn u16(&mut self, v: &[u16]) {
        self.0.extend(v.iter().flat_map(|v| v.to_be_bytes()));
    }
    fn u32(&mut self, v: &[u32]) {
        self.0.extend(v.iter().flat_map(|v| v.to_be_bytes()));
    }
    fn nest(&mut self, name: &[u8; 4], body: impl FnOnce(&mut Self)) {
        let at = self.0.len();
        self.u32(&[0]);
        self.u8(name);
        body(self);
        let size = (self.0.len() - at) as u32;
        self.0[at..at + 4].copy_from_slice(&size.to_be_bytes());
    }
    fn matrix(&mut self) {
        self.u32(&[0x10000, 0, 0, 0, 0x10000, 0, 0, 0, 0x4000_0000]);
    }
}

impl Mp4 {
    pub fn push(&mut self, frame: &Coded) {
        self.sizes.push(frame.data.len() as u32);
        if frame.key {
            self.keys.push(self.sizes.len() as u32);
        }
        self.data.extend(&frame.data);
    }

    pub fn len(&self) -> usize {
        self.data.len()
    }

    pub fn is_empty(&self) -> bool {
        self.sizes.is_empty()
    }

    /// The whole file.
    pub fn finish(self, track: &Track<'_>) -> Vec<u8> {
        // The index's size doesn't depend on the offset it holds, so it is made twice.
        let head = self.head(track, 0).len();
        let mut out = self.head(track, head as u32 + 8);
        out.extend((self.data.len() as u32 + 8).to_be_bytes());
        out.extend(b"mdat");
        out.extend(self.data);
        out
    }

    fn head(&self, t: &Track<'_>, offset: u32) -> Vec<u8> {
        let count = self.sizes.len() as u32;
        let mut b = Boxes(Vec::new());
        b.nest(b"ftyp", |b| {
            b.u8(b"isom");
            b.u32(&[512]);
            b.u8(b"isomiso2avc1mp41");
        });
        b.nest(b"moov", |b| {
            b.nest(b"mvhd", |b| {
                b.u32(&[0, 0, 0, t.fps, count, 0x10000]);
                b.u16(&[0x100, 0, 0, 0, 0, 0]);
                b.matrix();
                b.u32(&[0, 0, 0, 0, 0, 0, 2]);
            });
            b.nest(b"trak", |b| {
                b.nest(b"tkhd", |b| {
                    b.u32(&[3, 0, 0, 1, 0, count, 0, 0, 0, 0]);
                    b.matrix();
                    b.u32(&[t.width << 16, t.height << 16]);
                });
                b.nest(b"mdia", |b| media(b, t, self, offset));
                if let Some(layout) = t.spherical {
                    spherical(b, layout);
                }
            });
        });
        b.0
    }
}

fn media(b: &mut Boxes, t: &Track<'_>, m: &Mp4, offset: u32) {
    let count = m.sizes.len() as u32;
    b.nest(b"mdhd", |b| {
        b.u32(&[0, 0, 0, t.fps, count]);
        b.u16(&[0x55C4, 0]);
    });
    b.nest(b"hdlr", |b| {
        b.u32(&[0, 0]);
        b.u8(b"vide");
        b.u32(&[0, 0, 0]);
        b.u8(b"VideoHandler\0");
    });
    b.nest(b"minf", |b| {
        b.nest(b"vmhd", |b| b.u32(&[1, 0, 0]));
        b.nest(b"dinf", |b| {
            b.nest(b"dref", |b| {
                b.u32(&[0, 1]);
                b.nest(b"url ", |b| b.u32(&[1]));
            });
        });
        b.nest(b"stbl", |b| {
            b.nest(b"stsd", |b| {
                b.u32(&[0, 1]);
                b.nest(b"avc1", |b| {
                    b.u32(&[0, 1, 0, 0, 0, 0]);
                    b.u16(&[t.width as u16, t.height as u16]);
                    b.u32(&[0x48_0000, 0x48_0000, 0]);
                    b.u16(&[1]);
                    b.u8(&[0; 32]);
                    b.u16(&[24, 0xFFFF]);
                    b.nest(b"avcC", |b| {
                        b.u8(&[1, t.sps[1], t.sps[2], t.sps[3], 0xFF, 0xE1]);
                        b.u16(&[t.sps.len() as u16]);
                        b.u8(t.sps);
                        b.u8(&[1]);
                        b.u16(&[t.pps.len() as u16]);
                        b.u8(t.pps);
                    });
                });
            });
            b.nest(b"stts", |b| b.u32(&[0, 1, count, 1]));
            b.nest(b"stss", |b| {
                b.u32(&[0, m.keys.len() as u32]);
                b.u32(&m.keys);
            });
            b.nest(b"stsc", |b| b.u32(&[0, 1, 1, count, 1]));
            b.nest(b"stsz", |b| {
                b.u32(&[0, 0, count]);
                b.u32(&m.sizes);
            });
            b.nest(b"stco", |b| b.u32(&[0, 1, offset]));
        });
    });
}

/// Google's Spherical Video V1 metadata, as ReplayMod's metadata injector adds it.
fn spherical(b: &mut Boxes, layout: Spherical) {
    const ID: [u8; 16] = [
        0xff, 0xcc, 0x82, 0x63, 0xf8, 0x55, 0x4a, 0x93, 0x88, 0x14, 0x58, 0x7a, 0x02, 0x52, 0x1f,
        0xdd,
    ];
    let stereo = match layout {
        Spherical::Mono => "",
        Spherical::TopBottom => "<GSpherical:StereoMode>top-bottom</GSpherical:StereoMode>",
    };
    let xml = format!(
        "<?xml version=\"1.0\"?><rdf:SphericalVideo \
         xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\" \
         xmlns:GSpherical=\"http://ns.google.com/videos/1.0/spherical/\">\
         <GSpherical:Spherical>true</GSpherical:Spherical>\
         <GSpherical:Stitched>true</GSpherical:Stitched>\
         <GSpherical:StitchingSoftware>GenMC Replay</GSpherical:StitchingSoftware>\
         <GSpherical:ProjectionType>equirectangular</GSpherical:ProjectionType>\
         {stereo}</rdf:SphericalVideo>"
    );
    b.nest(b"uuid", |b| {
        b.u8(&ID);
        b.u8(xml.as_bytes());
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::h264::Encoder;

    #[test]
    fn a_real_reader_finds_every_frame() {
        let (w, h) = (128, 64);
        let mut e = Encoder::new(w, h, 25, 500_000);
        let mut mp4 = Mp4::default();
        for t in 0..60usize {
            let rgb: Vec<u8> = (0..w * h * 3).map(|i| ((i / 7 + t * 5) % 256) as u8).collect();
            for row in (0..e.source.h).step_by(2) {
                e.source.load_rows(&rgb, w, h, row);
            }
            e.begin(false);
            mp4.push(&e.step(usize::MAX).unwrap());
        }
        let file = mp4.finish(&Track {
            width: w as u32,
            height: h as u32,
            fps: 25,
            sps: &e.sps(),
            pps: &e.pps(),
            spherical: Some(Spherical::Mono),
        });
        let path = std::env::temp_dir().join("genmc-replay-test.mp4");
        std::fs::write(&path, file).unwrap();
        let out = std::process::Command::new("ffprobe")
            .args("-v error -count_frames -show_entries stream=width,height,r_frame_rate,nb_read_frames,color_space -of csv=p=0".split(' '))
            .arg(&path)
            .output()
            .unwrap();
        assert!(out.stderr.is_empty(), "{}", String::from_utf8_lossy(&out.stderr));
        let text = String::from_utf8(out.stdout).unwrap();
        assert!(text.trim().starts_with("128,64,bt709,25/1,60"), "{text}");
    }
}
