use super::{
    glyph::{self, Glyph, Pose},
    icon, icon_bold,
};
use nsh_core::{TransformKind, element::ImageSrc, prelude::*};

#[derive(Clone, Copy, PartialEq)]
enum Trigger {
    Idle,
    Hover,
    Activate,
}

#[derive(Clone, Copy)]
pub(crate) struct IconMotion(Signal<Trigger>);

impl IconMotion {
    pub(crate) fn new() -> Self {
        Self(signal(Trigger::Idle))
    }

    pub(crate) fn activate(self) {
        if !untracked(reduce_motion) {
            self.0.set(Trigger::Activate);
        }
    }

    pub(crate) fn hover(self, inside: bool) {
        if inside {
            if self.0.get_untracked() == Trigger::Idle && !untracked(reduce_motion) {
                self.0.set(Trigger::Hover);
            }
        } else if self.0.get_untracked() == Trigger::Hover {
            self.0.set(Trigger::Idle);
        }
    }

    pub(crate) fn attach_icon(
        self,
        target: View,
        source: &'static str,
        enabled: impl Fn() -> bool + Clone + 'static,
    ) -> View {
        if super::artwork(source).is_some() {
            self.attach(target, enabled)
        } else {
            target
        }
    }

    pub(crate) fn attach(self, target: View, enabled: impl Fn() -> bool + Clone + 'static) -> View {
        let hover_enabled = enabled.clone();
        target
            .on_mouse_enter(move |_: &MouseEvent| self.hover(hover_enabled()))
            .on_mouse_leave(move |_: &MouseEvent| self.hover(false))
            .on_press_down(move || {
                if enabled() {
                    self.activate();
                }
            })
    }

    pub(crate) fn icon(
        self,
        source: &'static str,
        size: f32,
        bold: bool,
        tint: impl Fn() -> Rgba + Clone + 'static,
    ) -> AnyElement {
        if let Some(glyph) = super::artwork(source) {
            self.draw(glyph, size, bold, tint)
        } else if bold {
            icon_bold(source, size, tint).into_element()
        } else {
            icon(source, size, tint).into_element()
        }
    }

    pub(crate) fn draw(
        self,
        glyph: &'static Glyph,
        size: f32,
        bold: bool,
        tint: impl Fn() -> Rgba + Clone + 'static,
    ) -> AnyElement {
        self.draw_with(glyph, size, bold, tint, move || glyph.svg(bold), None)
    }

    pub(crate) fn draw_with(
        self,
        glyph: &'static Glyph,
        size: f32,
        bold: bool,
        tint: impl Fn() -> Rgba + Clone + 'static,
        idle: impl Fn() -> &'static str + 'static,
        primary: Option<&'static str>,
    ) -> AnyElement {
        dynamic(move || {
            let trigger = self.0.get();
            if trigger == Trigger::Idle || reduce_motion() {
                if trigger != Trigger::Idle {
                    self.0.set(Trigger::Idle);
                }
                return icon(idle(), size, tint.clone()).into_element();
            }
            let phase = animated_value(0.);
            let animation = Animation::timing(
                &phase,
                1.,
                Timing::new(glyph.duration_ms as f32, Easing::Linear),
            );
            let animation = if trigger == Trigger::Hover {
                Animation::sequence([Animation::delay(glyph::HOVER_DELAY_MS as f32), animation])
            } else {
                animation
            };
            let end = animation.start();
            drop(spawn(async move {
                if end.await {
                    self.0.set(Trigger::Idle);
                }
            }));
            cleanup(move || animation.stop());
            view()
                .size(px(size))
                .flex_none()
                .relative()
                .pointer_events(PointerEvents::None)
                .children(glyph.layers.iter().enumerate().map(|(i, layer)| {
                    let samples = std::array::from_fn::<_, 25, _>(|i| layer.pose(i as f32 / 24.));
                    let axis = |get: fn(&Pose) -> f32, factor: f32| {
                        let values = samples.map(|p| get(&p) * factor);
                        if values.iter().all(|v| *v == values[0]) {
                            return None;
                        }
                        let times = std::array::from_fn::<_, 25, _>(|i| i as f32 / 24.);
                        Some(phase.interpolate(&times, &values))
                    };
                    let source = primary
                        .filter(|_| i == 0)
                        .unwrap_or_else(|| layer.svg(bold));
                    let mut part = svg(ImageSrc::svg_markup(source))
                        .absolute()
                        .inset_0()
                        .size(px(size))
                        .text_color(tint.clone().into_reactive());
                    if let Some(value) = axis(|p| p.x, size / 24.) {
                        part = part.bind_translate_x(&value);
                    }
                    if let Some(value) = axis(|p| p.y, size / 24.) {
                        part = part.bind_translate_y(&value);
                    }
                    if let Some(value) = axis(|p| p.degrees, 1.) {
                        part = part.bind_rotate(&value);
                    }
                    if let Some(value) = axis(|p| p.sx, 1.) {
                        part = part.bind_transform(TransformKind::ScaleX, &value);
                    }
                    if let Some(value) = axis(|p| p.sy, 1.) {
                        part = part.bind_transform(TransformKind::ScaleY, &value);
                    }
                    if let Some(value) = axis(|p| p.alpha, 1.) {
                        part = part.bind_opacity(&value);
                    }
                    part
                }))
                .into_element()
        })
    }
}
