//! How each page looks: ReplayMod's overlay, viewer, keyframe editor, render settings and lists.

use crate::manage::{self, MARKS, OPTIONS};
use crate::state::{
    Act, BAR_H, Eye, Option_, Panel, Replay, State, TIMELINE_MS, keys_rect, part_of, speed_rect,
    time_rect,
};
use crate::store::{CUT_END, CUT_START, SPLIT, THUMB, short};
use crate::timeline::Row;
use crate::ui::{
    GREEN, GREY, Item, PANEL, Page, RED, WHITE, YELLOW, bytes, clock, date, exact, inside,
};
use mod_api::ClientHost;

type P<'a> = Page<'a, Act>;

const POSITION: u32 = 0xFFFF_5555;
const TIME: u32 = 0xFF55_FF7F;
const SPECTATOR: u32 = 0xFF55_AAFF;

pub fn build(s: &State, host: &dyn ClientHost, size: [f32; 2], mouse: [f32; 2]) -> Vec<Item<Act>> {
    let mut p = Page::new(host, size);
    if let Some(r) = &s.replay {
        if r.job.as_ref().is_some_and(|j| !j.paused) && s.panel.is_none() {
            // Whatever is drawn now would be in the video.
            return Vec::new();
        }
        if r.job.is_some() {
            if s.panel.is_none() {
                rendering(&mut p, r, host.millis());
            }
        } else {
            overlay(&mut p, s, r, mouse);
        }
    }
    match &s.panel {
        None if s.replay.is_none() => viewer(&mut p, s),
        None => {}
        Some(Panel::Viewer) => viewer(&mut p, s),
        Some(Panel::Rename(id)) => {
            form(&mut p, s, "genmc_replay.viewer.rename", Act::Rename(id.clone()));
        }
        Some(Panel::Remove(ids)) => {
            let names = match ids.as_slice() {
                [id] => format!("\"{}\"", s.library.name(id)),
                ids => p.fmt("genmc_replay.viewer.several", &[ids.len().to_string()]),
            };
            let how = if s.mail.works {
                "genmc_replay.viewer.remove.file"
            } else {
                "genmc_replay.viewer.remove.text"
            };
            let lines = [names, p.tr(how)];
            let key = "genmc_replay.viewer.remove";
            ask(&mut p, key, &lines, Act::Remove(ids.clone()));
        }
        Some(Panel::Cut(id)) => cutter(&mut p, s, id),
        Some(Panel::Settings) => settings(&mut p, host),
        Some(Panel::Videos) => videos(&mut p, s),
        Some(Panel::RemoveVideo(name)) => {
            let lines = [name.clone(), p.tr("genmc_replay.viewer.remove.file")];
            let key = "genmc_replay.viewer.remove";
            ask(&mut p, key, &lines, Act::RemoveVideo(name.clone()));
        }
        Some(Panel::Render) => render(&mut p, s),
        Some(Panel::Queue) => queue(&mut p, s),
        Some(Panel::Key(row, _)) => keyframe(&mut p, s, *row),
        Some(Panel::EditMarker(_)) => form(&mut p, s, "genmc_replay.edit.marker", Act::Save),
        Some(Panel::Presets) => presets(&mut p, s),
        Some(Panel::Players) => players(&mut p, s),
        Some(Panel::Clear) => {
            let text = p.tr("genmc_replay.clear.text");
            ask(&mut p, "genmc_replay.clear", &[text], Act::ClearKeys);
        }
        Some(Panel::Menu) => menu(&mut p, s),
        Some(Panel::CancelRender) => {
            let text = p.tr("genmc_replay.render.cancel.text");
            let key = "genmc_replay.render.cancel";
            ask(&mut p, key, &[text], Act::CancelRender);
        }
        Some(Panel::Rendered(folder)) => rendered(&mut p, folder),
    }
    if let Some((text, _)) = &s.message {
        let y = if s.replay.is_some() && s.panel.is_none() {
            BAR_H + 4.0
        } else {
            size[1] - 12.0
        };
        p.text([6.0, y], text, YELLOW);
    }
    p.items
}

