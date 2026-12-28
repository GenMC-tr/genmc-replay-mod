//! Managing what was recorded and rendered: the settings page, deleting, renaming, cutting, and the
//! videos' own page, with the buttons that lead there from the game's menus.

use crate::mail::Want;
use crate::state::{Act, Field, Panel, State};
use crate::store::{self, CUT_END, CUT_START, SPLIT};
use crate::ui::{bytes, clock, exact, parse_time, translate};
use crate::{ID, ReplayMode};
use mod_api::{
    ClientHost, ConfigEntryKind, ConfigPath, ScreenWidget, ScreenWidgetsEvent, Text,
};

type Host<'a> = &'a mut dyn ClientHost;

/// How a setting is changed on the mod's own page.
#[derive(Clone, Copy)]
pub enum Kind {
    Toggle,
    /// The amounts a press goes through; the game's page takes any other.
    Steps(&'static [u32]),
    /// The names of the choices.
    Choice(&'static [&'static str]),
}

const MINUTES: &[u32] = &[0, 10, 30, 60, 120, 240, 600];
const MEGABYTES: &[u32] = &[0, 256, 512, 1024, 2048, 4096];
const CAMERAS: &[&str] = &["genmc_replay.camera.classic", "genmc_replay.camera.vanilla"];
const INTERPOLATORS: &[&str] = &[
    "genmc_replay.interpolator.catmull_rom",
    "genmc_replay.interpolator.cubic",
    "genmc_replay.interpolator.linear",
];

pub const OPTIONS: [(&str, Kind); 18] = [
    ("record.auto", Kind::Toggle),
    ("record.singleplayer", Kind::Toggle),
    ("record.server", Kind::Toggle),
    ("record.indicator", Kind::Toggle),
    ("record.notifications", Kind::Toggle),
    ("record.ask_name", Kind::Toggle),
    ("record.max_minutes", Kind::Steps(MINUTES)),
    ("record.max_mb", Kind::Steps(MEGABYTES)),
    ("record.stats", Kind::Toggle),
    ("replay.show_ips", Kind::Toggle),
    ("replay.camera", Kind::Choice(CAMERAS)),
    ("replay.interpolator", Kind::Choice(INTERPOLATORS)),
    ("replay.chat", Kind::Toggle),
    ("replay.path_preview", Kind::Toggle),
    ("replay.auto_sync", Kind::Toggle),
    ("replay.skip_cuts", Kind::Toggle),
    ("replay.touch", Kind::Toggle),
    ("render.low_memory", Kind::Toggle),
];

/// How a setting stands, for its button.
pub fn shown(host: &dyn ClientHost, key: &str, kind: Kind) -> String {
    match kind {
        Kind::Toggle => {
            let on = host.setting_bool(key).unwrap_or(false);
            translate(host, if on { "options.on" } else { "options.off" })
        }
        Kind::Steps(_) => format!("{}", host.setting_f64(key).unwrap_or(0.0)),
        Kind::Choice(names) => {
            let i = host.setting_choice(key).unwrap_or(0) as usize;
            translate(host, names[i.min(names.len() - 1)])
        }
    }
}

/// The next of `steps` after `now`, the first after the last.
fn step(steps: &[u32], now: f64) -> u32 {
    let next = steps.iter().find(|v| f64::from(**v) > now);
    *next.unwrap_or(&steps[0])
}

/// `1:00-1:30, 2:00-2:10` as moments; None when a part can't be read.
fn ranges(text: &str) -> Option<Vec<(u32, u32)>> {
    parts(text)
        .map(|part| {
            let (a, b) = part.split_once('-')?;
            let (a, b) = (parse_time(a)?, parse_time(b)?);
            (a < b).then_some((a, b))
        })
        .collect()
}

fn moments(text: &str) -> Option<Vec<u32>> {
    parts(text).map(parse_time).collect()
}

fn parts(text: &str) -> impl Iterator<Item = &str> {
    text.split([',', ';']).map(str::trim).filter(|p| !p.is_empty())
}

/// What to leave out of a recording: before its start, after its end, and between.
fn cuts(start: u32, end: u32, duration: u32, between: Vec<(u32, u32)>) -> Vec<(u32, u32)> {
    let mut cuts = between;
    if start > 0 {
        cuts.push((0, start));
    }
    if end < duration {
        cuts.push((end, duration));
    }
    cuts.sort_unstable();
    cuts
}

impl ReplayMode {
    /// Opens the mod's screen, from the pause menu too.
    pub(crate) fn open_screen(host: Host<'_>) -> bool {
        if host.current_screen().is_some_and(|s| s.id == "paused") {
            host.close_screen();
        }
        host.mod_screen_open(ID)
    }

