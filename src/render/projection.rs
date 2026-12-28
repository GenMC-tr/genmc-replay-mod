//! From the window's pictures to a video frame. The game draws one ordinary perspective picture at
//! a time, so every other projection is put together from several, each looking elsewhere: more
//! pixels than the window has, side by side 3D, cube maps, 360° and stereoscopic 360°.
//!
//! The projections are those of ReplayMod's frame processors (`CubicToBitmapProcessor`,
//! `EquirectangularToBitmapProcessor`, `ODSToBitmapProcessor`, `StereoscopicToBitmapProcessor`).

use super::settings::{Method, Settings};
use glam::{DVec3, Mat3, Vec3};
use std::f32::consts::{FRAC_PI_4, PI, TAU};

/// Half the distance between the eyes, in blocks.
const EYE: f64 = 0.0325;
/// ReplayMod's stereoscopic eye offset.
const STEREO_EYE: f64 = 0.07;
const SECTORS: usize = 8;
/// The most pictures along each side of one frame.
pub const MAX_TILES: usize = 4;

/// A camera in the game's terms, in degrees.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Camera {
    pub position: [f64; 3],
    pub yaw: f32,
    pub pitch: f32,
    pub roll: f32,
    pub fov: f32,
}

/// Turns the camera's axes (right, up, back) into the world's.
pub fn rotation(yaw: f32, pitch: f32, roll: f32) -> Mat3 {
    Mat3::from_rotation_y(PI - yaw.to_radians())
        * Mat3::from_rotation_x(-pitch.to_radians())
        * Mat3::from_rotation_z(-roll.to_radians())
}

/// The yaw and pitch that look along `d`.
pub fn look(d: Vec3) -> (f32, f32) {
    let d = d.normalize_or(Vec3::Z);
    let yaw = (-d.x).atan2(d.z).to_degrees();
    (yaw, -d.y.clamp(-1.0, 1.0).asin().to_degrees())
}

/// One picture taken by the window.
#[derive(Clone)]
pub struct Shot {
    pub width: usize,
    pub height: usize,
    pub rgba: Vec<u8>,
}

/// Which picture each part of a frame comes from.
#[derive(Clone, Copy, Debug)]
enum Layout {
    /// `n` by `n` tiles of the picture, for each eye.
    Flat { n: usize },
    Cube,
    Sphere { width: f32 },
    Ods,
}

/// A frame's pictures to take and how to put them together.
pub struct Plan {
    layout: Layout,
    pub views: Vec<Camera>,
    /// From the frame's camera to each view's.
    turns: Vec<Mat3>,
    base: Mat3,
    /// The tangent of half the frame's angle.
    half: f32,
    width: usize,
    height: usize,
    samples: usize,
}

/// The cube's faces: where each looks (right, up, forward) and its own right and up.
const FACES: [(Vec3, Vec3, Vec3); 6] = [
    (Vec3::NEG_X, Vec3::NEG_Z, Vec3::Y), // left
    (Vec3::NEG_Z, Vec3::X, Vec3::Y),     // front
    (Vec3::X, Vec3::Z, Vec3::Y),         // right
    (Vec3::Z, Vec3::NEG_X, Vec3::Y),     // back
    (Vec3::Y, Vec3::X, Vec3::Z),         // top
    (Vec3::NEG_Y, Vec3::X, Vec3::NEG_Z), // bottom
];

