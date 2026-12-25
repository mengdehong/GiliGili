use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ButtonVariant {
    Ghost,
    Subtle,
    Outlined,
    Primary,
    Destructive,
}

fn action(
    node: View,
    ctx: Memo<impl ControlContext>,
    focused: impl Fn() -> bool + Copy + 'static,
    active: impl Fn() -> bool + Copy + 'static,
    enabled: impl Fn() -> bool + Copy + 'static,
    press: impl Fn() + 'static,
) -> View {
    node.flex_none()
        .flex_row()
        .items_center()
        .justify_center()
        .role(AccessibilityRole::Button)
        .disabled(move || !enabled())
        .opacity(move || if enabled() { 1. } else { 0.45_f32 })
        .accessibility_state(move || AccessibilityState {
            disabled: !enabled(),
            ..selection(active() || shows_focus(ctx.get(), focused()))
        })
        .on_press(move || {
            if enabled() {
                press();
            }
        })
}

const CHECK_PADDING: f32 = tokens::space::SM;
const CHECK_ICON: f32 = 12.;
const CHECK_GAP: f32 = 3.;

fn check_width(ctx: impl ControlContext, caption: &str) -> f32 {
    let style = ctx.controls();
    let size = style.typography.label * font_scale();
    let text = measure_text(&format!("500 {size}px sans-serif"), caption).0;
    let inset = if style.layout == ControlLayout::Desktop {
        CHECK_ICON + CHECK_GAP + 12.
    } else {
        2. * CHECK_PADDING
    };
    (text + inset + 2. * focus_border_width(ctx))
        .ceil()
        .max(48.)
}

pub fn checks_fit<'a>(
    ctx: impl ControlContext,
    names: impl Iterator<Item = &'a str>,
    available: f32,
) -> bool {
    names
        .map(|name| check_width(ctx, name) + tokens::space::XS)
        .sum::<f32>()
        <= available
}

pub fn check_button(
    ctx: Memo<impl ControlContext>,
    caption: &'static str,
    focused: impl Fn() -> bool + Copy + 'static,
    checked: impl Fn() -> bool + Copy + 'static,
    enabled: impl Fn() -> bool + Copy + 'static,
    press: impl Fn() + 'static,
) -> View {
    let ink = move || {
        if checked() {
            tokens::ACCENT.rgba()
        } else {
            tokens::MUTED.rgba()
        }
    };
    let desktop = ctx.get_untracked().controls().layout == ControlLayout::Desktop;
    let base = action(view(), ctx, focused, checked, enabled, press)
        .label(caption)
        .role(AccessibilityRole::Switch)
        .accessibility_state(move || {
            switch_state(checked(), shows_focus(ctx.get(), focused()), enabled())
        })
        .min_w(px(48.))
        .h(px(30.))
        .px(px(CHECK_PADDING))
        .when(desktop, |button| {
            button
                .w(move || px(check_width(ctx.get(), caption)))
                .px(px(0.))
                .gap(px(CHECK_GAP))
                .child(view().size(px(CHECK_ICON)).child(when(checked, move || {
                    icon(tokens::icons::DONE, CHECK_ICON, ink)
                })))
        })
        .child(
            text(caption)
                .text_size(move || px(ctx.get().controls().typography.label))
                .font_weight(FontWeight::MEDIUM)
                .number_of_lines(1)
                .text_color(ink),
        );
    let radius = if desktop { tokens::radius::SM } else { 15. };
    focus_chrome(base, ctx, focused, checked, radius).bg(move || {
        if checked() {
            tokens::ACCENT.rgba().opacity(0.12)
        } else {
            tokens::INK.rgba().opacity(0.05)
        }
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
    let base = icon_button_base(ctx, glyph, name, size, focused, active, enabled, press);
    focus_chrome(
        base,
        ctx,
        move || enabled() && focused(),
        active,
        move || ctx.get().controls().radii.medium,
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
    let focused = move || enabled() && focused();
    action(view(), ctx, focused, active, enabled, press)
        .size(move || px(size.unwrap_or_else(|| ctx.get().controls().scale.button)))
        .label(name)
        .tooltip(icon_hint(name))
        .child(dynamic(move || {
            let size = size.map_or_else(|| ctx.get().controls().scale.icon, |value| value * 0.5);
            icon(glyph, size, move || {
                (if shows_focus(ctx.get(), focused()) || active() {
                    tokens::ACCENT
                } else {
                    tokens::INK
                })
                .rgba()
            })
        }))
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
    let caption = caption.into_reactive();
    let label = caption.clone();
    let ring = move || shows_focus(ctx.get(), focused());
    let ink = move || {
        (if variant == ButtonVariant::Primary {
            tokens::ON_ACCENT
        } else if variant == ButtonVariant::Destructive {
            tokens::status::DANGER
        } else if ring() || active() {
            tokens::ACCENT
        } else if variant == ButtonVariant::Subtle {
            tokens::MUTED
        } else {
            tokens::INK
        })
        .rgba()
    };
    let base = action(view(), ctx, focused, active, enabled, press)
        .h(move || px(ctx.get().controls().scale.pill_height))
        .px(move || {
            px(if ctx.get().controls().layout == ControlLayout::Tv {
                tokens::space::LG
            } else {
                tokens::space::MD
            })
        })
        .gap(px(tokens::space::SM))
        .label(move || label.get())
        .children(glyph.map(|source| {
            dynamic(move || icon(source, ctx.get().controls().scale.icon * 0.82, ink))
        }))
        .child(
            text(caption)
                .text_size(move || px(ctx.get().controls().typography.label))
                .text_color(ink)
                .font_weight(FontWeight::MEDIUM)
                .number_of_lines(1),
        );
    if matches!(variant, ButtonVariant::Ghost | ButtonVariant::Subtle) {
        return focus_chrome(base, ctx, focused, active, move || {
            ctx.get().controls().radii.medium
        });
    }
    let primary = variant == ButtonVariant::Primary;
    base.rounded(move || {
        px(
            if !primary && ctx.get().controls().layout == ControlLayout::Phone {
                tokens::radius::PILL
            } else {
                ctx.get().controls().radii.small
            },
        )
    })
    .border(move || {
        px(if ring() {
            focus_border_width(ctx.get())
        } else {
            1.
        })
    })
    .border_color(move || {
        if ring() && primary {
            tokens::INK.rgba()
        } else if ring() {
            tokens::FOCUS_RING.rgba()
        } else if primary {
            tokens::transparent()
        } else if active() {
            tokens::ACCENT.rgba().opacity(0.24)
        } else {
            tokens::hairline()
        }
    })
    .bg(move || {
        if primary {
            tokens::ACCENT.rgba()
        } else if ring() {
            tokens::FOCUS_SURFACE.rgba()
        } else if active() {
            tokens::active_fill_rgba()
        } else {
            tokens::SURFACE.rgba()
        }
    })
    .hover(move |s| {
        s.bg(if primary {
            tokens::ACCENT_HOVER
        } else {
            tokens::HOVER
        })
    })
    .active(|s| s.opacity(0.76))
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
    view()
        .bg(tokens::POPOVER)
        .px(px(tokens::space::SM))
        .py(px(tokens::space::XS))
        .rounded(px(tokens::radius::SM))
        .border_1()
        .border_color(tokens::hairline)
        .child(text(name).text_size(px(13.)).text_color(tokens::INK))
}
