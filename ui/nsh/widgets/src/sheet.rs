use crate::{
    controls::selection,
    focus::{focus_chrome, shows_focus},
    icons::{BACK, CHEVRON_RIGHT, CLOSE, DONE, icon},
    tokens::{self, ControlContext, ControlLayout},
};
use nsh_core::prelude::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SheetPresentation {
    BottomSheet,
    RightDrawer,
}

impl SheetPresentation {
    pub fn from_context(ctx: impl Into<Self>) -> Self {
        ctx.into()
    }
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
    view()
        .absolute()
        .inset_0()
        .bg(color)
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
    let translucent = config.translucent;
    let show_back = config.show_back;
    let hide_header = config.hide_header;
    let glyph = if show_back { BACK } else { CLOSE };
    let dismiss_label = if show_back { "返回" } else { "关闭" };
    let title = config.title;
    let subtitle = config.subtitle;

    let panel_bg = move || match layout.get().presentation {
        SheetPresentation::BottomSheet => tokens::POPOVER
            .rgba()
            .opacity(tokens::player::SHEET_OPAQUE_ALPHA),
        SheetPresentation::RightDrawer => {
            if translucent {
                tokens::POPOVER
                    .rgba()
                    .opacity(tokens::player::TV_DRAWER_ALPHA)
            } else {
                tokens::CHROME.rgba()
            }
        }
    };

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
        .border_b(move || px(1. / pixel_ratio().max(1.)))
        .border_b_color(tokens::hairline)
        // Omit the mouse `×` close button on TV top-level drawers (TV closes via Back/Menu).
        .child(when(
            move || show_back || ctx.get().controls().layout != ControlLayout::Tv,
            move || {
                view()
                    .size(move || px(ctx.get().controls().scale.button))
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .rounded(move || px(ctx.get().controls().radii.medium))
                    .role(AccessibilityRole::Button)
                    .label(dismiss_label)
                    .hover(|s| s.bg(tokens::HOVER))
                    .active(|s| s.opacity(0.75))
                    .on_press(on_dismiss)
                    .child(dynamic(move || {
                        let size = ctx.get().controls().scale.icon;
                        icon(glyph, size, || tokens::INK.rgba())
                    }))
            },
        ))
        .child(
            view()
                .flex_1()
                .min_w_0()
                .pl(move || {
                    px(
                        if !show_back && ctx.get().controls().layout == ControlLayout::Tv {
                            tokens::space::XS
                        } else {
                            0.
                        },
                    )
                })
                .flex_col()
                .gap(px(2.))
                .child(
                    text(title)
                        .text_size(move || px(ctx.get().controls().typography.section))
                        .text_color(tokens::INK)
                        .font_weight(FontWeight::SEMIBOLD)
                        .number_of_lines(1),
                )
                .children(subtitle.map(|sub| {
                    text(sub)
                        .text_size(move || px(ctx.get().controls().typography.meta))
                        .text_color(tokens::MUTED)
                        .number_of_lines(1)
                })),
        );

    let panel = sheet_surface(panel, layout, 0.)
        .bg(panel_bg)
        .border_l(move || {
            px(
                if layout.get().presentation == SheetPresentation::RightDrawer {
                    1. / pixel_ratio().max(1.)
                } else {
                    0.
                },
            )
        })
        .border_l_color(tokens::hairline)
        .border_t(move || {
            px(
                if layout.get().presentation == SheetPresentation::BottomSheet {
                    1. / pixel_ratio().max(1.)
                } else {
                    0.
                },
            )
        })
        .border_t_color(tokens::hairline)
        .child(when(
            move || {
                ctx.get().controls().layout == ControlLayout::Phone
                    && layout.get().presentation == SheetPresentation::BottomSheet
            },
            drag_handle,
        ))
        .children((!hide_header).then_some(header))
        .child(view().flex_1().min_h_0().child(body));

    sheet_backdrop(config.test_id, layout, on_dismiss, panel)
}

pub fn sheet_surface(panel: View, layout: Memo<SheetLayout>, drawer_radius: f32) -> View {
    let bottom = move || layout.get().presentation == SheetPresentation::BottomSheet;
    panel
        .flex_col()
        .overflow_hidden()
        .w(move || px(layout.get().width))
        .h(move || px(layout.get().height))
        .rounded_t(move || px(if bottom() { tokens::radius::SHEET } else { 0. }))
        .rounded_l(move || px(if bottom() { 0. } else { drawer_radius }))
        .pt(move || px(layout.get().padding.top))
        .pb(move || px(layout.get().padding.bottom))
        .pr(move || px(layout.get().padding.right))
        .pl(move || px(layout.get().padding.left))
}

