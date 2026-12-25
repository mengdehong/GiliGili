use crate::{
    UserCard,
    controls::selection,
    icons::*,
    tokens::{self, Tone},
};
use nsh_core::{element::ImageSrc, prelude::*};

fn label(s: impl IntoReactive<SharedString>, size: f32, color: Tone) -> Text {
    text(s)
        .text_size(px(size))
        .text_color(color)
        .number_of_lines(1)
}
pub fn statistics(line: [Option<String>; 3], warning: Option<String>) -> View {
    view()
        .test_id("detail-stats-line")
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(px(8.))
        .children(
            line.into_iter()
                .zip([Some(PLAY), Some(CHAT), None])
                .filter_map(|(value, glyph)| {
                    let value = value?;
                    Some(
                        view()
                            .flex_row()
                            .items_center()
                            .gap(px(3.))
                            .child(glyph.map(|g| icon(g, 13., || tokens::MUTED.rgba())))
                            .child(label(value, 12., tokens::MUTED)),
                    )
                }),
        )
        .child(warning.filter(|s| !s.trim().is_empty()).map(|message| {
            view()
                .rounded(px(8.))
                .px(px(6.))
                .py(px(2.))
                .bg(tokens::ACCENT.rgba().opacity(0.09))
                .child(label(message, 11., tokens::ACCENT).test_id("detail-warning"))
        }))
}

