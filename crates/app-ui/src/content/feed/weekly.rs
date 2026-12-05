use std::rc::{Rc, Weak};

use app_core::feed::{WeeklyIssue, WeeklyIssueDates};
use chrono::Datelike;
use gpui_kit::{
    Anchor, AnyElement, App, Context, Entity, Focusable, RenderOnce, ScrollStrategy, SharedString,
    Subscription, Task, WeakEntity, Window,
    assets::IconName,
    component::{
        ActiveTheme, Disableable, Icon, IndexPath, Sizable,
        button::{Button, ButtonCustomVariant, ButtonVariants},
        list::{List, ListDelegate, ListEvent, ListItem, ListState},
        popover::Popover,
        searchable_list::{SearchableListDelegate, SearchableListItem, SearchableVec},
    },
    div,
    prelude::*,
    px, rems, rgb,
};

use super::{MainView, PageState, Popular, Read};
use crate::ui::{Palette, tabular_numbers};

impl MainView {
    pub(super) fn weekly_controls(
        &self,
        compact: bool,
        palette: Palette,
        cx: &Context<Self>,
    ) -> AnyElement {
        let status = |label| {
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap_2()
                .text_sm()
                .text_color(rgb(palette.muted))
                .child(label)
        };
        let retry = || {
            Button::new("retry-weekly")
                .small()
                .label("重新加载")
                .on_click(
                    cx.listener(|view, _, _, cx| Self::load_weekly_issues(view.feed_page(), cx)),
                )
        };
        let state = self.home_feed().borrow();
        match &state.weekly {
            Read::Ready(weekly) if weekly.selected().is_some() => {
                let step = |id, icon, label, index: Option<usize>| {
                    let target = index.and_then(|index| weekly.issues.get(index));
                    let number = target.map(|issue| issue.number);
                    Button::new(id)
                        .ghost()
                        .small()
                        .icon(icon)
                        .h(rems(2.))
                        .w(rems(1.75))
                        .tooltip(label)
                        .disabled(number.is_none())
                        .on_click(cx.listener(move |view, _, _, cx| {
                            if let Some(number) = number {
                                view.select_weekly(number, cx);
                            }
                        }))
                };
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap_1()
                    .child(step(
                        "older-weekly-issue",
                        IconName::ChevronLeft,
                        "上期",
                        Some(weekly.selected + 1),
                    ))
                    .child(WeeklyPicker {
                        issues: weekly.issues.clone(),
                        selected: weekly.selected,
                        compact,
                        palette,
                        view: cx.weak_entity(),
                        visit: Rc::downgrade(self.feed_page()),
                    })
                    .child(step(
                        "newer-weekly-issue",
                        IconName::ChevronRight,
                        "下期",
                        weekly.selected.checked_sub(1),
                    ))
                    .into_any_element()
            }
            Read::Ready(_) => status("暂无每周必看").child(retry()).into_any_element(),
            Read::Failed(error) => status("期数加载失败")
                .child(retry().tooltip(error.to_string()))
                .into_any_element(),
            Read::Idle | Read::Loading { .. } => status("正在加载期数…").into_any_element(),
        }
    }
}

#[derive(IntoElement)]
struct WeeklyPicker {
    issues: Rc<[WeeklyIssue]>,
    selected: usize,
    compact: bool,
    palette: Palette,
    view: WeakEntity<MainView>,
    visit: Weak<PageState>,
}

impl RenderOnce for WeeklyPicker {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let focus = window
            .use_keyed_state("weekly-issue-focus", cx, |_, cx| cx.focus_handle())
            .read(cx)
            .clone();
        let issue = &self.issues[self.selected];
        let palette = self.palette;
        let tint = rgb(if cx.theme().is_dark() {
            0xffffff
        } else {
            0x000000
        });
        let trigger = Button::new("weekly-issue")
            .small()
            .h(rems(2.))
            .custom(
                ButtonCustomVariant::new(cx)
                    .foreground(rgb(palette.ink).into())
                    .hover(tint.opacity(0.09).into())
                    .active(tint.opacity(0.13).into()),
            )
            .bg(tint.opacity(0.05))
            .border_1()
            .border_color(tint.opacity(0.08))
            .dropdown_caret(true)
            .track_focus(&focus)
            .font_features(tabular_numbers())
            .accessibility_label(format!("切换每周必看期数 · {}", issue.name))
            .child(issue_label(issue.number))
            .children(issue.dates.as_ref().filter(|_| !self.compact).map(|dates| {
                div()
                    .ml_1()
                    .text_color(rgb(palette.muted))
                    .child(date_range(dates))
            }));

