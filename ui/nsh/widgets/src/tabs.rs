//! Sleek underlined horizontal scrollable tab strip with full labels (zero truncation)
//! and automatic scroll-into-view on active or keyboard/remote focus changes.

use crate::{
    controls::selection,
    focus::{focus_border_width, navigation_button, shows_focus},
    tokens::{self, ControlContext, ControlLayout, ControlStyle},
};
use nsh_core::{TouchEvent, prelude::*};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TabStyle {
    pub height: f32,
    pub font: f32,
    pub selected_weight: FontWeight,
    pub fit_touch_tabs: bool,
}

impl TabStyle {
    pub fn new(style: ControlStyle) -> Self {
        let (height, font, selected_weight) = match style.layout {
            ControlLayout::Phone => (
                style.scale.tab_height,
                style.typography.label,
                FontWeight::SEMIBOLD,
            ),
            ControlLayout::Desktop => {
                (28., tokens::TypeScale::HANDHELD.label, tokens::TITLE_WEIGHT)
            }
            ControlLayout::Tv => (36., style.typography.label, tokens::TITLE_WEIGHT),
        };
        Self {
            height,
            font,
            selected_weight,
            fit_touch_tabs: false,
        }
    }
}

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

type TabTouch = Stored<Box<dyn Fn(usize, &TouchEvent)>>;

/// Horizontal scrollable underlined tab strip using NSH `scroll().horizontal()`.
///
/// Active tab renders a bold `INK` label paired with a crisp `2dp` `ACCENT` bottom
/// indicator bar (rounded `1dp`). Inactive tabs render quiet `MUTED` text. Focus rings
/// appear ONLY on TV/keyboard (`shows_focus_ring()`), keeping touch chrome editorial and box-free.
#[derive(Clone, Copy)]
pub struct ScrollableTabs {
    items: Stored<Vec<ElementRef>>,
    touch: Option<TabTouch>,
    leading: bool,
    keyboard_taps: KeyboardTaps,
}

impl Default for ScrollableTabs {
    fn default() -> Self {
        Self::new()
    }
}

impl ScrollableTabs {
    pub fn new() -> Self {
        Self {
            items: stored(Vec::new()),
            touch: None,
            leading: false,
            keyboard_taps: KeyboardTaps::default(),
        }
    }

    pub fn on_tab_touch(mut self, handler: impl Fn(usize, &TouchEvent) + 'static) -> Self {
        self.touch = Some(stored(Box::new(handler)));
        self
    }

    pub fn keyboard_taps(mut self, taps: KeyboardTaps) -> Self {
        self.keyboard_taps = taps;
        self
    }

    pub fn leading(mut self, leading: bool) -> Self {
        self.leading = leading;
        self
    }

    /// Scroll the horizontal strip so tab `index` is comfortably visible.
    pub fn reveal(self, index: usize) {
        self.scroll_to(index, false);
    }

    fn scroll_to(self, index: usize, animated: bool) {
        if let Some(target) = self.items.with(|items| items.get(index).copied()) {
            target.reveal(
                RevealOptions::default()
                    .horizontal(ScrollAlignment::Center)
                    .vertical(ScrollAlignment::Nearest)
                    .animated(animated),
            );
        }
    }

