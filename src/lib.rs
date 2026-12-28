//! GenMC Replay: record the game, watch it back, fly a camera through it and render videos.
//!
//! A Rust port of ReplayMod 2.6.28 (<https://github.com/ReplayMod/ReplayMod>, GPL-3.0) to the
//! game's sandboxed mods. The game records packets and plays `.mcpr` files; everything else, from
//! the keyframe timeline to the video encoder, is here.
//!
//! Copyright (C) 2026 GenMC and contributors. Copyright (C) the ReplayMod contributors.
//! This program is free software under the GNU General Public License, version 3 or later.

// Pixels and blocks read best by index, and as_chunks is newer than the pinned toolchain's lints.
#![allow(clippy::needless_range_loop, unknown_lints, clippy::chunks_exact_to_as_chunks)]

mod camera;
mod commands;
mod hooks;
mod mail;
mod manage;
mod pages;
mod render;
mod state;
mod store;
mod timeline;
mod ui;

use camera::{Controller, hit};
use glam::DVec3;
use mod_api::{
    CameraDetachedEvent, CameraPoseEvent, CameraRollEvent, ClientFolder, ClientHost,
    ClientPlayerLoggingInEvent, ClientPlayerLoggingOutEvent, ClientTickPreEvent, CommandEvent,
    ComputeFogColorEvent, ComputeFovEvent, DynamicTextureError, Flow, Hooks, HudMode, Identifier,
    InputKeyEvent,
    PlayerTurnEvent, RecordingError, RegisterClientCommandsEvent, Registrar, RegistrationContext,
    RenderFogEvent, RenderFramePostEvent, RenderFramePreEvent, RenderGuiPostEvent,
    RenderGuiPreEvent, RenderHandEvent, RenderLivingPreEvent, RenderNameTagEvent,
    ReplayClosedEvent, ReplayError, ReplayMarker, ReplayOpenFailedEvent, ReplayOpenedEvent,
    ScreenCharTypedPreEvent, ScreenKeyPressedPreEvent, ScreenMouseButtonPressedPreEvent,
    ScreenMouseButtonReleasedPreEvent, ScreenMouseDraggedPreEvent, ScreenMouseScrolledPreEvent,
    ScreenRenderPostEvent, ScreenTransparentBackgroundEvent, ScreenWidgetClickEvent,
    ScreenWidgetsEvent, ScreenshotError, ScreenshotEvent,
    SettingChangedEvent, SubmitCustomGeometryEvent, Text,
};
use render::projection::MAX_TILES;
use render::settings::{Method, Preset};
use render::{Ask, Job, Task};
use state::{Act, Eye, Field, Option_, Panel, Playing, Replay, State};
use std::sync::{Mutex, MutexGuard};
use store::{CUT_END, CUT_START, Project, THUMB};
use timeline::{Interpolator, Pose, PositionKeyframe, Row};
use ui::{clock, exact, fill, parse_time, translate};

pub const ID: &str = "genmc_replay";

/// The keys and their defaults, ReplayMod's where it has them.
const KEYS: [(&str, &str); 19] = [
    ("viewer", "f8"),
    ("record", "f7"),
    ("marker", "m"),
    ("play_pause", "p"),
    ("presets", "x"),
    ("clear", "c"),
    ("sync", "v"),
    ("position_keyframe", "i"),
    ("time_keyframe", "o"),
    ("both_keyframes", "u"),
    ("path_preview", "h"),
    ("roll_clockwise", "l"),
    ("roll_counterclockwise", "j"),
    ("reset_roll", "k"),
    ("lighting", "z"),
    ("players", "b"),
    ("thumbnail", "n"),
    ("render", "r"),
    ("free_look", "t"),
];

const SHIFT: u32 = 1;
/// Control, or Command on a Mac.
const COMMAND: u32 = 2 | 8;

#[derive(Default)]
struct ReplayMode(Mutex<State>);

type Host<'a> = &'a mut dyn ClientHost;

fn recording_error(e: RecordingError) -> &'static str {
    match e {
        RecordingError::AlreadyRecording => "genmc_replay.error.already_recording",
        RecordingError::NotConnected => "genmc_replay.error.not_connected",
        RecordingError::NotRecording => "genmc_replay.error.not_recording",
        RecordingError::Finalizing => "genmc_replay.error.finalizing",
        _ => "genmc_replay.error.disk",
    }
}

fn replay_error(e: ReplayError) -> &'static str {
    match e {
        ReplayError::NotFound | ReplayError::InvalidId => "genmc_replay.error.not_found",
        ReplayError::Unreadable => "genmc_replay.error.unreadable",
        ReplayError::NotOpen => "genmc_replay.error.not_open",
        ReplayError::WorldBusy => "genmc_replay.error.world_busy",
        _ => "genmc_replay.error.unavailable",
    }
}

/// An entity's eye, `partial` ticks past the last one.
fn eye_of(host: &dyn ClientHost, id: u32, partial: f32) -> Option<([f64; 3], [f64; 3])> {
    let entity = host.entity(id)?;
    let [x, y, z] = entity.position_at(host, partial)?;
    let height = entity.eye_height(host).unwrap_or(1.62);
    let [yaw, pitch] = entity.rotation(host)?;
    let yaw = entity.head_yaw(host).unwrap_or(yaw);
    let rotation = [f64::from(yaw), f64::from(pitch), 0.0];
    Some(([x, y + height, z], rotation))
}

impl ReplayMode {
    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Says something: over the replay or the viewer, else in chat.
    fn tell(&self, host: Host<'_>, s: &mut State, key: &str, args: &[String]) {
        let text = fill(&translate(host, key), args);
        let now = host.millis();
        s.say(text.clone(), now);
        if s.replay.is_none() && host.mod_screen() != Some(ID) {
            let _ = host.chat_line(Text::literal(text));
        }
    }

    fn read_options(&self, host: &dyn ClientHost, s: &mut State) {
        let d = state::Options::default();
        let on = |key: &str, or: bool| host.setting_bool(key).unwrap_or(or);
        let number = |key: &str| host.setting_f64(key).unwrap_or(0.0).max(0.0) as u64;
        let choice = |key: &str| host.setting_choice(key).unwrap_or(0) as usize;
        s.options = state::Options {
            auto_record: on("record.auto", d.auto_record),
            record_singleplayer: on("record.singleplayer", d.record_singleplayer),
            record_server: on("record.server", d.record_server),
            indicator: on("record.indicator", d.indicator),
            notifications: on("record.notifications", d.notifications),
            ask_name: on("record.ask_name", d.ask_name),
            stats: on("record.stats", d.stats),
            max_minutes: number("record.max_minutes"),
            max_mb: number("record.max_mb"),
            vanilla_camera: choice("replay.camera") == 1,
            interpolator: Interpolator::ALL[choice("replay.interpolator").min(2)],
            show_chat: on("replay.chat", d.show_chat),
            path_preview: on("replay.path_preview", d.path_preview),
            auto_sync: on("replay.auto_sync", d.auto_sync),
            show_ips: on("replay.show_ips", d.show_ips),
            skip_cuts: on("replay.skip_cuts", d.skip_cuts),
            touch: on("replay.touch", d.touch),
            low_memory: on("render.low_memory", d.low_memory),
        };
        if let Some(r) = &mut s.replay {
            r.flight.controller = if s.options.vanilla_camera {
                Controller::Vanilla
            } else {
                Controller::Classic
            };
        }
    }

