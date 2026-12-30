use crate::{
    controls::{Control, selection},
    icons::{BACK, CHEVRON_RIGHT, CLOSE, icon},
    tokens::{self, ControlContext, ControlLayout},
};
use nsh_core::prelude::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SheetPresentation {
    BottomSheet,
    RightDrawer,
}

/// Visual and semantic configuration for [`sheet`].
#[derive(Clone, Debug)]
pub struct SheetConfig {
    pub test_id: &'static str,
    pub title: SharedString,
    pub subtitle: Option<SharedString>,
    /// Use high-opacity obsidian player drawer (`tokens::POPOVER @ TV_DRAWER_ALPHA`) on
    /// Right Drawers. Bottom Sheets always remain opaque (`SHEET_OPAQUE_ALPHA`) so background
    /// media never muddies foreground text.
    pub translucent: bool,
    /// Show a back chevron instead of a close `×` icon (e.g. when inside a sub-panel).
    pub show_back: bool,
    /// Omit the default title header row when the body renders its own top bar (e.g. tabs).
    pub hide_header: bool,
    pub alongside_video: bool,
    pub dim: bool,
    pub content_height: Option<f32>,
}

impl SheetConfig {
    pub fn new(test_id: &'static str, title: impl Into<SharedString>) -> Self {
        Self {
            test_id,
            title: title.into(),
            subtitle: None,
            translucent: false,
            show_back: false,
            hide_header: false,
            alongside_video: false,
            dim: true,
            content_height: None,
        }
    }

    pub fn translucent(mut self) -> Self {
        self.translucent = true;
        self
    }

    pub fn with_back(mut self) -> Self {
        self.show_back = true;
        self
    }

    pub fn without_header(mut self) -> Self {
        self.hide_header = true;
        self
    }

    pub fn with_subtitle(mut self, subtitle: impl Into<SharedString>) -> Self {
        self.subtitle = Some(subtitle.into());
        self
    }
}

#[derive(Clone, Copy, PartialEq)]
pub struct SheetLayout {
    pub presentation: SheetPresentation,
    pub width: f32,
    pub height: f32,
    pub padding: Edges<f32>,
    pub dim: bool,
}

pub fn modal_backdrop(
    color: impl IntoReactive<AdaptiveColor>,
    on_dismiss: impl Fn() + 'static,
) -> View {
    modal_backdrop_inner(color.into_reactive(), on_dismiss.into_listener())
}

fn modal_backdrop_inner(color: Reactive<AdaptiveColor>, on_dismiss: Listener<PressEvent>) -> View {
    view()
        .absolute()
        .inset_0()
        .bg(color)
        .on_wheel(|_: &WheelEvent| {})
        .child(view().absolute().inset_0().on_press(on_dismiss))
}

pub fn sheet(
    ctx: Memo<impl ControlContext>,
    config: SheetConfig,
    layout: Memo<SheetLayout>,
    panel: View,
    on_dismiss: impl Fn() + Copy + 'static,
    body: impl IntoElement + 'static,
) -> View {
    sheet_inner(
        ctx,
        config,
        layout,
        panel,
        std::rc::Rc::new(on_dismiss),
        body.into_element(),
    )
}

fn sheet_inner(
    ctx: Memo<impl ControlContext>,
    config: SheetConfig,
    layout: Memo<SheetLayout>,
    panel: View,
    on_dismiss: std::rc::Rc<dyn Fn()>,
    body: AnyElement,
) -> View {
    let dismiss = on_dismiss.clone();
    let translucent = config.translucent;
    let show_back = config.show_back;
    let hide_header = config.hide_header;
    let glyph = if show_back { BACK } else { CLOSE };
    let dismiss_label = if show_back { "返回" } else { "关闭" };
    let title = config.title;
    let subtitle = config.subtitle;

    let action = move || {
        let dismiss = dismiss.clone();
        crate::controls::icon_button(
            ctx,
            glyph,
            dismiss_label,
            || false,
            || false,
            move || dismiss(),
        )
    };
    let back = show_back.then(&action);
    let close = (!show_back).then(|| {
        when(
            move || ctx.get().controls().layout != ControlLayout::Tv,
            action,
        )
    });
    let header = view()
        .flex_row()
        .items_center()
        .gap(px(tokens::space::SM))
        .min_h(move || {
            px(if ctx.get().controls().layout == ControlLayout::Tv {
                60.
            } else {
                52.
            })
        })
        .px(px(tokens::space::MD))
        .border_b(tokens::hairline_width)
        .border_b_color(tokens::hairline)
        .children(back)
        .child(
            view()
                .flex_1()
                .min_w_0()
                .when(!show_back, |v| v.pl(px(tokens::space::XS)))
                .flex_col()
                .gap(px(2.))
                .child(
                    text(title)
                        .text_size(move || px(ctx.get().controls().typography.section))
                        .line_height(move || ctx.get().controls().typography.heading_line())
                        .text_color(tokens::INK)
                        .font_weight(FontWeight::SEMIBOLD)
                        .number_of_lines(1),
                )
                .children(subtitle.map(|sub| {
                    text(sub)
                        .line_height(move || ctx.get().controls().typography.meta_line())
                        .text_size(move || px(ctx.get().controls().typography.meta))
                        .text_color(tokens::MUTED)
                        .number_of_lines(1)
                })),
        )
        .children(close);

    let panel = sheet_surface(panel, layout, 0.)
        .when(translucent, |v| {
            v.bg(move || {
                let alpha = if layout.get().presentation == SheetPresentation::RightDrawer {
                    tokens::player::TV_DRAWER_ALPHA
                } else {
                    tokens::player::SHEET_OPAQUE_ALPHA
                };
                tokens::POPOVER.rgba().opacity(alpha)
            })
        })
        .children((!hide_header).then_some(header))
        .child(view().flex_1().min_h_0().child(body));

    sheet_backdrop(config.test_id, layout, move || on_dismiss(), panel)
}

