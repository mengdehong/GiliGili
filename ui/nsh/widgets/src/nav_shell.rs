use crate::{
    controls::{icon_hint, render_icon_button_outer, selection},
    focus::{self, focus_chrome, navigation_button, shows_focus},
    icons,
    tokens::{self, ControlContext, ControlLayout, ControlStyle},
};
use nsh_core::{TouchEvent, TouchPhase, prelude::*};

#[derive(Clone, Copy, PartialEq)]
pub struct RailLayout {
    pub style: ControlStyle,
    pub scale: f32,
    pub width: f32,
    pub collapsed: f32,
    pub expanded: f32,
    pub preview: bool,
    pub height: f32,
    pub reveal: f32,
    pub button: f32,
    pub gap: f32,
    pub inset: f32,
    pub bottom_height: f32,
    pub padding: [f32; 4],
    pub safe_left: f32,
    pub safe_bottom: f32,
}

impl ControlContext for RailLayout {
    fn controls(self) -> ControlStyle {
        self.style
    }
}

impl RailLayout {
    fn is_phone(self) -> bool {
        self.style.layout == ControlLayout::Phone
    }
    fn is_tv(self) -> bool {
        self.style.layout == ControlLayout::Tv
    }
    fn is_tablet(self) -> bool {
        self.style.layout == ControlLayout::Desktop
    }
}

pub fn badge_text(count: u64, compact: bool) -> String {
    let max = if compact { 9 } else { 99 };
    if count > max {
        format!("{max}+")
    } else {
        count.to_string()
    }
}