    // ---- recording ----

    fn start_recording(&self, host: Host<'_>, s: &mut State, name: Option<&str>) {
        match host.recording_start(name) {
            Ok(id) => {
                s.recorder.id = id;
                s.recorder.paused = false;
                s.recorder.markers.clear();
                if s.options.notifications {
                    self.tell(host, s, "genmc_replay.record.started", &[]);
                }
            }
            Err(e) => self.tell(host, s, recording_error(e), &[]),
        }
    }

    fn stop_recording(&self, host: Host<'_>, s: &mut State) {
        let result = host.recording_stop();
        self.keep_markers(host, s);
        match result {
            Ok(_) if !s.options.notifications => {}
            Ok(_) => self.tell(host, s, "genmc_replay.record.stopped", &[]),
            Err(e) => self.tell(host, s, recording_error(e), &[]),
        }
    }

    /// Puts the recording's markers aside until its replay is opened.
    fn keep_markers(&self, host: Host<'_>, s: &mut State) {
        let id = std::mem::take(&mut s.recorder.id);
        let markers = std::mem::take(&mut s.recorder.markers);
        s.recorder.paused = false;
        if !id.is_empty() {
            s.ask_name = Some(id.clone());
        }
        if !id.is_empty() && !markers.is_empty() {
            s.library.markers.insert(id, markers);
            s.library.save(host);
        }
    }

    /// ReplayMod's pause: the recording goes on, and the part is marked to be left out.
    fn pause_recording(&self, host: Host<'_>, s: &mut State, pause: bool) {
        let status = host.recording_status();
        if !status.active || s.recorder.id.is_empty() {
            return self.tell(host, s, "genmc_replay.error.not_recording", &[]);
        }
        if s.recorder.paused == pause {
            return;
        }
        s.recorder.paused = pause;
        let (mark, key) = if pause {
            (CUT_START, "genmc_replay.record.paused")
        } else {
            (CUT_END, "genmc_replay.record.resumed")
        };
        let at = status.elapsed_ms as u32;
        s.recorder.markers.push((at, mark.into()));
        self.tell(host, s, key, &[]);
    }

    fn watch_recording(&self, host: Host<'_>, s: &mut State) {
        let status = host.recording_status();
        if s.recorder.finalizing && !status.finalizing {
            s.refresh = true;
        }
        s.recorder.finalizing = status.finalizing;
        s.recorder.active = status.active;
        s.recorder.elapsed = status.elapsed_ms;
        s.recorder.bytes = status.bytes;
        if s.replay.is_some() || host.replay_state().is_some() {
            return;
        }
        let o = s.options;
        if status.active {
            if s.recorder.id.is_empty() {
                // Started elsewhere, by a command or another mod: its markers are kept too.
                s.recorder.id = status.recording.clone();
            }
            let long = o.max_minutes > 0 && status.elapsed_ms >= o.max_minutes * 60_000;
            let big = o.max_mb > 0 && status.bytes >= o.max_mb << 20;
            if long || big {
                self.stop_recording(host, s);
                self.tell(host, s, "genmc_replay.record.limit", &[]);
            }
        } else if s.recorder.session == Some(false) && host.playing() && !status.finalizing {
            s.recorder.session = Some(true);
            let server = host
                .client_session()
                .client_server()
                .is_some_and(|c| !c.integrated_local);
            let wanted = if server {
                o.record_server
            } else {
                o.record_singleplayer
            };
            if o.auto_record && wanted {
                self.start_recording(host, s, None);
            }
        }
    }

    // ---- the replay ----

    fn open_replay(&self, host: Host<'_>, s: &mut State, id: &str) {
        match host.replay_open(id) {
            Ok(request) => {
                s.request = request;
                s.close_panel();
                if s.replay.is_none() {
                    host.mod_screen_close(ID);
                }
                let name = s.library.name(id).to_owned();
                self.tell(host, s, "genmc_replay.opening", &[name]);
            }
            Err(e) => {
                s.queue_running = false;
                self.tell(host, s, replay_error(e), &[]);
            }
        }
    }

    /// Notes that the project changed, to be written in a while.
    fn edited(&self, host: &dyn ClientHost, r: &mut Replay) {
        r.project.timeline = r.history.now.clone();
        r.unsaved.get_or_insert(host.millis());
    }

    fn save_project(&self, host: Host<'_>, s: &mut State) {
        let Some(r) = s.replay.as_mut().filter(|r| r.unsaved.is_some()) else {
            return;
        };
        r.unsaved = None;
        if r.unreadable {
            return self.tell(host, s, "genmc_replay.error.project", &[]);
        }
        let mut project = r.project.clone();
        if !project.remember_hidden {
            project.hidden.clear();
        }
        let data = (project != Project::default())
            .then(|| serde_json::to_vec(&project).unwrap_or_default());
        if let Err(e) = host.replay_write_mod_data(data)
            && e != mod_api::ReplayEditError::NotOpen
        {
            self.tell(host, s, "genmc_replay.error.save", &[]);
        }
    }

    /// The camera as it is now: where it is, how it is turned, and the entity looked through.
    fn current_pose(
        &self,
        host: &dyn ClientHost,
        s: &State,
    ) -> Option<([f64; 3], [f64; 3], Option<u32>)> {
        let r = s.replay.as_ref()?;
        let game = s
            .game_view
            .map(|(p, yaw, pitch)| (p, [f64::from(yaw), f64::from(pitch), 0.0]));
        match r.eye {
            Eye::Free => {
                let f = &r.flight;
                Some((f.position.to_array(), [f.yaw, f.pitch, f.roll], None))
            }
            Eye::Player => {
                let id = host.local_player().map(|p| p.entity().id());
                game.map(|(p, a)| (p, a, id))
            }
            Eye::Entity(id) => {
                let (p, a) = eye_of(host, id, 1.0).or(game)?;
                Some((p, a, Some(id)))
            }
        }
    }

    fn add_keyframes(&self, host: Host<'_>, s: &mut State, position: bool, time: bool) {
        let pose = self.current_pose(host, s);
        let auto = s.options.auto_sync;
        let Some(r) = s.replay.as_mut() else { return };
        // A keyframe already here, and the replay moved on since: the cursor moves as far, so
        // pressing the key again and again lays out a path at the replay's own pace.
        if auto
            && time
            && r.history.now.contains(Row::Time, r.cursor)
            && let Some(to) = r.history.now.synchronized(r.cursor, r.position, r.speed)
            && to > r.cursor
        {
            r.cursor = to;
        }
        let (at, replay_time) = (r.cursor, r.position);
        r.history.edit(|t| {
            if position && let Some((position, rotation, spectate)) = pose {
                let interpolator = t.position.get(&at).and_then(|k| k.interpolator);
                t.position.insert(
                    at,
                    PositionKeyframe {
                        position,
                        rotation,
                        spectate,
                        interpolator,
                    },
                );
            }
            if time {
                t.time.insert(at, replay_time);
            }
        });
        r.selected = Some((if position { Row::Position } else { Row::Time }, at));
        r.follow_cursor();
        self.edited(host, r);
    }