pub fn title_row(title: &str, expanded: Signal<bool>, press: impl Fn() + 'static) -> View {
    view()
        .test_id("detail-intro-toggle")
        .w_full()
        .flex_row()
        .items_center()
        .gap(px(8.))
        .min_h(px(36.))
        .role(AccessibilityRole::Button)
        .label(title.to_owned())
        .accessibility_state(move || AccessibilityState {
            expanded: Some(expanded.get()),
            ..Default::default()
        })
        .on_press(press)
        .child(
            text(title.to_owned())
                .test_id("detail-title")
                .flex_1()
                .min_w_0()
                .text_size(px(16.))
                .line_height(px(23.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(tokens::INK)
                .number_of_lines(move || if expanded.get() { 0u32 } else { 2u32 }),
        )
        .child(dynamic(move || {
            icon(
                if expanded.get() {
                    CHEVRON_UP
                } else {
                    CHEVRON_DOWN
                },
                18.,
                || tokens::MUTED.rgba(),
            )
        }))
}

pub fn intro_preview(description: &str) -> String {
    description
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Follow,
    Like,
    Coin,
    Favorite,
    Download,
    Share,
    More,
    Subscribe,
    Reviews,
}

impl Action {
    pub fn info(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Self::Follow => ("detail-follow", "关注", PLUS),
            Self::Like => ("detail-like", "点赞", THUMB),
            Self::Coin => ("detail-coin", "投币", COINS),
            Self::Favorite => ("detail-favorite", "收藏", STAR),
            Self::Download => ("download-open", "下载", DOWNLOAD),
            Self::More => ("detail-more", "更多操作", MORE_HORIZ),
            Self::Subscribe => ("detail-subscribe", "追番或追剧", PLUS),
            Self::Reviews => ("detail-reviews", "作品评价", STAR),
            Self::Share => ("detail-share", "分享", SHARE),
        }
    }
}
pub fn reaction(
    button: Action,
    selected: impl Fn() -> bool + Copy + 'static,
    caption: impl Fn() -> String + 'static,
    tablet: bool,
) -> View {
    let (id, name, glyph) = button.info();
    let tint = move || {
        (if selected() {
            tokens::ACCENT
        } else {
            tokens::MUTED
        })
        .rgba()
    };
    view()
        .test_id(id)
        .flex_1()
        .min_w_0()
        .h(px(60.))
        .items_center()
        .justify_center()
        .gap(px(if tablet { 2. } else { 4. }))
        .role(AccessibilityRole::Button)
        .label(name)
        .accessibility_state(move || selection(selected()))
        .child(icon(glyph, 22., tint))
        .child(
            text(caption)
                .text_size(px(if tablet { 13. } else { 11. }))
                .text_color(tint)
                .number_of_lines(1),
        )
}
pub fn split_sidebar(
    top: View,
    height: impl Fn() -> f32 + Copy + 'static,
    divider: Memo<Option<f32>>,
    dual: impl Fn() -> bool + Copy + 'static,
    lower: impl Fn() -> View + 'static,
    handle: impl Fn() -> View + 'static,
) -> View {
    view()
        .flex_1()
        .min_h_0()
        .overflow_hidden()
        .child(
            view()
                .flex_none()
                .overflow_hidden()
                .h(move || px(divider.get().unwrap_or_else(height)))
                .pb(move || px(if dual() { 5. } else { 0. }))
                .child(top),
        )
        .child(when(dual, lower))
        .child(when(dual, handle))
}
pub fn creator_strip(items: impl IntoIterator<Item = View>, gap: f32) -> View {
    view()
        .flex_row()
        .items_center()
        .min_w_0()
        .gap(px(gap))
        .children(items)
}
pub fn action_bar(
    owner: Option<View>,
    reactions: impl IntoIterator<Item = View>,
    actions: impl IntoIterator<Item = View>,
    inline: bool,
) -> View {
    let tools = view()
        .flex_row()
        .items_center()
        .gap(px(4.))
        .when(inline, |v| v.flex_none())
        .when(!inline, |v| v.flex_wrap())
        .children(reactions)
        .child((!inline).then(|| view().flex_1().min_w_0()))
        .children(actions);
    view()
        .w_full()
        .test_id("detail-action-bar")
        .gap(px(4.))
        .when(inline, |v| {
            v.flex_row().items_center().gap(px(tokens::space::MD))
        })
        .child(owner.map(|v| v.min_w_0().when(inline, |v| v.flex_1())))
        .child(tools)
}

pub fn heading(title: String, size: f32) -> View {
    view().min_w_0().child(
        text(title)
            .text_color(tokens::INK)
            .font_weight(FontWeight::MEDIUM)
            .text_size(px(size))
            .line_height(px(size * 1.5)),
    )
}

pub fn metadata(line: impl IntoReactive<SharedString>, warning: Option<String>, font: f32) -> View {
    view()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(px(6.))
        .child(
            text(line)
                .test_id("detail-stats-line")
                .text_color(tokens::META)
                .text_size(px(font)),
        )
        .child(warning.filter(|s| !s.trim().is_empty()).map(|message| {
            view()
                .rounded(px(8.))
                .px(px(6.))
                .py(px(2.))
                .bg(tokens::status::WARNING_TINT)
                .child(
                    text(message)
                        .test_id("detail-warning")
                        .text_size(px(font))
                        .text_color(tokens::status::WARNING),
                )
        }))
}

pub fn season_info(items: &[String], s: f32) -> View {
    view()
        .flex_row()
        .items_center()
        .flex_wrap()
        .gap(px(8. * s))
        .children(items.iter().map(|item| {
            text(item.clone())
                .text_color(tokens::MUTED)
                .text_size(px(14. * s))
        }))
}

pub fn offline_badge(title: &'static str, s: f32) -> View {
    view()
        .flex_row()
        .items_center()
        .gap(px(5. * s))
        .py(px(3. * s))
        .px(px(6. * s))
        .rounded(px(6. * s))
        .bg(tokens::status::INFO_TINT)
        .child(icon(DOWNLOAD, 14. * s, || tokens::MUTED.rgba()))
        .child(label(title, 12. * s, tokens::INK))
}

pub fn creator(name: String, avatar: impl IntoElement, diameter: f32, font: f32) -> View {
    let mut card = UserCard::new(diameter, font, font - 2.);
    card.gap = diameter * 0.25;
    card.identity(avatar, name, None, None, None::<View>)
        .test_id("detail-creator")
}

pub fn description_preview(preview: String, expand: impl Fn() + 'static) -> Option<View> {
    (!preview.is_empty()).then(|| {
        view()
            .role(AccessibilityRole::Button)
            .label("展开简介")
            .on_press(expand)
            .child(
                crate::rich_text::paragraph(
                    [crate::rich_text::Run::<()>::Plain(preview)],
                    13.,
                    false,
                    |()| {},
                )
                .test_id("detail-intro-preview")
                .number_of_lines(2)
                .text_size(px(13.))
                .line_height(px(19.))
                .text_color(tokens::MUTED),
            )
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CoinChoice {
    Waiting,
    Available,
    Insufficient,
    Limit { remaining: u8 },
}

impl CoinChoice {
    pub fn subtitle(self, count: u8) -> &'static str {
        match self {
            Self::Waiting => "正在确认额度…",
            Self::Limit { remaining: 1 } => "还可补投 1 枚",
            Self::Limit { .. } => "已达投币上限",
            Self::Insufficient => "余额不足",
            Self::Available if count == 1 => "小小心意",
            Self::Available => "大力支持 · 推荐",
        }
    }
}

pub fn sidebar_tab(title: String, selected: impl Fn() -> bool + Copy + 'static, font: f32) -> View {
    view()
        .items_center()
        .justify_center()
        .child(
            text(title)
                .text_size(px(font))
                .font_weight(FontWeight::MEDIUM)
                .text_color(move || {
                    (if selected() {
                        tokens::ACCENT
                    } else {
                        tokens::INK
                    })
                    .rgba()
                })
                .number_of_lines(1),
        )
        .child(when(selected, move || {
            view()
                .absolute()
                .bottom(px(font / 13.))
                .w(px(22. * font / 13.))
                .h(px(2. * font / 13.))
                .rounded(px(1.))
                .bg(tokens::ACCENT)
        }))
}

pub fn episode_button(
    base: View,
    title: impl Fn() -> String + 'static,
    selected: impl Fn() -> bool + 'static,
) -> View {
    base.role(AccessibilityRole::Button)
        .label(title)
        .accessibility_state(move || selection(selected()))
}

#[derive(Clone, PartialEq, Default)]
pub struct Episode {
    pub title: String,
    pub number: String,
    pub cover: Option<String>,
    pub duration: Option<String>,
    pub selected: bool,
    pub lines: u32,
    pub font: f32,
    pub artwork: Option<[f32; 2]>,
}
impl Episode {
    pub fn render(&self) -> View {
        let tint = if self.selected {
            tokens::ACCENT
        } else {
            tokens::INK
        };
        let stacked = self.artwork.is_some() && !self.number.is_empty() && self.lines > 1;
        let first = if let Some([w, h]) = self.artwork {
            view()
                .w(px(w))
                .h(px(h))
                .flex_none()
                .rounded(px(4.))
                .overflow_hidden()
                .bg(tokens::RAISED)
                .child(self.cover.clone().map(|url| {
                    image(ImageSrc::from(url))
                        .size_full()
                        .object_fit(ResizeMode::Cover)
                }))
        } else {
            view()
                .min_w(px(22.))
                .flex_none()
                .child((!self.number.is_empty()).then(|| {
                    label(
                        self.number.clone(),
                        13.,
                        if self.selected {
                            tokens::ACCENT
                        } else {
                            tokens::MUTED
                        },
                    )
                }))
        };
        view()
            .w_full()
            .flex_row()
            .items_center()
            .gap(px(8.))
            .min_w_0()
            .child(first)
            .child({
                let caption = text(self.title.clone())
                    .text_color(tint)
                    .min_w_0()
                    .text_size(px(if self.font > 0. { self.font } else { 14. }))
                    .number_of_lines(self.lines.max(1));

                view()
                    .flex_1()
                    .min_w_0()
                    .gap(px(4.))
                    .child(caption)
                    .child(stacked.then(|| {
                        label(
                            format!(
                                "{}   {}",
                                self.number,
                                self.duration.as_deref().unwrap_or_default()
                            ),
                            12.,
                            tokens::MUTED,
                        )
                    }))
            })
            .child(
                self.duration
                    .clone()
                    .filter(|_| !stacked)
                    .map(|v| label(v, 12., tokens::META)),
            )
    }
}

pub fn staff_strip(
    staff: impl IntoIterator<Item = (String, bool)>,
    s: f32,
    open: impl Fn(usize) + Copy + 'static,
) -> View {
    view()
        .gap(px(8. * s))
        .child(heading("联合投稿与制作人员".into(), 14. * s))
        .child(
            view().flex_row().flex_wrap().gap(px(6. * s)).children(
                staff
                    .into_iter()
                    .enumerate()
                    .map(move |(i, (name, enabled))| {
                        view()
                            .px(px(8. * s))
                            .py(px(5. * s))
                            .rounded(px(6. * s))
                            .bg(tokens::RAISED)
                            .when(enabled, |v| {
                                v.role(AccessibilityRole::Button)
                                    .label(name.clone())
                                    .focusable(true)
                                    .focus_visible(|v| {
                                        v.border(px(1.)).border_color(tokens::FOCUS_RING)
                                    })
                                    .hover(|v| v.bg(tokens::HOVER))
                                    .on_press(move || open(i))
                            })
                            .child(label(name, 13. * s, tokens::INK))
                    }),
            ),
        )
}

pub fn tags(names: Vec<String>, s: f32, open: impl Fn(usize) + Copy + 'static) -> View {
    let pill = move |label: String| {
        view()
            .role(AccessibilityRole::Button)
            .label(label.clone())
            .focusable(true)
            .focus_visible(|v| v.border(px(1.)).border_color(tokens::FOCUS_RING))
            .rounded(px(13. * s))
            .h(px(26. * s))
            .px(px(8. * s))
            .justify_center()
            .bg(tokens::RAISED)
            .hover(|v| v.bg(tokens::HOVER))
            .child(
                text(label)
                    .number_of_lines(1)
                    .text_size(px(13. * s))
                    .text_color(tokens::ACCENT),
            )
    };
    view()
        .flex_row()
        .items_center()
        .flex_wrap()
        .gap(px(8. * s))
        .children(
            names
                .iter()
                .enumerate()
                .map(|(i, name)| pill(format!("# {name}")).on_press(move || open(i))),
        )
}

pub fn identifier(value: String, font: f32, can_copy: bool, copied: bool) -> View {
    let tone = if copied {
        tokens::ACCENT
    } else {
        tokens::MUTED
    };
    view()
        .flex_row()
        .gap(px(4.))
        .items_center()
        .child(label(value, font, tone))
        .child((can_copy && !copied).then(|| icon(COPY, font, move || tone.rgba())))
}
