use chrono::{DateTime, Days, Local, NaiveDate, TimeZone};

use gpui_kit::{
    App, Context, Div, Entity, SharedString, Subscription, Window,
    component::{
        IndexPath,
        date_picker::{DatePicker, DatePickerEvent, DatePickerState},
        searchable_list::SearchableListItem,
        select::{Select, SelectEvent, SelectState},
    },
    div,
    prelude::*,
    rems,
};

use giligili::bilibili::search::{Category, Filters};

use super::SearchView;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Choice {
    Default,
    Sort(&'static str),
    Duration(u8),
    VideoZone(u32),
    Recent(u64),
    DateRange,
    UserType(u8),
    UserSort(&'static str, u8),
    ArticleZone(u32),
}

type Choices = &'static [(&'static str, Choice)];
type Picker = SelectState<Vec<FilterOption>>;

#[derive(Clone, Copy)]
struct FilterOption(&'static str, Choice);

impl SearchableListItem for FilterOption {
    type Value = Choice;

    fn title(&self) -> SharedString {
        self.0.into()
    }

    fn value(&self) -> &Choice {
        &self.1
    }
}

use Choice::*;

const FILTERS: &[(Category, &str, Choices)] = &[
    (
        Category::All,
        "视频排序",
        &[
            ("默认排序", Default),
            ("播放量", Sort("click")),
            ("发布时间", Sort("pubdate")),
            ("弹幕量", Sort("dm")),
            ("收藏量", Sort("stow")),
            ("评论量", Sort("scores")),
        ],
    ),
    (
        Category::All,
        "视频时长",
        &[
            ("全部时长", Default),
            ("0–10 分钟", Duration(1)),
            ("10–30 分钟", Duration(2)),
            ("30–60 分钟", Duration(3)),
            ("60 分钟以上", Duration(4)),
        ],
    ),
    (
        Category::All,
        "视频分区",
        &[
            ("全部分区", Default),
            ("动画", VideoZone(1)),
            ("番剧", VideoZone(13)),
            ("国创", VideoZone(167)),
            ("音乐", VideoZone(3)),
            ("舞蹈", VideoZone(129)),
            ("游戏", VideoZone(4)),
            ("知识", VideoZone(36)),
            ("科技", VideoZone(188)),
            ("运动", VideoZone(234)),
            ("汽车", VideoZone(223)),
            ("生活", VideoZone(160)),
            ("美食", VideoZone(211)),
            ("动物", VideoZone(217)),
            ("鬼畜", VideoZone(119)),
            ("时尚", VideoZone(155)),
            ("资讯", VideoZone(202)),
            ("娱乐", VideoZone(5)),
            ("影视", VideoZone(181)),
            ("纪录片", VideoZone(177)),
            ("电影", VideoZone(23)),
            ("电视剧", VideoZone(11)),
        ],
    ),
    (
        Category::All,
        "发布时间",
        &[
            ("全部日期", Default),
            ("最近一天", Recent(1)),
            ("最近一周", Recent(7)),
            ("最近半年", Recent(180)),
            ("自定义日期", DateRange),
        ],
    ),
    (
        Category::User,
        "用户类型",
        &[
            ("全部用户", Default),
            ("UP 主", UserType(1)),
            ("普通用户", UserType(2)),
            ("认证用户", UserType(3)),
        ],
    ),
    (
        Category::User,
        "用户排序",
        &[
            ("默认排序", Default),
            ("粉丝数从高到低", UserSort("fans", 0)),
            ("粉丝数从低到高", UserSort("fans", 1)),
            ("等级从高到低", UserSort("level", 0)),
            ("等级从低到高", UserSort("level", 1)),
        ],
    ),
    (
        Category::Article,
        "专栏分区",
        &[
            ("全部分区", Default),
            ("动画", ArticleZone(2)),
            ("游戏", ArticleZone(1)),
            ("影视", ArticleZone(28)),
            ("生活", ArticleZone(3)),
            ("兴趣", ArticleZone(29)),
            ("轻小说", ArticleZone(16)),
            ("科技", ArticleZone(17)),
            ("笔记", ArticleZone(41)),
        ],
    ),
    (
        Category::Article,
        "专栏排序",
        &[
            ("综合排序", Default),
            ("最新发布", Sort("pubdate")),
            ("最多点击", Sort("click")),
            ("最多喜欢", Sort("attention")),
            ("最多评论", Sort("scores")),
        ],
    ),
];

pub(super) struct SearchFilters {
    pickers: Vec<Entity<Picker>>,
    dates: Entity<DatePickerState>,
    _subscriptions: Vec<Subscription>,
}

impl SearchFilters {
    pub(super) fn new(window: &mut Window, cx: &mut Context<SearchView>) -> Self {
        let mut subscriptions = Vec::new();
        let pickers = FILTERS
            .iter()
            .map(|(_, _, choices)| {
                let picker = cx.new(|cx| {
                    Picker::new(
                        choices
                            .iter()
                            .map(|&(title, choice)| FilterOption(title, choice))
                            .collect(),
                        Some(IndexPath::default()),
                        window,
                        cx,
                    )
                });
                subscriptions.push(cx.subscribe_in(
                    &picker,
                    window,
                    |view, _, _: &SelectEvent<_>, window, cx| {
                        view.reload_results(window, cx);
                    },
                ));
                picker
            })
            .collect::<Vec<_>>();
        let publication = FILTERS
            .iter()
            .zip(&pickers)
            .find_map(|((_, _, choices), picker)| {
                choices
                    .iter()
                    .any(|(_, choice)| *choice == DateRange)
                    .then(|| picker.clone())
            })
            .expect("the publication filter contains a custom date range");
        let dates = cx.new(|cx| DatePickerState::range(window, cx));
        subscriptions.push(cx.subscribe_in(
            &dates,
            window,
            move |view, _, DatePickerEvent::Change(date), window, cx| {
                if date.start().is_none()
                    && date.end().is_none()
                    && publication.read(cx).selected_value() == Some(&DateRange)
                {
                    publication.update(cx, |picker, cx| {
                        picker.set_selected_value(&Default, window, cx);
                    });
                }
                view.reload_results(window, cx);
            },
        ));
        Self {
            pickers,
            dates,
            _subscriptions: subscriptions,
        }
    }

    pub(super) fn filters(&self, category: Category, cx: &App) -> Result<Filters, &'static str> {
        let mut filters = Filters::default();
        for (picker, (group, _, _)) in self.pickers.iter().zip(FILTERS) {
            if *group != category {
                continue;
            }
            match picker.read(cx).selected_value().copied().unwrap_or(Default) {
                Default => {}
                Sort(order) => filters.order = Some(order),
                Duration(duration) => filters.duration = Some(duration),
                VideoZone(zone) => filters.tids = Some(zone),
                Recent(days) => {
                    filters.published =
                        Some(recent_range(Local::now(), days).ok_or("系统日期无效。")?);
                }
                DateRange => {
                    filters.published = Some(self.date_range(cx).ok_or("请选择完整的日期区间。")?);
                }
                UserSort(order, direction) => {
                    filters.order = Some(order);
                    filters.order_sort = Some(direction);
                }
                UserType(kind) => filters.user_type = Some(kind),
                ArticleZone(zone) => filters.category_id = Some(zone),
            }
        }
        Ok(filters)
    }

    fn date_range(&self, cx: &App) -> Option<(u64, u64)> {
        let dates = self.dates.read(cx).date();
        let start = dates.start()?;
        let end = dates.end()?;
        let start = NaiveDate::from_ymd_opt(
            start.year().into(),
            start.month().try_into().ok()?,
            start.day().try_into().ok()?,
        )?;
        let end = NaiveDate::from_ymd_opt(
            end.year().into(),
            end.month().try_into().ok()?,
            end.day().try_into().ok()?,
        )?;
        date_bounds(start, end, &Local)
    }

    pub(super) fn render(&self, category: Category, cx: &App) -> Div {
        let mut row = div().flex().flex_wrap().gap_2().items_center();
        for (picker, (group, label, _)) in self.pickers.iter().zip(FILTERS) {
            if *group == category {
                row = row.child(
                    div()
                        .w(rems(9.125))
                        .max_w_full()
                        .flex_none()
                        .child(Select::new(picker).accessibility_label(*label)),
                );
                if picker.read(cx).selected_value() == Some(&DateRange) {
                    row = row.child(
                        DatePicker::new(&self.dates)
                            .placeholder("选择日期区间")
                            .cleanable(true),
                    );
                }
            }
        }
        row
    }
}

