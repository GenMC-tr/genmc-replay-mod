//! The camera's flight: ReplayMod's two controllers, "Classic" (`ClassicCameraController`) and
//! "Vanilla-ish" (`VanillaCameraController`).

use glam::DVec3;

/// Degrees the view turns per unit of mouse motion, as vanilla's default sensitivity turns it.
pub const DEGREES_PER_MOTION: f64 = 0.15;

/// The movement keys held, each axis -1, 0 or 1.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Keys {
    pub forward: f64,
    pub right: f64,
    pub up: f64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Controller {
    /// Flies where it looks, gathering and losing speed.
    #[default]
    Classic,
    /// Flies level and at once, as in creative mode.
    Vanilla,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Flight {
    pub position: DVec3,
    pub yaw: f64,
    pub pitch: f64,
    pub roll: f64,
    pub controller: Controller,
    /// Classic: the most blocks a second.
    max_speed: f64,
    direction: DVec3,
    motion: f64,
    /// Vanilla: the speed is 2^(speed/300 + 1) blocks a second.
    exponent: f64,
}

impl Default for Flight {
    fn default() -> Self {
        Self {
            position: DVec3::ZERO,
            yaw: 0.0,
            pitch: 0.0,
            roll: 0.0,
            controller: Controller::Classic,
            max_speed: 10.0,
            direction: DVec3::ZERO,
            motion: 0.0,
            exponent: 700.0,
        }
    }
}

/// The unit vector along a yaw and pitch.
pub fn ahead(yaw: f64, pitch: f64) -> DVec3 {
    let (yaw, pitch) = (yaw.to_radians(), pitch.to_radians());
    DVec3::new(
        -yaw.sin() * pitch.cos(),
        -pitch.sin(),
        yaw.cos() * pitch.cos(),
    )
}

impl Flight {
    pub fn place(&mut self, position: [f64; 3], rotation: [f64; 3]) {
        self.position = DVec3::from_array(position);
        [self.yaw, self.pitch, self.roll] = rotation;
        self.motion = 0.0;
    }

    pub fn turn(&mut self, yaw: f64, pitch: f64) {
        self.yaw = (self.yaw + yaw + 180.0).rem_euclid(360.0) - 180.0;
        self.pitch = (self.pitch + pitch).clamp(-90.0, 90.0);
    }

    /// Wheel steps: up is faster. Answers the speed in blocks a second.
    pub fn adjust_speed(&mut self, steps: f64) -> f64 {
        match self.controller {
            Controller::Classic => {
                self.max_speed = (self.max_speed * 1.15f64.powf(steps)).clamp(0.2, 2000.0);
                self.max_speed
            }
            Controller::Vanilla => {
                self.exponent = (self.exponent + steps * 30.0).clamp(-1000.0, 2000.0);
                self.vanilla_speed()
            }
        }
    }

    fn vanilla_speed(&self) -> f64 {
        (self.exponent / 300.0 + 1.0).exp2()
    }

    pub fn fly(&mut self, keys: Keys, seconds: f64) {
        let seconds = seconds.clamp(0.0, 0.25);
        let side = DVec3::new(
            -self.yaw.to_radians().cos(),
            0.0,
            -self.yaw.to_radians().sin(),
        );
        let level = self.controller == Controller::Vanilla;
        let front = ahead(self.yaw, if level { 0.0 } else { self.pitch });
        let wish =
            (front * keys.forward + side * keys.right + DVec3::Y * keys.up).normalize_or_zero();
        if level {
            self.position += wish * self.vanilla_speed() * seconds;
            return;
        }
        // Speed doubles from a twentieth of the most while a key is held, and dies away after.
        let threshold = self.max_speed / 20.0;
        let decay = (-5.0 * seconds).exp();
        if wish == DVec3::ZERO {
            self.motion *= decay;
        } else {
            self.motion = (self.motion.max(threshold) / decay).min(self.max_speed);
            let blend = 1.0 - (-12.0 * seconds).exp();
            self.direction = self.direction.lerp(wish, blend).normalize_or(wish);
        }
        if self.motion >= threshold {
            self.position += self.direction * self.motion * seconds;
        }
    }
}

/// Where a ray from `from` along `d` enters the box, if it does.
pub fn hit(from: DVec3, d: DVec3, low: DVec3, high: DVec3) -> Option<f64> {
    let inverse = d.recip();
    let (a, b) = ((low - from) * inverse, (high - from) * inverse);
    let (near, far) = (a.min(b).max_element(), a.max(b).min_element());
    (far >= near.max(0.0)).then_some(near.max(0.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    const FORWARD: Keys = Keys {
        forward: 1.0,
        right: 0.0,
        up: 0.0,
    };

    #[test]
    fn classic_flies_where_it_looks() {
        let mut f = Flight::default();
        f.place([0.0; 3], [90.0, 45.0, 0.0]);
        for _ in 0..60 {
            f.fly(FORWARD, 1.0 / 60.0);
        }
        assert!(f.position.x < -1.0 && f.position.y < -1.0 && f.position.z.abs() < 1e-6);
        let before = f.position;
        for _ in 0..300 {
            f.fly(Keys::default(), 1.0 / 60.0);
        }
        let stopped = f.position;
        f.fly(Keys::default(), 0.1);
        assert!(stopped != before && f.position == stopped);
    }

    #[test]
    fn vanilla_stays_level() {
        let mut f = Flight {
            controller: Controller::Vanilla,
            ..Flight::default()
        };
        f.place([0.0; 3], [0.0, 60.0, 0.0]);
        f.fly(FORWARD, 0.1);
        assert!(f.position.y == 0.0 && f.position.z > 0.0);
    }

    #[test]
    fn rays_meet_boxes_in_front() {
        let (low, high) = (DVec3::new(-1.0, -1.0, 4.0), DVec3::new(1.0, 1.0, 6.0));
        assert_eq!(hit(DVec3::ZERO, ahead(0.0, 0.0), low, high), Some(4.0));
        assert_eq!(hit(DVec3::ZERO, ahead(180.0, 0.0), low, high), None);
    }
}
