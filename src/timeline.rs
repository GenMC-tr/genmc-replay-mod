//! The keyframe timeline: where the camera is and which moment of the replay shows, by the time in
//! the video. A port of ReplayMod's `SPTimeline` and of ReplayStudio's interpolators
//! (`LinearInterpolator`, `CubicSplineInterpolator`, `CatmullRomSplineInterpolator`).

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// How the camera moves from a keyframe to the next.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub enum Interpolator {
    Linear,
    CubicSpline,
    CatmullRom { alpha: f64 },
}

impl Default for Interpolator {
    fn default() -> Self {
        Self::CATMULL_ROM
    }
}

impl Interpolator {
    pub const CATMULL_ROM: Self = Self::CatmullRom { alpha: 0.5 };
    /// The kinds in the order the interface steps through them.
    pub const ALL: [Self; 3] = [Self::CATMULL_ROM, Self::CubicSpline, Self::Linear];

    pub fn key(self) -> &'static str {
        match self {
            Self::Linear => "genmc_replay.interpolator.linear",
            Self::CubicSpline => "genmc_replay.interpolator.cubic",
            Self::CatmullRom { .. } => "genmc_replay.interpolator.catmull_rom",
        }
    }

    /// The next kind.
    pub fn next(self) -> Self {
        match self {
            Self::CatmullRom { .. } => Self::CubicSpline,
            Self::CubicSpline => Self::Linear,
            Self::Linear => Self::CATMULL_ROM,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PositionKeyframe {
    pub position: [f64; 3],
    /// Yaw, pitch and roll in degrees.
    pub rotation: [f64; 3],
    /// The entity seen through, while this and the next keyframe name the same one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spectate: Option<u32>,
    /// Set by the player for the way to the next keyframe; the default one otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interpolator: Option<Interpolator>,
}

/// The keyframes by their time in the video, in milliseconds.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Timeline {
    #[serde(default)]
    pub position: BTreeMap<u32, PositionKeyframe>,
    /// The replay's time at each keyframe.
    #[serde(default)]
    pub time: BTreeMap<u32, u32>,
}

/// Which of the two rows a keyframe is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Row {
    Position,
    Time,
}

/// Where the camera is at a moment of the video.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pose {
    Free {
        position: [f64; 3],
        rotation: [f64; 3],
    },
    Spectate(u32),
}

/// A curve's end, which the next curve starts with.
#[derive(Clone, Copy, Debug)]
struct End {
    value: f64,
    velocity: f64,
    acceleration: f64,
}

#[derive(Clone, Debug)]
struct Polynomial(Vec<f64>);

impl Polynomial {
    fn eval(&self, at: f64) -> f64 {
        self.0.iter().fold(0.0, |v, c| v * at + c)
    }
    fn derivative(&self) -> Self {
        let n = self.0.len().saturating_sub(1);
        Self((0..n).map(|i| self.0[i] * (n - i) as f64).collect())
    }
}

/// Makes each angle the nearest turn of itself to the one before.
fn unwrap(values: &mut [f64], first: f64) {
    let mut last = first;
    for v in values {
        *v = last + (*v - last + 180.0).rem_euclid(360.0) - 180.0;
        last = *v;
    }
}

/// Solves `m`, each row its equation's factors and then its value.
fn solve(m: &mut [Vec<f64>]) {
    let n = m.len();
    for i in 0..n {
        // The largest pivot keeps long, uneven timelines exact.
        if let Some(best) = (i..n).max_by(|&a, &b| m[a][i].abs().total_cmp(&m[b][i].abs())) {
            m.swap(i, best);
        }
        let pivot = m[i][i];
        if pivot == 0.0 {
            continue;
        }
        for v in &mut m[i][i..] {
            *v /= pivot;
        }
        let row = m[i].clone();
        for (j, other) in m.iter_mut().enumerate() {
            let factor = other[i];
            if j != i && factor != 0.0 {
                for (o, v) in other[i..].iter_mut().zip(&row[i..]) {
                    *o -= v * factor;
                }
            }
        }
    }
}

