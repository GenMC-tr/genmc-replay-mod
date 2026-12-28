//! What the game tells the mod, and what the mod answers.

use crate::camera::{DEGREES_PER_MOTION, Keys, ahead};
use crate::render::projection::Camera;
use crate::mail::Want;
use crate::state::{self, Act, Eye, Options, Panel, Preview, Replay};
use crate::store::{self, Library, Project};
use crate::timeline::{Interpolator, Pose, Row};
use crate::ui::{self, clock, fill, translate};
use crate::{COMMAND, ID, KEYS, ReplayMode, SHIFT, commands, eye_of, pages, replay_error};
use glam::DVec3;
use mod_api::{
    CameraDetachedEvent, CameraPoseEvent, CameraRollEvent, ClientHost, ClientPlayerLoggingInEvent,
    ClientPlayerLoggingOutEvent, ClientTickPreEvent, CommandEvent, ComputeFogColorEvent,
    ComputeFovEvent, Flow, InputKeyEvent, KeyAction, KeyConflictContext, KeyRegistration, PlayerTurnEvent,
    RegisterClientCommandsEvent, Registrar, RenderFogEvent, RenderGuiPostEvent, RenderHandEvent,
    RenderLivingPreEvent, RenderNameTagEvent, ReplayClosedEvent, ReplayMarker,
    ReplayOpenFailedEvent, ReplayOpenedEvent, ScreenCharTypedPreEvent, ScreenKeyPressedPreEvent,
    ScreenMouseButtonPressedPreEvent, ScreenMouseButtonReleasedPreEvent,
    ScreenMouseDraggedPreEvent, ScreenMouseScrolledPreEvent, ScreenRenderPostEvent,
    ScreenshotEvent, SettingSpec, SubmitCustomGeometryEvent, Text, WorldDepth, WorldLine,
};

/// How long an edit waits before it is written into the replay, so a run of edits writes once.
const SAVE_AFTER: u64 = 2000;

impl ReplayMode {
    pub(crate) fn on_register(r: &mut dyn Registrar) {
        for (id, key) in KEYS {
            r.register_key_mapping(
                KeyRegistration::new(id, &format!("key.keyboard.{key}"))
                    .label(&format!("key.genmc_replay.{id}"))
                    .context(KeyConflictContext::InGame),
            );
        }
        let label = |key: &str| format!("genmc_replay.setting.{key}");
        let d = Options::default();
        let toggles = [
            ("record.auto", d.auto_record),
            ("record.singleplayer", d.record_singleplayer),
            ("record.server", d.record_server),
            ("record.indicator", d.indicator),
            ("record.notifications", d.notifications),
            ("record.ask_name", d.ask_name),
            ("record.stats", d.stats),
            ("replay.chat", d.show_chat),
            ("replay.path_preview", d.path_preview),
            ("replay.auto_sync", d.auto_sync),
            ("replay.show_ips", d.show_ips),
            ("replay.skip_cuts", d.skip_cuts),
            ("replay.touch", d.touch),
            ("render.low_memory", d.low_memory),
        ];
        let mut specs: Vec<SettingSpec> = toggles
            .into_iter()
            .map(|(key, on)| SettingSpec::toggle(key, label(key), on))
            .collect();
        let key = "record.max_minutes";
        specs.push(SettingSpec::range(key, label(key), 0.0, 600.0, 10.0, 0.0));
        let key = "record.max_mb";
        specs.push(SettingSpec::range(key, label(key), 0.0, 4096.0, 64.0, 0.0));
        let key = "replay.camera";
        let cameras = ["genmc_replay.camera.classic", "genmc_replay.camera.vanilla"];
        specs.push(SettingSpec::choice(key, label(key), cameras, 0));
        let key = "replay.interpolator";
        let kinds = Interpolator::ALL.map(Interpolator::key);
        specs.push(SettingSpec::choice(key, label(key), kinds, 0));
        for spec in specs {
            // A refused setting keeps its default; the rest of the mod works without it.
            let _ = r.register_setting(spec);
        }
    }

    pub(crate) fn on_commands(event: &mut RegisterClientCommandsEvent<'_>) {
        event.commands.extend(
            commands::USAGES
                .iter()
                .map(|&usage| mod_api::Command::new(usage)),
        );
    }

