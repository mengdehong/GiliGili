use crate::{
    controls::selection,
    focus::{focus_chrome, reveal_focused},
    tokens::{self, ControlContext, ControlLayout, ControlStyle},
};
use nsh_core::prelude::*;

pub fn field_height(style: ControlStyle) -> f32 {
    match style.layout {
        ControlLayout::Phone => 36.,
        ControlLayout::Desktop => 38.,
        ControlLayout::Tv => 44.,
    }
}

fn base_input(
    ctx: Memo<impl ControlContext>,
    placeholder: &'static str,
    limit: u32,
) -> nsh_core::element::Input {
    nsh_core::element::input()
        .min_w_0()
        .flex_1()
        .select_text_on_focus(true)
        .max_length(limit)
        .text_color(tokens::INK)
        .text_size(move || px(ctx.get().controls().typography.body))
        .placeholder(placeholder)
        .placeholder_color(move || Hsla::from(tokens::MUTED.rgba()))
        .return_key_type(ReturnKeyType::Search)
}

pub fn inline_input(
    ctx: Memo<impl ControlContext>,
    placeholder: &'static str,
    limit: u32,
) -> nsh_core::element::Input {
    base_input(ctx, placeholder, limit).h_full()
}

pub fn input(
    ctx: Memo<impl ControlContext>,
    placeholder: &'static str,
    limit: u32,
) -> nsh_core::element::Input {
    base_input(ctx, placeholder, limit)
        .h(move || px(field_height(ctx.get().controls())))
        .px(px(tokens::space::MD))
        .rounded(move || px(ctx.get().controls().radii.small))
        .bg(tokens::SEGMENT_TROUGH)
        .border(tokens::hairline_width)
        .border_color(tokens::hairline)
        .focus(|s| s.border_color(tokens::FOCUS_RING).bg(tokens::SURFACE))
        .transition_colors()
        .duration(tokens::motion::FEEDBACK_MS)
        .ease_out()
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Group {
    History,
    Hot,
    Discovery,
    Suggestions,
}
impl Group {
    fn chip(self) -> bool {
        matches!(self, Self::History | Self::Discovery)
    }
}

pub fn words(
    group: Group,
    terms: &[String],
    two_columns: bool,
    render: impl Fn(usize, String) -> View,
) -> View {
    if group == Group::Hot && two_columns && !terms.is_empty() {
        return view()
            .w_full()
            .children(terms.chunks(2).enumerate().map(|(row, pair)| {
                let base = row * 2;
                view()
                    .w_full()
                    .flex_row()
                    .gap(px(10.))
                    .child(
                        view()
                            .flex_1()
                            .min_w_0()
                            .child(render(base, pair[0].clone())),
                    )
                    .child(
                        view()
                            .flex_1()
                            .min_w_0()
                            .children(pair.get(1).map(|s| render(base + 1, s.clone()))),
                    )
            }));
    }
    view()
        .when(group.chip(), |v| v.flex_row().flex_wrap().gap(px(5.)))
        .children(terms.iter().cloned().enumerate().map(|(i, s)| render(i, s)))
}

fn chip_radius(_ctx: Memo<impl ControlContext>) -> f32 {
    tokens::radius::SM
}

pub struct Word {
    pub button: View,
    chip: bool,
}
impl Word {
    pub fn into_view(
        self,
        ctx: Memo<impl ControlContext>,
        max_width: impl IntoReactive<f32>,
        remove: Option<View>,
    ) -> View {
        let max_width = max_width.into_reactive();
        let tablet = ctx.get_untracked().controls().layout == ControlLayout::Desktop;
        view()
            .flex_row()
            .min_w_0()
            .items_center()
            .h(move || {
                let style = ctx.get().controls();
                px(match style.layout {
                    ControlLayout::Tv => 38.,
                    _ if self.chip => 36.,
                    _ => 39.,
                })
            })
            .when(self.chip, |v| {
                v.bg(tokens::HOVER)
                    .rounded(move || px(chip_radius(ctx)))
                    .max_w(move || px(max_width.get()))
                    .when(tablet, |v| v.flex_shrink(1.))
            })
            .child(
                self.button
                    .h_full()
                    .when(self.chip, |v| v.px(px(8.)).flex_shrink(1.)),
            )
            .children(remove)
    }
}
pub fn word(
    ctx: Memo<impl ControlContext>,
    group: Group,
    i: usize,
    term: String,
    focused: impl Fn() -> bool + Copy + 'static,
    press: impl Fn() + 'static,
) -> Word {
    let chip = group.chip();
    let body = view()
        .min_w_0()
        .flex_row()
        .items_center()
        .when(!chip, |v| v.flex_1())
        .element_ref(&reveal_focused(ctx, focused))
        .role(AccessibilityRole::Button)
        .label(term.clone())
        .accessibility_state(move || selection(focused()))
        .on_press(press)
        .children((group == Group::Hot).then(|| {
            text((i + 1).to_string())
                .w(px(30.))
                .text_size(px(13.))
                .text_color(if i < 3 { tokens::ACCENT } else { tokens::MUTED })
        }))
        .child(
            text(term)
                .flex_shrink(1.)
                .min_w_0()
                .number_of_lines(1)
                .text_color(if chip { tokens::MUTED } else { tokens::INK })
                .text_size(move || px(ctx.get().controls().typography.label)),
        );
    Word {
        button: focus_chrome(
            body,
            ctx,
            focused,
            || false,
            move || if chip { chip_radius(ctx) } else { 4. },
        ),
        chip,
    }
}

pub fn user(
    diameter: f32,
    body: f32,
    meta: f32,
    avatar: impl IntoElement,
    name: String,
    stats: String,
    bio: Option<String>,
) -> View {
    crate::UserCard {
        gap: 10.,
        line_gap: 3.,
        name_weight: FontWeight::MEDIUM,
        name_color: tokens::ACCENT,
        ..crate::UserCard::new(diameter, body, meta)
    }
    .identity(avatar, name, Some(text(stats)), bio.map(text), None::<View>)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResultTab<T> {
    Category(T),
    Video,
}
impl<T: Copy> ResultTab<T> {
    pub fn selected(category: T, all: T, sorted: bool) -> Self
    where
        T: PartialEq,
    {
        if category == all && sorted {
            Self::Video
        } else {
            Self::Category(category)
        }
    }

    pub const fn items([all, anime, film, live, user, article]: [T; 6]) -> [Self; 7] {
        [
            Self::Category(all),
            Self::Video,
            Self::Category(anime),
            Self::Category(film),
            Self::Category(live),
            Self::Category(user),
            Self::Category(article),
        ]
    }
    pub fn label(self, category: impl FnOnce(&T) -> &'static str) -> &'static str {
        match self {
            Self::Category(value) => category(&value),
            Self::Video => "视频",
        }
    }
    pub fn id(index: usize) -> String {
        match index {
            0 => "category-0".into(),
            1 => "category-video".into(),
            i => format!("category-{}", i - 1),
        }
    }
}

#[derive(Clone, Copy)]
pub struct PickerLayout {
    pub height: f32,
    pub bar: f32,
    pub top: f32,
    pub left: f32,
    pub right: f32,
}
pub fn picker(
    ctx: Memo<impl ControlContext>,
    layout: impl Fn() -> PickerLayout + Copy + 'static,
    rows: impl Fn() -> Option<usize> + Copy + 'static,
    tabs: bool,
    dismiss: impl Fn() + 'static,
    content: View,
) -> View {
    let large = ctx.get_untracked().controls().layout != ControlLayout::Phone;
    let gap = move || {
        if large && keyboard_height().0 == 0. && layout().height > 360. {
            layout().bar + 4.
        } else {
            10.
        }
    };
    let modal_height = move || {
        let p = ctx.get().controls();
        let size = p.scale.button;
        let available = layout().height - keyboard_height().0 - gap() - 10.;
        let wanted = match rows() {
            None => size * 2. + 84.,
            Some(count) if !tabs => size + 34. + p.sheet_row_height * count.clamp(1, 7) as f32,
            Some(count) => {
                let chrome = size * 2. + 48.;
                if count == 0 {
                    chrome + 96.
                } else {
                    let visible = (((available - chrome - 12.) / size).floor() as usize)
                        .clamp(1, 7)
                        .min(count);
                    chrome + size * visible as f32 + 12.
                }
            }
        };
        px(wanted.min(available.max(size * 2. + 32.)))
    };
    let panel = crate::sheet::modal_backdrop(
        rgb(tokens::player::SCRIM).opacity(if large { 0.22 } else { 0.66 }),
        dismiss,
    );
    let panel = if large {
        panel.items_end()
    } else {
        panel.items_center()
    };
    panel
        .pt(move || px(layout().top + gap()))
        .pl(move || px(layout().left + tokens::space::MD))
        .pr(move || px(layout().right + tokens::space::MD))
        .child(
            content
                .w_full()
                .max_w(move || {
                    px(if !large {
                        760.
                    } else if ctx.get().controls().layout == ControlLayout::Tv {
                        560.
                    } else {
                        448.
                    })
                })
                .h(modal_height)
                .map(crate::sheet::dialog_surface)
                .p(px(tokens::space::MD))
                .gap(px(tokens::space::SM))
                .overflow_hidden(),
        )
}
#[allow(clippy::too_many_arguments)]
pub fn word_list(
    ctx: Memo<impl ControlContext>,
    handle: ElementRef,
    group: impl Fn() -> Group + Copy + 'static,
    count: impl Fn() -> usize + 'static,
    row: impl Fn(Position) -> View + 'static,
    term: impl Fn(Position) -> String + Copy + 'static,
    focus: impl Fn(usize, bool) -> bool + Copy + 'static,
    activate: impl Fn(usize, bool) + Copy + 'static,
    drag: impl Fn() + 'static,
) -> impl IntoElement {
    use crate::{
        controls::icon_button,
        focus::shows_focus,
        icons::{CLOSE, HISTORY, SEARCH, icon},
    };
    let recent = move || group() == Group::History;
    list(count, move |at| {
        let term = move || term(at);
        let focused = move || focus(at.index(), false);
        let row_btn = focus_chrome(
            row(at)
                .flex_row()
                .flex_1()
                .min_w_0()
                .h_full()
                .items_center()
                .gap(px(tokens::space::MD))
                .px(px(tokens::space::MD))
                .role(AccessibilityRole::Button)
                .accessibility_state(move || selection(shows_focus(ctx.get(), focused())))
                .label(term)
                .on_press(move || {
                    activate(at.index(), false);
                })
                .child(
                    when(
                        move || group() == Group::Hot,
                        move || {
                            text(move || format!("{:02}", at.index() + 1))
                                .text_size(move || px(ctx.get().controls().typography.label))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(move || {
                                    (if at.index() < 3 {
                                        tokens::ACCENT
                                    } else {
                                        tokens::MUTED
                                    })
                                    .rgba()
                                })
                                .number_of_lines(1)
                        },
                    )
                    .otherwise(move || {
                        when(recent, || icon(HISTORY, 19., || tokens::MUTED.rgba()))
                            .otherwise(|| icon(SEARCH, 19., || tokens::MUTED.rgba()))
                    }),
                )
                .child(
                    text(term)
                        .flex_1()
                        .min_w_0()
                        .text_size(move || px(ctx.get().controls().typography.body))
                        .text_color(tokens::INK)
                        .number_of_lines(1),
                ),
            ctx,
            focused,
            || false,
            tokens::radius::MD,
        );
        view()
            .flex_row()
            .items_center()
            .gap(px(tokens::space::XS))
            .h(move || px(ctx.get().controls().scale.button))
            .child(row_btn)
            .child(when(recent, move || {
                icon_button(
                    ctx,
                    CLOSE,
                    "移除搜索记录",
                    move || focus(at.index(), true),
                    || false,
                    move || {
                        activate(at.index(), true);
                    },
                )
            }))
    })
    .test_id("search-words")
    .keyboard_taps(KeyboardTaps::Handled)
    .element_ref(&handle)
    .flex_1()
    .content_padding_y(px(tokens::space::XS))
    .estimated_item_size(move || px(ctx.get().controls().scale.button))
    .on_scroll_drag_start(move |_: &Point<Points>| drag())
}
