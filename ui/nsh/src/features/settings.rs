pub(crate) mod feed;
mod navigation;
mod rules;

use app_core::segments::{PgcKind, Policy};
use app_core::streams::{VideoQuality, VideoQualityPreference};
use mobile_client::comments::Control;
use mobile_client::preferences::{
    CAPTION_SCALES, CaptionPosition, CardDensity, HOLD_RATES, HistoryMode, Preferences, RATES,
    SKIP_SECONDS,
};

use super::*;
use crate::{
    kit::{
        controls::{
            grouped_row, grouped_surface, icon_button, inset_divider, section_header, switch_row,
        },
        focus::{focus_chrome, reveal_focused, shows_focus},
        sheet::SheetPresentation,
    },
    policy::InputMode,
    tokens::{self, ControlScale, TypeScale},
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
}

impl Category {
    const ALL: [Self; 5] = [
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
        }
    }

    fn icon(self) -> &'static str {
        match self {
            Self::Playback => PLAY,
            Self::Appearance => HOME,
            Self::Danmaku => CHAT,
            Self::Subtitles => SUBTITLE,
            Self::Privacy => SHIELD,
        }
    }

    fn items(self) -> &'static [Setting] {
        match self {
            Self::Playback => &[
                Setting::Autoplay,
                Setting::Muted,
                Setting::Quality,
                Setting::Rate,
                Setting::Hold,
                Setting::Skip,
                Setting::EndBehavior,
                Setting::Credits(PgcKind::Opening),
                Setting::Credits(PgcKind::Ending),
            ],
            Self::Appearance => &[Setting::Navigation, Setting::Feed, Setting::Density],
            Self::Danmaku => &[
                Setting::Comment(Control::Enabled),
                Setting::Rules,
                Setting::Comment(Control::Style),
                Setting::Comment(Control::Opacity),
                Setting::Comment(Control::Area),
                Setting::Comment(Control::Subjects),
                Setting::Comment(Control::Duration),
                Setting::Comment(Control::FixedDuration),
                Setting::Comment(Control::FixedSpeed),
                Setting::Comment(Control::Merge),
                Setting::Comment(Control::Convert),
                Setting::Comment(Control::Massive),
                Setting::Comment(Control::Weight),
                Setting::Comment(Control::Scroll),
                Setting::Comment(Control::Top),
                Setting::Comment(Control::Bottom),
                Setting::Comment(Control::Colored),
            ],
            Self::Subtitles => &[
                Setting::SubtitlePolicy,
                Setting::CaptionPosition,
                Setting::CaptionScale,
            ],
            Self::Privacy => &[Setting::Remember],
        }
    }

    fn flat_offset(self) -> usize {
        let mut offset = 0;
        for cat in Self::ALL {
            if cat == self {
                return offset;
            }
            offset += cat.items().len();
        }
        offset
    }

    fn locate(flat_index: usize) -> (usize, usize) {
        let mut rem = flat_index;
        for (cat_idx, cat) in Self::ALL.into_iter().enumerate() {
            let len = cat.items().len();
            if rem < len {
                return (cat_idx, rem);
            }
            rem -= len;
        }
        let last_cat = Self::ALL.len() - 1;
        (last_cat, Self::ALL[last_cat].items().len() - 1)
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
}

impl Setting {
    const ALL: [Self; 33] = [
        // Playback (0..9)
        Self::Autoplay,
        Self::Muted,
        Self::Quality,
        Self::Rate,
        Self::Hold,
        Self::Skip,
        Self::EndBehavior,
        Self::Credits(PgcKind::Opening),
        Self::Credits(PgcKind::Ending),
        // Appearance (9..12)
        Self::Navigation,
        Self::Feed,
        Self::Density,
        // Danmaku (12..29)
        Self::Comment(Control::Enabled),
        Self::Rules,
        Self::Comment(Control::Style),
        Self::Comment(Control::Opacity),
        Self::Comment(Control::Area),
        Self::Comment(Control::Subjects),
        Self::Comment(Control::Duration),
        Self::Comment(Control::FixedDuration),
        Self::Comment(Control::FixedSpeed),
        Self::Comment(Control::Merge),
        Self::Comment(Control::Convert),
        Self::Comment(Control::Massive),
        Self::Comment(Control::Weight),
        Self::Comment(Control::Scroll),
        Self::Comment(Control::Top),
        Self::Comment(Control::Bottom),
        Self::Comment(Control::Colored),
        // Subtitles (29..32)
        Self::SubtitlePolicy,
        Self::CaptionPosition,
        Self::CaptionScale,
        // Privacy (32..33)
        Self::Remember,
    ];

