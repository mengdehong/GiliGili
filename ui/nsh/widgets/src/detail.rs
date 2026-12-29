use crate::{
    UserCard,
    controls::selection,
    icons::*,
    tokens::{self, Tone},
};
use nsh_core::{
    desktop::MenuRole,
    element::{ImageSrc, TextSelectionEvent, desktop::MenuItem},
    prelude::*,
};

fn label(s: impl IntoReactive<SharedString>, size: f32, color: Tone) -> Text {
    text(s)
        .text_size(px(size))
        .text_color(color)
        .number_of_lines(1)
}
pub fn statistics(line: [Option<String>; 3], warning: Option<String>) -> View {
    statistics_with_online(line, None, warning)
}

pub fn statistics_with_online(
    line: [Option<String>; 3],
    online: Option<Signal<Option<String>>>,
    warning: Option<String>,
) -> View {
    view()
        .test_id("detail-stats-line")
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(px(8.))
        .children(
            line.into_iter()
                .zip([Some(PLAY), Some(DANMAKU_ON), None])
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
        .child(online.map(|viewers| {
            dynamic(move || {
                let count = viewers.get()?;
                Some(
                    label(format!("{count} 人正在看"), 12., tokens::MUTED)
                        .test_id("detail-online-viewers"),
                )
            })
        }))
        .child(self::warning(warning))
}

pub fn warning(warning: Option<String>) -> Option<View> {
    warning.filter(|s| !s.trim().is_empty()).map(|message| {
        view()
            .rounded(px(tokens::radius::XS))
            .px(px(6.))
            .py(px(2.))
            .bg(tokens::ACCENT.rgba().opacity(0.09))
            .child(label(message, 11., tokens::ACCENT).test_id("detail-warning"))
    })
}

pub fn sidebar_follow(following: bool, press: impl Fn() + 'static) -> View {
    view()
        .test_id("detail-follow")
        .w(px(66.))
        .h(px(29.))
        .hit_slop(EdgeInsets {
            top: px(6.),
            bottom: px(6.),
            ..Default::default()
        })
        .rounded(px(tokens::radius::SM))
        .items_center()
        .justify_center()
        .role(AccessibilityRole::Button)
        .label(if following { "已关注" } else { "关注" })
        .accessibility_state(move || selection(following))
        .hover(move |s| s.bg(tokens::HOVER.rgba()))
        .active(|s| s.opacity(0.76))
        .on_press(press)
        .child(
            text(if following { "已关注" } else { "关注" })
                .text_size(px(14.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(if following {
                    tokens::MUTED
                } else {
                    tokens::INK
                })
                .number_of_lines(1),
        )
}

pub fn sidebar_metadata(caption: Option<Text>, warning: Option<String>) -> View {
    view()
        .flex_1()
        .min_w_0()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap_x(px(8.))
        .gap_y(px(4.))
        .child(caption.map(|text| text.max_w_full().text_size(px(12.)).line_height(px(21.))))
        .child(sidebar_warning(warning))
}

fn sidebar_warning(warning: Option<String>) -> Option<View> {
    use tokens::status::{WARNING, WARNING_TINT};
    let message = warning.filter(|s| !s.trim().is_empty())?;
    Some(
        view()
            .max_w_full()
            .flex_row()
            .items_center()
            .gap(px(4.))
            .rounded_full()
            .px(px(8.))
            .py(px(2.))
            .bg(WARNING_TINT)
            .child(icon(INFO, 12., || WARNING.rgba()))
            .child(
                text(message)
                    .test_id("detail-warning")
                    .min_w_0()
                    .flex_shrink(1.)
                    .text_size(px(12.))
                    .line_height(px(17.))
                    .text_color(WARNING),
            ),
    )
}

pub fn selectable_description(
    body: Text,
    can_select: bool,
    on_search: impl Fn(String) + Copy + 'static,
) -> View {
    if !can_select {
        return view().w_full().child(body);
    }
    let selected = signal(String::new());
    let run_search = move || {
        let term = selected.get_untracked().trim().to_owned();
        if !term.is_empty() {
            selected.set(String::new());
            on_search(term);
        }
    };
    view()
        .w_full()
        .flex_col()
        .gap(px(6.))
        .child(
            view()
                .w_full()
                .test_id("detail-description-selectable")
                .selectable(true)
                .on_text_selection_change(move |event: &TextSelectionEvent| {
                    selected.set(event.text.trim().to_owned());
                })
                .context_menu(vec![
                    MenuItem::role(MenuRole::Copy),
                    MenuItem::role(MenuRole::SelectAll),
                    MenuItem::new("搜索选中文字").on_select(run_search),
                ])
                .child(body.selectable(true)),
        )
        .child(when(
            move || !selected.with(String::is_empty),
            move || {
                view().w_full().flex_row().child(
                    view()
                        .test_id("detail-search-selected")
                        .role(AccessibilityRole::Button)
                        .label("搜索选中文字")
                        .h(px(30.))
                        .px(px(10.))
                        .rounded(px(tokens::radius::SM))
                        .bg(tokens::active_fill_rgba())
                        .flex_row()
                        .items_center()
                        .gap(px(4.))
                        .on_press(run_search)
                        .child(icon(SEARCH, 14., || tokens::ACCENT.rgba()))
                        .child(label("搜索选中文字", 12., tokens::ACCENT)),
                )
            },
        ))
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
            Self::Follow => ("detail-follow", "关注", glyph::FOLLOW.svg(false)),
            Self::Like => ("detail-like", "点赞", THUMB),
            Self::Coin => ("detail-coin", "投币", COINS),
            Self::Favorite => ("detail-favorite", "收藏", STAR),
            Self::Download => ("download-open", "下载", DOWNLOAD),
            Self::More => ("detail-more", "更多操作", MORE_HORIZ),
            Self::Subscribe => ("detail-subscribe", "追番或追剧", HEART),
            Self::Reviews => ("detail-reviews", "作品评价", STAR),
            Self::Share => ("detail-share", "分享", SHARE),
        }
    }

    pub fn glyph(self, active: bool) -> &'static str {
        if !active {
            return self.info().2;
        }
        match self {
            Self::Like => LIKED,
            Self::Coin => COINS_SOLID,
            Self::Favorite => STAR_SOLID,
            Self::Download => DOWNLOAD_SOLID,
            Self::Subscribe => HEART_SOLID,
            _ => self.info().2,
        }
    }
}

