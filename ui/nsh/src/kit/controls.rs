use crate::{
    policy::UiContext,
    style::icon,
    tokens::{self, ControlScale, TypeScale},
};
use nsh_core::prelude::*;
use ui_model::settings::SegmentEdges;
pub use ui_nsh_widgets::controls::*;

pub(crate) fn joined_segments<T: Copy + 'static>(
    items: &[T],
    selected: impl Fn(T) -> bool + Copy + 'static,
    button: impl Fn(T) -> View,
) -> View {
    let buttons = items.iter().enumerate().map(|(i, &item)| {
        let previous = i.checked_sub(1).map(|j| items[j]);
        let next = items.get(i + 1).copied();
        let edges = computed(move || {
            SegmentEdges::for_selection(previous.map(selected), selected(item), next.map(selected))
        });
        let radius = |round| px(if round { tokens::radius::SEGMENT } else { 0. });
        button(item)
            .rounded_l(move || radius(edges.get().round_left))
            .rounded_r(move || radius(edges.get().round_right))
            .relative()
            .when(i > 0, |v| {
                v.child(
                    view()
                        .absolute()
                        .left_0()
                        .top(px(tokens::space::XS))
                        .bottom(px(tokens::space::XS))
                        .w(tokens::hairline_width)
                        .bg(move || {
                            if edges.get().divider_left {
                                tokens::BORDER.rgba()
                            } else {
                                tokens::transparent()
                            }
                        })
                        .pointer_events(PointerEvents::None),
                )
            })
    });
    view().flex_row().children(buttons)
}

pub fn value_indicator(
    ctx: Memo<UiContext>,
    value: impl IntoReactive<SharedString>,
    selector: bool,
) -> View {
    if selector {
        return ui_nsh_widgets::controls::selector(
            ctx,
            value,
            move || (ctx.get().content_width() * 0.32 - 40.).clamp(52., 180.),
            move || {
                if ctx.get().is_tv() {
                    36.
                } else {
                    ui_model::design::TAB_HEIGHT
                }
            },
        );
    }
    view()
        .flex_row()
        .items_center()
        .gap(px(tokens::space::XS))
        .child(
            text(value)
                .max_w(move || px((ctx.get().safe_width() * 0.33).min(204.)))
                .text_size(move || px(TypeScale::for_distance(ctx.get().distance).label))
                .text_color(tokens::MUTED)
                .number_of_lines(1),
        )
        .child(dynamic(move || {
            let size = ControlScale::for_distance(ctx.get().distance).icon * 0.78;
            icon(tokens::icons::CHEVRON_RIGHT, size, || tokens::META.rgba())
        }))
}

pub(crate) fn send_button(
    id: &'static str,
    ready: impl Fn() -> bool + Copy + 'static,
    send: impl Fn() + 'static,
) -> View {
    let height = 34.;
    let extra = px((tokens::MIN_TOUCH_TARGET - height) * 0.5);
    view()
        .test_id(id)
        .role(AccessibilityRole::Button)
        .label("发送")
        .h(px(height))
        .hit_slop(EdgeInsets {
            top: extra,
            bottom: extra,
            ..EdgeInsets::default()
        })
        .min_w(px(58.))
        .items_center()
        .justify_center()
        .rounded(px(tokens::radius::SM))
        .disabled(move || !ready())
        .accessibility_state(move || AccessibilityState {
            disabled: !ready(),
            ..Default::default()
        })
        .active(|s| s.bg(tokens::ACCENT_ACTIVE))
        .bg(move || {
            if ready() {
                tokens::ACCENT_FILL
            } else {
                tokens::HOVER
            }
            .rgba()
        })
        .on_press(move || {
            if ready() {
                send()
            }
        })
        .child(text("发送").text_size(px(14.)).text_color(move || {
            if ready() {
                tokens::ON_ACCENT
            } else {
                tokens::MUTED
            }
            .rgba()
        }))
}