pub fn sheet_surface(panel: View, layout: Memo<SheetLayout>, drawer_radius: f32) -> View {
    let bottom = move || layout.get().presentation == SheetPresentation::BottomSheet;
    panel
        .flex_col()
        .bg(move || {
            if bottom() {
                tokens::POPOVER
            } else {
                tokens::CHROME
            }
            .rgba()
        })
        .border_l(move || {
            if bottom() {
                px(0.)
            } else {
                tokens::hairline_width()
            }
        })
        .border_l_color(tokens::hairline_strong)
        .border_t(move || {
            if bottom() {
                tokens::hairline_width()
            } else {
                px(0.)
            }
        })
        .border_t_color(tokens::hairline_strong)
        .shadow(tokens::elevated_shadow(true))
        .overflow_hidden()
        .on_press(|| {})
        .w(move || px(layout.get().width))
        .h(move || px(layout.get().height))
        .rounded_tl(move || {
            px(if bottom() {
                tokens::radius::SHEET
            } else {
                drawer_radius
            })
        })
        .rounded_tr(move || px(if bottom() { tokens::radius::SHEET } else { 0. }))
        .rounded_bl(move || px(if bottom() { 0. } else { drawer_radius }))
        .pt(move || px(layout.get().padding.top))
        .pb(move || px(layout.get().padding.bottom))
        .pr(move || px(layout.get().padding.right))
        .pl(move || px(layout.get().padding.left))
        .child(when(bottom, move || {
            drag_handle().relative().left(move || {
                let pad = layout.get().padding;
                px((pad.right - pad.left) * 0.5)
            })
        }))
}

pub const HANDLE_HEIGHT: f32 = tokens::space::XS + tokens::space::SM;

pub fn drag_handle() -> View {
    view()
        .w_full()
        .flex_none()
        .items_center()
        .py(px(tokens::space::XS))
        .child(
            view()
                .test_id("sheet-handle")
                .w(px(36.))
                .h(px(tokens::space::XS))
                .rounded_full()
                .bg(move || tokens::INK.rgba().opacity(0.22)),
        )
}

fn should_dismiss_sheet(distance: f32, velocity_y: f32, height: f32, cancelled: bool) -> bool {
    !cancelled
        && distance > 0.
        && (distance >= (height * 0.3).clamp(56., 180.) || velocity_y >= 600.)
}

