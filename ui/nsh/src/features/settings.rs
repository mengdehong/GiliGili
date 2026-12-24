pub(crate) mod feed;
mod large_screen;
mod navigation;
mod phone;
mod rules;
mod search;

use app_core::history::SearchHint;
use app_core::segments::{PgcKind, Policy};
use app_core::streams::{VideoQuality, VideoQualityPreference};
use mobile_client::comments::Control;
use mobile_client::preferences::{
    CAPTION_SCALES, CaptionPosition, CardDensity, HOLD_RATES, HistoryMode, Preferences, RATES,
    SKIP_SECONDS,
};

use super::feed::{Browser, PageRail};
use super::*;
use crate::{
    kit::{
        controls::{
            grouped_row, grouped_surface, inset_divider, section_header, switch_row,
            value_indicator,
        },
        focus::reveal_focused,
        navigation::{toolbar, toolbar_button},
        picker::{choice_header, choice_panel},
        sheet::{Popover, option_row},
    },
    policy::{InputMode, UiFamily},
    tokens::{self, TypeScale},
};
use media_core::playback::{HoldRate, SubtitlePolicy};
use ui_model::playlist::END_BEHAVIORS;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Category {
    Playback,
    Appearance,
    Danmaku,
    Subtitles,
    Privacy,
    Content,
    Accounts,
}

type Group = (&'static str, &'static [Setting]);

impl Category {
    const PHONE: [Self; 5] = [
        Self::Playback,
        Self::Appearance,
        Self::Danmaku,
        Self::Subtitles,
        Self::Privacy,
    ];

