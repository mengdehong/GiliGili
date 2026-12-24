use super::*;
use crate::sidebar::Sidebar;
use app_core::feed::preferences::FilterField;
use mobile_client::preferences::feed::TextField;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Setting {
    Muted,
    Autoplay,
    Comment(Control),
    Rate,
    Hold,
    Quality,
    Remember,
    EndBehavior,
    Skip,
    Credits(PgcKind),
    SubtitlePolicy,
    CaptionPosition,
    CaptionScale,
    Rules,
    Feed,
    Navigation,
    Density,
    ManageAccounts,
    Shortcuts,
    Source,
    Keep,
    Search(Option<SearchHint>),
    More(Detail),
    Order(navigation::Group),
    Width(Sidebar),
    Filter(TextField),
    Exempt,
    Related,
    Hidden,
}

impl Setting {
    pub(super) fn id(self) -> &'static str {
        self.info().0
    }

    pub(super) fn title(self) -> &'static str {
        self.info().1
    }

    fn info(self) -> (&'static str, &'static str) {
        match self {
            Self::More(detail) => detail.info(),
            Self::Order(group) => (group.id(), group.title()),
            Self::Width(side) => (
                match side {
                    Sidebar::Navigation => "settings-rail-width",
                    Sidebar::Detail => "settings-detail-width",
                    Sidebar::Fullscreen => "settings-fullscreen-width",
                },
                side.title(),
            ),
            Self::Filter(field) => (
                match field {
                    TextField::Titles => "settings-title-words",
                    TextField::Categories => "settings-category-words",
                    TextField::Rule(FilterField::Pattern) => "settings-title-pattern",
                    TextField::Rule(FilterField::Duration) => "settings-min-duration",
                    TextField::Rule(FilterField::Views) => "settings-min-views",
                    TextField::Rule(FilterField::Likes) => "settings-min-likes",
                },
                field.label(),
            ),
            Self::Exempt => ("settings-exempt", "已关注 UP 主豁免"),
            Self::Related => ("settings-related", "同时过滤相关推荐"),
            Self::Hidden => ("settings-hidden", "屏蔽的 UP 主"),
            Self::Source => ("settings-source", "首页推荐来源"),
            Self::Keep => ("settings-keep", "刷新时保留已加载的推荐"),
            Self::Search(None) => ("settings-search-record", "记录搜索历史"),
            Self::Search(Some(SearchHint::Suggestions)) => {
                ("settings-search-suggestions", "搜索联想")
            }
            Self::Search(Some(SearchHint::Hot)) => ("settings-search-hot", "热搜"),
            Self::Search(Some(SearchHint::Discovery)) => ("settings-search-discovery", "搜索发现"),
            Self::Search(Some(SearchHint::Default)) => ("settings-search-default", "默认搜索词"),
            Self::ManageAccounts => ("settings-manage-accounts", "账号管理"),
            Self::Shortcuts => ("settings-shortcuts", "键盘快捷键"),
            Self::Muted => ("settings-muted", "默认静音"),
            Self::Autoplay => ("settings-autoplay", "自动播放"),
            Self::Comment(control) => (comment_setting(control).0, control.label()),
            Self::Rate => ("settings-rate", "播放倍速"),
            Self::Hold => ("settings-hold", "长按临时倍速"),
            Self::Quality => ("settings-quality", "默认清晰度"),
            Self::Remember => ("settings-remember", "本机观看和搜索记录"),
            Self::EndBehavior => ("settings-end-behavior", "播完后"),
            Self::Skip => ("settings-skip", "快进与快退步长"),
            Self::Credits(kind) => (
                match kind {
                    PgcKind::Opening => "settings-opening",
                    PgcKind::Ending => "settings-ending",
                },
                kind.label(),
            ),
            Self::SubtitlePolicy => ("settings-subtitles", "默认字幕"),
            Self::CaptionPosition => ("settings-caption-position", "字幕位置"),
            Self::CaptionScale => ("settings-caption-scale", "字幕大小"),
            Self::Rules => ("settings-comment-rules", "弹幕屏蔽词"),
            Self::Feed => ("settings-feed", "首页推荐与过滤"),
            Self::Navigation => ("settings-home-start", "启动时打开"),
            Self::Density => ("settings-density", "卡片密度"),
        }
    }

    /// Helper description adapted to the active [`InputMode`] so touch phones
    /// never show remote-only hints and Apple TV never shows Android-only Menu hints.
    pub(super) fn description(self, input: InputMode) -> &'static str {
        match self {
            Self::Source => "自动模式下，推荐账号有 App 凭据时使用 App 端，否则使用 Web 端。",
            Self::Search(None) => "选择「本次不记」或「始终不记」时暂停保存，已有记录保留。",
            Self::Search(Some(SearchHint::Suggestions)) => {
                "仅在搜索页打开联想后，才会向哔哩哔哩发送输入中的关键词。"
            }
            Self::Comment(control) => comment_setting(control).1,
            Self::Hold => match input {
                InputMode::Touch => "长按画面加速，松开恢复。",
                InputMode::PointerKeyboard => "按住画面或右方向键加速，松开恢复。",
                InputMode::DpadRemote => "按住遥控器右方向键加速，松开恢复。",
                InputMode::SiriRemote => "按住遥控器右侧加速，松开恢复。",
            },
            Self::Quality => "可用清晰度取决于片源和账号权限。",
            Self::Remember => {
                "「本次不记」持续到进程结束，保留已有记录，不影响账号请求、图片缓存和手动保存。"
            }
            Self::EndBehavior => "「跟随来源」仅在队列中连播。",
            Self::Credits(PgcKind::Opening) => "片头片尾使用官方标记，跳过后可拖回重看。",
            Self::SubtitlePolicy => {
                "优先人工字幕。「仅静音 AI」只在静音且没有人工字幕时启用 AI 字幕。"
            }
            Self::Rules => "仅本机生效，在线和离线点播共用。",
            _ => "",
        }
    }

    pub(super) fn field(self, p: &Preferences) -> Field {
        use Field::*;
        match self {
            Self::More(detail) => Link(detail.summary(p)),
            Self::Order(_) => Link(String::new()),
            Self::Width(side) => Link(navigation::width_label(side, side.value(p.sidebars))),
            Self::Filter(field) => Link(feed::detail(field, &p.feed)),
            Self::Exempt => toggle(p.feed.filters.exempt_followed, |p, b| {
                p.feed.filters.exempt_followed = b
            }),
            Self::Related => toggle(p.feed.filters.apply_to_related, |p, b| {
                p.feed.filters.apply_to_related = b
            }),
            Self::Hidden => Link("本机名单".into()),
            Self::Source => choices(
                p.feed.source,
                app_core::feed::preferences::FeedPrefs::SOURCES,
                |p, v| p.feed.source = v,
            ),
            Self::Keep => toggle(p.feed.keep_on_refresh, |p, b| p.feed.keep_on_refresh = b),
            Self::Search(hint) => Switch(p.search.is_some_and(|o| o.get(hint)), None),
            Self::Autoplay => toggle(p.autoplay, |p, b| p.autoplay = b),
            Self::Muted => toggle(p.muted, |p, b| p.muted = b),
            Self::Comment(control) if control.toggle() => {
                toggle(control.selected(&p.danmaku) == 1, move |p, b| {
                    control.apply(&mut p.danmaku, usize::from(b))
                })
            }
            Self::Comment(control) => Menu {
                selected: control.selected(&p.danmaku),
                labels: control.labels(),
                write: Box::new(move |p, i| control.apply(&mut p.danmaku, i)),
            },
            Self::Credits(kind) => choices(
                p.segments().for_pgc(kind),
                Policy::ALL.map(|v| (v, v.label())),
                move |p, v| match kind {
                    PgcKind::Opening => p.opening = v,
                    PgcKind::Ending => p.ending = v,
                },
            ),
            Self::Density => choices(
                p.card_density,
                CardDensity::ALL.map(|v| (v, v.label())),
                |p, v| p.card_density = v,
            ),
            Self::Remember => choices(
                p.history_mode,
                HistoryMode::ALL.map(|v| (v, v.label())),
                |p, v| p.history_mode = v,
            ),
            Self::EndBehavior => choices(p.end_behavior, END_BEHAVIORS, |p, v| p.end_behavior = v),
            Self::Hold => choices(
                p.hold_rate,
                HOLD_RATES.map(|v| {
                    (
                        v,
                        match v {
                            HoldRate::Fixed(rate) => format!("{}×", f64::from(rate) / 100.),
                            HoldRate::Double => "当前速度的两倍，最高 4×".to_owned(),
                        },
                    )
                }),
                |p, v| p.hold_rate = v,
            ),
            Self::Rate => choices(
                p.rate_percent,
                RATES
                    .iter()
                    .map(|&v| (v, format!("{}×", f64::from(v) / 100.))),
                |p, v| p.rate_percent = v,
            ),
            Self::Quality => choices(p.quality, QUALITIES.map(|v| (v, v.label())), |p, v| {
                p.quality = v
            }),
            Self::SubtitlePolicy => choices(p.subtitle_policy, SubtitlePolicy::ALL, |p, v| {
                p.subtitle_policy = v
            }),
            Self::CaptionPosition => choices(
                p.caption_position,
                CaptionPosition::ALL.map(|v| (v, v.label())),
                |p, v| p.caption_position = v,
            ),
            Self::CaptionScale => choices(
                p.caption_scale,
                CAPTION_SCALES.map(|v| (v, format!("{v}%"))),
                |p, v| p.caption_scale = v,
            ),
            Self::Skip => choices(
                p.skip_seconds,
                SKIP_SECONDS.map(|v| (v, format!("{v} 秒"))),
                |p, v| p.skip_seconds = v,
            ),
            Self::ManageAccounts => Link("登录与分场景设置".into()),
            Self::Shortcuts => Link("查看".into()),
            Self::Feed => Link(feed::source_label(&p.feed).into()),
            Self::Navigation => Link(p.navigation.home_start.label().into()),
            Self::Rules => Link(format!("{} 条", p.danmaku.rules().len())),
        }
    }

    pub(super) fn value(self, p: &Preferences) -> String {
        match self {
            Self::Hold if p.hold_rate == HoldRate::Double => "当前 2×，最高 4×".into(),
            Self::Comment(control) => control.value(&p.danmaku),
            _ => self.field(p).value(),
        }
    }

    pub(super) fn apply(self, prefs: &Preferences, choice: usize) -> Preferences {
        let mut next = prefs.clone();
        match self.field(prefs) {
            Field::Switch(_, Some(write)) if choice < 2 => write(&mut next, choice == 1),
            Field::Menu { labels, write, .. } if choice < labels.len() => write(&mut next, choice),
            _ => {}
        }
        next
    }
}

