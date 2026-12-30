#[rustfmt::skip]
#[path = "../../../../shared/ui-model/src/motion/brand.rs"]
mod artwork;
pub use artwork::MARK as BRAND_MARK;

use super::icon;
use nsh_core::{
    canvas::{CanvasGradient, FillRule, svg_path},
    geometry::percentage,
    prelude::*,
};

#[derive(Clone, Copy)]
pub struct Brand(AnimatedValue);

impl Brand {
    pub fn reveal() -> Self {
        Self::animate(artwork::DURATION_MS as f32, Easing::Linear)
    }

    pub fn refract() -> Self {
        let tangent = 0.58 / 3.;
        Self::animate(
            208.,
            Easing::Bezier(1. / 3., tangent, 2. / 3., 1. - tangent),
        )
    }

    fn animate(duration: f32, easing: Easing) -> Self {
        let phase = animated_value(0.);
        if untracked(reduce_motion) {
            phase.set(1.);
        } else {
            let _ = phase.timing(1., duration, easing);
            effect(move || {
                if reduce_motion() {
                    phase.stop();
                    phase.set(1.);
                }
            });
            cleanup(move || phase.stop());
        }
        Self(phase)
    }

    pub fn badge(self) -> View {
        let size = artwork::MARK_SIZE;
        let offsets = artwork::PHASES.map(|t| artwork::edge_offset(t, size));
        let offset = self.0.interpolate(&artwork::PHASES, &offsets);
        view()
            .size(px(artwork::BADGE_SIZE))
            .flex_none()
            .rounded(px(artwork::BADGE_SIZE * 0.25))
            .bg(rgb(artwork::PLATE))
            .items_center()
            .justify_center()
            .child(
                Self::layers(size)
                    .child(
                        view()
                            .absolute()
                            .inset_0()
                            .bind_translate_x(&offset)
                            .child(icon(artwork::EDGE, size, || rgb(artwork::BLUE))),
                    )
                    .child(icon(BRAND_MARK, size, || rgb(artwork::INK))),
            )
    }

    pub fn login(self, size: f32) -> View {
        let offset = self.0.interpolate(&[0., 1.], &[START, END]);
        let edge = svg_path(artwork::path_data(artwork::EDGE).unwrap_or_default());
        let mark = svg_path(artwork::path_data(BRAND_MARK).unwrap_or_default());
        let scale = size / 128.;
        Self::layers(size).child(
            canvas(move || {
                let dark = crate::tokens::is_dark();
                let blue = rgb(if dark { artwork::SKY } else { artwork::BLUE });
                let background = crate::tokens::BG.rgba();
                let reduced = reduce_motion();
                let mut painter = Painter::new().scale(scale, scale).translate(2., 0.);
                for (path, color) in [(&edge, blue), (&mark, crate::tokens::INK.rgba())] {
                    painter = if reduced {
                        painter.fill_color(color).fill_path(path, FillRule::NonZero)
                    } else {
                        painter
                            .save()
                            .clip_path(path, FillRule::NonZero)
                            .translate(&offset, 0.)
                            .fill_style(refraction(color, blue, background, dark))
                            .fill_rect(-END, 0., END + 128., 128.)
                            .restore()
                    };
                }
                painter
            })
            .size(px(size)),
        )
    }

    fn layers(size: f32) -> View {
        view()
            .relative()
            .size(px(size))
            .flex_none()
            .pointer_events(PointerEvents::None)
    }
}

const START: f32 = 35.;
const END: f32 = 228.;