impl Plan {
    /// The pictures a frame of `settings` seen from `camera` needs of a `window` in pixels.
    /// A flat frame takes at most `tiles` by `tiles` of them.
    pub fn new(settings: &Settings, camera: Camera, window: [usize; 2], tiles: usize) -> Self {
        let (width, height) = (settings.width as usize, settings.height as usize);
        let mut c = camera;
        if settings.method.spherical() || settings.method == Method::Cubic {
            if settings.stabilize_yaw {
                c.yaw = 0.0;
            }
            if settings.stabilize_pitch {
                c.pitch = 0.0;
            }
            if settings.stabilize_roll {
                c.roll = 0.0;
            }
        }
        let base = rotation(c.yaw, c.pitch, c.roll);
        let aa = settings.anti_aliasing.clamp(1, 8) as usize;
        let mut plan = Self {
            layout: Layout::Cube,
            views: Vec::new(),
            turns: Vec::new(),
            base,
            half: (c.fov.to_radians() / 2.0).tan(),
            width,
            height,
            samples: aa,
        };
        let aspect = window[0] as f32 / window[1].max(1) as f32;
        match settings.method {
            Method::Default | Method::Stereoscopic => {
                let eyes = if settings.method == Method::Stereoscopic {
                    2
                } else {
                    1
                };
                let shape = (width / eyes) as f32 / height as f32;
                // The rows of the window one picture of this shape can use.
                let rows = window[1] as f32 * (aspect / shape).min(1.0);
                // A window a little smaller is stretched: four times the pictures gain nothing.
                let n = ((height * aa) as f32 / rows - 0.15).ceil() as usize;
                let n = n.clamp(1, tiles);
                if n == 1 {
                    // A window finer than the frame is averaged, not skipped over.
                    plan.samples = aa.max((rows / height as f32).round() as usize).clamp(1, 8);
                }
                plan.layout = Layout::Flat { n };
                for eye in 0..eyes {
                    let side = match (eyes, eye) {
                        (1, _) => 0.0,
                        (_, 0) => -STEREO_EYE,
                        _ => STEREO_EYE,
                    };
                    for tile in 0..n * n {
                        plan.flat_view(c, side, tile % n, tile / n, n, shape, aspect);
                    }
                }
            }
            Method::Cubic | Method::Equirectangular => {
                if settings.method == Method::Equirectangular {
                    let fov = settings.spherical_fov.clamp(30, 360) as f32;
                    plan.layout = Layout::Sphere {
                        width: width as f32 * 360.0 / fov,
                    };
                }
                for (forward, right, up) in FACES {
                    let border = [-1.0, 0.0, 1.0].into_iter().flat_map(|a| {
                        [-1.0, 0.0, 1.0].map(|b| forward + right * a as f32 + up * b as f32)
                    });
                    plan.view(c, 0.0, forward, border, aspect);
                }
            }
            Method::Ods => {
                plan.layout = Layout::Ods;
                for eye in [-EYE, EYE] {
                    for sector in 0..SECTORS {
                        for below in [false, true] {
                            plan.ods_view(c, eye, sector, below, aspect);
                        }
                    }
                }
            }
        }
        plan
    }

    /// Whether a frame is one picture of the window as it is, so its HUD can stay.
    pub fn plain(&self) -> bool {
        self.views.len() == 1
    }

    #[allow(clippy::too_many_arguments)]
    fn flat_view(
        &mut self,
        c: Camera,
        side: f64,
        i: usize,
        j: usize,
        n: usize,
        shape: f32,
        aspect: f32,
    ) {
        let half = (c.fov.to_radians() / 2.0).tan();
        let at = |x: f32, y: f32| Vec3::new(x * half * shape, y * half, -1.0);
        let cell = 2.0 / n as f32;
        let (x0, y1) = (-1.0 + i as f32 * cell, 1.0 - j as f32 * cell);
        let position = DVec3::from_array(c.position) + (self.base * Vec3::X).as_dvec3() * side;
        if n == 1 {
            // The picture's own camera, widened when the window is narrower than the frame.
            let fov = 2.0 * (half * (shape / aspect).max(1.0)).atan().to_degrees();
            self.views.push(Camera {
                position: position.to_array(),
                fov: fov.clamp(1.0, 179.0),
                ..c
            });
            self.turns.push(Mat3::IDENTITY);
            return;
        }
        let forward = at(x0 + cell / 2.0, y1 - cell / 2.0);
        let border = (0..=4).flat_map(|k| {
            let t = k as f32 / 4.0 * cell;
            [
                at(x0 + t, y1),
                at(x0 + t, y1 - cell),
                at(x0, y1 - t),
                at(x0 + cell, y1 - t),
            ]
        });
        self.view(c, side, forward, border, aspect);
    }

    fn ods_view(&mut self, c: Camera, eye: f64, sector: usize, below: bool, aspect: f32) {
        let middle = (sector as f32 + 0.5) / SECTORS as f32 * TAU - PI;
        let half = PI / SECTORS as f32;
        let sign = if below { -1.0 } else { 1.0 };
        let at = |yaw: f32, pitch: f32| {
            Vec3::new(
                yaw.sin() * pitch.cos(),
                sign * pitch.sin(),
                -yaw.cos() * pitch.cos(),
            )
        };
        let border = (0..=6).flat_map(|k| {
            let pitch = k as f32 / 6.0 * PI / 2.0;
            [-1.0, 0.0, 1.0].map(|s| at(middle + s * half, pitch))
        });
        let right = Vec3::new(middle.cos(), 0.0, middle.sin());
        let moved = DVec3::from_array(c.position) + (self.base * right).as_dvec3() * eye;
        let c = Camera {
            position: moved.to_array(),
            ..c
        };
        self.view(c, 0.0, at(middle, FRAC_PI_4), border, aspect);
    }