type Write<T> = Box<dyn Fn(&mut Preferences, T)>;

pub(super) enum Field {
    Switch(bool, Option<Write<bool>>),
    Menu {
        selected: usize,
        labels: Vec<String>,
        write: Write<usize>,
    },
    Link(String),
}

impl Field {
    pub(super) fn selected(&self) -> usize {
        match self {
            Self::Switch(b, _) => usize::from(*b),
            Self::Menu { selected, .. } => *selected,
            Self::Link(_) => 0,
        }
    }
    pub(super) fn count(&self) -> usize {
        match self {
            Self::Switch(..) => 2,
            Self::Menu { labels, .. } => labels.len(),
            Self::Link(_) => 0,
        }
    }
    pub(super) fn value(self) -> String {
        match self {
            Self::Switch(true, _) => "开启".to_owned(),
            Self::Switch(false, _) => "关闭".to_owned(),
            Self::Menu {
                labels, selected, ..
            } => labels.into_iter().nth(selected).unwrap_or_default(),
            Self::Link(value) => value,
        }
    }
}

fn toggle(checked: bool, write: impl Fn(&mut Preferences, bool) + 'static) -> Field {
    Field::Switch(checked, Some(Box::new(write)))
}

fn choices<T: Copy + PartialEq + 'static>(
    current: T,
    entries: impl IntoIterator<Item = (T, impl Into<String>)>,
    change: impl Fn(&mut Preferences, T) + 'static,
) -> Field {
    let (values, labels): (Vec<_>, Vec<_>) =
        entries.into_iter().map(|(v, s)| (v, s.into())).unzip();
    let selected = values
        .iter()
        .position(|v| *v == current)
        .unwrap_or_default();
    Field::Menu {
        selected,
        labels,
        write: Box::new(move |p, i| {
            if let Some(&value) = values.get(i) {
                change(p, value)
            }
        }),
    }
}