fn overlay(p: &mut P, s: &State, r: &Replay, mouse: [f32; 2]) {
    let [w, h] = p.size;
    p.fill([0.0, 0.0, w, BAR_H], PANEL);

    // The replay: play, speed, timeline.
    let (glyph, key) = if r.paused {
        (">", "genmc_replay.play")
    } else {
        ("||", "genmc_replay.pause")
    };
    p.icon([4.0, 4.0, 20.0, 20.0], glyph, key, Act::PlayPause);
    let b = speed_rect();
    p.fill(b, 0xFF30_3340);
    let knob = b[0] + part_of(r.speed) * (b[2] - 8.0);
    p.fill([knob, b[1], 8.0, b[3]], 0xFF7A_8096);
    let text = p.fmt("genmc_replay.speed", &[format!("{}", r.speed)]);
    p.text([b[0] + 6.0, b[1] + 6.0], text, WHITE);
    p.items.push(Item::Area(b, Act::SpeedBar));

    let b = time_rect(p.size);
    p.fill(b, 0xFF1C_1E28);
    ticks(p, b, 0.0, f64::from(r.duration.max(1)));
    for &(from, to) in &r.cuts {
        let (x0, x1) = (r.replay_x(b, from), r.replay_x(b, to));
        p.fill([x0, b[1], (x1 - x0).max(1.0), b[3]], 0x70D0_3030);
    }
    for (i, m) in r.markers.iter().enumerate() {
        let color = match m.label.as_str() {
            _ if r.selected_marker == Some(i) => WHITE,
            CUT_START | CUT_END => RED,
            SPLIT => SPECTATOR,
            _ => YELLOW,
        };
        let at = [r.replay_x(b, m.time_ms), b[1] + b[3] - 4.0];
        p.items.push(Item::Diamond(at, 6.0, color));
    }
    let x = r.replay_x(b, r.position);
    p.fill([x - 1.0, b[1], 2.0, b[3]], YELLOW);
    p.items.push(Item::Area(b, Act::Timeline));
    if inside(mouse, b) {
        let text = match r.marker_at(b, mouse, s.reach()) {
            Some(i) if !r.markers[i].label.is_empty() => r.markers[i].label.clone(),
            Some(_) => p.tr("genmc_replay.marker.unnamed"),
            None => clock(r.replay_time(b, mouse[0]).into()),
        };
        p.text([mouse[0].min(w - 60.0), BAR_H + 14.0], text, WHITE);
    }

    // The path: render, play, keyframes, keyframe timeline.
    let y = 28.0;
    p.icon(
        [4.0, y, 20.0, 20.0],
        "R",
        "genmc_replay.render.open",
        Act::Open(Panel::Render),
    );
    let (glyph, key) = if r.playing.is_some() {
        ("[]", "genmc_replay.path.stop")
    } else {
        (">", "genmc_replay.path.play")
    };
    p.icon([28.0, y, 20.0, 20.0], glyph, key, Act::PlayPath);
    let selected = |row| r.selected.is_some_and(|k| k.0 == row);
    let spectating = matches!(r.eye, Eye::Entity(_));
    let (glyph, key) = match (selected(Row::Position), spectating) {
        (true, _) => ("-P", "genmc_replay.key.position.remove"),
        (_, true) => ("+S", "genmc_replay.key.spectator.add"),
        _ => ("+P", "genmc_replay.key.position.add"),
    };
    p.icon([52.0, y, 20.0, 20.0], glyph, key, Act::AddPosition);
    let (glyph, key) = if selected(Row::Time) {
        ("-T", "genmc_replay.key.time.remove")
    } else {
        ("+T", "genmc_replay.key.time.add")
    };
    p.icon([76.0, y, 20.0, 20.0], glyph, key, Act::AddTime);
    p.icon(
        [100.0, y, 18.0, 20.0],
        "=",
        "genmc_replay.menu",
        Act::Open(Panel::Menu),
    );

    let b = keys_rect(p.size);
    p.fill(b, 0xFF1C_1E28);
    ticks(p, b, r.view_from, r.view_span);
    let now = &r.history.now;
    let seen = |x: f32| x >= b[0] - 1.0 && x <= b[0] + b[2] + 1.0;
    let keys: Vec<_> = now.position.iter().collect();
    for pair in keys.windows(2) {
        if pair[0].1.spectate.is_some() && pair[0].1.spectate == pair[1].1.spectate {
            let x0 = r.key_x(b, *pair[0].0).max(b[0]);
            let x1 = r.key_x(b, *pair[1].0).min(b[0] + b[2]);
            p.fill([x0, b[1] + 4.0, (x1 - x0).max(0.0), 2.0], SPECTATOR);
        }
    }
    let times: Vec<_> = now.time.iter().collect();
    for pair in times.windows(2) {
        if pair[1].1 < pair[0].1 {
            // Time can't run backwards.
            let x0 = r.key_x(b, *pair[0].0).max(b[0]);
            let x1 = r.key_x(b, *pair[1].0).min(b[0] + b[2]);
            p.fill([x0, b[1] + 12.0, (x1 - x0).max(0.0), 2.0], RED);
        }
    }
    let rows = keys
        .iter()
        .map(|(t, k)| {
            let color = if k.spectate.is_some() {
                SPECTATOR
            } else {
                POSITION
            };
            (Row::Position, **t, 5.0, color)
        })
        .chain(times.iter().map(|(t, _)| (Row::Time, **t, 13.0, TIME)));
    for (row, t, dy, color) in rows {
        let x = r.key_x(b, t);
        if seen(x) {
            let on = r.selected == Some((row, t));
            let color = if on { WHITE } else { color };
            p.items.push(Item::Diamond([x, b[1] + dy], 7.0, color));
        }
    }
    let x = r.key_x(b, r.cursor);
    if seen(x) {
        p.fill([x - 0.5, b[1], 1.0, b[3]], YELLOW);
    }
    p.items.push(Item::Area(b, Act::Keys));
    let total = f64::from(TIMELINE_MS);
    let part = |v: f64| (v / total) as f32 * b[2];
    let bar = [b[0], b[1] + b[3] + 1.0, b[2], 4.0];
    p.fill(bar, 0xFF30_3340);
    p.fill(
        [
            bar[0] + part(r.view_from),
            bar[1],
            part(r.view_span).max(6.0),
            4.0,
        ],
        0xFF7A_8096,
    );
    p.items.push(Item::Area(bar, Act::Scroll));
    let x = w - 22.0;
    p.icon([x, y, 18.0, 10.0], "+", "genmc_replay.zoom.in", Act::Zoom(0.5));
    let out = "genmc_replay.zoom.out";
    p.icon([x, y + 11.0, 18.0, 10.0], "-", out, Act::Zoom(2.0));

    // The state, at the bottom.
    let time = format!("{} / {}", exact(r.position), exact(r.duration));
    let cursor = p.fmt("genmc_replay.cursor", &[exact(r.cursor)]);
    let eye = match r.eye {
        Eye::Free => p.tr("genmc_replay.eye.free"),
        Eye::Player => p.tr("genmc_replay.eye.player"),
        Eye::Entity(id) => {
            let name = r.players.iter().find(|x| x.0 == id).map(|x| x.1.clone());
            let name = name.unwrap_or_else(|| format!("#{id}"));
            p.fmt("genmc_replay.eye.entity", &[name])
        }
    };
    p.text([4.0, h - 22.0], format!("{time}   {cursor}"), WHITE);
    let how = p.tr(if s.free_look {
        "genmc_replay.hint.look"
    } else {
        "genmc_replay.hint.cursor"
    });
    if s.options.touch {
        p.text([4.0, h - 11.0], eye, GREY);
        touch_controls(p);
    } else {
        p.text([4.0, h - 11.0], format!("{eye}   {how}"), GREY);
    }
}

