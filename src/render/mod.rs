//! Rendering a camera path to a video, inside the game and with no other program.
//!
//! A frame at a time: the replay is moved to the frame's moment, the pictures its projection needs
//! are taken from the window, put together, and encoded. Everything heavy is cut into pieces,
//! since one call into a sandboxed mod may only take a short while.

mod cavlc;
pub mod h264;
pub mod image;
pub mod mp4;
pub mod projection;
pub mod settings;

use crate::timeline::{Interpolator, Path, Pose, Timeline};
use h264::Encoder;
use image::{Exr, Png};
use mp4::{Mp4, Spherical, Track};
use projection::{Camera, Plan, Shot};
use serde::{Deserialize, Serialize};
use settings::{Method, Preset, Settings};

/// An MP4 part is closed at the first key frame past this; the game keeps files to 64 MiB.
const PART: usize = 56 << 20;
/// Blended samples, plain pixels and macroblocks handled in one call: well under the time a call
/// may take, which `.github/bench` measures.
const SAMPLES: usize = 220_000;
const PIXELS: usize = 700_000;
const MACROBLOCKS: usize = 1500;

/// A render to do: a camera path with its settings.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Task {
    pub recording: String,
    pub name: String,
    pub timeline: Timeline,
    #[serde(default)]
    pub interpolator: Interpolator,
    pub settings: Settings,
    /// A single picture rather than the path.
    #[serde(default)]
    pub still: bool,
}

impl Task {
    pub fn frames(&self) -> u32 {
        if self.still {
            return 1;
        }
        let ms = u64::from(self.timeline.length());
        (ms * u64::from(self.settings.fps) / 1000 + 1) as u32
    }

    /// The moment of the video frame `frame` shows, in milliseconds.
    pub fn time(&self, frame: u32) -> u32 {
        (u64::from(frame) * 1000 / u64::from(self.settings.fps.max(1))) as u32
    }
}

/// What the job waits for or does next.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Phase {
    /// The replay has to be at this frame's moment.
    Seek,
    /// Frames to let pass before a picture, for the world to catch up.
    Settle(u32),
    /// A picture was asked for.
    Shot,
    Compose(usize),
    Encode,
    Done,
}

/// What a job asks of the game.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    Nothing,
    Seek(u32),
    Picture,
}

/// A file to write into the video's folder.
pub struct File {
    pub name: String,
    pub bytes: Vec<u8>,
}

enum Writer {
    Video {
        encoder: Box<Encoder>,
        part: Mp4,
        parts: Vec<String>,
        rows: usize,
        begun: bool,
    },
    Png(Option<Png>),
    Exr(Option<Exr>),
}

pub struct Job {
    pub task: Task,
    pub frame: u32,
    pub frames: u32,
    pub paused: bool,
    pub started: u64,
    /// Time spent paused, which doesn't count toward the estimate.
    pub idle: u64,
    path: Path,
    tiles: usize,
    phase: Phase,
    /// The frame's camera, once the game has placed it.
    base: Option<Camera>,
    plan: Option<Plan>,
    shots: Vec<Shot>,
    rgb: Vec<u8>,
    writer: Writer,
    waited: u32,
    pub written: u64,
    pub files: Vec<File>,
}

impl Job {
    pub fn new(task: Task, tiles: usize, now: u64) -> Self {
        let s = &task.settings;
        let (w, h) = (s.width as usize, s.height as usize);
        let writer = match s.preset {
            Preset::Png => Writer::Png(None),
            Preset::Exr => Writer::Exr(None),
            _ if task.still => Writer::Png(None),
            _ => Writer::Video {
                encoder: Box::new(Encoder::new(w, h, s.fps, s.bits_per_second())),
                part: Mp4::default(),
                parts: Vec::new(),
                rows: 0,
                begun: false,
            },
        };
        Self {
            path: task.timeline.path(task.interpolator),
            tiles,
            frames: task.frames(),
            frame: 0,
            paused: false,
            started: now,
            idle: 0,
            phase: Phase::Seek,
            base: None,
            plan: None,
            shots: Vec::new(),
            rgb: vec![0; w * h * 3],
            writer,
            waited: 0,
            written: 0,
            files: Vec::new(),
            task,
        }
    }

    /// The camera the path gives this frame.
    pub fn pose(&self) -> Option<Pose> {
        self.path.pose(self.task.time(self.frame))
    }

    /// The moment of the replay this frame shows.
    pub fn replay_time(&self) -> Option<u32> {
        self.path.replay_time(self.task.time(self.frame))
    }

    /// Whether the game's camera is the job's now.
    pub fn filming(&self) -> bool {
        self.phase != Phase::Done
    }

    pub fn done(&self) -> bool {
        self.phase == Phase::Done && self.files.is_empty()
    }

    /// The camera to draw with, given the frame's own (`base`) and the window in pixels.
    pub fn camera(&mut self, base: Camera, window: [u32; 2]) -> Camera {
        let base = *self.base.get_or_insert(base);
        let settings = &self.task.settings;
        let window = window.map(|v| v.max(1) as usize);
        let plan = self
            .plan
            .get_or_insert_with(|| Plan::new(settings, base, window, self.tiles));
        plan.views[self.shots.len().min(plan.views.len() - 1)]
    }