fn recent_range<Tz: TimeZone>(now: DateTime<Tz>, days: u64) -> Option<(u64, u64)> {
    let end = now.date_naive();
    let start = end.checked_sub_days(Days::new(days - 1))?;
    date_bounds(start, end, &now.timezone())
}

fn date_bounds(start: NaiveDate, end: NaiveDate, timezone: &impl TimeZone) -> Option<(u64, u64)> {
    let start = timezone
        .from_local_datetime(&start.and_hms_opt(0, 0, 0)?)
        .earliest()?
        .timestamp();
    let end = timezone
        .from_local_datetime(&end.and_hms_opt(23, 59, 59)?)
        .latest()?
        .timestamp();
    Some((start.try_into().ok()?, end.try_into().ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recent_intervals_include_today_and_end_at_local_midnight() {
        let timezone = chrono::FixedOffset::east_opt(8 * 3_600).unwrap();
        let now = timezone.with_ymd_and_hms(2026, 12, 2, 1, 58, 3).unwrap();
        assert_eq!(recent_range(now, 1), Some((1_796_140_800, 1_796_227_199)));
        assert_eq!(recent_range(now, 7), Some((1_795_622_400, 1_796_227_199)));
        assert_eq!(recent_range(now, 180), Some((1_780_675_200, 1_796_227_199)));
    }
}