    fn play_path(&self, host: Host<'_>, s: &mut State) {
        let default = s.options.interpolator;
        let Some(r) = s.replay.as_mut() else { return };
        if r.playing.take().is_some() {
            return;
        }
        if let Err(key) = r.history.now.check() {
            return self.tell(host, s, key, &[]);
        }
        let until = r.history.now.length();
        let _ = host.replay_pause();
        r.playing = Some(Playing {
            path: r.history.now.path(default),
            from: if r.cursor >= until { 0 } else { r.cursor },
            started: host.millis(),
            until,
        });
        self.tell(host, s, "genmc_replay.path.started", &[]);
    }

    fn add_marker(&self, host: Host<'_>, s: &mut State, name: Option<String>) {
        if let Some(r) = s.replay.as_mut() {
            let key = if host.replay_add_marker(&name.unwrap_or_default()).is_ok() {
                r.set_markers(host.replay_markers().unwrap_or_default());
                "genmc_replay.marker.added"
            } else {
                "genmc_replay.error.marker"
            };
            return self.tell(host, s, key, &[]);
        }
        let status = host.recording_status();
        if status.active && !s.recorder.id.is_empty() {
            let at = status.elapsed_ms as u32;
            s.recorder.markers.push((at, name.unwrap_or_default()));
            self.tell(host, s, "genmc_replay.marker.added", &[]);
        } else {
            self.tell(host, s, "genmc_replay.error.not_recording", &[]);
        }
    }

    /// The entity the pointer is on.
    fn entity_at(&self, host: &dyn ClientHost, s: &State, at: [f32; 2]) -> Option<u32> {
        let r = s.replay.as_ref()?;
        let level = host.client_session().client_level()?;
        let f = &r.flight;
        let view = render::projection::rotation(f.yaw as f32, f.pitch as f32, f.roll as f32);
        let half = (s.fov.to_radians() / 2.0).tan();
        let [w, h] = s.size;
        let d = view
            * glam::Vec3::new(
                (at[0] / w * 2.0 - 1.0) * half * w / h,
                (1.0 - at[1] / h * 2.0) * half,
                -1.0,
            );
        let d = d.normalize().as_dvec3();
        let from = f.position;
        let reach = DVec3::splat(96.0);
        level
            .entities_in(host, (from - reach).to_array(), (from + reach).to_array())?
            .into_iter()
            .filter_map(|e| {
                let p = DVec3::from_array(e.position(host)?);
                let height = e.eye_height(host)?.max(0.3) * 1.15;
                let wide = (height * 0.3).clamp(0.3, 1.5);
                let low = p - DVec3::new(wide, 0.0, wide);
                let high = p + DVec3::new(wide, height, wide);
                Some((hit(from, d, low, high)?, e.id()))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, id)| id)
    }

    fn list_players(&self, host: &dyn ClientHost, s: &mut State) {
        let Some(level) = host.client_session().client_level() else {
            return;
        };
        let Some(r) = s.replay.as_mut() else { return };
        let (p, far) = (r.flight.position, DVec3::new(512.0, 2048.0, 512.0));
        let own = host.local_player().map(|p| p.entity().id());
        let found = level
            .entities_in(host, (p - far).to_array(), (p + far).to_array())
            .unwrap_or_default();
        r.players = found
            .into_iter()
            .filter(|e| {
                let kind = e.kind(host).map(|k| k.id(host));
                Some(e.id()) == own || kind.as_deref() == Some("minecraft:player")
            })
            .filter_map(|e| Some((e.id(), e.name(host)?)))
            .collect();
        r.players.sort_by(|a, b| a.1.cmp(&b.1));
    }

    // ---- rendering ----