    // ---- the game's menus ----

    pub(crate) fn on_widgets(&self, host: &dyn ClientHost, event: &mut ScreenWidgetsEvent<'_>) {
        let s = self.state();
        let mut add = |id: &str, key: &str, y: f32| {
            let label = Text::literal(translate(host, key));
            let rect = [6.0, y, 116.0, 20.0];
            event.widgets.push(ScreenWidget::button(id, label, rect));
        };
        match event.screen.id {
            "title" => add("viewer", "genmc_replay.menu.viewer", 6.0),
            "paused" => {
                add("viewer", "genmc_replay.menu.viewer", 20.0);
                if s.replay.is_some() || s.recorder.session.is_none() {
                    return;
                }
                let on = !s.recorder.id.is_empty();
                let key = if on {
                    "genmc_replay.record.stop"
                } else {
                    "genmc_replay.menu.record"
                };
                add("record", key, 42.0);
                if on {
                    let key = if s.recorder.paused {
                        "genmc_replay.menu.resume"
                    } else {
                        "genmc_replay.menu.pause"
                    };
                    add("pause", key, 64.0);
                }
            }
            _ => {}
        }
    }

    pub(crate) fn on_widget_click(&self, id: &str) -> Option<bool> {
        let act = match id {
            "viewer" => Act::Viewer,
            "record" => Act::Record,
            "pause" => Act::PauseRecording,
            _ => return None,
        };
        // Screens can't be opened from here: done with the next tick.
        self.state().pending.push(act);
        Some(true)
    }

    // ---- settings ----

    pub(crate) fn change_option(&self, host: Host<'_>, s: &mut State, i: usize) {
        let Some(&(key, kind)) = OPTIONS.get(i) else {
            return;
        };
        let value = match kind {
            Kind::Toggle => (!host.setting_bool(key).unwrap_or(false)).to_string(),
            Kind::Steps(steps) => step(steps, host.setting_f64(key).unwrap_or(0.0)).to_string(),
            Kind::Choice(names) => {
                let now = host.setting_choice(key).unwrap_or(0) as usize;
                ((now + 1) % names.len()).to_string()
            }
        };
        host.set_setting(ID, key, &value);
        // The game tells of changes on its own page only.
        self.read_options(host, s);
    }

    // ---- recordings ----

    /// What the buttons under the list act on: the ticked recordings, else the picked one.
    pub(crate) fn chosen(s: &State) -> Vec<String> {
        if s.marked.is_empty() {
            s.picked.iter().cloned().collect()
        } else {
            s.marked.iter().cloned().collect()
        }
    }

    pub(crate) fn remove(&self, host: Host<'_>, s: &mut State, ids: Vec<String>) {
        if s.mail.works {
            let want = Want::Delete { recordings: ids };
            return self.ask_game(host, s, want);
        }
        s.library.removed.extend(ids);
        s.library.save(host);
        s.picked = None;
        s.marked.clear();
        self.open_panel(host, s, Panel::Viewer);
    }

    pub(crate) fn rename(&self, host: Host<'_>, s: &mut State, id: String, name: String) {
        if s.mail.works && !name.is_empty() && name != id {
            let want = Want::Rename {
                recording: id,
                name,
            };
            return self.ask_game(host, s, want);
        }
        if name.is_empty() || name == id {
            s.library.names.remove(&id);
        } else {
            s.library.names.insert(id, name);
        }
        s.library.save(host);
        self.open_panel(host, s, Panel::Viewer);
    }

    fn ask_game(&self, host: Host<'_>, s: &mut State, want: Want) {
        let slow = matches!(want, Want::Edit { .. });
        let sent = s.mail.send(host, want);
        self.open_panel(host, s, Panel::Viewer);
        if !sent {
            self.tell(host, s, "genmc_replay.error.busy", &[]);
        } else if slow {
            self.tell(host, s, "genmc_replay.edit.running", &[]);
        }
    }

    /// The fields to cut a recording by, with what its cut and split markers say already in them.
    pub(crate) fn cut_fields(s: &State, id: &str) -> Vec<Field> {
        let open = s.replay.as_ref().filter(|r| r.id == id);
        let (duration, markers): (u32, Vec<(u32, &str)>) = match open {
            Some(r) => {
                let named = r.markers.iter().map(|m| (m.time_ms, m.label.as_str()));
                (r.duration, named.collect())
            }
            None => {
                let info = s.recordings.iter().find(|r| r.id == id);
                let kept = s.library.markers.get(id);
                let named = kept.into_iter().flatten().map(|(t, n)| (*t, n.as_str()));
                (info.map_or(0, |r| r.duration_ms), named.collect())
            }
        };
        let between: Vec<String> = store::cuts(&markers, duration)
            .into_iter()
            .map(|(a, b)| format!("{}-{}", exact(a), exact(b)))
            .collect();
        let splits: Vec<String> = markers
            .iter()
            .filter(|m| m.1 == SPLIT)
            .map(|m| exact(m.0))
            .collect();
        let field = |label, text| Field { label, text };
        vec![
            field("genmc_replay.cutter.from", exact(0)),
            field("genmc_replay.cutter.to", exact(duration)),
            field("genmc_replay.cutter.cuts", between.join(", ")),
            field("genmc_replay.cutter.splits", splits.join(", ")),
            field("genmc_replay.edit.name", s.library.name(id).to_owned()),
        ]
    }

