use crate::{
    controls::selection,
    focus::{focus_chrome, reveal_focused},
    tokens::{self, ControlContext, ControlLayout},
};
use nsh_core::prelude::*;

pub fn input(
    ctx: Memo<impl ControlContext>,
    placeholder: &'static str,
    limit: u32,
) -> nsh_core::element::Input {
    nsh_core::element::input()
        .min_w_0()
        .flex_1()
        .h(move || px(ctx.get().controls().scale.button))
        .px(px(tokens::space::MD))
        .rounded(px(tokens::radius::MD))
        .bg(tokens::CHROME)
        .select_text_on_focus(true)
        .max_length(limit)
        .text_color(tokens::INK)
        .text_size(move || px(ctx.get().controls().typography.body))
        .placeholder(placeholder)
        .placeholder_color(Hsla::from(tokens::MUTED.rgba()))
        .return_key_type(ReturnKeyType::Search)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Group {
    History,
    Hot,
    Discovery,
    Suggestions,
}
impl Group {
    pub fn title(self) -> &'static str {
        match self {
            Self::History => "搜索历史",
            Self::Hot => "热搜",
            Self::Discovery => "搜索发现",
            Self::Suggestions => "搜索联想",
        }
    }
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
        let half = terms.len().div_ceil(2);
        return view()
            .flex_row()
            .gap(px(10.))
            .children(terms.chunks(half).enumerate().map(|(column, chunk)| {
                view().flex_1().min_w_0().children(
                    chunk
                        .iter()
                        .enumerate()
                        .map(|(i, s)| render(column * half + i, s.clone())),
                )
            }));
    }
    view()
        .when(group.chip(), |v| v.flex_row().flex_wrap().gap(px(5.)))
        .children(terms.iter().cloned().enumerate().map(|(i, s)| render(i, s)))
}