/// One cubic a segment through `ys`, smooth to the second derivative. Times count from each
/// segment's start, in seconds.
fn cubic(xs: &[f64], ys: &[f64], from: Option<End>) -> Vec<Polynomial> {
    let n = xs.len() - 1;
    let mut m: Vec<Vec<f64>> = Vec::with_capacity(4 * n);
    let mut equation = |terms: &[(usize, f64)], value: f64| {
        let mut row = vec![0.0; 4 * n + 1];
        for &(i, v) in terms {
            row[i] = v;
        }
        row[4 * n] = value;
        m.push(row);
    };
    let span = |i: usize| xs[i + 1] - xs[i];
    if let Some(e) = from {
        equation(&[(2, 1.0)], e.velocity);
        equation(&[(1, 2.0)], e.acceleration);
    } else {
        equation(&[(1, 2.0)], 0.0);
        let k = 4 * (n - 1);
        equation(&[(k, 6.0 * span(n - 1)), (k + 1, 2.0)], 0.0);
    }
    for i in 0..n {
        let (k, d) = (4 * i, span(i));
        equation(&[(k + 3, 1.0)], ys[i]);
        equation(
            &[(k, d * d * d), (k + 1, d * d), (k + 2, d), (k + 3, 1.0)],
            ys[i + 1],
        );
        if i + 1 < n {
            equation(
                &[(k, 3.0 * d * d), (k + 1, 2.0 * d), (k + 2, 1.0), (k + 6, -1.0)],
                0.0,
            );
            equation(&[(k, 6.0 * d), (k + 1, 2.0), (k + 5, -2.0)], 0.0);
        }
    }
    solve(&mut m);
    (0..n)
        .map(|i| Polynomial((0..4).map(|j| m[4 * i + j][4 * n]).collect()))
        .collect()
}

/// One cubic a segment by the Catmull-Rom rule, over 0 to 1.
fn catmull_rom(ys: &[f64], alpha: f64) -> Vec<Polynomial> {
    let last = ys.len() - 1;
    (0..last)
        .map(|i| {
            let (p1, p2) = (ys[i], ys[i + 1]);
            let p0 = if i > 0 { ys[i - 1] } else { p1 };
            let p3 = if i + 2 <= last { ys[i + 2] } else { p2 };
            let (t0, t1) = (alpha * (p2 - p0), alpha * (p3 - p1));
            Polynomial(vec![
                2.0 * p1 - 2.0 * p2 + t0 + t1,
                -3.0 * p1 + 3.0 * p2 - 2.0 * t0 - t1,
                t0,
                p1,
            ])
        })
        .collect()
}

/// A run of segments sharing one interpolator, its six values' curves ready to read.
#[derive(Clone, Debug)]
struct Curve {
    times: Vec<u32>,
    /// By value (x, y, z, yaw, pitch, roll), then by segment.
    parts: Vec<Vec<Polynomial>>,
    /// Segments are read over 0 to 1 rather than seconds.
    unit: bool,
}

impl Curve {
    fn eval(&self, t: u32) -> [f64; 6] {
        let last = self.times.len() - 2;
        let i = self.times.partition_point(|&k| k <= t).clamp(1, last + 1) - 1;
        let (a, b) = (self.times[i], self.times[i + 1]);
        let mut at = f64::from(t.saturating_sub(a)) / 1000.0;
        if self.unit {
            at = f64::from(t.saturating_sub(a)) / f64::from((b - a).max(1));
        }
        std::array::from_fn(|part| self.parts[part][i].eval(at))
    }
}

/// A timeline's camera path, worked out once and read often.
#[derive(Clone, Debug, Default)]
pub struct Path {
    curves: Vec<Curve>,
    spectated: Vec<(u32, u32, u32)>,
    ends: Option<[(u32, PositionKeyframe); 2]>,
    time: Vec<(u32, u32)>,
}

impl Timeline {
    pub fn is_empty(&self) -> bool {
        self.position.is_empty() && self.time.is_empty()
    }

    /// The last keyframe's time: how long the video is.
    pub fn length(&self) -> u32 {
        let last = |k: Option<&u32>| k.copied().unwrap_or(0);
        last(self.position.keys().next_back()).max(last(self.time.keys().next_back()))
    }

