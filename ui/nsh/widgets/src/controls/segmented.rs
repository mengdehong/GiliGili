use super::*;

#[derive(Clone)]
pub struct SegmentedItem {
    pub label: Reactive<SharedString>,
    pub accessible_label: Option<SharedString>,
    pub test_id: Option<SharedString>,
    long_press: Option<(&'static str, Rc<dyn Fn()>)>,
}

impl SegmentedItem {
    pub fn new(label: impl IntoReactive<SharedString>) -> Self {
        Self {
            label: label.into_reactive(),
            accessible_label: None,
            test_id: None,
            long_press: None,
        }
    }

    pub fn with_long_press(mut self, hint: &'static str, action: impl Fn() + 'static) -> Self {
        self.long_press = Some((hint, Rc::new(action)));
        self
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

pub fn segment_thumb_layer(radius: impl IntoReactive<f32> + Copy + 'static) -> View {
    let radius = radius.into_reactive();
    view()
        .absolute()
        .inset_0()
        .pointer_events(PointerEvents::None)
        .child(dynamic(move || thumb(radius.clone()).inset_0()))
}

fn thumb(radius: Reactive<f32>) -> View {
    view()
        .absolute()
        .pointer_events(PointerEvents::None)
        .rounded(move || px(radius.get()))
        .bg(tokens::SEGMENT_THUMB)
        .border(tokens::hairline_width)
        .border_color(tokens::SEGMENT_THUMB_BORDER)
        .shadow([tokens::segment_thumb_shadow()])
}

#[derive(Clone, Copy, Debug)]
pub struct SegmentedControl {
    equal_width: bool,
    compact: bool,
    full_width: bool,
    role: AccessibilityRole,
    max_item_width: Option<f32>,
}

impl Default for SegmentedControl {
    fn default() -> Self {
        Self::new()
    }
}

impl SegmentedControl {
    pub fn new() -> Self {
        Self {
            equal_width: false,
            compact: false,
            full_width: false,
            role: AccessibilityRole::Button,
            max_item_width: None,
        }
    }

    pub fn equal_width(mut self, equal: bool) -> Self {
        self.equal_width = equal;
        self
    }

    pub fn compact(mut self, compact: bool) -> Self {
        self.compact = compact;
        self
    }

    pub fn full_width(mut self, full: bool) -> Self {
        self.full_width = full;
        self
    }

    pub fn role(mut self, role: AccessibilityRole) -> Self {
        self.role = role;
        self
    }

    pub fn max_item_width(mut self, width: f32) -> Self {
        self.max_item_width = Some(width);
        self
    }

    pub fn view<S: Into<Option<usize>>>(
        self,
        ctx: Memo<impl ControlContext>,
        items: Vec<SegmentedItem>,
        selected: impl Fn() -> S + Copy + 'static,
        focused: impl Fn(usize) -> bool + Copy + 'static,
        enabled: impl Fn() -> bool + Copy + 'static,
        on_select: impl Fn(usize) + Copy + 'static,
    ) -> View {
        let selected = move || selected().into();
        self.view_inner(ctx, items, selected.into_reactive(), &|index| {
            let state = Control::new(
                ctx,
                move || focused(index),
                move || selected() == Some(index),
                enabled,
            );
            let press = state.press(move || on_select(index));
            (state, press)
        })
    }

    fn view_inner(
        self,
        ctx: Memo<impl ControlContext>,
        items: Vec<SegmentedItem>,
        selected: Reactive<Option<usize>>,
        option: &dyn Fn(usize) -> (Control, Listener<PressEvent>),
    ) -> View {
        let compact = self.compact;
        let equal_width = self.equal_width;
        let role = self.role;
        let max_item_width = self.max_item_width;
        let targets = stored((0..items.len()).map(|_| element_ref()).collect::<Vec<_>>());
        let target = move || {
            selected
                .get()
                .and_then(|i| targets.with(|refs| refs.get(i).copied()))
        };

        let height = move || match ctx.get().controls().layout {
            ControlLayout::Tv => 42.,
            ControlLayout::Desktop if compact => 26.,
            ControlLayout::Desktop => 32.,
            ControlLayout::Phone if compact => 30.,
            ControlLayout::Phone => 34.,
        };
        let padding = move || {
            if compact && ctx.get().controls().layout != ControlLayout::Tv {
                2.
            } else {
                3.
            }
        };
        view()
            .flex_row()
            .items_center()
            .when(self.full_width, |v| v.w_full())
            .when(!self.full_width, |v| v.flex_none())
            .h(move || px(height()))
            .p(move || px(padding()))
            .hit_slop(move || touch_insets(ctx.get(), height(), Some(0.)))
            .gap(move || {
                px(if ctx.get().controls().layout == ControlLayout::Tv {
                    3.
                } else {
                    2.
                })
            })
            .rounded(move || {
                let radii = ctx.get().controls().radii;
                px(
                    if compact && ctx.get().controls().layout == ControlLayout::Desktop {
                        radii.small
                    } else {
                        radii.medium
                    },
                )
            })
            .bg(tokens::SEGMENT_TROUGH)
            .child(dynamic(move || {
                let target = target.clone();
                thumb((move || ctx.get().controls().radii.small).into_reactive())
                    .top(move || px(padding()))
                    .bottom(move || px(padding()))
                    .follow(target)
                    .follow_transition(tokens::motion::follow_selection)
            }))
            .children(items.into_iter().enumerate().map(move |(index, item)| {
                let (state, press) = option(index);
                let focused = |s: &dyn ControlState| s.enabled() && s.ring();
                let border = move |s: &dyn ControlState| {
                    if focused(s) {
                        focus_border_width(s.style())
                    } else {
                        0.
                    }
                };
                let a11y_label = item.accessible_label.clone();
                let label_for_a11y = item.label.clone();
                let mut option = view()
                    .element_ref(&targets.with(|refs| refs[index]))
                    .relative()
                    .flex_row()
                    .items_center()
                    .justify_center()
                    .h_full()
                    .when(equal_width, |v| v.flex_1().min_w_0())
                    .when(!equal_width, |v| v.flex_none())
                    .when_some(max_item_width, |v, max| v.max_w(px(max)))
                    .px(state.bind(move |s| {
                        let layout = ctx.get().controls().layout;
                        px(match layout {
                            ControlLayout::Tv => 12.,
                            _ if equal_width => 6.,
                            _ if compact => 8.,
                            _ => 10.,
                        } - border(s))
                    }))
                    .rounded(move || px(ctx.get().controls().radii.small))
                    .border(state.bind(move |s| px(border(s))))
                    .border_color(state.bind(move |s| {
                        if focused(s) {
                            tokens::FOCUS_RING.rgba()
                        } else {
                            tokens::transparent()
                        }
                    }))
                    .bg(state.bind(move |s| {
                        if focused(s) && !s.active() {
                            tokens::FOCUS_SURFACE.rgba()
                        } else {
                            tokens::transparent()
                        }
                    }))
                    .hover(|v| {
                        v.bg(state.bind(move |s| {
                            if s.active() {
                                tokens::transparent()
                            } else {
                                tokens::HOVER.rgba()
                            }
                        }))
                    })
                    .active(|s| s.bg(tokens::PRESSED))
                    .map(crate::focus::feedback)
                    .hit_slop(move || touch_insets(ctx.get(), height() - 2. * padding(), Some(1.)))
                    .role(role)
                    .label(move || a11y_label.clone().unwrap_or_else(|| label_for_a11y.get()))
                    .disabled(state.bind(|s| !s.enabled()))
                    .opacity(state.bind(|s| if s.enabled() { 1. } else { 0.45_f32 }))
                    .accessibility_state(state.bind(move |s| AccessibilityState {
                        disabled: !s.enabled(),
                        ..selection(s.active() || focused(s))
                    }))
                    .on_press(press)
                    .child(dynamic(state.bind(move |s| {
                        let style = ctx.get().controls();
                        let active = s.active();
                        let focused_now = focused(s);
                        let weight = if active {
                            if style.layout == ControlLayout::Tv {
                                FontWeight::SEMIBOLD
                            } else {
                                FontWeight::MEDIUM
                            }
                        } else {
                            FontWeight::NORMAL
                        };
                        let font_size = match style.layout {
                            ControlLayout::Tv => style.typography.label,
                            ControlLayout::Desktop if compact => 12.5,
                            _ if compact => 12.5,
                            _ => tokens::TypeScale::HANDHELD.label,
                        };
                        text(item.label.clone())
                            .text_size(px(font_size))
                            .font_weight(weight)
                            .number_of_lines(1)
                            .text_color(move || {
                                (if active || focused_now {
                                    tokens::INK
                                } else {
                                    tokens::MUTED
                                })
                                .rgba()
                            })
                    })));
                if let Some((hint, action)) = item.long_press {
                    option = hold_feedback(option.hint(hint), &state, action);
                }
                if let Some(id) = item.test_id {
                    option = option.test_id(&id);
                }
                option
            }))
    }
}

pub(crate) fn hold_feedback(option: View, state: &Control, action: Rc<dyn Fn()>) -> View {
    let hold = animated_value(0.);
    let nudge = animated_value(0.);
    let release = move || {
        if reduce_motion() {
            hold.set(0.);
        } else {
            let _ = hold.timing(0., 110., Easing::EaseOut);
        }
    };
    option
        .bind_scale(&hold.interpolate(&[0., 1.], &[1., 0.93]))
        .bind_translate_x(&nudge)
        .child(
            view()
                .absolute()
                .bottom(px(2.))
                .w(px(24.))
                .h(px(2.))
                .rounded(px(1.))
                .bg(tokens::ACCENT)
                .pointer_events(PointerEvents::None)
                .bind_opacity(&hold.interpolate(&[0.3, 1.], &[0., 1.]))
                .bind_scale(&hold),
        )
        .on_press_down(state.press(move || {
            if !reduce_motion() {
                let _ = hold.timing(1., 330., Easing::Linear);
            }
        }))
        .on_press_up(release)
        .on_long_press(state.press(move || {
            release();
            if !reduce_motion() {
                let _ = nudge.keyframes(
                    [0., -1.5, 1., -0.5, 0.].map(Keyframe::new),
                    KeyframeTiming::new(145.).easing(Easing::EaseInOut),
                );
            }
            action();
        }))
}
