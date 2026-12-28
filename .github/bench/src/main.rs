//! Renders a few frames of every kind with the mod's own code, and fails when any single call
//! takes longer than a mod may. CI links `src/mod` to the mod's `src`, outside the repository: a
//! mod's folder may hold no other crate when it is packed.
#![allow(dead_code)]

#[path = "mod/render/mod.rs"]
mod render;
#[path = "mod/timeline.rs"]
mod timeline;
mod state {
    pub const MOBILE: bool = false;
}

use render::projection::Camera;
use render::settings::{Method, Preset, Settings};
use render::{Ask, Job, Task};
use std::time::{Duration, Instant};
use timeline::{Interpolator, PositionKeyframe, Timeline};

/// The game allows 100 ms on the player's machine, which may be half as fast as this one.
const LIMIT: Duration = Duration::from_millis(50);

fn run(name: &str, settings: Settings, window: [u32; 2]) -> bool {
    let mut timeline = Timeline::default();
    for (t, x) in [(0, 0.0), (100, 9.0)] {
        let key = PositionKeyframe {
            position: [x, 0.0, 0.0],
            rotation: [x * 5.0, 10.0, 0.0],
            spectate: None,
            interpolator: None,
        };
        timeline.position.insert(t, key);
        timeline.time.insert(t, t);
    }
    let task = Task {
        recording: String::new(),
        name: String::new(),
        timeline,
        interpolator: Interpolator::CubicSpline,
        settings,
        still: false,
    };
    let [w, h] = window;
    let mut worst = (Duration::ZERO, "");
    let mut timed = |what: &'static str, since: Instant| {
        worst = worst.max((since.elapsed(), what));
    };
    let start = Instant::now();
    let mut job = Job::new(task, 4, 0);
    let (mut clock, mut seed) = (0, 1u32);
    while !job.done() {
        let t = Instant::now();
        match job.step(clock) {
            Ask::Seek(to) => clock = to,
            Ask::Picture => job.picture_queued(),
            Ask::Nothing => {}
        }
        timed("step", t);
        let t = Instant::now();
        job.work();
        timed("work", t);
        job.files.clear();
        job.camera(Camera { fov: 70.0, ..Camera::default() }, window);
        if job.expects_picture() {
            // Detailed, half of it noise: worse than the game looks.
            let picture = (0..w * h)
                .flat_map(|i| {
                    seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
                    let noise = if i % w > w / 2 { seed >> 26 } else { 0 };
                    let v = (i % w / 7 * 31 + i / w / 5 * 17 + noise) as u8;
                    [v, v ^ 0x3C, v.wrapping_mul(3), 255]
                })
                .collect();
            let t = Instant::now();
            job.picture(w, h, picture);
            timed("picture", t);
        }
    }
    let ok = worst.0 < LIMIT;
    println!(
        "{name:34} {:4} frames {:6} ms, longest call {:3} ms ({}){}",
        job.frames,
        start.elapsed().as_millis(),
        worst.0.as_millis(),
        worst.1,
        if ok { "" } else { "  TOO LONG" }
    );
    ok
}

fn main() {
    let base = Settings::default();
    let hd = [1920, 1080];
    let uhd = Settings { width: 3840, height: 2160, ..base.clone() };
    let with = |preset| Settings { preset, ..base.clone() };
    let mut ok = true;
    ok &= run("1080p MP4", base.clone(), hd);
    ok &= run("1080p MP4 high", with(Preset::Mp4High), hd);
    ok &= run("1080p MP4 from a 1000p window", base.clone(), [1900, 1000]);
    ok &= run("1080p MP4 from a 720p window", base.clone(), [1280, 720]);
    ok &= run("1080p MP4 4x anti-aliasing", Settings { anti_aliasing: 4, ..base.clone() }, hd);
    ok &= run("1080p PNG", with(Preset::Png), hd);
    ok &= run("1080p EXR", with(Preset::Exr), hd);
    ok &= run("4K MP4", uhd.clone(), hd);
    ok &= run("4K MP4 from a 4K window", uhd.clone(), [3840, 2160]);
    ok &= run("4K EXR", Settings { preset: Preset::Exr, ..uhd.clone() }, hd);
    let method = |method, width, height| Settings { method, width, height, fps: 20, ..base.clone() };
    ok &= run("360 equirectangular 4K", method(Method::Equirectangular, 3840, 1920), hd);
    ok &= run("ODS 2K", method(Method::Ods, 2048, 2048), hd);
    std::process::exit(i32::from(!ok));
}