#[derive(Clone, PartialEq)]
pub struct RailProfile {
    pub name: String,
    pub avatar: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Reselect {
    Open,
    Top,
    Refresh,
    Loading,
}

#[derive(Clone, Copy)]
pub enum RailBadge {
    Notifications(Memo<u64>),
    Updates(Signal<u64>),
}

impl RailBadge {
    pub fn get(self) -> u64 {
        match self {
            Self::Notifications(total) => total.get(),
            Self::Updates(count) => count.get(),
        }
    }
}

fn notification_badge(
    phone: bool,
    scale: f32,
    count: RailBadge,
    sidebar_reveal: Option<Memo<f32>>,
) -> impl IntoElement {
    when(
        move || count.get() > 0,
        move || {
            let badge = view()
                .test_id("rail-unread")
                .absolute()
                .pointer_events(PointerEvents::None);
            if phone {
                return match count {
                    RailBadge::Notifications(_) => badge
                        .top(px(4.))
                        .right(px(4.))
                        .size(px(8. * scale))
                        .rounded(px(5.))
                        .bg(tokens::status::DANGER),
                    RailBadge::Updates(total) => {
                        let height = px(12. * scale);
                        badge
                            .top_0()
                            .when(sidebar_reveal.is_none(), |v| v.left(px(28.)))
                            .when(sidebar_reveal.is_some(), |v| v.right_0())
                            .h(height)
                            .min_w(height)
                            .px(px(2. * scale))
                            .rounded_full()
                            .bg(|| tokens::ACCENT.rgba().opacity(0.88))
                            .items_center()
                            .justify_center()
                            .child(
                                text(move || badge_text(total.get(), false))
                                    .text_center()
                                    .tabular_nums()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(tokens::ON_ACCENT)
                                    .text_size(px(9.5 * scale))
                                    .line_height(height)
                                    .translate_y(px(0.5 * scale))
                                    .number_of_lines(1),
                            )
                    }
                };
            }

            let compact = move || sidebar_reveal.is_some_and(|reveal| reveal.get() < 1.);
            let height = move || px(scale * if compact() { 12. } else { 16. });
            badge
                .top_0()
                .right_0()
                .min_w(height)
                .h(height)
                .px(move || px(scale * if compact() { 2. } else { 4. }))
                .rounded(px(4. * scale))
                .bg(tokens::ACCENT)
                .items_center()
                .justify_center()
                .child(
                    text(move || badge_text(count.get(), compact()))
                        .text_color(tokens::ON_ACCENT)
                        .text_size(move || px(scale * if compact() { 9. } else { 11. }))
                        .line_height(height)
                        .number_of_lines(1),
                )
        },
    )
}

#[derive(Clone, Copy)]
pub struct RailItem<T> {
    pub value: T,
    pub profile: Option<Memo<Option<RailProfile>>>,
    pub unread: Option<RailBadge>,
    pub reselect: Option<Memo<Reselect>>,
    pub id: &'static str,
    pub glyph: &'static str,
    pub label: &'static str,
}

pub enum RailPlacement {
    Bottom,
    Sidebar { main: usize },
}

pub fn destinations<T: Copy + 'static>(
    ctx: Memo<RailLayout>,
    surface: View,
    placement: RailPlacement,
    items: Vec<RailItem<T>>,
    active: impl Fn(T) -> bool + Copy + 'static,
    focused: impl Fn(T) -> bool + Copy + 'static,
    press: impl Fn(T) + Copy + 'static,
) -> View {
    let split = match placement {
        RailPlacement::Bottom => 0,
        RailPlacement::Sidebar { main } => main.min(items.len()),
    };
    let horizontal = matches!(placement, RailPlacement::Bottom);
    if horizontal {
        return view()
            .test_id("bottom-nav")
            .bg(tokens::CHROME)
            .flex_none()
            .w_full()
            .border_t_1()
            .border_color(tokens::hairline)
            .pb(move || px(ctx.get().padding[2]))
            .pl(move || px(ctx.get().padding[3] + tokens::space::XS))
            .pr(move || px(ctx.get().padding[1] + tokens::space::XS))
            .child(
                view()
                    .flex_row()
                    .w_full()
                    .h(move || px(ctx.get().bottom_height))
                    .items_center()
                    .justify_center()
                    .gap(px(tokens::space::XS))
                    .children(items.into_iter().map(move |item| {
                        let RailItem {
                            value,
                            profile,
                            unread,
                            glyph,
                            id,
                            label,
                            ..
                        } = item;
                        let focused = move || focused(value);
                        let active = move || active(value);
                        let tint = move || {
                            (if active() {
                                tokens::ACCENT
                            } else {
                                tokens::MUTED
                            })
                            .rgba()
                        };
                        let badge = unread.map(|count| {
                            notification_badge(true, ctx.get_untracked().scale, count, None)
                        });
                        let motion = icons::IconMotion::new();
                        let mark = move || dynamic(move || motion.icon(glyph, 23., active(), tint));
                        let visual = match profile {
                            Some(profile) => {
                                let avatar = computed(move || profile.get().and_then(|p| p.avatar));
                                when(
                                    move || avatar.with(Option::is_some),
                                    move || {
                                        view()
                                            .test_id("bottom-nav-avatar")
                                            .relative()
                                            .size(px(24.))
                                            .rounded_full()
                                            .items_center()
                                            .justify_center()
                                            .child(crate::UserCard::reactive_avatar(
                                                move || avatar.get(),
                                                || 22.,
                                            ))
                                            .child(
                                                view()
                                                    .absolute()
                                                    .inset_0()
                                                    .rounded_full()
                                                    .pointer_events(PointerEvents::None)
                                                    .border(px(1.5))
                                                    .border_color(move || {
                                                        if active() {
                                                            tokens::ACCENT.rgba()
                                                        } else {
                                                            tokens::transparent()
                                                        }
                                                    }),
                                            )
                                    },
                                )
                                .otherwise(mark)
                                .into_element()
                            }
                            None => mark(),
                        };
                        let icon_slot = view()
                            .w(px(36.))
                            .h(px(24.))
                            .flex_none()
                            .items_center()
                            .justify_center()
                            .relative()
                            .child(visual)
                            .child(badge);
                        let button = view()
                            .relative()
                            .test_id(id)
                            .flex_1()
                            .h(move || px(ctx.get().bottom_height - 8.))
                            .role(AccessibilityRole::Button)
                            .label(label)
                            .accessibility_state(move || selection(active()))
                            .on_press(move || {
                                if !active() {
                                    motion.activate();
                                }
                                press(value)
                            });
                        let content = view()
                            .min_w(px(tokens::MIN_TOUCH_TARGET))
                            .p(px(2.))
                            .gap(px(2.))
                            .child(icon_slot)
                            .child(
                                text(label)
                                    .text_size(px(11.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(tint)
                                    .number_of_lines(1),
                            );
                        focus::compact_target(button, content, ctx, focused)
                            .child(when(active, || {
                                focus::tab_indicator().test_id("bottom-nav-indicator")
                            }))
                    })),
            );
    }

    let policy = ctx.get_untracked();
    let desktop = !policy.is_phone();
    let scale = policy.scale.max(0.25);
    let values: Vec<_> = items.iter().map(|item| item.value).collect();
    let preview = computed(move || {
        let p = ctx.get();
        if p.is_tv() && p.preview && values.iter().copied().any(focused) {
            let width = p.expanded;
            (width.min(p.style.safe_width) - p.width).max(0.)
        } else {
            0.
        }
    });
    let mut browse_items = items;
    let utility_items = browse_items.split_off(split);
    let has_groups = !browse_items.is_empty() && !utility_items.is_empty();
    let count = (browse_items.len() + utility_items.len()) as f32;
    let gaps = browse_items.len().saturating_sub(1) + utility_items.len().saturating_sub(1);
    let measured = signal(policy.height);
    let reveal = computed(move || {
        if preview.get() > 0. {
            1.
        } else {
            ctx.get().reveal
        }
    });
    let padding = move || {
        ctx.get().inset * if policy.is_tv() { 1. } else { 2. }
            + if has_groups { 2. * 10. } else { 0. }
    };
    let ideal = move || padding() + ctx.get().gap * gaps as f32;
    let button = computed(move || {
        if policy.is_phone() {
            return tokens::MIN_TOUCH_TARGET;
        }
        ((measured.get() - 2. - ideal() * 0.25) / count.max(1.))
            .floor()
            .clamp(
                (if policy.is_tv() { 40.0_f32 } else { 36. }).min(ctx.get().button * scale),
                ctx.get().button * scale,
            )
    });
    let item_width = move || {
        let p = ctx.get();
        if desktop {
            p.width + preview.get() - (policy.collapsed - 40. * scale)
        } else {
            button.get()
        }
    };
    let spacing = computed(move || {
        let room = measured.get() - button.get() * count - 1.;
        (room / ideal()).clamp(0.25, scale)
    });
    let utility_count = utility_items.len() as f32;
    let pinned = computed(move || {
        let tools =
            button.get() * utility_count + (utility_count - 1.) * ctx.get().gap * spacing.get();
        has_groups && measured.get() >= tools + padding() * spacing.get() + 1. + button.get()
    });
    let render_item = move |RailItem {
                                value,
                                profile,
                                unread,
                                reselect,
                                glyph,
                                id,
                                label,
                            }: RailItem<T>| {
        let focused = move || focused(value);
        let active = move || active(value);
        let action = move || reselect.map_or(Reselect::Open, |state| state.get());
        let hint = move || {
            if let Some(count) = unread.map(|count| count.get()).filter(|n| *n > 0) {
                return format!("{label} · {count} 条未读");
            }
            profile
                .and_then(|p| p.get())
                .map_or_else(|| label.to_string(), |p| format!("{label} · {}", p.name))
        };
        let tooltip = move || match action() {
            Reselect::Top => "单击回到顶部，双击刷新".to_owned(),
            Reselect::Refresh => "双击刷新".to_owned(),
            Reselect::Loading => "正在刷新".to_owned(),
            Reselect::Open => hint(),
        };
        let motion = icons::IconMotion::new();
        let size = 20. * scale;
        let glyph = move || {
            destination_icon(motion, glyph, size, desktop, move || {
                active() || (!policy.is_tv() && shows_focus(ctx.get(), focused()))
            })
            .into_element()
        };
        let hovered = signal(false);
        let visual = match profile {
            None if reselect.is_some() => dynamic(move || {
                if hovered.get() && action() == Reselect::Top {
                    motion.draw(&icons::glyph::BACK_TOP, size, false, || {
                        tokens::ACCENT.rgba()
                    })
                } else {
                    glyph()
                }
            })
            .into_element(),
            Some(profile) => {
                let avatar = computed(move || profile.get().and_then(|p| p.avatar));
                when(
                    move || avatar.with(Option::is_some),
                    move || crate::UserCard::reactive_avatar(move || avatar.get(), move || size),
                )
                .otherwise(glyph)
                .into_element()
            }
            None => glyph(),
        };
        let base = view()
            .test_id(id)
            .element_ref(&focus::reveal_focused(ctx, focused))
            .h(move || px(button.get()))
            .w(move || px(item_width()))
            .when(policy.is_tablet(), |row| {
                row.hit_slop(move || {
                    let gap = ctx.get().gap * spacing.get();
                    let extra = px((tokens::MIN_TOUCH_TARGET - button.get()).clamp(0., gap) * 0.5);
                    EdgeInsets {
                        top: extra,
                        bottom: extra,
                        ..EdgeInsets::default()
                    }
                })
            })
            .flex_row()
            .gap(px(tokens::space::SM))
            .flex_none()
            .items_center()
            .when(desktop, |row| {
                row.overflow_hidden().pl(px(
                    (40. * scale - size) / 2. - focus::focus_border_width(policy)
                ))
            })
            .when(!desktop, |row| row.justify_center())
            .role(AccessibilityRole::Button)
            .label(hint)
            .tooltip(icon_hint(tooltip))
            .when(!policy.is_tv(), |row| {
                row.on_mouse_enter(move |_: &MouseEvent| {
                    hovered.set(true);
                    motion.hover(!active() || action() == Reselect::Top);
                })
                .on_mouse_leave(move |_: &MouseEvent| {
                    hovered.set(false);
                    motion.hover(false);
                })
            })
            .accessibility_state(move || selection(shows_focus(ctx.get(), focused()) || active()))
            .on_press(move || {
                if !policy.is_tv() && !active() {
                    motion.activate();
                }
                press(value);
            })
            .child(visual);
        let base = base.child(
            unread.map(|count| notification_badge(policy.is_phone(), scale, count, Some(reveal))),
        );
        let base = base.child(destination_label(
            label,
            if policy.is_tablet() {
                13.
            } else {
                policy.style.typography.label
            },
            reveal,
            active,
        ));
        if desktop {
            navigation_button(base, ctx, focused, active)
                .rounded(move || px((tokens::radius::SM - 2. * reveal.get()) * scale))
        } else {
            focus_chrome(base, ctx, focused, active, tokens::radius::SM)
        }
    };

    surface
        .test_id("side-rail")
        .flex_none()
        .flex_col()
        .when(policy.is_tv(), |rail| {
            rail.mr(move || px(-preview.get()))
                .z_index(move || if preview.get() > 0. { 1 } else { 0 })
        })
        .when(policy.is_tablet(), |rail| rail.z_index(1))
        .when(!desktop, |rail| {
            rail.border_r_1().border_color(tokens::hairline)
        })
        .when(desktop, |rail| {
            rail.child(
                view()
                    .absolute()
                    .right_0()
                    .top_0()
                    .bottom_0()
                    .w(px(1.))
                    .bg(tokens::BORDER)
                    .pointer_events(PointerEvents::None),
            )
        })
        .pl(move || px(ctx.get().safe_left))
        .pt(move || {
            px(if policy.is_phone() {
                ctx.get().padding[0]
            } else {
                0.
            })
        })
        .mb(move || {
            px(if policy.is_tablet() {
                ctx.get().safe_bottom
            } else {
                0.
            })
        })
        .pb(move || {
            px(if policy.is_tablet() {
                0.
            } else {
                ctx.get().padding[2]
            })
        })
        .child(
            view()
                .flex_1()
                .min_h_0()
                .w(move || {
                    let p = ctx.get();
                    px(p.width + preview.get() + p.padding[3]
                        - p.safe_left
                        - if desktop { 0. } else { 1. })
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
                            .gap(move || px(ctx.get().gap * spacing.get()))
                            .children(items.iter().copied().map(render_item))
                    };
                    let main = group(&browse_items);
                    let tools = group(&utility_items);
                    let separator = has_groups.then(|| {
                        view()
                            .flex_none()
                            .items_center()
                            .py(move || px(10. * spacing.get()))
                            .child(view().w(move || px(item_width())).h(px(1.)).bg(move || {
                                if desktop {
                                    tokens::BORDER.rgba()
                                } else {
                                    tokens::hairline()
                                }
                            }))
                    });
                    let stack = view()
                        .w_full()
                        .flex_col()
                        .pt(move || px(ctx.get().inset * spacing.get()))
                        .pb(move || {
                            px(if policy.is_tv() {
                                0.
                            } else {
                                ctx.get().inset * spacing.get()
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

pub fn workspace_body(sidebar: impl IntoElement, content: impl IntoElement) -> View {
    view()
        .flex_row()
        .flex_1()
        .min_h_0()
        .child(sidebar)
        .child(view().flex_1().min_w_0().min_h_0().child(content))
}

pub fn actions() -> View {
    view()
        .flex_row()
        .flex_none()
        .items_center()
        .gap(px(tokens::space::XS))
}

#[allow(clippy::too_many_arguments)]
pub fn toolbar_action(
    height: impl Fn() -> f32 + Copy + 'static,
    ctx: Memo<impl ControlContext>,
    glyph: &'static str,
    label: &'static str,
    focused: impl Fn() -> bool + Copy + 'static,
    active: impl Fn() -> bool + Copy + 'static,
    enabled: impl Fn() -> bool + Copy + 'static,
    press: impl Fn() + 'static,
) -> View {
    let phone = ctx.get_untracked().controls().layout == ControlLayout::Phone;
    render_icon_button_outer(
        ctx,
        glyph,
        label,
        move |style| {
            if phone {
                style.scale.button.min(height())
            } else {
                40.
            }
        },
        move |style| if phone { style.scale.icon } else { 20. },
        focused,
        active,
        enabled,
        press,
    )
}

pub enum Resize {
    Cancel,
    Reset,
    Drag { start: f32, delta: f32, end: bool },
}

fn vertical_rail_segments(total: usize) -> (usize, usize, usize) {
    let grip = if total < 5 {
        1
    } else {
        (total / 8).clamp(3, 5).min(total)
    };
    let top = total.saturating_sub(grip) / 2;
    let bottom = total.saturating_sub(grip + top);
    (top, grip, bottom)
}

fn repeat_vertical(glyph: &str, count: usize) -> String {
    let mut out = String::with_capacity(count * (glyph.len() + 1));
    for i in 0..count {
        if i > 0 {
            out.push('\n');
        }
        out.push_str(glyph);
    }
    out
}

fn terminal_resize_rail(rows: Signal<usize>, dragging: impl Fn() -> bool + Copy + 'static) -> View {
    let cell = nsh_core::element::cell_size().unwrap_or(Size::new(px(8.), px(16.)));
    let line_color = move || {
        if dragging() {
            tokens::ACCENT.rgba()
        } else {
            tokens::MUTED.rgba()
        }
    };
    let grip_color = move || {
        if dragging() {
            tokens::ACCENT.rgba()
        } else {
            tokens::INK.rgba()
        }
    };
    view()
        .test_id("resize-grip")
        .w(cell.width)
        .flex_col()
        .pointer_events(PointerEvents::None)
        .child(dynamic(move || {
            let total = rows.get();
            if total < 3 {
                return None;
            }
            let (top, grip, bottom) = vertical_rail_segments(total);
            Some(
                view()
                    .w(cell.width)
                    .flex_col()
                    .children((top > 0).then(|| {
                        text(repeat_vertical("│", top))
                            .w(cell.width)
                            .text_color(line_color)
                    }))
                    .child(
                        text(repeat_vertical("┃", grip))
                            .w(cell.width)
                            .text_color(grip_color),
                    )
                    .children((bottom > 0).then(|| {
                        text(repeat_vertical("│", bottom))
                            .w(cell.width)
                            .text_color(line_color)
                    })),
            )
        }))
}

pub fn width_handle(
    handle: View,
    touch: impl Fn() + Copy + 'static,
    width: impl Fn() -> f32 + 'static,
    change: impl Fn(Resize) + Copy + 'static,
) -> View {
    let drag = signal(None::<(u32, f32, f32)>);
    let active = signal(false);
    let hover = signal(false);
    let rows = signal(0usize);
    let is_terminal = try_os().is_some() && idiom() == nsh_core::platform::Idiom::Terminal;
    let tap = stored(None::<f64>);
    let cancel = move || {
        drag.set(None);
        tap.replace(None);
        if active.get_untracked() {
            active.set(false);
            change(Resize::Cancel);
        }
    };
    cleanup(cancel);
    effect(move || {
        let _ = window();
        let _ = lifecycle();
        cancel();
    });
    handle
        .overflow_hidden()
        .items_center()
        .justify_center()
        .when(is_terminal, |v| {
            v.on_layout(move |bounds: &Bounds<Points>| {
                let cell_h = nsh_core::element::cell_size()
                    .map_or(16., |c| c.height.0)
                    .max(1.);
                let next = (bounds.size.height.0 / cell_h).round().max(0.) as usize;
                if rows.get_untracked() != next {
                    rows.set(next);
                }
            })
        })
        .on_mouse_enter(move |_: &MouseEvent| hover.set(true))
        .on_mouse_leave(move |_: &MouseEvent| hover.set(false))
        .on_touch(move |event: &TouchEvent| {
            let [point] = event.points.as_slice() else {
                cancel();
                return;
            };
            let x = point.page.x.0;
            match event.phase {
                TouchPhase::Start => {
                    touch();
                    drag.set(Some((point.id, x, width())));
                }
                TouchPhase::Cancel => cancel(),
                TouchPhase::Move | TouchPhase::End => {
                    let Some((id, origin, start)) = drag.get_untracked() else {
                        return;
                    };
                    if id != point.id {
                        cancel();
                        return;
                    }
                    let delta = x - origin;
                    let end = event.phase == TouchPhase::End;
                    if delta.abs() < 3. && !active.get_untracked() {
                        if end {
                            drag.set(None);
                            if tap
                                .replace(Some(event.timestamp))
                                .is_some_and(|t| (0.0..=350.).contains(&(event.timestamp - t)))
                            {
                                tap.replace(None);
                                change(Resize::Reset);
                            }
                        }
                        return;
                    }
                    tap.replace(None);
                    active.set(true);
                    change(Resize::Drag { start, delta, end });
                    if end {
                        cancel();
                    }
                }
            }
        })
        .child(when(
            move || (drag.get().is_some() || hover.get()) && (!is_terminal || rows.get() >= 3),
            move || {
                if is_terminal {
                    terminal_resize_rail(rows, move || drag.get().is_some())
                } else {
                    view()
                        .test_id("resize-grip")
                        .w(px(3.))
                        .h(px(42.))
                        .rounded_full()
                        .pointer_events(PointerEvents::None)
                        .bg(tokens::ACCENT)
                }
            },
        ))
}

fn destination_icon(
    motion: icons::IconMotion,
    glyph: &'static str,
    size: f32,
    sidebar: bool,
    active: impl Fn() -> bool + Copy + 'static,
) -> impl IntoElement {
    motion.icon(glyph, size, sidebar, move || {
        (if active() {
            tokens::ACCENT
        } else if sidebar {
            tokens::INK
        } else {
            tokens::MUTED
        })
        .rgba()
    })
}

fn destination_label(
    label: &'static str,
    size: f32,
    reveal: Memo<f32>,
    active: impl Fn() -> bool + Copy + 'static,
) -> impl IntoElement {
    when(
        move || reveal.get() > 0.,
        move || {
            text(label)
                .flex_none()
                .opacity(move || reveal.get())
                .text_size(px(size))
                .number_of_lines(1)
                .text_color(move || {
                    (if active() {
                        tokens::ACCENT
                    } else {
                        tokens::INK
                    })
                    .rgba()
                })
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use nsh_core::{ApproxTextEngine, Core, EventKind, EventPayload, MountItem, element::Root};

    fn bar(placement: RailPlacement, reveal: f32) -> View {
        let selected = signal(0);
        let layout = computed(move || RailLayout {
            style: ControlStyle::default(),
            scale: 1.,
            width: if reveal > 0. { 180. } else { 56. },
            collapsed: 56.,
            expanded: 180.,
            preview: false,
            height: 600.,
            reveal,
            button: 40.,
            gap: 12.,
            inset: 16.,
            bottom_height: 56.,
            padding: [0.; 4],
            safe_left: 0.,
            safe_bottom: 0.,
        });
        let items = ["首页", "消息"]
            .into_iter()
            .enumerate()
            .map(|(i, label)| RailItem {
                value: i,
                label,
                id: label,
                profile: None,
                reselect: None,
                glyph: icons::HOME,
                unread: (i == 1).then(|| RailBadge::Notifications(computed(|| 108))),
            })
            .collect();
        destinations(
            layout,
            view(),
            placement,
            items,
            move |i| selected.get() == i,
            |_| false,
            move |i| selected.set(i),
        )
    }

    #[component]
    fn Navigation() -> impl IntoElement {
        view()
            .size_full()
            .child(bar(RailPlacement::Sidebar { main: 1 }, 0.))
            .child(bar(RailPlacement::Sidebar { main: 1 }, 1.))
            .child(bar(RailPlacement::Bottom, 0.))
    }

    #[test]
    fn rail_sidebar_and_bottom_tabs_switch_selection_and_bound_unread_counts()
    -> Result<(), &'static str> {
        let mut core = Core::new(
            ApproxTextEngine,
            Size {
                width: px(500.),
                height: px(900.),
            },
        );
        core.mount_root(&Root::of::<Navigation>());
        let batch = core.commit().ok_or("initial navigation")?;
        let mut targets = vec![];
        for item in &batch.items {
            if let MountItem::ViewProps { id, props } = item
                && props.test_id.as_deref() == Some("消息")
            {
                assert!(!props.accessibility.state.selected);
                targets.push(*id);
            }
        }
        assert_eq!(targets.len(), 3);
        for label in ["9+", "99+"] {
            assert!(
                batch
                    .items
                    .iter()
                    .any(|item| matches!(item,MountItem::Text{text,..} if text.text==label))
            );
        }
        for target in targets {
            core.component_event(target, EventKind::Press, &EventPayload::None);
            let next = core.commit().ok_or("missing selection")?;
            assert!(next.items.iter().any(|item|matches!(item,MountItem::ViewProps{id,props} if *id==target && props.accessibility.state.selected)));
        }
        Ok(())
    }

    #[test]
    fn vertical_rail_segments_center_the_grip_across_heights() {
        for total in [3, 4, 10, 24, 36, 60] {
            let (top, grip, bottom) = vertical_rail_segments(total);
            assert_eq!(top + grip + bottom, total);
            assert!((1..=5).contains(&grip));
            assert!(top.abs_diff(bottom) <= 1);
        }
    }
}