    fn id(self) -> &'static str {
        match self {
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
            Self::Rules | Self::Feed | Self::Navigation => vec![],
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
            Self::Rules | Self::Feed | Self::Navigation => 0,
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
            Self::Rules | Self::Feed | Self::Navigation => {}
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
            Self::Muted | Self::Autoplay => true,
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
    Category(usize),
    Item(usize),
}

#[derive(Clone, Copy)]
struct Editor {
    shell: Shell,
    rules: rules::Rules,
    feed: feed::Panel,
    navigation: navigation::Panel,
    feed_open: Signal<bool>,
    category: Signal<usize>,
    focus: Signal<FocusArea>,
    picker: Signal<Option<Setting>>,
    choice: Signal<usize>,
    busy: Signal<bool>,
    message: Signal<String>,
    list: ElementRef,
    choices: ElementRef,
    save: Task,
}

pub(super) fn page(shell: Shell, close: impl Fn() + Copy + 'static) -> impl IntoElement {
    let editor = Editor {
        shell,
        rules: rules::Rules::new(shell),
        feed: feed::Panel::new(shell),
        navigation: navigation::Panel::new(shell),
        feed_open: signal(false),
        category: signal(0),
        focus: signal(FocusArea::Item(0)),
        picker: signal(None),
        choice: signal(0),
        busy: signal(false),
        message: signal(String::new()),
        list: element_ref(),
        choices: element_ref(),
        save: Task::new(),
    };
    on_host_event("lab.key", move |event| {
        if lifecycle() != Lifecycle::Background
            && let Some(key) = event.as_str()
        {
            editor.key(step_key(key, false), close);
        }
    });
    on_back_press(move || {
        if lifecycle() == Lifecycle::Background {
            return false;
        }
        editor.back(close);
        true
    });

    let ctx = shell.ui_ctx;
    let two_pane = computed(move || ctx.get().settings_two_pane());

    view()
        .test_id("settings")
        .size_full()
        .bg(rgb(tokens::BG))
        .child(
            view()
                .flex_1()
                .flex_col()
                .accessibility_elements_hidden(move || {
                    editor.picker.get().is_some()
                        || editor.rules.open.get()
                        || editor.feed_open.get()
                        || editor.navigation.open()
                })
                // Edge-to-edge CHROME top header with overscan-safe inner padding.
                .child(
                    view()
                        .flex_none()
                        .w_full()
                        .bg(rgb(tokens::CHROME))
                        .border_b_1()
                        .border_color(tokens::hairline())
                        .pt(move || px(ctx.get().overscan_padding().top))
                        .pl(move || px(ctx.get().overscan_padding().left + tokens::space::MD))
                        .pr(move || px(ctx.get().overscan_padding().right + tokens::space::MD))
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap(px(tokens::space::MD))
                                .h(move || px(ctx.get().top_bar_height()))
                                .child(
                                    icon_button(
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
                                )
                                .child(
                                    text("设置")
                                        .text_size(move || {
                                            px(TypeScale::for_distance(ctx.get().distance)
                                                .page_title)
                                        })
                                        .text_color(rgb(tokens::INK))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .number_of_lines(1),
                                )
                                .child(view().flex_1())
                                .child(
                                    text(move || {
                                        if editor.busy.get() {
                                            "正在保存".to_owned()
                                        } else {
                                            editor.message.get()
                                        }
                                    })
                                    .text_size(move || {
                                        px(TypeScale::for_distance(ctx.get().distance).meta)
                                    })
                                    .text_color(rgb(tokens::MUTED))
                                    .number_of_lines(1),
                                ),
                        ),
                )
                .child(
                    when(two_pane, move || editor.two_pane_body())
                        .otherwise(move || editor.grouped_body()),
                ),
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
        .child(when(editor.rules.open, move || editor.rules.view()))
        .child(when(editor.feed_open, move || {
            editor.feed.view(move || editor.feed_open.set(false))
        }))
}

impl Editor {
    fn two_pane_body(self) -> View {
        let ctx = self.shell.ui_ctx;
        let rail = view()
            .flex_none()
            .flex_col()
            .bg(rgb(tokens::CHROME))
            .border_r_1()
            .border_color(tokens::hairline())
            .pl(move || px(ctx.get().overscan_padding().left))
            .pb(move || px(ctx.get().overscan_padding().bottom))
            .child(
                scroll()
                    .w(move || px(if ctx.get().is_tv() { 228. } else { 200. }))
                    .flex_1()
                    .child(
                        view()
                            .w_full()
                            .flex_col()
                            .p(px(tokens::space::SM))
                            .gap(px(tokens::space::XS))
                            .children(Category::ALL.into_iter().enumerate().map(
                                move |(idx, cat)| {
                                    let selected = move || self.category.get() == idx;
                                    let focused = move || self.focused(FocusArea::Category(idx));
                                    let base = view()
                                        .test_id(&format!("settings-cat-{idx}"))
                                        .element_ref(&reveal_focused(ctx, move || {
                                            focused() || selected()
                                        }))
                                        .w_full()
                                        .h(move || px(ctx.get().sheet_row_height()))
                                        .flex_row()
                                        .items_center()
                                        .gap(px(tokens::space::SM))
                                        .px(px(tokens::space::MD))
                                        .role(AccessibilityRole::Tab)
                                        .label(cat.title())
                                        .accessibility_state(move || {
                                            selection(
                                                selected() || shows_focus(ctx.get(), focused()),
                                            )
                                        })
                                        .on_press(move || {
                                            self.shell.note_touch_input();
                                            self.category.set(idx);
                                            self.focus.set(FocusArea::Item(cat.flat_offset()));
                                            self.list.scroll_to_offset(px(0.), false);
                                        })
                                        .child(dynamic(move || {
                                            let size =
                                                ControlScale::for_distance(ctx.get().distance).icon
                                                    * 0.85;
                                            icon(cat.icon(), size, move || {
                                                let is_focused = shows_focus(ctx.get(), focused());
                                                rgb(if is_focused || selected() {
                                                    tokens::ACCENT
                                                } else {
                                                    tokens::MUTED
                                                })
                                            })
                                        }))
                                        .child(
                                            text(cat.title())
                                                .flex_1()
                                                .min_w_0()
                                                .text_size(move || {
                                                    px(TypeScale::for_distance(ctx.get().distance)
                                                        .label)
                                                })
                                                .text_color(move || {
                                                    let is_focused =
                                                        shows_focus(ctx.get(), focused());
                                                    rgb(if is_focused {
                                                        tokens::INK
                                                    } else if selected() {
                                                        tokens::ACCENT
                                                    } else {
                                                        tokens::INK
                                                    })
                                                })
                                                .font_weight(FontWeight::MEDIUM)
                                                .number_of_lines(1),
                                        );
                                    focus_chrome(base, ctx, focused, selected, tokens::radius::MD)
                                },
                            )),
                    ),
            );

        let detail = view()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .flex_col()
            .pr(move || px(ctx.get().overscan_padding().right))
            .pb(move || px(ctx.get().overscan_padding().bottom))
            .child(
                scroll()
                    .element_ref(&self.list)
                    .flex_1()
                    .on_scroll_drag_start(move |_: &Point<Points>| self.shell.note_touch_input())
                    .child(
                        view()
                            .w_full()
                            .flex_col()
                            .px(px(tokens::space::LG))
                            .pt(px(tokens::space::SM))
                            .pb(px(tokens::space::XXL))
                            .child(dynamic(move || {
                                self.settings_group(Category::ALL[self.category.get()], false)
                            })),
                    ),
            );

        view()
            .flex_1()
            .min_h_0()
            .flex_row()
            .child(rail)
            .child(detail)
    }

    fn grouped_body(self) -> View {
        let ctx = self.shell.ui_ctx;
        view()
            .flex_1()
            .min_h_0()
            .pl(move || px(ctx.get().overscan_padding().left))
            .pr(move || px(ctx.get().overscan_padding().right))
            .pb(move || px(ctx.get().overscan_padding().bottom))
            .child(
                scroll()
                    .flex_1()
                    .on_scroll_drag_start(move |_: &Point<Points>| self.shell.note_touch_input())
                    .child(
                        view()
                            .w_full()
                            .flex_col()
                            .gap(px(tokens::space::XS))
                            .py(px(tokens::space::SM))
                            .px(move || {
                                px(if ctx.get().is_phone() {
                                    tokens::space::MD
                                } else {
                                    tokens::space::LG
                                })
                            })
                            .children(
                                Category::ALL.into_iter().map(move |cat| {
                                    dynamic(move || self.settings_group(cat, true))
                                }),
                            ),
                    ),
            )
    }

    fn settings_group(self, cat: Category, show_title: bool) -> View {
        let ctx = self.shell.ui_ctx;
        let input = ctx.get().input;
        let items = cat.items();
        let start = cat.flat_offset();
        let rows = items
            .iter()
            .copied()
            .enumerate()
            .map(move |(local, setting)| {
                self.setting_row(start + local, setting, input, local + 1 < items.len())
            });
        view()
            .w_full()
            .flex_col()
            .items_center()
            .children(show_title.then(|| {
                section_header(cat.title(), ctx)
                    .w_full()
                    .max_w(px(tokens::space::SETTINGS_MAX_WIDTH))
                    .px(px(tokens::space::XS))
                    .pt(px(tokens::space::MD))
            }))
            .child(grouped_surface(
                ctx,
                view().w_full().flex_col().children(rows),
            ))
    }

    fn setting_row(
        self,
        flat_index: usize,
        setting: Setting,
        input: InputMode,
        show_divider: bool,
    ) -> View {
        let ctx = self.shell.ui_ctx;
        let focused = move || self.focused(FocusArea::Item(flat_index));
        let title = if self.shell.phone_navigation && setting == Setting::Navigation {
            "启动时打开"
        } else {
            setting.title()
        };
        let help = setting.description(input);
        let subtitle = (!help.is_empty()).then(|| SharedString::from(help));
        let press = move || {
            self.shell.note_touch_input();
            self.focus_item(flat_index);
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
                move || !self.busy.get(),
                press,
            )
        } else {
            let value = move || self.shell.preferences.with(|prefs| setting.value(prefs));
            let trailing = view()
                .flex_row()
                .items_center()
                .gap(px(tokens::space::XS))
                .child(
                    text(value)
                        .max_w(move || px((ctx.get().safe_width() * 0.4).min(250.)))
                        .text_size(move || px(TypeScale::for_distance(ctx.get().distance).label))
                        .text_color(rgb(tokens::MUTED))
                        .number_of_lines(1),
                )
                .child(dynamic(move || {
                    let size = ControlScale::for_distance(ctx.get().distance).icon * 0.78;
                    icon(tokens::icons::CHEVRON_RIGHT, size, || rgb(tokens::META))
                }));
            grouped_row(
                ctx, None, title, subtitle, trailing, false, 0., focused, press,
            )
            .label(move || format!("{}，{}", title, value()))
            .disabled(move || self.busy.get())
        };
        view()
            .w_full()
            .flex_col()
            .element_ref(&reveal_focused(ctx, focused))
            .child(row.test_id(setting.id()))
            .children(show_divider.then(|| inset_divider(tokens::space::LG)))
    }

    fn focused(self, area: FocusArea) -> bool {
        self.shell.keys.get() && self.focus.get() == area && self.picker.get().is_none()
    }

    fn focus_item(self, flat: usize) {
        self.category.set(Category::locate(flat).0);
        self.focus.set(FocusArea::Item(flat));
    }

    fn back(self, close: impl Fn()) {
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
        if matches!(
            setting,
            Setting::Rules | Setting::Feed | Setting::Navigation | Setting::Remember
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

        let two_pane = self.shell.policy_untracked().settings_two_pane();
        let total = Setting::ALL.len();
        let focus = self.focus.get_untracked();
        match (focus, key) {
            (FocusArea::Back, "ok") => self.back(close),
            (FocusArea::Back, "down") => {
                let target = if two_pane {
                    Category::ALL[self.category.get_untracked()].flat_offset()
                } else {
                    0
                };
                self.focus_item(target);
            }
            (FocusArea::Category(cat), "up") => {
                if cat == 0 {
                    self.focus.set(FocusArea::Back);
                } else {
                    let prev = cat - 1;
                    self.category.set(prev);
                    self.focus.set(FocusArea::Category(prev));
                    self.list.scroll_to_offset(px(0.), false);
                }
            }
            (FocusArea::Category(cat), "down") => {
                let next = (cat + 1).min(Category::ALL.len() - 1);
                self.category.set(next);
                self.focus.set(FocusArea::Category(next));
                self.list.scroll_to_offset(px(0.), false);
            }
            (FocusArea::Category(cat), "right" | "ok") => {
                let first = Category::ALL[cat].flat_offset();
                self.focus_item(first);
            }
            (FocusArea::Item(0), "up") => {
                self.focus.set(FocusArea::Back);
            }
            (FocusArea::Item(idx), "up") => {
                let prev = idx.saturating_sub(1);
                self.focus_item(prev);
            }
            (FocusArea::Item(idx), "down") => {
                let next = (idx + 1).min(total - 1);
                self.focus_item(next);
            }
            (FocusArea::Item(idx), "pageUp") => {
                let prev = idx.saturating_sub(4);
                self.focus_item(prev);
            }
            (FocusArea::Item(idx), "pageDown") => {
                let next = (idx + 4).min(total - 1);
                self.focus_item(next);
            }
            (FocusArea::Item(idx), "left") if two_pane => {
                let (cat, _) = Category::locate(idx);
                self.category.set(cat);
                self.focus.set(FocusArea::Category(cat));
            }
            (FocusArea::Item(idx), "left" | "right") => {
                self.adjust(Setting::ALL[idx], key == "right");
            }
            (FocusArea::Item(idx), "ok" | "toggle") => {
                self.activate(Setting::ALL[idx]);
            }
            _ => {}
        }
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

        let header = view()
            .flex_row()
            .items_center()
            .gap(px(tokens::space::SM))
            .min_h(move || px(if ctx.get().is_tv() { 64. } else { 54. }))
            .px(px(tokens::space::MD))
            .border_b_1()
            .border_color(tokens::hairline())
            .child(
                text(setting.title())
                    .flex_1()
                    .min_w_0()
                    .text_size(move || px(TypeScale::for_distance(ctx.get().distance).section))
                    .text_color(rgb(tokens::INK))
                    .font_weight(FontWeight::SEMIBOLD)
                    .number_of_lines(1),
            )
            .child(icon_button(
                ctx,
                CLOSE,
                "取消选择",
                || false,
                || false,
                dismiss,
            ));

        let rows = list(count, move |at| {
            let caption = move || {
                let index = at.index();
                labels.with(|labels| labels[index].clone())
            };
            let focused = move || self.choice.get() == at.index();
            let current = move || self.choice.get() == at.index();
            let base = view()
                .h(move || px(ctx.get().sheet_row_height()))
                .px(px(tokens::space::MD))
                .flex_row()
                .items_center()
                .gap(px(tokens::space::MD))
                .role(AccessibilityRole::Button)
                .bind_test_id(move || format!("setting-choice-{}", at.index()))
                .label(caption)
                .accessibility_state(move || selection(current()))
                .on_press(move || {
                    self.shell.note_touch_input();
                    let index = at.index();
                    self.choice.set(index);
                    self.persist(setting.apply(&self.shell.preferences.get_untracked(), index));
                })
                .child(
                    text(caption)
                        .flex_1()
                        .min_w_0()
                        .text_size(move || px(TypeScale::for_distance(ctx.get().distance).body))
                        .text_color(move || {
                            let is_focused = shows_focus(ctx.get(), focused());
                            rgb(if is_focused {
                                tokens::INK
                            } else if current() {
                                tokens::ACCENT
                            } else {
                                tokens::INK
                            })
                        })
                        .number_of_lines(1),
                )
                .child(when(current, move || {
                    dynamic(move || {
                        let size = ControlScale::for_distance(ctx.get().distance).icon * 0.85;
                        icon(DONE, size, || rgb(tokens::ACCENT))
                    })
                }));
            focus_chrome(base, ctx, focused, current, tokens::radius::MD)
        })
        .initial_scroll_index(self.choice.get_untracked())
        .element_ref(&self.choices)
        .flex_1()
        .content_padding_x(px(tokens::space::SM))
        .content_padding_y(px(tokens::space::SM))
        .estimated_item_size(move || px(ctx.get().sheet_row_height()))
        .on_scroll_drag_start(move |_: &Point<Points>| self.shell.note_touch_input());

        let panel = view()
            .flex_col()
            .bg(move || match SheetPresentation::from_context(ctx.get()) {
                SheetPresentation::BottomSheet => {
                    rgb(tokens::POPOVER).opacity(tokens::player::SHEET_OPAQUE_ALPHA)
                }
                SheetPresentation::RightDrawer => rgb(tokens::CHROME),
            })
            .overflow_hidden()
            .border_l(move || {
                px(match SheetPresentation::from_context(ctx.get()) {
                    SheetPresentation::RightDrawer => 1.,
                    SheetPresentation::BottomSheet => 0.,
                })
            })
            .border_l_color(tokens::hairline())
            .border_t(move || {
                px(match SheetPresentation::from_context(ctx.get()) {
                    SheetPresentation::BottomSheet => 1.,
                    SheetPresentation::RightDrawer => 0.,
                })
            })
            .border_t_color(tokens::hairline())
            .w(move || {
                let p = ctx.get();
                match SheetPresentation::from_context(p) {
                    SheetPresentation::BottomSheet => px(p.viewport.width.0),
                    SheetPresentation::RightDrawer => {
                        let pad = p.overscan_padding();
                        let max_w = (p.viewport.width.0 - pad.left).max(260.);
                        px((p.sheet_drawer_width() + pad.right).min(max_w))
                    }
                }
            })
            .h(move || {
                let p = ctx.get();
                match SheetPresentation::from_context(p) {
                    SheetPresentation::BottomSheet => {
                        let row_h = p.sheet_row_height();
                        let max_h = (p.viewport.height.0 * p.sheet_max_height_ratio()).max(200.);
                        let wanted =
                            row_h * count.clamp(1, 8) as f32 + 84. + p.overscan_padding().bottom;
                        px(wanted.min(max_h))
                    }
                    SheetPresentation::RightDrawer => px(p.viewport.height.0),
                }
            })
            .rounded_t(move || {
                px(match SheetPresentation::from_context(ctx.get()) {
                    SheetPresentation::BottomSheet => tokens::radius::SHEET,
                    SheetPresentation::RightDrawer => 0.,
                })
            })
            .rounded_l(move || {
                px(match SheetPresentation::from_context(ctx.get()) {
                    SheetPresentation::BottomSheet => 0.,
                    SheetPresentation::RightDrawer => tokens::radius::XL,
                })
            })
            .pt(move || {
                let p = ctx.get();
                match SheetPresentation::from_context(p) {
                    SheetPresentation::BottomSheet => px(tokens::space::SM),
                    SheetPresentation::RightDrawer => px(p.overscan_padding().top),
                }
            })
            .pb(move || px(ctx.get().overscan_padding().bottom))
            .pr(move || {
                let p = ctx.get();
                match SheetPresentation::from_context(p) {
                    SheetPresentation::BottomSheet => px(p.safe_area.right),
                    SheetPresentation::RightDrawer => px(p.overscan_padding().right),
                }
            })
            .pl(move || {
                let p = ctx.get();
                match SheetPresentation::from_context(p) {
                    SheetPresentation::BottomSheet => px(p.safe_area.left),
                    SheetPresentation::RightDrawer => px(0.),
                }
            })
            .child(when(
                move || {
                    SheetPresentation::from_context(ctx.get()) == SheetPresentation::BottomSheet
                },
                || {
                    view()
                        .w_full()
                        .items_center()
                        .pb(px(tokens::space::SM))
                        .child(
                            view()
                                .w(px(36.))
                                .h(px(4.))
                                .rounded_full()
                                .bg(rgb(0xffffff).opacity(0.20)),
                        )
                },
            ))
            .child(header)
            .child(view().flex_1().min_h_0().child(rows));

        view()
            .test_id("settings-picker")
            .absolute()
            .inset_0()
            .bg(rgb(tokens::player::SCRIM).opacity(tokens::player::BACKDROP_ALPHA))
            .justify_end()
            .items_end()
            .child(view().absolute().inset_0().on_press(dismiss))
            .child(panel)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn categories_cover_every_setting_in_flat_order_without_duplicates() {
        let mut flat = Vec::new();
        for cat in Category::ALL {
            flat.extend_from_slice(cat.items());
        }
        assert_eq!(flat.as_slice(), &Setting::ALL);
        for (i, _) in Setting::ALL.iter().enumerate() {
            let (cat, local) = Category::locate(i);
            assert_eq!(Category::ALL[cat].flat_offset() + local, i);
        }
    }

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
        for setting in Setting::ALL {
            for choice in 0..setting.choices().len() {
                let edited = setting.apply(&original, choice);
                assert_eq!(setting.selected(&edited), choice);
                assert_eq!(edited.clone().normalized(), edited);
            }
        }
    }
}