fn refraction(color: Rgba, blue: Rgba, background: Rgba, dark: bool) -> CanvasGradient {
    let slope = 0.83;
    let axis = |distance: f32| {
        let x = distance / (1. + slope * slope);
        point(px(x), px(x * slope))
    };
    let [highlight, rim, shade] = if dark {
        [0xd6f8ff, 0x83deff, 0x379dff]
    } else {
        [0x80d7ff, 0x379eff, 0x166bce]
    };
    CanvasGradient::linear(axis(-42.), axis(22.))
        .add_color_stop(percentage(0.), color)
        .add_color_stop(percentage(0.28), color.blend(blue.alpha(0.16)))
        .add_color_stop(percentage(0.53), blue)
        .add_color_stop(percentage(0.63), rgb(highlight))
        .add_color_stop(percentage(0.666), rgb(rim))
        .add_color_stop(percentage(0.705), rgb(shade))
        .add_color_stop(percentage(0.81), background.blend(blue.alpha(0.53)))
        .add_color_stop(percentage(1.), background.blend(color.alpha(0.13)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use nsh_core::{
        ApproxTextEngine, Core, MountItem,
        animation::{AnimationOp, Animator},
        canvas::{CanvasOp, Drawing, GradientShape, Paint},
        element::Root,
    };

    #[component]
    fn BrandFixture() -> impl IntoElement {
        view().child(Brand::refract().login(80.))
    }

    fn refraction(items: &[MountItem]) -> Option<&Drawing> {
        items.iter().find_map(|item| {
            let MountItem::Canvas { drawing, .. } = item else {
                return None;
            };
            drawing
                .ops
                .iter()
                .any(|op| matches!(op, CanvasOp::FillStyle(Paint::Gradient(_))))
                .then_some(drawing.as_ref())
        })
    }

    fn starts(item: &MountItem) -> bool {
        matches!(
            item,
            MountItem::Animation(AnimationOp::Start { .. } | AnimationOp::StartComposite { .. })
        )
    }

    #[test]
    fn login_refracts_both_layers_once_in_208_ms() -> Result<(), &'static str> {
        let mut core = Core::new(ApproxTextEngine, Size::new(px(320.), px(200.)));
        core.mount_root(&Root::of::<BrandFixture>());
        let batch = core.commit().ok_or("expected login mark")?;
        assert_eq!(batch.items.iter().filter(|op| starts(op)).count(), 1);
        let drawing = refraction(&batch.items).ok_or("missing refraction")?;
        assert_eq!(
            drawing
                .ops
                .iter()
                .filter(|op| matches!(op, CanvasOp::Clip(Some(_), _)))
                .count(),
            2
        );
        assert_eq!(drawing.slots.len(), 1);
        let mut layers = 0;
        for op in &drawing.ops {
            if let CanvasOp::FillStyle(Paint::Gradient(gradient)) = op {
                layers += 1;
                let GradientShape::Linear { start, end } = gradient.shape else {
                    return Err("expected linear refraction");
                };
                let delta = end - start;
                assert!((delta.y.0 / delta.x.0 - 0.83).abs() < 0.001);
                assert_eq!(gradient.stops.len(), 8);
                assert_eq!(gradient.stops[3].1, rgb(0xd6f8ff).into());
            }
        }
        assert_eq!(layers, 2);
        let mut animator = Animator::default();
        for item in &batch.items {
            animator.apply(item);
        }
        for (ms, expected) in [(0., 35.), (104., 131.5), (208., 228.)] {
            animator.tick(ms / 1000.);
            assert!((animator.value(drawing.slots[0]) - expected).abs() < 0.1);
        }
        animator.tick(0.21);
        assert!(!animator.animating());
        Ok(())
    }

    #[test]
    fn login_respects_initial_and_live_motion_preferences() -> Result<(), &'static str> {
        let environment = |reduce_motion| Environment {
            reduce_motion,
            ..Default::default()
        };
        for reduced in [false, true] {
            let mut core = Core::new(ApproxTextEngine, Size::new(px(320.), px(200.)));
            core.set_environment(environment(reduced));
            core.mount_root(&Root::of::<BrandFixture>());
            let batch = core.commit().ok_or("expected login mark")?;
            assert_eq!(batch.items.iter().any(starts), !reduced);
            assert_eq!(refraction(&batch.items).is_some(), !reduced);
            if !reduced {
                core.set_environment(environment(true));
                let update = core.commit().ok_or("expected static mark")?;
                assert!(refraction(&update.items).is_none());
                assert!(update.items.iter().any(|op| matches!(
                    op,
                    MountItem::Animation(AnimationOp::Set { value: 1., .. })
                )));
            }
            core.set_environment(environment(false));
            if let Some(update) = core.commit() {
                assert!(!update.items.iter().any(starts));
            }
        }
        Ok(())
    }
}