/// Flight buttons under the thumbs, held to move, and the keys a phone has not.
fn touch_controls(p: &mut P) {
    const S: f32 = 30.0;
    let [w, h] = p.size;
    let base = h - 28.0;
    let pad = [
        ("^", 1.0, 3.0, [1, 0, 0]),
        ("<", 0.0, 2.0, [0, -1, 0]),
        ("v", 1.0, 1.0, [-1, 0, 0]),
        (">", 2.0, 2.0, [0, 1, 0]),
    ];
    for (label, x, y, way) in pad {
        let rect = [6.0 + x * (S + 2.0), base - y * (S + 2.0), S, S];
        p.button(rect, label, true, Act::Fly(way));
    }
    let x = w - S - 6.0;
    p.button([x, base - 2.0 * (S + 2.0), S, S], "+", true, Act::Fly([0, 0, 1]));
    p.button([x, base - (S + 2.0), S, S], "-", true, Act::Fly([0, 0, -1]));
    let x = x - 2.0 * S - 6.0;
    let both = "genmc_replay.key.both";
    p.named([x, base - 2.0 * (S + 2.0), 2.0 * S, S], both, true, Act::AddBoth);
    let undo = "genmc_replay.undo";
    p.named([x, base - (S + 2.0), 2.0 * S, S], undo, true, Act::Undo);
}

/// Lines and times along a timeline showing `span` ms from `from`.
fn ticks(p: &mut P, b: [f32; 4], from: f64, span: f64) {
    const STEPS: [f64; 13] = [
        0.5, 1.0, 2.0, 5.0, 10.0, 30.0, 60.0, 120.0, 300.0, 600.0, 1800.0, 3600.0, 7200.0,
    ];
    let wide = f64::from(b[2]);
    let step = STEPS
        .into_iter()
        .map(|s| s * 1000.0)
        .find(|s| s / span * wide >= 45.0)
        .unwrap_or(span);
    let mut t = (from / step).ceil() * step;
    while t <= from + span {
        let x = b[0] + ((t - from) / span) as f32 * b[2];
        p.fill([x, b[1], 1.0, b[3]], 0x40FF_FFFF);
        if x + 26.0 < b[0] + b[2] {
            p.text([x + 2.0, b[1] + 1.0], clock(t as u64), 0xFF70_7788);
        }
        t += step;
    }
}