    pub(crate) fn on_command(
        &self,
        host: &mut dyn ClientHost,
        event: &mut CommandEvent<'_>,
    ) -> Flow {
        use commands::Command as C;
        let Some(command) = commands::parse(event.command) else {
            return Flow::Continue;
        };
        let mut guard = self.state();
        let s = &mut *guard;
        let act = match command {
            C::Viewer => Act::Viewer,
            C::RecordStart(name) => {
                self.start_recording(host, s, name.as_deref());
                return Flow::Cancel;
            }
            C::RecordStop => {
                self.stop_recording(host, s);
                return Flow::Cancel;
            }
            C::RecordPause(on) => {
                self.pause_recording(host, s, on);
                return Flow::Cancel;
            }
            C::RecordStatus => {
                let r = host.recording_status();
                if r.active {
                    let args = [clock(r.elapsed_ms), ui::bytes(r.bytes)];
                    self.tell(host, s, "genmc_replay.record.status", &args);
                } else {
                    self.tell(host, s, "genmc_replay.error.not_recording", &[]);
                }
                return Flow::Cancel;
            }
            C::Usage => {
                self.tell(host, s, "genmc_replay.usage", &[]);
                return Flow::Cancel;
            }
            C::Pause(on) => {
                if s.replay.as_ref().is_some_and(|r| r.paused == on) {
                    return Flow::Cancel;
                }
                Act::PlayPause
            }
            C::Path(on) => {
                let playing = s.replay.as_ref().is_some_and(|r| r.playing.is_some());
                if playing == on {
                    return Flow::Cancel;
                }
                Act::PlayPath
            }
            // A recording answers to the name it was given too.
            C::Open(name) => {
                let named = s.library.names.iter().find(|(_, n)| **n == name);
                Act::Load(named.map(|(id, _)| id.clone()).unwrap_or(name))
            }
            C::KeyPosition | C::KeyTime => {
                let time = command == C::KeyTime;
                self.add_keyframes(host, s, !time, time);
                return Flow::Cancel;
            }
            C::Close => Act::CloseReplay,
            C::Speed(v) => Act::Speed(v),
            C::Seek(t) => Act::Seek(t),
            C::Marker(name) => Act::Marker(name),
            C::FreeCamera => Act::FreeCamera,
            C::PlayerCamera => Act::PlayerView,
            C::KeyBoth => Act::AddBoth,
            C::KeyClear => Act::ClearKeys,
            C::Thumbnail => Act::Thumbnail,
            C::Render => Act::Render,
            C::RenderCancel => Act::CancelRender,
            C::RenderSettings => Act::Open(Panel::Render),
            C::QueueRender => Act::RenderQueue,
        };
        // Done with the next frame, once the chat is closed.
        s.pending.push(act);
        Flow::Cancel
    }

    pub(crate) fn on_login(&self, host: &dyn ClientHost, _: &ClientPlayerLoggingInEvent) {
        if host.replay_state().is_none() {
            let mut s = self.state();
            s.recorder.session = Some(false);
            // Playing now: no render waits for a replay to open.
            if s.request == 0 {
                s.queue_running = false;
            }
            s.ask_name = None;
        }
    }

    pub(crate) fn on_logout(&self, host: &mut dyn ClientHost, _: &ClientPlayerLoggingOutEvent) {
        let mut guard = self.state();
        let s = &mut *guard;
        if s.recorder.session.take().is_some() && !s.recorder.id.is_empty() {
            // Stopped here, the file is finished in the background; leaving ends it anyway.
            let _ = host.recording_stop();
            self.keep_markers(host, s);
        }
    }

    /// The viewer opens from the main menu too, where key mappings don't act.
    pub(crate) fn on_input(&self, host: &mut dyn ClientHost, event: &InputKeyEvent<'_>) {
        if event.action != KeyAction::Press || host.playing() || host.mod_screen().is_some() {
            return;
        }
        let bound = host.mod_key(ID, "viewer").is_some_and(|k| k.0 == event.key);
        let mut s = self.state();
        if bound && s.loaded && s.replay.is_none() && host.mod_screen_open(ID) {
            s.close_panel();
            s.refresh = true;
        }
    }

