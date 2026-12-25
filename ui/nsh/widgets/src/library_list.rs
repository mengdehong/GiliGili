use crate::{
    controls::{ButtonVariant, button},
    icons::{self, icon},
    status::Notice,
    tokens::{self, ControlContext},
};
use nsh_core::prelude::*;

pub const DATES: [&str; 4] = ["今天", "昨天", "更早", "未注明日期"];

pub fn date_group(today: i32, day: Option<i32>) -> usize {
    match day {
        Some(day) if today == day => 0,
        Some(day) if today.checked_sub(1) == Some(day) => 1,
        Some(day) if day < today => 2,
        _ => 3,
    }
}

#[derive(Clone, Copy, PartialEq)]
pub struct Batch {
    pub loaded: usize,
    pub selected: usize,
    pub busy: bool,
}

impl Batch {
    pub fn all(self) -> bool {
        self.loaded != 0 && self.selected == self.loaded
    }
    pub fn can_change(self) -> bool {
        !self.busy && self.selected > 0
    }
}

#[derive(Clone, PartialEq)]
pub enum PageState {
    Ready,
    Loading,
    Empty(&'static str),
    SignIn(String),
    Error(String),
}

impl PageState {
    pub fn notice(&self) -> Option<Notice> {
        match self {
            Self::Ready => None,
            Self::Loading => Some(Notice::Loading),
            Self::Empty(_) => Some(Notice::Empty),
            Self::SignIn(_) => Some(Notice::SignIn),
            Self::Error(_) => Some(Notice::Error),
        }
    }

    pub fn panel(&self, ctx: Memo<impl ControlContext>) -> View {
        let Some(notice) = self.notice() else {
            return view();
        };
        let (title, detail) = match self {
            Self::Ready => return view(),
            Self::Loading => ("正在加载…", None),
            Self::Empty(title) => (*title, None),
            Self::SignIn(reason) => ("需要登录", Some(reason.clone())),
            Self::Error(message) => ("无法加载列表", Some(message.clone())),
        };
        notice.panel(ctx, title, detail)
    }
}

pub fn sections(
    ctx: Memo<impl ControlContext>,
    labels: &'static [&'static str],
    compact: &'static [&'static str],
    short: impl Fn() -> bool + Copy + 'static,
    selected: impl Fn() -> usize + Copy + 'static,
    focused: impl Fn(usize) -> bool + Copy + 'static,
    press: impl Fn(usize) + Copy + 'static,
) -> impl Iterator<Item = View> {
    labels.iter().enumerate().map(move |(i, &label)| {
        crate::controls::pill_button(
            ctx,
            None,
            move || {
                if short() {
                    compact.get(i).copied().unwrap_or(label)
                } else {
                    label
                }
            },
            move || focused(i),
            move || selected() == i,
            move || press(i),
        )
        .role(AccessibilityRole::Tab)
        .flex_1()
        .min_w_0()
        .px(px(0.))
        .max_w(move || {
            px(
                if ctx.get().controls().layout == tokens::ControlLayout::Tv {
                    140.
                } else {
                    120.
                },
            )
        })
        .label(label)
        .test_id(&format!("library-section-{i}"))
    })
}

pub fn history_confirmation(
    ctx: Memo<impl ControlContext>,
    title: &'static str,
    name: Option<String>,
    description: String,
    status: (Signal<bool>, Signal<Option<String>>),
    focused: impl Fn(bool) -> bool + Copy + 'static,
    respond: impl Fn(bool) + Copy + 'static,
) -> View {
    let (saving, failure) = status;
    let all = name.is_none();
    let choice = move |approve: bool| {
        let caption = if !approve {
            "取消"
        } else if all {
            "清空"
        } else {
            "移除"
        };
        button(
            ctx,
            None,
            caption,
            if approve {
                ButtonVariant::Destructive
            } else {
                ButtonVariant::Outlined
            },
            move || focused(approve),
            || false,
            move || !saving.get(),
            move || respond(approve),
        )
        .min_w(px(84.))
        .test_id(if approve {
            "history-approve"
        } else {
            "history-cancel"
        })
    };
    view()
        .absolute()
        .inset_0()
        .p(px(16.))
        .bg(rgb(tokens::player::SCRIM).opacity(0.68))
        .items_center()
        .justify_center()
        .child(
            view()
                .test_id("history-confirm")
                .w_full()
                .max_w(px(470.))
                .bg(tokens::POPOVER)
                .border_1()
                .border_color(tokens::hairline)
                .rounded(px(tokens::radius::XL))
                .p(px(16.))
                .gap(px(12.))
                .child(
                    text(title)
                        .text_size(move || px(ctx.get().controls().typography.section))
                        .text_color(tokens::INK)
                        .font_weight(FontWeight::SEMIBOLD),
                )
                .child(name.map(|value| {
                    text(value)
                        .text_size(move || px(ctx.get().controls().typography.body))
                        .text_color(tokens::INK)
                        .number_of_lines(2)
                }))
                .child(
                    text(move || {
                        if saving.get() {
                            "正在移除…".to_owned()
                        } else {
                            failure.get().unwrap_or_else(|| description.clone())
                        }
                    })
                    .text_size(move || px(ctx.get().controls().typography.meta))
                    .text_color(tokens::MUTED),
                )
                .child(
                    view()
                        .flex_row()
                        .justify_end()
                        .gap(px(12.))
                        .child(choice(false))
                        .child(choice(true)),
                ),
        )
}