pub fn sheet_backdrop(
    id: &'static str,
    layout: Memo<SheetLayout>,
    on_dismiss: impl Fn() + 'static,
    panel: View,
) -> View {
    let dismiss = std::rc::Rc::new(on_dismiss);
    let bottom = move || layout.get().presentation == SheetPresentation::BottomSheet;
    let drag_y = animated_value(0.);
    let panel_height = animated_value(layout.get_untracked().height.max(1.));
    let measured = stored(layout.get_untracked().height.max(1.));
    let dismissing = signal(false);
    let dismiss_task = stored(None::<Spawned<()>>);
    cleanup(move || {
        if let Some(task) = dismiss_task.replace(None) {
            task.cancel();
        }
    });

    let clamped_y = drag_y.interpolate(&[-1000., 0., 10000.], &[0., 0., 10000.]);
    let backdrop_fade = clamped_y
        .div(&panel_height)
        .interpolate(&[0., 1.], &[1., 0.]);

    let scrim = view()
        .absolute()
        .inset_0()
        .bg(move || {
            if layout.get().dim {
                modal_scrim()
            } else {
                tokens::transparent()
            }
        })
        .bind_opacity(&backdrop_fade)
        .on_press({
            let dismiss = dismiss.clone();
            move || {
                if !dismissing.get_untracked() {
                    dismiss();
                }
            }
        });

    let draggable = view()
        .flex_none()
        .on_layout(move |bounds: &Bounds<Points>| {
            let h = bounds.size.height.0.max(1.);
            measured.replace(h);
            panel_height.set(h);
        })
        .bind_translate_y(&clamped_y)
        .pan_activation(
            PanActivation::default()
                .direction(PanDirection::Down)
                .active_offset_y(px(8.))
                .fail_offset_x(px(12.)),
        )
        .pan_values(None, Some(&drag_y))
        .pan_enabled(move || bottom() && !dismissing.get())
        .pan_scroll_handoff(bottom)
        .sheet_scroll_handoff(bottom)
        .on_pan_start(move |_: &PanEvent| {
            dismiss_keyboard();
        })
        .on_pan_end({
            let dismiss = dismiss.clone();
            move |e: &PanEvent| {
                if dismissing.get_untracked() || !bottom() {
                    return;
                }
                let distance = e.value_y.unwrap_or(e.translation.y.0).max(0.);
                let height = measured.get().max(1.);
                if should_dismiss_sheet(distance, e.velocity_y, height, e.cancelled) {
                    dismissing.set(true);
                    haptic(Haptic::Selection);
                    if reduce_motion() {
                        dismiss();
                    } else {
                        let dismiss = dismiss.clone();
                        let exit = drag_y.spring(
                            height,
                            Spring {
                                stiffness: 380.,
                                damping: 36.,
                                mass: 1.,
                                velocity: Some(e.velocity_y.max(0.)),
                                frame_rate: None,
                            },
                        );
                        if let Some(prev) = dismiss_task.replace(Some(spawn(async move {
                            let _ = exit.await;
                            dismiss();
                        }))) {
                            prev.cancel();
                        }
                    }
                } else if reduce_motion() {
                    drag_y.set(0.);
                } else {
                    let _ = drag_y.spring(
                        0.,
                        Spring {
                            stiffness: 420.,
                            damping: 34.,
                            mass: 1.,
                            velocity: Some(e.velocity_y),
                            frame_rate: None,
                        },
                    );
                }
            }
        })
        .child(panel);

    view()
        .test_id(id)
        .absolute()
        .inset_0()
        .on_wheel(|_: &WheelEvent| {})
        .justify_end()
        .items_end()
        .child(scrim)
        .child(draggable)
}