fn viewer(p: &mut P, s: &State) {
    let [w, h] = p.size;
    let wide = (w - 8.0).min(420.0);
    let [x, y] = p.panel(wide, h - 8.0, "genmc_replay.viewer");
    let wide = wide - 16.0;
    let row = 32.0;
    let bottom = h - 4.0 - 70.0;
    let rows = rows(h);
    let listed: Vec<_> = listed(s).collect();
    if listed.is_empty() {
        let text = p.tr("genmc_replay.viewer.empty");
        p.text([x, y + 6.0], text, GREY);
    }
    for (i, info) in listed.iter().skip(s.page * rows).take(rows).enumerate() {
        let top = y + i as f32 * row;
        let rect = [x, top, wide, row - 2.0];
        let picked = s.picked.as_ref() == Some(&info.id);
        p.fill(rect, if picked { 0xFF2A_4A8A } else { 0xFF22_2530 });
        if s.thumbs.get(&info.id) == Some(&true) {
            let id = format!("genmc_replay:thumb/{}", short(&info.id));
            let size = [THUMB[0] as f32, THUMB[1] as f32];
            p.items
                .push(Item::Picture([x + 1.0, top + 1.0, 48.0, 27.0], id, size));
        } else {
            p.fill([x + 1.0, top + 1.0, 48.0, 27.0], 0xFF10_1118);
            p.text([x + 21.0, top + 10.0], ">", GREY);
        }
        p.text([x + 54.0, top + 4.0], s.library.name(&info.id), WHITE);
        let from = if info.singleplayer {
            p.tr("genmc_replay.viewer.singleplayer")
        } else if s.options.show_ips {
            info.server.clone()
        } else {
            p.tr("genmc_replay.viewer.ip_hidden")
        };
        let line = format!(
            "{}  {}  {}  {}  {from}",
            clock(info.duration_ms.into()),
            bytes(info.size),
            date(info.date),
            info.version
        );
        p.text([x + 54.0, top + 17.0], line, GREY);
        p.items
            .push(Item::Area(rect, Act::Pick(info.id.clone())));
        let on = s.marked.contains(&info.id);
        let b = [x + wide - 22.0, top + 6.0, 18.0, 18.0];
        let tick = if on { "x" } else { "" };
        p.icon(b, tick, "genmc_replay.viewer.mark", Act::Mark(info.id.clone()));
    }

    let id = s.picked.clone().unwrap_or_default();
    let on = s.picked.is_some() && !s.mail.busy();
    let some = (on || !s.marked.is_empty()) && !s.mail.busy();
    let cell = ((wide + 4.0) / 5.0).floor();
    let at = |i: usize, line: f32| [x + i as f32 * cell, bottom + line * 22.0, cell - 4.0, 20.0];
    p.named(at(0, 0.0), "genmc_replay.viewer.load", on, Act::Load(id.clone()));
    let rename = Act::AskRename(id.clone());
    p.named(at(1, 0.0), "genmc_replay.viewer.rename", on, rename);
    let count = s.marked.len();
    if count > 1 {
        let text = p.fmt("genmc_replay.viewer.remove.count", &[count.to_string()]);
        p.button(at(2, 0.0), text, some, Act::AskRemove);
    } else {
        p.named(at(2, 0.0), "genmc_replay.viewer.remove", some, Act::AskRemove);
    }
    let cut = Act::Open(Panel::Cut(id));
    p.named(at(3, 0.0), "genmc_replay.cutter", on && s.mail.works, cut);
    p.named(at(4, 0.0), "genmc_replay.viewer.folder", true, Act::Folder);

    let running = !s.recorder.id.is_empty();
    let key = if running {
        "genmc_replay.record.stop"
    } else {
        "genmc_replay.record.start"
    };
    let can = running || s.recorder.session.is_some();
    p.named(at(0, 1.0), key, can, Act::Record);
    let key = if s.recorder.paused {
        "genmc_replay.render.resume"
    } else {
        "genmc_replay.pause"
    };
    p.named(at(1, 1.0), key, running, Act::PauseRecording);
    let auto = s.options.auto_record;
    p.toggle(at(2, 1.0), "genmc_replay.record.auto", auto, Act::AutoRecord);
    let act = Act::Open(Panel::Queue);
    p.named(at(3, 1.0), "genmc_replay.queue", true, act);
    let act = Act::Open(Panel::Videos);
    p.named(at(4, 1.0), "genmc_replay.videos", true, act);

    let pages = listed.len().div_ceil(rows).max(1);
    p.named(at(0, 2.0), "genmc_replay.previous", s.page > 0, Act::PageBy(-1));
    let more = s.page + 1 < pages;
    p.named(at(1, 2.0), "genmc_replay.next", more, Act::PageBy(1));
    p.named(at(2, 2.0), "genmc_replay.viewer.refresh", true, Act::Refresh);
    let act = Act::Open(Panel::Settings);
    p.named(at(3, 2.0), "genmc_replay.settings", true, act);
    p.named(at(4, 2.0), "gui.done", true, Act::Close);
}