pub(crate) fn flow() -> View {
    view().flex_row().items_center().flex_wrap().gap(px(5.))
}

pub(crate) fn choices<A: Copy + 'static>(
    ctx: Memo<impl ControlContext>,
    label: String,
    options: Vec<(String, bool, A)>,
    press: impl Fn(A) + Copy + 'static,
) -> View {
    let enabled = !options.is_empty();
    choice_menu(ctx, options, press, |open| {
        button(
            ctx,
            None,
            format!("{label} ▾"),
            ButtonVariant::Outlined,
            || false,
            move || open.get(),
            move || enabled,
            move || open.update(|v| *v = !*v),
        )
        .px(px(8.))
        .max_w(px(210.))
    })
}

fn choice_menu<A: Copy + 'static>(
    ctx: Memo<impl ControlContext>,
    options: Vec<(String, bool, A)>,
    press: impl Fn(A) + Copy + 'static,
    trigger: impl FnOnce(Signal<bool>) -> View,
) -> View {
    let anchor = element_ref();
    let open = signal(false);
    let dismiss = move || open.set(false);
    view()
        .child(trigger(open).element_ref(&anchor))
        .child(when(open, move || {
            let items = options.clone();
            let room = signal(None::<f32>);
            let panel = view().w(px(220.)).child(
                scroll()
                    .max_h(move || px(room.get().unwrap_or(260.).clamp(42., 260.)))
                    .children(items.into_iter().map(move |(title, active, action)| {
                        button(
                            ctx,
                            None,
                            title,
                            ButtonVariant::Ghost,
                            || false,
                            move || active,
                            || true,
                            move || {
                                dismiss();
                                press(action)
                            },
                        )
                        .justify_start()
                        .w_full()
                    })),
            );
            crate::sheet::anchored_popover(anchor, panel, || px(8.), room, |_| {}, dismiss)
        }))
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Filter(usize),
    Sort,
    Layout,
    Batch,
    SelectLoaded,
    Delete,
    Transfer(bool),
    Folder(usize),
    Clear,
    ClearCompleted,
    ClearInvalid,
    Pause(bool),
    Sync(bool),
    RetrySync,
    Play,
    Continue,
    Reverse,
    Audio,
    All,
    Retry,
    More,
    Login,
}

#[derive(Clone, Default, PartialEq)]
pub struct Toolbar {
    pub preview: Option<String>,
    pub history: bool,
    pub local: bool,
    pub busy: bool,
    pub has_items: bool,
    pub grid: bool,
    pub filters: Vec<String>,
    pub selected: usize,
    pub oldest: bool,
    pub batch: Option<Batch>,
    pub folders: Option<(bool, Vec<String>)>,
    pub sync: Option<(String, bool, bool)>,
    pub paused: Option<Result<bool, ()>>,
    pub has_completed: bool,
}

