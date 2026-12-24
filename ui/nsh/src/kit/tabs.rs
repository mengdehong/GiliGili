//! Sleek underlined horizontal scrollable tab strip with full labels (zero truncation)
//! and automatic scroll-into-view on active or keyboard/remote focus changes.

use nsh_core::{TouchEvent, TouchPhase, prelude::*};

use crate::{
    kit::focus::{focus_border_width, shows_focus},
    policy::UiContext,
    style::selection,
    tokens::{self, ControlScale, TypeScale},
};

/// Descriptor for a single tab in [`ScrollableTabs`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TabItem {
    pub test_id: Option<SharedString>,
    pub label: SharedString,
    pub badge: Option<SharedString>,
}

impl TabItem {
    pub fn new(label: impl Into<SharedString>) -> Self {
        Self {
            test_id: None,
            label: label.into(),
            badge: None,
        }
    }

    pub fn with_test_id(mut self, id: impl Into<SharedString>) -> Self {
        self.test_id = Some(id.into());
        self
    }

    pub fn with_badge(mut self, badge: impl Into<SharedString>) -> Self {
        self.badge = Some(badge.into());
        self
    }
}

/// Horizontal scrollable underlined tab strip using NSH `scroll().horizontal()`.
///
/// Active tab renders a bold `INK` label paired with a crisp `2dp` `ACCENT` bottom
/// indicator bar (rounded `1dp`). Inactive tabs render quiet `MUTED` text. Focus rings
/// appear ONLY on TV/keyboard (`shows_focus_ring()`), keeping touch chrome editorial and box-free.
#[derive(Clone, Copy)]
pub struct ScrollableTabs {
    scroller: ElementRef,
    viewport_width: Stored<f32>,
    item_bounds: Stored<Vec<(f32, f32)>>,
}

impl Default for ScrollableTabs {
    fn default() -> Self {
        Self::new()
    }
}

impl ScrollableTabs {
    pub fn new() -> Self {
        Self {
            scroller: element_ref(),
            viewport_width: stored(0.),
            item_bounds: stored(Vec::new()),
        }
    }

    /// Scroll the horizontal strip so tab `index` is comfortably visible.
    pub fn reveal(self, index: usize) {
        let viewport = self.viewport_width.get();
        if viewport <= 0. {
            return;
        }
        let target = self.item_bounds.with(|bounds| bounds.get(index).copied());
        let Some((x, width)) = target else {
            return;
        };
        if width <= 0. {
            return;
        }
        let centered = (x + width * 0.5 - viewport * 0.5).max(0.);
        self.scroller.scroll_to_offset(px(centered), true);
    }

    /// Render the scrollable underlined tab strip.
    ///
    /// - `items`: reactive list of tabs (full labels, never squished).
    /// - `selected`: currently active tab index.
    /// - `focused`: optional keyboard/remote focused tab index (`None` when focus is elsewhere).
    /// - `on_select`: invoked when the user presses a tab.
    pub fn view(
        self,
        ctx: Memo<UiContext>,
        items: impl Fn() -> Vec<TabItem> + Copy + 'static,
        selected: impl Fn() -> usize + Copy + 'static,
        focused: impl Fn() -> Option<usize> + Copy + 'static,
        on_select: impl Fn(usize) + Copy + 'static,
    ) -> View {
        effect(move || {
            let target = focused().unwrap_or_else(selected);
            self.reveal(target);
        });
        view()
            .flex_1()
            .min_w_0()
            .on_layout(move |bounds: &Bounds<Points>| {
                if bounds.size.width.0 > 0. {
                    self.viewport_width.replace(bounds.size.width.0);
                }
            })
            .child(
                scroll()
                    .element_ref(&self.scroller)
                    .horizontal()
                    .scrollbar(false)
                    .w_full()
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .gap(move || {
                                px(if ctx.get().is_tv() {
                                    tokens::space::MD
                                } else {
                                    tokens::space::XS
                                })
                            })
                            .px(px(tokens::space::XS))
                            .child(dynamic(move || {
                                let tabs = items();
                                self.item_bounds.with(|bounds| {
                                    bounds.resize(tabs.len(), (0., 0.));
                                });
                                view()
                                    .flex_row()
                                    .items_center()
                                    .gap(move || {
                                        px(if ctx.get().is_tv() {
                                            tokens::space::MD
                                        } else {
                                            tokens::space::XS
                                        })
                                    })
                                    .children(tabs.into_iter().enumerate().map(
                                        move |(index, item)| {
                                            self.render_tab(
                                                ctx, index, item, selected, focused, on_select,
                                            )
                                        },
                                    ))
                            })),
                    ),
            )
    }

    fn render_tab(
        self,
        ctx: Memo<UiContext>,
        index: usize,
        item: TabItem,
        selected: impl Fn() -> usize + Copy + 'static,
        focused: impl Fn() -> Option<usize> + Copy + 'static,
        on_select: impl Fn(usize) + Copy + 'static,
    ) -> View {
        let desktop = ctx.get_untracked().family() == crate::policy::UiFamily::LargeScreen;
        let is_selected = move || selected() == index;
        let is_focused = move || shows_focus(ctx.get(), focused() == Some(index));
        let label_text = item.label.clone();
        let badge_text = item.badge.clone();

        let mut tab = view()
            .flex_none()
            .relative()
            .flex_col()
            .items_center()
            .justify_center()
            .h(move || px(ControlScale::for_distance(ctx.get().distance).tab_height))
            .px(move || {
                px(if ctx.get().is_tv() {
                    tokens::space::LG
                } else {
                    tokens::space::MD
                })
            })
            .rounded(px(tokens::radius::SM))
            .border(move || px(focus_border_width(ctx.get())))
            .border_color(move || {
                if is_focused() {
                    rgb(tokens::FOCUS_RING)
                } else {
                    tokens::transparent()
                }
            })
            .bg(move || {
                if is_focused() {
                    rgb(tokens::FOCUS_SURFACE)
                } else if desktop && is_selected() {
                    rgb(tokens::SELECTION)
                } else {
                    tokens::transparent()
                }
            })
            .hover(|s| s.bg(rgb(tokens::HOVER).opacity(0.65)))
            .active(|s| s.opacity(0.75))
            .role(AccessibilityRole::Tab)
            .label(label_text.clone())
            .accessibility_state(move || selection(is_selected() || is_focused()))
            .on_layout(move |bounds: &Bounds<Points>| {
                self.item_bounds.with(|list| {
                    if let Some(slot) = list.get_mut(index) {
                        *slot = (bounds.origin.x.0, bounds.size.width.0);
                    }
                });
            })
            .on_press(move || on_select(index))
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(tokens::space::XS))
                    .child(dynamic(move || {
                        let weight = if is_selected() {
                            if desktop {
                                tokens::TITLE_WEIGHT
                            } else {
                                FontWeight::SEMIBOLD
                            }
                        } else {
                            FontWeight::NORMAL
                        };
                        text(label_text.clone())
                            .text_size(
                                move || px(TypeScale::for_distance(ctx.get().distance).label),
                            )
                            .text_color(move || {
                                rgb(if desktop && is_selected() {
                                    tokens::ACCENT
                                } else if is_selected() || is_focused() {
                                    tokens::INK
                                } else {
                                    tokens::MUTED
                                })
                            })
                            .font_weight(weight)
                            .number_of_lines(1)
                    }))
                    .children(badge_text.map(|badge| {
                        text(badge)
                            .text_size(
                                move || px(TypeScale::for_distance(ctx.get().distance).badge),
                            )
                            .text_color(move || {
                                rgb(if is_selected() {
                                    tokens::MUTED
                                } else {
                                    tokens::META
                                })
                            })
                            .number_of_lines(1)
                    })),
            )
            .child(when(
                move || !desktop && is_selected(),
                move || {
                    view()
                        .absolute()
                        .left(px(tokens::space::MD))
                        .right(px(tokens::space::MD))
                        .bottom(px(2.))
                        .h(px(2.))
                        .rounded(px(1.))
                        .bg(rgb(tokens::ACCENT))
                        .pointer_events(PointerEvents::None)
                },
            ));

        if let Some(id) = item.test_id {
            tab = tab.bind_test_id(move || id.to_string());
        }
        tab
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Swipe {
    Previous,
    Next,
}

