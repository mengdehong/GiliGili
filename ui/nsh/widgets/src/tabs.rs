//! Sleek underlined horizontal scrollable tab strip with full labels (zero truncation)
//! and automatic scroll-into-view on active or keyboard/remote focus changes.

use crate::{
    controls::{Control, hold_feedback, selection},
    focus::{focus_border_width, navigation_button},
    tokens::{self, ControlContext, ControlLayout, ControlStyle},
};
use nsh_core::{TouchEvent, prelude::*};
use std::rc::Rc;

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
    pub tooltip: Option<SharedString>,
}

impl TabItem {
    pub fn new(label: impl Into<SharedString>) -> Self {
        Self {
            test_id: None,
            label: label.into(),
            badge: None,
            tooltip: None,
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

    pub fn with_tooltip(mut self, tooltip: impl Into<SharedString>) -> Self {
        self.tooltip = Some(tooltip.into());
        self
    }
}

struct TabSelection {
    selected: Reactive<Option<usize>>,
    focused: Reactive<Option<usize>>,
}

type TabTouch = Stored<Box<dyn Fn(usize, &TouchEvent)>>;

#[derive(Clone, Copy)]
pub struct ScrollableTabs {
    items: Stored<Vec<ElementRef>>,
    touch: Option<TabTouch>,
    leading: bool,
    tinted: bool,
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
            tinted: false,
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

    pub fn tinted(mut self) -> Self {
        self.tinted = true;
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
        let focused = move || {
            if ctx.get().controls().focus_visible {
                focused()
            } else {
                None
            }
        };
        let selection = stored(Rc::new(TabSelection {
            selected: selected.into_reactive(),
            focused: focused.into_reactive(),
        }));
        self.view_inner(ctx, items.into_reactive(), selection, Rc::new(on_select))
    }

    fn view_inner(
        self,
        ctx: Memo<impl ControlContext>,
        items: Reactive<Vec<TabItem>>,
        selection: Stored<Rc<TabSelection>>,
        on_select: Rc<dyn Fn(usize)>,
    ) -> View {
        let selected = move || selection.get().selected.get();
        let focused = move || selection.get().focused.get();
        let target = move || focused().or_else(selected).unwrap_or_default();
        effect(move || {
            self.scroll_to(
                target(),
                ctx.get().controls().layout != ControlLayout::Tv && !reduce_motion(),
            )
        });
        let width = signal(0.);
        let layout = ctx.get_untracked().controls().layout;
        let cell = nsh_core::element::cell_size();
        let gap = cell.map_or_else(
            || {
                px(match layout {
                    ControlLayout::Phone => tokens::space::XS,
                    ControlLayout::Desktop => 3.,
                    ControlLayout::Tv => 4.,
                })
            },
            |cell| cell.width,
        );
        let inset = if self.leading || cell.is_some() {
            0.
        } else {
            tokens::space::XS
        };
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
                        .px(px(inset))
                        .child(dynamic(move || {
                            let tabs = items.get();
                            let on_select = on_select.clone();
                            let sliding = layout == ControlLayout::Desktop;
                            let count = tabs.len().max(1) as f32;
                            let badge_width = tabs
                                .iter()
                                .filter_map(|t| t.badge.as_deref())
                                .map(|badge| {
                                    let size = ctx.get_untracked().controls().typography.badge;
                                    tokens::space::XS
                                        + measure_text(&format!("400 {size}px sans-serif"), badge).0
                                })
                                .sum::<f32>();
                            let strip_width = cell.map(|_| {
                                let labels: f32 = tabs
                                    .iter()
                                    .map(|tab| measure_text("14px sans-serif", &tab.label).0)
                                    .sum();
                                labels + badge_width + (count - 1.) * gap.0
                            });
                            let fitting =
                                move || self.touch.is_some() && ctx.get().tabs().fit_touch_tabs;
                            let show_badges =
                                move || !fitting() || width.get() >= count * 36. + badge_width;
                            let padding = move || {
                                if let Some(minimum) = strip_width {
                                    return px(
                                        ((width.get() - minimum) / (2. * count)).clamp(0., 10.)
                                    );
                                }
                                if !fitting() {
                                    return px(10.);
                                }
                                let reserved = if show_badges() { badge_width } else { 0. };
                                px((((width.get() - reserved) / count - 34.) / 2.).clamp(1., 10.))
                            };
                            self.items
                                .replace((0..tabs.len()).map(|_| element_ref()).collect());
                            view()
                                .flex_row()
                                .items_center()
                                .gap(gap)
                                .when(sliding && !self.leading, |row| {
                                    let target = move || {
                                        selected().and_then(|index| {
                                            self.items.with(|refs| refs.get(index).copied())
                                        })
                                    };
                                    row.py(px(3.)).child(
                                        view()
                                            .absolute()
                                            .pointer_events(PointerEvents::None)
                                            .follow(target)
                                            .follow_transition(tokens::motion::follow_selection)
                                            .top(px(3.))
                                            .bottom(px(3.))
                                            .rounded(move || px(ctx.get().controls().radii.small))
                                            .bg(tokens::SELECTION),
                                    )
                                })
                                .children(tabs.into_iter().enumerate().map(move |(index, item)| {
                                    self.render_tab(
                                        ctx,
                                        index,
                                        item,
                                        selection,
                                        on_select.clone(),
                                        show_badges,
                                        padding,
                                    )
                                    .when(self.touch.is_some() || cell.is_some(), |tab| {
                                        tab.px(padding)
                                    })
                                }))
                                .when(
                                    !self.tinted
                                        && ((sliding && self.leading)
                                            || layout == ControlLayout::Phone),
                                    |row| {
                                        let target = move || {
                                            selected().and_then(|index| {
                                                self.items.with(|refs| refs.get(index).copied())
                                            })
                                        };
                                        row.child(
                                            view()
                                                .absolute()
                                                .pointer_events(PointerEvents::None)
                                                .follow(target)
                                                .follow_transition(tokens::motion::follow_selection)
                                                .mx(px(tokens::space::MD))
                                                .bottom(px(if layout == ControlLayout::Phone {
                                                    2.
                                                } else {
                                                    0.
                                                }))
                                                .h(px(2.))
                                                .rounded(px(1.))
                                                .bg(tokens::ACCENT),
                                        )
                                    },
                                )
                        })),
                ),
            )
    }

