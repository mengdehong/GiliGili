use super::*;
use crate::icons::IconMotion;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ButtonVariant {
    Ghost,
    Subtle,
    Quiet,
    Outlined,
    Primary,
    Destructive,
}

impl Control {
    pub(crate) fn with_icon(
        &self,
        target: View,
        source: &'static str,
        scale: f32,
        ink: impl Fn() -> Rgba + Clone + 'static,
    ) -> View {
        let motion = IconMotion::new();
        motion
            .attach_icon(
                target,
                source,
                self.bind(|s| s.enabled() && s.style().layout != ControlLayout::Tv),
            )
            .child(dynamic(self.bind(move |s| {
                motion.icon(source, s.style().scale.icon * scale, false, ink.clone())
            })))
    }

    pub(crate) fn check_mark(
        &self,
        size: impl Fn(&dyn ControlState) -> f32 + Copy + 'static,
    ) -> View {
        view()
            .flex_none()
            .size(self.bind(move |s| px(size(s))))
            .pointer_events(PointerEvents::None)
            .opacity(self.bind(|s| if s.active() { 1_f32 } else { 0. }))
            .transition_opacity()
            .duration(tokens::motion::FEEDBACK_MS)
            .child(dynamic(self.bind(move |s| {
                icon(tokens::icons::DONE, size(s), || tokens::ACCENT.rgba())
            })))
    }

    fn action(&self, press: Listener<PressEvent>) -> View {
        view()
            .flex_none()
            .flex_row()
            .items_center()
            .justify_center()
            .role(AccessibilityRole::Button)
            .disabled(self.bind(|s| !s.enabled()))
            .opacity(self.bind(|s| if s.enabled() { 1. } else { 0.45_f32 }))
            .accessibility_state(self.bind(|s| AccessibilityState {
                disabled: !s.enabled(),
                ..selection(s.active() || s.ring())
            }))
            .on_press(press)
    }
}

const CHECK_PADDING: f32 = 6.;
const CHECK_ICON: f32 = 12.;
const CHECK_GAP: f32 = 3.;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum CheckStyle {
    Button,
    Chip,
    Segment,
}

impl CheckStyle {
    fn padding(self) -> f32 {
        match self {
            Self::Button => CHECK_PADDING,
            Self::Chip => tokens::space::MD,
            Self::Segment => tokens::space::LG,
        }
    }

    pub fn item_width(self, ctx: impl ControlContext, name: &str) -> f32 {
        let size = ctx.controls().typography.label * font_scale();
        let font = format!("500 {size}px sans-serif");
        let mark = match self {
            Self::Button => CHECK_ICON + CHECK_GAP,
            Self::Chip | Self::Segment => 0.,
        };
        let inset = mark + 2. * (self.padding() + focus_border_width(ctx));
        (measure_text(&font, name).0 + inset).ceil().max(48.)
    }

    pub fn fits<'a>(
        self,
        ctx: impl ControlContext,
        names: impl Iterator<Item = &'a str>,
        available: f32,
    ) -> bool {
        let (gap, outer) = match self {
            Self::Button | Self::Chip => (tokens::space::XS, 0.),
            Self::Segment => (
                crate::settings::SEGMENT_INSET,
                2. * crate::settings::SEGMENT_INSET + 2.,
            ),
        };
        let mut count = 0usize;
        let total: f32 = names
            .map(|name| {
                count += 1;
                self.item_width(ctx, name)
            })
            .sum();
        let gaps = count.saturating_sub(1) as f32 * gap;
        total + gaps + if count > 0 { outer } else { 0. } <= available
    }

    pub fn render(
        self,
        ctx: Memo<impl ControlContext>,
        caption: &'static str,
        focused: impl Fn() -> bool + Copy + 'static,
        checked: impl Fn() -> bool + Copy + 'static,
        enabled: impl Fn() -> bool + Copy + 'static,
        press: impl Fn() + 'static,
    ) -> View {
        let state = Control::new(ctx, move || enabled() && focused(), checked, enabled);
        check_button_inner(&state, caption, state.press(press), self)
    }
}

pub(crate) fn phone_hit_slop(ctx: impl ControlContext) -> EdgeInsets {
    let style = ctx.controls();
    let horizontal = if style.layout == ControlLayout::Phone {
        4.
    } else {
        2.
    };
    touch_insets(ctx, style.scale.pill_height, Some(horizontal))
}