    /// Whether the path can be played: two keyframes of each kind, and time never going back.
    pub fn check(&self) -> Result<(), &'static str> {
        if self.position.len() < 2 || self.time.len() < 2 {
            return Err("genmc_replay.error.more_keyframes");
        }
        let times: Vec<u32> = self.time.values().copied().collect();
        if times.windows(2).any(|w| w[1] < w[0]) {
            return Err("genmc_replay.error.negative_time");
        }
        Ok(())
    }

    /// Moves a keyframe; false when another is there already.
    pub fn move_keyframe(&mut self, row: Row, from: u32, to: u32) -> bool {
        fn shift<V>(map: &mut BTreeMap<u32, V>, from: u32, to: u32) -> bool {
            if from == to || map.contains_key(&to) {
                return false;
            }
            map.remove(&from).map(|v| map.insert(to, v)).is_some()
        }
        match row {
            Row::Position => shift(&mut self.position, from, to),
            Row::Time => shift(&mut self.time, from, to),
        }
    }

    pub fn remove(&mut self, row: Row, at: u32) -> bool {
        match row {
            Row::Position => self.position.remove(&at).is_some(),
            Row::Time => self.time.remove(&at).is_some(),
        }
    }

    pub fn contains(&self, row: Row, at: u32) -> bool {
        match row {
            Row::Position => self.position.contains_key(&at),
            Row::Time => self.time.contains_key(&at),
        }
    }

    /// The time of the video where the next time keyframe makes the replay run at `speed`, when
    /// the replay is at `replay_ms` (ReplayMod's "synchronize timeline").
    pub fn synchronized(&self, cursor: u32, replay_ms: u32, speed: f64) -> Option<u32> {
        let (&at, &then) = self
            .time
            .range(..=cursor)
            .next_back()
            .or_else(|| self.time.iter().next())?;
        let passed = replay_ms.checked_sub(then)?;
        Some(at + (f64::from(passed) / speed.max(0.01)).round() as u32)
    }

    /// Works out the path, with `default` where a keyframe sets no interpolator.
    pub fn path(&self, default: Interpolator) -> Path {
        let keys: Vec<(u32, &PositionKeyframe)> =
            self.position.iter().map(|(t, k)| (*t, k)).collect();
        let mut path = Path {
            time: self.time.iter().map(|(a, b)| (*a, *b)).collect(),
            ..Path::default()
        };
        if let (Some(a), Some(b)) = (keys.first(), keys.last()) {
            path.ends = Some([(a.0, a.1.clone()), (b.0, b.1.clone())]);
        }
        let mut ends: Option<[End; 6]> = None;
        let mut i = 0;
        while i + 1 < keys.len() {
            if let (Some(a), Some(b)) = (keys[i].1.spectate, keys[i + 1].1.spectate)
                && a == b
            {
                path.spectated.push((keys[i].0, keys[i + 1].0, a));
                ends = None;
                i += 1;
                continue;
            }
            let kind = |i: usize| keys[i].1.interpolator.unwrap_or(default);
            let mut j = i + 1;
            while j + 1 < keys.len()
                && kind(j) == kind(i)
                && (keys[j].1.spectate.is_none() || keys[j].1.spectate != keys[j + 1].1.spectate)
            {
                j += 1;
            }
            let (curve, end) = curve(&keys[i..=j], kind(i), ends);
            path.curves.push(curve);
            ends = Some(end);
            i = j;
        }
        path
    }
}

