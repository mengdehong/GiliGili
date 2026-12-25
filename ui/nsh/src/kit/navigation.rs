use super::{
    InputContext,
    controls::icon_button_base,
    focus::{focus_chrome, shows_focus},
    style::{icon, selection},
};
use crate::{
    policy::UiContext,
    tokens::{self, ControlScale},
};
use nsh_core::{element::ImageSrc, prelude::*};
use ui_model::design;

fn navigation_surface(ctx: Memo<UiContext>, vertical: bool) -> View {
    let base = view().bg(tokens::CHROME);
    if ctx.get_untracked().is_phone() {
        return base;
    }
    let colors = computed(|| {
        if crate::theme::local::backdrop().is_some() {
            return [rgb(0).opacity(0.); 2];
        }
        let fill = tokens::CHROME.rgba();
        let [light, tint, shade] = design::mica_opacities(dark(), 1.);
        [
            fill.blend(rgb(0xffffff).opacity(light)),
            fill.blend(tokens::ACCENT.rgba().opacity(tint))
                .blend(rgb(0).opacity(shade)),
        ]
    });
    let surface = if vertical {
        base.bg_linear_to_b()
    } else {
        base.bg_linear_to_r()
    };
    surface
        .bg(tokens::CHROME)
        .gradient_from(move || colors.get()[0])
        .gradient_to(move || colors.get()[1])
        .child(navigation_grain())
}

fn navigation_grain() -> View {
    use design::{GRAIN_EDGE, GRAIN_OPACITY};
    static TILE: std::sync::OnceLock<ImageSrc> = std::sync::OnceLock::new();
    let tile = TILE.get_or_init(|| {
        let mut next = design::grain_pixels();
        let bytes = (0..GRAIN_EDGE * GRAIN_EDGE)
            .flat_map(|_| {
                let gray = next();
                [gray, gray, gray, (255. * GRAIN_OPACITY).round() as u8]
            })
            .collect::<Vec<_>>();
        ImageSrc::rgba(GRAIN_EDGE, GRAIN_EDGE, bytes)
    });
    let size = signal((0., 0.));
    let grid = computed(move || {
        let edge = GRAIN_EDGE as f32 / pixel_ratio().max(1.);
        let (w, h) = size.get();
        (edge, (w / edge).ceil() as usize, (h / edge).ceil() as usize)
    });
    view()
        .absolute()
        .inset_0()
        .overflow_hidden()
        .pointer_events(PointerEvents::None)
        .accessibility_elements_hidden(true)
        .on_layout(move |b: &Bounds<Points>| size.set((b.size.width.0, b.size.height.0)))
        .child(dynamic(move || {
            let (edge, cols, rows) = grid.get();
            (0..rows)
                .map(|_| {
                    view()
                        .flex_none()
                        .flex_row()
                        .children((0..cols).map(|_| image(tile.clone()).size(px(edge)).flex_none()))
                })
                .collect::<Vec<_>>()
        }))
}