        Popover::new("weekly-issue-popover")
            .anchor(Anchor::TopRight)
            .offset(px(4.))
            .p_1()
            .trigger(trigger)
            .on_open_change(move |&open, window, cx| {
                if !open {
                    window.focus(&focus, cx);
                }
            })
            .content(move |_, window, cx| {
                let popover = cx.weak_entity();
                let picker = window.use_keyed_state("weekly-issue-options", cx, |window, cx| {
                    let items = self
                        .issues
                        .iter()
                        .cloned()
                        .map(IssueOption)
                        .collect::<Vec<_>>();
                    let list = cx.new(|cx| {
                        let mut list = ListState::new(
                            IssueOptions {
                                items: SearchableVec::new(items),
                                current: self.issues[self.selected].number,
                                palette,
                            },
                            window,
                            cx,
                        )
                        .searchable(true);
                        list.scroll_to_item(
                            IndexPath::new(self.selected),
                            ScrollStrategy::Top,
                            window,
                            cx,
                        );
                        list
                    });
                    let focus = list.read(cx).focus_handle(cx);
                    let open = popover.clone();
                    window.on_next_frame(move |window, cx| {
                        if open
                            .upgrade()
                            .is_some_and(|popover| popover.read(cx).is_open())
                        {
                            window.focus(&focus, cx);
                        }
                    });
                    let view = self.view.clone();
                    let visit = self.visit.clone();
                    let subscription =
                        window.subscribe(&list, cx, move |list, event, window, cx| {
                            let ListEvent::Confirm(index) = event else {
                                return;
                            };
                            let Some(IssueOption(issue)) =
                                list.read(cx).delegate().items.item(*index)
                            else {
                                return;
                            };
                            let number = issue.number;
                            let _ = popover.update(cx, |popover, cx| popover.dismiss(window, cx));
                            let _ = view.update(cx, |view, cx| {
                                if let Some(page) = view.active_page(&visit)
                                    && page.feed().borrow().popular == Popular::Weekly
                                {
                                    view.select_weekly(number, cx);
                                }
                            });
                        });
                    IssueList {
                        list,
                        _subscription: subscription,
                    }
                });
                List::new(&picker.read(cx).list)
                    .w(rems(18.))
                    .max_h(rems(20.))
                    .small()
                    .search_placeholder("搜索期数或年份…")
            })
    }
}

struct IssueList {
    list: Entity<ListState<IssueOptions>>,
    _subscription: Subscription,
}

#[derive(Clone)]
struct IssueOption(WeeklyIssue);

impl SearchableListItem for IssueOption {
    type Value = u32;

    fn title(&self) -> SharedString {
        self.0.name.clone().into()
    }

    fn value(&self) -> &u32 {
        &self.0.number
    }

    fn matches(&self, query: &str) -> bool {
        match query.parse::<u32>() {
            Ok(number) => {
                self.0.number == number
                    || self
                        .0
                        .dates
                        .is_some_and(|dates| u32::try_from(dates.start.year()) == Ok(number))
            }
            Err(_) => self.0.name.contains(query),
        }
    }
}

struct IssueOptions {
    items: SearchableVec<IssueOption>,
    current: u32,
    palette: Palette,
}

impl ListDelegate for IssueOptions {
    type Item = ListItem;

    fn items_count(&self, section: usize, _: &App) -> usize {
        self.items.items_count(section)
    }

    fn render_item(
        &mut self,
        index: IndexPath,
        _: &mut Window,
        _: &mut Context<ListState<Self>>,
    ) -> Option<ListItem> {
        let option = self.items.item(index)?;
        let issue = &option.0;
        let current = issue.number == self.current;
        let accent = rgb(self.palette.accent);
        let date = match &issue.dates {
            Some(dates) => format!("{} · {}", dates.start.format("%Y"), date_range(dates)),
            None => issue.name.clone(),
        };
        Some(
            ListItem::new(issue.number as usize)
                .h(rems(32. / 14.))
                .px_2()
                .rounded_sm()
                .text_sm()
                .font_features(tabular_numbers())
                .accessibility_label(option.title())
                .when(current, |row| row.bg(accent.opacity(0.1)))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(div().flex_none().child(issue_label(issue.number)))
                        .child(
                            div()
                                .flex_1()
                                .truncate()
                                .text_right()
                                .text_color(rgb(self.palette.muted))
                                .child(date),
                        )
                        .child(div().flex().w_4().items_center().justify_center().when(
                            current,
                            |check| {
                                check.child(Icon::new(IconName::Check).small().text_color(accent))
                            },
                        )),
                ),
        )
    }

    fn render_empty(
        &mut self,
        _: &mut Window,
        _: &mut Context<ListState<Self>>,
    ) -> impl IntoElement {
        div()
            .p_3()
            .text_sm()
            .text_color(rgb(self.palette.muted))
            .child("未找到匹配的期数")
    }

    fn perform_search(
        &mut self,
        query: &str,
        window: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> Task<()> {
        self.items.perform_search(query, window, cx)
    }

    fn set_selected_index(
        &mut self,
        _: Option<IndexPath>,
        _: &mut Window,
        _: &mut Context<ListState<Self>>,
    ) {
    }
}

fn issue_label(number: u32) -> String {
    format!("第 {number} 期")
}

fn date_range(dates: &WeeklyIssueDates) -> String {
    format!(
        "{}–{}",
        dates.start.format("%m.%d"),
        dates.end.format("%m.%d")
    )
}
