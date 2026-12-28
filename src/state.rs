//! What the mod keeps between hooks, and the clicks and keys that change it.

use crate::camera::Flight;
use crate::mail::Mail;
use crate::manage::Stats;
use crate::render::Job;
use crate::render::settings::Settings;
use crate::store::{Library, Project, cuts};
use crate::timeline::{History, Interpolator, Path, Row, Timeline};
use crate::ui::{Item, Rect, inside};
use std::collections::{BTreeMap, BTreeSet};
use mod_api::{HudMode, RecordingInfo, ReplayMarker};

/// How long the keyframe timeline is: ReplayMod's half an hour.
pub const TIMELINE_MS: u32 = 30 * 60 * 1000;
pub const BAR_H: f32 = 54.0;
/// The build for phones and tablets.
pub const MOBILE: bool = cfg!(feature = "mobile");
/// A finger held this long asks for what the right button does.
pub const LONG_PRESS: u64 = 450;

/// What a click, a key or a command does.
#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    // Areas that answer by where they are pressed.
    SpeedBar,
    Timeline,
    Keys,
    Scroll,
    /// A touch control that flies the camera while held: forward, right, up.
    Fly([i8; 3]),
    /// A part of a panel with nothing to press.
    Nothing,
    // The viewer.
    Pick(String),
    Load(String),
    AskRename(String),
    /// Ticks a recording for the buttons that take several.
    Mark(String),
    AskRemove,
    Rename(String),
    Remove(Vec<String>),
    /// Makes new recordings of this one, by the fields.
    Cut(String),
    /// Changes the mod's setting of this number.
    Option(usize),
    AutoRecord,
    PageBy(i32),
    Refresh,
    Folder,
    Record,
    PauseRecording,
    Viewer,
    // Playback.
    PlayPause,
    Speed(f64),
    Seek(u32),
    Marker(Option<String>),
    JumpMarker(usize),
    Thumbnail,
    Light,
    CloseReplay,
    // Camera.
    Grab(bool),
    SpectateAt([f32; 2]),
    Spectate(u32),
    PlayerView,
    FreeCamera,
    ResetRoll,
    // Keyframes.
    AddPosition,
    AddTime,
    AddBoth,
    DeleteSelected,
    Jump(Row, u32),
    PlayPath,
    Sync(bool),
    TogglePath,
    ClearKeys,
    Undo,
    Redo,
    Zoom(f64),
    // Panels.
    Open(Panel),
    Close,
    Hide,
    Focus(usize),
    Save,
    NextInterpolator,
    PresetSave,
    PresetRename(String),
    PresetLoad(String),
    PresetRemove(String),
    PresetCopy(String),
    PresetPaste,
    Visible(String),
    AllVisible(bool),
    Remember,
    // Rendering.
    Set(Option_),
    Render,
    Still,
    Enqueue,
    Dequeue(usize),
    /// Renders one of the queue and stops.
    RenderOne(usize),
    RenderQueue,
    PauseRender,
    CancelRender,
    VideoFolder,
    RemoveVideo(String),
}

/// A render setting changed by a button.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Option_ {
    Method,
    Preset,
    Size(u32, u32),
    Fps(u32),
    NameTags,
    Hud,
    Yaw,
    Pitch,
    Roll,
    Metadata,
    CameraPath,
    Chroma,
    AntiAliasing,
    SphericalFov,
}

/// A page over the replay or the viewer.
#[derive(Clone, Debug, PartialEq)]
pub enum Panel {
    Viewer,
    Rename(String),
    Remove(Vec<String>),
    Cut(String),
    Settings,
    Videos,
    RemoveVideo(String),
    Render,
    Queue,
    Key(Row, u32),
    EditMarker(usize),
    Presets,
    Players,
    Clear,
    Menu,
    CancelRender,
    Rendered(String),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Drag {
    Speed,
    Time,
    Cursor,
    Key(Row, u32),
    Scroll(f32),
    /// A finger on the picture: where it was last.
    Look([f32; 2]),
}

/// Who the camera is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Eye {
    #[default]
    Free,
    /// The recorded player's own view, hand and HUD included.
    Player,
    Entity(u32),
}