fn comment_setting(control: Control) -> (&'static str, &'static str) {
    match control {
        Control::Enabled => ("settings-danmaku", ""),
        Control::Style => ("settings-dm-style", "同时调整字号、字重、描边和行距。"),
        Control::Opacity => ("settings-dm-opacity", ""),
        Control::Area => ("settings-dm-area", "从画面顶部起算，另留字幕区域。"),
        Control::Subjects => ("settings-dm-subjects", "下载在线遮罩会额外消耗流量。"),
        Control::Duration => ("settings-dm-duration", "时长越长，滚动越慢。"),
        Control::FixedDuration => ("settings-dm-fixed-duration", ""),
        Control::FixedSpeed => ("settings-dm-speed", "长弹幕会停留更久。"),
        Control::Merge => (
            "settings-dm-merge",
            "合并 5 秒内的相同内容，保留自己发送的弹幕。",
        ),
        Control::Convert => ("settings-dm-convert", ""),
        Control::Massive => ("settings-dm-massive", "轨道不足时允许滚动弹幕重叠。"),
        Control::Weight => ("settings-dm-weight", "等级越高，保留的弹幕越少。"),
        Control::Scroll => ("settings-dm-scroll", "包含反向滚动。"),
        Control::Top => ("settings-dm-top", ""),
        Control::Bottom => ("settings-dm-bottom", ""),
        Control::Colored => ("settings-dm-colored", ""),
    }
}

const QUALITIES: [VideoQualityPreference; 5] = [
    VideoQualityPreference::Automatic,
    VideoQualityPreference::Fixed(VideoQuality::P1080),
    VideoQualityPreference::Fixed(VideoQuality::P720),
    VideoQualityPreference::Fixed(VideoQuality::P480),
    VideoQualityPreference::Fixed(VideoQuality::P360),
];