fn curve(
    keys: &[(u32, &PositionKeyframe)],
    kind: Interpolator,
    from: Option<[End; 6]>,
) -> (Curve, [End; 6]) {
    let xs: Vec<f64> = keys.iter().map(|k| f64::from(k.0) / 1000.0).collect();
    let mut parts = Vec::with_capacity(6);
    let mut ends = [End {
        value: 0.0,
        velocity: 0.0,
        acceleration: 0.0,
    }; 6];
    let last = xs.len() - 1;
    let span = xs[last] - xs[last - 1];
    for part in 0..6 {
        let mut ys: Vec<f64> = keys
            .iter()
            .map(|(_, k)| match part {
                0..3 => k.position[part],
                _ => k.rotation[part - 3],
            })
            .collect();
        let from = from.map(|f| f[part]);
        if part >= 3 {
            let first = from.map_or(ys[0], |f| f.value);
            unwrap(&mut ys, first);
        }
        let polynomials = match kind {
            Interpolator::Linear => (0..last)
                .map(|i| Polynomial(vec![(ys[i + 1] - ys[i]) / (xs[i + 1] - xs[i]), ys[i]]))
                .collect(),
            Interpolator::CubicSpline => cubic(&xs, &ys, from),
            Interpolator::CatmullRom { alpha } => catmull_rom(&ys, alpha),
        };
        let end = &polynomials[last - 1];
        // Over 0 to 1, a derivative counts a whole segment.
        let (at, per) = match kind {
            Interpolator::CatmullRom { .. } => (1.0, 1.0 / span),
            _ => (span, 1.0),
        };
        ends[part] = End {
            value: end.eval(at),
            velocity: end.derivative().eval(at) * per,
            acceleration: end.derivative().derivative().eval(at) * per * per,
        };
        parts.push(polynomials);
    }
    let curve = Curve {
        times: keys.iter().map(|k| k.0).collect(),
        parts,
        unit: matches!(kind, Interpolator::CatmullRom { .. }),
    };
    (curve, ends)
}

impl Path {
    /// The camera at `t`; at the path's ends, the nearest keyframe's.
    pub fn pose(&self, t: u32) -> Option<Pose> {
        let [first, last] = self.ends.as_ref()?;
        let still = |k: &PositionKeyframe| match k.spectate {
            Some(id) => Pose::Spectate(id),
            None => Pose::Free {
                position: k.position,
                rotation: k.rotation,
            },
        };
        if t <= first.0 {
            return Some(still(&first.1));
        }
        if t >= last.0 {
            return Some(still(&last.1));
        }
        if let Some(s) = self.spectated.iter().find(|s| (s.0..=s.1).contains(&t)) {
            return Some(Pose::Spectate(s.2));
        }
        let curve = self
            .curves
            .iter()
            .find(|c| t >= c.times[0] && t <= c.times[c.times.len() - 1])?;
        let [x, y, z, yaw, pitch, roll] = curve.eval(t);
        Some(Pose::Free {
            position: [x, y, z],
            rotation: [yaw, pitch.clamp(-90.0, 90.0), roll],
        })
    }

    /// The replay's time at `t`; before and after the time keyframes, the nearest one's.
    pub fn replay_time(&self, t: u32) -> Option<u32> {
        let i = self.time.partition_point(|k| k.0 <= t);
        let after = self.time.get(i);
        let Some(before) = i.checked_sub(1).map(|i| self.time[i]) else {
            return after.map(|k| k.1);
        };
        let Some(after) = after else {
            return Some(before.1);
        };
        let at = f64::from(t - before.0) / f64::from(after.0 - before.0);
        Some((f64::from(before.1) + (f64::from(after.1) - f64::from(before.1)) * at).round() as u32)
    }

    /// Points along the free parts of the path, a line for each part.
    pub fn lines(&self, points: usize) -> Vec<Vec<[f64; 3]>> {
        self.curves
            .iter()
            .map(|c| {
                let (a, b) = (c.times[0], c.times[c.times.len() - 1]);
                (0..=points)
                    .map(|i| {
                        let t = a + (u64::from(b - a) * i as u64 / points as u64) as u32;
                        let [x, y, z, ..] = c.eval(t);
                        [x, y, z]
                    })
                    .collect()
            })
            .collect()
    }