impl Swipe {
    fn from_pan(event: &PanEvent) -> Option<Self> {
        let x = event.translation.x.0;
        let y = event.translation.y.0;
        if event.cancelled || x.abs() < 48. || x.abs() < 2. * y.abs() {
            return None;
        }
        Some(if x < 0. { Self::Next } else { Self::Previous })
    }

    pub(crate) fn adjacent(self, current: usize, count: usize) -> Option<usize> {
        if current >= count {
            return None;
        }
        match self {
            Self::Previous => current.checked_sub(1),
            Self::Next => (current + 1 < count).then_some(current + 1),
        }
    }

    pub(crate) fn index<T: PartialEq>(self, tabs: &[T], current: T) -> Option<usize> {
        self.adjacent(tabs.iter().position(|item| *item == current)?, tabs.len())
    }
}

pub(crate) fn swipe_tabs(
    input: impl Into<super::InputContext>,
    on_swipe: impl Fn(Swipe) + 'static,
) -> View {
    swipe_from(input, move |swipe, _| on_swipe(swipe))
}

pub(crate) fn swipe_from(
    input: impl Into<super::InputContext>,
    on_swipe: impl Fn(Swipe, f32) + 'static,
) -> View {
    let input = input.into();
    if input.ui_ctx.get_untracked().is_tv() {
        return view();
    }
    let start = stored(None);
    view()
        .pan_activation(PanActivation::horizontal(px(14.), px(10.)))
        .on_touch(move |event: &TouchEvent| {
            if event.phase == TouchPhase::Cancel || event.points.len() != 1 {
                start.replace(None);
            } else if event.phase == TouchPhase::Start {
                let point = &event.points[0];
                start.replace((point.pointer_type == PointerType::Touch).then_some(point.page.x.0));
            }
        })
        .on_pan_end(move |event: &PanEvent| {
            if let Some(x) = start.get()
                && let Some(swipe) = Swipe::from_pan(event)
            {
                input.note_touch();
                on_swipe(swipe, x);
            }
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn swipe_requires_a_completed_horizontal_pan() {
        let drag = |x, y, cancelled| {
            Swipe::from_pan(&PanEvent {
                translation: point(px(x), px(y)),
                cancelled,
                ..Default::default()
            })
        };
        assert_eq!(drag(-80., 12., false), Some(Swipe::Next));
        assert_eq!(drag(80., -12., false), Some(Swipe::Previous));
        assert_eq!(drag(40., 0., false), None);
        assert_eq!(drag(80., 56., false), None);
        assert_eq!(drag(-80., -5., true), None);
    }

    #[test]
    fn swipe_follows_visible_order_without_wrapping_or_entering_menus() {
        let tabs = [4, 1, 3];
        assert_eq!(Swipe::Next.index(&tabs, 4), Some(1));
        assert_eq!(Swipe::Previous.index(&tabs, 4), None);
        assert_eq!(Swipe::Next.index(&tabs, 3), None);
        assert_eq!(Swipe::Previous.index(&tabs, 2), None);
        assert_eq!(Swipe::Previous.adjacent(3, 3), None);
    }
}