    /// Render the scrollable underlined tab strip.
    ///
    /// - `items`: reactive list of tabs (full labels, never squished).
    /// - `selected`: currently active tab index.
    /// - `focused`: optional keyboard/remote focused tab index (`None` when focus is elsewhere).
    /// - `on_select`: invoked when the user presses a tab.
    pub fn view<S: Into<Option<usize>>>(
        self,
        ctx: Memo<impl ControlContext>,
        items: impl Fn() -> Vec<TabItem> + Copy + 'static,
        selected: impl Fn() -> S + Copy + 'static,
        focused: impl Fn() -> Option<usize> + Copy + 'static,
        on_select: impl Fn(usize) + Copy + 'static,
    ) -> View {
        let selected = move || selected().into();
        let target = move || focused().or_else(selected).unwrap_or_default();
        effect(move || {
            self.scroll_to(
                target(),
                ctx.get().controls().layout == ControlLayout::Desktop && !reduce_motion(),
            )
        });
        let width = signal(0.);
        let layout = ctx.get_untracked().controls().layout;
        let gap = px(match layout {
            ControlLayout::Phone => tokens::space::XS,
            ControlLayout::Desktop => 3.,
            ControlLayout::Tv => 4.,
        });
        let strip = scroll().horizontal().keyboard_taps(self.keyboard_taps);
        view()
            .flex_1()
            .min_w_0()
            .on_layout(move |bounds: &Bounds<Points>| {
                if bounds.size.width.0 > 0. && width.get_untracked() != bounds.size.width.0 {
                    width.set(bounds.size.width.0);
                    self.reveal(target());
                }
            })
            .child(
                strip.scrollbar(false).w_full().child(
                    view()
                        .flex_row()
                        .items_center()
                        .when(layout != ControlLayout::Phone && !self.leading, |row| {
                            row.min_w(move || px(width.get())).justify_center()
                        })
                        .gap(gap)
                        .px(px(if self.leading { 0. } else { tokens::space::XS }))
                        .child(dynamic(move || {
                            let tabs = items();
                            let sliding = layout == ControlLayout::Desktop;
                            let count = tabs.len().max(1) as f32;
                            self.items
                                .replace((0..tabs.len()).map(|_| element_ref()).collect());
                            view()
                                .flex_row()
                                .items_center()
                                .gap(gap)
                                .when(sliding && !self.leading, |row| {
                                    row.p(px(2.))
                                        .rounded(move || px(ctx.get().controls().radii.medium))
                                        .bg(move || tokens::INK.rgba().opacity(0.055))
                                })
                                .children(tabs.into_iter().enumerate().map(move |(index, item)| {
                                    self.render_tab(ctx, index, item, selected, focused, on_select)
                                        .when(self.touch.is_some(), |tab| {
                                            tab.px(move || {
                                                px(if ctx.get().tabs().fit_touch_tabs {
                                                    ((width.get() / count - 33.) / 2.)
                                                        .clamp(1., 10.)
                                                } else {
                                                    10.
                                                })
                                            })
                                        })
                                }))
                                .when(sliding, |row| {
                                    let target = move || {
                                        selected().and_then(|index| {
                                            self.items.with(|refs| refs.get(index).copied())
                                        })
                                    };
                                    let indicator = view()
                                        .absolute()
                                        .pointer_events(PointerEvents::None)
                                        .follow(target)
                                        .follow_transition(move || {
                                            (!reduce_motion()).then(|| {
                                                nsh_core::LayoutTransition::new(
                                                    nsh_core::LayoutCurve::EaseOut,
                                                    160.,
                                                )
                                            })
                                        });
                                    row.child(if self.leading {
                                        indicator
                                            .mx(px(tokens::space::MD))
                                            .bottom_0()
                                            .h(px(2.))
                                            .bg(tokens::ACCENT)
                                    } else {
                                        indicator
                                            .top(px(2.))
                                            .bottom(px(2.))
                                            .rounded(move || px(ctx.get().controls().radii.small))
                                            .bg(move || tokens::INK.rgba().opacity(0.11))
                                    })
                                })
                        })),
                ),
            )
    }