    pub(crate) fn cut(&self, host: Host<'_>, s: &mut State, id: String) {
        let open = s.replay.as_ref().filter(|r| r.id == id).map(|r| r.duration);
        let listed = s.recordings.iter().find(|r| r.id == id).map(|r| r.duration_ms);
        let read = (
            parse_time(s.field(0)),
            parse_time(s.field(1)),
            ranges(s.field(2)),
            moments(s.field(3)),
        );
        let (Some(from), Some(to), Some(between), Some(splits)) = read else {
            return self.tell(host, s, "genmc_replay.error.value", &[]);
        };
        let duration = open.or(listed).unwrap_or(to);
        let cuts = cuts(from, to, duration, between);
        if cuts.is_empty() && splits.is_empty() {
            return self.tell(host, s, "genmc_replay.error.nothing", &[]);
        }
        let name = match s.field(4).trim() {
            "" => id.clone(),
            name => name.to_owned(),
        };
        let want = Want::Edit {
            recording: id,
            name,
            cuts,
            splits,
        };
        self.ask_game(host, s, want);
    }

    /// The game's answers, once a tick.
    pub(crate) fn read_mail(&self, host: Host<'_>, s: &mut State) {
        let Some((want, answer)) = s.mail.poll(host) else {
            return;
        };
        let done = match answer {
            Err(_) if want == Want::Hello => return,
            Err(key) => return self.tell(host, s, key, &[]),
            Ok(done) => done,
        };
        s.refresh = true;
        match want {
            Want::Hello => {}
            Want::Delete { recordings } => {
                for id in &recordings {
                    s.library.forget(id);
                    s.thumbs.remove(id);
                    store::remove_thumbnail(host, id);
                }
                s.library.save(host);
                s.picked = None;
                s.marked.clear();
                let count = recordings.len().to_string();
                self.tell(host, s, "genmc_replay.viewer.removed", &[count]);
            }
            Want::Rename { recording, .. } => {
                let Some(to) = done.into_iter().next() else {
                    return;
                };
                s.library.renamed(&recording, &to);
                s.library.save(host);
                if let Some(rgba) = store::load_thumbnail(host, &recording) {
                    let _ = store::save_thumbnail(host, &to, &rgba);
                    store::remove_thumbnail(host, &recording);
                }
                s.thumbs.remove(&recording);
                s.marked.remove(&recording);
                self.tell(host, s, "genmc_replay.viewer.renamed", std::slice::from_ref(&to));
                s.picked = Some(to);
            }
            Want::Edit { .. } => {
                let count = done.len().to_string();
                s.picked = done.into_iter().next();
                self.tell(host, s, "genmc_replay.edit.done", &[count]);
            }
        }
    }

    /// Offers to name the last recording once its player is back at the title.
    pub(crate) fn offer_name(&self, host: Host<'_>, s: &mut State) {
        if s.ask_name.is_none() || s.recorder.finalizing || s.recorder.session.is_some() {
            return;
        }
        if host.current_screen().is_none_or(|v| v.id != "title") {
            return;
        }
        let Some(id) = s.ask_name.take().filter(|_| s.options.ask_name) else {
            return;
        };
        s.recordings = host.recordings();
        if s.recordings.iter().any(|r| r.id == id) {
            s.picked = Some(id.clone());
            self.act(host, s, Act::AskRename(id));
        }
    }

    // ---- videos ----

    pub(crate) fn list_videos(&self, host: &dyn ClientHost, s: &mut State) {
        s.videos.clear();
        let list = |path: &str| {
            let path = ConfigPath::new(path).ok();
            path.and_then(|p| host.data_files().list(&p, None, 256).ok())
                .unwrap_or_default()
        };
        for folder in list("videos") {
            if folder.stat.kind != ConfigEntryKind::Folder {
                continue;
            }
            // The first 256 files of a long picture sequence are enough to tell it is big.
            let files = list(&format!("videos/{}", folder.name));
            if !files.is_empty() {
                let size = files.iter().map(|f| f.stat.len).sum();
                s.videos.push((folder.name, size, files.len()));
            }
        }
    }

