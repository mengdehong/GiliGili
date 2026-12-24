//! One wheel policy for stage, live and pop-out players. Hosts normalize
//! positive horizontal movement to forward and positive vertical to louder.
use super::Volume;

pub const VOLUME_STEP: f32 = 10.;

/// Keep sub-percent trackpad movement across events, per control. Excess
/// movement at an output limit must not delay a change of direction.
#[derive(Clone, Copy, Default)]
pub struct VolumeSteps {
    remainder: f32,
}

impl VolumeSteps {
    pub fn step(&mut self, volume: Volume, delta: f32) -> u16 {
        if !delta.is_finite() {
            return volume.level;
        }
        let precise =
            (f32::from(volume.level) + delta + self.remainder).clamp(0., f32::from(volume.limit));
        let level = precise.round();
        self.remainder = precise - level;
        level as u16
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ScrollAction {
    Volume(f32),
    Seek(f64),
}

impl ScrollAction {
    pub fn lines(x: f32, y: f32) -> Option<Self> {
        if !x.is_finite() || !y.is_finite() {
            return None;
        }
        if x.abs() > y.abs() {
            Some(Self::Seek(f64::from(x) * 0.75))
        } else if y != 0. {
            Some(Self::Volume(y.signum() * VOLUME_STEP))
        } else {
            None
        }
    }

    pub fn points(x: f32, y: f32, size: [f32; 2]) -> Option<Self> {
        if !x.is_finite() || !y.is_finite() {
            return None;
        }
        if x.abs() > y.abs() && size[0] > 0. {
            Some(Self::Seek(f64::from(x / size[0]) * 90.))
        } else if y != 0. && size[1] > 0. {
            Some(Self::Volume(y / size[1] * 200.))
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn volume_steps_keep_fractional_movement_and_discard_overflow() {
        let mut steps = VolumeSteps::default();
        let mut volume = Volume { limit: 200, ..Volume::default() };
        for delta in [0.35, 0.35, 0.3] {
            volume.level = steps.step(volume, delta);
        }
        assert_eq!(volume.level, 101);
        volume.level = steps.step(volume, 110.);
        assert_eq!(volume.level, 200);
        volume.level = steps.step(volume, -1.);
        assert_eq!(volume.level, 199);
        volume.level = steps.step(volume, -230.);
        assert_eq!(volume.level, 0);
        assert_eq!(steps.step(volume, 2.), 2);
    }

    #[test]
    fn line_and_precise_deltas_keep_their_native_units() {
        use ScrollAction::*;
        assert_eq!(ScrollAction::lines(-2., 1.), Some(Seek(-1.5)));
        assert_eq!(ScrollAction::lines(1., -1.), Some(Volume(-10.)));
        assert_eq!(ScrollAction::points(120., 0., [480., 200.]), Some(Seek(22.5)));
        assert_eq!(ScrollAction::points(0., -25., [480., 200.]), Some(Volume(-25.)));
        assert_eq!(ScrollAction::lines(0., 0.), None);
        assert_eq!(ScrollAction::lines(f32::INFINITY, 1.), None);
    }
}