pub fn check_button(
    ctx: Memo<impl ControlContext>,
    caption: &'static str,
    focused: impl Fn() -> bool + Copy + 'static,
    checked: impl Fn() -> bool + Copy + 'static,
    enabled: impl Fn() -> bool + Copy + 'static,
    press: impl Fn() + 'static,
) -> View {
    CheckStyle::Button.render(ctx, caption, focused, checked, enabled, press)
}

fn check_button_inner(
    state: &Control,
    caption: &'static str,
    press: Listener<PressEvent>,
    style: CheckStyle,
) -> View {
    let marked = style == CheckStyle::Button;
    let ink = state.bind(move |s| {
        if !s.active() {
            tokens::MUTED.rgba()
        } else if marked {
            tokens::ACCENT.rgba()
        } else {
            tokens::INK.rgba()
        }
    });
    let base = state
        .action(press)
        .label(caption)
        .role(AccessibilityRole::Switch)
        .accessibility_state(state.bind(|s| switch_state(s.active(), s.ring(), s.enabled())))
        .min_w(px(48.))
        .h(px(30.))
        .px(px(style.padding()))
        .hit_slop(state.bind(|s| touch_insets(s.style(), 30., Some(4.))))
        .child(
            text(caption)
                .text_size(state.bind(|s| px(s.style().typography.label)))
                .font_weight(FontWeight::MEDIUM)
                .number_of_lines(1)
                .text_color(ink),
        )
        .when(marked, |v| {
            v.gap(px(CHECK_GAP)).child(state.check_mark(|_| CHECK_ICON))
        });
    let radius = if style == CheckStyle::Segment {
        tokens::radius::SEGMENT
    } else {
        tokens::radius::SM
    };
    state
        .chrome(base, radius.into_reactive())
        .border_color(state.bind(move |s| {
            if s.ring() {
                tokens::FOCUS_RING.rgba()
            } else if style == CheckStyle::Segment || s.active() {
                tokens::transparent()
            } else {
                tokens::BORDER.rgba()
            }
        }))
        .bg(state.bind(move |s| {
            if !marked {
                tokens::segment_fill(s.active(), false)
            } else if s.active() {
                tokens::active_fill_rgba()
            } else if s.ring() {
                tokens::FOCUS_SURFACE.rgba()
            } else {
                tokens::transparent()
            }
        }))
        .when(!marked, |v| {
            v.hover(|v| v.bg(state.bind(|s| tokens::segment_fill(s.active(), true))))
        })
}

pub fn icon_button(
    ctx: Memo<impl ControlContext>,
    glyph: &'static str,
    name: &'static str,
    focused: impl Fn() -> bool + Copy + 'static,
    active: impl Fn() -> bool + Copy + 'static,
    press: impl Fn() + 'static,
) -> View {
    render_icon_button(ctx, glyph, name, None, focused, active, || true, press)
}

pub fn sized_icon_button(
    ctx: Memo<impl ControlContext>,
    glyph: &'static str,
    name: &'static str,
    size: f32,
    focused: impl Fn() -> bool + Copy + 'static,
    active: impl Fn() -> bool + Copy + 'static,
    press: impl Fn() + 'static,
) -> View {
    render_icon_button(
        ctx,
        glyph,
        name,
        Some(size),
        focused,
        active,
        || true,
        press,
    )
}

