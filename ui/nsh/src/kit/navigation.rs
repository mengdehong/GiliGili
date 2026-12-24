use super::{
    InputContext,
    controls::render_icon_button,
    focus::{focus_chrome, shows_focus},
    style::{icon, selection},
};
use crate::{
    policy::UiContext,
    tokens::{self, ControlScale},
};
use nsh_core::prelude::*;
use ui_model::design;

#[derive(Clone, PartialEq)]
pub struct RailProfile {
    pub name: String,
    pub avatar: Option<String>,
}

#[derive(Clone, Copy)]
pub struct RailItem<T> {
    pub value: T,
    pub profile: Option<Memo<Option<RailProfile>>>,
    pub unread: Option<Memo<bool>>,
    pub id: &'static str,
    pub glyph: &'static str,
    pub label: &'static str,
}

pub enum RailPlacement {
    Bottom,
    Sidebar { main: usize },
}

pub fn destinations<T: Copy + 'static>(
    input: impl Into<InputContext>,
    placement: RailPlacement,
    items: Vec<RailItem<T>>,
    active: impl Fn(T) -> bool + Copy + 'static,
    focused: impl Fn(T) -> bool + Copy + 'static,
    press: impl Fn(T) + Copy + 'static,
) -> View {
    let input = input.into();
    let ctx = input.ui_ctx;
    let split = match placement {
        RailPlacement::Bottom => 0,
        RailPlacement::Sidebar { main } => main.min(items.len()),
    };
    let horizontal = matches!(placement, RailPlacement::Bottom);
    if horizontal {
        return view()
            .test_id("bottom-nav")
            .bg(rgb(tokens::CHROME))
            .flex_none()
            .w_full()
            .border_t_1()
            .border_color(tokens::hairline())
            .pb(move || px(ctx.get().overscan_padding().bottom))
            .pl(move || px(ctx.get().overscan_padding().left + tokens::space::XS))
            .pr(move || px(ctx.get().overscan_padding().right + tokens::space::XS))
            .child(
                view()
                    .flex_row()
                    .w_full()
                    .h(move || px(ctx.get().bottom_nav_height()))
                    .items_center()
                    .justify_center()
                    .gap(px(tokens::space::XS))
                    .children(items.into_iter().map(move |item| {
                        let RailItem {
                            value,
                            glyph,
                            id,
                            label,
                            ..
                        } = item;
                        let focused = move || focused(value);
                        let active = move || active(value);
                        let tint = move || {
                            rgb(if active() {
                                tokens::ACCENT
                            } else {
                                tokens::MUTED
                            })
                        };
                        let button = view()
                            .test_id(id)
                            .flex_1()
                            .h(move || px(ctx.get().bottom_nav_height() - 4.))
                            .flex_col()
                            .items_center()
                            .justify_center()
                            .gap(px(2.))
                            .role(AccessibilityRole::Button)
                            .label(label)
                            .accessibility_state(move || selection(active()))
                            .on_press(move || {
                                input.note_touch();
                                press(value);
                            })
                            .child(icon(glyph, 23., tint))
                            .child(
                                text(label)
                                    .text_size(px(11.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(tint)
                                    .number_of_lines(1),
                            );
                        focus_chrome(button, ctx, focused, || false, tokens::radius::MD)
                    })),
            );
    }

    let policy = ctx.get_untracked();
    let mut browse_items = items;
    let utility_items = browse_items.split_off(split);
    let has_groups = !browse_items.is_empty() && !utility_items.is_empty();
    let count = (browse_items.len() + utility_items.len()) as f32;
    let gaps = browse_items.len().saturating_sub(1) + utility_items.len().saturating_sub(1);
    let scale = if policy.is_tv() { 1.2 } else { 1. };
    let measured = signal(policy.content_height() - policy.top_bar_height());
    let metrics = computed(move || {
        design::sidebar_metrics(if ctx.get().shows_rail_labels() {
            1.
        } else {
            0.
        })
    });
    let padding = move || {
        metrics.get().inset * if policy.is_tv() { 1. } else { 2. }
            + if has_groups {
                2. * design::RAIL_SEPARATOR
            } else {
                0.
            }
    };
    let ideal = move || padding() + metrics.get().gap * gaps as f32;
    let button = computed(move || {
        ((measured.get() - 2. - ideal() * 0.25) / count.max(1.))
            .floor()
            .clamp(
                if policy.is_tv() { 40. } else { 36. },
                metrics.get().button * scale,
            )
    });
    let spacing = computed(move || {
        let room = measured.get() - button.get() * count - 1.;
        (room / ideal()).clamp(0.25, scale)
    });
    let utility_count = utility_items.len() as f32;
    let pinned = computed(move || {
        let tools =
            button.get() * utility_count + (utility_count - 1.) * metrics.get().gap * spacing.get();
        has_groups && measured.get() >= tools + padding() * spacing.get() + 1. + button.get()
    });
    let render_item = move |RailItem {
                                value,
                                profile,
                                unread,
                                glyph,
                                id,
                                label,
                            }: RailItem<T>| {
        let focused = move || focused(value);
        let active = move || active(value);
        let hint = move || {
            profile
                .and_then(|p| p.get())
                .map_or_else(|| label.to_string(), |p| format!("{label} · {}", p.name))
        };
        let size = design::RAIL_ICON * scale;
        let glyph = move || {
            icon(glyph, size, move || {
                rgb(if shows_focus(ctx.get(), focused()) || active() {
                    tokens::ACCENT
                } else if policy.family() == crate::policy::UiFamily::LargeScreen {
                    tokens::INK
                } else {
                    tokens::MUTED
                })
            })
            .into_element()
        };
        let visual = match profile {
            Some(profile) => dynamic(move || match profile.get().and_then(|p| p.avatar) {
                Some(url) => super::media::avatar(Some(&url), size).into_element(),
                None => glyph(),
            })
            .into_element(),
            None => glyph(),
        };
        let base = view()
            .test_id(id)
            .element_ref(&super::focus::reveal_focused(ctx, focused))
            .h(move || px(button.get()))
            .w(move || {
                px(if ctx.get().shows_rail_labels() {
                    ctx.get().rail_width() - 16.
                } else {
                    button.get()
                })
            })
            .flex_row()
            .gap(px(design::SMALL_GAP))
            .flex_none()
            .items_center()
            .justify_center()
            .role(AccessibilityRole::Button)
            .label(hint)
            .tooltip(super::controls::icon_hint(hint))
            .accessibility_state(move || selection(shows_focus(ctx.get(), focused()) || active()))
            .on_press(move || {
                input.note_touch();
                press(value);
            })
            .child(visual);
        let base = base.child(unread.map(|visible| {
            when(
                move || visible.get(),
                move || {
                    view()
                        .test_id("rail-unread")
                        .absolute()
                        .top(px(4.))
                        .right(px(4.))
                        .size(px(8. * scale))
                        .rounded(px(5.))
                        .bg(rgb(tokens::status::DANGER))
                },
            )
        }));
        let base = base.child(when(
            move || ctx.get().shows_rail_labels(),
            move || {
                text(label)
                    .text_size(px(14. * scale))
                    .number_of_lines(1)
                    .text_color(move || {
                        rgb(if active() {
                            tokens::ACCENT
                        } else {
                            tokens::INK
                        })
                    })
            },
        ));
        focus_chrome(base, ctx, focused, active, tokens::radius::SM)
    };

    view()
        .test_id("side-rail")
        .bg(rgb(tokens::CHROME))
        .flex_none()
        .flex_col()
        .border_r_1()
        .border_color(tokens::hairline())
        .pl(move || px(ctx.get().safe_area.left))
        .pt(move || {
            px(if policy.family() == crate::policy::UiFamily::Phone {
                ctx.get().overscan_padding().top
            } else {
                0.
            })
        })
        .mb(move || {
            px(if policy.is_tablet() {
                ctx.get().safe_area.bottom
            } else {
                0.
            })
        })
        .pb(move || {
            px(if policy.is_tablet() {
                0.
            } else {
                ctx.get().overscan_padding().bottom
            })
        })
        .child(
            view()
                .flex_1()
                .min_h_0()
                .w(move || {
                    let p = ctx.get();
                    px(p.rail_width() + p.overscan_padding().left - p.safe_area.left - 1.)
                })
                .on_layout(move |bounds: &Bounds<Points>| {
                    if bounds.size.height.0 > 0. {
                        measured.set(bounds.size.height.0);
                    }
                })
                .child(dynamic(move || {
                    let group = |items: &[RailItem<T>]| {
                        view()
                            .flex_none()
                            .flex_col()
                            .items_center()
                            .gap(move || px(metrics.get().gap * spacing.get()))
                            .children(items.iter().copied().map(render_item))
                    };
                    let main = group(&browse_items);
                    let tools = group(&utility_items);
                    let separator = has_groups.then(|| {
                        view()
                            .flex_none()
                            .items_center()
                            .py(move || px(design::RAIL_SEPARATOR * spacing.get()))
                            .child(
                                view()
                                    .w(move || px(button.get()))
                                    .h(px(1.))
                                    .bg(tokens::hairline()),
                            )
                    });
                    let stack = view()
                        .w_full()
                        .flex_col()
                        .pt(move || px(metrics.get().inset * spacing.get()))
                        .pb(move || {
                            px(if policy.is_tv() {
                                0.
                            } else {
                                metrics.get().inset * spacing.get()
                            })
                        });
                    if pinned.get() {
                        stack
                            .flex_1()
                            .min_h_0()
                            .child(scroll().flex_1().min_h_0().child(main.w_full()))
                            .child(separator)
                            .child(tools)
                    } else {
                        view().flex_1().min_h_0().child(
                            scroll()
                                .flex_1()
                                .child(stack.child(main).child(separator).child(tools)),
                        )
                    }
                })),
        )
}

pub fn workspace(
    toolbar: impl IntoElement,
    sidebar: impl IntoElement,
    content: impl IntoElement,
) -> View {
    view()
        .flex_1()
        .min_w_0()
        .min_h_0()
        .flex_col()
        .child(toolbar)
        .child(workspace_body(sidebar, content))
}

pub(crate) fn workspace_body(sidebar: impl IntoElement, content: impl IntoElement) -> View {
    view()
        .flex_row()
        .flex_1()
        .min_h_0()
        .child(sidebar)
        .child(view().flex_1().min_w_0().min_h_0().child(content))
}

pub fn toolbar(
    ctx: Memo<UiContext>,
    leading: impl IntoElement,
    center: impl IntoElement,
    trailing: impl IntoElement,
) -> View {
    toolbar_at(ctx, || true, leading, center, trailing)
}

pub fn toolbar_at(
    ctx: Memo<UiContext>,
    align_content: impl Fn() -> bool + Copy + 'static,
    leading: impl IntoElement,
    center: impl IntoElement,
    trailing: impl IntoElement,
) -> View {
    let left = signal(0.);
    let right = signal(0.);
    let inset = move || {
        if ctx.get().content_width() < 560. {
            2.
        } else {
            8.
        }
    };
    view()
        .w_full()
        .flex_none()
        .bg(rgb(tokens::CHROME))
        .pt(move || px(ctx.get().overscan_padding().top))
        .pl(move || px(ctx.get().overscan_padding().left + inset()))
        .pr(move || px(ctx.get().overscan_padding().right + inset()))
        .border_b_1()
        .border_color(rgb(tokens::BORDER))
        .child(
            view()
                .w_full()
                .flex_row()
                .h(move || px(ctx.get().top_bar_height()))
                .items_center()
                .child(
                    actions()
                        .on_layout(move |b: &Bounds<Points>| left.set(b.size.width.0))
                        .child(leading),
                )
                .child(
                    view()
                        .flex_1()
                        .pl(move || {
                            let p = ctx.get();
                            let pad = if align_content() { p.rail_width() } else { 0. }
                                + right.get()
                                - left.get();
                            px(pad.clamp(
                                0.,
                                (p.content_width() - left.get() - right.get() - 460.).max(0.),
                            ))
                        })
                        .pr(move || {
                            let p = ctx.get();
                            let offset = if align_content() { p.rail_width() } else { 0. };
                            px((left.get() - right.get() - offset).clamp(
                                0.,
                                (p.content_width() - left.get() - right.get() - 460.).max(0.),
                            ))
                        })
                        .min_w_0()
                        .overflow_hidden()
                        .justify_center()
                        .child(center),
                )
                .child(
                    actions()
                        .on_layout(move |b: &Bounds<Points>| right.set(b.size.width.0))
                        .child(trailing),
                ),
        )
}

pub fn actions() -> View {
    view()
        .flex_row()
        .flex_none()
        .items_center()
        .gap(px(tokens::space::XS))
}

pub fn toolbar_button(
    ctx: Memo<UiContext>,
    glyph: &'static str,
    label: &'static str,
    focused: impl Fn() -> bool + Copy + 'static,
    active: impl Fn() -> bool + Copy + 'static,
    press: impl Fn() + 'static,
) -> View {
    toolbar_action(ctx, glyph, label, focused, active, || true, press)
}

fn toolbar_action(
    ctx: Memo<UiContext>,
    glyph: &'static str,
    label: &'static str,
    focused: impl Fn() -> bool + Copy + 'static,
    active: impl Fn() -> bool + Copy + 'static,
    enabled: impl Fn() -> bool + Copy + 'static,
    press: impl Fn() + 'static,
) -> View {
    let policy = ctx.get_untracked();
    let size = (!policy.is_phone()).then_some(if policy.is_tv() {
        40.
    } else {
        design::TOOLBAR_BUTTON
    });
    let button = render_icon_button(ctx, glyph, label, size, focused, active, enabled, press);
    if size.is_some() {
        button.rounded(px(tokens::radius::SM))
    } else {
        button.size(move || {
            let policy = ctx.get();
            px(ControlScale::for_distance(policy.distance)
                .button
                .min(policy.top_bar_height() - 6.))
        })
    }
}

pub fn history_button(
    ctx: Memo<UiContext>,
    forward: bool,
    enabled: impl Fn() -> bool + Copy + 'static,
    focused: impl Fn() -> bool + Copy + 'static,
    press: impl Fn() + 'static,
) -> View {
    let (glyph, label) = if forward {
        (super::style::CHEVRON_RIGHT, "前进")
    } else {
        (super::style::BACK, "后退")
    };
    toolbar_action(ctx, glyph, label, focused, || false, enabled, press)
}

#[derive(Clone, Copy)]
pub struct SectionBar {
    input: InputContext,
    width: Signal<f32>,
}

impl SectionBar {
    pub fn new(input: impl Into<InputContext>) -> Self {
        Self {
            input: input.into(),
            width: signal(0.),
        }
    }

    pub fn view(
        self,
        inset: impl Fn() -> f32 + Copy + 'static,
        items: impl IntoElement + 'static,
    ) -> View {
        let ctx = self.input.ui_ctx;
        view()
            .flex_none()
            .min_w_0()
            .pl(move || px(inset()))
            .pr(move || px(inset() + ctx.get().overscan_padding().right))
            .child(
                view()
                    .border_b_1()
                    .border_color(tokens::hairline())
                    .h(move || px(if ctx.get().is_tv() { 54. } else { 47. }))
                    .justify_center()
                    .on_layout(move |b: &Bounds<Points>| self.width.set(b.size.width.0))
                    .child(
                        scroll().horizontal().scrollbar(false).w_full().child(
                            view()
                                .flex_row()
                                .items_center()
                                .min_w(move || px(self.width.get()))
                                .gap(move || px(if ctx.get().is_tv() { 4. } else { 2. }))
                                .child(items),
                        ),
                    ),
            )
    }

    pub fn line(self) -> View {
        view()
            .flex_row()
            .items_center()
            .min_w(move || px(self.width.get()))
            .gap(px(2.))
            .flex_none()
    }

    pub fn tab(
        self,
        id: &str,
        label: impl Into<SharedString>,
        active: bool,
        focused: impl Fn() -> bool + Copy + 'static,
        press: impl Fn() + 'static,
    ) -> View {
        let ctx = self.input.ui_ctx;
        let label = label.into();
        let target = element_ref();
        let reveal = move || {
            target.reveal(
                RevealOptions::default()
                    .horizontal(ScrollAlignment::Nearest)
                    .vertical(ScrollAlignment::Nearest)
                    .animated(false),
            )
        };
        effect(move || {
            if focused() {
                reveal();
            }
        });
        let base = view()
            .flex_none()
            .items_center()
            .justify_center()
            .role(AccessibilityRole::Tab)
            .test_id(id)
            .element_ref(&target)
            .label(label.clone())
            .accessibility_state(move || selection(active))
            .px(move || px(if ctx.get().is_tv() { 9. } else { 6. }))
            .h(move || {
                px(if ctx.get().is_tv() {
                    36.
                } else {
                    design::TAB_HEIGHT
                })
            })
            .on_layout(move |_: &Bounds<Points>| {
                if active || focused() {
                    reveal();
                }
            })
            .on_press(move || {
                self.input.note_touch();
                press();
            })
            .child(
                text(label)
                    .number_of_lines(1)
                    .text_size(move || {
                        px(if ctx.get().is_tv() {
                            crate::tokens::TypeScale::for_distance(ctx.get().distance).label
                        } else {
                            design::TAB_FONT
                        })
                    })
                    .text_color(rgb(if active {
                        tokens::ACCENT
                    } else {
                        tokens::MUTED
                    }))
                    .font_weight(if active {
                        tokens::TITLE_WEIGHT
                    } else {
                        FontWeight::NORMAL
                    }),
            );
        focus_chrome(base, ctx, focused, move || active, tokens::radius::SM)
    }

    pub fn divider(self) -> View {
        view()
            .h(px(16.))
            .w(px(1.))
            .mx(px(5.))
            .bg(rgb(tokens::BORDER))
    }
}