/// Every setting of the mod, changed by a press.
fn settings(p: &mut P, host: &dyn ClientHost) {
    let w = (p.size[0] - 8.0).min(420.0);
    let rows = OPTIONS.len().div_ceil(2);
    let [x, y] = p.panel(w, 50.0 + rows as f32 * 19.0, "genmc_replay.settings");
    let half = ((w - 12.0) / 2.0).floor();
    for (i, (key, kind)) in OPTIONS.into_iter().enumerate() {
        let name = p.tr(&format!("genmc_replay.setting.{key}"));
        let label = format!("{name}: {}", manage::shown(host, key, kind));
        let at = [
            x + (i / rows) as f32 * half,
            y + (i % rows) as f32 * 19.0,
            half - 4.0,
            18.0,
        ];
        p.button(at, label, true, Act::Option(i));
    }
    let b = [x, y + rows as f32 * 19.0 + 3.0, w - 16.0, 20.0];
    p.named(b, "gui.done", true, Act::Close);
}

/// The videos made so far, and the room they take of the mod's.
fn videos(p: &mut P, s: &State) {
    let w = 340.0;
    let most = (((p.size[1] - 90.0) / 21.0) as usize).clamp(1, 12);
    let count = s.videos.len().min(most);
    let [x, mut y] = p.panel(w, 76.0 + count as f32 * 21.0, "genmc_replay.videos");
    let w = w - 16.0;
    let total: u64 = s.videos.iter().map(|v| v.1).sum();
    let text = p.fmt("genmc_replay.videos.used", &[bytes(total)]);
    p.text([x, y], text, GREY);
    y += 14.0;
    for (name, size, _) in s.videos.iter().take(most) {
        p.text([x, y + 5.0], format!("{name}  {}", bytes(*size)), WHITE);
        let b = [x + w - 60.0, y, 60.0, 18.0];
        let act = Act::Open(Panel::RemoveVideo(name.clone()));
        p.named(b, "genmc_replay.viewer.remove", true, act);
        y += 21.0;
    }
    let half = (w - 4.0) / 2.0;
    let b = [x, y + 4.0, half, 20.0];
    p.named(b, "genmc_replay.render.folder", true, Act::VideoFolder);
    let b = [x + half + 4.0, y + 4.0, half, 20.0];
    p.named(b, "gui.done", true, Act::Close);
}

fn cutter(p: &mut P, s: &State, id: &str) {
    let w = 320.0;
    let h = 22.0 + s.fields.len() as f32 * 21.0 + 58.0;
    let at = p.panel(w, h, "genmc_replay.cutter");
    let y = fields(p, s, at, w - 16.0);
    for (i, key) in ["genmc_replay.cutter.hint", "genmc_replay.cutter.kept"]
        .into_iter()
        .enumerate()
    {
        let text = p.tr(key);
        p.text([at[0], y + 1.0 + i as f32 * 11.0], text, GREY);
    }
    confirm(p, [at[0], y + 28.0], w - 16.0, Act::Cut(id.to_owned()));
}

/// The recordings the viewer lists.
pub fn listed(s: &State) -> impl Iterator<Item = &mod_api::RecordingInfo> {
    s.recordings
        .iter()
        .filter(|r| !s.library.removed.contains(&r.id))
}

/// How many recordings a page of the viewer holds.
pub fn rows(height: f32) -> usize {
    ((height - 104.0) / 32.0).floor().max(1.0) as usize
}

fn fields(p: &mut P, s: &State, at: [f32; 2], w: f32) -> f32 {
    let mut y = at[1];
    for (i, f) in s.fields.iter().enumerate() {
        p.label([at[0], y + 5.0], f.label);
        p.items.push(Item::Field {
            rect: [at[0] + w * 0.45, y, w * 0.55, 18.0],
            text: f.text.clone(),
            focused: s.focus == Some(i),
            act: Act::Focus(i),
        });
        y += 21.0;
    }
    y
}

fn form(p: &mut P, s: &State, title: &str, done: Act) {
    let w = 260.0;
    let h = 22.0 + s.fields.len() as f32 * 21.0 + 32.0;
    let at = p.panel(w, h, title);
    let y = fields(p, s, at, w - 16.0) + 6.0;
    confirm(p, [at[0], y], w - 16.0, done);
}

fn confirm(p: &mut P, at: [f32; 2], w: f32, done: Act) {
    let half = (w - 4.0) / 2.0;
    p.named([at[0], at[1], half, 20.0], "gui.done", true, done);
    let right = [at[0] + half + 4.0, at[1], half, 20.0];
    p.named(right, "gui.cancel", true, Act::Close);
}

fn ask(p: &mut P, title: &str, lines: &[String], yes: Act) {
    let w = 300.0;
    let [x, y] = p.panel(w, 60.0 + lines.len() as f32 * 11.0, title);
    for (i, line) in lines.iter().enumerate() {
        p.text([x, y + i as f32 * 11.0], line, WHITE);
    }
    confirm(p, [x, y + lines.len() as f32 * 11.0 + 8.0], w - 16.0, yes);
}