/// The camera path being played in the replay.
#[derive(Clone, Debug)]
pub struct Playing {
    pub path: Path,
    pub from: u32,
    pub started: u64,
    pub until: u32,
}

/// An open replay.
pub struct Replay {
    pub id: String,
    pub duration: u32,
    pub position: u32,
    pub speed: f64,
    pub paused: bool,
    pub history: History,
    /// The keyframe timeline's cursor.
    pub cursor: u32,
    pub view_from: f64,
    pub view_span: f64,
    pub selected: Option<(Row, u32)>,
    pub markers: Vec<ReplayMarker>,
    pub selected_marker: Option<usize>,
    pub cuts: Vec<(u32, u32)>,
    pub project: Project,
    /// The replay's saved project could not be read: it is never written over.
    pub unreadable: bool,
    pub unsaved: Option<u64>,
    pub flight: Flight,
    pub eye: Eye,
    /// The camera still has to be put where the player is.
    pub place: bool,
    pub playing: Option<Playing>,
    pub job: Option<Job>,
    pub job_folder: String,
    pub hud_before: HudMode,
    /// Where a seek was asked to and not yet reported.
    pub seeking: Option<u32>,
    pub players: Vec<(u32, String)>,
    /// The path as it was last drawn, kept while the keyframes stay the same.
    pub preview: Option<Preview>,
}

/// The camera path in lines, and what it was made from.
pub struct Preview {
    pub timeline: Timeline,
    pub interpolator: Interpolator,
    pub path: Path,
    pub lines: Vec<Vec<[f64; 3]>>,
}

impl Replay {
    pub fn new(id: String, duration: u32, project: Option<Project>) -> Self {
        let unreadable = project.is_none();
        let project = project.unwrap_or_default();
        Self {
            id,
            duration,
            position: 0,
            speed: 1.0,
            paused: false,
            history: History::new(project.timeline.clone()),
            cursor: 0,
            view_from: 0.0,
            view_span: 60_000.0,
            selected: None,
            markers: Vec::new(),
            selected_marker: None,
            cuts: Vec::new(),
            project,
            unreadable,
            unsaved: None,
            flight: Flight::default(),
            eye: Eye::Free,
            place: true,
            playing: None,
            job: None,
            job_folder: String::new(),
            hud_before: HudMode::AllVisible,
            seeking: None,
            players: Vec::new(),
            preview: None,
        }
    }

    pub fn set_markers(&mut self, markers: Vec<ReplayMarker>) {
        let named: Vec<(u32, &str)> = markers
            .iter()
            .map(|m| (m.time_ms, m.label.as_str()))
            .collect();
        self.cuts = cuts(&named, self.duration);
        self.markers = markers;
        self.selected_marker = None;
    }

    pub fn rendering(&self) -> bool {
        self.job.is_some()
    }

    /// The path as it is drawn over the world.
    pub fn preview(&mut self, interpolator: Interpolator) -> &Preview {
        let now = &self.history.now;
        if self
            .preview
            .as_ref()
            .is_none_or(|p| p.interpolator != interpolator || p.timeline != *now)
        {
            let path = now.path(interpolator);
            self.preview = Some(Preview {
                timeline: now.clone(),
                interpolator,
                lines: path.lines(300),
                path,
            });
        }
        self.preview.as_ref().expect("made above")
    }
}

/// What a session's recording is doing on the mod's behalf.
#[derive(Default)]
pub struct Recorder {
    /// In a world since, and whether a recording was started on its own there.
    pub session: Option<bool>,
    pub id: String,
    pub paused: bool,
    pub finalizing: bool,
    /// As the last tick had it: asked once a tick rather than every frame.
    pub active: bool,
    pub elapsed: u64,
    pub bytes: u64,
    pub markers: Vec<(u32, String)>,
}