pub(super) fn navigation_button(
    base: View,
    ctx: Memo<UiContext>,
    focused: impl Fn() -> bool + Copy + 'static,
    selected: impl Fn() -> bool + Copy + 'static,
) -> View {
    super::focus::focus_ring_only(base, ctx, focused, tokens::radius::SM)
        .bg(move || {
            if selected() {
                tokens::SELECTION.rgba()
            } else if shows_focus(ctx.get(), focused()) {
                tokens::FOCUS_SURFACE.rgba()
            } else {
                tokens::transparent()
            }
        })
        .hover(|s| {
            s.bg(move || {
                if selected() {
                    tokens::SELECTION.rgba()
                } else {
                    tokens::HOVER.rgba()
                }
            })
        })
        .active(|s| s.bg(tokens::PRESSED))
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

fn notification_badge(
    ctx: Memo<UiContext>,
    count: Memo<u64>,
    reveal: Memo<f32>,
) -> impl IntoElement {
    when(
        move || count.get() > 0,
        move || {
            let badge = view()
                .test_id("rail-unread")
                .absolute()
                .pointer_events(PointerEvents::None);
            let policy = ctx.get_untracked();
            if policy.is_phone() {
                return badge
                    .top(px(4.))
                    .right(px(4.))
                    .size(px(8. * policy.rail_scale()))
                    .rounded(px(5.))
                    .bg(tokens::status::DANGER);
            }
            let scale = policy.rail_scale();
            let compact = move || reveal.get() < 1.;
            let height = move || px(scale * if compact() { 12. } else { 16. });
            badge
                .top_0()
                .right_0()
                .min_w(height)
                .h(height)
                .px(move || px(if compact() { 2. } else { 4. }))
                .rounded(px(4.))
                .bg(tokens::ACCENT)
                .items_center()
                .justify_center()
                .child(
                    text(move || {
                        let max = if compact() { 9 } else { 99 };
                        if count.get() > max {
                            format!("{max}+")
                        } else {
                            count.get().to_string()
                        }
                    })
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
    pub unread: Option<Memo<u64>>,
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
            .bg(tokens::CHROME)
            .flex_none()
            .w_full()
            .border_t_1()
            .border_color(tokens::hairline)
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
                            (if active() {
                                tokens::ACCENT
                            } else {
                                tokens::MUTED
                            })
                            .rgba()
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
    let desktop = !policy.is_phone();
    let scale = policy.rail_scale();
    let values: Vec<_> = items.iter().map(|item| item.value).collect();
    let preview = computed(move || {
        let p = ctx.get();
        if p.is_tv() && !p.shows_rail_labels() && values.iter().copied().any(focused) {
            let width = f32::from(mobile_client::preferences::SidebarWidths::RAIL_DEFAULT) * scale;
            (width.min(p.content_width()) - p.rail_width()).max(0.)
        } else {
            0.
        }
    });
    let mut browse_items = items;
    let utility_items = browse_items.split_off(split);
    let has_groups = !browse_items.is_empty() && !utility_items.is_empty();
    let count = (browse_items.len() + utility_items.len()) as f32;
    let gaps = browse_items.len().saturating_sub(1) + utility_items.len().saturating_sub(1);
    let measured = signal(policy.content_height() - policy.top_bar_height());
    let metrics = computed(move || design::sidebar_metrics(ctx.get().rail_label_reveal()));
    let reveal = computed(move || {
        if preview.get() > 0. {
            1.
        } else {
            ctx.get().rail_label_reveal()
        }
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
    let item_width = move || {
        let p = ctx.get();
        if desktop {
            p.rail_width() + preview.get()
                - (policy.metrics().rail_width - design::RAIL_BUTTON * scale)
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
            button.get() * utility_count + (utility_count - 1.) * metrics.get().gap * spacing.get();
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
        let size = design::RAIL_ICON * scale;
        let glyph = move || {
            let source = if desktop {
                ImageSrc::svg_markup(&design::sidebar_icon(glyph))
            } else {
                ImageSrc::svg_markup(glyph)
            };
            svg(source)
                .size(px(size))
                .flex_none()
                .text_color(move || {
                    (if active() || (!policy.is_tv() && shows_focus(ctx.get(), focused())) {
                        tokens::ACCENT
                    } else if desktop {
                        tokens::INK
                    } else {
                        tokens::MUTED
                    })
                    .rgba()
                })
                .into_element()
        };
        let hovered = signal(false);
        let visual = match profile {
            None if reselect.is_some() => dynamic(move || {
                if hovered.get() && action() == Reselect::Top {
                    icon(tokens::icons::MOVE_UP, size, || tokens::ACCENT.rgba()).into_element()
                } else {
                    glyph()
                }
            })
            .into_element(),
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
            .w(move || px(item_width()))
            .flex_row()
            .gap(px(design::SMALL_GAP))
            .flex_none()
            .items_center()
            .when(desktop, |row| {
                row.overflow_hidden()
                    .pl(px((design::RAIL_BUTTON * scale - size) / 2.
                        - super::focus::focus_border_width(policy)))
            })
            .when(!desktop, |row| row.justify_center())
            .role(AccessibilityRole::Button)
            .label(hint)
            .tooltip(super::controls::icon_hint(tooltip))
            .when(reselect.is_some(), |row| {
                row.on_mouse_enter(move |_: &MouseEvent| hovered.set(true))
                    .on_mouse_leave(move |_: &MouseEvent| hovered.set(false))
            })
            .accessibility_state(move || selection(shows_focus(ctx.get(), focused()) || active()))
            .on_press(move || {
                input.note_touch();
                press(value);
            })
            .child(visual);
        let base = base.child(unread.map(|count| notification_badge(ctx, count, reveal)));
        let base = base.child(when(
            move || reveal.get() > 0.,
            move || {
                text(label)
                    .when(desktop, |label| {
                        label.flex_none().opacity(move || reveal.get())
                    })
                    .text_size(px(if policy.is_tablet() {
                        design::TAB_FONT
                    } else {
                        tokens::TypeScale::for_distance(policy.distance).label
                    }))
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
        ));
        if desktop {
            navigation_button(base, ctx, focused, active)
                .rounded(move || px((design::TAB_RADIUS - 2. * reveal.get()) * scale))
        } else {
            focus_chrome(base, ctx, focused, active, tokens::radius::SM)
        }
    };

    navigation_surface(ctx, true)
        .test_id("side-rail")
        .flex_none()
        .flex_col()
        .when(policy.is_tv(), |rail| {
            rail.mr(move || px(-preview.get()))
                .z_index(move || if preview.get() > 0. { 1 } else { 0 })
        })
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
                    px(p.rail_width() + preview.get() + p.overscan_padding().left
                        - p.safe_area.left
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
    let leading = actions().child(leading).child(
        ctx.get_untracked()
            .is_tablet()
            .then(|| history_button(ctx, true, || false, || false, || {})),
    );
    toolbar_at(ctx, || true, leading, center, trailing)
}

fn toolbar_inset(ctx: UiContext) -> f32 {
    if ctx.content_width() < 560. { 2. } else { 8. }
}

fn toolbar_surface(ctx: Memo<UiContext>) -> View {
    navigation_surface(ctx, false)
        .w_full()
        .flex_none()
        .pt(move || px(ctx.get().overscan_padding().top))
        .pl(move || px(ctx.get().overscan_padding().left + toolbar_inset(ctx.get())))
        .pr(move || px(ctx.get().overscan_padding().right + toolbar_inset(ctx.get())))
        .border_b_1()
        .border_color(tokens::BORDER)
}

pub fn toolbar_at(
    ctx: Memo<UiContext>,
    align_content: impl Fn() -> bool + Copy + 'static,
    leading: impl IntoElement,
    center: impl IntoElement,
    trailing: impl IntoElement,
) -> View {
    let tablet = ctx.get_untracked().is_tablet();
    let left = signal(0.);
    let right = signal(0.);
    let shift = computed(move || {
        let p = ctx.get();
        let align = tablet || align_content();
        let offset = if align && !tablet { p.rail_width() } else { 0. };
        let minimum = if !p.is_phone() && align {
            320. * p.rail_scale() + 2. * toolbar_inset(p)
        } else {
            460.
        };
        let room = (p.content_width() - left.get() - right.get() - minimum).max(0.);
        (offset + right.get() - left.get()).clamp(-room, room)
    });
    toolbar_surface(ctx).child(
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
                    .pl(move || px(shift.get().max(0.)))
                    .pr(move || px((-shift.get()).max(0.)))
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
    let button = icon_button_base(ctx, glyph, label, size, focused, active, enabled, press);
    let focused = move || enabled() && focused();
    if !policy.is_phone() {
        navigation_button(button, ctx, focused, active)
    } else {
        focus_chrome(button, ctx, focused, active, tokens::radius::MD).size(move || {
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
                    .border_color(tokens::hairline)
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
                    .text_color(if active {
                        tokens::ACCENT
                    } else {
                        tokens::MUTED
                    })
                    .font_weight(if active {
                        tokens::TITLE_WEIGHT
                    } else {
                        FontWeight::NORMAL
                    }),
            );
        focus_chrome(base, ctx, focused, move || active, tokens::radius::SM)
    }

    pub fn divider(self) -> View {
        view().h(px(16.)).w(px(1.)).mx(px(5.)).bg(tokens::BORDER)
    }
}