fn keyframe(p: &mut P, s: &State, row: Row) {
    if row == Row::Time {
        return form(p, s, "genmc_replay.edit.time", Act::Save);
    }
    let w = 280.0;
    let h = 22.0 + s.fields.len() as f32 * 21.0 + 54.0;
    let at = p.panel(w, h, "genmc_replay.edit.position");
    let y = fields(p, s, at, w - 16.0);
    let kind = p.tr(s.editing.map_or("genmc_replay.interpolator.default", |i| i.key()));
    let label = p.fmt("genmc_replay.edit.interpolator", &[kind]);
    let rect = [at[0], y, w - 16.0, 20.0];
    p.button(rect, label, true, Act::NextInterpolator);
    confirm(p, [at[0], y + 26.0], w - 16.0, Act::Save);
}

fn render(p: &mut P, s: &State) {
    let o = &s.settings;
    let w = 340.0;
    let [x, mut y] = p.panel(w, 236.0, "genmc_replay.render.open");
    let w = w - 16.0;
    let half = (w - 4.0) / 2.0;
    let left = |y: f32| [x, y, half, 18.0];
    let right = |y: f32| [x + half + 4.0, y, half, 18.0];
    let set = |o| Act::Set(o);
    p.named(left(y), o.method.key(), true, set(Option_::Method));
    p.named(right(y), o.preset.key(), true, set(Option_::Preset));
    y += 21.0;
    let sizes = [
        ("720p", 1280, 720),
        ("1080p", 1920, 1080),
        ("1440p", 2560, 1440),
        ("4K", 3840, 2160),
    ];
    let cell = (w + 4.0) / 7.0;
    for (i, (name, a, b)) in sizes.into_iter().enumerate() {
        let rect = [x + i as f32 * cell, y, cell - 4.0, 18.0];
        p.button(rect, name, true, set(Option_::Size(a, b)));
    }
    for (i, fps) in [24, 30, 60].into_iter().enumerate() {
        let rect = [x + (i + 4) as f32 * cell, y, cell - 4.0, 18.0];
        p.button(rect, format!("{fps}"), true, set(Option_::Fps(fps)));
    }
    y += 21.0;
    // Fields two abreast: width and height, rate and bitrate, name and sky colour.
    for (i, f) in s.fields.iter().enumerate() {
        let b = if i % 2 == 0 { left(y) } else { right(y) };
        p.label([b[0], b[1] + 5.0], f.label);
        p.items.push(Item::Field {
            rect: [b[0] + half * 0.5, y, half * 0.5, 18.0],
            text: f.text.clone(),
            focused: s.focus == Some(i),
            act: Act::Focus(i),
        });
        if i % 2 == 1 {
            y += 20.0;
        }
    }
    y += 2.0;
    let aa = p.fmt("genmc_replay.render.aa", &[o.anti_aliasing.to_string()]);
    p.button(left(y), aa, true, set(Option_::AntiAliasing));
    let key = "genmc_replay.render.chroma";
    p.toggle(right(y), key, o.chroma_key.is_some(), set(Option_::Chroma));
    y += 20.0;
    let key = "genmc_replay.render.name_tags";
    p.toggle(left(y), key, o.name_tags, set(Option_::NameTags));
    p.toggle(right(y), "genmc_replay.render.hud", o.hud, set(Option_::Hud));
    y += 20.0;
    let key = "genmc_replay.render.camera_path";
    p.toggle(left(y), key, o.camera_path, set(Option_::CameraPath));
    let key = "genmc_replay.render.metadata";
    p.toggle(right(y), key, o.spherical_metadata, set(Option_::Metadata));
    y += 20.0;
    let third = (w + 4.0) / 4.0;
    let turns = [
        ("genmc_replay.render.yaw", o.stabilize_yaw, Option_::Yaw),
        ("genmc_replay.render.pitch", o.stabilize_pitch, Option_::Pitch),
        ("genmc_replay.render.roll", o.stabilize_roll, Option_::Roll),
    ];
    for (i, (key, on, act)) in turns.into_iter().enumerate() {
        let rect = [x + i as f32 * third, y, third - 4.0, 18.0];
        p.toggle(rect, key, on, set(act));
    }
    let fov = p.fmt("genmc_replay.render.fov", &[o.spherical_fov.to_string()]);
    let rect = [x + 3.0 * third, y, third - 4.0, 18.0];
    p.button(rect, fov, o.method.spherical(), set(Option_::SphericalFov));
    y += 22.0;
    let first = s.replay.as_ref().and_then(|r| {
        let position = r.history.now.position.keys().next();
        position.max(r.history.now.time.keys().next()).copied()
    });
    if let Some(at) = first.filter(|t| *t > 0) {
        // A video starts at the timeline's start, whatever is there.
        let text = p.fmt("genmc_replay.render.late", &[exact(at)]);
        let top = ((p.size[1] - 236.0) / 2.0).max(2.0).floor() + 7.0;
        p.text([x + 110.0, top], text, YELLOW);
    }
    let cell = (w + 4.0) / 4.0;
    let acts = [
        ("genmc_replay.render", Act::Render),
        ("genmc_replay.queue.add", Act::Enqueue),
        ("genmc_replay.render.still", Act::Still),
        ("gui.cancel", Act::Close),
    ];
    for (i, (key, act)) in acts.into_iter().enumerate() {
        p.named([x + i as f32 * cell, y, cell - 4.0, 20.0], key, true, act);
    }
}