    pub(crate) fn on_tick(&self, host: &mut dyn ClientHost, _: &ClientTickPreEvent) {
        let mut guard = self.state();
        let s = &mut *guard;
        if !s.loaded {
            let Some(library) = Library::load(host) else {
                return;
            };
            s.loaded = true;
            s.library = library;
            s.settings = s.library.settings.clone();
            self.read_options(host, s);
            s.mail.send(host, Want::Hello);
        }
        self.watch_recording(host, s);
        self.read_mail(host, s);
        self.offer_name(host, s);
        if s.replay.is_none() {
            // Buttons of the game's menus, where no frame of the mod's own screen is drawn.
            for act in std::mem::take(&mut s.pending) {
                self.act(host, s, act);
            }
        }
        let viewer = host.consume_click(ID, "viewer");
        let record = host.consume_click(ID, "record");
        let marker = host.consume_click(ID, "marker");
        if s.replay.is_some() {
            if viewer {
                s.hidden = false;
            }
            // The game closes the screen when a seek backwards rebuilds the world.
            if !s.hidden && host.mod_screen().is_none() && host.current_screen().is_none() {
                host.mod_screen_open(ID);
            }
        } else {
            if viewer && Self::open_screen(host) {
                s.refresh = true;
                s.close_panel();
            }
            if record {
                self.act(host, s, Act::Record);
            }
            if marker && host.recording_status().active {
                self.add_marker(host, s, None);
            }
        }
        if s.refresh {
            s.refresh = false;
            s.recordings = host.recordings();
            let last = s.recordings.len().saturating_sub(1) / s.rows.max(1);
            s.page = s.page.min(last);
            let there: std::collections::BTreeSet<_> = s.recordings.iter().map(|r| &r.id).collect();
            s.marked.retain(|id| there.contains(id));
            if s.picked.as_ref().is_some_and(|id| !there.contains(id)) {
                s.picked = None;
            }
        }
        let listing = s.replay.is_none() || s.panel == Some(Panel::Viewer);
        if listing && host.mod_screen() == Some(ID) {
            self.load_thumbnails(host, s);
        }
        let now = host.millis();
        let due = |r: &Replay| r.unsaved.is_some_and(|t| now.saturating_sub(t) >= SAVE_AFTER);
        if s.drag.is_none() && !s.rendering() && s.replay.as_ref().is_some_and(due) {
            self.save_project(host, s);
        }
    }

    pub(crate) fn on_replay_opened(
        &self,
        host: &mut dyn ClientHost,
        event: &ReplayOpenedEvent<'_>,
    ) {
        let mut guard = self.state();
        let s = &mut *guard;
        s.request = 0;
        s.close_panel();
        s.hidden = false;
        s.pending.clear();
        // A project that can't be read is not an empty one: it is never written over.
        let project = match host.replay_read_mod_data() {
            Ok(None) => Some(Project::default()),
            Ok(Some(data)) => serde_json::from_slice(&data).ok(),
            Err(_) => None,
        };
        let mut r = Replay::new(event.recording.into(), event.duration_ms, project);
        let mut markers = host.replay_markers().unwrap_or_default();
        if let Some(waiting) = s.library.markers.remove(event.recording) {
            markers.extend(waiting.into_iter().map(|(t, n)| ReplayMarker::new(t, n)));
            markers.sort_by_key(|m| m.time_ms);
            if host.replay_replace_markers(markers.clone()).is_ok() {
                s.library.save(host);
            }
        }
        r.set_markers(markers);
        s.replay = Some(r);
        self.read_options(host, s);
        if s.queue_running {
            self.next_in_queue(host, s);
        }
    }

    pub(crate) fn on_open_failed(
        &self,
        host: &mut dyn ClientHost,
        event: &ReplayOpenFailedEvent<'_>,
    ) {
        let mut guard = self.state();
        let s = &mut *guard;
        if event.request == s.request {
            s.request = 0;
            s.queue_running = false;
            self.tell(host, s, replay_error(event.error), &[]);
        }
    }

