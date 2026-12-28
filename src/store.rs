//! What the mod keeps: its library (names, hidden recordings, waiting markers, the render queue)
//! in its data folder, and each replay's project inside the replay.

use crate::render::Task;
use crate::render::settings::Settings;
use crate::timeline::Timeline;
use mod_api::{ClientHost, ConfigPath};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// ReplayMod's marker names for a part to leave out, kept so the files mean the same there.
pub const CUT_START: &str = "_RM_START_CUT";
pub const CUT_END: &str = "_RM_END_CUT";
pub const SPLIT: &str = "_RM_SPLIT";

pub const THUMB: [usize; 2] = [160, 90];

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Library {
    /// The names given to recordings, by id.
    pub names: BTreeMap<String, String>,
    /// Recordings taken off the list.
    pub removed: BTreeSet<String>,
    /// Markers set while recording, waiting for the replay to be opened.
    pub markers: BTreeMap<String, Vec<(u32, String)>>,
    pub queue: Vec<Task>,
    pub settings: Settings,
    /// Keyframes copied from a preset, to paste into this or another replay.
    pub copied: Option<Timeline>,
}

impl Library {
    /// The library; None when it is there but can't be read now, so it is never written over.
    pub fn load(host: &dyn ClientHost) -> Option<Self> {
        let path = ConfigPath::new("library.json").ok()?;
        match host.data_files().read(&path) {
            Ok(data) => Some(Self::parse(host, &data)),
            Err(mod_api::ConfigFileError::NotFound) => Some(Self::default()),
            Err(_) => None,
        }
    }

    fn parse(host: &dyn ClientHost, data: &[u8]) -> Self {
        serde_json::from_slice(data).unwrap_or_else(|_| {
            // Damaged, or a later version's: put aside rather than lost.
            let _ = write(host, "library-old.json", data);
            Self::default()
        })
    }

    pub fn save(&self, host: &dyn ClientHost) -> bool {
        serde_json::to_vec(self).is_ok_and(|b| write(host, "library.json", &b).is_ok())
    }

    /// The recording's file is gone.
    pub fn forget(&mut self, id: &str) {
        self.names.remove(id);
        self.removed.remove(id);
        self.markers.remove(id);
        self.queue.retain(|t| t.recording != id);
    }

    /// The recording's file has another name.
    pub fn renamed(&mut self, from: &str, to: &str) {
        self.names.remove(from);
        if let Some(markers) = self.markers.remove(from) {
            self.markers.insert(to.to_owned(), markers);
        }
        for task in self.queue.iter_mut().filter(|t| t.recording == from) {
            task.recording = to.to_owned();
        }
    }

    pub fn name<'a>(&'a self, id: &'a str) -> &'a str {
        self.names.get(id).map_or(id, String::as_str)
    }
}

/// Writes a file in the mod's data folder; the error is a translation key.
pub fn write(host: &dyn ClientHost, path: &str, bytes: &[u8]) -> Result<(), &'static str> {
    use mod_api::ConfigFileError as E;
    let path = ConfigPath::new(path).map_err(|_| "genmc_replay.error.write")?;
    host.data_files().write(&path, bytes).map_err(|e| match e {
        E::TooLarge => "genmc_replay.error.quota",
        _ => "genmc_replay.error.write",
    })
}

/// A plain folder name from a title the player typed.
pub fn file_name(title: &str) -> String {
    let name: String = title
        .chars()
        .map(|c| if c.is_alphanumeric() || "-_.".contains(c) { c } else { '_' })
        .take(60)
        .collect();
    let name = name.trim_matches(['.', '_']).to_owned();
    if name.is_empty() || !ConfigPath::is_valid_name(&name) {
        "video".into()
    } else {
        name
    }
}

/// A folder under `videos/` nothing is in yet.
pub fn free_folder(host: &dyn ClientHost, title: &str) -> String {
    let base = file_name(title);
    let taken = |name: &str| {
        ConfigPath::new(&format!("videos/{name}"))
            .is_ok_and(|p| !matches!(host.data_files().stat(&p), Ok(None)))
    };
    if !taken(&base) {
        return base;
    }
    (2..1000)
        .map(|i| format!("{base}-{i}"))
        .find(|n| !taken(n))
        .unwrap_or(base)
}

/// A recording's id as a short name that is safe anywhere (FNV-1a).
pub fn short(id: &str) -> String {
    let hash = id.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3)
    });
    format!("{hash:016x}")
}