    /// Adds an upright view along `forward` (in the frame's camera) wide enough for `border`.
    fn view(
        &mut self,
        c: Camera,
        side: f64,
        forward: Vec3,
        border: impl Iterator<Item = Vec3>,
        aspect: f32,
    ) {
        let (yaw, pitch) = look(self.base * forward);
        let turn = rotation(yaw, pitch, 0.0).transpose() * self.base;
        let reach = border.fold(0.05f32, |reach, d| {
            let v = turn * d;
            let z = (-v.z).max(1e-3);
            reach.max(v.y.abs() / z).max(v.x.abs() / z / aspect)
        });
        let position = DVec3::from_array(c.position) + (self.base * Vec3::X).as_dvec3() * side;
        self.views.push(Camera {
            position: position.to_array(),
            yaw,
            pitch,
            roll: 0.0,
            fov: (2.0 * (reach * 1.01).atan().to_degrees()).clamp(1.0, 175.0),
        });
        self.turns.push(turn);
    }

    /// The view and the direction in it that the frame's point (`x`, `y`) shows, in pixels.
    fn ray(&self, x: f32, y: f32) -> Option<(usize, Vec3)> {
        let (w, h) = (self.width as f32, self.height as f32);
        let (view, d) = match self.layout {
            Layout::Flat { n } => {
                let eyes = self.views.len() / (n * n);
                let ew = w / eyes as f32;
                let eye = ((x / ew) as usize).min(eyes - 1);
                let (u, v) = ((x - eye as f32 * ew) / ew, y / h);
                let half = self.half;
                let d = Vec3::new(
                    (u * 2.0 - 1.0) * half * ew / h,
                    (1.0 - v * 2.0) * half,
                    -1.0,
                );
                let tile = |t: f32| ((t * n as f32) as usize).min(n - 1);
                (eye * n * n + tile(v) * n + tile(u), d)
            }
            Layout::Cube => {
                let size = w / 4.0;
                let (i, j) = ((x / size) as usize, (y / size) as usize);
                let face = match (i, j) {
                    (_, 1) => i.min(3),
                    (1, 0) => 4,
                    (1, _) => 5,
                    _ => return None,
                };
                let (forward, right, up) = FACES[face];
                let (a, b) = (x / size - i as f32, y / size - j as f32);
                (face, forward + right * (a * 2.0 - 1.0) + up * (1.0 - b * 2.0))
            }
            Layout::Sphere { width } => {
                let yaw = (x - w / 2.0) / width * TAU;
                let pitch = (h / 2.0 - y) / width * TAU;
                let d = Vec3::new(
                    yaw.sin() * pitch.cos(),
                    pitch.sin(),
                    -yaw.cos() * pitch.cos(),
                );
                let a = d.abs();
                let face = if a.y >= a.x && a.y >= a.z {
                    if d.y > 0.0 { 4 } else { 5 }
                } else if a.x >= a.z {
                    if d.x < 0.0 { 0 } else { 2 }
                } else if d.z < 0.0 {
                    1
                } else {
                    3
                };
                (face, d)
            }
            Layout::Ods => {
                let eye = usize::from(y >= h / 2.0);
                let v = (y - eye as f32 * h / 2.0) / (h / 2.0);
                let (yaw, pitch) = ((x / w - 0.5) * TAU, (0.5 - v) * PI);
                let sector = ((x / w * SECTORS as f32) as usize).min(SECTORS - 1);
                let d = Vec3::new(
                    yaw.sin() * pitch.cos(),
                    pitch.sin(),
                    -yaw.cos() * pitch.cos(),
                );
                let view = eye * SECTORS * 2 + sector * 2 + usize::from(pitch < 0.0);
                (view, d)
            }
        };
        Some((view, self.turns[view] * d))
    }

    /// What an output row costs, in blended samples; a copied pixel costs a fraction of one.
    pub fn row_cost(&self, shots: &[Shot]) -> usize {
        if self.copies(shots) {
            self.width / 3
        } else {
            self.width * self.samples * self.samples
        }
    }