    /// Deletes a video's files, a few each frame: `Act::RemoveVideo` asks again for the rest.
    pub(crate) fn remove_video(&self, host: Host<'_>, s: &mut State, name: &str) {
        let folder = format!("videos/{name}");
        let files = ConfigPath::new(&folder)
            .ok()
            .and_then(|p| host.data_files().list(&p, None, 64).ok())
            .unwrap_or_default();
        let left = files.len() == 64;
        for file in files {
            let path = ConfigPath::new(&format!("{folder}/{}", file.name));
            if path.is_ok_and(|p| host.data_files().delete(&p).is_err()) {
                self.open_panel(host, s, Panel::Videos);
                return self.tell(host, s, "genmc_replay.error.write", &[]);
            }
        }
        if left {
            s.pending.push(Act::RemoveVideo(name.to_owned()));
        } else {
            self.open_panel(host, s, Panel::Videos);
        }
    }
}

/// How the game runs with and without a recording, shown over the world when asked for.
#[derive(Default)]
pub struct Stats {
    frames: u32,
    since: u64,
    last: u64,
    longest: u64,
    /// Frames a second without and with a recording, smoothed.
    fps: [f64; 2],
    size: u64,
    recording: bool,
    pub text: String,
}

impl Stats {
    /// Called every frame.
    pub fn frame(&mut self, now: u64, recording: bool, size: u64) {
        if self.last > 0 {
            self.longest = self.longest.max(now.saturating_sub(self.last));
        }
        self.last = now;
        self.frames += 1;
        if recording != self.recording {
            // No second counts for both.
            self.recording = recording;
            (self.frames, self.longest, self.since, self.size) = (0, 0, now, size);
        }
        let passed = now.saturating_sub(self.since);
        if passed < 1000 {
            return;
        }
        // The first second, or one after a pause, says nothing.
        if self.since > 0 && passed < 2000 {
            let seconds = passed as f64 / 1000.0;
            let fps = f64::from(self.frames) / seconds;
            let kept = &mut self.fps[usize::from(recording)];
            *kept = if *kept == 0.0 { fps } else { *kept * 0.9 + fps * 0.1 };
            let rate = size.saturating_sub(self.size) as f64 / seconds;
            let [without, with] = self.fps.map(|v| match v {
                0.0 => "-".to_owned(),
                v => format!("{v:.0}"),
            });
            self.text = format!(
                "{fps:.0} FPS, max {} ms | REC on {with} / off {without} FPS | {}, {}/s",
                self.longest,
                bytes(size),
                bytes(rate as u64),
            );
        }
        (self.frames, self.longest, self.since, self.size) = (0, 0, now, size);
    }
}

/// `3:20 / 12:00`: how long a render took and still takes.
pub fn estimate((spent, left): (u64, u64)) -> [String; 2] {
    [clock(spent), clock(left)]
}

/// The marker a menu entry sets.
pub const MARKS: [(&str, &str); 3] = [
    ("genmc_replay.cut.start", CUT_START),
    ("genmc_replay.cut.end", CUT_END),
    ("genmc_replay.cut.split", SPLIT),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cuts_read_as_typed() {
        assert_eq!(
            ranges("1:00-1:30, 2:00 - 2:10"),
            Some(vec![(60_000, 90_000), (120_000, 130_000)])
        );
        assert_eq!(ranges(""), Some(Vec::new()));
        assert_eq!(ranges("2:00-1:00"), None);
        assert_eq!(moments("0:05; 7.5"), Some(vec![5000, 7500]));
        assert_eq!(moments("x"), None);
        assert_eq!(
            cuts(1000, 9000, 10_000, vec![(4000, 5000)]),
            [(0, 1000), (4000, 5000), (9000, 10_000)]
        );
        assert!(cuts(0, 10_000, 10_000, Vec::new()).is_empty());
    }

    #[test]
    fn steps_go_round() {
        assert_eq!(step(MINUTES, 0.0), 10);
        assert_eq!(step(MINUTES, 45.0), 60);
        assert_eq!(step(MINUTES, 600.0), 0);
    }

    #[test]
    fn stats_tell_recording_apart() {
        let mut stats = Stats::default();
        for i in 1..=250u64 {
            stats.frame(i * 10, false, 0);
        }
        for i in 251..=450u64 {
            stats.frame(i * 10 * 2 - 2500, true, i * 1024);
        }
        assert!(stats.fps[0] > 95.0 && stats.fps[1] < 60.0, "{:?}", stats.fps);
        assert!(stats.text.contains("REC on 50 / off 100"), "{}", stats.text);
    }
}