pub fn hold_to_triple(
    target: View,
    accent: impl Fn() -> Rgba + Copy + 'static,
    on_start: impl Fn() -> bool + 'static,
    on_complete: impl Fn() + 'static,
) -> View {
    let charging = signal(false);
    let progress = animated_value(0.);
    let charge_task = stored(None::<Spawned<()>>);
    let on_start = std::rc::Rc::new(on_start);
    let on_complete = std::rc::Rc::new(on_complete);
    let cancel_charge = move || {
        if let Some(task) = charge_task.replace(None) {
            task.cancel();
        }
        if !charging.get_untracked() {
            return;
        }
        charging.set(false);
        if reduce_motion() {
            progress.set(0.);
        } else {
            let _ = progress.timing(0., 120., Easing::EaseOut);
        }
    };
    cleanup(move || {
        if let Some(task) = charge_task.replace(None) {
            task.cancel();
        }
    });
    target
        .relative()
        .long_press_delay(300.)
        .on_long_press({
            let on_start = on_start.clone();
            let on_complete = on_complete.clone();
            move || {
                if charging.get_untracked() || !on_start() {
                    return;
                }
                charging.set(true);
                haptic(Haptic::Impact(HapticImpact::Light));
                progress.set(0.);
                let _ = progress.timing(1., 1000., Easing::Linear);
                let on_complete = on_complete.clone();
                if let Some(prev) = charge_task.replace(Some(spawn(async move {
                    timer(std::time::Duration::from_millis(1000)).await;
                    if charging.get_untracked() {
                        charging.set(false);
                        progress.set(0.);
                        haptic(Haptic::Notification(HapticNotification::Success));
                        on_complete();
                    }
                }))) {
                    prev.cancel();
                }
            }
        })
        .on_press_up(move || cancel_charge())
        .on_touch(move |e: &nsh_core::TouchEvent| {
            if matches!(
                e.phase,
                nsh_core::TouchPhase::Cancel | nsh_core::TouchPhase::End
            ) || e.points.len() != 1
            {
                cancel_charge();
            }
        })
        .child(when(
            move || charging.get(),
            move || {
                view()
                    .pointer_events(PointerEvents::None)
                    .accessibility_elements_hidden(true)
                    .absolute()
                    .left(px(6.))
                    .right(px(6.))
                    .bottom(px(3.))
                    .items_center()
                    .child(
                        view()
                            .test_id("triple-hold-progress")
                            .w_full()
                            .max_w(px(40.))
                            .h(px(2.5))
                            .rounded_full()
                            .bg(move || accent().opacity(0.22))
                            .overflow_hidden()
                            .child(
                                view()
                                    .size_full()
                                    .rounded_full()
                                    .bg(accent)
                                    .origin_left()
                                    .bind_transform(nsh_core::TransformKind::ScaleX, &progress),
                            ),
                    )
            },
        ))
}