    pub(crate) fn on_replay_closed(&self, host: &mut dyn ClientHost, _: &ReplayClosedEvent<'_>) {
        let mut guard = self.state();
        let s = &mut *guard;
        if let Some(job) = s.replay.as_mut().and_then(|r| r.job.as_mut()) {
            job.finish();
            if self.write_files(host, s) {
                self.end_render(host, s, Some("genmc_replay.error.closed"));
            }
        }
        s.replay = None;
        if s.request == 0 {
            // Not the queue's own change of replays: nothing may start to render later.
            s.queue_running = false;
        }
        s.close_panel();
        s.pending.clear();
        s.items.clear();
        s.looking = false;
        s.free_look = false;
        s.want_thumbnail = false;
        s.refresh = true;
    }

    pub(crate) fn on_picture(
        &self,
        host: &mut dyn ClientHost,
        event: &mut ScreenshotEvent<'_>,
    ) -> Flow {
        let mut guard = self.state();
        let s = &mut *guard;
        let (w, h) = (event.image.width, event.image.height);
        let job = s.replay.as_mut().and_then(|r| r.job.as_mut());
        if let Some(job) = job.filter(|j| j.expects_picture()) {
            job.picture(w, h, std::mem::take(&mut event.image.rgba));
        } else if std::mem::take(&mut s.want_thumbnail) {
            let Some(id) = s.replay.as_ref().map(|r| r.id.clone()) else {
                return Flow::Continue;
            };
            let small = store::thumbnail(w as usize, h as usize, &event.image.rgba);
            event.image.rgba = Vec::new();
            s.thumbs.remove(&id);
            let key = match store::save_thumbnail(host, &id, &small) {
                Ok(()) => "genmc_replay.thumbnail.saved",
                Err(key) => key,
            };
            self.tell(host, s, key, &[]);
        } else {
            return Flow::Continue;
        }
        // The mod took the picture for itself: no file and no chat line.
        *event.message = Some(Text::literal(""));
        Flow::Cancel
    }

    // ---- the screen ----

    pub(crate) fn on_screen(&self, host: &dyn ClientHost, event: &mut ScreenRenderPostEvent<'_>) {
        if host.mod_screen() != Some(ID) {
            return;
        }
        let size = event.draw.size();
        let mouse = event.screen.mouse;
        let mut guard = self.state();
        let s = &mut *guard;
        s.size = size;
        s.rows = pages::rows(size[1]);
        if s.want_thumbnail {
            return;
        }
        s.items = pages::build(s, host, size, mouse);
        let blink = host.millis() / 500 % 2 == 0;
        ui::draw(&s.items, &mut *event.draw, mouse, blink);
    }

    pub(crate) fn on_press(
        &self,
        host: &dyn ClientHost,
        event: &ScreenMouseButtonPressedPreEvent<'_>,
    ) -> Flow {
        if host.mod_screen() != Some(ID) {
            return Flow::Continue;
        }
        let mut guard = self.state();
        let s = &mut *guard;
        let (at, now) = (event.screen.mouse, host.millis());
        let act = ui::hit(&s.items, at);
        if event.button == 0 {
            if !matches!(act, Some(Act::Focus(_))) {
                s.focus = None;
            }
            s.touched = Some((now, at, 0.0));
            if let Some(act) = act {
                s.press(act, at, now);
            } else if s.options.touch && s.in_replay() && !s.rendering() && !s.over(at) {
                s.drag = Some(state::Drag::Look(at));
            }
        } else if event.button == 1 && s.in_replay() && !s.rendering() {
            let (time, keys) = (state::time_rect(s.size), state::keys_rect(s.size));
            let (replay, reach) = (s.replay.as_ref(), s.reach());
            let next = match act {
                Some(Act::Timeline) => replay
                    .and_then(|r| r.marker_at(time, at, reach))
                    .map(Act::JumpMarker),
                Some(Act::Keys) => replay
                    .and_then(|r| r.key_at(keys, at, reach))
                    .map(|(row, t)| Act::Jump(row, t)),
                None if !s.over(at) => {
                    s.look_from = Some((now, 0.0));
                    Some(Act::Grab(true))
                }
                _ => None,
            };
            s.pending.extend(next);
        }
        Flow::Cancel
    }