    /// The angle the current picture is taken with, once it is known.
    pub fn fov(&self) -> Option<f32> {
        let views = &self.plan.as_ref().filter(|_| self.filming())?.views;
        Some(views[self.shots.len().min(views.len() - 1)].fov)
    }

    /// Moves the job on; called before each frame. `position` is the replay's clock.
    pub fn step(&mut self, position: u32) -> Ask {
        if self.paused {
            return Ask::Nothing;
        }
        match self.phase {
            Phase::Seek => {
                let target = self.replay_time().unwrap_or(position);
                if position == target {
                    self.base = None;
                    self.plan = None;
                    self.shots.clear();
                    self.waited = 0;
                    // The first frame gives the world time to load around the camera.
                    self.phase = Phase::Settle(if self.frame == 0 { 60 } else { 1 });
                    return Ask::Nothing;
                }
                // Asked again when the game dropped it.
                self.waited += 1;
                if self.waited % 300 == 1 {
                    Ask::Seek(target)
                } else {
                    Ask::Nothing
                }
            }
            Phase::Settle(0) => Ask::Picture,
            Phase::Settle(n) => {
                self.phase = Phase::Settle(n - 1);
                Ask::Nothing
            }
            Phase::Shot | Phase::Done => Ask::Nothing,
            Phase::Compose(_) | Phase::Encode => {
                self.work();
                Ask::Nothing
            }
        }
    }

    /// The picture asked for is coming.
    pub fn picture_queued(&mut self) {
        self.phase = Phase::Shot;
    }

    /// Whether the job is waiting for the picture it asked for.
    pub fn expects_picture(&self) -> bool {
        self.phase == Phase::Shot
    }

    pub fn picture(&mut self, width: u32, height: u32, rgba: Vec<u8>) {
        let (width, height) = (width as usize, height as usize);
        if rgba.len() != width * height * 4 || rgba.is_empty() {
            self.phase = Phase::Settle(1);
            return;
        }
        if let Some(first) = self.shots.first()
            && (first.width, first.height) != (width, height)
        {
            // The window was resized between two pictures of one frame: take them again.
            self.shots.clear();
            self.plan = None;
            self.phase = Phase::Settle(2);
            return;
        }
        self.shots.push(Shot {
            width,
            height,
            rgba,
        });
        let views = self.plan.as_ref().map_or(1, |p| p.views.len());
        self.phase = if self.shots.len() < views {
            Phase::Settle(1)
        } else {
            Phase::Compose(0)
        };
    }

    /// One piece of composing or encoding.
    pub fn work(&mut self) {
        match self.phase {
            Phase::Compose(row) if !self.paused => {
                let height = self.task.settings.height as usize;
                let Some(plan) = &self.plan else {
                    self.phase = Phase::Seek;
                    return;
                };
                let rows = (SAMPLES / plan.row_cost(&self.shots).max(1)).max(1);
                let to = (row + rows).min(height);
                for y in row..to {
                    plan.row(&self.shots, &mut self.rgb, y);
                }
                self.phase = if to < height {
                    Phase::Compose(to)
                } else {
                    self.shots.clear();
                    Phase::Encode
                };
            }
            Phase::Encode if !self.paused => {
                if self.encode() {
                    self.frame += 1;
                    self.waited = 0;
                    self.phase = if self.frame < self.frames {
                        Phase::Seek
                    } else {
                        self.finish();
                        Phase::Done
                    };
                }
            }
            _ => {}
        }
    }

    /// One piece of the frame's encoding; whether the frame is finished.
    fn encode(&mut self) -> bool {
        let s = &self.task.settings;
        let (w, h) = (s.width as usize, s.height as usize);
        match &mut self.writer {
            Writer::Video {
                encoder,
                part,
                parts,
                rows,
                begun,
            } => {
                if *rows < encoder.source.h {
                    let to = (*rows + (PIXELS * 2 / w).max(2) / 2 * 2).min(encoder.source.h);
                    for row in (*rows..to).step_by(2) {
                        encoder.source.load_rows(&self.rgb, w, h, row);
                    }
                    *rows = to;
                    return false;
                }
                if !*begun {
                    let full = part.len() > PART;
                    if full {
                        let part = std::mem::take(part);
                        self.files.push(close(part, parts, encoder, s));
                    }
                    encoder.begin(full);
                    *begun = true;
                }
                let Some(frame) = encoder.step(MACROBLOCKS) else {
                    return false;
                };
                self.written += frame.data.len() as u64;
                part.push(&frame);
                (*rows, *begun) = (0, false);
                true
            }
            Writer::Png(png) => {
                let rows = (PIXELS / 2 / w).max(1);
                let file = png
                    .get_or_insert_with(|| Png::new(w, h))
                    .step(&self.rgb, rows);
                let Some(bytes) = file else {
                    return false;
                };
                *png = None;
                self.written += bytes.len() as u64;
                self.files.push(File {
                    name: format!("{:06}.png", self.frame),
                    bytes,
                });
                true
            }
            Writer::Exr(exr) => {
                let Some(bytes) = exr.get_or_insert_with(|| Exr::new(w, h)).step(&self.rgb) else {
                    return false;
                };
                *exr = None;
                self.written += bytes.len() as u64;
                self.files.push(File {
                    name: format!("{:06}.exr", self.frame),
                    bytes,
                });
                true
            }
        }
    }