#[allow(clippy::too_many_arguments)]
pub fn sheet_row(
    ctx: Memo<impl ControlContext>,
    leading_icon: Option<&'static str>,
    title: impl IntoReactive<SharedString>,
    detail: Option<SharedString>,
    focused: impl Fn() -> bool + Copy + 'static,
    selected: impl Fn() -> bool + Copy + 'static,
    has_submenu: bool,
    enabled: bool,
    on_press: impl Fn() + 'static,
) -> View {
    option_row(
        ctx,
        leading_icon,
        title,
        detail.unwrap_or_default(),
        focused,
        selected,
        has_submenu,
        move || enabled,
        on_press,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn option_row(
    ctx: Memo<impl ControlContext>,
    leading_icon: Option<&'static str>,
    title: impl IntoReactive<SharedString>,
    detail: impl IntoReactive<SharedString>,
    focused: impl Fn() -> bool + Copy + 'static,
    selected: impl Fn() -> bool + Copy + 'static,
    has_submenu: bool,
    enabled: impl Fn() -> bool + Copy + 'static,
    on_press: impl Fn() + 'static,
) -> View {
    styled_row(
        ctx,
        leading_icon,
        title,
        detail,
        focused,
        selected,
        has_submenu,
        enabled,
        on_press,
        false,
        false,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn styled_row(
    ctx: Memo<impl ControlContext>,
    leading_icon: Option<&'static str>,
    title: impl IntoReactive<SharedString>,
    detail: impl IntoReactive<SharedString>,
    focused: impl Fn() -> bool + Copy + 'static,
    selected: impl Fn() -> bool + Copy + 'static,
    has_submenu: bool,
    enabled: impl Fn() -> bool + Copy + 'static,
    on_press: impl Fn() + 'static,
    compact: bool,
    numeric: bool,
) -> View {
    let state = Control::new(ctx, focused, selected, enabled);
    styled_row_inner(
        &state,
        leading_icon,
        title.into_reactive(),
        detail.into_reactive(),
        has_submenu,
        state.press(on_press),
        compact,
        numeric,
    )
}

#[allow(clippy::too_many_arguments)]
fn styled_row_inner(
    state: &Control,
    leading_icon: Option<&'static str>,
    title: Reactive<SharedString>,
    detail: Reactive<SharedString>,
    has_submenu: bool,
    press: Listener<PressEvent>,
    compact: bool,
    numeric: bool,
) -> View {
    let detail_a11y = detail.clone();
    let has_detail = detail.clone();
    let label_a11y = title.clone();
    let meta = state.bind(|s| px(s.style().typography.meta));
    let base = view()
        .w_full()
        .flex_row()
        .items_center()
        .gap(px(tokens::space::MD))
        .min_h(state.bind(|s| px(s.style().sheet_row_height)))
        .px(px(tokens::space::MD))
        .disabled(state.bind(|s| !s.enabled()))
        .opacity(state.bind(|s| if s.enabled() { 1. } else { 0.45_f32 }))
        .role(AccessibilityRole::Button)
        .label(move || {
            let summary = detail_a11y.get();
            if summary.is_empty() {
                label_a11y.get()
            } else {
                SharedString::from(format!("{} {}", label_a11y.get(), summary))
            }
        })
        .accessibility_state(state.bind(|s| AccessibilityState {
            disabled: !s.enabled(),
            ..selection(s.ring() || s.active())
        }))
        .on_press(press)
        .when_some(leading_icon, |v, source| state.leading_icon(v, source))
        .child(
            text(title)
                .when(numeric, |t| t.tabular_nums())
                .line_height(state.bind(|s| s.style().typography.body_line()))
                .flex_1()
                .min_w_0()
                .text_size(state.bind(move |s| {
                    px(if compact {
                        s.style().typography.label
                    } else {
                        s.style().typography.body
                    })
                }))
                .text_color(state.bind(|s| {
                    if s.active() && !s.ring() && s.style().layout == ControlLayout::Tv {
                        tokens::ACCENT.rgba()
                    } else {
                        tokens::INK.rgba()
                    }
                }))
                .number_of_lines(1),
        )
        .child(when(
            move || !has_detail.get().is_empty(),
            move || {
                text(detail.clone())
                    .when(compact, |t| t.tabular_nums())
                    .min_w_0()
                    .max_w(relative(0.5))
                    .flex_shrink(1.)
                    .text_size(meta.clone())
                    .text_color(tokens::MUTED)
                    .number_of_lines(1)
            },
        ))
        .child({
            let state = state.clone();
            when(state.bind(move |s| !has_submenu || s.active()), move || {
                state.check_mark(|s| s.style().scale.icon * 0.85)
            })
        })
        .children(has_submenu.then(|| {
            dynamic(state.bind(|s| {
                icon(CHEVRON_RIGHT, s.style().scale.icon * 0.78, || {
                    tokens::MUTED.rgba()
                })
            }))
        }));
    state
        .chrome(base, state.bind(|s| s.style().radii.small).into_reactive())
        .bg(state.bind(|s| {
            if s.ring() {
                tokens::FOCUS_SURFACE.rgba()
            } else if s.active() && s.style().layout == ControlLayout::Tv {
                tokens::SELECTION.rgba()
            } else if s.active() {
                tokens::INK
                    .rgba()
                    .opacity(if tokens::is_dark() { 0.038 } else { 0.065 })
            } else {
                tokens::transparent()
            }
        }))
}

/// Focus-trapped vertical key handler for sheets and drawers.
///
/// Consumes all directional/confirm/back keys so they never leak to the background page.
pub fn sheet_key(
    key: &str,
    focus: Signal<usize>,
    count: usize,
    on_dismiss: impl FnOnce(),
    on_select: impl FnOnce(usize),
) -> bool {
    let current = focus.get_untracked();
    match key {
        "back" | "left" => {
            on_dismiss();
            true
        }
        "ok" | "right" if current < count => {
            on_select(current);
            true
        }
        "up" | "shiftTab" if count > 0 => {
            focus.set(current.saturating_sub(1));
            true
        }
        "down" | "tab" if count > 0 => {
            focus.set((current + 1).min(count - 1));
            true
        }
        "pageUp" if count > 0 => {
            focus.set(current.saturating_sub(5));
            true
        }
        "pageDown" if count > 0 => {
            focus.set((current + 5).min(count - 1));
            true
        }
        // Trap other navigation keys while sheet is active.
        "up" | "down" | "ok" | "right" | "pageUp" | "pageDown" | "tab" | "shiftTab" => true,
        _ => false,
    }
}

pub fn modal_scrim() -> Rgba {
    rgb(tokens::player::SCRIM).opacity(if tokens::is_dark() {
        tokens::player::BACKDROP_ALPHA
    } else {
        tokens::player::LIGHT_BACKDROP_ALPHA
    })
}

fn floating_surface(panel: View, radius: f32, large: bool) -> View {
    panel
        .rounded(px(radius))
        .bg(tokens::POPOVER)
        .border(tokens::hairline_width)
        .border_color(tokens::hairline_strong)
        .shadow(tokens::elevated_shadow(large))
}

pub fn dialog_surface(panel: View) -> View {
    floating_surface(panel, tokens::radius::LG, true)
}

pub fn dialog(
    panel: View,
    ctx: Memo<impl ControlContext>,
    title: impl IntoReactive<SharedString>,
    message: Option<SharedString>,
    actions: View,
) -> View {
    dialog_surface(panel)
        .on_press(|| {})
        .w_full()
        .max_w(move || {
            px(if ctx.get().controls().layout == ControlLayout::Tv {
                504.
            } else {
                420.
            })
        })
        .p(px(tokens::space::LG))
        .child(
            text(title)
                .text_size(move || px(ctx.get().controls().typography.section))
                .line_height(move || ctx.get().controls().typography.heading_line())
                .text_color(tokens::INK)
                .font_weight(FontWeight::SEMIBOLD),
        )
        .children(message.map(|body| {
            text(body)
                .mt(px(tokens::space::SM))
                .text_color(tokens::MUTED)
                .line_height(move || ctx.get().controls().typography.body_line())
                .text_size(move || px(ctx.get().controls().typography.body))
        }))
        .child(actions.mt(px(tokens::space::XL)))
}

pub fn popover_surface(panel: View) -> View {
    use nsh_core::platform::{Idiom, Os};
    let blur = match try_os() {
        Some(Os::Ios | Os::MacOs | Os::Web) => true,
        Some(Os::Android) => os_version().0 >= 31,
        _ => false,
    };
    floating_surface(panel, tokens::radius::MD, false)
        .when(blur && idiom() != Idiom::Tv, |v| {
            v.backdrop_blur(px(18.))
                .bg(|| tokens::POPOVER.rgba().opacity(0.92))
        })
        .on_press(|| {})
        .overflow_hidden()
}

pub fn anchored_popover(
    anchor: ElementRef,
    panel: View,
    margin: impl Fn() -> Points + 'static,
    room: Signal<Option<f32>>,
    hover: impl Fn(bool) + Copy + 'static,
    dismiss: impl Fn() + Copy + 'static,
) -> View {
    let panel = popover_surface(panel)
        .on_mouse_enter(move |_: &MouseEvent| hover(true))
        .on_mouse_leave(move |_: &MouseEvent| hover(false));
    view().absolute().child(
        overlay()
            .anchor(&anchor)
            .placement(Placement::Top)
            .offset(px(6.))
            .margin(margin)
            .on_position(move |p: &OverlayPosition| room.set(Some(p.available.height.0)))
            .on_press_outside(move |_: &Point<Points>| dismiss())
            .on_cancel(dismiss)
            .child(panel),
    )
}

pub fn back_row(title: SharedString, dismiss: impl Fn() + 'static) -> View {
    view()
        .flex_none()
        .flex_row()
        .items_center()
        .h(px(36.))
        .gap(px(6.))
        .border_b(tokens::hairline_width)
        .border_color(tokens::hairline)
        .on_press(dismiss)
        .child(icon(BACK, 16., || tokens::INK.rgba()))
        .child(
            text(title)
                .flex_1()
                .min_w_0()
                .text_size(px(13.))
                .text_color(tokens::INK)
                .number_of_lines(1),
        )
}

#[cfg(test)]
mod tests {
    use super::should_dismiss_sheet;

    #[test]
    fn bottom_sheet_dismiss_uses_clamped_distance_or_flick_velocity() {
        assert!(!should_dismiss_sheet(0., 900., 300., false));
        assert!(!should_dismiss_sheet(50., 100., 300., false));
        assert!(should_dismiss_sheet(90., 0., 300., false));
        assert!(should_dismiss_sheet(20., 650., 300., false));
        assert!(!should_dismiss_sheet(140., 800., 300., true));
        assert!(!should_dismiss_sheet(40., 0., 120., false));
        assert!(should_dismiss_sheet(56., 0., 120., false));
        assert!(should_dismiss_sheet(180., 0., 900., false));
    }
}