fn rendering(p: &mut P, r: &Replay, now: u64) {
    let Some(job) = &r.job else { return };
    let w = 280.0;
    let [x, y] = p.panel(w, 100.0, "genmc_replay.render.paused");
    let w = w - 16.0;
    let counts = [job.frame.to_string(), job.frames.to_string()];
    let text = p.fmt("genmc_replay.render.progress", &counts);
    p.text([x, y], text, WHITE);
    let [spent, left] = manage::estimate(job.estimate(now));
    let text = p.fmt("genmc_replay.render.time", &[spent, left]);
    p.text([x, y + 11.0], format!("{}  {text}", bytes(job.written)), GREY);
    p.fill([x, y + 24.0, w, 8.0], 0xFF30_3340);
    let part = job.frame as f32 / job.frames.max(1) as f32;
    p.fill([x, y + 24.0, w * part, 8.0], GREEN);
    let half = (w - 4.0) / 2.0;
    let b = [x, y + 40.0, half, 20.0];
    p.named(b, "genmc_replay.render.resume", true, Act::PauseRender);
    let b = [x + half + 4.0, y + 40.0, half, 20.0];
    let act = Act::Open(Panel::CancelRender);
    p.named(b, "genmc_replay.render.cancel", true, act);
}

fn rendered(p: &mut P, folder: &str) {
    let w = 320.0;
    let [x, y] = p.panel(w, 92.0, "genmc_replay.render.done");
    let text = p.tr("genmc_replay.render.done.text");
    p.text([x, y], text, WHITE);
    let path = format!("horizon-mod-data/genmc_replay/videos/{folder}");
    p.text([x, y + 12.0], path, GREY);
    let text = p.tr("genmc_replay.render.done.join");
    p.text([x, y + 24.0], text, GREY);
    let half = (w - 20.0) / 2.0;
    let b = [x, y + 40.0, half, 20.0];
    p.named(b, "genmc_replay.render.folder", true, Act::VideoFolder);
    let b = [x + half + 4.0, y + 40.0, half, 20.0];
    p.named(b, "gui.done", true, Act::Close);
}

fn queue(p: &mut P, s: &State) {
    let w = 340.0;
    let count = s.library.queue.len().min(8);
    let [x, mut y] = p.panel(w, 58.0 + count as f32 * 21.0, "genmc_replay.queue");
    let w = w - 16.0;
    for (i, t) in s.library.queue.iter().enumerate().take(8) {
        let o = &t.settings;
        let line = format!(
            "{}  {}x{} {}fps  {}",
            t.name,
            o.width,
            o.height,
            o.fps,
            clock(t.timeline.length().into())
        );
        p.text([x, y + 5.0], line, WHITE);
        let b = [x + w - 20.0, y, 20.0, 18.0];
        p.icon(b, "x", "genmc_replay.remove", Act::Dequeue(i));
        let b = [x + w - 42.0, y, 20.0, 18.0];
        p.icon(b, ">", "genmc_replay.queue.one", Act::RenderOne(i));
        y += 21.0;
    }
    let half = (w - 4.0) / 2.0;
    let any = !s.library.queue.is_empty();
    let b = [x, y + 6.0, half, 20.0];
    p.named(b, "genmc_replay.queue.render", any, Act::RenderQueue);
    let b = [x + half + 4.0, y + 6.0, half, 20.0];
    p.named(b, "gui.done", true, Act::Close);
}