pub fn drag_handle() -> View {
    view()
        .w_full()
        .items_center()
        .pb(px(tokens::space::SM))
        .child(
            view()
                .w(px(36.))
                .h(px(4.))
                .rounded_full()
                .bg(rgb(0xffffff).opacity(0.20)),
        )
}

pub fn sheet_backdrop(
    id: &'static str,
    layout: Memo<SheetLayout>,
    on_dismiss: impl Fn() + 'static,
    panel: View,
) -> View {
    modal_backdrop(
        move || {
            if layout.get().dim {
                rgb(tokens::player::SCRIM).opacity(tokens::player::BACKDROP_ALPHA)
            } else {
                tokens::transparent()
            }
        },
        on_dismiss,
    )
    .test_id(id)
    .justify_end()
    .items_end()
    .child(panel)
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
    let detail = detail.into_reactive();
    let detail_a11y = detail.clone();
    let has_detail = detail.clone();
    let title = title.into_reactive();
    let label_a11y = title.clone();
    let base = view()
        .w_full()
        .flex_row()
        .items_center()
        .gap(px(tokens::space::MD))
        .min_h(move || px(ctx.get().controls().sheet_row_height))
        .px(px(tokens::space::MD))
        .disabled(move || !enabled())
        .opacity(move || if enabled() { 1. } else { 0.45_f32 })
        .role(AccessibilityRole::Button)
        .label(move || {
            let summary = detail_a11y.get();
            if summary.is_empty() {
                label_a11y.get()
            } else {
                SharedString::from(format!("{} {}", label_a11y.get(), summary))
            }
        })
        .accessibility_state(move || AccessibilityState {
            disabled: !enabled(),
            ..selection(shows_focus(ctx.get(), focused()) || selected())
        })
        .on_press(move || {
            if enabled() {
                on_press();
            }
        })
        .children(leading_icon.map(|source| {
            dynamic(move || {
                let icon_size = ctx.get().controls().scale.icon * 0.85;
                icon(source, icon_size, move || {
                    let is_focused = shows_focus(ctx.get(), focused());
                    (if is_focused || selected() {
                        tokens::ACCENT
                    } else {
                        tokens::MUTED
                    })
                    .rgba()
                })
            })
        }))
        .child(
            text(title)
                .when(numeric, |t| t.font_family("monospace"))
                .flex_1()
                .min_w_0()
                .text_size(move || {
                    px(if compact {
                        13.5
                    } else {
                        ctx.get().controls().typography.body
                    })
                })
                .text_color(move || {
                    let is_focused = shows_focus(ctx.get(), focused());
                    (if is_focused {
                        tokens::INK
                    } else if selected() {
                        tokens::ACCENT
                    } else {
                        tokens::INK
                    })
                    .rgba()
                })
                .number_of_lines(1),
        )
        .child(when(
            move || !has_detail.get().is_empty(),
            move || {
                text(detail.clone())
                    .when(compact, |t| t.font_family("monospace"))
                    .flex_shrink(1.)
                    .text_size(move || px(ctx.get().controls().typography.meta))
                    .text_color(tokens::MUTED)
                    .number_of_lines(1)
            },
        ))
        .child(when(selected, move || {
            dynamic(move || {
                let size = ctx.get().controls().scale.icon * 0.85;
                icon(DONE, size, || tokens::ACCENT.rgba())
            })
        }))
        .children(has_submenu.then(|| {
            dynamic(move || {
                let size = ctx.get().controls().scale.icon * 0.78;
                icon(CHEVRON_RIGHT, size, || tokens::MUTED.rgba())
            })
        }));

    focus_chrome(base, ctx, focused, selected, move || {
        ctx.get().controls().radii.medium
    })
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

pub fn popover_surface(panel: View) -> View {
    panel
        .bg(move || tokens::POPOVER.rgba().opacity(0.98))
        .rounded(px(10.))
        .shadow([BoxShadow {
            offset_x: px(0.),
            offset_y: px(4.),
            blur: px(14.),
            spread: px(0.),
            color: rgb(0).opacity(0.22).to_packed(),
            inset: false,
        }])
        .border(move || px(1. / pixel_ratio().max(1.)))
        .border_color(tokens::hairline_strong)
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
        .border_b(move || px(1. / pixel_ratio().max(1.)))
        .border_color(tokens::hairline)
        .on_press(dismiss)
        .child(icon(BACK, 16., || tokens::INK.rgba()))
        .child(text(title).text_size(px(13.)).text_color(tokens::INK))
}