pub fn save_thumbnail(host: &dyn ClientHost, id: &str, rgba: &[u8]) -> Result<(), &'static str> {
    let data = miniz_oxide::deflate::compress_to_vec(rgba, 6);
    write(host, &format!("thumbs/{}.bin", short(id)), &data)
}

pub fn remove_thumbnail(host: &dyn ClientHost, id: &str) {
    if let Ok(path) = ConfigPath::new(&format!("thumbs/{}.bin", short(id))) {
        let _ = host.data_files().delete(&path);
    }
}

pub fn load_thumbnail(host: &dyn ClientHost, id: &str) -> Option<Vec<u8>> {
    let size = THUMB[0] * THUMB[1] * 4;
    let path = ConfigPath::new(&format!("thumbs/{}.bin", short(id))).ok()?;
    let data = host.data_files().read(&path).ok()?;
    let rgba = miniz_oxide::inflate::decompress_to_vec_with_limit(&data, size).ok()?;
    (rgba.len() == size).then_some(rgba)
}

/// The middle of a picture, shrunk to a thumbnail.
pub fn thumbnail(width: usize, height: usize, rgba: &[u8]) -> Vec<u8> {
    let [w, h] = THUMB;
    let scale = (width as f32 / w as f32).min(height as f32 / h as f32);
    let left = (width as f32 - w as f32 * scale) / 2.0;
    let top = (height as f32 - h as f32 * scale) / 2.0;
    let mut out = Vec::with_capacity(w * h * 4);
    for y in 0..h {
        for x in 0..w {
            let mut sum = [0u32; 3];
            for i in 0..9 {
                let sx = left + (x as f32 + (i % 3) as f32 / 3.0 + 0.16) * scale;
                let sy = top + (y as f32 + (i / 3) as f32 / 3.0 + 0.16) * scale;
                let at = (sy as usize).min(height - 1) * width + (sx as usize).min(width - 1);
                for (s, v) in sum.iter_mut().zip(&rgba[at * 4..]) {
                    *s += u32::from(*v);
                }
            }
            out.extend(sum.map(|s| (s / 9) as u8));
            out.push(255);
        }
    }
    out
}

/// What is saved inside a replay.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Project {
    pub timeline: Timeline,
    /// The keyframe repository.
    pub presets: BTreeMap<String, Timeline>,
    /// Players not drawn, by name, when "remember" is on.
    pub hidden: BTreeSet<String>,
    pub remember_hidden: bool,
}

/// The parts between cut markers; one left open runs to the end.
pub fn cuts(markers: &[(u32, &str)], duration: u32) -> Vec<(u32, u32)> {
    let mut out = Vec::new();
    let mut from = None;
    for &(t, name) in markers {
        match name {
            CUT_START => from = from.or(Some(t)),
            CUT_END => out.extend(from.take().filter(|f| *f < t).map(|f| (f, t))),
            _ => {}
        }
    }
    out.extend(from.filter(|f| *f < duration).map(|f| (f, duration)));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cuts_pair_up() {
        let m = [
            (100, CUT_START),
            (200, "x"),
            (300, CUT_END),
            (400, CUT_END),
            (900, CUT_START),
        ];
        assert_eq!(cuts(&m, 1000), [(100, 300), (900, 1000)]);
    }

    #[test]
    fn a_renamed_recording_keeps_its_markers() {
        let mut library = Library::default();
        library.names.insert("a".into(), "shown".into());
        library.markers.insert("a".into(), vec![(5, "x".into())]);
        library.renamed("a", "b");
        assert_eq!(library.name("b"), "b");
        assert_eq!(library.markers["b"], [(5, "x".to_owned())]);
        library.forget("b");
        assert_eq!(library, Library::default());
    }

    #[test]
    fn titles_become_folder_names() {
        assert_eq!(file_name("Ada savaşı: 1/2"), "Ada_savaşı__1_2");
        assert_eq!(file_name("../.."), "video");
        assert_eq!(file_name("CON"), "video");
    }

    #[test]
    fn thumbnails_keep_the_middle() {
        let t = thumbnail(400, 90, &[9; 400 * 90 * 4]);
        assert_eq!(t.len(), 160 * 90 * 4);
        assert_eq!(t[..4], [9, 9, 9, 255]);
    }
}