    /// Takes the typed numbers into the settings; why they can't be used, if so.
    fn read_render_fields(&self, s: &mut State) -> Result<(), &'static str> {
        if s.panel != Some(Panel::Render) {
            return s.settings.check();
        }
        let bad = "genmc_replay.render.error.number";
        let number = |i: usize| s.field(i).trim().parse::<u32>().map_err(|_| bad);
        let (w, h, fps, rate) = (number(0)?, number(1)?, number(2)?, number(3)?);
        let color = u32::from_str_radix(s.field(5).trim().trim_start_matches('#'), 16);
        let o = &mut s.settings;
        (o.width, o.height, o.fps) = (w, h, fps);
        o.bitrate = rate.clamp(1, 300);
        if o.chroma_key.is_some() {
            o.chroma_key = Some(color.map_err(|_| bad)? & 0xFF_FFFF);
        }
        o.check()
    }

    fn render_fields(&self, s: &mut State) {
        let name = match s.fields.get(4) {
            Some(f) if !f.text.is_empty() => f.text.clone(),
            _ => {
                let id = s.replay.as_ref().map_or("video", |r| r.id.as_str());
                s.library.name(id).to_owned()
            }
        };
        let o = &s.settings;
        let field = |label, text| Field { label, text };
        s.fields = vec![
            field("genmc_replay.render.width", o.width.to_string()),
            field("genmc_replay.render.height", o.height.to_string()),
            field("genmc_replay.render.fps", o.fps.to_string()),
            field("genmc_replay.render.bitrate", o.bitrate.to_string()),
            field("genmc_replay.render.name", name),
            field(
                "genmc_replay.render.sky",
                format!("{:06X}", o.chroma_key.unwrap_or(0x00_FF00)),
            ),
        ];
    }

    fn task(
        &self,
        host: &dyn ClientHost,
        s: &mut State,
        still: bool,
    ) -> Result<Task, &'static str> {
        self.read_render_fields(s)?;
        let title = match (&s.panel, s.field(4)) {
            (Some(Panel::Render), name) if !name.is_empty() => Some(name.to_owned()),
            _ => None,
        };
        let pose = self.current_pose(host, s);
        let r = s.replay.as_ref().ok_or("genmc_replay.error.not_open")?;
        let mut timeline = r.history.now.clone();
        if still {
            let (position, rotation, spectate) = pose.ok_or("genmc_replay.error.unavailable")?;
            timeline = timeline::Timeline::default();
            timeline.time.insert(0, r.position);
            timeline.position.insert(
                0,
                PositionKeyframe {
                    position,
                    rotation,
                    spectate,
                    interpolator: None,
                },
            );
        } else {
            timeline.check()?;
        }
        Ok(Task {
            recording: r.id.clone(),
            name: title.unwrap_or_else(|| s.library.name(&r.id).to_owned()),
            timeline,
            interpolator: s.options.interpolator,
            settings: s.settings.clone(),
            still,
        })
    }

    fn start_render(&self, host: Host<'_>, s: &mut State, task: Task) {
        let folder = store::free_folder(host, &task.name);
        s.library.settings = task.settings.clone();
        s.library.save(host);
        s.close_panel();
        s.message = None;
        if s.looking {
            s.looking = false;
            s.free_look = false;
            host.mod_screen_grab_pointer(ID, false);
        }
        let Some(r) = s.replay.as_mut() else { return };
        let _ = host.replay_pause();
        r.playing = None;
        r.job_folder = folder;
        r.hud_before = host.hud_mode();
        if !task.settings.hud {
            host.set_hud_mode(HudMode::AllHidden);
        }
        let tiles = if s.options.low_memory { 1 } else { MAX_TILES };
        r.job = Some(Job::new(task, tiles, host.millis()));
    }

    /// Writes the files a job made; false when that failed and the job had to end.
    fn write_files(&self, host: Host<'_>, s: &mut State) -> bool {
        let Some(r) = s.replay.as_mut() else {
            return false;
        };
        let Some(job) = r.job.as_mut() else {
            return false;
        };
        for file in std::mem::take(&mut job.files) {
            let path = format!("videos/{}/{}", r.job_folder, file.name);
            if let Err(key) = store::write(host, &path, &file.bytes) {
                self.end_render(host, s, Some(key));
                return false;
            }
        }
        true
    }

    /// The job is over: `error` says why when it isn't finished.
    fn end_render(&self, host: Host<'_>, s: &mut State, error: Option<&'static str>) {
        let Some(r) = s.replay.as_mut() else { return };
        if r.job.take().is_none() {
            return;
        }
        host.set_hud_mode(r.hud_before);
        host.set_window_title(None);
        let folder = r.job_folder.clone();
        let id = r.id.clone();
        s.close_panel();
        if let Some(key) = error {
            s.queue_running = false;
            return self.tell(host, s, key, &[]);
        }
        if s.queue_running {
            if s.library.queue.first().is_some_and(|t| t.recording == id) {
                s.library.queue.remove(0);
                s.library.save(host);
            }
            if !s.library.queue.is_empty() && !std::mem::take(&mut s.queue_once) {
                return self.next_in_queue(host, s);
            }
            s.queue_running = false;
        }
        s.panel = Some(Panel::Rendered(folder));
    }

    fn next_in_queue(&self, host: Host<'_>, s: &mut State) {
        let Some(task) = s.library.queue.first().cloned() else {
            s.queue_running = false;
            return;
        };
        s.queue_running = true;
        if s.replay.as_ref().is_some_and(|r| r.id == task.recording) {
            self.start_render(host, s, task);
        } else {
            self.save_project(host, s);
            self.open_replay(host, s, &task.recording);
        }
    }

    fn drive_job(&self, host: Host<'_>, s: &mut State) {
        if !self.write_files(host, s) {
            return;
        }
        let now = host.millis();
        let Some(r) = s.replay.as_mut() else { return };
        let Some(job) = r.job.as_mut() else { return };
        let mut failed = None;
        match job.step(r.position) {
            Ask::Nothing => {}
            Ask::Seek(to) => {
                if let Err(e) = host.replay_seek(to) {
                    failed = Some(replay_error(e));
                }
            }
            Ask::Picture => match host.request_screenshot() {
                Ok(()) => job.picture_queued(),
                Err(ScreenshotError::Busy) => {}
                Err(_) => failed = Some("genmc_replay.error.picture"),
            },
        }
        if job.done() || failed.is_some() {
            return self.end_render(host, s, failed);
        }
        if job.frame % 5 == 0 {
            let (_, left) = job.estimate(now);
            let title = format!(
                "GenMC Replay {}% ({}/{}) -{}",
                u64::from(job.frame) * 100 / u64::from(job.frames.max(1)),
                job.frame,
                job.frames,
                clock(left)
            );
            host.set_window_title(Some(&title));
        }
    }

    // ---- clicks ----

    fn open_panel(&self, host: Host<'_>, s: &mut State, panel: Panel) {
        s.close_panel();
        let field = |label, text: String| Field { label, text };
        match &panel {
            Panel::Viewer => s.refresh = true,
            Panel::Players => self.list_players(host, s),
            Panel::Videos => self.list_videos(host, s),
            Panel::Cut(id) => {
                s.fields = Self::cut_fields(s, id);
                s.focus = Some(0);
            }
            Panel::Presets => {
                s.fields = vec![field("genmc_replay.presets.name", String::new())];
                s.focus = Some(0);
            }
            Panel::EditMarker(i) => {
                let Some(m) = s.replay.as_ref().and_then(|r| r.markers.get(*i)) else {
                    return;
                };
                s.fields = vec![
                    field("genmc_replay.edit.name", m.label.clone()),
                    field("genmc_replay.edit.replay_time", exact(m.time_ms)),
                ];
                s.focus = Some(0);
            }
            Panel::Key(row, at) => {
                let Some(r) = &s.replay else { return };
                let place = field("genmc_replay.edit.video_time", exact(*at));
                if *row == Row::Time {
                    let Some(t) = r.history.now.time.get(at) else {
                        return;
                    };
                    s.fields = vec![field("genmc_replay.edit.replay_time", exact(*t)), place];
                } else {
                    let Some(k) = r.history.now.position.get(at) else {
                        return;
                    };
                    let names = [
                        "genmc_replay.edit.x",
                        "genmc_replay.edit.y",
                        "genmc_replay.edit.z",
                        "genmc_replay.edit.yaw",
                        "genmc_replay.edit.pitch",
                        "genmc_replay.edit.roll",
                    ];
                    let alpha = match k.interpolator {
                        Some(Interpolator::CatmullRom { alpha }) => alpha,
                        _ => 0.5,
                    };
                    let values = k.position.iter().chain(&k.rotation);
                    s.editing = k.interpolator;
                    s.fields = names
                        .into_iter()
                        .zip(values)
                        .map(|(n, v)| field(n, format!("{v:.3}")))
                        .chain([place, field("genmc_replay.edit.alpha", alpha.to_string())])
                        .collect();
                }
            }
            Panel::Render => self.render_fields(s),
            _ => {}
        }
        s.panel = Some(panel);
        if host.mod_screen() != Some(ID) {
            s.hidden = false;
            Self::open_screen(host);
        }
    }

    /// Takes an edited keyframe or marker; false when a value can't be read.
    fn save_panel(&self, host: Host<'_>, s: &mut State) -> bool {
        let numbers: Vec<Option<f64>> = s
            .fields
            .iter()
            .map(|f| f.text.trim().replace(',', ".").parse().ok())
            .collect();
        let times: Vec<Option<u32>> = s.fields.iter().map(|f| parse_time(&f.text)).collect();
        let name = s.field(0).to_owned();
        let editing = s.editing;
        let panel = s.panel.clone();
        let Some(r) = s.replay.as_mut() else {
            return false;
        };
        match panel {
            Some(Panel::EditMarker(i)) => {
                let (Some(time), Some(_)) = (times[1], r.markers.get(i)) else {
                    return false;
                };
                let mut markers = r.markers.clone();
                markers[i] = ReplayMarker::new(time.min(r.duration), name);
                self.replace_markers(host, r, markers)
            }
            Some(Panel::Key(Row::Time, at)) => {
                let (Some(value), Some(to)) = (times[0], times[1]) else {
                    return false;
                };
                let value = value.min(r.duration);
                r.history.edit(|t| {
                    t.time.insert(at, value);
                    t.move_keyframe(Row::Time, at, to);
                });
                r.selected = None;
                self.edited(host, r);
                true
            }
            Some(Panel::Key(Row::Position, at)) => {
                let read: Option<Vec<f64>> = numbers[..6]
                    .iter()
                    .map(|n| n.filter(|v| v.is_finite()))
                    .collect();
                let (Some(v), Some(to), Some(alpha)) = (read, times[6], numbers[7]) else {
                    return false;
                };
                r.history.edit(|t| {
                    if let Some(k) = t.position.get_mut(&at) {
                        k.position = [v[0], v[1], v[2]];
                        k.rotation = [v[3], v[4].clamp(-90.0, 90.0), v[5]];
                        k.interpolator = editing.map(|e| match e {
                            Interpolator::CatmullRom { .. } => Interpolator::CatmullRom {
                                alpha: alpha.clamp(0.0, 2.0),
                            },
                            e => e,
                        });
                    }
                    t.move_keyframe(Row::Position, at, to);
                });
                r.selected = None;
                self.edited(host, r);
                true
            }
            _ => true,
        }
    }

    fn replace_markers(&self, host: Host<'_>, r: &mut Replay, markers: Vec<ReplayMarker>) -> bool {
        let saved = host.replay_replace_markers(markers).is_ok();
        r.set_markers(host.replay_markers().unwrap_or_default());
        saved
    }

    fn act(&self, host: Host<'_>, s: &mut State, act: Act) {
        match act {
            Act::SpeedBar
            | Act::Timeline
            | Act::Keys
            | Act::Scroll
            | Act::Fly(_)
            | Act::Nothing => {}
            Act::Focus(i) => s.focus = Some(i),
            Act::Pick(id) => {
                let now = host.millis();
                let again = s.picked.as_ref() == Some(&id)
                    && s.click.is_some_and(|c| now.saturating_sub(c.0) < 350);
                s.click = Some((now, Row::Time, 0));
                s.picked = Some(id.clone());
                if again {
                    self.act(host, s, Act::Load(id));
                }
            }
            Act::Load(id) => {
                self.save_project(host, s);
                self.open_replay(host, s, &id);
            }
            Act::AskRename(id) => {
                let name = s.library.name(&id).to_owned();
                self.open_panel(host, s, Panel::Rename(id));
                s.fields = vec![Field {
                    label: "genmc_replay.edit.name",
                    text: name,
                }];
                s.focus = Some(0);
            }
            Act::Mark(id) => {
                if !s.marked.remove(&id) {
                    s.marked.insert(id);
                }
            }
            Act::AskRemove => {
                let ids = Self::chosen(s);
                self.open_panel(host, s, Panel::Remove(ids));
            }
            Act::Cut(id) => self.cut(host, s, id),
            Act::Option(i) => self.change_option(host, s, i),
            Act::AutoRecord => {
                self.change_option(host, s, 0);
                if s.options.auto_record && s.recorder.session == Some(true) {
                    // Turned on in a world: it is recorded from now on.
                    s.recorder.session = Some(false);
                }
            }
            Act::RemoveVideo(name) => self.remove_video(host, s, &name),
            Act::Rename(id) => {
                let name = s.field(0).trim().to_owned();
                self.rename(host, s, id, name);
            }
            Act::Remove(ids) => self.remove(host, s, ids),
            Act::PageBy(by) => {
                let pages = pages::listed(s).count().div_ceil(s.rows.max(1)).max(1);
                s.page = s.page.saturating_add_signed(by as isize).min(pages - 1);
            }
            Act::Refresh => {
                // Also brings back what was taken off the list.
                s.library.removed.clear();
                s.library.save(host);
                s.refresh = true;
            }
            Act::Folder => {
                if !host.open_recordings_folder() {
                    self.tell(host, s, "genmc_replay.error.folder", &[]);
                }
            }
            Act::VideoFolder => {
                if !host.open_folder(ClientFolder::Data) {
                    self.tell(host, s, "genmc_replay.error.folder", &[]);
                }
            }
            Act::Record => {
                if host.recording_status().active {
                    self.stop_recording(host, s);
                } else {
                    self.start_recording(host, s, None);
                }
            }
            Act::PauseRecording => {
                let pause = !s.recorder.paused;
                self.pause_recording(host, s, pause);
            }
            Act::Viewer => self.open_panel(host, s, Panel::Viewer),
            Act::Marker(name) => {
                s.close_panel();
                self.add_marker(host, s, name);
            }
            Act::Open(panel) => self.open_panel(host, s, panel),
            Act::Close => {
                let back = match s.panel {
                    Some(Panel::Rename(_) | Panel::Remove(_)) => Some(Panel::Viewer),
                    Some(Panel::RemoveVideo(_)) => Some(Panel::Videos),
                    // In a replay these are opened from its menu.
                    Some(Panel::Cut(_) | Panel::Settings | Panel::Videos | Panel::Queue)
                        if s.replay.is_none() =>
                    {
                        Some(Panel::Viewer)
                    }
                    _ => None,
                };
                s.close_panel();
                if back.is_some() {
                    s.panel = back;
                } else if s.replay.is_none() {
                    host.mod_screen_close(ID);
                }
            }
            Act::Hide => {
                s.close_panel();
                s.hidden = true;
                self.save_project(host, s);
                host.mod_screen_close(ID);
            }
            Act::Save => {
                if self.save_panel(host, s) {
                    s.close_panel();
                } else {
                    self.tell(host, s, "genmc_replay.error.value", &[]);
                }
            }
            Act::NextInterpolator => {
                s.editing = match s.editing {
                    None => Some(Interpolator::ALL[0]),
                    Some(Interpolator::Linear) => None,
                    Some(i) => Some(i.next()),
                };
            }
            Act::Dequeue(i) => {
                if i < s.library.queue.len() {
                    s.library.queue.remove(i);
                    s.library.save(host);
                }
            }
            Act::RenderQueue => {
                s.queue_once = false;
                self.next_in_queue(host, s);
            }
            Act::RenderOne(i) => {
                if i < s.library.queue.len() {
                    let task = s.library.queue.remove(i);
                    s.library.queue.insert(0, task);
                    s.library.save(host);
                    s.queue_once = true;
                    self.next_in_queue(host, s);
                }
            }
            Act::Set(option) => self.set_option(s, option),
            Act::Render | Act::Still | Act::Enqueue => {
                if s.rendering() {
                    return;
                }
                match self.task(host, s, act == Act::Still) {
                    Err(key) => self.tell(host, s, key, &[]),
                    Ok(task) if act == Act::Enqueue => {
                        s.library.settings = task.settings.clone();
                        s.library.queue.push(task);
                        s.library.save(host);
                        self.open_panel(host, s, Panel::Queue);
                    }
                    Ok(task) => self.start_render(host, s, task),
                }
            }
            Act::CancelRender => {
                if let Some(job) = s.replay.as_mut().and_then(|r| r.job.as_mut()) {
                    // What was rendered so far is kept.
                    job.finish();
                    s.queue_running = false;
                    if self.write_files(host, s) {
                        self.end_render(host, s, None);
                    }
                }
            }
            act => self.act_in_replay(host, s, act),
        }
    }

    fn set_option(&self, s: &mut State, option: Option_) {
        fn after<T: PartialEq + Copy>(all: &[T], now: T) -> T {
            let i = all.iter().position(|v| *v == now).unwrap_or(0);
            all[(i + 1) % all.len()]
        }
        // Typed numbers count before a button changes one of them.
        let _ = self.read_render_fields(s);
        let o = &mut s.settings;
        match option {
            Option_::Method => {
                o.method = after(&Method::ALL, o.method);
                if o.method == Method::Default {
                    o.width = o.height * 16 / 9 / 2 * 2;
                }
                o.fit();
            }
            Option_::Preset => o.preset = after(&Preset::ALL, o.preset),
            Option_::Size(w, h) => {
                (o.width, o.height) = (w, h);
                if o.method == Method::Stereoscopic {
                    o.width = w * 2;
                }
                o.fit();
            }
            Option_::Fps(fps) => o.fps = fps,
            Option_::NameTags => o.name_tags = !o.name_tags,
            Option_::Hud => o.hud = !o.hud,
            Option_::Yaw => o.stabilize_yaw = !o.stabilize_yaw,
            Option_::Pitch => o.stabilize_pitch = !o.stabilize_pitch,
            Option_::Roll => o.stabilize_roll = !o.stabilize_roll,
            Option_::Metadata => o.spherical_metadata = !o.spherical_metadata,
            Option_::CameraPath => o.camera_path = !o.camera_path,
            Option_::Chroma => {
                o.chroma_key = match o.chroma_key {
                    Some(_) => None,
                    None => Some(0x00_FF00),
                }
            }
            Option_::SphericalFov => {
                o.spherical_fov = after(&[360, 270, 240, 180, 120], o.spherical_fov);
            }
            Option_::AntiAliasing => o.anti_aliasing = after(&[1, 2, 4, 8], o.anti_aliasing),
        }
        self.render_fields(s);
    }

    /// What only makes sense with a replay open.
    fn act_in_replay(&self, host: Host<'_>, s: &mut State, act: Act) {
        let pose = self.current_pose(host, s);
        let path_preview = s.options.path_preview;
        let mut say: Option<&'static str> = None;
        let mut result: Result<(), ReplayError> = Ok(());
        let Some(r) = s.replay.as_mut() else {
            return self.tell(host, s, "genmc_replay.error.not_open", &[]);
        };
        match act {
            Act::PauseRender => {
                if let Some(job) = &mut r.job {
                    let now = host.millis();
                    job.paused = !job.paused;
                    // While paused `idle` holds when that began, less the pauses before; after,
                    // all of them together. Either way it is the same subtraction.
                    job.idle = now.saturating_sub(job.idle);
                }
                s.close_panel();
            }
            _ if r.job.is_some() => {}
            Act::PlayPause => {
                r.playing = None;
                result = if r.paused {
                    host.replay_resume()
                } else {
                    host.replay_pause()
                };
            }
            Act::Speed(v) => result = host.replay_set_speed(v),
            Act::Seek(to) => {
                r.playing = None;
                let to = to.min(r.duration);
                r.seeking = (to != r.position || s.drag.is_none()).then_some(to);
                result = host.replay_seek(to);
            }
            Act::JumpMarker(i) => {
                if let Some(to) = r.markers.get(i).map(|m| m.time_ms.min(r.duration)) {
                    r.seeking = Some(to);
                    result = host.replay_seek(to);
                }
            }
            Act::Thumbnail => {
                s.close_panel();
                s.want_thumbnail = true;
            }
            Act::Light => {
                let on = !host.fullbright();
                say = Some(match (host.set_fullbright(on), on) {
                    (false, _) => "genmc_replay.error.unavailable",
                    (_, true) => "genmc_replay.lighting.on",
                    (_, false) => "genmc_replay.lighting.off",
                });
            }
            Act::CloseReplay => {
                s.close_panel();
                self.save_project(host, s);
                result = host.replay_close();
            }
            Act::Grab(on) => {
                host.mod_screen_grab_pointer(ID, on);
                s.looking = on;
                s.motion = host.mod_screen_mouse_motion(ID);
            }
            Act::SpectateAt(at) => {
                if r.eye != Eye::Free {
                    return self.act(host, s, Act::FreeCamera);
                }
                if let Some(id) = self.entity_at(host, s, at) {
                    self.act(host, s, Act::Spectate(id));
                }
            }
            Act::Spectate(id) => {
                let own = host.local_player().map(|p| p.entity().id());
                r.eye = if own == Some(id) {
                    Eye::Player
                } else {
                    Eye::Entity(id)
                };
                r.playing = None;
                s.close_panel();
                self.list_players(host, s);
            }
            Act::PlayerView => {
                r.eye = Eye::Player;
                r.playing = None;
                s.close_panel();
            }
            Act::FreeCamera => {
                if r.eye != Eye::Free
                    && let Some((position, rotation, _)) = pose
                {
                    r.flight.place(position, rotation);
                }
                r.eye = Eye::Free;
                r.playing = None;
                s.close_panel();
            }
            Act::ResetRoll => r.flight.roll = 0.0,
            Act::AddPosition | Act::AddTime => {
                let time = act == Act::AddTime;
                let row = if time { Row::Time } else { Row::Position };
                if r.selected.is_some_and(|k| k.0 == row) {
                    self.act(host, s, Act::DeleteSelected);
                } else {
                    self.add_keyframes(host, s, !time, time);
                }
            }
            Act::AddBoth => self.add_keyframes(host, s, true, true),
            Act::DeleteSelected => {
                if let Some((row, at)) = r.selected.take() {
                    r.history.edit(|t| {
                        t.remove(row, at);
                    });
                    self.edited(host, r);
                } else if let Some(i) = r.selected_marker.take()
                    && i < r.markers.len()
                {
                    let mut markers = r.markers.clone();
                    markers.remove(i);
                    self.replace_markers(host, r, markers);
                }
            }
            Act::Jump(Row::Position, at) => {
                r.cursor = at;
                if let Some(k) = r.history.now.position.get(&at).cloned() {
                    if let Some(id) = k.spectate {
                        self.act(host, s, Act::Spectate(id));
                    } else {
                        r.flight.place(k.position, k.rotation);
                        r.eye = Eye::Free;
                        r.playing = None;
                    }
                }
            }
            Act::Jump(Row::Time, at) => {
                r.cursor = at;
                if let Some(to) = r.history.now.time.get(&at).copied() {
                    self.act(host, s, Act::Seek(to));
                }
            }
            Act::PlayPath => self.play_path(host, s),
            Act::Sync(normal) => {
                let speed = if normal { 1.0 } else { r.speed };
                match r.history.now.synchronized(r.cursor, r.position, speed) {
                    Some(to) => {
                        r.cursor = to.min(state::TIMELINE_MS);
                        r.follow_cursor();
                    }
                    None => say = Some("genmc_replay.error.sync"),
                }
                s.close_panel();
            }
            Act::TogglePath => {
                s.options.path_preview = !path_preview;
                let kept = if path_preview { "false" } else { "true" };
                host.set_setting(ID, "replay.path_preview", kept);
                s.close_panel();
            }
            Act::ClearKeys => {
                r.history.edit(|t| *t = timeline::Timeline::default());
                r.selected = None;
                self.edited(host, r);
                s.close_panel();
            }
            Act::Undo | Act::Redo => {
                let done = if act == Act::Undo {
                    r.history.undo()
                } else {
                    r.history.redo()
                };
                if done {
                    r.selected = None;
                    self.edited(host, r);
                }
            }
            Act::Zoom(by) => r.zoom(by),
            Act::PresetSave => {
                let name = s.fields.first().map_or("", |f| f.text.trim()).to_owned();
                if name.is_empty() || r.history.now.is_empty() {
                    say = Some("genmc_replay.error.preset");
                } else {
                    r.project.presets.insert(name, r.history.now.clone());
                    self.edited(host, r);
                }
            }
            Act::PresetRename(from) => {
                let to = s.fields.first().map_or("", |f| f.text.trim()).to_owned();
                if to.is_empty() || r.project.presets.contains_key(&to) {
                    say = Some("genmc_replay.error.exists");
                } else if let Some(t) = r.project.presets.remove(&from) {
                    r.project.presets.insert(to, t);
                    self.edited(host, r);
                }
            }
            Act::PresetLoad(name) => {
                if let Some(t) = r.project.presets.get(&name).cloned() {
                    r.history.edit(|now| *now = t);
                    r.selected = None;
                    self.edited(host, r);
                    s.close_panel();
                }
            }
            Act::PresetRemove(name) => {
                r.project.presets.remove(&name);
                self.edited(host, r);
            }
            Act::PresetCopy(name) => {
                // A sandboxed mod has no system clipboard, so the library holds the copy.
                s.library.copied = r.project.presets.get(&name).cloned();
                s.library.save(host);
            }
            Act::PresetPaste => {
                match s.library.copied.clone() {
                    Some(t) => {
                        r.history.edit(|now| *now = t);
                        r.selected = None;
                        self.edited(host, r);
                        s.close_panel();
                    }
                    None => say = Some("genmc_replay.error.paste"),
                }
            }
            Act::Visible(name) => {
                if !r.project.hidden.remove(&name) {
                    r.project.hidden.insert(name);
                }
                self.edited(host, r);
            }
            Act::AllVisible(on) => {
                r.project.hidden.clear();
                if !on {
                    let names = r.players.iter().map(|p| p.1.clone());
                    r.project.hidden.extend(names);
                }
                self.edited(host, r);
            }
            Act::Remember => {
                r.project.remember_hidden = !r.project.remember_hidden;
                self.edited(host, r);
            }
            _ => {}
        }
        if let Err(e) = result {
            say = Some(replay_error(e));
        }
        if let Some(key) = say {
            self.tell(host, s, key, &[]);
        }
    }

    /// What a key means over the open replay.
    fn key_act(&self, host: &dyn ClientHost, s: &State, key: &str, modifiers: u32) -> Option<Act> {
        let command = modifiers & COMMAND != 0;
        let shift = modifiers & SHIFT != 0;
        match key {
            "key.keyboard.z" if command && shift => return Some(Act::Redo),
            "key.keyboard.z" if command => return Some(Act::Undo),
            "key.keyboard.y" if command => return Some(Act::Redo),
            "key.keyboard.delete" | "key.keyboard.backspace" => return Some(Act::DeleteSelected),
            "key.keyboard.unknown" => return None,
            _ => {}
        }
        let bound = |id: &str| host.mod_key(ID, id).is_some_and(|(k, _)| k == key);
        let (id, _) = KEYS.iter().find(|(id, _)| bound(id))?;
        Some(match *id {
            "viewer" => Act::Hide,
            "marker" => Act::Marker(None),
            "play_pause" => Act::PlayPause,
            "presets" => Act::Open(Panel::Presets),
            "clear" => Act::Open(Panel::Clear),
            "sync" => Act::Sync(shift),
            "position_keyframe" => Act::AddPosition,
            "time_keyframe" => Act::AddTime,
            "both_keyframes" => Act::AddBoth,
            "path_preview" => Act::TogglePath,
            "reset_roll" => Act::ResetRoll,
            "lighting" => Act::Light,
            "players" => Act::Open(Panel::Players),
            "thumbnail" => Act::Thumbnail,
            "render" => Act::Open(Panel::Render),
            "free_look" => Act::Grab(!s.looking),
            _ => Act::Nothing,
        })
    }

    /// Everything that happens once a frame.
    fn frame(&self, host: Host<'_>, s: &mut State) {
        if s.options.stats {
            let recorder = &s.recorder;
            s.stats.frame(host.millis(), recorder.active, recorder.bytes);
        }
        if s.replay.is_none() && s.pending.is_empty() && s.message.is_none() {
            // Ordinary play: nothing to do.
            return;
        }
        let now = host.millis();
        if s.message
            .as_ref()
            .is_some_and(|m| now.saturating_sub(m.1) > 5000)
        {
            s.message = None;
        }
        if let (Some(r), Some(replay)) = (s.replay.as_mut(), host.replay_state()) {
            if r.seeking == Some(replay.position_ms) {
                r.seeking = None;
            }
            let dragged = s.drag == Some(state::Drag::Time) || r.seeking.is_some();
            if r.rendering() || !dragged {
                r.position = replay.position_ms;
            }
            r.duration = replay.duration_ms;
            r.paused = replay.paused;
            if s.drag != Some(state::Drag::Speed) {
                r.speed = replay.speed;
            }
        }
        for act in std::mem::take(&mut s.pending) {
            self.act(host, s, act);
        }
        if s.rendering() {
            return self.drive_job(host, s);
        }
        if s.want_thumbnail {
            // The hook takes the picture; no screenshot is written.
            let _ = host.request_screenshot();
        }
        let skip = s.options.skip_cuts && s.drag.is_none();
        let Some(r) = s.replay.as_mut() else { return };
        if let Some(p) = &r.playing {
            let t = p.from + now.saturating_sub(p.started) as u32;
            let at = t.min(p.until);
            r.cursor = at;
            if let Some(to) = p.path.replay_time(at)
                && to != r.position
            {
                let _ = host.replay_seek(to);
            }
            if t < p.until {
                r.follow_cursor();
                return;
            }
            // The camera stays where the path ended.
            r.playing = None;
            r.eye = Eye::Free;
            self.tell(host, s, "genmc_replay.path.finished", &[]);
        } else if skip
            && !r.paused
            && r.seeking.is_none()
            && let Some(&(_, to)) = r.cuts.iter().find(|c| (c.0..c.1).contains(&r.position))
        {
            r.seeking = Some(to);
            let _ = host.replay_seek(to);
        }
    }

    fn load_thumbnails(&self, host: Host<'_>, s: &mut State) {
        let rows = s.rows.max(1);
        let next = pages::listed(s)
            .skip(s.page * rows)
            .take(rows)
            .find(|r| !s.thumbs.contains_key(&r.id))
            .map(|r| r.id.clone());
        let Some(id) = next else { return };
        let shown = store::load_thumbnail(host, &id).is_some_and(|rgba| {
            let name = format!("{ID}:thumb/{}", store::short(&id));
            let Ok(name) = Identifier::parse(&name) else {
                return false;
            };
            let [w, h] = THUMB.map(|v| v as u32);
            match host.create_dynamic_texture(&name, w, h, &rgba) {
                Err(DynamicTextureError::NameTaken) => {
                    host.update_dynamic_texture(&name, w, h, &rgba).is_ok()
                }
                made => made.is_ok(),
            }
        });
        s.thumbs.insert(id, shown);
    }

    /// The world's colour behind everything, when a render asks for one.
    fn sky(&self) -> Option<[f32; 3]> {
        let s = self.state();
        let c = s.replay.as_ref()?.job.as_ref()?.task.settings.chroma_key?;
        Some([16, 8, 0].map(|shift| (c >> shift & 0xFF) as f32 / 255.0))
    }

    /// Where the job's or the played path's camera is.
    fn path_pose(r: &Replay) -> Option<Pose> {
        match (&r.job, &r.playing) {
            (Some(job), _) => job.pose(),
            (_, Some(p)) => p.path.pose(r.cursor),
            _ => None,
        }
    }
}