    /// Fills output row `y` of `rgb` from the pictures taken.
    pub fn row(&self, shots: &[Shot], rgb: &mut [u8], y: usize) {
        let out = &mut rgb[y * self.width * 3..(y + 1) * self.width * 3];
        if self.copy_row(shots, out, y) {
            return;
        }
        let scale: Vec<f32> = self
            .views
            .iter()
            .zip(shots)
            .map(|(v, s)| s.height as f32 / 2.0 / (v.fov.to_radians() / 2.0).tan())
            .collect();
        let step = 1.0 / self.samples as f32;
        let weight = 1.0 / (self.samples * self.samples) as f32;
        for (x, out) in out.chunks_exact_mut(3).enumerate() {
            let mut sum = Vec3::ZERO;
            for j in 0..self.samples {
                for i in 0..self.samples {
                    let px = x as f32 + (i as f32 + 0.5) * step;
                    let py = y as f32 + (j as f32 + 0.5) * step;
                    let Some((view, d)) = self.ray(px, py) else {
                        continue;
                    };
                    let shot = &shots[view];
                    let k = scale[view] / (-d.z).max(1e-4);
                    sum += sample(
                        shot,
                        shot.width as f32 / 2.0 + d.x * k,
                        shot.height as f32 / 2.0 - d.y * k,
                    );
                }
            }
            let c = sum * weight + 0.5;
            out.copy_from_slice(&[c.x as u8, c.y as u8, c.z as u8]);
        }
    }

    /// The usual frame, whose pixels are the window's own.
    fn copies(&self, shots: &[Shot]) -> bool {
        self.plain()
            && self.samples == 1
            && shots[0].height == self.height
            && shots[0].width >= self.width
    }

    fn copy_row(&self, shots: &[Shot], out: &mut [u8], y: usize) -> bool {
        if !self.copies(shots) {
            return false;
        }
        let s = &shots[0];
        let from = (y * s.width + (s.width - self.width) / 2) * 4;
        let line = &s.rgba[from..from + self.width * 4];
        for (o, p) in out.chunks_exact_mut(3).zip(line.chunks_exact(4)) {
            o.copy_from_slice(&p[..3]);
        }
        true
    }
}