/// The mod's settings, as last read.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Options {
    pub auto_record: bool,
    pub record_singleplayer: bool,
    pub record_server: bool,
    pub indicator: bool,
    pub notifications: bool,
    pub ask_name: bool,
    pub stats: bool,
    pub max_minutes: u64,
    pub max_mb: u64,
    pub vanilla_camera: bool,
    pub interpolator: Interpolator,
    pub show_chat: bool,
    pub path_preview: bool,
    pub auto_sync: bool,
    pub show_ips: bool,
    pub skip_cuts: bool,
    /// Flight buttons on the screen, dragging to look, and larger targets.
    pub touch: bool,
    /// Fewer pictures a frame, for devices with little memory.
    pub low_memory: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            auto_record: true,
            record_singleplayer: true,
            record_server: true,
            indicator: true,
            notifications: true,
            ask_name: true,
            stats: false,
            max_minutes: 0,
            max_mb: 0,
            vanilla_camera: false,
            interpolator: Interpolator::CATMULL_ROM,
            show_chat: false,
            path_preview: true,
            auto_sync: true,
            show_ips: true,
            skip_cuts: true,
            touch: MOBILE,
            low_memory: MOBILE,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Field {
    pub label: &'static str,
    pub text: String,
}

#[derive(Default)]
pub struct State {
    pub loaded: bool,
    pub library: Library,
    pub options: Options,
    pub recorder: Recorder,
    pub recordings: Vec<RecordingInfo>,
    pub refresh: bool,
    pub page: usize,
    pub rows: usize,
    pub picked: Option<String>,
    pub marked: BTreeSet<String>,
    pub mail: Mail,
    /// The recording just made, to be named at the title.
    pub ask_name: Option<String>,
    /// Rendered videos: folder, bytes and files.
    pub videos: Vec<(String, u64, usize)>,
    pub stats: Stats,
    /// Recordings whose thumbnail is on the graphics card, or was looked for in vain.
    pub thumbs: BTreeMap<String, bool>,
    pub replay: Option<Replay>,
    pub request: u32,
    /// The player closed the replay's interface to see the picture alone.
    pub hidden: bool,
    pub panel: Option<Panel>,
    pub fields: Vec<Field>,
    pub focus: Option<usize>,
    /// The interpolator of the keyframe being edited.
    pub editing: Option<Interpolator>,
    pub settings: Settings,
    pub items: Vec<Item<Act>>,
    pub size: [f32; 2],
    pub pending: Vec<Act>,
    pub message: Option<(String, u64)>,
    pub drag: Option<Drag>,
    pub click: Option<(u64, Row, u32)>,
    pub looking: bool,
    /// The look mode stays on without a button held.
    pub free_look: bool,
    pub look_from: Option<(u64, f64)>,
    pub motion: Option<[f64; 2]>,
    pub last_frame: Option<u64>,
    /// The game's own camera this frame, before the mod's.
    pub game_view: Option<([f64; 3], f32, f32)>,
    pub fov: f32,
    pub want_thumbnail: bool,
    /// The render queue is being worked through.
    pub queue_running: bool,
    /// The queue stops after the render at hand.
    pub queue_once: bool,
    /// The flight control held down.
    pub flying: [i8; 3],
    /// When and where the left button or a finger went down, and how far it moved since.
    pub touched: Option<(u64, [f32; 2], f32)>,
}

pub fn speed_rect() -> Rect {
    [28.0, 4.0, 90.0, 20.0]
}

pub fn time_rect(size: [f32; 2]) -> Rect {
    [122.0, 4.0, (size[0] - 126.0).max(10.0), 20.0]
}

pub fn keys_rect(size: [f32; 2]) -> Rect {
    [122.0, 28.0, (size[0] - 148.0).max(10.0), 18.0]
}

/// ReplayMod's speed slider: a tenth to normal over the first half, then up to eight.
pub fn speed_at(part: f32) -> f64 {
    let p = f64::from(part.clamp(0.0, 1.0));
    let speed = if p < 0.5 {
        0.1 + p * 2.0 * 0.9
    } else {
        1.0 + (p - 0.5) * 2.0 * 7.0
    };
    if (speed - 1.0).abs() < 0.12 {
        1.0
    } else if speed < 1.0 {
        (speed * 20.0).round() / 20.0
    } else {
        (speed * 4.0).round() / 4.0
    }
}

pub fn part_of(speed: f64) -> f32 {
    let p = if speed < 1.0 {
        (speed - 0.1) / 0.9 / 2.0
    } else {
        0.5 + (speed - 1.0) / 7.0 / 2.0
    };
    p.clamp(0.0, 1.0) as f32
}

