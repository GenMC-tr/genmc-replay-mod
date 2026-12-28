//! What a render makes: ReplayMod's render settings (`RenderSettings`), with the encoders built in.

use serde::{Deserialize, Serialize};

/// The picture's projection.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Method {
    #[default]
    Default,
    Stereoscopic,
    Cubic,
    Equirectangular,
    Ods,
}

impl Method {
    pub const ALL: [Self; 5] = [
        Self::Default,
        Self::Stereoscopic,
        Self::Cubic,
        Self::Equirectangular,
        Self::Ods,
    ];
    pub fn key(self) -> &'static str {
        match self {
            Self::Default => "genmc_replay.render.method.default",
            Self::Stereoscopic => "genmc_replay.render.method.stereoscopic",
            Self::Cubic => "genmc_replay.render.method.cubic",
            Self::Equirectangular => "genmc_replay.render.method.equirectangular",
            Self::Ods => "genmc_replay.render.method.ods",
        }
    }
    pub fn spherical(self) -> bool {
        matches!(self, Self::Equirectangular | Self::Ods)
    }
}

/// The file a render ends in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Preset {
    #[default]
    Mp4,
    Mp4High,
    Mp4Potato,
    Png,
    Exr,
}

impl Preset {
    pub const ALL: [Self; 5] = [
        Self::Mp4,
        Self::Mp4High,
        Self::Mp4Potato,
        Self::Png,
        Self::Exr,
    ];
    pub fn key(self) -> &'static str {
        match self {
            Self::Mp4 => "genmc_replay.render.preset.mp4",
            Self::Mp4High => "genmc_replay.render.preset.mp4_high",
            Self::Mp4Potato => "genmc_replay.render.preset.mp4_potato",
            Self::Png => "genmc_replay.render.preset.png",
            Self::Exr => "genmc_replay.render.preset.exr",
        }
    }
    pub fn video(self) -> bool {
        matches!(self, Self::Mp4 | Self::Mp4High | Self::Mp4Potato)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub method: Method,
    pub preset: Preset,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    /// Megabits a second, for [`Preset::Mp4`].
    pub bitrate: u32,
    pub name_tags: bool,
    pub hud: bool,
    pub stabilize_yaw: bool,
    pub stabilize_pitch: bool,
    pub stabilize_roll: bool,
    /// The sky's colour, as `0xRRGGBB`.
    pub chroma_key: Option<u32>,
    /// Horizontal degrees of a spherical video.
    pub spherical_fov: u32,
    pub spherical_metadata: bool,
    pub camera_path: bool,
    /// Samples a pixel along each axis: 1, 2, 4 or 8.
    pub anti_aliasing: u32,
}

impl Default for Settings {
    fn default() -> Self {
        // A phone starts with a video it can finish.
        let (width, height, fps, bitrate) = if crate::state::MOBILE {
            (1280, 720, 30, 8)
        } else {
            (1920, 1080, 60, 20)
        };
        Self {
            method: Method::Default,
            preset: Preset::Mp4,
            width,
            height,
            fps,
            bitrate,
            name_tags: true,
            hud: false,
            stabilize_yaw: false,
            stabilize_pitch: false,
            stabilize_roll: false,
            chroma_key: None,
            spherical_fov: 360,
            spherical_metadata: true,
            camera_path: false,
            anti_aliasing: 1,
        }
    }
}

/// Why settings can't be rendered, as a translation key.
pub type Problem = &'static str;

impl Settings {
    pub fn check(&self) -> Result<(), Problem> {
        let (w, h) = (self.width, self.height);
        if !(16..=8192).contains(&w) || !(16..=8192).contains(&h) {
            return Err("genmc_replay.render.error.size");
        }
        if self.preset.video() && (w % 2 != 0 || h % 2 != 0) {
            return Err("genmc_replay.render.error.even");
        }
        if !(1..=240).contains(&self.fps) {
            return Err("genmc_replay.render.error.fps");
        }
        match self.method {
            Method::Stereoscopic if w % 4 != 0 => Err("genmc_replay.render.error.even"),
            Method::Cubic if w % 4 != 0 || h % 3 != 0 || w / 4 != h / 3 => {
                Err("genmc_replay.render.error.cubic")
            }
            Method::Equirectangular if self.spherical_fov == 360 && w != h * 2 => {
                Err("genmc_replay.render.error.equirectangular")
            }
            Method::Ods if w != h => Err("genmc_replay.render.error.ods"),
            _ => Ok(()),
        }
    }

    /// The nearest size this method can take, from the height.
    pub fn fit(&mut self) {
        match self.method {
            Method::Cubic => {
                let face = (self.height / 3).max(16) & !1;
                (self.width, self.height) = (face * 4, face * 3);
            }
            Method::Equirectangular => self.width = self.height * 2,
            Method::Ods => self.width = self.height,
            _ => {}
        }
    }

    pub fn bits_per_second(&self) -> u32 {
        let pixels = u64::from(self.width) * u64::from(self.height) * u64::from(self.fps);
        let by_pixel = |per_mille: u64| (pixels * per_mille / 1000).clamp(200_000, 300_000_000);
        match self.preset {
            Preset::Mp4High => by_pixel(450) as u32,
            Preset::Mp4Potato => by_pixel(12) as u32,
            _ => self.bitrate.clamp(1, 300) * 1_000_000,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_follow_the_projection() {
        let mut s = Settings::default();
        assert_eq!(s.check(), Ok(()));
        s.width = 1921;
        assert!(s.check().is_err());
        for method in Method::ALL {
            let mut s = Settings {
                method,
                ..Settings::default()
            };
            s.fit();
            assert_eq!(s.check(), Ok(()), "{method:?}");
        }
    }

    #[test]
    fn older_settings_still_read() {
        let s: Settings = serde_json::from_str(r#"{"width":1280,"height":720}"#).unwrap();
        assert_eq!((s.width, s.fps), (1280, Settings::default().fps));
    }
}