    fn render_tab(
        self,
        ctx: Memo<impl ControlContext>,
        index: usize,
        item: TabItem,
        selected: impl Fn() -> Option<usize> + Copy + 'static,
        focused: impl Fn() -> Option<usize> + Copy + 'static,
        on_select: impl Fn(usize) + Copy + 'static,
    ) -> View {
        let policy = ctx.get_untracked();
        let layout = policy.controls().layout;
        let is_selected = move || selected() == Some(index);
        let is_focused = move || shows_focus(ctx.get(), focused() == Some(index));
        let label_text = item.label.clone();
        let badge_text = item.badge.clone();

        let target = self.items.with(|items| items[index]);
        let mut tab = view()
            .when_some(self.touch, |tab, handler| {
                tab.on_touch(move |event: &TouchEvent| handler.with(|f| f(index, event)))
            })
            .element_ref(&target)
            .flex_none()
            .relative()
            .flex_col()
            .items_center()
            .justify_center()
            .h(move || px(ctx.get().tabs().height))
            .px(px(match layout {
                ControlLayout::Desktop => 10.,
                ControlLayout::Tv => 8.,
                ControlLayout::Phone => tokens::space::MD,
            }))
            .when(layout == ControlLayout::Tv, |tab| {
                navigation_button(
                    tab.group().min_w(px(policy.tab_min_width(&item.label))),
                    ctx,
                    is_focused,
                    is_selected,
                )
            })
            .when(layout != ControlLayout::Tv, |tab| {
                tab.rounded(move || px(ctx.get().controls().radii.small))
                    .border(move || px(focus_border_width(ctx.get())))
                    .border_color(move || {
                        if is_focused() {
                            tokens::FOCUS_RING.rgba()
                        } else {
                            tokens::transparent()
                        }
                    })
                    .bg(move || {
                        if is_focused() {
                            tokens::FOCUS_SURFACE.rgba()
                        } else {
                            tokens::transparent()
                        }
                    })
                    .hover(|s| s.bg(move || tokens::HOVER.rgba().opacity(0.65)))
                    .active(|s| s.opacity(0.75))
            })
            .role(AccessibilityRole::Tab)
            .label(label_text.clone())
            .accessibility_state(move || selection(is_selected() || is_focused()))
            .on_layout(move |_: &Bounds<Points>| {
                if focused().or_else(selected) == Some(index) {
                    self.reveal(index);
                }
            })
            .on_press(move || on_select(index))
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(tokens::space::XS))
                    .child(dynamic(move || {
                        let weight = if is_selected() {
                            ctx.get().tabs().selected_weight
                        } else {
                            FontWeight::NORMAL
                        };
                        text(label_text.clone())
                            .text_size(move || px(ctx.get().tabs().font))
                            .text_color(move || {
                                (if layout == ControlLayout::Tv && is_selected() {
                                    tokens::ACCENT
                                } else if is_selected() || is_focused() {
                                    tokens::INK
                                } else {
                                    tokens::MUTED
                                })
                                .rgba()
                            })
                            .when(layout == ControlLayout::Tv, |label| {
                                label.group_hover(|style| {
                                    style.text_color(move || {
                                        if is_selected() {
                                            tokens::ACCENT.rgba()
                                        } else {
                                            tokens::INK.rgba()
                                        }
                                    })
                                })
                            })
                            .font_weight(weight)
                            .number_of_lines(1)
                    }))
                    .children(badge_text.map(|badge| {
                        text(badge)
                            .text_size(move || px(ctx.get().controls().typography.badge))
                            .text_color(move || {
                                (if is_selected() {
                                    tokens::MUTED
                                } else {
                                    tokens::META
                                })
                                .rgba()
                            })
                            .number_of_lines(1)
                    })),
            )
            .child(when(
                move || {
                    layout != ControlLayout::Desktop
                        && (layout == ControlLayout::Phone || self.leading)
                        && is_selected()
                },
                move || {
                    view()
                        .absolute()
                        .left(px(tokens::space::MD))
                        .right(px(tokens::space::MD))
                        .bottom(px(2.))
                        .h(px(2.))
                        .rounded(px(1.))
                        .bg(if layout == ControlLayout::Phone {
                            tokens::ACCENT
                        } else {
                            tokens::INK
                        })
                        .pointer_events(PointerEvents::None)
                },
            ));

        if let Some(id) = item.test_id {
            tab = tab.test_id(&id);
        }
        tab
    }
}
