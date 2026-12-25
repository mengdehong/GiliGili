use crate::{
    UserCard, VideoCard,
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
    s: f32,
) -> View {
    let tools = view()
        .flex_row()
        .items_center()
        .gap(px(4. * s))
        .when(inline, |v| v.flex_none())
        .when(!inline, |v| v.flex_wrap())
        .children(reactions)
        .child((!inline).then(|| view().flex_1().min_w_0()))
        .children(actions);
    view()
        .w_full()
        .test_id("detail-action-bar")
        .gap(px(4. * s))
        .when(inline, |v| {
            v.flex_row().items_center().gap(px(tokens::space::MD * s))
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

pub fn creator(
    name: String,
    avatar: impl IntoElement,
    diameter: f32,
    font: f32,
    role: Option<&'static str>,
) -> View {
    let mut card = UserCard::new(diameter, font, font - 2.);
    card.gap = diameter * 0.25;
    card.identity(
        avatar,
        name,
        None,
        None,
        role.map(|role| {
            label(role, font * 0.85, tokens::MUTED)
                .flex_none()
                .px(px(5.))
                .bg(tokens::RAISED)
                .rounded(px(6.))
        }),
    )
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
    pub fn render(self, count: u8, s: f32) -> View {
        view()
            .h(px(72. * s))
            .items_center()
            .justify_center()
            .gap(px(4. * s))
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(4. * s))
                    .child(icon(COINS, 18. * s, || tokens::INK.rgba()))
                    .child(label(format!("{count} 枚"), 14. * s, tokens::INK)),
            )
            .child(label(self.subtitle(count), 12. * s, tokens::MUTED))
    }
}

pub fn select_tab<T: PartialEq>(selected: Option<T>, tab: T, collapsible: bool) -> Option<T> {
    (!collapsible || selected.as_ref() != Some(&tab)).then_some(tab)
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
    pub badge: Option<String>,
    pub duration: Option<String>,
    pub watched: Option<String>,
    pub completed: bool,
    pub progress: Option<f32>,
    pub selected: bool,
    pub lines: u32,
    pub height: f32,
    pub font: f32,
    pub artwork: Option<[f32; 2]>,
}
impl Episode {
    pub fn render(&self, s: f32) -> View {
        let tint = if self.selected {
            tokens::ACCENT
        } else if self.completed {
            tokens::MUTED
        } else {
            tokens::INK
        };
        let badge = self.badge.as_ref().map(|v| {
            label(v.clone(), 11. * s, tokens::BG)
                .px(px(4. * s))
                .bg(tokens::INK)
                .rounded(px(3. * s))
        });
        let first = if let Some([w, h]) = self.artwork {
            view()
                .w(px(w * s))
                .h(px(h * s))
                .flex_none()
                .rounded(px(4. * s))
                .overflow_hidden()
                .bg(tokens::RAISED)
                .child(self.cover.clone().map(|url| {
                    image(ImageSrc::from(url))
                        .size_full()
                        .object_fit(ResizeMode::Cover)
                }))
                .child(badge.map(|v| v.absolute().top_0().right_0()))
                .child(
                    self.progress
                        .filter(|p| p.is_finite() && *p > 0.)
                        .map(|p| VideoCard::progress(move || p, 2. * s)),
                )
        } else {
            view().min_w(px(22. * s)).flex_none().child(badge).child(
                (!self.number.is_empty()).then(|| {
                    label(
                        self.number.clone(),
                        13. * s,
                        if self.selected {
                            tokens::ACCENT
                        } else {
                            tokens::MUTED
                        },
                    )
                }),
            )
        };
        view()
            .w_full()
            .flex_row()
            .items_center()
            .gap(px(8. * s))
            .min_w_0()
            .when(self.height > 0., |v| v.h(px(self.height * s)))
            .child(first)
            .child({
                let caption = text(self.title.clone())
                    .text_color(tint)
                    .min_w_0()
                    .text_size(px(if self.font > 0. {
                        self.font * s
                    } else {
                        14. * s
                    }))
                    .number_of_lines(self.lines.max(1));
                let stacked = self.artwork.is_some() && !self.number.is_empty() && self.lines > 1;
                view()
                    .flex_1()
                    .min_w_0()
                    .gap(px(4. * s))
                    .child(caption)
                    .child(stacked.then(|| {
                        label(
                            format!(
                                "{}   {}",
                                self.number,
                                self.duration.as_deref().unwrap_or_default()
                            ),
                            12. * s,
                            tokens::MUTED,
                        )
                    }))
            })
            .child(
                self.watched
                    .clone()
                    .or_else(|| self.completed.then(|| "已看完".into()))
                    .map(|v| label(v, 12. * s, tokens::MUTED)),
            )
            .child(
                self.duration
                    .clone()
                    .filter(|_| self.artwork.is_none() || self.number.is_empty() || self.lines <= 1)
                    .map(|v| label(v, 12. * s, tokens::META)),
            )
    }
}

#[derive(Clone, PartialEq)]
pub struct ChoicePanel {
    pub title: String,
    pub error: Option<String>,
    pub retry: Option<usize>,
    pub choices: Vec<(usize, String)>,
}

impl ChoicePanel {
    pub fn controls(
        &self,
        style: Memo<tokens::ControlStyle>,
        remaining: Signal<Option<u64>>,
        send: impl Fn(usize) + Copy + 'static,
    ) -> View {
        let s = style.get_untracked().typography.body / 14.;
        let button = move |index: usize, label: &str, retry: bool| {
            use crate::controls::{ButtonVariant, button};
            button(
                style,
                None,
                label.to_owned(),
                if retry {
                    ButtonVariant::Outlined
                } else {
                    ButtonVariant::Primary
                },
                || false,
                || false,
                || true,
                move || send(index),
            )
            .focusable(true)
            .focus_visible(|v| v.border(px(2.)).border_color(tokens::FOCUS_RING))
        };
        view()
            .p(px(12. * s))
            .gap(px(8. * s))
            .rounded(px(6. * s))
            .bg(tokens::SURFACE)
            .child(
                text(self.title.clone())
                    .text_size(px(14. * s))
                    .text_color(tokens::INK),
            )
            .child(dynamic(move || {
                remaining
                    .get()
                    .map(|n| label(format!("剩余 {n} 秒"), 14. * s, tokens::INK))
            }))
            .child(
                self.error
                    .clone()
                    .map(|v| text(v).text_size(px(14. * s)).text_color(tokens::MUTED)),
            )
            .child((!self.choices.is_empty() || self.retry.is_some()).then(|| {
                view()
                    .flex_row()
                    .flex_wrap()
                    .gap(px(8. * s))
                    .children(
                        self.choices
                            .iter()
                            .map(|(index, label)| button(*index, label, false)),
                    )
                    .child(self.retry.map(|index| button(index, "重试", true)))
            }))
    }
}

pub fn action_label(title: String, color: Tone, s: f32) -> View {
    view()
        .items_center()
        .justify_center()
        .child(label(title, 13. * s, color))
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

pub fn tags(
    names: Vec<String>,
    widths: Vec<f32>,
    s: f32,
    open: impl Fn(usize) + Copy + 'static,
) -> View {
    let width = signal(0.);
    let expanded = signal(false);
    let total = names.len();
    let limit = computed(move || {
        if widths.is_empty() {
            return usize::MAX;
        }
        let mut remaining = width.get();
        let mut visible = 0;
        for (index, item) in widths.iter().enumerate() {
            let reserve = if index + 1 < total { 64. * s } else { 0. };
            if remaining < *item + reserve {
                break;
            }
            remaining -= item;
            visible += 1;
        }
        visible
    });
    view()
        .w_full()
        .on_layout(move |b: &Bounds<Points>| width.set(b.size.width.0))
        .child(dynamic(move || {
            let count = if expanded.get() {
                names.len()
            } else {
                limit.get().min(names.len())
            };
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
                        .take(count)
                        .enumerate()
                        .map(|(i, name)| pill(format!("# {name}")).on_press(move || open(i))),
                )
                .child((names.len() > limit.get()).then(|| {
                    pill(if expanded.get() {
                        "收起".into()
                    } else {
                        format!("+{}", names.len() - count)
                    })
                    .accessibility_state(move || AccessibilityState {
                        expanded: Some(expanded.get()),
                        ..Default::default()
                    })
                    .on_press(move || expanded.update(|v| *v = !*v))
                }))
        }))
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Reaction {
    Like,
    Coin,
    Favorite,
}

impl Reaction {
    pub fn action(self) -> Action {
        match self {
            Self::Like => Action::Like,
            Self::Coin => Action::Coin,
            Self::Favorite => Action::Favorite,
        }
    }
    fn glyph(self, selected: bool) -> &'static str {
        if !selected {
            return self.action().info().2;
        }
        match self {
            Self::Like => include_str!("../../../../assets/icons/iconoir/thumbs-up-solid.svg"),
            Self::Coin => include_str!("../../../../assets/icons/iconoir/coins-solid.svg"),
            Self::Favorite => include_str!("../../../../assets/icons/iconoir/star-solid.svg"),
        }
    }
}

#[derive(PartialEq)]
pub struct ReactionFace {
    pub kind: Reaction,
    pub selected: bool,
    pub compact: bool,
    pub count: Option<String>,
    pub roll: Option<(String, f32)>,
    pub tint: f32,
    pub pulse: Option<f32>,
    pub tense: f32,
    pub hint: bool,
}

impl ReactionFace {
    pub fn render(&self, scale: f32, hint: impl IntoElement) -> View {
        let color = tokens::INK
            .rgba()
            .blend(tokens::ACCENT.rgba().opacity(self.tint));
        let font = 13. * scale;
        let glyph = view()
            .size(px(18.))
            .flex_none()
            .child(icon(self.kind.glyph(self.selected), 18., move || color))
            .translate_x(px(self.tense))
            .when_some(self.pulse, |v, t| {
                if self.kind == Reaction::Coin {
                    let wave = (std::f32::consts::PI * t).sin();
                    v.scale_x(1. - 0.88 * wave).translate_y(px(-4. * wave))
                } else {
                    let z = eased(t, &[(0., 1.), (0.29, 1.26), (0.58, 0.95), (1., 1.)]);
                    v.scale(z).rotate(deg(-10. * (1. - t).powi(2)))
                }
            });
        let count = self.count.as_ref().map(|current| {
            let roll = self.roll.as_ref();
            let highlight = roll
                .filter(|(old, _)| old == current)
                .map_or(0., |(_, t)| 1. - t);
            let tint = tokens::MUTED
                .rgba()
                .blend(tokens::ACCENT.rgba().opacity(highlight));
            let layer = |value: &String| {
                text(value.clone())
                    .number_of_lines(1)
                    .text_size(px(font))
                    .text_color(tint)
            };
            if let Some((old, t)) = roll.filter(|(old, _)| old != current) {
                view()
                    .overflow_hidden()
                    .child(layer(old).absolute().top(px(-4. * t)).opacity(1. - t))
                    .child(layer(current).translate_y(px(4. * (1. - t))).opacity(*t))
            } else {
                view().child(layer(current))
            }
        });
        view()
            .h(px(24.))
            .flex_row()
            .items_center()
            .gap(px(4. * scale))
            .child(if self.hint {
                view().size(px(18.)).flex_none().child(hint)
            } else {
                glyph
            })
            .child((!self.compact).then(|| {
                text(self.kind.action().info().1)
                    .text_size(px(font))
                    .number_of_lines(1)
                    .text_color(color)
            }))
            .child(count)
    }
}
fn eased(t: f32, stops: &[(f32, f32)]) -> f32 {
    for segment in stops.windows(2) {
        let [(start, from), (end, to)] = segment else {
            continue;
        };
        if t <= *end {
            let phase = (t - start) / (end - start);
            let eased = 1. - (1. - phase).powi(2);
            return from + (to - from) * eased;
        }
    }
    stops.last().map_or(0., |(_, value)| *value)
}

use std::time::Duration;
pub const HOLD: Duration = Duration::from_millis(1100);
pub const TAP: Duration = Duration::from_millis(300);
#[derive(Debug, PartialEq, Eq)]
pub enum Release {
    Like,
    Triple,
    Cancel,
}

pub fn release_for(elapsed: Duration) -> Release {
    if elapsed >= HOLD {
        Release::Triple
    } else if elapsed < TAP {
        Release::Like
    } else {
        Release::Cancel
    }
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

pub fn loading(owner: Option<String>, inline: bool, scale: f32, fill: Rgba) -> View {
    let block = move |width: f32, height: f32| {
        view()
            .w(px(width * scale))
            .h(px(height * scale))
            .bg(fill)
            .rounded(px(4. * scale))
    };
    let creator = view()
        .flex_row()
        .min_w_0()
        .items_center()
        .gap(px(7. * scale))
        .h(px(32.))
        .child(view().size(px(28.)).flex_none().bg(fill).rounded_full())
        .child(owner.map_or_else(
            || block(84., 10.5),
            |name| {
                view()
                    .min_w_0()
                    .child(label(name, 14. * scale, tokens::INK).font_weight(FontWeight::SEMIBOLD))
            },
        ));
    let tools = view()
        .flex_row()
        .h(px(32.))
        .gap(px(10.5 * scale))
        .items_center()
        .justify_end()
        .children((0..3).map(|_| block(42., 10.5)));
    view()
        .w_full()
        .gap(px(3.5 * scale))
        .child(action_bar(Some(creator), [], [tools], inline, scale))
        .child(
            view()
                .h(px(17.5 * scale))
                .justify_center()
                .child(block(140., 7.)),
        )
}
