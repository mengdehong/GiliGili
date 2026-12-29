pub mod brand;
pub mod glyph;

pub const CHEVRON_TURN_MS: u64 = 150;
pub const CONFIRM_POP_UP_MS: u64 = 65;
pub const CONFIRM_POP_SETTLE_MS: u64 = 85;
pub const CONFIRM_POP_MS: u64 = CONFIRM_POP_UP_MS + CONFIRM_POP_SETTLE_MS;
pub const CONFIRM_POP_START_SCALE: f32 = 0.86;
pub const CONFIRM_POP_PEAK_SCALE: f32 = 1.18;

pub const TOGGLE_PULSE_MS: u64 = 140;
pub const TOGGLE_PULSE_START_SCALE: f32 = 0.86;
pub const TOGGLE_PULSE_PEAK_SCALE: f32 = 1.05;

pub const REJECT_SHAKE_MS: u64 = 180;
pub const REJECT_SHAKE_PX: f32 = 2.5;

pub const COVER_REVEAL_MAX_WAIT_MS: u64 = 32;
pub const COVER_REVEAL_ROW_DELAY_MS: u64 = 12;
pub const COVER_REVEAL_COLUMN_DELAY_MS: u64 = 6;
pub const COVER_REVEAL_ENTRANCE_MS: u64 = 140;
pub const COVER_REVEAL_QUICK_FADE_MS: u64 = 80;
pub const COVER_REVEAL_INITIAL_SCALE: f32 = 0.985;
pub const COVER_REVEAL_INITIAL_TEXT: f32 = 0.45;

pub fn ease_out_cubic(t: f32) -> f32 {
    let inv = 1. - t.clamp(0., 1.);
    1. - inv * inv * inv
}

pub fn chevron_degrees(from_open: bool, to_open: bool, t: f32) -> f32 {
    let start = if from_open { 180. } else { 0. };
    let end = if to_open { 180. } else { 0. };
    start + (end - start) * ease_out_cubic(t)
}

pub fn confirm_pop_scale(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    let split = CONFIRM_POP_UP_MS as f32 / CONFIRM_POP_MS as f32;
    if t <= split {
        let p = ease_out_cubic(t / split);
        CONFIRM_POP_START_SCALE + (CONFIRM_POP_PEAK_SCALE - CONFIRM_POP_START_SCALE) * p
    } else {
        let p = ease_out_cubic((t - split) / (1. - split));
        CONFIRM_POP_PEAK_SCALE + (1. - CONFIRM_POP_PEAK_SCALE) * p
    }
}

pub fn toggle_pulse_scale(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    if t <= 0.55 {
        let p = ease_out_cubic(t / 0.55);
        TOGGLE_PULSE_START_SCALE + (TOGGLE_PULSE_PEAK_SCALE - TOGGLE_PULSE_START_SCALE) * p
    } else {
        let p = ease_out_cubic((t - 0.55) / 0.45);
        TOGGLE_PULSE_PEAK_SCALE + (1. - TOGGLE_PULSE_PEAK_SCALE) * p
    }
}

pub fn reject_shake_px(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    let points = [
        (0.0, 0.0),
        (0.22, -REJECT_SHAKE_PX),
        (0.50, REJECT_SHAKE_PX),
        (0.76, -REJECT_SHAKE_PX * 0.48),
        (1.0, 0.0),
    ];
    for pair in points.windows(2) {
        let (t0, v0) = pair[0];
        let (t1, v1) = pair[1];
        if t <= t1 {
            let p = ((t - t0) / (t1 - t0)).clamp(0., 1.);
            return v0 + (v1 - v0) * p;
        }
    }
    0.
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chevron_turns_between_zero_and_half_turn() {
        assert_eq!(chevron_degrees(false, true, 0.), 0.);
        assert_eq!(chevron_degrees(false, true, 1.), 180.);
        assert!(chevron_degrees(false, true, 0.5) > 90.);
        assert_eq!(chevron_degrees(true, false, 0.), 180.);
        assert_eq!(chevron_degrees(true, false, 1.), 0.);
    }

    #[test]
    fn pop_and_pulse_settle_at_unit_scale() {
        assert!((confirm_pop_scale(0.) - CONFIRM_POP_START_SCALE).abs() < 1e-5);
        assert!(confirm_pop_scale(0.45) > 1.1);
        assert!((confirm_pop_scale(1.) - 1.).abs() < 1e-5);

        assert!((toggle_pulse_scale(0.) - TOGGLE_PULSE_START_SCALE).abs() < 1e-5);
        assert!(toggle_pulse_scale(0.55) >= 1.04);
        assert!((toggle_pulse_scale(1.) - 1.).abs() < 1e-5);
    }

    #[test]
    fn reject_shake_starts_and_ends_at_rest() {
        assert_eq!(reject_shake_px(0.), 0.);
        assert!(reject_shake_px(0.22) < 0.);
        assert!(reject_shake_px(0.50) > 0.);
        assert_eq!(reject_shake_px(1.), 0.);
    }
}