    /// Closes what is open, for a finished job or one stopped early: what was made is kept.
    pub fn finish(&mut self) {
        let s = &self.task.settings;
        if let Writer::Video {
            encoder,
            part,
            parts,
            ..
        } = &mut self.writer
        {
            if !part.is_empty() {
                let part = std::mem::take(part);
                self.files.push(close(part, parts, encoder, s));
            }
            if parts.len() > 1 {
                let list: String = parts.iter().map(|p| format!("file '{p}'\n")).collect();
                self.files.push(File {
                    name: "parts.txt".into(),
                    bytes: list.into_bytes(),
                });
            }
        }
        if s.camera_path && !self.task.still {
            let fov = self.base.map_or(70.0, |b| b.fov);
            let aspect = s.width as f32 / s.height as f32;
            let text = self.path.gltf(self.frame.max(1), s.fps, fov, aspect);
            self.files.push(File {
                name: "camera.gltf".into(),
                bytes: text.into_bytes(),
            });
        }
        self.phase = Phase::Done;
    }

    /// Milliseconds spent and left, by the frames made so far.
    pub fn estimate(&self, now: u64) -> (u64, u64) {
        let spent = if self.paused {
            // `idle` is when the pause began, less the pauses before.
            self.idle.saturating_sub(self.started)
        } else {
            now.saturating_sub(self.started + self.idle)
        };
        let left = u64::from(self.frames - self.frame.min(self.frames));
        (spent, spent * left / u64::from(self.frame.max(1)))
    }
}

fn close(part: Mp4, parts: &mut Vec<String>, encoder: &Encoder, s: &Settings) -> File {
    let name = format!("video-{:03}.mp4", parts.len() + 1);
    parts.push(name.clone());
    let spherical = match s.method {
        Method::Equirectangular if s.spherical_metadata => Some(Spherical::Mono),
        Method::Ods if s.spherical_metadata => Some(Spherical::TopBottom),
        _ => None,
    };
    let bytes = part.finish(&Track {
        width: s.width,
        height: s.height,
        fps: s.fps,
        sps: &encoder.sps(),
        pps: &encoder.pps(),
        spherical,
    });
    File { name, bytes }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timeline::PositionKeyframe;

    fn task(settings: Settings) -> Task {
        let mut timeline = Timeline::default();
        for (t, x) in [(0, 0.0), (500, 5.0)] {
            timeline.position.insert(
                t,
                PositionKeyframe {
                    position: [x, 0.0, 0.0],
                    rotation: [0.0; 3],
                    spectate: None,
                    interpolator: None,
                },
            );
            timeline.time.insert(t, 1000 + t);
        }
        Task {
            recording: "r".into(),
            name: "v".into(),
            timeline,
            interpolator: Interpolator::default(),
            settings,
            still: false,
        }
    }

    /// Plays the game's part: seeks at once, draws a frame, answers pictures.
    fn run(task: Task) -> Vec<File> {
        let mut job = Job::new(task, projection::MAX_TILES, 0);
        let mut clock = 0;
        let mut files = Vec::new();
        for _ in 0..100_000 {
            match job.step(clock) {
                Ask::Seek(to) => clock = to,
                Ask::Picture => job.picture_queued(),
                Ask::Nothing => {}
            }
            files.append(&mut job.files);
            if job.done() {
                return files;
            }
            let base = Camera {
                fov: 70.0,
                ..Camera::default()
            };
            job.camera(base, [64, 36]);
            if job.expects_picture() {
                assert_eq!(Some(clock), job.replay_time());
                job.picture(64, 36, vec![(clock % 255) as u8; 64 * 36 * 4]);
            }
        }
        panic!("the job never ended");
    }

    #[test]
    fn a_job_ends_in_a_video() {
        let settings = Settings {
            width: 96,
            height: 54,
            fps: 30,
            camera_path: true,
            ..Settings::default()
        };
        let files = run(task(settings));
        let names: Vec<&str> = files.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, ["video-001.mp4", "camera.gltf"]);
        let path = std::env::temp_dir().join("genmc-replay-job.mp4");
        std::fs::write(&path, &files[0].bytes).unwrap();
        let out = std::process::Command::new("ffprobe")
            .args("-v error -count_frames -show_entries stream=nb_read_frames -of csv=p=0".split(' '))
            .arg(&path)
            .output()
            .unwrap();
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "16");
        assert!(out.stderr.is_empty());
    }

    #[test]
    fn pictures_are_numbered() {
        let settings = Settings {
            width: 32,
            height: 16,
            fps: 10,
            preset: Preset::Png,
            method: Method::Equirectangular,
            ..Settings::default()
        };
        let files = run(task(settings));
        assert_eq!(files.len(), 6);
        assert_eq!(files[5].name, "000005.png");
    }
}