    #[allow(clippy::too_many_arguments)]
    fn render_tab(
        self,
        ctx: Memo<impl ControlContext>,
        index: usize,
        item: TabItem,
        state: Stored<Rc<TabSelection>>,
        on_select: Rc<dyn Fn(usize)>,
        show_badges: impl Fn() -> bool + 'static,
        padding: impl Fn() -> Points + Copy + 'static,
    ) -> View {
        let selected = move || state.get().selected.get();
        let focused = move || state.get().focused.get();
        let policy = ctx.get_untracked();
        let layout = policy.controls().layout;
        let cell = nsh_core::element::cell_size();
        let terminal = cell.is_some();
        let is_selected = move || selected() == Some(index);
        let is_focused = move || focused() == Some(index);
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
            .hit_slop(move || {
                crate::controls::touch_insets(ctx.get(), ctx.get().tabs().height, Some(0.))
            })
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
                    .when(!terminal, |tab| {
                        tab.border(move || px(focus_border_width(ctx.get())))
                    })
                    .border_color(move || {
                        if is_focused() {
                            tokens::FOCUS_RING.rgba()
                        } else {
                            tokens::transparent()
                        }
                    })
                    .bg(move || {
                        if terminal && is_focused() {
                            tokens::ACCENT_FILL.rgba()
                        } else if is_focused() {
                            tokens::FOCUS_SURFACE.rgba()
                        } else if self.tinted && is_selected() {
                            tokens::active_fill_rgba()
                        } else {
                            tokens::transparent()
                        }
                    })
                    .hover(move |s| {
                        s.bg(move || {
                            if layout == ControlLayout::Desktop && !self.leading {
                                if is_selected() {
                                    tokens::transparent()
                                } else {
                                    tokens::HOVER.rgba()
                                }
                            } else {
                                tokens::HOVER.rgba().opacity(0.65)
                            }
                        })
                    })
                    .active(|s| s.bg(tokens::PRESSED))
                    .map(crate::focus::feedback)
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
            .when_some(cell, |tab, cell| {
                tab.child(when(
                    move || is_focused() && padding().0 >= cell.width.0,
                    || {
                        view()
                            .absolute()
                            .left_0()
                            .top_0()
                            .bottom_0()
                            .justify_center()
                            .pointer_events(PointerEvents::None)
                            .child(
                                text("›")
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(tokens::ON_ACCENT),
                            )
                    },
                ))
            })
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .when(!self.tinted, |row| row.gap(px(tokens::space::XS)))
                    .child(dynamic(move || {
                        let focused_tab = terminal && is_focused();
                        let weight = if focused_tab {
                            FontWeight::BOLD
                        } else if is_selected() {
                            ctx.get().tabs().selected_weight
                        } else {
                            FontWeight::NORMAL
                        };
                        text(label_text.clone())
                            .text_size(move || px(ctx.get().tabs().font))
                            .text_color(move || {
                                (if terminal && is_focused() {
                                    tokens::ON_ACCENT
                                } else if is_selected() {
                                    tokens::ACCENT
                                } else if self.tinted || is_focused() {
                                    tokens::INK
                                } else {
                                    tokens::MUTED
                                })
                                .rgba()
                            })
                            .when(focused_tab, |label| label.underline())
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
                        when(show_badges, move || {
                            text(badge.clone())
                                .text_size(move || px(ctx.get().controls().typography.badge))
                                .text_color(move || {
                                    (if terminal && is_focused() {
                                        tokens::ON_ACCENT
                                    } else if is_selected() {
                                        tokens::MUTED
                                    } else {
                                        tokens::META
                                    })
                                    .rgba()
                                })
                                .number_of_lines(1)
                        })
                    })),
            )
            .child(when(
                move || {
                    !self.tinted && layout == ControlLayout::Tv && self.leading && is_selected()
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

        if let Some(tip) = item.tooltip {
            tab = tab.tooltip(crate::controls::icon_hint(tip));
        }
        if let Some(id) = item.test_id {
            tab = tab.test_id(&id);
        }
        tab
    }
}

type LongPress = (&'static str, Rc<dyn Fn()>);

#[derive(Clone)]
pub struct TopTabItem {
    pub label: Reactive<SharedString>,
    pub test_id: Option<SharedString>,
    unread: Option<Memo<bool>>,
    long_press: Option<LongPress>,
}

impl TopTabItem {
    pub fn new(label: impl IntoReactive<SharedString>) -> Self {
        Self {
            label: label.into_reactive(),
            test_id: None,
            unread: None,
            long_press: None,
        }
    }

    pub fn with_test_id(mut self, id: impl Into<SharedString>) -> Self {
        self.test_id = Some(id.into());
        self
    }

    pub fn with_unread(mut self, unread: Memo<bool>) -> Self {
        self.unread = Some(unread);
        self
    }

    pub fn with_long_press(mut self, hint: &'static str, action: impl Fn() + 'static) -> Self {
        self.long_press = Some((hint, Rc::new(action)));
        self
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct TopTabs {
    position: Option<AnimatedNode>,
}

impl TopTabs {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn position(mut self, position: impl Animated) -> Self {
        self.position = Some(position.animated_node());
        self
    }

    pub fn view<S: Into<Option<usize>>>(
        self,
        ctx: Memo<impl ControlContext>,
        items: Vec<TopTabItem>,
        selected: impl Fn() -> S + Copy + 'static,
        focused: impl Fn(usize) -> bool + Copy + 'static,
        on_select: impl Fn(usize) + Copy + 'static,
    ) -> View {
        let selected: Reactive<Option<usize>> = (move || selected().into()).into_reactive();
        let count = items.len();
        let stride = signal(0.);
        let slot_width = animated_value(0.);
        let position = match self.position {
            Some(external) => external,
            None => {
                let index = animated_value(0.);
                let previous = stored(None);
                let active_index = selected.clone();
                effect(move || {
                    let current = active_index.get();
                    let last = previous.replace(current);
                    let Some(current) = current else { return };
                    let target = current as f32;
                    if !reduce_motion()
                        && !crate::is_terminal()
                        && last.is_some_and(|i| i != current)
                        && stride.get_untracked() > 0.
                    {
                        let _ = index.timing(
                            target,
                            tokens::motion::TOP_TAB_MS,
                            tokens::motion::DECELERATE,
                        );
                    } else {
                        index.set(target);
                    }
                });
                index.animated_node()
            }
        };
        let offset = position.mul(&slot_width);

        let indicator = (count > 0).then(|| {
            let selected_indicator = selected.clone();
            view()
                .absolute()
                .inset_0()
                .pointer_events(PointerEvents::None)
                .on_layout(move |bounds: &Bounds<Points>| {
                    let width = bounds.size.width.0 / count as f32;
                    if stride.get_untracked() != width {
                        slot_width.set(width);
                        stride.set(width);
                    }
                })
                .child(
                    view()
                        .h_full()
                        .w(relative(1. / count as f32))
                        .items_center()
                        .justify_end()
                        .bind_translate_x(&offset)
                        .opacity(move || {
                            if selected_indicator.get().is_some() && stride.get() > 0. {
                                1_f32
                            } else {
                                0_f32
                            }
                        })
                        .child(
                            view()
                                .w(px(22.))
                                .h(px(2.5))
                                .mb(px(6.))
                                .rounded_full()
                                .bg(tokens::ACCENT),
                        ),
                )
        });

        view()
            .relative()
            .flex_row()
            .items_center()
            .w_full()
            .h_full()
            .child(indicator)
            .children(items.into_iter().enumerate().map(move |(index, item)| {
                let selected_item = selected.clone();
                let state = Control::new(
                    ctx,
                    move || focused(index),
                    move || selected_item.get() == Some(index),
                    || true,
                );
                let press = state.press(move || on_select(index));
                let mut tab = view()
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex_row()
                    .items_center()
                    .justify_center()
                    .px(px(4.))
                    .rounded(move || px(ctx.get().controls().radii.small))
                    .border(state.bind(move |s| {
                        px(if s.ring() {
                            focus_border_width(s.style())
                        } else {
                            0.
                        })
                    }))
                    .border_color(state.bind(|s| {
                        if s.ring() {
                            tokens::FOCUS_RING.rgba()
                        } else {
                            tokens::transparent()
                        }
                    }))
                    .active(|s| s.opacity(0.72))
                    .role(AccessibilityRole::Tab)
                    .label(item.label.clone())
                    .accessibility_state(state.bind(|s| selection(s.active() || s.ring())))
                    .on_press(press)
                    .child(dynamic(state.bind(move |s| {
                        let active = s.active();
                        let ring = s.ring();
                        text(item.label.clone())
                            .text_size(px(15.))
                            .font_weight(if active {
                                FontWeight::SEMIBOLD
                            } else {
                                FontWeight::NORMAL
                            })
                            .number_of_lines(1)
                            .text_color(move || {
                                (if active || ring {
                                    tokens::INK
                                } else {
                                    tokens::MUTED
                                })
                                .rgba()
                            })
                    })));
                if let Some(unread) = item.unread {
                    tab = tab.child(when(unread, || {
                        view()
                            .absolute()
                            .left(relative(0.5))
                            .ml(px(14.))
                            .top(relative(0.25))
                            .size(px(5.))
                            .rounded_full()
                            .bg(tokens::ACCENT)
                            .pointer_events(PointerEvents::None)
                    }));
                }
                if let Some((hint, action)) = item.long_press {
                    tab = hold_feedback(tab.hint(hint), &state, action);
                }
                if let Some(id) = item.test_id {
                    tab = tab.test_id(&id);
                }
                tab
            }))
    }
}
