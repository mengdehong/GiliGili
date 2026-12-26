use super::{InputContext, focus::focus_chrome, style::selection};
use crate::{
    policy::UiContext,
    tokens::{self, ControlContext},
};
pub use nav_shell::{
    RailItem, RailPlacement, RailProfile, Reselect, actions, workspace, workspace_body,
};
use nsh_core::{element::ImageSrc, prelude::*};
use ui_model::design;
use ui_nsh_widgets::nav_shell::{self, RailLayout};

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
    let layout = computed(move || {
        let p = ctx.get();
        let padding = p.overscan_padding();
        let reveal = p.rail_label_reveal();
        let metrics = design::sidebar_metrics(reveal);
        RailLayout {
            style: p.controls(),
            scale: p.rail_scale(),
            width: p.rail_width(),
            collapsed: p.metrics().rail_width,
            expanded: f32::from(mobile_client::preferences::SidebarWidths::RAIL_DEFAULT)
                * p.rail_scale(),
            preview: !p.shows_rail_labels(),
            height: p.content_height() - p.top_bar_height(),
            reveal,
            button: metrics.button,
            gap: metrics.gap,
            inset: metrics.inset,
            bottom_height: p.bottom_nav_height(),
            padding: [padding.top, padding.right, padding.bottom, padding.left],
            safe_left: p.safe_area.left,
            safe_bottom: p.safe_area.bottom,
        }
    });
    let surface = match placement {
        RailPlacement::Sidebar { .. } => navigation_surface(ctx, true),
        RailPlacement::Bottom => view(),
    };
    let items = items
        .into_iter()
        .map(|mut item| {
            item.profile = item.profile.map(|profile| {
                computed(move || {
                    profile.get().map(|mut p| {
                        p.avatar = p
                            .avatar
                            .and_then(|url| mobile_client::rich::thumbnail(&url, 96));
                        p
                    })
                })
            });
            item
        })
        .collect();
    nav_shell::destinations(
        layout,
        surface,
        placement,
        items,
        active,
        focused,
        move |value| {
            input.note_touch();
            press(value)
        },
    )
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

pub fn toolbar_button(
    ctx: Memo<UiContext>,
    glyph: &'static str,
    label: &'static str,
    focused: impl Fn() -> bool + Copy + 'static,
    active: impl Fn() -> bool + Copy + 'static,
    press: impl Fn() + 'static,
) -> View {
    nav_shell::toolbar_action(
        move || ctx.get().top_bar_height(),
        ctx,
        glyph,
        label,
        focused,
        active,
        || true,
        press,
    )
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
    nav_shell::toolbar_action(
        move || ctx.get().top_bar_height(),
        ctx,
        glyph,
        label,
        focused,
        || false,
        enabled,
        press,
    )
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
        self.with_actions(inset, items, None)
    }

    pub fn with_actions(
        self,
        inset: impl Fn() -> f32 + Copy + 'static,
        items: impl IntoElement + 'static,
        actions: Option<View>,
    ) -> View {
        let ctx = self.input.ui_ctx;
        let scroll = scroll()
            .horizontal()
            .scrollbar(false)
            .on_layout(move |b: &Bounds<Points>| self.width.set(b.size.width.0))
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .min_w(move || px(self.width.get()))
                    .gap(move || px(if ctx.get().is_tv() { 4. } else { 2. }))
                    .child(items),
            );
        let row = view()
            .border_b_1()
            .border_color(tokens::hairline)
            .h(move || px(if ctx.get().is_tv() { 54. } else { 47. }));
        let row = if let Some(actions) = actions {
            row.flex_row()
                .items_center()
                .child(scroll.flex_1().min_w_0())
                .child(actions.flex_none())
        } else {
            row.justify_center().child(scroll.w_full())
        };
        view()
            .flex_none()
            .min_w_0()
            .pl(move || px(inset()))
            .pr(move || px(inset() + ctx.get().overscan_padding().right))
            .child(row)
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
                    .animated(ctx.get_untracked().is_tablet() && !reduce_motion()),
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
