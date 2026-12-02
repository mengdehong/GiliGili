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

use app_core::search::UserSort as UserSortOrder;
use app_core::search::{
    ArticleRegion, Category, ContentSort, Filters, UserKind, VideoDuration, VideoRegion,
};

use super::SearchView;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Choice {
    Default,
    Sort(ContentSort),
    Duration(VideoDuration),
    VideoZone(VideoRegion),
    Recent(u64),
    DateRange,
    UserType(UserKind),
    UserSort(UserSortOrder),
    ArticleZone(ArticleRegion),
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
            ("播放量", Sort(ContentSort::Views)),
            ("发布时间", Sort(ContentSort::Published)),
            ("弹幕量", Sort(ContentSort::Danmaku)),
            ("收藏量", Sort(ContentSort::Favorites)),
            ("评论量", Sort(ContentSort::Comments)),
        ],
    ),
    (
        Category::All,
        "视频时长",
        &[
            ("全部时长", Default),
            ("0–10 分钟", Duration(VideoDuration::UnderTenMinutes)),
            ("10–30 分钟", Duration(VideoDuration::TenToThirtyMinutes)),
            ("30–60 分钟", Duration(VideoDuration::ThirtyToSixtyMinutes)),
            ("60 分钟以上", Duration(VideoDuration::OverSixtyMinutes)),
        ],
    ),
    (
        Category::All,
        "视频分区",
        &[
            ("全部分区", Default),
            ("动画", VideoZone(VideoRegion::Animation)),
            ("番剧", VideoZone(VideoRegion::Bangumi)),
            ("国创", VideoZone(VideoRegion::ChineseAnimation)),
            ("音乐", VideoZone(VideoRegion::Music)),
            ("舞蹈", VideoZone(VideoRegion::Dance)),
            ("游戏", VideoZone(VideoRegion::Games)),
            ("知识", VideoZone(VideoRegion::Knowledge)),
            ("科技", VideoZone(VideoRegion::Technology)),
            ("运动", VideoZone(VideoRegion::Sports)),
            ("汽车", VideoZone(VideoRegion::Cars)),
            ("生活", VideoZone(VideoRegion::Life)),
            ("美食", VideoZone(VideoRegion::Food)),
            ("动物", VideoZone(VideoRegion::Animals)),
            ("鬼畜", VideoZone(VideoRegion::Kichiku)),
            ("时尚", VideoZone(VideoRegion::Fashion)),
            ("资讯", VideoZone(VideoRegion::News)),
            ("娱乐", VideoZone(VideoRegion::Entertainment)),
            ("影视", VideoZone(VideoRegion::Film)),
            ("纪录片", VideoZone(VideoRegion::Documentaries)),
            ("电影", VideoZone(VideoRegion::Movies)),
            ("电视剧", VideoZone(VideoRegion::Series)),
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
            ("UP 主", UserType(UserKind::Creator)),
            ("普通用户", UserType(UserKind::Regular)),
            ("认证用户", UserType(UserKind::Verified)),
        ],
    ),
    (
        Category::User,
        "用户排序",
        &[
            ("默认排序", Default),
            ("粉丝数从高到低", UserSort(UserSortOrder::MostFollowers)),
            ("粉丝数从低到高", UserSort(UserSortOrder::FewestFollowers)),
            ("等级从高到低", UserSort(UserSortOrder::HighestLevel)),
            ("等级从低到高", UserSort(UserSortOrder::LowestLevel)),
        ],
    ),
    (
        Category::Article,
        "专栏分区",
        &[
            ("全部分区", Default),
            ("动画", ArticleZone(ArticleRegion::Animation)),
            ("游戏", ArticleZone(ArticleRegion::Games)),
            ("影视", ArticleZone(ArticleRegion::Film)),
            ("生活", ArticleZone(ArticleRegion::Life)),
            ("兴趣", ArticleZone(ArticleRegion::Interests)),
            ("轻小说", ArticleZone(ArticleRegion::LightNovels)),
            ("科技", ArticleZone(ArticleRegion::Technology)),
            ("笔记", ArticleZone(ArticleRegion::Notes)),
        ],
    ),
    (
        Category::Article,
        "专栏排序",
        &[
            ("综合排序", Default),
            ("最新发布", Sort(ContentSort::Published)),
            ("最多点击", Sort(ContentSort::Views)),
            ("最多喜欢", Sort(ContentSort::Likes)),
            ("最多评论", Sort(ContentSort::Comments)),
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
                VideoZone(zone) => filters.video_region = Some(zone),
                Recent(days) => {
                    filters.published =
                        Some(recent_range(Local::now(), days).ok_or("系统日期无效。")?);
                }
                DateRange => {
                    filters.published = Some(self.date_range(cx).ok_or("请选择完整的日期区间。")?);
                }
                UserSort(order) => filters.user_sort = Some(order),
                UserType(kind) => filters.user_kind = Some(kind),
                ArticleZone(zone) => filters.article_region = Some(zone),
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