impl Toolbar {
    pub fn render(
        &self,
        ctx: Memo<impl ControlContext>,
        search: impl IntoElement,
        account: impl IntoElement,
        press: impl Fn(Action) + Copy + 'static,
    ) -> View {
        use Action as A;
        let enabled = !self.busy;
        let control = move |title: String, action, active: bool, allowed: bool| {
            button(
                ctx,
                None,
                title,
                ButtonVariant::Ghost,
                || false,
                move || active,
                move || enabled && allowed,
                move || press(action),
            )
            .px(px(7.))
        };
        let playback = || {
            choice_menu(
                ctx,
                [
                    ("仅听音频", A::Audio),
                    ("继续播放", A::Continue),
                    ("倒序播放", A::Reverse),
                ]
                .into_iter()
                .map(|(s, a)| (s.into(), false, a))
                .collect(),
                press,
                |open| {
                    view()
                        .flex_row()
                        .items_center()
                        .rounded(move || px(ctx.get().controls().radii.small))
                        .border_1()
                        .border_color(|| tokens::ACCENT.rgba().opacity(0.18))
                        .bg(|| tokens::ACCENT.rgba().opacity(0.12))
                        .child(
                            button(
                                ctx,
                                Some(icons::PLAY),
                                "播放全部",
                                ButtonVariant::Ghost,
                                || false,
                                || true,
                                || true,
                                move || press(A::Play),
                            )
                            .px(px(7.))
                            .gap(px(4.))
                            .bg(tokens::transparent()),
                        )
                        .child(
                            crate::controls::icon_button(
                                ctx,
                                icons::CHEVRON_DOWN,
                                "更多播放方式",
                                || false,
                                || true,
                                move || open.update(|v| *v = !*v),
                            )
                            .bg(tokens::transparent()),
                        )
                },
            )
        };
        let play =
            (!self.history && self.has_items && enabled && self.batch.is_none()).then(playback);
        if let Some(title) = &self.preview {
            return flow()
                .child(
                    text(title.clone())
                        .text_color(tokens::INK)
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_size(px(15.))
                        .flex_1(),
                )
                .child(play)
                .child(account)
                .child(
                    control("查看全部".into(), A::All, false, true)
                        .gap(px(3.))
                        .child(icon(icons::CHEVRON_RIGHT, 12., || tokens::MUTED.rgba())),
                );
        }
        let mut bar = flow().child(search);
        if self.filters.is_empty() && !self.local {
            return bar;
        }
        if self.local {
            bar = bar
                .child(
                    text("仅本机保存")
                        .text_size(px(13.))
                        .text_color(tokens::MUTED),
                )
                .child(account)
                .child(control("清空".into(), A::Clear, false, self.has_items));
        } else {
            {
                let label = self.filters.get(self.selected).cloned().unwrap_or_default();
                bar = bar.child(choices(
                    ctx,
                    label,
                    self.filters
                        .iter()
                        .enumerate()
                        .map(|(i, s)| (s.clone(), i == self.selected, A::Filter(i)))
                        .collect(),
                    press,
                ));
            }
            if !self.history {
                bar = bar.child(control(
                    if self.oldest {
                        "最早添加 ↑"
                    } else {
                        "最近添加 ↓"
                    }
                    .into(),
                    A::Sort,
                    false,
                    true,
                ));
            }
            bar = bar.child(play).child(
                control(
                    if self.batch.is_some() {
                        "完成"
                    } else {
                        "批量管理"
                    }
                    .into(),
                    A::Batch,
                    self.batch.is_some(),
                    self.has_items || self.batch.is_some(),
                )
                .test_id("library-selection-mode"),
            );
            let mut more = vec![];
            if self.history {
                match self.paused {
                    Some(Ok(paused)) => more.push((
                        if paused {
                            "恢复观看记录"
                        } else {
                            "暂停观看记录"
                        }
                        .into(),
                        false,
                        A::Pause(!paused),
                    )),
                    Some(Err(())) => more.push(("重试查询记录状态".into(), false, A::RetrySync)),
                    None => {}
                }
                if self.has_completed {
                    more.push(("删除已加载的已看完记录".into(), false, A::ClearCompleted));
                }
            } else {
                more.push(("清空失效视频".into(), false, A::ClearInvalid));
                more.push(("清空已看完视频".into(), false, A::ClearCompleted));
            }
            more.push(("清空全部".into(), false, A::Clear));
            if enabled {
                bar = bar.child(choices(ctx, "更多".into(), more, press));
            }
        }
        bar = bar.child(
            control(
                if self.grid { "列表" } else { "网格" }.into(),
                A::Layout,
                false,
                true,
            )
            .test_id("library-view"),
        );
        if let Some((label, on, allowed)) = &self.sync {
            bar = bar.child(
                control(
                    if *on {
                        "☑ 同步进度"
                    } else {
                        "☐ 同步进度"
                    }
                    .into(),
                    A::Sync(!on),
                    *on,
                    *allowed,
                )
                .tooltip(text(label.clone())),
            );
        }
        let batch = self.batch.map(|batch| {
            let mut row = flow()
                .child(control(
                    "全选已加载".into(),
                    A::SelectLoaded,
                    batch.all(),
                    batch.loaded > 0,
                ))
                .child(
                    text(format!("已选 {} 项", batch.selected))
                        .text_color(tokens::MUTED)
                        .text_size(px(13.)),
                )
                .child(control("删除".into(), A::Delete, false, batch.can_change()));
            if !self.history {
                for (moving, label) in [(false, "复制到"), (true, "移动到")] {
                    row = if let Some((mode, folders)) = &self.folders
                        && *mode == moving
                        && batch.can_change()
                    {
                        row.child(choices(
                            ctx,
                            label.into(),
                            folders
                                .iter()
                                .enumerate()
                                .map(|(i, f)| (f.clone(), false, A::Folder(i)))
                                .collect(),
                            press,
                        ))
                    } else {
                        row.child(control(
                            label.into(),
                            A::Transfer(moving),
                            false,
                            batch.can_change(),
                        ))
                    };
                }
            }
            row
        });
        view().gap(px(5.)).child(bar).child(batch)
    }
}