    /// The path as a glTF camera animation, for a 3D editor (ReplayMod's camera path export).
    pub fn gltf(&self, frames: u32, fps: u32, fov: f32, aspect: f32) -> String {
        use crate::render::projection::rotation;
        let mut data: Vec<f32> = (0..frames).map(|f| f as f32 / fps as f32).collect();
        let (mut moves, mut turns) = (Vec::new(), Vec::new());
        let mut last = ([0.0; 3], [0.0; 3]);
        for f in 0..frames {
            let t = (u64::from(f) * 1000 / u64::from(fps)) as u32;
            if let Some(Pose::Free { position, rotation }) = self.pose(t) {
                last = (position, rotation);
            }
            moves.extend(last.0.map(|v| v as f32));
            let [yaw, pitch, roll] = last.1.map(|v| v as f32);
            turns.extend(glam::Quat::from_mat3(&rotation(yaw, pitch, roll)).to_array());
        }
        data.extend(moves);
        data.extend(turns);
        let bytes: Vec<u8> = data.iter().flat_map(|v| v.to_le_bytes()).collect();
        let n = frames as usize;
        let end = f64::from(frames.saturating_sub(1)) / f64::from(fps);
        serde_json::json!({
            "asset": {"version": "2.0", "generator": "GenMC Replay"},
            "scene": 0,
            "scenes": [{"nodes": [0]}],
            "nodes": [{"name": "Camera", "camera": 0}],
            "cameras": [{"type": "perspective", "perspective": {
                "yfov": fov.to_radians(), "aspectRatio": aspect, "znear": 0.05}}],
            "buffers": [{"byteLength": bytes.len(),
                "uri": format!("data:application/octet-stream;base64,{}", base64(&bytes))}],
            "bufferViews": [
                {"buffer": 0, "byteOffset": 0, "byteLength": n * 4},
                {"buffer": 0, "byteOffset": n * 4, "byteLength": n * 12},
                {"buffer": 0, "byteOffset": n * 16, "byteLength": n * 16}],
            "accessors": [
                {"bufferView": 0, "componentType": 5126, "count": n, "type": "SCALAR",
                    "min": [0.0], "max": [end]},
                {"bufferView": 1, "componentType": 5126, "count": n, "type": "VEC3"},
                {"bufferView": 2, "componentType": 5126, "count": n, "type": "VEC4"}],
            "animations": [{"name": "Path",
                "samplers": [{"input": 0, "output": 1}, {"input": 0, "output": 2}],
                "channels": [
                    {"sampler": 0, "target": {"node": 0, "path": "translation"}},
                    {"sampler": 1, "target": {"node": 0, "path": "rotation"}}]}]
        })
        .to_string()
    }
}

fn base64(bytes: &[u8]) -> String {
    const SET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for c in bytes.chunks(3) {
        let v = c
            .iter()
            .enumerate()
            .fold(0u32, |v, (i, b)| v | u32::from(*b) << (16 - 8 * i));
        for i in 0..4 {
            out.push(if i <= c.len() {
                SET[(v >> (18 - 6 * i)) as usize & 63] as char
            } else {
                '='
            });
        }
    }
    out
}

/// The timeline with its undo and redo steps.
#[derive(Clone, Debug, Default)]
pub struct History {
    pub now: Timeline,
    undo: Vec<Timeline>,
    redo: Vec<Timeline>,
}

impl History {
    pub fn new(now: Timeline) -> Self {
        Self {
            now,
            ..Self::default()
        }
    }

    /// Changes the timeline as one step; whether it changed.
    pub fn edit(&mut self, change: impl FnOnce(&mut Timeline)) -> bool {
        let before = self.now.clone();
        change(&mut self.now);
        self.push(before)
    }

    /// Keeps `before` as the step to go back to, after a change made in place.
    pub fn push(&mut self, before: Timeline) -> bool {
        if before == self.now {
            return false;
        }
        if self.undo.len() == 200 {
            self.undo.remove(0);
        }
        self.undo.push(before);
        self.redo.clear();
        true
    }