pub fn reaction_target(
    ctx: Memo<impl tokens::ControlContext>,
    button: Action,
    focused: impl Fn() -> bool + Copy + 'static,
    selected: impl Fn() -> bool + Copy + 'static,
    tablet: bool,
    content: View,
) -> View {
    let (id, name, _) = button.info();
    crate::focus::compact_target(
        view()
            .test_id(id)
            .flex_1()
            .min_w_0()
            .h(px(if tablet { 52. } else { 60. }))
            .role(AccessibilityRole::Button)
            .label(name)
            .accessibility_state(move || selection(selected())),
        content
            .min_w(px(40.))
            .px(px(6.))
            .py(px(4.))
            .gap(px(if tablet { 2. } else { 4. })),
        ctx,
        focused,
    )
}

pub fn reaction(
    ctx: Memo<impl tokens::ControlContext>,
    button: Action,
    focused: impl Fn() -> bool + Copy + 'static,
    selected: impl Fn() -> bool + Copy + 'static,
    caption: impl Fn() -> String + 'static,
    tablet: bool,
) -> View {
    let tint = move || {
        (if selected() {
            tokens::ACCENT
        } else {
            tokens::MUTED
        })
        .rgba()
    };
    let size = if tablet { 18. } else { 22. };
    let ink = move || {
        if tablet && !selected() {
            tokens::INK.rgba()
        } else {
            tint()
        }
    };
    let motion = IconMotion::new();
    let artwork = crate::icons::artwork(button.glyph(false));
    let mark = if let Some(glyph) = artwork {
        let prev = stored(untracked(selected));
        effect(move || {
            let now = selected();
            if !prev.replace(now) && now {
                motion.activate();
            }
        });
        motion.draw_with(glyph, size, false, ink, move || {
            if selected() && button.glyph(true) != button.glyph(false) {
                button.glyph(true)
            } else {
                glyph.svg(false)
            }
        })
    } else {
        pop_icon(move || button.glyph(selected()), selected, size, ink).into_element()
    };
    let content = view().child(mark).child(
        text(caption)
            .text_size(px(if tablet { 12. } else { 11. }))
            .text_color(tint)
            .number_of_lines(1),
    );
    let target = reaction_target(ctx, button, focused, selected, tablet, content);
    if matches!(button, Action::Share | Action::More | Action::Reviews) {
        motion.attach(target, move || {
            ctx.get().controls().layout != tokens::ControlLayout::Tv
        })
    } else {
        target
    }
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
                .rounded(px(tokens::radius::XS))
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
                text(preview)
                    .test_id("detail-intro-preview")
                    .number_of_lines(2)
                    .text_size(px(13.))
                    .line_height(px(19.))
                    .text_color(tokens::MUTED),
            )
    })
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
            .rounded(px(tokens::radius::SM * s))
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

pub fn identifier(
    value: String,
    font: f32,
    can_copy: bool,
    copied: impl Fn() -> bool + Copy + 'static,
) -> View {
    let tone = move || {
        if copied() {
            tokens::ACCENT.rgba()
        } else {
            tokens::MUTED.rgba()
        }
    };
    view()
        .flex_row()
        .gap(px(4.))
        .items_center()
        .child(
            text(move || -> SharedString {
                if copied() {
                    "已复制".into()
                } else {
                    value.clone().into()
                }
            })
            .text_size(px(font))
            .text_color(tone)
            .number_of_lines(1),
        )
        .children(can_copy.then(|| {
            dynamic(move || {
                let glyph = if copied() { DONE } else { COPY };
                icon(glyph, font, tone)
            })
        }))
}