fn presets(p: &mut P, s: &State) {
    let Some(r) = &s.replay else { return };
    let w = 340.0;
    let count = r.project.presets.len().min(8);
    let [x, mut y] = p.panel(w, 84.0 + count as f32 * 21.0, "genmc_replay.presets");
    let w = w - 16.0;
    for name in r.project.presets.keys().take(8) {
        p.text([x, y + 5.0], name, WHITE);
        let at = |i: f32, w2: f32| [x + w - i, y, w2, 18.0];
        let rename = Act::PresetRename(name.clone());
        p.icon(at(174.0, 20.0), "R", "genmc_replay.viewer.rename", rename);
        let load = Act::PresetLoad(name.clone());
        p.named(at(152.0, 50.0), "genmc_replay.presets.load", true, load);
        let copy = Act::PresetCopy(name.clone());
        p.named(at(100.0, 56.0), "genmc_replay.copy", true, copy);
        let remove = Act::PresetRemove(name.clone());
        p.named(at(42.0, 42.0), "genmc_replay.remove", true, remove);
        y += 21.0;
    }
    y = fields(p, s, [x, y + 4.0], w) + 4.0;
    let third = (w + 4.0) / 3.0;
    let at = |i: f32| [x + i * third, y, third - 4.0, 20.0];
    p.named(at(0.0), "genmc_replay.presets.save", true, Act::PresetSave);
    p.named(at(1.0), "genmc_replay.paste", true, Act::PresetPaste);
    p.named(at(2.0), "gui.done", true, Act::Close);
}

fn players(p: &mut P, s: &State) {
    let Some(r) = &s.replay else { return };
    let w = 300.0;
    let most = (((p.size[1] - 80.0) / 21.0) as usize).clamp(1, 12);
    let count = r.players.len().min(most);
    let [x, mut y] = p.panel(w, 78.0 + count as f32 * 21.0, "genmc_replay.players");
    let w = w - 16.0;
    for (id, name) in r.players.iter().take(most) {
        let seen = !r.project.hidden.contains(name);
        p.text([x, y + 5.0], name, if seen { WHITE } else { GREY });
        let b = [x + w - 150.0, y, 72.0, 18.0];
        p.named(b, "genmc_replay.players.spectate", true, Act::Spectate(*id));
        let b = [x + w - 74.0, y, 74.0, 18.0];
        let key = "genmc_replay.players.visible";
        p.toggle(b, key, seen, Act::Visible(name.clone()));
        y += 21.0;
    }
    let half = (w - 4.0) / 2.0;
    y += 2.0;
    let (a, b) = (
        [x, y, half, 18.0],
        [x + half + 4.0, y, half, 18.0],
    );
    p.named(a, "genmc_replay.players.hide_all", true, Act::AllVisible(false));
    p.named(b, "genmc_replay.players.show_all", true, Act::AllVisible(true));
    y += 22.0;
    let (a, b) = (
        [x, y, half, 20.0],
        [x + half + 4.0, y, half, 20.0],
    );
    let on = r.project.remember_hidden;
    p.toggle(a, "genmc_replay.players.remember", on, Act::Remember);
    p.named(b, "gui.done", true, Act::Close);
}

fn menu(p: &mut P, s: &State) {
    let id = s.replay.as_ref().map(|r| r.id.clone()).unwrap_or_default();
    let mark = |i: usize| (MARKS[i].0, Act::Marker(Some(MARKS[i].1.into())));
    let entries = [
        ("genmc_replay.eye.free", Act::FreeCamera),
        ("genmc_replay.eye.player", Act::PlayerView),
        ("genmc_replay.players", Act::Open(Panel::Players)),
        ("genmc_replay.presets", Act::Open(Panel::Presets)),
        ("genmc_replay.marker.add", Act::Marker(None)),
        ("genmc_replay.thumbnail", Act::Thumbnail),
        ("genmc_replay.lighting", Act::Light),
        ("genmc_replay.path.preview", Act::TogglePath),
        ("genmc_replay.sync", Act::Sync(false)),
        ("genmc_replay.clear", Act::Open(Panel::Clear)),
        mark(0),
        mark(1),
        mark(2),
        ("genmc_replay.cutter", Act::Open(Panel::Cut(id))),
        ("genmc_replay.queue", Act::Open(Panel::Queue)),
        ("genmc_replay.videos", Act::Open(Panel::Videos)),
        ("genmc_replay.settings", Act::Open(Panel::Settings)),
        ("genmc_replay.viewer", Act::Open(Panel::Viewer)),
        ("genmc_replay.hide", Act::Hide),
        ("genmc_replay.key.delete", Act::DeleteSelected),
        ("genmc_replay.redo", Act::Redo),
        ("genmc_replay.reset_roll", Act::ResetRoll),
        ("genmc_replay.close", Act::CloseReplay),
    ];
    let w = 380.0;
    let rows = entries.len().div_ceil(3) as f32;
    let [x, y] = p.panel(w, 50.0 + rows * 21.0, "genmc_replay.menu");
    let cell = (w - 12.0) / 3.0;
    for (i, (key, act)) in entries.into_iter().enumerate() {
        let at = [
            x + (i % 3) as f32 * cell,
            y + (i / 3) as f32 * 21.0,
            cell - 4.0,
            19.0,
        ];
        let on = s.mail.works || !matches!(act, Act::Open(Panel::Cut(_)));
        p.named(at, key, on, act);
    }
    let b = [x, y + rows * 21.0 + 2.0, w - 16.0, 20.0];
    p.named(b, "gui.cancel", true, Act::Close);
}