/// The colour at a point of a picture, blended from the four pixels around it.
fn sample(s: &Shot, x: f32, y: f32) -> Vec3 {
    let (x, y) = (x - 0.5, y - 0.5);
    let (fx, fy) = (x.floor(), y.floor());
    let (tx, ty) = (x - fx, y - fy);
    let cx = |v: f32| (v.max(0.0) as usize).min(s.width - 1);
    let cy = |v: f32| (v.max(0.0) as usize).min(s.height - 1);
    let at = |x: usize, y: usize| {
        let p = &s.rgba[(y * s.width + x) * 4..][..3];
        Vec3::new(p[0].into(), p[1].into(), p[2].into())
    };
    let (x0, x1, y0, y1) = (cx(fx), cx(fx + 1.0), cy(fy), cy(fy + 1.0));
    let top = at(x0, y0).lerp(at(x1, y0), tx);
    let bottom = at(x0, y1).lerp(at(x1, y1), tx);
    top.lerp(bottom, ty)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A world whose colour is the direction looked in.
    fn shoot(c: &Camera, window: [usize; 2]) -> Shot {
        let r = rotation(c.yaw, c.pitch, c.roll);
        let half = (c.fov.to_radians() / 2.0).tan();
        let [w, h] = window;
        let mut rgba = Vec::with_capacity(w * h * 4);
        for y in 0..h {
            for x in 0..w {
                let v = Vec3::new(
                    ((x as f32 + 0.5) / w as f32 * 2.0 - 1.0) * half * w as f32 / h as f32,
                    (1.0 - (y as f32 + 0.5) / h as f32 * 2.0) * half,
                    -1.0,
                );
                let d = (r * v).normalize() * 127.0 + 128.0;
                rgba.extend([d.x as u8, d.y as u8, d.z as u8, 255]);
            }
        }
        Shot {
            width: w,
            height: h,
            rgba,
        }
    }

    fn render(settings: &Settings, c: Camera, window: [usize; 2]) -> (Plan, Vec<u8>) {
        let plan = Plan::new(settings, c, window, MAX_TILES);
        let shots: Vec<Shot> = plan.views.iter().map(|v| shoot(v, window)).collect();
        let mut rgb = vec![0; (settings.width * settings.height * 3) as usize];
        for y in 0..settings.height as usize {
            plan.row(&shots, &mut rgb, y);
        }
        (plan, rgb)
    }

    fn near(rgb: &[u8], s: &Settings, x: usize, y: usize, d: Vec3) {
        let p = &rgb[(y * s.width as usize + x) * 3..][..3];
        let want = d.normalize() * 127.0 + 128.0;
        let got = Vec3::new(p[0].into(), p[1].into(), p[2].into());
        assert!((want - got).abs().max_element() < 5.0, "{x},{y}: {want} {got}");
    }

    const CAMERA: Camera = Camera {
        position: [0.0; 3],
        yaw: 30.0,
        pitch: 20.0,
        roll: 15.0,
        fov: 70.0,
    };

    #[test]
    fn a_frame_finer_than_the_window_matches_one_big_picture() {
        let s = Settings {
            width: 640,
            height: 360,
            ..Settings::default()
        };
        let (plan, rgb) = render(&s, CAMERA, [300, 200]);
        assert!(plan.views.len() > 1);
        let whole = shoot(&CAMERA, [640, 360]);
        for (i, p) in rgb.chunks_exact(3).enumerate() {
            for c in 0..3 {
                assert!(p[c].abs_diff(whole.rgba[i * 4 + c]) < 6, "{i}");
            }
        }
    }

    #[test]
    fn one_picture_covers_any_shape_of_window() {
        let s = Settings {
            width: 160,
            height: 90,
            ..Settings::default()
        };
        for window in [[160, 90], [400, 200], [320, 400]] {
            let (plan, rgb) = render(&s, CAMERA, window);
            assert!(plan.plain());
            let whole = shoot(&CAMERA, [160, 90]);
            for (i, p) in rgb.chunks_exact(3).enumerate() {
                assert!(p[0].abs_diff(whole.rgba[i * 4]) < 6, "{window:?} {i}");
            }
        }
    }

    #[test]
    fn a_360_frame_shows_every_side() {
        let level = Camera {
            yaw: 0.0,
            pitch: 0.0,
            roll: 0.0,
            ..CAMERA
        };
        let s = Settings {
            method: Method::Equirectangular,
            width: 256,
            height: 128,
            ..Settings::default()
        };
        let (plan, rgb) = render(&s, level, [320, 180]);
        assert_eq!(plan.views.len(), 6);
        // Yaw 0 looks along +Z, with -X on the right.
        near(&rgb, &s, 128, 64, Vec3::Z);
        near(&rgb, &s, 192, 64, Vec3::NEG_X);
        near(&rgb, &s, 64, 64, Vec3::X);
        near(&rgb, &s, 0, 64, Vec3::NEG_Z);
        near(&rgb, &s, 10, 0, Vec3::Y);
        near(&rgb, &s, 10, 127, Vec3::NEG_Y);

        let s = Settings {
            method: Method::Ods,
            width: 128,
            height: 128,
            ..Settings::default()
        };
        let (_, rgb) = render(&s, level, [320, 180]);
        for eye in [0, 64] {
            near(&rgb, &s, 64, 32 + eye, Vec3::Z);
            near(&rgb, &s, 96, 32 + eye, Vec3::NEG_X);
            near(&rgb, &s, 5, eye, Vec3::Y);
        }

        let s = Settings {
            method: Method::Cubic,
            width: 256,
            height: 192,
            ..Settings::default()
        };
        let (_, rgb) = render(&s, level, [320, 180]);
        near(&rgb, &s, 96, 96, Vec3::Z);
        near(&rgb, &s, 32, 96, Vec3::X);
        near(&rgb, &s, 160, 96, Vec3::NEG_X);
        near(&rgb, &s, 224, 96, Vec3::NEG_Z);
        near(&rgb, &s, 96, 32, Vec3::Y);
        near(&rgb, &s, 96, 160, Vec3::NEG_Y);
        assert_eq!(rgb[..3], [0, 0, 0]);
    }

    #[test]
    fn stereo_eyes_stand_apart() {
        let s = Settings {
            method: Method::Stereoscopic,
            width: 320,
            height: 90,
            ..Settings::default()
        };
        let plan = Plan::new(&s, CAMERA, [160, 90], MAX_TILES);
        let [a, b] = [0, 1].map(|i| DVec3::from_array(plan.views[i].position));
        assert!(((a - b).length() - 2.0 * STEREO_EYE).abs() < 1e-6);
    }
}