    fn title(self) -> &'static str {
        match self {
            Self::Playback => "播放与画质",
            Self::Appearance => "外观与导航",
            Self::Danmaku => "弹幕与屏蔽",
            Self::Subtitles => "字幕设置",
            Self::Privacy => "记录与隐私",
            Self::Content => "内容",
            Self::Accounts => "账号",
        }
    }

    fn groups(self, phone: bool) -> &'static [Group] {
        use Setting::*;
        match self {
            Self::Playback => &[
                ("播放与画质", &[Autoplay, Muted, Quality]),
                ("播放与交互", &[Rate, Hold, Skip]),
                (
                    "连播与跳过",
                    &[
                        EndBehavior,
                        Credits(PgcKind::Opening),
                        Credits(PgcKind::Ending),
                    ],
                ),
            ],
            Self::Appearance if phone => &[("外观与导航", &[Navigation, Feed, Density])],
            Self::Appearance => &[("排版与布局", &[Navigation, Density])],
            Self::Danmaku => &[
                ("弹幕与屏蔽", &[Comment(Control::Enabled), Rules]),
                (
                    "显示效果",
                    &[
                        Comment(Control::Style),
                        Comment(Control::Opacity),
                        Comment(Control::Area),
                        Comment(Control::Subjects),
                    ],
                ),
                (
                    "速度与时长",
                    &[
                        Comment(Control::Duration),
                        Comment(Control::FixedDuration),
                        Comment(Control::FixedSpeed),
                    ],
                ),
                (
                    "过滤与处理",
                    &[
                        Comment(Control::Merge),
                        Comment(Control::Convert),
                        Comment(Control::Massive),
                        Comment(Control::Weight),
                    ],
                ),
                (
                    "弹幕类型",
                    &[
                        Comment(Control::Scroll),
                        Comment(Control::Top),
                        Comment(Control::Bottom),
                        Comment(Control::Colored),
                    ],
                ),
            ],
            Self::Subtitles => &[("字幕设置", &[SubtitlePolicy, CaptionPosition, CaptionScale])],
            Self::Privacy if phone => &[("记录与隐私", &[Remember])],
            Self::Privacy => &[("记录与隐私", &[Remember]), ("操作", &[Shortcuts])],
            Self::Content => &[
                ("首页推荐", &[Source, Keep]),
                (
                    "搜索",
                    &[
                        Search(None),
                        Search(Some(SearchHint::Suggestions)),
                        Search(Some(SearchHint::Hot)),
                        Search(Some(SearchHint::Discovery)),
                        Search(Some(SearchHint::Default)),
                    ],
                ),
                ("屏蔽与过滤", &[Feed]),
            ],
            Self::Accounts => &[("账号与用途", &[ManageAccounts])],
        }
    }

    fn items(self, phone: bool) -> impl Iterator<Item = Setting> {
        self.groups(phone)
            .iter()
            .flat_map(|(_, items)| items.iter().copied())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Setting {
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
}

impl Setting {
    fn id(self) -> &'static str {
        match self {
            Self::Source => "settings-source",
            Self::Keep => "settings-keep",
            Self::Search(None) => "settings-search-record",
            Self::Search(Some(SearchHint::Suggestions)) => "settings-search-suggestions",
            Self::Search(Some(SearchHint::Hot)) => "settings-search-hot",
            Self::Search(Some(SearchHint::Discovery)) => "settings-search-discovery",
            Self::Search(Some(SearchHint::Default)) => "settings-search-default",
            Self::ManageAccounts => "settings-manage-accounts",
            Self::Shortcuts => "settings-shortcuts",
            Self::Muted => "settings-muted",
            Self::Autoplay => "settings-autoplay",
            Self::Comment(control) => comment_setting(control).0,
            Self::Rate => "settings-rate",
            Self::Hold => "settings-hold",
            Self::Quality => "settings-quality",
            Self::Remember => "settings-remember",
            Self::EndBehavior => "settings-end-behavior",
            Self::Skip => "settings-skip",
            Self::Credits(PgcKind::Opening) => "settings-opening",
            Self::Credits(PgcKind::Ending) => "settings-ending",
            Self::SubtitlePolicy => "settings-subtitles",
            Self::CaptionPosition => "settings-caption-position",
            Self::CaptionScale => "settings-caption-scale",
            Self::Rules => "settings-comment-rules",
            Self::Feed => "settings-feed",
            Self::Navigation => "settings-navigation",
            Self::Density => "settings-density",
        }
    }

    fn title(self) -> &'static str {
        match self {
            Self::Source => "首页推荐来源",
            Self::Keep => "刷新时保留已加载的推荐",
            Self::Search(None) => "记录搜索历史",
            Self::Search(Some(SearchHint::Suggestions)) => "搜索联想",
            Self::Search(Some(SearchHint::Hot)) => "热搜",
            Self::Search(Some(SearchHint::Discovery)) => "搜索发现",
            Self::Search(Some(SearchHint::Default)) => "默认搜索词",
            Self::ManageAccounts => "账号管理",
            Self::Shortcuts => "键盘快捷键",
            Self::Muted => "默认静音",
            Self::Autoplay => "自动播放",
            Self::Comment(control) => control.label(),
            Self::Rate => "播放倍速",
            Self::Hold => "长按临时倍速",
            Self::Quality => "默认清晰度",
            Self::Remember => "本机观看和搜索记录",
            Self::EndBehavior => "播完后",
            Self::Skip => "快进与快退步长",
            Self::Credits(kind) => kind.label(),
            Self::SubtitlePolicy => "默认字幕",
            Self::CaptionPosition => "字幕位置",
            Self::CaptionScale => "字幕大小",
            Self::Rules => "弹幕屏蔽词",
            Self::Feed => "首页推荐与过滤",
            Self::Navigation => "首页与导航",
            Self::Density => "卡片密度",
        }
    }

    /// Helper description adapted to the active [`InputMode`] so touch phones
    /// never show remote-only hints and Apple TV never shows Android-only Menu hints.
    fn description(self, input: InputMode) -> &'static str {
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

    fn choices(self) -> Vec<String> {
        match self {
            Self::Source => app_core::feed::preferences::FeedPrefs::SOURCES
                .iter()
                .map(|(_, text)| (*text).to_owned())
                .collect(),
            Self::Comment(control) => control.labels(),
            Self::Credits(_) => Policy::ALL.map(|p| p.label().to_owned()).to_vec(),
            Self::Density => CardDensity::ALL.map(|d| d.label().to_owned()).to_vec(),
            Self::Remember => HistoryMode::ALL
                .map(|mode| mode.label().to_owned())
                .to_vec(),
            Self::EndBehavior => END_BEHAVIORS
                .iter()
                .map(|(_, label)| (*label).into())
                .collect(),
            Self::ManageAccounts
            | Self::Shortcuts
            | Self::Rules
            | Self::Feed
            | Self::Navigation => vec![],
            Self::Hold => HOLD_RATES
                .iter()
                .map(|r| match r {
                    HoldRate::Fixed(rate) => format!("{}×", f64::from(*rate) / 100.),
                    HoldRate::Double => "当前速度的两倍，最高 4×".to_owned(),
                })
                .collect(),
            Self::Rate => RATES
                .iter()
                .map(|rate| format!("{:.2}×", f64::from(*rate) / 100.))
                .collect(),
            Self::Quality => QUALITIES
                .iter()
                .map(|quality| quality.label().to_owned())
                .collect(),
            Self::SubtitlePolicy => SubtitlePolicy::ALL
                .iter()
                .map(|(_, label)| (*label).to_owned())
                .collect(),
            Self::CaptionPosition => CaptionPosition::ALL
                .iter()
                .map(|p| p.label().into())
                .collect(),
            Self::CaptionScale => CAPTION_SCALES.iter().map(|s| format!("{s}%")).collect(),
            Self::Skip => SKIP_SECONDS
                .iter()
                .map(|seconds| format!("{seconds} 秒"))
                .collect(),
            _ => vec!["关闭".into(), "开启".into()],
        }
    }

    fn selected(self, prefs: &Preferences) -> usize {
        match self {
            Self::Source => app_core::feed::preferences::FeedPrefs::SOURCES
                .iter()
                .position(|(source, _)| *source == prefs.feed.source)
                .unwrap_or_default(),
            Self::Keep => usize::from(prefs.feed.keep_on_refresh),
            Self::Search(hint) => usize::from(prefs.search.is_some_and(|o| o.get(hint))),
            Self::Muted => usize::from(prefs.muted),
            Self::Autoplay => usize::from(prefs.autoplay),
            Self::Comment(control) => control.selected(&prefs.danmaku),
            Self::Credits(kind) => {
                let policy = prefs.segments().for_pgc(kind);
                Policy::ALL
                    .iter()
                    .position(|&p| p == policy)
                    .unwrap_or_default()
            }
            Self::ManageAccounts
            | Self::Shortcuts
            | Self::Rules
            | Self::Feed
            | Self::Navigation => 0,
            Self::Remember => prefs.history_mode as usize,
            Self::Density => prefs.card_density as usize,
            Self::EndBehavior => END_BEHAVIORS
                .iter()
                .position(|(value, _)| *value == prefs.end_behavior)
                .unwrap_or_default(),
            Self::Hold => HOLD_RATES
                .iter()
                .position(|v| *v == prefs.hold_rate)
                .unwrap_or(3),
            Self::Rate => RATES
                .iter()
                .position(|rate| *rate == prefs.rate_percent)
                .unwrap_or(2),
            Self::SubtitlePolicy => SubtitlePolicy::ALL
                .iter()
                .position(|(v, _)| *v == prefs.subtitle_policy)
                .unwrap_or(0),
            Self::CaptionPosition => CaptionPosition::ALL
                .iter()
                .position(|&p| p == prefs.caption_position)
                .unwrap_or(0),
            Self::CaptionScale => CAPTION_SCALES
                .iter()
                .position(|&s| s == prefs.caption_scale)
                .unwrap_or(1),
            Self::Skip => SKIP_SECONDS
                .iter()
                .position(|seconds| *seconds == prefs.skip_seconds)
                .unwrap_or(1),
            Self::Quality => QUALITIES
                .iter()
                .position(|quality| *quality == prefs.quality)
                .unwrap_or(0),
        }
    }

    fn value(self, prefs: &Preferences) -> String {
        match self {
            Self::ManageAccounts => "登录与分场景设置".into(),
            Self::Shortcuts => "查看".into(),
            Self::Quality => prefs.quality.label().to_owned(),
            Self::Hold if prefs.hold_rate == HoldRate::Double => "当前 2×，最高 4×".into(),
            Self::Feed => feed::source_label(&prefs.feed).into(),
            Self::Navigation => prefs.navigation.home_start.label().into(),
            Self::Rules => format!("{} 条", prefs.danmaku.rules().len()),
            Self::Comment(control) => control.value(&prefs.danmaku),
            _ => self
                .choices()
                .get(self.selected(prefs))
                .cloned()
                .unwrap_or_default(),
        }
    }

    fn apply(self, prefs: &Preferences, choice: usize) -> Preferences {
        let mut prefs = prefs.clone();
        match self {
            Self::Source => {
                if let Some((source, _)) =
                    app_core::feed::preferences::FeedPrefs::SOURCES.get(choice)
                {
                    prefs.feed.source = *source;
                }
            }
            Self::Keep => prefs.feed.keep_on_refresh = choice != 0,
            Self::Search(_) => {}
            Self::Muted => prefs.muted = choice != 0,
            Self::Autoplay => prefs.autoplay = choice != 0,
            Self::Comment(control) => control.apply(&mut prefs.danmaku, choice),
            Self::Credits(kind) => {
                if let Some(&policy) = Policy::ALL.get(choice) {
                    match kind {
                        PgcKind::Opening => prefs.opening = policy,
                        PgcKind::Ending => prefs.ending = policy,
                    }
                }
            }
            Self::Density => {
                if let Some(&density) = CardDensity::ALL.get(choice) {
                    prefs.card_density = density;
                }
            }
            Self::ManageAccounts
            | Self::Shortcuts
            | Self::Rules
            | Self::Feed
            | Self::Navigation => {}
            Self::Remember => {
                if let Some(&mode) = HistoryMode::ALL.get(choice) {
                    prefs.history_mode = mode;
                }
            }
            Self::EndBehavior => {
                if let Some(&(behavior, _)) = END_BEHAVIORS.get(choice) {
                    prefs.end_behavior = behavior;
                }
            }
            Self::Hold => {
                if let Some(value) = HOLD_RATES.get(choice) {
                    prefs.hold_rate = *value;
                }
            }
            Self::Rate => {
                if let Some(value) = RATES.get(choice) {
                    prefs.rate_percent = *value;
                }
            }
            Self::Quality => {
                if let Some(value) = QUALITIES.get(choice) {
                    prefs.quality = *value;
                }
            }
            Self::SubtitlePolicy => {
                if let Some((policy, _)) = SubtitlePolicy::ALL.get(choice) {
                    prefs.subtitle_policy = *policy;
                }
            }
            Self::CaptionPosition => {
                if let Some(value) = CaptionPosition::ALL.get(choice) {
                    prefs.caption_position = *value;
                }
            }
            Self::CaptionScale => {
                if let Some(value) = CAPTION_SCALES.get(choice) {
                    prefs.caption_scale = *value;
                }
            }
            Self::Skip => {
                if let Some(value) = SKIP_SECONDS.get(choice) {
                    prefs.skip_seconds = *value;
                }
            }
        }
        prefs
    }

    fn toggle(self) -> bool {
        match self {
            Self::Keep | Self::Search(_) | Self::Muted | Self::Autoplay => true,
            Self::Comment(control) => control.toggle(),
            _ => false,
        }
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

#[derive(Clone, Copy, PartialEq, Eq)]
enum FocusArea {
    Back,
    Search,
    Category(large_screen::Section),
    Tab(Category),
    Item(Setting),
}

#[derive(Clone, Copy)]
struct Editor {
    rail: PageRail,
    shell: Shell,
    rules: rules::Rules,
    feed: feed::Panel,
    navigation: navigation::Panel,
    feed_open: Signal<bool>,
    category: Signal<Category>,
    viewing: Stored<Category>,
    anchors: Stored<std::collections::BTreeMap<&'static str, ElementRef>>,
    search: search::Search,
    highlight: Signal<Option<Setting>>,
    account_open: Signal<bool>,
    shortcuts_open: Signal<bool>,
    focus: Signal<FocusArea>,
    picker: Signal<Option<Setting>>,
    choice: Signal<usize>,
    busy: Signal<bool>,
    message: Signal<String>,
    list: ElementRef,
    choices: ElementRef,
    save: Task,
}

fn editor(shell: Shell, browser: Option<Browser>) -> Editor {
    let busy = signal(false);
    Editor {
        rail: PageRail::new(browser, Primary::Settings, move || busy.get()),
        shell,
        rules: rules::Rules::new(shell),
        feed: feed::Panel::new(shell),
        navigation: navigation::Panel::new(shell),
        feed_open: signal(false),
        category: signal(Category::Playback),
        viewing: stored(Category::Playback),
        anchors: stored(Default::default()),
        search: search::Search::new(),
        highlight: signal(None),
        account_open: signal(false),
        shortcuts_open: signal(false),
        focus: signal(FocusArea::Item(Setting::Autoplay)),
        picker: signal(None),
        choice: signal(0),
        busy,
        message: signal(String::new()),
        list: element_ref(),
        choices: element_ref(),
        save: Task::new(),
    }
}

pub(super) fn recording(shell: Shell, close: impl Fn() + Copy + 'static) -> View {
    use crate::picker::{Choice, Picker};
    let editor = editor(shell, None);
    let picker = Picker::for_shell(shell);
    let current = shell.preferences.with_untracked(|p| p.history_mode);
    picker.set(
        "本机观看和搜索记录",
        HistoryMode::ALL
            .into_iter()
            .map(|mode| {
                Choice::new(
                    mode.label(),
                    if mode == HistoryMode::Paused {
                        "下次启动恢复记录"
                    } else {
                        ""
                    },
                    mode == current,
                )
            })
            .collect(),
        None,
    );
    let back = move || {
        if !editor.busy.get_untracked() {
            close()
        }
    };
    let choose = move |i| {
        let prefs = Setting::Remember.apply(&shell.preferences.get_untracked(), i);
        editor.persist_then(prefs, close);
    };
    on_host_event("lab.key", move |event| {
        if let Some(key) = event.as_str() {
            picker.key(key, back, choose)
        }
    });
    on_back_press(move || {
        back();
        true
    });
    view()
        .absolute()
        .inset_0()
        .child(picker.view(back, choose))
        .child(when(
            move || !editor.message.get().is_empty(),
            move || {
                view()
                    .absolute()
                    .bottom(px(12.))
                    .w_full()
                    .items_center()
                    .child(text(move || editor.message.get()).text_color(rgb(tokens::INK)))
            },
        ))
}

pub(super) fn page(
    shell: Shell,
    browser: Browser,
    close: impl Fn() + Copy + 'static,
) -> impl IntoElement {
    let editor = editor(shell, Some(browser));
    on_host_event("lab.key", move |event| {
        if lifecycle() != Lifecycle::Background
            && !editor.account_open.get_untracked()
            && !editor.shortcuts_open.get_untracked()
            && let Some(key) = event.as_str()
        {
            editor.key(step_key(key, false), close);
        }
    });
    on_back_press(move || {
        if lifecycle() == Lifecycle::Background
            || editor.account_open.get_untracked()
            || editor.shortcuts_open.get_untracked()
        {
            return false;
        }
        editor.back(close);
        true
    });

    let ctx = shell.ui_ctx;

    view()
        .test_id("settings")
        .size_full()
        .bg(rgb(tokens::BG))
        .child(
            view()
                .flex_1()
                .flex_col()
                .accessibility_elements_hidden(move || {
                    editor.account_open.get()
                        || editor.shortcuts_open.get()
                        || editor.search.open.get()
                        || editor.picker.get().is_some()
                        || editor.rules.open.get()
                        || editor.feed_open.get()
                        || editor.navigation.open()
                })
                .child(toolbar(
                    ctx,
                    toolbar_button(
                        ctx,
                        BACK,
                        "返回",
                        move || editor.focused(FocusArea::Back),
                        || false,
                        move || {
                            shell.note_touch_input();
                            editor.back(close);
                        },
                    )
                    .test_id("settings-back"),
                    match shell.family {
                        UiFamily::LargeScreen => editor.categories().into_element(),
                        UiFamily::Phone => text("设置")
                            .text_size(move || {
                                px(TypeScale::for_distance(ctx.get().distance).page_title)
                            })
                            .text_color(rgb(tokens::INK))
                            .font_weight(FontWeight::SEMIBOLD)
                            .number_of_lines(1)
                            .into_element(),
                    },
                    crate::kit::navigation::actions()
                        .child(
                            text(move || {
                                if editor.busy.get() {
                                    "正在保存".to_owned()
                                } else {
                                    editor.message.get()
                                }
                            })
                            .max_w(move || {
                                px(ctx.get().safe_width()
                                    * if ctx.get().is_phone() { 0.6 } else { 0.35 })
                            })
                            .text_size(move || px(TypeScale::for_distance(ctx.get().distance).meta))
                            .text_color(rgb(tokens::MUTED))
                            .number_of_lines(1),
                        )
                        .children(
                            (shell.family == UiFamily::LargeScreen).then(|| editor.search_button()),
                        ),
                ))
                .child(match shell.family {
                    UiFamily::Phone => editor.phone(),
                    UiFamily::LargeScreen => {
                        editor.rail.body(ctx, editor.large_screen(), move || {
                            editor.account_open.get()
                        })
                    }
                }),
        )
        .child(dynamic(move || {
            editor
                .picker
                .get()
                .map(|setting| untracked(|| editor.dialog(setting)))
        }))
        .child(when(
            move || editor.navigation.open(),
            move || editor.navigation_view(),
        ))
        .child(when(editor.shortcuts_open, move || {
            super::shortcuts::help(shell, move || editor.shortcuts_open.set(false))
        }))
        .child(when(editor.account_open, move || {
            account::page(shell, Some(browser), false, move || {
                editor.account_open.set(false)
            })
        }))
        .child(when(editor.search.open, move || editor.search_view()))
        .child(when(editor.rules.open, move || editor.rules.view()))
        .child(when(editor.feed_open, move || {
            editor.feed.view(move || editor.feed_open.set(false))
        }))
}

impl Editor {
    fn settings_group(self, cat: Category) -> View {
        let ctx = self.shell.ui_ctx;
        let input = ctx.get().input;
        let phone = self.shell.family == UiFamily::Phone;
        let mut content = view().w_full().items_center();
        let group = |title, items: &[Setting]| {
            let rows = items
                .iter()
                .copied()
                .enumerate()
                .map(|(i, setting)| self.setting_row(setting, input, i + 1 < items.len()));
            view()
                .w_full()
                .items_center()
                .child(
                    section_header(title, ctx)
                        .w_full()
                        .max_w(px(tokens::space::SETTINGS_MAX_WIDTH))
                        .px(px(tokens::space::XS))
                        .pt(px(tokens::space::MD)),
                )
                .child(grouped_surface(
                    ctx,
                    view().w_full().flex_col().children(rows),
                ))
        };
        if phone {
            return group(cat.title(), &cat.items(true).collect::<Vec<_>>());
        }
        for &(title, items) in cat.groups(false) {
            content = content.child(group(title, items));
        }
        content
    }

    fn setting_row(self, setting: Setting, input: InputMode, show_divider: bool) -> View {
        let ctx = self.shell.ui_ctx;
        let focused = move || self.focused(FocusArea::Item(setting));
        let anchor = element_ref();
        self.anchors.with(|refs| refs.insert(setting.id(), anchor));
        let title = if self.shell.family == UiFamily::Phone && setting == Setting::Navigation {
            "启动时打开"
        } else {
            setting.title()
        };
        let unavailable = matches!(setting, Setting::Search(_))
            && self
                .shell
                .preferences
                .with_untracked(|p| p.search.is_none());
        let help = if unavailable {
            "未能读取搜索偏好，请重新启动后重试。"
        } else {
            setting.description(input)
        };
        let subtitle = (!help.is_empty()).then(|| SharedString::from(help));
        let press = move || {
            self.shell.note_touch_input();
            self.focus_item(setting);
            self.activate(setting);
        };
        let row = if setting.toggle() {
            switch_row(
                ctx,
                None,
                title,
                subtitle,
                focused,
                move || {
                    self.shell
                        .preferences
                        .with(|prefs| setting.selected(prefs) == 1)
                },
                move || !unavailable && !self.busy.get(),
                press,
            )
        } else {
            let value = move || self.shell.preferences.with(|prefs| setting.value(prefs));
            let selector = !matches!(
                setting,
                Setting::ManageAccounts
                    | Setting::Shortcuts
                    | Setting::Rules
                    | Setting::Navigation
                    | Setting::Feed
            );
            let mut trailing = value_indicator(ctx, value, selector);
            if selector && self.shell.family == UiFamily::LargeScreen {
                trailing = trailing.element_ref(&anchor);
            }
            grouped_row(
                ctx, None, title, subtitle, trailing, false, 0., focused, press,
            )
            .label(move || format!("{}，{}", title, value()))
            .disabled(move || self.busy.get())
        };
        let target = reveal_focused(ctx, focused);
        effect(move || {
            if self.highlight.get() == Some(setting) {
                target.reveal(
                    RevealOptions::default()
                        .vertical(ScrollAlignment::Center)
                        .animated(false),
                );
            }
        });
        view()
            .w_full()
            .flex_col()
            .bg(move || {
                if self.highlight.get() == Some(setting) {
                    tokens::active_fill_rgba()
                } else {
                    tokens::transparent()
                }
            })
            .element_ref(&target)
            .child(row.test_id(setting.id()))
            .children(show_divider.then(|| {
                if self.shell.family == UiFamily::LargeScreen {
                    crate::kit::controls::divider()
                } else {
                    inset_divider(tokens::space::LG)
                }
            }))
    }

    fn focused(self, area: FocusArea) -> bool {
        self.shell.keys.get()
            && !self.rail.focused()
            && self.focus.get() == area
            && self.picker.get().is_none()
            && !self.shortcuts_open.get()
            && !self.search.open.get()
    }

    fn focus_item(self, setting: Setting) {
        self.highlight.set(None);
        self.focus.set(FocusArea::Item(setting));
    }

    fn back(self, close: impl Fn()) {
        if self.search.open.get_untracked() {
            self.close_search();
            return;
        }
        if self.rail.key("back", false) {
            return;
        }
        if self.busy.get_untracked() {
            return;
        }
        if self.navigation.open() {
            self.navigation_back();
        } else if self.feed_open.get_untracked() {
            self.feed.back(|| self.feed_open.set(false));
        } else if self.rules.open.get_untracked() {
            self.rules.back();
        } else if self.picker.get_untracked().is_some() {
            self.picker.set(None);
        } else {
            close();
        }
    }

    fn persist(self, prefs: Preferences) {
        self.persist_then(prefs, move || self.picker.set(None));
    }

    fn persist_then(self, prefs: Preferences, saved: impl FnOnce() + 'static) {
        if self.busy.get_untracked() {
            return;
        }
        self.busy.set(true);
        self.message.set(String::new());
        let client = self.shell.client.get();
        let expected = self.shell.preferences.get_untracked();
        self.save.start(async move {
            let result = client.update_preferences(expected, prefs.clone()).await;
            self.busy.set(false);
            match result {
                Ok(()) => {
                    self.shell.preferences.set(prefs.normalized());
                    self.message.set("已保存".into());
                    saved();
                }
                Err(error) => {
                    self.shell.preferences.set(client.preferences());
                    self.picker.set(None);
                    self.message.set(match error {
                        RequestError::Unavailable(_) => describe(&error),
                        _ => "保存失败，请重试".into(),
                    });
                }
            }
        });
    }

    fn activate(self, setting: Setting) {
        if self.busy.get_untracked() {
            return;
        }
        if let Setting::Search(hint) = setting {
            let Some(options) = self.shell.preferences.with_untracked(|p| p.search) else {
                return;
            };
            self.busy.set(true);
            let client = self.shell.client.get();
            self.save.start(async move {
                let result = client.change_search(hint, !options.get(hint)).await;
                self.busy.set(false);
                self.shell.preferences.set(client.preferences());
                self.message.set(
                    if result.is_ok() {
                        "已保存"
                    } else {
                        "保存搜索偏好失败，请重试"
                    }
                    .into(),
                );
            });
            return;
        }
        if setting == Setting::ManageAccounts {
            self.account_open.set(true);
            return;
        }
        if setting == Setting::Shortcuts {
            self.shortcuts_open.set(true);
            return;
        }
        if setting == Setting::Navigation {
            self.open_navigation();
            return;
        }
        if setting == Setting::Feed {
            self.feed.show(0);
            self.feed_open.set(true);
            return;
        }
        if setting == Setting::Rules {
            self.rules.show();
            return;
        }
        let prefs = self.shell.preferences.get_untracked();
        if setting.toggle() {
            self.persist(setting.apply(&prefs, 1 - setting.selected(&prefs)));
        } else {
            self.choice.set(setting.selected(&prefs));
            self.picker.set(Some(setting));
        }
    }

    fn adjust(self, setting: Setting, forward: bool) {
        if matches!(setting, Setting::Search(_)) {
            return self.activate(setting);
        }
        if matches!(
            setting,
            Setting::Rules
                | Setting::Feed
                | Setting::Navigation
                | Setting::Remember
                | Setting::ManageAccounts
                | Setting::Shortcuts
        ) {
            if forward {
                self.activate(setting);
            }
            return;
        }
        let prefs = self.shell.preferences.get_untracked();
        let count = setting.choices().len();
        let current = setting.selected(&prefs);
        let choice = if forward {
            (current + 1) % count
        } else {
            (current + count - 1) % count
        };
        self.persist(setting.apply(&prefs, choice));
    }

    fn key(self, key: &str, close: impl Fn()) {
        self.shell.note_key_event(key);
        if self.search.open.get_untracked() {
            self.search_key(key);
            return;
        }
        if self.navigation.open() {
            self.navigation_key(key);
            return;
        }
        if self.feed_open.get_untracked() {
            self.feed.key(key, || self.feed_open.set(false));
            return;
        }
        if self.rules.open.get_untracked() {
            self.rules.key(key);
            return;
        }
        if key == "back" {
            self.back(close);
            return;
        }
        if self.busy.get_untracked() {
            return;
        }
        if let Some(setting) = self.picker.get_untracked() {
            let count = setting.choices().len();
            let selected = self.choice.get_untracked();
            match key {
                "up" | "left" => self.choice.set(selected.saturating_sub(1)),
                "down" | "right" => self.choice.set((selected + 1).min(count - 1)),
                "ok" => {
                    self.persist(setting.apply(&self.shell.preferences.get_untracked(), selected))
                }
                _ => {}
            }
            self.choices.scroll_to_index(
                self.choice.get_untracked() as u32,
                Percentage(0.5),
                px(0.),
                false,
            );
            return;
        }

        let large = self.shell.family == UiFamily::LargeScreen;
        let focus = self.focus.get_untracked();
        if self.rail.key(key, focus == FocusArea::Back) {
            return;
        }
        if large && self.large_key(key, focus) {
            return;
        }
        match (focus, key) {
            (FocusArea::Back, "ok") => self.back(close),
            (FocusArea::Back, "down") => self.focus_item(Setting::Autoplay),
            (FocusArea::Item(item), "up" | "down" | "pageUp" | "pageDown") => {
                let items = Category::PHONE
                    .into_iter()
                    .flat_map(|cat| cat.items(true))
                    .collect::<Vec<_>>();
                self.move_item(item, key, &items, FocusArea::Back);
            }
            (FocusArea::Item(item), "left" | "right") => self.adjust(item, key == "right"),
            (FocusArea::Item(item), "ok" | "toggle") => self.activate(item),
            _ => {}
        }
    }

    fn move_item(self, item: Setting, key: &str, items: &[Setting], above: FocusArea) {
        let Some(index) = items.iter().position(|&v| v == item) else {
            return;
        };
        let target = match key {
            "up" if index == 0 => {
                self.focus.set(above);
                return;
            }
            "up" => index - 1,
            "pageUp" => index.saturating_sub(4),
            "pageDown" => (index + 4).min(items.len() - 1),
            _ => (index + 1).min(items.len() - 1),
        };
        self.focus_item(items[target])
    }

    fn dialog(self, setting: Setting) -> View {
        let ctx = self.shell.ui_ctx;
        let labels = setting.choices();
        let count = labels.len();
        let labels = stored(labels);
        let dismiss = move || {
            self.shell.note_touch_input();
            self.picker.set(None);
        };

        let rows = list(count, move |at| {
            let caption = move || {
                let index = at.index();
                labels.with(|labels| labels[index].clone())
            };
            let focused = move || self.choice.get() == at.index();
            option_row(
                ctx,
                None,
                caption,
                "",
                focused,
                move || self.shell.preferences.with(|prefs| setting.selected(prefs)) == at.index(),
                false,
                move || !self.busy.get(),
                move || {
                    self.shell.note_touch_input();
                    let index = at.index();
                    self.choice.set(index);
                    self.persist(setting.apply(&self.shell.preferences.get_untracked(), index));
                },
            )
            .h(move || px(ctx.get().sheet_row_height()))
            .bind_test_id(move || format!("setting-choice-{}", at.index()))
        })
        .initial_scroll_index(self.choice.get_untracked())
        .element_ref(&self.choices)
        .flex_1()
        .content_padding_x(px(tokens::space::SM))
        .content_padding_y(px(tokens::space::SM))
        .estimated_item_size(move || px(ctx.get().sheet_row_height()))
        .on_scroll_drag_start(move |_: &Point<Points>| self.shell.note_touch_input());

        if self.shell.family == UiFamily::LargeScreen
            && ctx.get_untracked().safe_width() >= 600.
            && let Some(anchor) = self.anchors.with(|refs| refs.get(setting.id()).copied())
        {
            return Popover {
                id: "settings-picker",
                anchor,
                title: setting.title().into(),
                back: false,
                width: if self.shell.tv { 320. } else { 276. },
                rows: count + 1,
            }
            .view(
                ctx,
                view()
                    .test_id("choice-panel")
                    .flex_1()
                    .min_h_0()
                    .child(rows),
                |_| {},
                dismiss,
            );
        }
        let header = choice_header(ctx, setting.title(), dismiss);
        choice_panel(ctx, "settings-picker", move || count, header, rows, dismiss)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn descriptions_adapt_to_input_mode_without_cross_platform_leakage() {
        assert!(
            !Setting::EndBehavior
                .description(InputMode::Touch)
                .contains("遥控器")
        );
        assert!(
            !Setting::EndBehavior
                .description(InputMode::SiriRemote)
                .contains("按上键")
        );
        assert!(
            !Setting::Comment(Control::Enabled)
                .description(InputMode::Touch)
                .contains("遥控器")
        );
        assert!(
            !Setting::Comment(Control::Enabled)
                .description(InputMode::SiriRemote)
                .contains("按上键")
        );
        assert!(
            !Setting::Feed
                .description(InputMode::SiriRemote)
                .contains("菜单键")
        );
        assert!(
            !Setting::Feed
                .description(InputMode::SiriRemote)
                .contains("长按")
        );
        assert!(
            !Setting::Skip
                .description(InputMode::Touch)
                .contains("方向键")
        );
        assert!(
            !Setting::Hold
                .description(InputMode::SiriRemote)
                .contains("画面")
        );
    }

    #[test]
    fn edits_change_only_the_selected_setting_and_keep_discrete_choices_valid() {
        let original = Preferences::default();
        assert!(Setting::Muted.apply(&original, 1).muted);
        assert_eq!(Setting::Rate.apply(&original, 7).rate_percent, 250);
        assert_eq!(
            Setting::Quality.apply(&original, 2).quality,
            VideoQualityPreference::Fixed(VideoQuality::P720)
        );
        let private = Setting::Remember.apply(&original, 1);
        assert!(!private.remember());
        assert_eq!(private.history_mode, HistoryMode::Paused);
        assert_eq!(private.quality, original.quality);
        assert_eq!(private.rate_percent, original.rate_percent);
        assert_eq!(Setting::Skip.apply(&original, 99), original);
        for setting in Category::PHONE.into_iter().flat_map(|cat| cat.items(true)) {
            for choice in 0..setting.choices().len() {
                let edited = setting.apply(&original, choice);
                assert_eq!(setting.selected(&edited), choice);
                assert_eq!(edited.clone().normalized(), edited);
            }
        }
    }
}