#[mod_api::horizon_mod]
impl Hooks for ReplayMode {
    fn register(&self, r: &mut dyn Registrar, _: &RegistrationContext) {
        Self::on_register(r);
    }
    fn register_client_commands(
        &self,
        _: &mut dyn ClientHost,
        event: &mut RegisterClientCommandsEvent<'_>,
    ) {
        Self::on_commands(event);
    }
    fn command(&self, host: &mut dyn ClientHost, event: &mut CommandEvent<'_>) -> Flow {
        self.on_command(host, event)
    }
    fn setting_changed(&self, host: &mut dyn ClientHost, _: &mut SettingChangedEvent<'_>) {
        self.read_options(host, &mut self.state());
    }
    fn client_player_logging_in(
        &self,
        host: &mut dyn ClientHost,
        event: &mut ClientPlayerLoggingInEvent,
    ) {
        self.on_login(host, event);
    }
    fn client_player_logging_out(
        &self,
        host: &mut dyn ClientHost,
        event: &mut ClientPlayerLoggingOutEvent,
    ) {
        self.on_logout(host, event);
    }
    fn input_key(&self, host: &mut dyn ClientHost, event: &mut InputKeyEvent<'_>) {
        self.on_input(host, event);
    }
    fn client_tick_pre(&self, host: &mut dyn ClientHost, event: &mut ClientTickPreEvent) {
        self.on_tick(host, event);
    }
    fn replay_opened(&self, host: &mut dyn ClientHost, event: &mut ReplayOpenedEvent<'_>) {
        self.on_replay_opened(host, event);
    }
    fn replay_open_failed(
        &self,
        host: &mut dyn ClientHost,
        event: &mut ReplayOpenFailedEvent<'_>,
    ) {
        self.on_open_failed(host, event);
    }
    fn replay_closed(&self, host: &mut dyn ClientHost, event: &mut ReplayClosedEvent<'_>) {
        self.on_replay_closed(host, event);
    }
    fn render_frame_pre(&self, host: &mut dyn ClientHost, _: &mut RenderFramePreEvent) {
        self.frame(host, &mut self.state());
    }
    fn render_frame_post(&self, _: &mut dyn ClientHost, _: &mut RenderFramePostEvent) {
        // A second piece of a render's work each frame, in a call of its own.
        if let Some(job) = self.state().replay.as_mut().and_then(|r| r.job.as_mut()) {
            job.work();
        }
    }
    fn screen_widgets(&self, host: &dyn ClientHost, event: &mut ScreenWidgetsEvent<'_>) {
        self.on_widgets(host, event);
    }
    fn screen_widget_click(
        &self,
        _: &dyn ClientHost,
        event: &mut ScreenWidgetClickEvent<'_>,
    ) -> Option<bool> {
        self.on_widget_click(event.id)
    }
    fn screenshot(&self, host: &mut dyn ClientHost, event: &mut ScreenshotEvent<'_>) -> Flow {
        self.on_picture(host, event)
    }
    fn screen_render_post(&self, host: &dyn ClientHost, event: &mut ScreenRenderPostEvent<'_>) {
        self.on_screen(host, event);
    }
    fn screen_transparent_background(
        &self,
        host: &dyn ClientHost,
        _: &mut ScreenTransparentBackgroundEvent<'_>,
    ) -> Flow {
        // No dark veil over the replay.
        if host.mod_screen() == Some(ID) && self.state().replay.is_some() {
            Flow::Cancel
        } else {
            Flow::Continue
        }
    }
    fn screen_mouse_button_pressed_pre(
        &self,
        host: &dyn ClientHost,
        event: &mut ScreenMouseButtonPressedPreEvent<'_>,
    ) -> Flow {
        self.on_press(host, event)
    }
    fn screen_mouse_button_released_pre(
        &self,
        host: &dyn ClientHost,
        event: &mut ScreenMouseButtonReleasedPreEvent<'_>,
    ) -> Flow {
        self.on_release(host, event)
    }
    fn screen_mouse_dragged_pre(
        &self,
        host: &dyn ClientHost,
        event: &mut ScreenMouseDraggedPreEvent<'_>,
    ) -> Flow {
        self.on_drag(host, event)
    }
    fn screen_mouse_scrolled_pre(
        &self,
        host: &dyn ClientHost,
        event: &mut ScreenMouseScrolledPreEvent<'_>,
    ) -> Flow {
        self.on_scroll(host, event)
    }
    fn screen_char_typed_pre(
        &self,
        host: &dyn ClientHost,
        event: &mut ScreenCharTypedPreEvent<'_>,
    ) -> Flow {
        self.on_char(host, event)
    }
    fn screen_key_pressed_pre(
        &self,
        host: &dyn ClientHost,
        event: &mut ScreenKeyPressedPreEvent<'_>,
    ) -> Flow {
        self.on_key(host, event)
    }
    fn camera_pose(&self, host: &dyn ClientHost, event: &mut CameraPoseEvent<'_>) {
        self.on_camera(host, event);
    }
    fn camera_roll(&self, _: &dyn ClientHost, event: &mut CameraRollEvent) {
        self.on_roll(event);
    }
    fn compute_fov(&self, _: &dyn ClientHost, event: &mut ComputeFovEvent) {
        self.on_fov(event);
    }
    fn camera_detached(&self, _: &dyn ClientHost, event: &mut CameraDetachedEvent) -> Option<bool> {
        self.on_detached(event)
    }
    fn render_hand(&self, _: &dyn ClientHost, event: &mut RenderHandEvent<'_, '_>) -> Flow {
        self.on_hand(event)
    }
    fn player_turn(&self, _: &dyn ClientHost, event: &mut PlayerTurnEvent) -> Flow {
        self.on_turn(event)
    }
    fn render_living_pre(
        &self,
        host: &dyn ClientHost,
        event: &mut RenderLivingPreEvent<'_>,
    ) -> Flow {
        self.on_living(host, event)
    }
    fn render_name_tag(&self, _: &dyn ClientHost, event: &mut RenderNameTagEvent<'_>) {
        self.on_name_tag(event);
    }
    fn compute_fog_color(&self, _: &dyn ClientHost, event: &mut ComputeFogColorEvent<'_>) {
        self.on_fog_color(event);
    }
    fn render_fog(&self, _: &dyn ClientHost, event: &mut RenderFogEvent<'_>) {
        self.on_fog(event);
    }
    fn render_gui_pre(&self, host: &dyn ClientHost, _: &mut RenderGuiPreEvent) -> Flow {
        self.on_hud(host)
    }
    fn render_gui_post(&self, host: &dyn ClientHost, event: &mut RenderGuiPostEvent<'_>) {
        self.on_hud_drawn(host, event);
    }
    fn submit_custom_geometry(
        &self,
        host: &dyn ClientHost,
        event: &mut SubmitCustomGeometryEvent<'_>,
    ) {
        self.on_world(host, event);
    }
}