    pub(crate) fn on_release(
        &self,
        host: &dyn ClientHost,
        event: &ScreenMouseButtonReleasedPreEvent<'_>,
    ) -> Flow {
        if host.mod_screen() != Some(ID) {
            return Flow::Continue;
        }
        let mut guard = self.state();
        let s = &mut *guard;
        if event.button == 0 {
            s.released(host.millis());
            if let Some(r) = s.replay.as_mut()
                && r.project.timeline != r.history.now
            {
                self.edited(host, r);
            }
        } else if event.button == 1
            && let Some((since, moved)) = s.look_from.take()
        {
            if !s.free_look {
                s.pending.push(Act::Grab(false));
            }
            // A short press that didn't turn the camera is a click on what is there.
            if host.millis().saturating_sub(since) < 300 && moved < 6.0 {
                let at = if s.free_look {
                    s.size.map(|v| v / 2.0)
                } else {
                    event.screen.mouse
                };
                s.pending.push(Act::SpectateAt(at));
            }
        }
        Flow::Cancel
    }

    pub(crate) fn on_drag(
        &self,
        host: &dyn ClientHost,
        event: &ScreenMouseDraggedPreEvent<'_>,
    ) -> Flow {
        if host.mod_screen() == Some(ID) && self.state().dragged(event.screen.mouse) {
            Flow::Cancel
        } else {
            Flow::Continue
        }
    }

    pub(crate) fn on_scroll(
        &self,
        host: &dyn ClientHost,
        event: &ScreenMouseScrolledPreEvent<'_>,
    ) -> Flow {
        if host.mod_screen() != Some(ID) {
            return Flow::Continue;
        }
        let mut guard = self.state();
        let s = &mut *guard;
        let steps = event.scroll[1];
        if s.replay.is_none() || s.panel == Some(Panel::Viewer) {
            s.pending.push(Act::PageBy(-(steps.signum() as i32)));
        } else if s.in_replay() && !s.rendering() {
            let over_keys = ui::inside(event.screen.mouse, state::keys_rect(s.size));
            let looking = s.looking;
            let Some(r) = s.replay.as_mut() else {
                return Flow::Cancel;
            };
            if over_keys && !looking {
                r.zoom(if steps > 0.0 { 0.8 } else { 1.25 });
            } else {
                let speed = r.flight.adjust_speed(steps);
                let text = translate(host, "genmc_replay.camera.speed");
                s.say(fill(&text, &[format!("{speed:.1}")]), host.millis());
            }
        }
        Flow::Cancel
    }

    pub(crate) fn on_char(&self, host: &dyn ClientHost, event: &ScreenCharTypedPreEvent<'_>) -> Flow {
        if host.mod_screen() != Some(ID) {
            return Flow::Continue;
        }
        let mut guard = self.state();
        let s = &mut *guard;
        if let Some(field) = s.focus.and_then(|i| s.fields.get_mut(i))
            && !event.c.is_control()
            && field.text.chars().count() < 240
        {
            field.text.push(event.c);
        }
        Flow::Cancel
    }

    pub(crate) fn on_key(&self, host: &dyn ClientHost, event: &ScreenKeyPressedPreEvent<'_>) -> Flow {
        if host.mod_screen() != Some(ID) {
            return Flow::Continue;
        }
        let mut guard = self.state();
        let s = &mut *guard;
        let (key, modifiers) = (event.key, event.modifiers);
        if key == "key.keyboard.escape" {
            let act = match &s.replay {
                Some(r) if s.panel.is_none() && r.rendering() => Act::PauseRender,
                Some(_) if s.panel.is_none() && s.looking => {
                    s.free_look = false;
                    Act::Grab(false)
                }
                Some(_) if s.panel.is_none() => Act::Open(Panel::Menu),
                _ => Act::Close,
            };
            s.pending.push(act);
            return Flow::Cancel;
        }
        let viewer = host.mod_key(ID, "viewer").is_some_and(|k| k.0 == key);
        if s.panel.is_none() && s.replay.is_none() && viewer {
            s.pending.push(Act::Close);
        } else if s.panel.is_some() {
            Self::key_in_panel(s, key, modifiers);
        } else if s.replay.is_some()
            && !s.rendering()
            && !event.repeat
            && let Some(act) = self.key_act(host, s, key, modifiers)
        {
            if let Act::Grab(on) = act {
                s.free_look = on;
            }
            s.pending.push(act);
        }
        Flow::Cancel
    }

