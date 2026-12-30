use super::*;

#[derive(Clone)]
pub struct FilterItem {
    pub label: Reactive<SharedString>,
    pub accessible_label: Option<SharedString>,
    pub test_id: Option<SharedString>,
}

impl FilterItem {
    pub fn new(label: impl IntoReactive<SharedString>) -> Self {
        Self {
            label: label.into_reactive(),
            accessible_label: None,
            test_id: None,
        }
    }

    pub fn with_test_id(mut self, id: impl Into<SharedString>) -> Self {
        self.test_id = Some(id.into());
        self
    }

    pub fn with_accessible_label(mut self, label: impl Into<SharedString>) -> Self {
        self.accessible_label = Some(label.into());
        self
    }
}

#[derive(Clone, Copy, Debug)]
pub struct FilterStrip {
    role: AccessibilityRole,
    padding_x: f32,
    inline: bool,
}

impl Default for FilterStrip {
    fn default() -> Self {
        Self::new()
    }
}

impl FilterStrip {
    pub fn new() -> Self {
        Self {
            role: AccessibilityRole::Tab,
            padding_x: 0.,
            inline: false,
        }
    }

    pub fn role(mut self, role: AccessibilityRole) -> Self {
        self.role = role;
        self
    }

    pub fn padding_x(mut self, padding_x: f32) -> Self {
        self.padding_x = padding_x;
        self
    }

    pub fn inline(mut self, inline: bool) -> Self {
        self.inline = inline;
        self
    }

    pub fn chip(
        ctx: Memo<impl ControlContext>,
        item: FilterItem,
        role: AccessibilityRole,
        selected: impl Fn() -> bool + Copy + 'static,
        focused: impl Fn() -> bool + Copy + 'static,
        on_press: impl Fn() + 'static,
    ) -> View {
        let state = Control::new(ctx, focused, selected, || true);
        Self::chip_inner(ctx, item, role, &state, false, on_press.into_listener())
    }

    fn chip_inner(
        ctx: Memo<impl ControlContext>,
        item: FilterItem,
        role: AccessibilityRole,
        state: &Control,
        inline: bool,
        on_press: Listener<PressEvent>,
    ) -> View {
        let target = element_ref();
        let reveal = move || {
            target.reveal(
                RevealOptions::default()
                    .horizontal(ScrollAlignment::Nearest)
                    .vertical(ScrollAlignment::Nearest)
                    .animated(
                        ctx.get_untracked().controls().layout == ControlLayout::Desktop
                            && !reduce_motion(),
                    ),
            )
        };
        effect(state.bind(move |s| {
            if s.ring() {
                reveal();
            }
        }));
        let a11y_label = item.accessible_label.clone();
        let label_for_a11y = item.label.clone();

        let visual = view()
            .flex_row()
            .items_center()
            .justify_center()
            .h(move || {
                px(match ctx.get().controls().layout {
                    ControlLayout::Tv => 38.,
                    ControlLayout::Desktop => 28.,
                    ControlLayout::Phone => 30.,
                })
            })
            .px(move || {
                px(match ctx.get().controls().layout {
                    ControlLayout::Desktop => 8.,
                    _ => 10.,
                })
            })
            .rounded(px(tokens::radius::SM))
            .border(move || px(focus_border_width(ctx.get())))
            .border_color(state.bind(move |s| {
                if s.ring() {
                    tokens::FOCUS_RING.rgba()
                } else {
                    tokens::transparent()
                }
            }))
            .bg(state.bind(move |s| {
                if s.ring() && !s.active() {
                    tokens::FOCUS_SURFACE.rgba()
                } else if s.active() {
                    tokens::active_fill_rgba()
                } else {
                    tokens::transparent()
                }
            }))
            .group_hover(|v| {
                v.bg(state.bind(|s| {
                    if s.active() {
                        tokens::active_fill_rgba()
                    } else {
                        tokens::HOVER.rgba()
                    }
                }))
            })
            .group_active(|s| s.bg(tokens::PRESSED))
            .map(crate::focus::feedback)
            .child(dynamic(state.bind(move |s| {
                let style = ctx.get().controls();
                let active = s.active();
                let focused_now = s.ring();
                text(item.label.clone())
                    .number_of_lines(1)
                    .text_size(px(if style.layout == ControlLayout::Tv {
                        style.typography.label
                    } else {
                        tokens::TypeScale::HANDHELD.label
                    }))
                    .font_weight(if active {
                        FontWeight::MEDIUM
                    } else {
                        FontWeight::NORMAL
                    })
                    .text_color(move || {
                        (if active {
                            tokens::ACCENT
                        } else if focused_now {
                            tokens::INK
                        } else {
                            tokens::MUTED
                        })
                        .rgba()
                    })
            })));
        let highlighted = state.bind(|s| s.active() || s.ring());
        let chip_height = move || match ctx.get().controls().layout {
            ControlLayout::Tv => 38.,
            ControlLayout::Desktop => 28.,
            ControlLayout::Phone => 30.,
        };
        let mut wrapper = view()
            .element_ref(&target)
            .flex_none()
            .justify_center()
            .items_center()
            .h(move || {
                px(if inline {
                    chip_height()
                } else {
                    match ctx.get().controls().layout {
                        ControlLayout::Tv => 46.,
                        ControlLayout::Desktop | ControlLayout::Phone => tokens::MIN_TOUCH_TARGET,
                    }
                })
            })
            .when(inline, |v| {
                v.hit_slop(move || touch_insets(ctx.get(), chip_height(), Some(0.)))
            })
            .role(role)
            .label(move || a11y_label.clone().unwrap_or_else(|| label_for_a11y.get()))
            .accessibility_state(state.bind(|s| selection(s.active() || s.ring())))
            .on_layout(move |_: &Bounds<Points>| {
                if highlighted() {
                    reveal();
                }
            })
            .group()
            .on_press(on_press)
            .child(visual.pointer_events(PointerEvents::None));
        if let Some(id) = item.test_id {
            wrapper = wrapper.test_id(&id);
        }
        wrapper
    }

    pub fn view<S: Into<Option<usize>>>(
        self,
        ctx: Memo<impl ControlContext>,
        items: impl Fn() -> Vec<FilterItem> + Copy + 'static,
        selected: impl Fn() -> S + Copy + 'static,
        focused: impl Fn(usize) -> bool + Copy + 'static,
        on_select: impl Fn(usize) + Copy + 'static,
    ) -> View {
        let selected = move || selected().into();
        let role = self.role;
        let padding_x = self.padding_x;
        let inline = self.inline;
        let row = move || {
            dynamic(move || {
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(tokens::space::XS))
                    .when(padding_x > 0., |v| v.px(px(padding_x)))
                    .children(items().into_iter().enumerate().map(move |(index, item)| {
                        let state = Control::new(
                            ctx,
                            move || focused(index),
                            move || selected() == Some(index),
                            || true,
                        );
                        Self::chip_inner(
                            ctx,
                            item,
                            role,
                            &state,
                            inline,
                            (move || on_select(index)).into_listener(),
                        )
                    }))
            })
        };
        if inline {
            return view().flex_none().child(row());
        }
        view()
            .w_full()
            .min_w_0()
            .child(scroll().horizontal().scrollbar(false).w_full().child(row()))
    }
}