fn chip_radius(ctx: Memo<impl ControlContext>) -> f32 {
    let style = ctx.get().controls();
    if style.layout == ControlLayout::Desktop {
        style.radii.medium
    } else {
        tokens::radius::PILL
    }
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
        view()
            .flex_row()
            .min_w_0()
            .items_center()
            .h(move || {
                let style = ctx.get().controls();
                px(match style.layout {
                    ControlLayout::Tv => 38.,
                    ControlLayout::Desktop if self.chip => style.scale.pill_height,
                    _ => 32.,
                })
            })
            .when(self.chip, |v| {
                v.bg(tokens::HOVER)
                    .rounded(move || px(chip_radius(ctx)))
                    .max_w(move || px(max_width.get()))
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

#[derive(Clone, PartialEq, Eq)]
pub struct Section {
    pub group: Group,
    pub terms: Vec<String>,
    pub status: Option<String>,
}
#[derive(Clone, PartialEq, Eq)]
pub enum Pick {
    Search(String),
    Remove(String),
    Clear,
    User(u64),
}
impl Section {
    pub fn view(
        &self,
        ctx: Memo<impl ControlContext>,
        two_columns: bool,
        uid: Option<u64>,
        on_pick: impl Fn(Pick) + Copy + 'static,
    ) -> View {
        use crate::{
            controls::{ButtonVariant, button, sized_icon_button},
            icons,
        };
        let group = self.group;
        let history = group == Group::History;
        let header = crate::MediaRail::heading(
            text(group.title())
                .text_color(tokens::INK)
                .text_size(move || px(ctx.get().controls().typography.body))
                .font_weight(FontWeight::SEMIBOLD),
            view().children((history && !self.terms.is_empty()).then(|| {
                button(
                    ctx,
                    None,
                    "清空",
                    ButtonVariant::Ghost,
                    || false,
                    || false,
                    || true,
                    move || on_pick(Pick::Clear),
                )
            })),
            4.,
        );
        view()
            .w_full()
            .min_w_0()
            .gap(px(8.))
            .p(px(14.))
            .rounded(px(7.))
            .bg(tokens::SURFACE)
            .border_1()
            .border_color(tokens::hairline)
            .child(header)
            .children(
                self.status
                    .clone()
                    .map(|s| text(s).text_color(tokens::MUTED)),
            )
            .child(words(group, &self.terms, two_columns, |i, s| {
                let picked = s.clone();
                let removed = s.clone();
                let remove = history.then(|| {
                    sized_icon_button(
                        ctx,
                        icons::CLOSE,
                        "移除搜索记录",
                        28.,
                        || false,
                        || false,
                        move || on_pick(Pick::Remove(removed.clone())),
                    )
                    .label(format!("删除搜索历史 {s}"))
                });
                word(
                    ctx,
                    group,
                    i,
                    s,
                    || false,
                    move || on_pick(Pick::Search(picked.clone())),
                )
                .into_view(ctx, 290., remove)
            }))
            .children(uid.map(|uid| {
                button(
                    ctx,
                    Some(icons::PROFILE),
                    format!("UID {uid}"),
                    ButtonVariant::Subtle,
                    || false,
                    || false,
                    || true,
                    move || on_pick(Pick::User(uid)),
                )
            }))
    }
}

#[derive(Clone, PartialEq)]
pub struct ResultRow {
    pub title: String,
    pub matches: Vec<std::ops::Range<usize>>,
    pub subtitle: String,
    pub scale: f32,
}

impl ResultRow {
    pub fn heading(&self, lines: u32) -> Text {
        let mut chunks = vec![];
        let mut at = 0;
        for range in &self.matches {
            if range.start < at {
                continue;
            }
            if let (Some(before), Some(found)) = (
                self.title.get(at..range.start),
                self.title.get(range.clone()),
            ) {
                if !before.is_empty() {
                    chunks.push(text(before.to_owned()))
                }
                chunks.push(text(found.to_owned()).text_color(tokens::ACCENT));
                at = range.end;
            }
        }
        if let Some(rest) = self.title.get(at..)
            && !rest.is_empty()
        {
            chunks.push(text(rest.to_owned()));
        }
        text("")
            .children(chunks)
            .number_of_lines(lines)
            .font_weight(FontWeight::SEMIBOLD)
            .text_size(px(14. * self.scale))
            .text_color(tokens::INK)
            .min_w_0()
    }

    fn caption(&self, content: String, lines: u32) -> Text {
        text(content)
            .text_color(tokens::MUTED)
            .number_of_lines(lines)
            .text_size(px(12. * self.scale))
    }

    pub fn article(
        &self,
        cover: Option<impl IntoElement>,
        stacked: bool,
        external: bool,
        selected: bool,
    ) -> View {
        let scale = self.scale;
        let labels = view()
            .gap(px(4. * scale))
            .child(self.heading(2))
            .children((!self.subtitle.is_empty()).then(|| self.caption(self.subtitle.clone(), 1)))
            .children(external.then(|| self.caption("↗".into(), 1)));
        crate::VideoRow::new(stacked, 10. * scale, 4. * scale)
            .content(cover, labels)
            .bg(tokens::SURFACE)
            .rounded(px(7. * scale))
            .p(px(7. * scale))
            .border_1()
            .border_color(if selected {
                tokens::ACCENT
            } else {
                tokens::BORDER
            })
    }

    pub fn season(
        &self,
        art: impl IntoElement,
        kind: String,
        synopsis: Option<String>,
        combined: bool,
        width: f32,
    ) -> View {
        let scale = self.scale;
        let cover = crate::PosterCard::cover(art, 7. * scale)
            .w(px(width))
            .h(px(width * 4. / 3.))
            .flex_none();
        let badge = crate::UserCard::badge(kind, tokens::ACCENT, scale, 1.);
        let labels = view()
            .min_w_0()
            .gap(px(5. * scale))
            .child(
                view()
                    .min_w_0()
                    .items_start()
                    .gap(px(5. * scale))
                    .when(combined, |row| row.flex_row().items_center())
                    .child(badge)
                    .child(self.heading(if combined { 1 } else { 2 }).flex_shrink(1.)),
            )
            .child(self.caption(self.subtitle.clone(), 1).mr(px(22. * scale)))
            .children(
                synopsis
                    .filter(|_| combined)
                    .map(|s| self.caption(s, 2).mr(px(22. * scale))),
            );
        if combined {
            crate::VideoRow::new(false, 10. * scale, 5. * scale)
                .content(Some(cover), labels)
                .p(px(7. * scale))
        } else {
            crate::VideoCard::content(self.title.clone(), cover, labels.mt(px(7. * scale)))
        }
    }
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
                .rounded(px(if large {
                    tokens::radius::SM
                } else {
                    tokens::radius::LG
                }))
                .bg(move || {
                    tokens::POPOVER
                        .rgba()
                        .opacity(tokens::player::SHEET_OPAQUE_ALPHA)
                })
                .border_1()
                .border_color(tokens::hairline)
                .p(px(tokens::space::MD))
                .gap(px(tokens::space::SM))
                .overflow_hidden(),
        )
}
#[derive(Default, PartialEq)]
pub struct Directory {
    pub history: Option<Section>,
    pub hot: Option<Section>,
    pub discovery: Option<Section>,
    pub suggestions: Option<Section>,
    pub uid: Option<u64>,
    pub two_columns: bool,
    pub wide: bool,
}
impl Directory {
    pub fn view(
        &self,
        ctx: Memo<impl ControlContext>,
        pick: impl Fn(Pick) + Copy + 'static,
    ) -> View {
        let render = |section: &Section| section.view(ctx, self.two_columns, self.uid, pick);
        let wide = self.wide && self.hot.is_some() && self.discovery.is_some();
        view()
            .w_full()
            .gap(px(14.))
            .children(self.suggestions.as_ref().map(render))
            .children(self.history.as_ref().map(render))
            .children((self.hot.is_some() || self.discovery.is_some()).then(|| {
                view()
                    .w_full()
                    .gap(px(14.))
                    .when(wide, |row| row.flex_row().items_start())
                    .children(self.hot.as_ref().map(|h| {
                        view()
                            .min_w_0()
                            .when(wide, |v| v.flex_grow(2.).basis(px(0.)))
                            .child(render(h))
                    }))
                    .children(
                        self.discovery
                            .as_ref()
                            .map(|d| view().min_w_0().when(wide, |v| v.flex_1()).child(render(d))),
                    )
            }))
    }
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

#[derive(PartialEq)]
pub enum Feedback {
    Invalid(String),
    Failed {
        message: String,
        retry: bool,
        first_page: bool,
    },
    Paused,
    End,
    Empty,
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Recovery {
    Retry,
    Resume,
    Web,
}
impl Feedback {
    pub fn view(
        &self,
        ctx: Memo<impl ControlContext>,
        send: impl Fn(Recovery) + Copy + 'static,
    ) -> View {
        use crate::{
            controls::{ButtonVariant, button},
            status::Notice,
        };
        let action = |label: &'static str, primary, event| {
            button(
                ctx,
                None,
                label,
                if primary {
                    ButtonVariant::Primary
                } else {
                    ButtonVariant::Ghost
                },
                || false,
                || false,
                || true,
                move || send(event),
            )
        };
        let row = || {
            view()
                .flex_row()
                .flex_wrap()
                .justify_center()
                .items_center()
                .gap(px(8.))
        };
        let panel = match self {
            Self::Paused => row().child(action("使用当前身份继续搜索", false, Recovery::Resume)),
            Self::End => Notice::Empty.inline(ctx, "— 已显示全部结果 —"),
            Self::Empty => Notice::Empty.panel(ctx, "暂无搜索结果", None),
            Self::Failed {
                message,
                retry,
                first_page: false,
            } => row()
                .child(Notice::Error.inline(ctx, format!("加载失败 · {message}")))
                .children(retry.then(|| action("点击重试", false, Recovery::Retry))),
            Self::Failed { message, .. } | Self::Invalid(message) => {
                let label = if matches!(self, Self::Invalid(_)) {
                    "请检查筛选条件"
                } else {
                    "加载失败"
                };
                let retry = matches!(self, Self::Failed { retry: true, .. });
                Notice::Error
                    .panel(ctx, label, Some(message.clone()))
                    .child(
                        row()
                            .children(retry.then(|| action("点击重试", true, Recovery::Retry)))
                            .child(action("在浏览器中搜索", false, Recovery::Web)),
                    )
            }
        };
        view()
            .w_full()
            .items_center()
            .py(px(12.))
            .child(panel.flex_none())
    }
}