    fn key_in_panel(s: &mut state::State, key: &str, modifiers: u32) {
        let command = modifiers & COMMAND != 0;
        let count = s.fields.len();
        match key {
            "key.keyboard.tab" if count > 0 => {
                let by = if modifiers & SHIFT != 0 { count - 1 } else { 1 };
                s.focus = Some(s.focus.map_or(0, |i| (i + by) % count));
                return;
            }
            "key.keyboard.enter" | "key.keyboard.keypad.enter" => {
                let act = match &s.panel {
                    Some(Panel::Rename(id)) => Act::Rename(id.clone()),
                    Some(Panel::Presets) => Act::PresetSave,
                    Some(Panel::Cut(id)) => Act::Cut(id.clone()),
                    Some(Panel::Render) => Act::Render,
                    Some(Panel::Key(..) | Panel::EditMarker(_)) => Act::Save,
                    _ => Act::Nothing,
                };
                s.pending.push(act);
                return;
            }
            _ => {}
        }
        let Some(f) = s.focus.and_then(|i| s.fields.get_mut(i)) else {
            return;
        };
        match key {
            "key.keyboard.backspace" if command => f.text.clear(),
            "key.keyboard.backspace" => {
                f.text.pop();
            }
            _ => {}
        }
    }

    // ---- the picture ----

    pub(crate) fn on_camera(&self, host: &dyn ClientHost, event: &mut CameraPoseEvent<'_>) {
        let mut guard = self.state();
        let s = &mut *guard;
        if s.replay.is_none() {
            return;
        }
        let partial = event.partial;
        s.game_view = Some((*event.position, event.yaw, event.pitch));
        let game = (
            *event.position,
            [f64::from(event.yaw), f64::from(event.pitch), 0.0],
        );
        let now = host.millis();
        let since = s.last_frame.replace(now);
        let seconds = since.map_or(0.0, |t| now.saturating_sub(t) as f64 / 1000.0);
        let mut turn = [0.0; 2];
        if s.looking {
            let motion = host.mod_screen_mouse_motion(ID);
            if let (Some(a), Some(b)) = (s.motion, motion) {
                turn = [b[0] - a[0], b[1] - a[1]];
            }
            s.motion = motion;
            if let Some(look) = &mut s.look_from {
                look.1 += turn[0].abs() + turn[1].abs();
            }
        }
        let (fov, held) = (s.fov, s.flying.map(f64::from));
        let steering = match host.mod_screen() {
            Some(id) => id == ID && s.panel.is_none(),
            None => host.current_screen().is_none(),
        };
        let Some(r) = s.replay.as_mut() else { return };
        if std::mem::take(&mut r.place) {
            r.flight.place(game.0, game.1);
        }
        let seen = |pose: Option<Pose>| match pose {
            Some(Pose::Free { position, rotation }) => (position, rotation),
            Some(Pose::Spectate(id)) => eye_of(host, id, partial).unwrap_or(game),
            None => game,
        };
        let pose = Self::path_pose(r);
        if let Some(job) = r.job.as_mut() {
            if job.filming() {
                let (position, a) = seen(pose);
                let base = Camera {
                    position,
                    yaw: a[0] as f32,
                    pitch: a[1] as f32,
                    roll: a[2] as f32,
                    fov,
                };
                let c = job.camera(base, host.window_size().unwrap_or([1280, 720]));
                *event.position = c.position;
                (event.yaw, event.pitch) = (c.yaw, c.pitch);
                r.flight.roll = f64::from(c.roll);
            }
            return;
        }
        let (position, a) = if r.playing.is_some() {
            seen(pose)
        } else {
            match r.eye {
                Eye::Player => return,
                Eye::Entity(id) => {
                    let Some(pose) = eye_of(host, id, partial) else {
                        // It is gone: the camera stays where it last was.
                        r.eye = Eye::Free;
                        return;
                    };
                    pose
                }
                Eye::Free => {
                    let f = &mut r.flight;
                    f.turn(turn[0] * DEGREES_PER_MOTION, turn[1] * DEGREES_PER_MOTION);
                    let down = |k: &str| steering && !k.is_empty() && host.is_key_down(k);
                    let axis = |plus: &str, minus: &str| {
                        f64::from(u8::from(down(plus))) - f64::from(u8::from(down(minus)))
                    };
                    let keys = Keys {
                        forward: axis("key.keyboard.w", "key.keyboard.s") + held[0],
                        right: axis("key.keyboard.d", "key.keyboard.a") + held[1],
                        up: axis("key.keyboard.space", "key.keyboard.left.shift") + held[2],
                    };
                    f.fly(keys, seconds);
                    let bound = |id: &str| host.mod_key(ID, id).map(|k| k.0).unwrap_or_default();
                    let roll = axis(&bound("roll_clockwise"), &bound("roll_counterclockwise"));
                    let slow = down("key.keyboard.left.control");
                    f.roll += roll * seconds.min(0.25) * if slow { 6.0 } else { 40.0 };
                    (f.position.to_array(), [f.yaw, f.pitch, f.roll])
                }
            }
        };
        if r.playing.is_some() || r.eye != Eye::Free {
            r.flight.place(position, a);
        }
        *event.position = position;
        (event.yaw, event.pitch) = (a[0] as f32, a[1] as f32);
    }