    pub fn undo(&mut self) -> bool {
        let Some(t) = self.undo.pop() else {
            return false;
        };
        self.redo.push(std::mem::replace(&mut self.now, t));
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(t) = self.redo.pop() else {
            return false;
        };
        self.undo.push(std::mem::replace(&mut self.now, t));
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(x: f64, yaw: f64) -> PositionKeyframe {
        PositionKeyframe {
            position: [x, 64.0, 0.0],
            rotation: [yaw, 0.0, 0.0],
            spectate: None,
            interpolator: None,
        }
    }

    fn timeline() -> Timeline {
        let mut t = Timeline::default();
        for (at, x, yaw) in [(0, 0.0, 170.0), (1000, 10.0, -170.0), (3000, 0.0, 90.0)] {
            t.position.insert(at, key(x, yaw));
        }
        t.time = BTreeMap::from([(0, 5000), (2000, 9000), (3000, 9000)]);
        t
    }

    fn at(p: &Path, t: u32) -> ([f64; 3], [f64; 3]) {
        match p.pose(t) {
            Some(Pose::Free { position, rotation }) => (position, rotation),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn every_path_goes_through_its_keyframes() {
        for kind in Interpolator::ALL {
            let p = timeline().path(kind);
            for (t, x) in [(0, 0.0), (1000, 10.0), (3000, 0.0), (9000, 0.0)] {
                assert!((at(&p, t).0[0] - x).abs() < 1e-6, "{kind:?} {t}");
            }
            // 170 to -170 is a turn of 20 degrees, not of 340.
            let yaw = at(&p, 500).1[0].rem_euclid(360.0);
            assert!((165.0..200.0).contains(&yaw), "{kind:?} {yaw}");
        }
        assert_eq!(at(&timeline().path(Interpolator::Linear), 500).0[0], 5.0);
    }

    #[test]
    fn a_cubic_path_has_no_corner() {
        let p = timeline().path(Interpolator::CubicSpline);
        let x = |t: u32| at(&p, t).0[0];
        let (before, after) = (x(1000) - x(990), x(1010) - x(1000));
        assert!((before - after).abs() < 0.01, "{before} {after}");
    }

    #[test]
    fn a_segment_can_have_its_own_interpolator() {
        let mut t = timeline();
        t.position.get_mut(&1000).unwrap().interpolator = Some(Interpolator::Linear);
        let p = t.path(Interpolator::CubicSpline);
        assert!((at(&p, 2000).0[0] - 5.0).abs() < 1e-9);
        assert!((at(&p, 1000).0[0] - 10.0).abs() < 1e-6);
    }

    #[test]
    fn two_spectator_keyframes_follow_the_entity() {
        let mut t = timeline();
        for at in [1000, 3000] {
            t.position.get_mut(&at).unwrap().spectate = Some(42);
        }
        let p = t.path(Interpolator::default());
        assert_eq!(p.pose(2000), Some(Pose::Spectate(42)));
        assert!(matches!(p.pose(500), Some(Pose::Free { .. })));
    }

    #[test]
    fn replay_time_can_stand_still() {
        let p = timeline().path(Interpolator::Linear);
        assert_eq!(p.replay_time(1000), Some(7000));
        assert_eq!(p.replay_time(2500), Some(9000));
        assert_eq!(p.replay_time(99_000), Some(9000));
    }

    #[test]
    fn paths_need_two_of_each_and_time_forward() {
        assert!(Timeline::default().check().is_err());
        let mut t = timeline();
        assert_eq!(t.check(), Ok(()));
        t.time.insert(2500, 100);
        assert_eq!(t.check(), Err("genmc_replay.error.negative_time"));
    }

    #[test]
    fn synchronizing_keeps_the_speed() {
        let t = timeline();
        assert_eq!(t.synchronized(2000, 11_000, 1.0), Some(4000));
        assert_eq!(t.synchronized(2000, 11_000, 2.0), Some(3000));
        assert_eq!(t.synchronized(2000, 1000, 1.0), None);
    }

    #[test]
    fn history_steps_back_and_forth() {
        let mut h = History::new(timeline());
        assert!(h.edit(|t| {
            t.remove(Row::Time, 0);
        }));
        assert!(!h.edit(|_| {}));
        assert!(h.undo() && h.now == timeline());
        assert!(h.redo() && h.now.time.len() == 2);
        assert!(!h.redo());
    }

    #[test]
    fn a_timeline_reads_back() {
        let mut t = timeline();
        let keys: Vec<u32> = t.position.keys().copied().collect();
        for (at, kind) in keys.into_iter().zip(Interpolator::ALL) {
            t.position.get_mut(&at).unwrap().interpolator = Some(kind);
        }
        let json = serde_json::to_string(&t).unwrap();
        assert_eq!(serde_json::from_str::<Timeline>(&json).unwrap(), t, "{json}");
    }

    #[test]
    fn the_camera_path_is_a_gltf_file() {
        let text = timeline().path(Interpolator::Linear).gltf(10, 30, 70.0, 1.5);
        let v: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(v["buffers"][0]["byteLength"], 320);
        assert_eq!(base64(b"GenMC"), "R2VuTUM=");
    }
}