impl Replay {
    pub fn key_x(&self, r: Rect, t: u32) -> f32 {
        r[0] + ((f64::from(t) - self.view_from) / self.view_span) as f32 * r[2]
    }

    pub fn key_time(&self, r: Rect, x: f32) -> u32 {
        let t = self.view_from + f64::from((x - r[0]) / r[2]) * self.view_span;
        t.round().clamp(0.0, f64::from(TIMELINE_MS)) as u32
    }

    pub fn replay_x(&self, r: Rect, t: u32) -> f32 {
        r[0] + t as f32 / self.duration.max(1) as f32 * r[2]
    }

    pub fn replay_time(&self, r: Rect, x: f32) -> u32 {
        (((x - r[0]) / r[2]).clamp(0.0, 1.0) * self.duration as f32) as u32
    }

    /// The keyframe drawn at `at`.
    pub fn key_at(&self, r: Rect, at: [f32; 2], reach: f32) -> Option<(Row, u32)> {
        let t = &self.history.now;
        let position = t.position.keys().map(|k| (Row::Position, *k));
        let time = t.time.keys().map(|k| (Row::Time, *k));
        position
            .chain(time)
            .map(|k| {
                let y = r[1] + if k.0 == Row::Position { 5.0 } else { 13.0 };
                let d = (self.key_x(r, k.1) - at[0]).abs();
                (k, d, (y - at[1]).abs())
            })
            .filter(|(_, dx, dy)| *dx <= reach && *dy <= reach)
            .min_by(|a, b| (a.1 + a.2).total_cmp(&(b.1 + b.2)))
            .map(|(k, ..)| k)
    }

    pub fn marker_at(&self, r: Rect, at: [f32; 2], reach: f32) -> Option<usize> {
        self.markers
            .iter()
            .position(|m| (self.replay_x(r, m.time_ms) - at[0]).abs() <= reach * 0.7)
            .filter(|_| at[1] >= r[1] + 10.0)
    }

    pub fn zoom(&mut self, factor: f64) {
        let total = f64::from(TIMELINE_MS);
        let span = (self.view_span * factor).clamp(2000.0, total);
        // The cursor keeps its place when it is in view.
        let c = f64::from(self.cursor);
        let part = ((c - self.view_from) / self.view_span).clamp(0.0, 1.0);
        self.view_span = span;
        self.view_from = (c - part * span).clamp(0.0, total - span);
    }

    /// Keeps the cursor in view while the path plays.
    pub fn follow_cursor(&mut self) {
        let c = f64::from(self.cursor);
        if c < self.view_from || c > self.view_from + self.view_span {
            let most = f64::from(TIMELINE_MS) - self.view_span;
            self.view_from = (c - self.view_span * 0.1).clamp(0.0, most);
        }
    }
}

impl State {
    /// The interface of an open replay is up, with no panel over it.
    pub fn in_replay(&self) -> bool {
        self.replay.is_some() && self.panel.is_none()
    }

    pub fn rendering(&self) -> bool {
        self.replay.as_ref().is_some_and(Replay::rendering)
    }

    pub fn say(&mut self, text: impl Into<String>, now: u64) {
        self.message = Some((text.into(), now));
    }

    pub fn field(&self, i: usize) -> &str {
        self.fields.get(i).map_or("", |f| f.text.as_str())
    }

    pub fn close_panel(&mut self) {
        self.panel = None;
        self.fields.clear();
        self.focus = None;
        self.editing = None;
        self.drag = None;
    }

    /// How near a press has to be to a keyframe.
    pub fn reach(&self) -> f32 {
        if self.options.touch { 9.0 } else { 5.0 }
    }