    /// The picture is not the recorded player's own view.
    fn away(r: &Replay) -> bool {
        r.eye != Eye::Player || r.rendering() || r.playing.is_some()
    }

    pub(crate) fn on_roll(&self, event: &mut CameraRollEvent) {
        if let Some(r) = self.state().replay.as_ref().filter(|r| Self::away(r)) {
            event.roll = r.flight.roll as f32;
        }
    }

    pub(crate) fn on_fov(&self, event: &mut ComputeFovEvent) {
        let mut s = self.state();
        // The render's own angle is worked out from this one, so it is kept as it comes.
        s.fov = event.degrees;
        let job = s.replay.as_ref().and_then(|r| r.job.as_ref());
        if let Some(fov) = job.and_then(|j| j.fov()) {
            event.degrees = fov;
        }
    }

    pub(crate) fn on_detached(&self, _: &CameraDetachedEvent) -> Option<bool> {
        // The recorded player is drawn while the camera isn't theirs.
        let s = self.state();
        s.replay.as_ref().filter(|r| Self::away(r)).map(|_| true)
    }

    pub(crate) fn on_hand(&self, _: &RenderHandEvent<'_, '_>) -> Flow {
        if self.state().replay.as_ref().is_some_and(Self::away) {
            Flow::Cancel
        } else {
            Flow::Continue
        }
    }

    pub(crate) fn on_turn(&self, event: &PlayerTurnEvent) -> Flow {
        // The interface is hidden and the mouse is the game's: it turns the camera.
        let mut s = self.state();
        match s.replay.as_mut().filter(|r| r.eye == Eye::Free) {
            Some(r) => {
                let k = DEGREES_PER_MOTION;
                r.flight.turn(event.xo * k, event.yo * k);
                Flow::Cancel
            }
            None => Flow::Continue,
        }
    }

    pub(crate) fn on_living(&self, host: &dyn ClientHost, event: &RenderLivingPreEvent<'_>) -> Flow {
        let s = self.state();
        let Some(r) = &s.replay else {
            return Flow::Continue;
        };
        let id = event.entity.id;
        let through = Self::path_pose(r) == Some(Pose::Spectate(id))
            || (r.job.is_none() && r.playing.is_none() && r.eye == Eye::Entity(id));
        let hidden = !r.project.hidden.is_empty()
            && event.entity.kind == "minecraft:player"
            && host
                .entity(id)
                .and_then(|e| e.name(host))
                .is_some_and(|n| r.project.hidden.contains(&n));
        if through || hidden {
            Flow::Cancel
        } else {
            Flow::Continue
        }
    }

    pub(crate) fn on_name_tag(&self, event: &mut RenderNameTagEvent<'_>) {
        let s = self.state();
        let job = s.replay.as_ref().and_then(|r| r.job.as_ref());
        if job.is_some_and(|j| !j.task.settings.name_tags) {
            event.visible = false;
        }
    }

    pub(crate) fn on_fog_color(&self, event: &mut ComputeFogColorEvent<'_>) {
        if let Some(sky) = self.sky() {
            *event.rgb = sky;
        }
    }

