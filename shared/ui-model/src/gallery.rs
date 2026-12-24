//! Geometry in logical display units. The hosts own pointer routing,
//! decoder requests and the native image lifetime.
const READING_WIDTH: f32 = 840.;
const MAX_AUTO_SCALE: f32 = 2.;

pub fn tall(width: f32, height: f32) -> bool {
    height > width * 2.5
}

/// Fit ordinary pictures inside the available area. Long screenshots open
/// at a reading width, with the first line at the top of the viewport.
pub fn automatic_scale([w, h]: [f32; 2], [width, height]: [f32; 2]) -> f32 {
    let factor = if tall(w, h) {
        width.min(READING_WIDTH) / w
    } else {
        (width / w).min(height / h)
    };
    factor.min(MAX_AUTO_SCALE)
}

/// Move a corner so the image point at `anchor` stays under the pointer.
pub fn zoom_origin(origin: f32, anchor: f32, ratio: f32) -> f32 {
    anchor - (anchor - origin) * ratio
}

pub fn wheel_factor(points_up: f32) -> f32 {
    (points_up * 0.004).clamp(-0.5, 0.5).exp()
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Thumb {
    pub top: f32,
    pub height: f32,
}

pub fn scroll_thumb(track: f32, content: f32, offset: f32) -> Option<Thumb> {
    if track <= 0. || content <= track {
        return None;
    }
    let height = (track * (track / content)).max(24.).min(track);
    let progress = (offset / (content - track)).clamp(0., 1.);
    Some(Thumb { top: (track - height) * progress, height })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn automatic_scale_keeps_the_desktop_reading_width_and_enlargement_limit() {
        assert!(!tall(100., 250.));
        assert!(tall(100., 251.));
        assert_eq!(automatic_scale([100., 500.], [1280., 720.]), 2.);
        assert_eq!(automatic_scale([420., 2000.], [1280., 720.]), 2.);
        assert_eq!(automatic_scale([1000., 4000.], [1600., 800.]), 0.84);
        assert_eq!(automatic_scale([1000., 4000.], [360., 720.]), 0.36);
        assert_eq!(automatic_scale([1000., 1500.], [1600., 750.]), 0.5);
    }

    #[test]
    fn thumb_always_stays_in_the_reading_area() {
        assert_eq!(scroll_thumb(0., 900., 1.), None);
        assert_eq!(scroll_thumb(200., 200., 1.), None);
        assert_eq!(scroll_thumb(200., 800., 300.), Some(Thumb { top: 75., height: 50. }));
        assert_eq!(scroll_thumb(200., 8_000., 9_000.), Some(Thumb { top: 176., height: 24. }));
        assert_eq!(scroll_thumb(15., 100., -50.), Some(Thumb { top: 0., height: 15. }));
    }

    #[test]
    fn wheel_zoom_is_reversible_around_a_fixed_pointer() {
        let first = zoom_origin(-30., 200., wheel_factor(24.));
        let second = zoom_origin(first, 200., wheel_factor(-24.));
        assert!((second + 30.).abs() < 0.0001);
        assert!(wheel_factor(1e5) < 1.65);
    }
}