    /// The left button went down on `act`, at `at`.
    pub fn press(&mut self, act: Act, at: [f32; 2], now: u64) {
        let (size, reach) = (self.size, self.reach());
        if let Act::Fly(way) = act {
            self.flying = way;
            return;
        }
        let Some(replay) = self.replay.as_mut() else {
            self.pending.push(act);
            return;
        };
        match act {
            Act::SpeedBar => {
                self.drag = Some(Drag::Speed);
                self.dragged(at);
            }
            Act::Timeline => {
                let r = time_rect(size);
                if let Some(i) = replay.marker_at(r, at, reach) {
                    let again = self.click.is_some_and(|(t, _, k)| {
                        now.saturating_sub(t) < 350 && k == i as u32 && self.selected_marker(i)
                    });
                    self.click = Some((now, Row::Time, i as u32));
                    if let Some(replay) = self.replay.as_mut() {
                        replay.selected_marker = Some(i);
                        replay.selected = None;
                    }
                    if again {
                        self.pending.push(Act::Open(Panel::EditMarker(i)));
                    }
                } else {
                    replay.selected_marker = None;
                    self.drag = Some(Drag::Time);
                    self.dragged(at);
                }
            }
            Act::Keys => {
                let r = keys_rect(size);
                let found = replay.key_at(r, at, reach);
                replay.selected = found;
                replay.selected_marker = None;
                if let Some((row, t)) = found {
                    let again = self
                        .click
                        .is_some_and(|c| now.saturating_sub(c.0) < 350 && (c.1, c.2) == (row, t));
                    self.click = Some((now, row, t));
                    if again {
                        self.pending.push(Act::Open(Panel::Key(row, t)));
                    } else {
                        self.drag = Some(Drag::Key(row, t));
                    }
                } else {
                    self.drag = Some(Drag::Cursor);
                    self.dragged(at);
                }
            }
            Act::Scroll => {
                let x = replay.view_from / f64::from(TIMELINE_MS) * f64::from(keys_rect(size)[2]);
                self.drag = Some(Drag::Scroll(at[0] - x as f32));
            }
            act => self.pending.push(act),
        }
    }

    fn selected_marker(&self, i: usize) -> bool {
        self.replay
            .as_ref()
            .is_some_and(|r| r.selected_marker == Some(i))
    }

    /// The pointer moved with the left button held; whether something follows it.
    pub fn dragged(&mut self, at: [f32; 2]) -> bool {
        let size = self.size;
        if let Some((_, from, moved)) = &mut self.touched {
            *moved = moved.max((at[0] - from[0]).hypot(at[1] - from[1]));
        }
        let (Some(drag), Some(replay)) = (self.drag, self.replay.as_mut()) else {
            return false;
        };
        match drag {
            Drag::Speed => {
                let r = speed_rect();
                let speed = speed_at((at[0] - r[0] - 4.0) / (r[2] - 8.0));
                if speed != replay.speed {
                    replay.speed = speed;
                    self.pending.push(Act::Speed(speed));
                }
            }
            Drag::Time => replay.position = replay.replay_time(time_rect(size), at[0]),
            Drag::Cursor => replay.cursor = replay.key_time(keys_rect(size), at[0]),
            Drag::Key(row, t) => {
                let to = replay.key_time(keys_rect(size), at[0]);
                if replay.history.now.move_keyframe(row, t, to) {
                    self.drag = Some(Drag::Key(row, to));
                    replay.selected = Some((row, to));
                    self.click = None;
                }
            }
            Drag::Look(last) => {
                // The picture follows the finger.
                let d = [last[0] - at[0], last[1] - at[1]].map(|v| f64::from(v) * 0.35);
                if replay.eye == Eye::Free {
                    replay.flight.turn(d[0], d[1]);
                }
                self.drag = Some(Drag::Look(at));
            }
            Drag::Scroll(grip) => {
                let total = f64::from(TIMELINE_MS);
                let from = f64::from((at[0] - grip) / keys_rect(size)[2]) * total;
                replay.view_from = from.clamp(0.0, total - replay.view_span);
            }
        }
        true
    }

    /// The left button went up. `before` is the timeline as it was when a drag began.
    pub fn released(&mut self, now: u64) {
        let drag = self.drag.take();
        self.flying = [0; 3];
        let touched = self.touched.take().filter(|t| t.2 < 5.0);
        let held = touched.is_some_and(|t| now.saturating_sub(t.0) >= LONG_PRESS);
        let Some(replay) = self.replay.as_mut() else {
            return;
        };
        match drag {
            Some(Drag::Time) => {
                let to = replay.position;
                self.pending.push(Act::Seek(to));
            }
            Some(Drag::Key(row, t)) => {
                let before = replay.project.timeline.clone();
                replay.history.push(before);
                if held && self.options.touch {
                    self.pending.push(Act::Open(Panel::Key(row, t)));
                }
            }
            Some(Drag::Look(at)) if touched.is_some() && !held => {
                self.pending.push(Act::SpectateAt(at));
            }
            _ => {}
        }
    }

