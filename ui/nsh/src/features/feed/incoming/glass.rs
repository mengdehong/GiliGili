use crate::tokens;
use nsh_core::{GlassEffect, TransformKind, TransformOrigin, prelude::*};

pub(super) const INSET: f32 = 16.;
pub(super) const BUTTON_RADIUS: f32 = tokens::MIN_TOUCH_TARGET * 0.5;

fn reflection(offset: f32, blur: f32, color: u32) -> BoxShadow {
    BoxShadow {
        offset_x: px(offset * 1.25),
        offset_y: px(offset),
        spread: px(-offset.abs() * 0.5),
        blur: px(blur),
        color: rgba(color).to_packed(),
        inset: true,
    }
}

pub(super) fn surface(fill: u32, compact: bool, swipe: impl Fn() + 'static) -> View {
    let still = untracked(reduce_motion);
    let material = GlassEffect::Regular;
    let glass = if compact && !still {
        material.interactive()
    } else {
        material.into()
    };
    let [contact, ambient] = tokens::elevated_shadow(!compact);
    let base = view()
        .rounded(px(if compact {
            BUTTON_RADIUS
        } else {
            BUTTON_RADIUS + INSET
        }))
        .overflow_hidden()
        .backdrop_blur(px(24.))
        .glass_effect(glass)
        .glass_tint_color(rgba(0x0a172880))
        .bg(rgba(fill))
        .bg_linear_to_b()
        .gradient_from(rgba(0x02060db0))
        .gradient_via(rgba(0x06101d56))
        .gradient_to(rgba(0x102b450a))
        .border(tokens::hairline_width)
        .border_color(rgba(0xe4f5ff30))
        .shadow([
            reflection(1., 1., 0xffffff87),
            reflection(-1., 1.5, 0xc0e5ff74),
            contact,
            ambient,
        ]);
    let (up, side) = if compact { (24., 40.) } else { (28., 52.) };
    let crossed = move |event: &PanEvent| {
        !event.cancelled && (event.translation.y.0 < -up || event.translation.x.0.abs() > side)
    };
    if still {
        return base.on_pan_end(move |e: &PanEvent| {
            if crossed(e) {
                swipe();
            }
        });
    }
    let enter = animated_value(0.);
    let x = animated_value(0.);
    let y = animated_value(0.);
    let _ = enter.spring(1., Spring::new(350.).damping_ratio(0.8));
    cleanup(move || {
        enter.stop();
        x.stop();
        y.stop();
    });
    let lift = enter.interpolate(&[0., 1.], &[if compact { -9. } else { -16. }, 0.]);
    let pull = y.interpolate(&[-90., -24., 0., 36., 120.], &[-22., -12., 0., 12., 20.]);
    let stretch = y.interpolate(&[-80., 0., 80.], &[0.97, 1., 1.04]);
    base.transform_origin(TransformOrigin {
        y: px(BUTTON_RADIUS).into(),
        ..TransformOrigin::CENTER
    })
    .bind_scale(&enter.interpolate(
        &[0., 1., 1.1],
        &[if compact { 0.88 } else { 0.68 }, 1., 1.03],
    ))
    .bind_translate_y(&lift.add(&pull))
    .bind_translate_x(&x.interpolate(&[-90., 0., 90.], &[-11., 0., 11.]))
    .bind_transform(TransformKind::ScaleY, &stretch)
    .bind_opacity(&enter.interpolate(&[0., 0.55], &[0., 1.]))
    .pan_values(Some(&x), Some(&y))
    .on_pan_end(move |e: &PanEvent| {
        if crossed(e) {
            swipe();
        } else {
            let settle = Spring::new(290.).damping_ratio(0.78);
            let _ = x.spring(0., settle);
            let _ = y.spring(0., settle);
        }
    })
}

pub(super) fn reveal(content: View) -> View {
    if untracked(reduce_motion) {
        return content;
    }
    let enter = MotionSpec::new(KeyframeTiming::new(155.).delay(65.).easing(Easing::EaseOut))
        .values(MotionChannel::Opacity, [0., 1.])
        .values(MotionChannel::TranslateY, [-3., 0.]);
    content.bind_motion(&motion().entering(enter))
}

pub(super) fn control(primary: bool) -> View {
    let (fill, pressed) = if primary {
        (0xa6dcfff2, 0xc5ecffff)
    } else {
        (0xffffff20, 0xffffff3b)
    };
    let button = view().bg(rgba(fill));
    if untracked(reduce_motion) {
        button.active(|v| v.bg(rgba(pressed)))
    } else {
        button
            .transition()
            .duration(tokens::motion::FEEDBACK_MS)
            .ease_out()
            .active(|v| v.bg(rgba(pressed)).scale(1.035))
    }
}
