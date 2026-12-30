use super::{UiContext, sheet::SheetPresentation};
use nsh_core::{LayoutAnimation, LayoutCurve, LayoutTransition, prelude::*};

fn spec(axis: MotionChannel, offset: f32, opacity: f32, ms: f32) -> MotionSpec {
    MotionSpec::new(KeyframeTiming::new(ms).easing(Easing::Bezier(0.2, 0., 0., 1.)))
        .values(MotionChannel::Opacity, [opacity, 1.])
        .values(axis, [offset, 0.])
}

fn horizontal(x: f32, opacity: f32, ms: f32) -> MotionSpec {
    spec(MotionChannel::TranslateX, x, opacity, ms)
}

pub(crate) fn fade(ms: f32) -> impl FnOnce(View) -> View {
    move |v| {
        if untracked(reduce_motion) {
            return v;
        }
        let enter = MotionSpec::new(KeyframeTiming::new(ms).easing(Easing::EaseOut))
            .values(MotionChannel::Opacity, [0., 1.]);
        v.bind_motion(&motion().entering(enter))
    }
}

pub(crate) fn skeleton_pulse(ctx: Memo<UiContext>) -> impl FnOnce(View) -> View {
    move |v| {
        if ctx.get_untracked().is_tv() || untracked(reduce_motion) {
            return v;
        }
        let opacity = animated_value(1.0);
        let pulse = Animation::sequence([
            Animation::timing(&opacity, 0.55, Timing::new(900., Easing::EaseInOut)),
            Animation::timing(&opacity, 1.0, Timing::new(900., Easing::EaseInOut)),
        ])
        .looped(None);
        let _ = pulse.start();
        cleanup(move || pulse.stop());
        v.bind_opacity(&opacity)
    }
}

pub(crate) fn panel(ctx: Memo<UiContext>) -> View {
    view().map(dialog(ctx))
}

pub(crate) fn sheet(ctx: Memo<UiContext>, presentation: SheetPresentation) -> View {
    super::back::layer(enter_sheet(ctx, presentation), presentation.into())
}

pub(crate) fn enter_sheet(ctx: Memo<UiContext>, presentation: SheetPresentation) -> View {
    if ctx.get_untracked().is_tv() || untracked(reduce_motion) {
        return view();
    }
    if presentation == SheetPresentation::BottomSheet {
        let rise = spec(MotionChannel::TranslateY, 18., 0.68, 155.);
        view().bind_motion(&motion().entering(rise))
    } else {
        overlay()
    }
}

pub(crate) fn dialog(ctx: Memo<UiContext>) -> impl FnOnce(View) -> View {
    move |v| {
        if ctx.get_untracked().is_tv() || untracked(reduce_motion) {
            return v;
        }
        super::back::layer(
            v.bind_motion(&motion().entering(spec(MotionChannel::TranslateY, 6., 0.56, 135.))),
            super::back::Layer::Dialog,
        )
    }
}

pub(crate) fn overlay() -> View {
    if untracked(reduce_motion) {
        return view();
    }
    if try_os() != Some(nsh_core::platform::Os::Android) {
        cleanup(move || {
            if !reduce_motion() {
                animate_layout(LayoutAnimation {
                    delete: Some(LayoutTransition::new(LayoutCurve::EaseOut, 110.)),
                    ..Default::default()
                });
            }
        });
    }
    view().bind_motion(&motion().entering(horizontal(10., 0.45, 145.)))
}

pub(crate) fn page(ctx: Memo<UiContext>) -> View {
    navigate(ctx, false)
}

pub(crate) fn navigate(ctx: Memo<UiContext>, back: bool) -> View {
    let policy = ctx.get_untracked();
    if policy.is_tv() || untracked(reduce_motion) || super::back::returning() {
        return view();
    }
    let enter = if back {
        horizontal(-12., 0.8, 145.)
    } else {
        horizontal(if policy.is_phone() { 22. } else { 14. }, 0.74, 180.)
    };
    view().bind_motion(&motion().entering(enter))
}

pub(crate) fn ordered<T: Ord>(old: &T, new: &T) -> f32 {
    match new.cmp(old) {
        std::cmp::Ordering::Less => -12.,
        std::cmp::Ordering::Equal => 0.,
        std::cmp::Ordering::Greater => 12.,
    }
}

pub(crate) fn changes<V: Element, T: PartialEq + 'static>(
    ctx: Memo<UiContext>,
    key: impl Fn() -> T + 'static,
    direction: impl Fn(&T, &T) -> f32 + 'static,
) -> impl FnOnce(V) -> V {
    changes_when(ctx, key, move |old, new| Some(direction(old, new)))
}

pub(crate) fn changes_when<V: Element, T: PartialEq + 'static>(
    ctx: Memo<UiContext>,
    key: impl Fn() -> T + 'static,
    direction: impl Fn(&T, &T) -> Option<f32> + 'static,
) -> impl FnOnce(V) -> V {
    on_change(ctx, key, direction)
}

pub(crate) fn reveal<V: Element>(
    ctx: Memo<UiContext>,
    page: impl Fn() -> bool + 'static,
    modal: impl Fn() -> bool + 'static,
) -> impl FnOnce(V) -> V {
    on_change(
        ctx,
        move || (page(), modal()),
        |old, new| match new {
            (false, false) if old.0 => Some(-12.),
            (false, false) => Some(0.),
            _ => None,
        },
    )
}

fn on_change<V: Element, T: PartialEq + 'static>(
    ctx: Memo<UiContext>,
    key: impl Fn() -> T + 'static,
    direction: impl Fn(&T, &T) -> Option<f32> + 'static,
) -> impl FnOnce(V) -> V {
    move |v| {
        if ctx.get_untracked().is_tv() {
            return v;
        }
        let transition = motion();
        let previous = stored(untracked(&key));
        effect(move || {
            let next = key();
            let old = previous.replace(next);
            previous.with(|current| {
                if current != &old
                    && let Some(x) = untracked(|| direction(&old, current))
                {
                    if super::back::returning() {
                        transition.reset();
                        return;
                    }
                    let ms = if x == 0. {
                        95.
                    } else if x < 0. {
                        115.
                    } else {
                        125.
                    };
                    let enter = MotionSpec::new(KeyframeTiming::new(ms).easing(Easing::EaseOut))
                        .values(MotionChannel::Opacity, [0.88, 1.])
                        .values(MotionChannel::TranslateX, [x, 0.]);
                    let _ = transition.play(enter);
                }
            });
        });
        v.bind_motion(&transition)
    }
}