    pub fn over(&self, at: [f32; 2]) -> bool {
        self.panel.is_some() || inside(at, [0.0, 0.0, self.size[0], BAR_H])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timeline::PositionKeyframe;

    fn state() -> State {
        let mut replay = Replay::new("r".into(), 100_000, Some(Project::default()));
        for t in [10_000, 20_000] {
            replay.history.now.position.insert(
                t,
                PositionKeyframe {
                    position: [f64::from(t), 0.0, 0.0],
                    rotation: [0.0; 3],
                    spectate: None,
                    interpolator: None,
                },
            );
        }
        replay.project.timeline = replay.history.now.clone();
        State {
            replay: Some(replay),
            size: [600.0, 300.0],
            ..State::default()
        }
    }

    #[test]
    fn a_dragged_keyframe_never_swallows_another() {
        let mut s = state();
        let r = keys_rect(s.size);
        let x = |s: &State, t| s.replay.as_ref().unwrap().key_x(r, t);
        let y = r[1] + 5.0;
        let from = [x(&s, 10_000), y];
        s.press(Act::Keys, from, 0);
        assert_eq!(s.drag, Some(Drag::Key(Row::Position, 10_000)));
        let to = [x(&s, 20_000), y];
        s.dragged(to);
        let to = [x(&s, 40_000), y];
        s.dragged(to);
        s.released(0);
        let replay = s.replay.as_mut().unwrap();
        assert_eq!(replay.history.now.position.len(), 2);
        assert!(replay.history.undo());
        assert!(replay.history.now.position.contains_key(&10_000));
    }

    #[test]
    fn a_double_click_edits() {
        let mut s = state();
        let r = keys_rect(s.size);
        let at = [s.replay.as_ref().unwrap().key_x(r, 20_000), r[1] + 5.0];
        s.press(Act::Keys, at, 1000);
        s.released(0);
        s.press(Act::Keys, at, 1200);
        assert_eq!(
            s.pending,
            [Act::Open(Panel::Key(Row::Position, 20_000))]
        );
    }

    #[test]
    fn a_finger_looks_taps_and_holds() {
        let mut s = state();
        s.options.touch = true;
        s.touched = Some((0, [300.0, 200.0], 0.0));
        s.drag = Some(Drag::Look([300.0, 200.0]));
        s.dragged([200.0, 200.0]);
        s.released(100);
        assert!(s.replay.as_ref().unwrap().flight.yaw > 30.0 && s.pending.is_empty());
        s.touched = Some((0, [300.0, 200.0], 0.0));
        s.drag = Some(Drag::Look([300.0, 200.0]));
        s.released(100);
        assert_eq!(s.pending, [Act::SpectateAt([300.0, 200.0])]);
        s.pending.clear();
        s.touched = Some((0, [1.0, 1.0], 0.0));
        s.drag = Some(Drag::Key(Row::Position, 10_000));
        s.released(LONG_PRESS);
        assert_eq!(s.pending, [Act::Open(Panel::Key(Row::Position, 10_000))]);
    }

    #[test]
    fn the_replay_timeline_seeks_on_release() {
        let mut s = state();
        let r = time_rect(s.size);
        s.press(Act::Timeline, [r[0] + r[2] / 4.0, 6.0], 0);
        s.dragged([r[0] + r[2] / 2.0, 6.0]);
        s.released(0);
        assert_eq!(s.pending, [Act::Seek(50_000)]);
    }

    #[test]
    fn the_speed_slider_runs_from_a_tenth_to_eight() {
        assert_eq!([0.0, 0.5, 1.0].map(speed_at), [0.1, 1.0, 8.0]);
        assert!((part_of(1.0) - 0.5).abs() < 1e-6);
    }
}