#[derive(Clone, PartialEq)]
pub enum Footer {
    Loading,
    Error(String),
    More,
    Finished,
}

impl Footer {
    pub fn render(&self, ctx: Memo<impl ControlContext>, more: impl Fn() + 'static) -> View {
        match self {
            Self::Loading => Notice::Loading.inline(ctx, "正在加载…"),
            Self::Finished => view(),
            Self::More | Self::Error(_) => {
                let error = if let Self::Error(e) = self {
                    Some(e.clone())
                } else {
                    None
                };
                flow()
                    .justify_center()
                    .child(error.clone().map(|e| Notice::Error.inline(ctx, e)))
                    .child(button(
                        ctx,
                        None,
                        if error.is_some() {
                            "重试"
                        } else {
                            "加载更多"
                        },
                        ButtonVariant::Ghost,
                        || false,
                        || false,
                        || true,
                        more,
                    ))
            }
        }
    }
}

pub fn date_header(label: &'static str, scale: f32) -> View {
    view().px(px(8. * scale)).py(px(6. * scale)).child(
        text(label)
            .text_size(px(14. * scale))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(tokens::MUTED),
    )
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Layout {
    Grid,
    List,
    Preview,
}

#[derive(Clone, PartialEq)]
pub struct Media {
    pub title: String,
    pub subtitle: String,
    pub timestamp: Option<String>,
    pub duration: Option<String>,
    pub progress: Option<f32>,
    pub progress_label: Option<String>,
    pub selected: Option<bool>,
    pub layout: Layout,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ItemAction {
    Open,
    Toggle,
    Remove,
    Menu,
}

impl Media {
    pub fn interactive(
        &self,
        ctx: Memo<impl ControlContext>,
        scale: f32,
        image: impl IntoElement,
        press: impl Fn(ItemAction) + Copy + 'static,
    ) -> View {
        let editing = self.selected.is_some();
        let remove = view()
            .absolute()
            .right(px(6.))
            .top(px(6.))
            .child((!editing).then(|| {
                crate::controls::icon_button(
                    ctx,
                    crate::icons::ERASE,
                    "移除",
                    || false,
                    || false,
                    move || press(ItemAction::Remove),
                )
            }));
        let menu = move || {
            if !editing {
                press(ItemAction::Menu)
            }
        };
        self.render(scale, image, remove)
            .role(if editing {
                AccessibilityRole::Checkbox
            } else {
                AccessibilityRole::Button
            })
            .label(self.title.clone())
            .accessibility_state(crate::controls::selection(self.selected.unwrap_or(false)))
            .on_press(move || {
                press(if editing {
                    ItemAction::Toggle
                } else {
                    ItemAction::Open
                })
            })
            .on_long_press(menu)
            .on_context_menu(move |_: &nsh_core::ContextMenuEvent| menu())
    }

    pub fn render(&self, scale: f32, image: impl IntoElement, actions: impl IntoElement) -> View {
        let list = self.layout == Layout::List;
        let rail = self.layout == Layout::Preview;
        let badge = |value: String| {
            view()
                .px(px(4.))
                .py(px(1.))
                .rounded(px(4.))
                .bg(rgb(0).opacity(0.72))
                .child(
                    text(value)
                        .number_of_lines(1)
                        .text_size(px(11. * scale))
                        .text_color(rgb(0xffffff)),
                )
        };
        let viewed = if list { None } else { self.timestamp.clone() };
        let cover = view()
            .flex_none()
            .aspect_ratio(16. / 9.)
            .when(list, |v| v.h_full().max_w(relative(0.4)))
            .when(!list, |v| v.w_full())
            .rounded(px(6.))
            .overflow_hidden()
            .bg(tokens::SELECTION)
            .child(image)
            .child(
                view()
                    .absolute()
                    .bottom(px(5.))
                    .left(px(4.))
                    .right(px(4.))
                    .flex_row()
                    .items_center()
                    .gap(px(4.))
                    .child(viewed.map(badge))
                    .child(view().flex_1())
                    .child(self.duration.clone().map(badge)),
            )
            .child(self.progress.filter(|f| f.is_finite() && *f > 0.).map(|p| {
                view()
                    .absolute()
                    .bottom_0()
                    .left_0()
                    .h(px(3. * scale))
                    .w(relative(p.min(1.)))
                    .bg(tokens::ACCENT)
            }));
        let meta = |value: String| {
            text(value)
                .text_color(tokens::MUTED)
                .text_size(px(12. * scale))
                .number_of_lines(1)
        };
        let labels = view()
            .min_w_0()
            .flex_1()
            .justify_center()
            .gap(px(3. * scale))
            .pr(px(20. * scale))
            .child(
                text(self.title.clone())
                    .font_weight(FontWeight::MEDIUM)
                    .text_size(px(14. * scale))
                    .text_color(tokens::INK)
                    .number_of_lines(if rail { 1 } else { 2 }),
            )
            .child((!self.subtitle.is_empty()).then(|| meta(self.subtitle.clone())))
            .child(self.progress_label.clone().map(meta))
            .child(self.timestamp.clone().filter(|_| list).map(meta));
        let selected = self.selected;
        view()
            .size_full()
            .gap(px(if list { 12. } else { 5. } * scale))
            .when(list, |v| v.flex_row())
            .when(!rail, |v| v.p(px(8. * scale)))
            .rounded(px(8.))
            .when(selected == Some(true), |v| v.bg(tokens::SELECTION))
            .child(cover)
            .child(labels)
            .child(selected.map(|checked| {
                view()
                    .absolute()
                    .left(px(12.))
                    .top(px(12.))
                    .bg(tokens::POPOVER)
                    .rounded(px(4.))
                    .p(px(3.))
                    .role(AccessibilityRole::Checkbox)
                    .label(format!("选择 {}", self.title))
                    .accessibility_state(crate::controls::selection(checked))
                    .child(
                        text(if checked { "☑" } else { "☐" })
                            .text_size(px(18. * scale))
                            .text_color(tokens::ACCENT),
                    )
            }))
            .child(actions)
    }
}

pub fn media_list(
    count: impl Fn() -> usize + 'static,
    height: impl Fn() -> f32 + 'static,
    row: impl Fn(Position) -> View + 'static,
    load: impl Fn() + 'static,
) -> impl IntoElement {
    list(count, row)
        .flex_1()
        .estimated_item_size(move || px(height()))
        .on_load_more(load)
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groups_by_local_calendar_day_with_unknown_dates_last() {
        assert_eq!(
            [Some(10), Some(9), Some(5), None, Some(11)].map(|day| date_group(10, day)),
            [0, 1, 2, 3, 3]
        );
    }

    #[test]
    fn watch_later_batch_actions_require_a_selection_and_idle_service() {
        let mut batch = Batch {
            loaded: 3,
            selected: 0,
            busy: false,
        };
        assert!(!batch.can_change());
        batch.selected = 3;
        assert!(batch.all() && batch.can_change());
        batch.busy = true;
        assert!(!batch.can_change());
    }

    #[test]
    fn empty_search_does_not_mask_auth_or_request_failures() {
        assert!(matches!(
            PageState::SignIn(String::new()).notice(),
            Some(Notice::SignIn)
        ));
        assert!(matches!(
            PageState::Error(String::new()).notice(),
            Some(Notice::Error)
        ));
        assert!(matches!(
            PageState::Empty("没有匹配的内容").notice(),
            Some(Notice::Empty)
        ));
        assert!(PageState::Ready.notice().is_none());
    }
}