    pub(crate) fn on_fog(&self, event: &mut RenderFogEvent<'_>) {
        if let Some([r, g, b]) = self.sky() {
            // The fog takes the whole sky and the clouds, and leaves the world alone.
            let far = 1.0e6;
            event.fog.color = [r, g, b, 1.0];
            event.fog.environmental_start = far;
            event.fog.environmental_end = far * 2.0;
            event.fog.render_distance_start = far;
            event.fog.render_distance_end = far * 2.0;
            event.fog.sky_end = 0.01;
            event.fog.cloud_end = 0.01;
        }
    }

    pub(crate) fn on_hud(&self, host: &dyn ClientHost) -> Flow {
        let s = self.state();
        let Some(r) = &s.replay else {
            return Flow::Continue;
        };
        let shown = match &r.job {
            Some(job) => job.task.settings.hud,
            None => {
                let typing = host.mod_screen().is_none() && host.current_screen().is_some();
                r.eye == Eye::Player || s.options.show_chat || typing
            }
        };
        if shown && !s.want_thumbnail {
            Flow::Continue
        } else {
            Flow::Cancel
        }
    }

    pub(crate) fn on_hud_drawn(&self, host: &dyn ClientHost, event: &mut RenderGuiPostEvent<'_>) {
        let s = self.state();
        if s.replay.is_some() {
            return;
        }
        let r = &s.recorder;
        let d = &mut *event.draw;
        if s.options.stats {
            d.text(&s.stats.text, [6.0, 18.0], ui::GREY, true);
        }
        if !r.active || !s.options.indicator {
            return;
        }
        let (key, color) = if s.recorder.paused {
            ("genmc_replay.recording.paused", ui::YELLOW)
        } else {
            ("genmc_replay.recording", ui::RED)
        };
        let text = format!("{} {}", translate(host, key), clock(r.elapsed));
        d.fill([6.0, 6.0, 7.0, 7.0], color);
        d.text(&text, [17.0, 6.0], ui::WHITE, true);
    }

    pub(crate) fn on_world(&self, host: &dyn ClientHost, event: &mut SubmitCustomGeometryEvent<'_>) {
        // The path shows with the interface, never in a video or a thumbnail.
        if host.mod_screen() != Some(ID) {
            return;
        }
        let mut guard = self.state();
        let s = &mut *guard;
        let (shown, interpolator) = (s.options.path_preview, s.options.interpolator);
        let Some(r) = s.replay.as_mut().filter(|r| !r.rendering()) else {
            return;
        };
        if !shown || s.want_thumbnail || r.playing.is_some() {
            return;
        }
        r.preview(interpolator);
        let Some(Preview { path, lines: parts, .. }) = &r.preview else {
            return;
        };
        let mut lines = Vec::new();
        let mut line = |a: [f64; 3], b: [f64; 3], color, width| {
            lines.push(WorldLine::new(a, b, color, width, WorldDepth::Tested));
        };
        for part in parts {
            for pair in part.windows(2) {
                line(pair[0], pair[1], 0xFFFF_3030, 2.0);
            }
        }
        for (at, k) in &r.history.now.position {
            let color = match (r.selected == Some((Row::Position, *at)), k.spectate) {
                (true, _) => 0xFFFF_FFFF,
                (_, Some(_)) => 0xFF55_AAFF,
                _ => 0xFFFF_D54A,
            };
            // A small camera: a cross for its body, and where it looks.
            let p = DVec3::from_array(k.position);
            for axis in [DVec3::X, DVec3::Y, DVec3::Z] {
                let (a, b) = (p - axis * 0.2, p + axis * 0.2);
                line(a.to_array(), b.to_array(), color, 3.0);
            }
            let to = p + ahead(k.rotation[0], k.rotation[1]) * 0.8;
            line(p.to_array(), to.to_array(), color, 2.0);
        }
        // Where the path has the camera at the cursor.
        if let Some(Pose::Free { position, rotation }) = path.pose(r.cursor) {
            let to = DVec3::from_array(position) + ahead(rotation[0], rotation[1]) * 1.2;
            line(position, to.to_array(), 0xFF5B_E07A, 3.0);
        }
        lines.truncate(4096);
        if !lines.is_empty() {
            let _ = event.draw.lines(&lines);
        }
    }
}
