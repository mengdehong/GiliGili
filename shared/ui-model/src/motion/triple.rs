use std::time::Duration;

pub const TAP: Duration = Duration::from_millis(300);
pub const CHARGE: Duration = Duration::from_millis(1000);
pub const REWIND: Duration = Duration::from_millis(160);
pub const WAVE_STEP: Duration = Duration::from_millis(56);
pub const LABEL: Duration = Duration::from_millis(400);

pub fn tint_base(dark: bool) -> u32 {
    if dark { 0xd9f1ff } else { 0xcbeaff }
}

pub fn tint_strength(progress: f32) -> f32 {
    0.15 + 0.66 * progress
}

pub fn thumb_scale(progress: f32) -> f32 {
    1. + 0.18 * progress
}

pub fn thumb_degrees(progress: f32) -> f32 {
    (progress * 4. * std::f32::consts::TAU).sin() * 8. * (progress * 4.).min(1.)
}

pub fn fill_height(progress: f32) -> f32 {
    if progress <= 0. || progress >= 1. {
        progress
    } else {
        (2. + 20. * progress) / 24.
    }
}

pub fn radius(size: f32) -> f32 {
    size * 15. / 22.
}

pub fn stroke(size: f32) -> f32 {
    size * 1.7 / 22.
}
