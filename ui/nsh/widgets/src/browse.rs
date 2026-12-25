use crate::{
    MediaRail, VideoCard,
    controls::{self, ButtonVariant},
    focus::focus_chrome,
    icons::{self, icon},
    tokens::{self, ControlContext, ControlLayout},
};
use nsh_core::prelude::*;

pub fn tab(
    ctx: Memo<impl ControlContext>,
    id: &str,
    label: impl Into<SharedString>,
    active: bool,
    focused: impl Fn() -> bool + Copy + 'static,
    press: impl Fn() + 'static,
) -> View {
    tab_with_indicator(ctx, id, label, active, false, focused, press)
}

pub fn tab_with_indicator(
    ctx: Memo<impl ControlContext>,
    id: &str,
    label: impl Into<SharedString>,
    active: bool,
    underline: bool,
    focused: impl Fn() -> bool + Copy + 'static,
    press: impl Fn() + 'static,
) -> View {
    let label = label.into();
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
        .accessibility_state(move || controls::selection(active))
        .px(move || {
            px(if underline {
                10.
            } else if ctx.get().controls().layout == ControlLayout::Tv {
                9.
            } else {
                6.
            })
        })
        .h(move || px(ctx.get().tabs().height))
        .on_layout(move |_: &Bounds<Points>| {
            if active || focused() {
                reveal();
            }
        })
        .on_press(press)
        .child(
            text(label)
                .number_of_lines(1)
                .text_size(move || px(ctx.get().controls().typography.label))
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
    focus_chrome(
        base,
        ctx,
        focused,
        move || active && !underline,
        tokens::radius::SM,
    )
    .child((underline && active).then(|| {
        view()
            .absolute()
            .bottom_0()
            .left_0()
            .right_0()
            .h(px(2.))
            .bg(tokens::ACCENT)
            .pointer_events(PointerEvents::None)
    }))
}

#[derive(Clone, PartialEq, Eq)]
pub struct Filter {
    pub label: String,
    pub selected: bool,
    pub sort: bool,
}

impl Filter {
    pub fn new(label: impl Into<String>, selected: bool, sort: bool) -> Self {
        Self {
            label: label.into(),
            selected,
            sort,
        }
    }
    pub fn view(
        &self,
        ctx: Memo<impl ControlContext>,
        focused: impl Fn() -> bool + Copy + 'static,
        press: impl Fn() + 'static,
    ) -> View {
        let selected = self.selected;
        controls::button(
            ctx,
            None,
            self.label.clone(),
            if self.sort {
                ButtonVariant::Ghost
            } else {
                ButtonVariant::Subtle
            },
            focused,
            move || selected,
            || true,
            press,
        )
        .px(px(6.))
        .gap(px(4.))
        .child(icon(icons::CHEVRON_DOWN, 13., || tokens::MUTED.rgba()))
    }
}

pub fn adjacent_week(index: usize, len: usize, newer: bool) -> Option<usize> {
    if index >= len {
        return None;
    }
    if newer {
        index.checked_sub(1)
    } else {
        index.checked_add(1).filter(|next| *next < len)
    }
}

pub fn week_step(
    ctx: Memo<impl ControlContext>,
    newer: bool,
    enabled: bool,
    focused: impl Fn() -> bool + Copy + 'static,
    press: impl Fn() + 'static,
) -> View {
    controls::render_icon_button(
        ctx,
        if newer {
            icons::CHEVRON_RIGHT
        } else {
            icons::BACK
        },
        if newer { "下一期" } else { "上一期" },
        Some(match ctx.get_untracked().controls() {
            style if style.layout == ControlLayout::Tv => 40.,
            style if style.layout == ControlLayout::Desktop => 30. * style.typography.body / 14.,
            _ => 30.,
        }),
        focused,
        || false,
        move || enabled,
        press,
    )
    .test_id(if newer { "week-next" } else { "week-prev" })
}

pub fn heading(
    ctx: Memo<impl ControlContext>,
    title: impl Into<SharedString>,
    action: &'static str,
    focused: impl Fn() -> bool + Copy + 'static,
    press: impl Fn() + 'static,
    id: &str,
) -> View {
    MediaRail::heading(
        text(title.into())
            .text_color(tokens::INK)
            .font_weight(FontWeight::MEDIUM)
            .text_size(move || px(ctx.get().controls().typography.section))
            .number_of_lines(1),
        controls::button(
            ctx,
            None,
            action,
            ButtonVariant::Subtle,
            focused,
            || false,
            || true,
            press,
        )
        .gap(px(3.))
        .child(icon(icons::CHEVRON_RIGHT, 12., || tokens::MUTED.rgba()))
        .test_id(id),
        4.,
    )
}

pub fn skeleton(columns: usize, height: f32, gap: f32, row_gap: f32, scale: f32) -> View {
    let bar = |width, height| {
        view()
            .w(relative(width))
            .h(px(height))
            .rounded(px(4.))
            .bg(tokens::RAISED)
    };
    view().w_full().gap(px(row_gap)).children((0..2).map(|_| {
        view()
            .flex_row()
            .gap(px(gap))
            .children((0..columns).map(|_| {
                view()
                    .flex_1()
                    .min_w_0()
                    .gap(px(7. * scale))
                    .child(bar(1., height))
                    .child(bar(0.9, 14. * scale))
                    .child(bar(0.66, 14. * scale))
                    .child(bar(0.42, 12. * scale))
            }))
    }))
}

#[derive(Clone, PartialEq)]
pub struct LiveCard {
    pub title: String,
    pub streamer: Option<String>,
    pub area: Option<String>,
    pub status: Option<bool>,
    pub audience: Option<String>,
    pub scale: f32,
    pub height: f32,
    pub title_size: f32,
    pub title_line: f32,
    pub artwork_opacity: f32,
    pub text_opacity: f32,
}
impl LiveCard {
    pub fn view(&self, art: impl IntoElement) -> View {
        let scale = self.scale;
        let chip = |s: String, live: bool| {
            view()
                .absolute()
                .px(px(5. * scale))
                .py(px(2. * scale))
                .rounded(px(4. * scale))
                .flex_row()
                .items_center()
                .gap(px(4. * scale))
                .bg(rgb(0x151719).opacity(0.82))
                .child(live.then(|| {
                    view()
                        .size(px(6. * scale))
                        .rounded(px(3. * scale))
                        .bg(tokens::status::DANGER)
                }))
                .opacity(self.artwork_opacity)
                .pointer_events(PointerEvents::None)
                .child(
                    text(s)
                        .number_of_lines(1)
                        .text_color(if live {
                            tokens::status::DANGER.rgba()
                        } else {
                            rgb(0xffffff)
                        })
                        .text_size(px(11. * scale)),
                )
        };
        let cover = VideoCard::cover(art, 6. * scale)
            .w_full()
            .flex_none()
            .h(px(self.height))
            .children(self.status.map(|live| {
                chip(if live { "直播中" } else { "未开播" }.to_owned(), live)
                    .top(px(7. * scale))
                    .left(px(7. * scale))
            }))
            .children(
                self.audience
                    .clone()
                    .map(|s| chip(s, false).bottom(px(7. * scale)).right(px(7. * scale))),
            );
        let meta = view()
            .flex_row()
            .items_center()
            .gap(px(5. * scale))
            .h(px(28. * scale))
            .pr(px(24. * scale))
            .child(
                text(
                    self.streamer
                        .iter()
                        .chain(self.area.iter())
                        .map(String::as_str)
                        .filter(|s| !s.trim().is_empty())
                        .collect::<Vec<_>>()
                        .join(" · "),
                )
                .min_w_0()
                .flex_shrink(1.)
                .number_of_lines(1)
                .text_color(tokens::MUTED)
                .text_size(px(12. * scale)),
            );
        VideoCard::content(
            self.title.clone(),
            cover,
            view()
                .mt(px(6. * scale))
                .opacity(self.text_opacity)
                .child(
                    text(self.title.clone())
                        .number_of_lines(2)
                        .text_size(px(self.title_size))
                        .line_height(px(self.title_line))
                        .h(px(2. * self.title_line))
                        .text_color(tokens::INK)
                        .font_weight(FontWeight::MEDIUM),
                )
                .child(meta),
        )
    }
}

#[derive(Clone, Copy, PartialEq)]
pub struct Grid {
    pub columns: u32,
    pub estimated_height: f32,
    pub margin: f32,
    pub gap: f32,
    pub row_gap: f32,
}

pub fn grid<K: std::hash::Hash>(
    handle: ElementRef,
    layout: impl Fn() -> Grid + Copy + 'static,
    count: impl Fn() -> usize + 'static,
    key: impl Fn(usize) -> K + 'static,
    card: impl Fn(Position) -> View + 'static,
) -> nsh_core::element::List {
    let layout = computed(layout);
    list(count, card)
        .element_ref(&handle)
        .flex_1()
        .columns(move || layout.get().columns)
        .estimated_item_size(move || px(layout.get().estimated_height))
        .content_padding_x(move || px(layout.get().margin))
        .column_gap(move || px(layout.get().gap))
        .row_gap(move || px(layout.get().row_gap))
        .key_at(key)
}

pub fn popular(
    ctx: Memo<impl ControlContext>,
    titles: [&'static str; 3],
    focused: impl Fn(usize) -> bool + Copy + 'static,
    press: impl Fn(usize) + Copy + 'static,
) -> View {
    use crate::{controls::selection, focus::shows_focus};
    view()
        .test_id("popular-entries")
        .w_full()
        .flex_row()
        .gap(px(6.))
        .pb(px(6.))
        .children(
            titles
                .into_iter()
                .zip([icons::TROPHY, icons::CALENDAR, icons::FLAME])
                .enumerate()
                .map(move |(i, (title, glyph))| {
                    let focused = move || focused(i);

                    let surface = view()
                        .w_full()
                        .h(px(36.))
                        .rounded(px(8.))
                        .flex_row()
                        .items_center()
                        .justify_center()
                        .gap(px(4.))
                        .child(icon(glyph, 16., || tokens::INK.rgba()))
                        .child(
                            text(title)
                                .number_of_lines(1)
                                .text_color(tokens::INK)
                                .text_size(move || {
                                    px(if ctx.get().controls().safe_width < 350. {
                                        12.
                                    } else {
                                        13.
                                    })
                                }),
                        );
                    view()
                        .test_id(&format!("popular-entry-{i}"))
                        .flex_1()
                        .min_w_0()
                        .h(px(44.))
                        .justify_center()
                        .role(AccessibilityRole::Button)
                        .label(title)
                        .accessibility_state(move || selection(shows_focus(ctx.get(), focused())))
                        .on_press(move || {
                            press(i);
                        })
                        .child(
                            focus_chrome(surface, ctx, focused, || false, 8.)
                                .bg(move || {
                                    if shows_focus(ctx.get(), focused()) {
                                        tokens::FOCUS_SURFACE.rgba()
                                    } else {
                                        rgb(0xffffff).opacity(0.05)
                                    }
                                })
                                .pointer_events(PointerEvents::None),
                        )
                }),
        )
}

pub fn subareas<'a, K: Copy + 'a>(
    items: impl IntoIterator<Item = (K, &'a str)> + 'a,
) -> impl Iterator<Item = (Option<K>, &'a str)> {
    std::iter::once((None, "全部")).chain(items.into_iter().map(|(key, name)| (Some(key), name)))
}