pub(crate) fn icon_plate_size(style: tokens::ControlStyle, outer: f32, icon_size: f32) -> f32 {
    let target = if style.layout == ControlLayout::Tv {
        icon_size + 14.
    } else {
        (icon_size + 12.).min(32.)
    };
    outer.min(target)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn render_icon_button_outer(
    ctx: Memo<impl ControlContext>,
    glyph: &'static str,
    name: &'static str,
    outer: impl Fn(tokens::ControlStyle) -> f32 + Copy + 'static,
    icon_size: impl Fn(tokens::ControlStyle) -> f32 + Copy + 'static,
    focused: impl Fn() -> bool + Copy + 'static,
    active: impl Fn() -> bool + Copy + 'static,
    enabled: impl Fn() -> bool + Copy + 'static,
    press: impl Fn() + 'static,
) -> View {
    let state = Control::new(ctx, move || enabled() && focused(), active, enabled);
    let ink = state.bind(|s| {
        (if s.ring() || s.active() {
            tokens::ACCENT
        } else {
            tokens::INK
        })
        .rgba()
    });
    let motion = IconMotion::new();
    let plate = view()
        .pointer_events(PointerEvents::None)
        .items_center()
        .justify_center()
        .size(state.bind(move |s| {
            let style = s.style();
            px(icon_plate_size(style, outer(style), icon_size(style)))
        }))
        .rounded(state.bind(|s| px(s.style().radii.small)))
        .border(state.bind(|s| px(s.style().scale.focus_border)))
        .border_color(state.bind(|s| {
            if s.ring() {
                tokens::FOCUS_RING.rgba()
            } else {
                tokens::transparent()
            }
        }))
        .bg(state.bind(|s| crate::focus::focus_fill(s.style(), s.ring(), || s.active())))
        .group_hover(|v| {
            v.bg(state.bind(|s| {
                if !s.enabled() {
                    tokens::transparent()
                } else if s.active() && s.style().layout != ControlLayout::Phone {
                    tokens::SELECTION.rgba()
                } else {
                    tokens::HOVER.rgba()
                }
            }))
        })
        .group_active(|v| {
            v.bg(state.bind(|s| {
                if s.enabled() {
                    tokens::PRESSED.rgba()
                } else {
                    tokens::transparent()
                }
            }))
        })
        .map(crate::focus::feedback)
        .child(dynamic(state.bind(move |s| {
            motion.icon(glyph, icon_size(s.style()), false, ink.clone())
        })));
    motion
        .attach_icon(state.action(state.press(press)), glyph, move || {
            enabled() && ctx.get().controls().layout != ControlLayout::Tv
        })
        .group()
        .size(state.bind(move |s| px(outer(s.style()))))
        .hit_slop(state.bind(move |s| {
            let style = s.style();
            touch_insets(style, outer(style), None)
        }))
        .label(name)
        .tooltip(icon_hint(name))
        .child(plate)
}

#[allow(clippy::too_many_arguments)]
pub fn render_icon_button(
    ctx: Memo<impl ControlContext>,
    glyph: &'static str,
    name: &'static str,
    size: Option<f32>,
    focused: impl Fn() -> bool + Copy + 'static,
    active: impl Fn() -> bool + Copy + 'static,
    enabled: impl Fn() -> bool + Copy + 'static,
    press: impl Fn() + 'static,
) -> View {
    render_icon_button_outer(
        ctx,
        glyph,
        name,
        move |style| size.unwrap_or(style.scale.button),
        move |style| size.map_or(style.scale.icon, |value| value * 0.5),
        focused,
        active,
        enabled,
        press,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn icon_button_base(
    ctx: Memo<impl ControlContext>,
    glyph: &'static str,
    name: &'static str,
    size: Option<f32>,
    focused: impl Fn() -> bool + Copy + 'static,
    active: impl Fn() -> bool + Copy + 'static,
    enabled: impl Fn() -> bool + Copy + 'static,
    press: impl Fn() + 'static,
) -> View {
    let state = Control::new(ctx, move || enabled() && focused(), active, enabled);
    icon_button_inner(&state, glyph, name, size, state.press(press))
}

fn icon_button_inner(
    state: &Control,
    glyph: &'static str,
    name: &'static str,
    size: Option<f32>,
    press: Listener<PressEvent>,
) -> View {
    let side = move |s: &dyn ControlState| size.unwrap_or_else(|| s.style().scale.button);
    let ink = state.bind(|s| {
        (if s.ring() || s.active() {
            tokens::ACCENT
        } else {
            tokens::INK
        })
        .rgba()
    });
    let motion = IconMotion::new();
    let run = state.bind(|s| s.enabled() && s.style().layout != ControlLayout::Tv);
    motion
        .attach_icon(state.action(press), glyph, run)
        .size(state.bind(move |s| px(side(s))))
        .hit_slop(state.bind(move |s| touch_insets(s.style(), side(s), None)))
        .label(name)
        .tooltip(icon_hint(name))
        .child(dynamic(state.bind(move |s| {
            let size = size.map_or_else(|| s.style().scale.icon, |value| value * 0.5);
            motion.icon(glyph, size, false, ink.clone())
        })))
}

#[allow(clippy::too_many_arguments)]
pub fn button(
    ctx: Memo<impl ControlContext>,
    glyph: Option<&'static str>,
    caption: impl IntoReactive<SharedString>,
    variant: ButtonVariant,
    focused: impl Fn() -> bool + Copy + 'static,
    active: impl Fn() -> bool + Copy + 'static,
    enabled: impl Fn() -> bool + Copy + 'static,
    press: impl Fn() + 'static,
) -> View {
    let state = Control::new(ctx, move || enabled() && focused(), active, enabled);
    button_inner(
        &state,
        glyph,
        caption.into_reactive(),
        variant,
        state.press(press),
    )
}

fn button_inner(
    state: &Control,
    glyph: Option<&'static str>,
    caption: Reactive<SharedString>,
    variant: ButtonVariant,
    press: Listener<PressEvent>,
) -> View {
    let ink = state.bind(move |s| {
        (if variant == ButtonVariant::Primary {
            tokens::ON_ACCENT
        } else if variant == ButtonVariant::Destructive {
            tokens::status::DANGER
        } else if s.ring() || s.active() {
            tokens::ACCENT
        } else if matches!(variant, ButtonVariant::Subtle | ButtonVariant::Quiet) {
            tokens::MUTED
        } else {
            tokens::INK
        })
        .rgba()
    });
    let ghost = matches!(variant, ButtonVariant::Ghost | ButtonVariant::Subtle);
    let border = |s: &dyn ControlState| {
        if s.ring() {
            focus_border_width(s.style())
        } else {
            1.
        }
    };
    let base = state
        .action(press)
        .h(state.bind(|s| px(s.style().scale.pill_height)))
        .px(state.bind(move |s| {
            let padding = if s.style().layout == ControlLayout::Tv {
                tokens::space::LG
            } else {
                tokens::space::MD
            };
            px(if ghost {
                padding
            } else {
                padding + 1. - border(s)
            })
        }))
        .gap(px(tokens::space::SM))
        .hit_slop(state.bind(|s| phone_hit_slop(s.style())))
        .label(caption.clone())
        .when_some(glyph, |v, source| {
            state.with_icon(v, source, 0.82, ink.clone())
        })
        .child(
            text(caption)
                .text_size(state.bind(|s| px(s.style().typography.label)))
                .text_color(ink)
                .font_weight(FontWeight::MEDIUM)
                .number_of_lines(1),
        );
    if ghost {
        return state.chrome(base, state.bind(|s| s.style().radii.small).into_reactive());
    }
    let primary = variant == ButtonVariant::Primary;
    let quiet = variant == ButtonVariant::Quiet;
    base.rounded(state.bind(|s| px(s.style().radii.small)))
        .border(state.bind(move |s| px(border(s))))
        .border_color(state.bind(move |s| {
            if s.ring() && primary {
                tokens::INK.rgba()
            } else if s.ring() {
                tokens::FOCUS_RING.rgba()
            } else if primary {
                tokens::transparent()
            } else if quiet {
                if s.active() {
                    tokens::ACCENT.rgba().opacity(0.28)
                } else {
                    tokens::hairline()
                }
            } else {
                tokens::BORDER.rgba()
            }
        }))
        .bg(state.bind(move |s| {
            if primary {
                tokens::ACCENT_FILL.rgba()
            } else if s.active() {
                tokens::active_fill_rgba()
            } else if s.ring() {
                tokens::FOCUS_SURFACE.rgba()
            } else if quiet {
                tokens::transparent()
            } else {
                tokens::SURFACE.rgba()
            }
        }))
        .hover(|v| {
            v.bg(state.bind(move |s| {
                if primary {
                    tokens::ACCENT_HOVER.rgba()
                } else if s.active() {
                    tokens::active_fill_rgba()
                } else {
                    tokens::HOVER.rgba()
                }
            }))
        })
        .active(|s| {
            if primary {
                s.bg(tokens::ACCENT_ACTIVE)
            } else if variant == ButtonVariant::Destructive {
                s.bg(tokens::status::DANGER_TINT)
            } else {
                s.bg(tokens::PRESSED)
            }
        })
        .map(crate::focus::feedback)
}

pub fn pill_button(
    ctx: Memo<impl ControlContext>,
    glyph: Option<&'static str>,
    caption: impl IntoReactive<SharedString>,
    focused: impl Fn() -> bool + Copy + 'static,
    active: impl Fn() -> bool + Copy + 'static,
    press: impl Fn() + 'static,
) -> View {
    button(
        ctx,
        glyph,
        caption,
        ButtonVariant::Ghost,
        focused,
        active,
        || true,
        press,
    )
}

pub fn action_pill(
    ctx: Memo<impl ControlContext>,
    glyph: &'static str,
    caption: impl IntoReactive<SharedString>,
    active: impl Fn() -> bool + Copy + 'static,
    focused: impl Fn() -> bool + Copy + 'static,
    press: impl Fn() + 'static,
) -> View {
    button(
        ctx,
        Some(glyph),
        caption,
        ButtonVariant::Outlined,
        focused,
        active,
        || true,
        press,
    )
}

pub fn icon_hint(name: impl IntoReactive<SharedString>) -> View {
    crate::sheet::popover_surface(view())
        .px(px(tokens::space::SM))
        .py(px(tokens::space::XS))
        .child(text(name).text_size(px(13.)).text_color(tokens::INK))
}
