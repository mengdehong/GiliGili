mod about;
mod appearance;
mod cdn;
pub(crate) mod controls;
mod danmaku;
mod data;
mod feed;
mod keywords;
mod maintenance;
mod media;
mod messages;
mod navigation;
mod playback;
mod search;
mod sections;
mod segments;
mod shortcuts;
#[cfg(windows)]
mod system_switches;
mod typography;
#[cfg(any(target_os = "linux", target_os = "macos", windows))]
mod uninstall;
mod updates;

pub(crate) use cdn::{CdnSample, CdnSettings};
pub(crate) use danmaku::RuleEditor;
pub(crate) use data::{DataRestored, DataSettings};
pub(crate) use feed::FeedSettings;
pub(crate) use keywords::PreferenceKeywords;
pub(crate) use maintenance::MaintenanceSettings;
pub(crate) use messages::{EditMessagePrefs, MessageSettings};
pub(crate) use search::{SearchSettings, SearchSettingsChanged};
pub(crate) use sections::{OpenSettings, Section, Sections, more_settings};
pub(crate) use segments::SegmentSettings;
pub(crate) use shortcuts::{ShortcutEditor, render_caps, shortcut_keycaps};
pub(crate) use updates::AppUpdate;
#[cfg(target_os = "macos")]
pub(crate) use updates::check as check_for_updates;

use std::num::NonZeroU64;

use app_core::{accounts::Purpose, backup::Format, favorites::Folder};
use gpui_kit::{
    AnyElement, Context, Div, Entity, FontWeight, Window,
    assets::IconName,
    base::input::InputState,
    component::{
        Disableable, Icon, Sizable,
        button::{Button, ButtonVariants},
        kbd::Kbd,
    },
    div,
    prelude::*,
    px, rems, rgb,
};

use appearance::{DARK_LABEL, LIGHT_LABEL, MODE_LABEL};
use controls::{choice, field, segmented};
use maintenance::LOG_TITLE;
use playback::PlayerRows;
use sections::PlaybackPanel;
use segments::SPONSOR_BLOCK_TITLE;

use crate::{
    FocusSettingsSearch, MainView, PageContent, PageState,
    detail::VideoIdentity,
    navigation::{
        MineTab, Page,
        chrome::{INSET, content_width},
    },
    preferences::{AppearanceMode, Settings},
    ui::{
        self, Palette, Read,
        secondary_sidebar::SCROLL_INSET,
        settings::{
            RowLayout, SECTION_GAP, SECTION_PADDING, SettingRow, hint, inset_input, row_inset,
            section, section_with_heading,
        },
        split::{HandleEdge, horizontal_split_handle},
    },
};

const RESTART: &str = "下次启动生效";
const CACHE_PATH_LABEL: &str = "缓存路径";
const WEBDAV_SYNC_LABEL: &str = "手动同步";
const CUSTOM_RATE_TITLE: &str = "自定义倍速";
#[cfg(any(target_os = "linux", windows))]
const OPEN_WITH_TITLE: &str = "添加到系统打开方式";
#[cfg(windows)]
const DEFAULT_APPS_TITLE: &str = "默认应用";
const READING_WIDTH: f32 = 720.;
const READING_PADDING: f32 = 40.;

pub(super) type FavoritePicker = Read<(NonZeroU64, Vec<Folder>)>;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Card {
    Theme,
    Typography,
    Display,
    Navigation,
    NavigationEntries,
    Home,
    HomeEntries,
    Library,
    PlaybackBehavior,
    PlaybackFullscreen,
    PlaybackSpeed,
    SponsorBlock,
    PlaybackQuality,
    Subtitles,
    DanmakuDefaults,
    DanmakuFilters,
    DanmakuDisplay,
    DanmakuRules,
    PlaybackAdvanced,
    SystemMedia,
    Recommendations,
    FeedPolicy,
    FeedFilters,
    SearchOptions,
    SearchBlacklist,
    Interactions,
    Comments,
    Dynamics,
    WindowAndSystem,
    AboutAndUpdates,
    Diagnostics,
    Transport,
    ProxyAndRetry,
    RequestCache,
    Files,
    Backup,
    WebDav,
    Reset,
}

impl Card {
    fn section(self) -> Section {
        match self {
            Self::Theme | Self::Typography | Self::Display => Section::Appearance,
            Self::Navigation
            | Self::NavigationEntries
            | Self::Home
            | Self::HomeEntries
            | Self::Library => Section::Navigation,
            Self::PlaybackBehavior
            | Self::PlaybackFullscreen
            | Self::PlaybackSpeed
            | Self::SponsorBlock
            | Self::PlaybackQuality
            | Self::PlaybackAdvanced
            | Self::SystemMedia => Section::Playback,
            Self::Subtitles => Section::Subtitles,
            Self::DanmakuDefaults
            | Self::DanmakuFilters
            | Self::DanmakuDisplay
            | Self::DanmakuRules => Section::Danmaku,
            Self::Recommendations | Self::FeedPolicy | Self::FeedFilters => Section::Feed,
            Self::SearchOptions | Self::SearchBlacklist => Section::Search,
            Self::Interactions | Self::Comments | Self::Dynamics => Section::Community,
            Self::WindowAndSystem | Self::AboutAndUpdates | Self::Diagnostics => Section::Desktop,
            Self::Transport | Self::ProxyAndRetry | Self::RequestCache => Section::Network,
            Self::Files | Self::Backup | Self::WebDav | Self::Reset => Section::Data,
        }
    }

    fn heading(self) -> &'static str {
        match self {
            Self::Theme => "主题与动效",
            Self::Typography => "字体与缩放",
            Self::Display => "布局与预览",
            Self::Navigation => "全局导航",
            Self::NavigationEntries => "导航入口",
            Self::Home => "首页",
            Self::HomeEntries => "首页标签页",
            Self::Library => "我的",
            Self::PlaybackBehavior => "播放与交互",
            Self::PlaybackFullscreen => "全屏",
            Self::PlaybackSpeed => "倍速与跳过",
            Self::SponsorBlock => "空降助手",
            Self::Subtitles => "字幕策略与样式",
            Self::DanmakuDefaults => "点播默认显示",
            Self::DanmakuFilters => "点播默认过滤与避让",
            Self::DanmakuDisplay => "弹幕渲染",
            Self::DanmakuRules => "弹幕屏蔽规则",
            Self::PlaybackQuality => "画质与音质",
            Self::PlaybackAdvanced => "高级：解码与网络缓冲",
            Self::SystemMedia => "系统媒体控制",
            Self::Recommendations => "推荐行为",
            Self::FeedPolicy => "过滤策略",
            Self::FeedFilters => "视频过滤规则",
            Self::SearchOptions => "搜索选项",
            Self::SearchBlacklist => "本地搜索黑名单",
            Self::Interactions => "互动与通用",
            Self::Comments => "评论",
            Self::Dynamics => "动态",
            Self::WindowAndSystem => "窗口与系统",
            Self::AboutAndUpdates => "关于与更新",
            Self::Diagnostics => "诊断",
            Self::Transport => "传输协议",
            Self::ProxyAndRetry => "代理与重试",
            Self::RequestCache => "图片与网络请求缓存",
            Self::Files => "本地存储",
            Self::Backup => "导入与导出",
            Self::WebDav => "WebDAV 备份与恢复",
            Self::Reset => "重置",
        }
    }

    fn note(self, settings: &Settings) -> Option<&'static str> {
        match self {
            Self::FeedFilters => Some(if settings.feed.filters.apply_to_related {
                "作用于推荐、热门、分区及相关视频"
            } else {
                "作用于推荐、热门与分区"
            }),
            Self::SearchOptions => Some("修改后立即生效"),
            Self::DanmakuDefaults => Some("播放器弹幕设置面板中的调整只影响当前分 P。"),
            Self::DanmakuFilters => Some("避开人物仅在支持的视频中生效"),
            Self::PlaybackQuality | Self::PlaybackAdvanced => Some("修改后下次播放生效"),
            Self::Transport | Self::ProxyAndRetry => Some(RESTART),
            #[cfg(target_os = "linux")]
            Self::WindowAndSystem => Some("系统标题栏修改后重启生效"),
            _ => None,
        }
    }
}

fn settings_heading(label: &'static str, scale: f32) -> Div {
    div()
        .text_size(px(20. * scale))
        .line_height(px(28. * scale))
        .font_weight(FontWeight::SEMIBOLD)
        .child(label)
}

impl MainView {
    pub fn settings_page(
        &self,
        selected: Section,
        page: &PageState,
        width: f32,
        palette: Palette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let PageContent::Settings {
            input, sections, ..
        } = &page.content
        else {
            unreachable!()
        };
        let settings = &self.settings;
        let scale = settings.scale();
        let available = content_width(width, scale);
        let sidebar = sections.sidebar_width(available);
        let sidebar_inset = sidebar.map_or(0., |_| INSET);
        let content_inset = sidebar.map_or(SCROLL_INSET, |_| READING_PADDING);
        let viewport_width = width / scale - sidebar.unwrap_or_default() - sidebar_inset;
        let usable_width = (viewport_width - 2. * content_inset).clamp(0., READING_WIDTH);
        let row_width = (usable_width - 2. * SECTION_PADDING).max(0.);
        let reading_column = || {
            div()
                .w_full()
                .max_w(px((READING_WIDTH + 2. * content_inset) * scale))
                .mx_auto()
                .px(px(content_inset * scale))
        };
        let search_text = input.read(cx).value();
        let query = search_text.trim().to_lowercase();
        let filtering = !query.is_empty();
        let shortcut_page = selected == Section::Shortcuts && !filtering;
        let search = inset_input(input, cx)
            .prefix(
                Icon::new(IconName::Search)
                    .size(px(14. * scale))
                    .text_color(rgb(palette.muted)),
            )
            .when(search_text.is_empty() && !shortcut_page, |search| {
                search.when_some(
                    Kbd::binding_for_action(&FocusSettingsSearch, Some("Settings"), window),
                    |search, key| {
                        search.suffix(
                            div()
                                .flex_none()
                                .whitespace_nowrap()
                                .text_size(px(11. * scale))
                                .text_color(rgb(palette.muted))
                                .opacity(0.75)
                                .child(key.appearance(false)),
                        )
                    },
                )
            })
            .cleanable(true)
            .accessibility_id("settings-search");
        let (sidebar_search, compact_controls) = if let Some(width) = sidebar {
            (Some((width, search)), None)
        } else {
            let controls = reading_column()
                .flex()
                .flex_col()
                .flex_none()
                .gap_2()
                .child(search)
                .child(sections.picker(cx));
            (None, Some(controls))
        };
        let content = div()
            .min_w_0()
            .min_h_0()
            .flex()
            .flex_1()
            .flex_col()
            .gap(px(16. * scale))
            .children(compact_controls)
            .when(shortcut_page, |layout| {
                layout.child(
                    reading_column()
                        .flex()
                        .flex_col()
                        .flex_none()
                        .gap_3()
                        .child(settings_heading(Section::Shortcuts.label(), scale))
                        .child(self.shortcut_toolbar(usable_width, palette, cx)),
                )
            })
            .child(ui::scroll_area(
                &page.scroll,
                div()
                    .id("settings-options")
                    .min_w_0()
                    .w_full()
                    .child(if shortcut_page {
                        reading_column()
                            .pb(px(INSET * scale))
                            .child(self.shortcut_cards(palette, cx))
                    } else {
                        self.settings_options(
                            sections,
                            selected,
                            &query,
                            row_width,
                            reading_column(),
                            palette,
                            cx,
                        )
                    }),
            ));
        div()
            .id("settings")
            .min_w_0()
            .min_h_0()
            .flex_1()
            .flex()
            .pl(px(sidebar_inset * scale))
            .pt(px(INSET * scale))
            .when_some(sidebar_search, |layout, (width, search)| {
                layout.child(
                    sections
                        .sidebar(selected, width, search, palette, scale, cx)
                        .child(horizontal_split_handle(
                            "settings-split",
                            px(width * scale),
                            HandleEdge::Trailing,
                            palette,
                            window,
                            cx,
                            move |view, width, _, cx| {
                                if let Some(page) = view.current_page()
                                    && let PageContent::Settings { sections, .. } = &page.content
                                    && sections.resize_sidebar(
                                        width.map(|width| f32::from(width) / scale),
                                        available,
                                    )
                                {
                                    cx.notify();
                                }
                            },
                        )),
                )
            })
            .child(content)
    }

    fn settings_options(
        &self,
        sections: &Sections,
        selected: Section,
        query: &str,
        row_width: f32,
        reading_column: Div,
        palette: Palette,
        cx: &mut Context<Self>,
    ) -> Div {
        let filtering = !query.is_empty();
        let settings = &self.settings;
        let scale = settings.scale();
        let show_shortcut_link = filtering
            && ["快捷键", "按键", "组合键"]
                .iter()
                .any(|label| label.contains(query));
        let show_accounts = if filtering {
            [Section::Accounts.label(), "登录", "已保存账号", "账号用途"]
                .into_iter()
                .chain(Purpose::ALL.map(Purpose::label))
                .any(|label| label.contains(&query))
        } else {
            selected == Section::Accounts
        };
        let show_messages = if filtering {
            Section::Messages.label().contains(&query) || MessageSettings::matches(&query)
        } else {
            selected == Section::Messages
        };
        let appearance_mode = settings.theme.mode();
        #[cfg(any(target_os = "linux", target_os = "macos", windows))]
        let uninstall_target = (filtering || selected == Section::Desktop)
            .then(platform::uninstall::Target::detect)
            .flatten();
        let heading = |card: Card| {
            #[cfg(any(target_os = "linux", target_os = "macos", windows))]
            if card == Card::Diagnostics && uninstall_target.is_some() {
                return "诊断与卸载";
            }
            card.heading()
        };
        let matches = |card: Card, title: &str| {
            if filtering {
                #[cfg(windows)]
                if card == Card::WindowAndSystem {
                    use system_switches::Setting;

                    if title == DEFAULT_APPS_TITLE
                        && (Setting::LinkProtocol.title().to_lowercase().contains(query)
                            || Setting::LinkProtocol.search_matches(query)
                            || OPEN_WITH_TITLE.contains(query)
                            || "文件关联".contains(query))
                    {
                        return true;
                    }
                    if [Setting::DesktopShortcut, Setting::LinkProtocol]
                        .into_iter()
                        .any(|setting| title == setting.title() && setting.search_matches(query))
                    {
                        return true;
                    }
                }
                #[cfg(any(target_os = "linux", target_os = "macos", windows))]
                if card == Card::Diagnostics
                    && title == uninstall::TITLE
                    && uninstall::BUTTON_LABEL.contains(query)
                {
                    return true;
                }
                title.to_lowercase().contains(&query)
                    || heading(card).to_lowercase().contains(&query)
                    || card.section().label().contains(&query)
                    || card == Card::Theme && appearance::matches_theme(title, &query)
                    || card == Card::ProxyAndRetry && MaintenanceSettings::proxy_matches(&query)
                    || card == Card::FeedFilters && FeedSettings::matches(&query)
                    || card == Card::PlaybackSpeed
                        && title == CUSTOM_RATE_TITLE
                        && "恢复默认倍速列表".contains(&query)
                    || card == Card::SponsorBlock && segments::matches(&query)
                    || card == Card::PlaybackQuality && media::matches_quality(title, &query)
                    || card == Card::PlaybackAdvanced && media::matches_advanced(title, &query)
                    || card == Card::SystemMedia
                        && ["媒体键", "耳机", "锁屏", "控制中心", "now playing"]
                            .iter()
                            .any(|keyword| keyword.contains(&query))
            } else {
                card.section() == selected
            }
        };
        let row_with_layout = |card: Card,
                               title: &'static str,
                               description: Option<AnyElement>,
                               controls: AnyElement,
                               layout: RowLayout| {
            matches(card, title).then(|| {
                (
                    card,
                    SettingRow::new(title, controls)
                        .description(description)
                        .layout(layout)
                        .render(cx)
                        .id(title),
                )
            })
        };
        let panel = |card, controls: AnyElement| {
            matches(card, "").then(|| (card, row_inset().child(controls).id("form")))
        };
        let describe = |text: &str| (!text.is_empty()).then(|| text.to_owned().into_any_element());
        let group = |card, title, description, controls| {
            row_with_layout(
                card,
                title,
                describe(description),
                controls,
                RowLayout::Stacked,
            )
        };
        let custom_row = |card, title, description, controls| {
            row_with_layout(card, title, description, controls, RowLayout::Inline)
        };
        let can_register_associations = crate::desktop::can_register_associations();
        #[cfg(windows)]
        let packaged = matches!(platform::package::is_packaged(), Ok(true));
        let row = |card, title, description, controls| {
            custom_row(card, title, describe(description), controls)
        };
        let json_layout = |format| {
            if self.data_settings.editing_json(format) {
                RowLayout::Stacked
            } else {
                RowLayout::Inline
            }
        };
        let (cache_usage, cache_actions) = self.request_cache_usage(cx);
        let (cache_limit_status, cache_limit_controls) = self.request_cache_limit(cx);
        let options = [
            row(
                Card::Theme,
                MODE_LABEL,
                "",
                segmented(
                    "appearance-mode",
                    AppearanceMode::ALL,
                    appearance_mode,
                    |view, mode, window, cx| {
                        view.edit_settings(window, cx, |settings| settings.theme.set_mode(mode))
                    },
                    cx,
                )
                .into_any_element(),
            ),
            (appearance_mode != AppearanceMode::Dark)
                .then(|| {
                    row(
                        Card::Theme,
                        LIGHT_LABEL,
                        "",
                        self.light_theme_control(cx).into_any_element(),
                    )
                })
                .flatten(),
            (appearance_mode != AppearanceMode::Light)
                .then(|| {
                    row(
                        Card::Theme,
                        DARK_LABEL,
                        "",
                        self.dark_theme_control(cx).into_any_element(),
                    )
                })
                .flatten(),
            row(
                Card::Theme,
                "减少动态效果",
                "关闭此选项时跟随系统偏好",
                self.settings_toggle(
                    "reduce-motion",
                    "减少动态效果",
                    settings.reduce_motion,
                    |settings| &mut settings.reduce_motion,
                    cx,
                )
                .into_any_element(),
            ),
            custom_row(
                Card::Typography,
                "界面缩放",
                describe("调整应用文字和控件大小"),
                self.scale_controls(cx).into_any_element(),
            ),
            custom_row(
                Card::Typography,
                "界面字体",
                Some(self.interface_font_preview(palette, cx).into_any_element()),
                self.interface_font_controls(cx).into_any_element(),
            ),
            row(
                Card::Display,
                "横向布局",
                "空间足够时，首页、直播、番剧和搜索等卡片列表自动排成多栏",
                self.settings_toggle(
                    "wide-layout",
                    "横向布局",
                    settings.wide_layout,
                    |settings| &mut settings.wide_layout,
                    cx,
                )
                .into_any_element(),
            ),
            row(
                Card::Display,
                "浏览卡片最小宽度",
                "用于首页、直播、番剧、收藏和用户主页的卡片网格",
                Self::stepper(
                    "home-width",
                    "浏览卡片最小宽度",
                    |settings| &mut settings.home_card_width,
                    settings.home_card_width,
                    (160, 520, 20),
                    " px",
                    cx,
                )
                .into_any_element(),
            ),
            row(
                Card::Display,
                "搜索卡片最小宽度",
                "用于搜索结果的视频卡片",
                Self::stepper(
                    "list-width",
                    "搜索卡片最小宽度",
                    |settings| &mut settings.list_card_width,
                    settings.list_card_width,
                    (160, 520, 20),
                    " px",
                    cx,
                )
                .into_any_element(),
            ),
            row(
                Card::Recommendations,
                "首页推荐来源",
                "",
                segmented(
                    "settings-recommendation-source",
                    crate::preferences::feed::FeedPrefs::SOURCES,
                    settings.feed.source,
                    |view, source, window, cx| {
                        view.choose_recommendation_source(source, window, cx)
                    },
                    cx,
                )
                .into_any_element(),
            ),
            row(
                Card::Recommendations,
                "刷新时保留已加载的推荐",
                "",
                self.settings_toggle(
                    "keep-feed-on-refresh",
                    "刷新时保留已加载的推荐",
                    settings.feed.keep_on_refresh,
                    |settings| &mut settings.feed.keep_on_refresh,
                    cx,
                )
                .into_any_element(),
            ),
            row(
                Card::FeedPolicy,
                "已关注 UP 主豁免",
                "首页推荐中的已关注 UP 主不受过滤规则限制",
                self.settings_toggle(
                    "followed-filter-exempt",
                    "已关注 UP 主豁免",
                    settings.feed.filters.exempt_followed,
                    |settings| &mut settings.feed.filters.exempt_followed,
                    cx,
                )
                .into_any_element(),
            ),
            row(
                Card::FeedPolicy,
                "同时过滤详情页相关视频",
                "",
                self.settings_toggle(
                    "filter-related",
                    "同时过滤详情页相关视频",
                    settings.feed.filters.apply_to_related,
                    |settings| &mut settings.feed.filters.apply_to_related,
                    cx,
                )
                .into_any_element(),
            ),
            row(
                Card::FeedPolicy,
                MineTab::Blacklist.label(),
                "",
                Button::new("open-mine-blacklist")
                    .label("打开名单")
                    .secondary()
                    .outline()
                    .on_click(cx.listener(|view, _, window, cx| {
                        view.open_page(Page::Mine(MineTab::Blacklist), window, cx);
                    }))
                    .into_any_element(),
            ),
            panel(
                Card::FeedFilters,
                self.feed_filter_controls(row_width, cx).into_any_element(),
            ),
            row(
                Card::Interactions,
                "启动时开启无痕模式",
                "开启后会在重启应用时保留无痕模式",
                crate::ui::settings::settings_switch(
                    "persistent-incognito",
                    "启动时开启无痕模式",
                    settings.persistent_incognito,
                    cx,
                )
                    .on_click(cx.listener(|view, &enabled, window, cx| {
                        let mode = if enabled {
                            crate::incognito::Incognito::Persistent
                        } else {
                            crate::incognito::Incognito::Off
                        };
                        view.set_incognito(mode, window, cx);
                    }))
                    .into_any_element(),
            ),
            row(
                Card::Interactions,
                "快速收藏",
                "开启后可指定默认收藏夹",
                self.settings_toggle(
                    "quick-video-favorite",
                    "快速收藏",
                    settings.video.quick_favorite,
                    |settings| &mut settings.video.quick_favorite,
                    cx,
                )
                .into_any_element(),
            ),
            settings
                .video
                .quick_favorite
                .then(|| {
                    row(
                        Card::Interactions,
                        "默认收藏夹",
                        "",
                        self.video_favorite_settings(palette, cx).into_any_element(),
                    )
                })
                .flatten(),
            row(
                Card::Interactions,
                "启用 AI 总结",
                "",
                self.settings_toggle(
                    "ai-video-summary",
                    "启用 AI 总结",
                    settings.video.ai_summary,
                    |settings| &mut settings.video.ai_summary,
                    cx,
                )
                .into_any_element(),
            ),
            row(
                Card::Interactions,
                "动态和评论表情提示",
                "",
                self.settings_toggle(
                    "interaction-emote-hints",
                    "动态和评论表情提示",
                    settings.interactions.emote_hints,
                    |settings| &mut settings.interactions.emote_hints,
                    cx,
                )
                .into_any_element(),
            ),
            row(
                Card::Interactions,
                "图片底部显示来源",
                "评论与动态图片",
                self.settings_toggle(
                    "interaction-image-source",
                    "图片底部显示来源",
                    settings.interactions.image_source,
                    |settings| &mut settings.interactions.image_source,
                    cx,
                )
                .into_any_element(),
            ),
            row(
                Card::Interactions,
                "发布后防吞检测",
                "发送评论、发布或转发动态后，以游客身份检查可见性",
                self.settings_toggle(
                    "interaction-visibility-check",
                    "发布后防吞检测",
                    settings.interactions.check_visibility,
                    |settings| &mut settings.interactions.check_visibility,
                    cx,
                )
                .into_any_element(),
            ),
            row(
                Card::Comments,
                "显示视频评论区",
                "",
                self.settings_toggle(
                    "show-video-comments",
                    "显示视频评论区",
                    settings.comments.show_video,
                    |settings| &mut settings.comments.show_video,
                    cx,
                )
                .into_any_element(),
            ),
            row(
                Card::Comments,
                "显示番剧评论区",
                "",
                self.settings_toggle(
                    "show-bangumi-comments",
                    "显示番剧评论区",
                    settings.comments.show_bangumi,
                    |settings| &mut settings.comments.show_bangumi,
                    cx,
                )
                .into_any_element(),
            ),
            row(
                Card::Comments,
                "长评论折叠行数",
                "0 表示全文显示",
                Self::stepper(
                    "comment-lines",
                    "长评论折叠行数",
                    |settings| &mut settings.comments.fold_lines,
                    settings.comments.fold_lines,
                    (0, 30, 1),
                    " 行",
                    cx,
                )
                .into_any_element(),
            ),
            row(
                Card::Comments,
                "评论线程折叠深度",
                "0 表示展开所有子线程",
                Self::stepper(
                    "comment-depth",
                    "评论线程折叠深度",
                    |settings| &mut settings.comments.fold_depth,
                    settings.comments.fold_depth,
                    (0, 30, 1),
                    " 层",
                    cx,
                )
                .into_any_element(),
            ),
            row(
                Card::Comments,
                "记录已发送评论",
                "在评论区顶部的「已发送」中查看",
                self.settings_toggle(
                    "record-sent-comments",
                    "记录已发送评论",
                    settings.comments.record_sent,
                    |settings| &mut settings.comments.record_sent,
                    cx,
                )
                .into_any_element(),
            ),
            group(
                Card::Comments,
                "评论关键词过滤",
                "",
                self.comment_keywords
                    .render("comment-keywords", &settings.comments.keywords, cx)
                    .into_any_element(),
            ),
            row(
                Card::Comments,
                "屏蔽带货评论",
                "",
                self.settings_toggle(
                    "hide-commercial-comments",
                    "屏蔽带货评论",
                    settings.comments.hide_commercial,
                    |settings| &mut settings.comments.hide_commercial,
                    cx,
                )
                .into_any_element(),
            ),
            row(
                Card::Comments,
                "屏蔽复制视频简介的评论",
                "",
                self.settings_toggle(
                    "hide-copied-description",
                    "屏蔽复制视频简介的评论",
                    settings.comments.hide_description,
                    |settings| &mut settings.comments.hide_description,
                    cx,
                )
                .into_any_element(),
            ),
            row(
                Card::Comments,
                "评论 @ 人数过滤",
                "隐藏达到设置人数的评论，0 表示关闭",
                Self::stepper(
                    "comment-mention-limit",
                    "评论 @ 人数过滤",
                    |settings| &mut settings.comments.mention_limit,
                    settings.comments.mention_limit,
                    (0, 30, 1),
                    " 人",
                    cx,
                )
                .into_any_element(),
            ),
            row(
                Card::Comments,
                "屏蔽只包含 @ 用户的评论",
                "",
                self.settings_toggle(
                    "hide-mention-only-comments",
                    "屏蔽只包含 @ 用户的评论",
                    settings.comments.hide_mentions_only,
                    |settings| &mut settings.comments.hide_mentions_only,
                    cx,
                )
                .into_any_element(),
            ),
            group(
                Card::Dynamics,
                "动态关键词过滤",
                "隐藏标题、正文或转发原文包含任一关键词的动态",
                self.dynamic_keywords
                    .render("dynamic-keywords", &settings.dynamics.keywords, cx)
                    .into_any_element(),
            ),
            row(
                Card::Dynamics,
                "屏蔽带货动态",
                "",
                self.settings_toggle(
                    "hide-commercial-dynamics",
                    "屏蔽带货动态",
                    settings.dynamics.hide_commercial,
                    |settings| &mut settings.dynamics.hide_commercial,
                    cx,
                )
                .into_any_element(),
            ),
            #[cfg(not(target_os = "macos"))]
            row(
                Card::WindowAndSystem,
                "系统标题栏",
                "",
                self.settings_toggle(
                    "system-titlebar",
                    "系统标题栏",
                    settings.window.system_titlebar,
                    |settings| &mut settings.window.system_titlebar,
                    cx,
                )
                .into_any_element(),
            ),
            #[cfg(windows)]
            {
                let setting = system_switches::Setting::DesktopShortcut;
                let (description, control) = setting.controls(cx);
                custom_row(Card::WindowAndSystem, setting.title(), description, control)
            },
            row(
                Card::WindowAndSystem,
                "托盘图标",
                "",
                self.settings_toggle(
                    "tray",
                    "托盘图标",
                    settings.window.tray,
                    |settings| &mut settings.window.tray,
                    cx,
                )
                .into_any_element(),
            ),
            row(
                Card::WindowAndSystem,
                "关闭主窗口时",
                if cfg!(target_os = "macos") {
                    "在后台运行时可从 Dock 或托盘恢复"
                } else {
                    "托盘不可用时，关闭最后一个窗口会退出应用"
                },
                {
                    use platform::desktop::CloseBehavior;

                    segmented(
                        "main-window-close",
                        [
                            (
                                CloseBehavior::KeepRunning,
                                if cfg!(target_os = "macos") {
                                    "保留后台运行"
                                } else {
                                    "最小化到托盘"
                                },
                            ),
                            (CloseBehavior::Quit, "退出应用"),
                        ],
                        settings.window.close,
                        |view, close, window, cx| {
                            view.edit_settings(window, cx, |settings| settings.window.close = close)
                        },
                        cx,
                    )
                    .into_any_element()
                },
            ),
            #[cfg(any(target_os = "linux", windows))]
            can_register_associations
                .then(|| {
                    row(
                        Card::WindowAndSystem,
                        OPEN_WITH_TITLE,
                        "在系统菜单中用 GiliGili 打开常用视频文件",
                        self.video_association_control(palette, cx)
                            .into_any_element(),
                    )
                })
                .flatten(),
            #[cfg(windows)]
            can_register_associations
                .then(|| {
                    let setting = system_switches::Setting::LinkProtocol;
                    let (description, control) = setting.controls(cx);
                    custom_row(Card::WindowAndSystem, setting.title(), description, control)
                })
                .flatten(),
            #[cfg(windows)]
            packaged
                .then(|| {
                    row(
                        Card::WindowAndSystem,
                        DEFAULT_APPS_TITLE,
                        "在 Windows 中管理 B 站深度链接和视频文件关联",
                        Button::new("windows-default-apps")
                            .secondary()
                            .outline()
                            .small()
                            .label("在 Windows 中管理")
                            .on_click(|_, _, cx| {
                                cx.open_url(platform::package::default_apps_settings_url().as_str());
                            })
                            .into_any_element(),
                    )
                })
                .flatten(),
            #[cfg(not(windows))]
            can_register_associations
                .then(|| {
                    row(
                        Card::WindowAndSystem,
                        "B 站深度链接",
                        if cfg!(target_os = "macos") {
                            "从 GiliGili.app 启动后，可将 bilibili:// 链接交给 GiliGili 打开"
                        } else {
                            "允许系统用 GiliGili 打开 bilibili:// 链接"
                        },
                        Button::new("register-bilibili-links")
                            .secondary()
                            .outline()
                            .label("设为默认应用")
                            .on_click(|_, window, cx| {
                                crate::desktop::register_link_protocol(window, cx)
                            })
                            .into_any_element(),
                    )
                })
                .flatten(),
            ["检查更新", "当前版本", crate::APP_NAME]
                .into_iter()
                .any(|title| matches(Card::AboutAndUpdates, title))
                .then(|| {
                    (
                        Card::AboutAndUpdates,
                        self.update_card(cx).id("app-update-card"),
                    )
                }),
            about::SUPPORT_KEYWORDS
                .into_iter()
                .any(|title| matches(Card::AboutAndUpdates, title))
                .then(|| {
                    (
                        Card::AboutAndUpdates,
                        about::repository_footer(cx).id("repository-footer"),
                    )
                }),
            matches(Card::Diagnostics, LOG_TITLE)
                .then(|| (Card::Diagnostics, self.log_row(cx).id(LOG_TITLE))),
            #[cfg(any(target_os = "linux", target_os = "macos", windows))]
            uninstall_target
                .as_ref()
                .filter(|_| matches(Card::Diagnostics, uninstall::TITLE))
                .cloned()
                .and_then(|target| {
                    row(
                        Card::Diagnostics,
                        uninstall::TITLE,
                        uninstall::description(target.removal()),
                        uninstall::button(target, cx).into_any_element(),
                    )
                }),
            row(
                Card::Transport,
                "启用 HTTP/2",
                "",
                self.settings_toggle(
                    "network-http2",
                    "启用 HTTP/2",
                    settings.network.http2,
                    |settings| &mut settings.network.http2,
                    cx,
                )
                .into_any_element(),
            ),
            panel(
                Card::ProxyAndRetry,
                self.network_controls(row_width, cx).into_any_element(),
            ),
            custom_row(
                Card::RequestCache,
                "当前占用",
                Some(cache_usage.into_any_element()),
                cache_actions.into_any_element(),
            ),
            custom_row(
                Card::RequestCache,
                "HTTP 缓存上限",
                Some(cache_limit_status.into_any_element()),
                cache_limit_controls.into_any_element(),
            ),
            matches(Card::Files, CACHE_PATH_LABEL).then(|| {
                let (actions, details) = self.cache_path_controls(cx);
                (
                    Card::Files,
                    div()
                        .id(CACHE_PATH_LABEL)
                        .child(SettingRow::new(CACHE_PATH_LABEL, actions).render(cx))
                        .child(details),
                )
            }),
            row(
                Card::Files,
                "本地已看区间",
                "仅清除播放进度条的已看标记，保留续播位置与 B 站观看记录",
                self.clear_watched_button(cx).into_any_element(),
            ),
            row(
                Card::Backup,
                "ZIP 数据包备份与恢复",
                "数据包含登录凭据，请妥善保管",
                self.archive_controls(cx).into_any_element(),
            ),
            row_with_layout(
                Card::Backup,
                "设置备份与恢复",
                describe("恢复后重启可应用全部设置"),
                self.json_backup_controls(Format::Settings, cx)
                    .into_any_element(),
                json_layout(Format::Settings),
            ),
            row_with_layout(
                Card::Backup,
                "登录信息备份与恢复",
                describe("备份含登录凭据，请妥善保管"),
                self.json_backup_controls(Format::Accounts, cx)
                    .into_any_element(),
                json_layout(Format::Accounts),
            ),
            panel(
                Card::WebDav,
                self.webdav_form(row_width, cx).into_any_element(),
            ),
            matches(Card::WebDav, WEBDAV_SYNC_LABEL).then(|| {
                let (description, controls) = self.webdav_sync_controls(cx);
                (
                    Card::WebDav,
                    SettingRow::new(WEBDAV_SYNC_LABEL, controls)
                        .description(Some(description.into_any_element()))
                        .render(cx)
                        .id(WEBDAV_SYNC_LABEL),
                )
            }),
            row(
                Card::Reset,
                "重置设置与数据",
                "重置偏好保留登录信息与离线缓存 · 重置全部数据会清除本地数据并重启",
                self.reset_controls(cx).into_any_element(),
            ),
        ];
        let show_playback = filtering || selected == Section::Playback;
        let PlayerRows {
            rows: playback,
            custom_rates,
        } = if show_playback || selected == Section::Subtitles {
            self.playback_rows(palette, cx)
        } else {
            PlayerRows::default()
        };
        let danmaku = if filtering || selected == Section::Danmaku {
            self.danmaku_rows(palette, cx)
        } else {
            Vec::new()
        };
        let player = playback
            .into_iter()
            .chain(
                show_playback
                    .then(|| self.audio_rows(cx))
                    .into_iter()
                    .flatten(),
            )
            .chain(danmaku)
            .filter_map(|(card, title, description, controls)| {
                if title == "字幕预览" {
                    group(card, title, description, controls)
                } else {
                    row(card, title, description, controls)
                }
            });
        let danmaku_rules = matches(Card::DanmakuRules, danmaku::RULES_TITLE).then(|| {
            (
                Card::DanmakuRules,
                self.danmaku_rule_controls(row_width, palette, cx)
                    .id(danmaku::RULES_TITLE),
            )
        });
        let rates = custom_rates.and_then(|(add, list)| {
            matches(Card::PlaybackSpeed, CUSTOM_RATE_TITLE).then(|| {
                (
                    Card::PlaybackSpeed,
                    div()
                        .id(CUSTOM_RATE_TITLE)
                        .child(SettingRow::new(CUSTOM_RATE_TITLE, add).render(cx))
                        .child(div().px(rems(SECTION_PADDING / 14.)).pb_2().child(list)),
                )
            })
        });
        let can_reset_rates = rates.is_some();
        let skips = show_playback
            .then(|| {
                row(
                    Card::PlaybackSpeed,
                    "番剧片头与片尾",
                    "",
                    self.pgc_segment_settings(cx).into_any_element(),
                )
            })
            .flatten();
        let sponsor_block = (show_playback && matches(Card::SponsorBlock, SPONSOR_BLOCK_TITLE))
            .then(|| self.sponsor_block_rows(row_width, palette, cx))
            .into_iter()
            .flatten()
            .map(|row| (Card::SponsorBlock, row));
        let media = show_playback
            .then(|| {
                self.quality_rows(&sections.playback, cx)
                    .into_iter()
                    .chain(self.advanced_rows(cx))
            })
            .into_iter()
            .flatten()
            .filter_map(|(card, title, description, controls)| {
                row(card, title, description, controls)
            });
        let system_media = show_playback
            .then(|| self.system_media_rows(settings.media.system_media, cx))
            .into_iter()
            .flatten()
            .filter_map(|(card, title, description, controls)| {
                row(card, title, description, controls)
            });
        let navigation = if filtering || selected == Section::Navigation {
            self.navigation_rows(&matches, row, cx)
        } else {
            Vec::new()
        };
        let mut cards: Vec<(Card, Vec<_>)> = Vec::new();
        for (card, row) in options
            .into_iter()
            .flatten()
            .chain(navigation)
            .chain(self.search_setting_rows(&matches, cx))
            .chain(player)
            .chain(danmaku_rules)
            .chain(rates)
            .chain(skips)
            .chain(system_media)
            .chain(sponsor_block)
            .chain(media)
        {
            if let Some((_, rows)) = cards.iter_mut().find(|(group, _)| *group == card) {
                rows.push(row);
            } else {
                cards.push((card, vec![row]));
            }
        }
        let show_data_notice = cards
            .iter()
            .any(|(card, _)| card.section() == Section::Data || *card == Card::Typography);
        reading_column
            .flex()
            .flex_col()
            .gap(SECTION_GAP)
            .pb(px(INSET * scale))
            .child(settings_heading(
                if filtering {
                    "搜索结果"
                } else {
                    selected.label()
                },
                scale,
            ))
            .when(show_shortcut_link, |content| {
                content.child(section(
                    Section::Shortcuts.label(),
                    None,
                    [SettingRow::new(
                        "应用与播放器按键",
                        ui::button("open-shortcuts", "打开", false).on_click(cx.listener(
                            |view, _, window, cx| {
                                view.select_settings_section(Section::Shortcuts, window, cx);
                                view.focus_settings_search(window, cx);
                            },
                        )),
                    )
                    .render(cx)],
                    cx,
                ))
            })
            .children(self.settings_error.as_ref().map(|error| {
                div()
                    .text_sm()
                    .text_color(rgb(palette.danger.ink))
                    .child(error.clone())
            }))
            .when(show_data_notice, |content| {
                content.children(
                    self.data_settings
                        .notice()
                        .map(|message| hint(message.to_owned(), cx)),
                )
            })
            .when(show_accounts, |content| {
                self.account_view
                    .update(cx, |accounts, cx| accounts.set_palette(palette, cx));
                content.child(self.account_view.clone())
            })
            .when(show_messages, |content| {
                content.child(self.message_settings.clone())
            })
            .when(
                cards.is_empty() && !show_accounts && !show_messages && !show_shortcut_link,
                |rows| {
                    rows.child(ui::notice(
                        palette,
                        "没有匹配的设置",
                        Some("试试其他关键词。"),
                    ))
                },
            )
            .children(cards.into_iter().map(|(card, rows)| {
                let note = card
                    .note(settings)
                    .map(|text| hint(text, cx).into_any_element());
                if card == Card::PlaybackAdvanced && !filtering {
                    let expanded = sections.playback.read(cx).advanced;
                    return section_with_heading(
                        Self::playback_advanced_heading(&sections.playback, expanded, palette, cx),
                        note,
                        expanded.then_some(rows),
                        cx,
                    )
                    .id(heading(card));
                }
                section(
                    heading(card),
                    if card == Card::PlaybackSpeed && can_reset_rates {
                        Some(Self::reset_speed_list(cx))
                    } else {
                        Self::navigation_reset(card, cx).or(note)
                    },
                    rows,
                    cx,
                )
                .id(heading(card))
            }))
    }

    fn playback_advanced_heading(
        panel: &Entity<PlaybackPanel>,
        expanded: bool,
        palette: Palette,
        cx: &Context<Self>,
    ) -> Button {
        let title = Card::PlaybackAdvanced.heading();
        let panel = panel.clone();
        Button::new("playback-advanced-disclosure")
            .ghost()
            .small()
            .h(rems(26. / 14.))
            .px_0()
            .accessibility_label(title)
            .aria_expanded(expanded)
            .child(hint(title, cx).font_weight(FontWeight::MEDIUM))
            .child(
                Icon::new(if expanded {
                    IconName::ChevronDown
                } else {
                    IconName::ChevronRight
                })
                .size(rems(12. / 14.))
                .text_color(rgb(palette.muted)),
            )
            .on_click(cx.listener(move |_, _, _, cx| {
                panel.update(cx, |panel, _| panel.advanced = !panel.advanced);
                cx.notify();
            }))
    }

    fn video_favorite_settings(&self, palette: Palette, cx: &Context<Self>) -> Div {
        let muted = |text: String| div().text_sm().text_color(rgb(palette.muted)).child(text);
        let picker = &self.favorite_picker;
        let content = div().flex().flex_col().items_end().gap_2().child(
            Button::new("load-video-favorite-default")
                .secondary()
                .outline()
                .label("选择收藏夹")
                .disabled(matches!(picker, Read::Loading { .. }))
                .on_click(cx.listener(|view, _, _, cx| view.load_video_favorite_choices(cx))),
        );
        let choices = match picker {
            Read::Idle => return content,
            Read::Loading { .. } => muted("正在加载收藏夹…".into()).into_any_element(),
            Read::Failed(error) => muted(error.to_string())
                .text_color(rgb(palette.accent))
                .into_any_element(),
            Read::Ready((_, folders)) if folders.is_empty() => {
                muted("当前账号暂无收藏夹。".into()).into_any_element()
            }
            Read::Ready((mid, folders)) => {
                let mid = *mid;
                let selected = self.settings.video.default_folders.get(&mid).copied();
                let label = folders
                    .iter()
                    .find(|folder| Some(folder.id) == selected)
                    .map(|folder| folder.title.clone())
                    .unwrap_or_else(|| "未设置".into());
                choice(
                    ("default-video-folder", mid.get()),
                    "默认收藏夹",
                    std::iter::once((None, "未设置".into())).chain(
                        folders
                            .iter()
                            .map(|folder| (Some(folder.id), folder.title.clone())),
                    ),
                    (selected, label),
                    move |view, folder, window, cx| {
                        view.set_video_favorite_folder(mid, folder, window, cx)
                    },
                    cx,
                )
                .into_any_element()
            }
        };
        content.child(choices)
    }

    fn load_video_favorite_choices(&mut self, cx: &mut Context<Self>) {
        if matches!(self.favorite_picker, Read::Loading { .. }) {
            return;
        }
        let api = crate::application(cx);
        let task = cx.spawn(async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let identity = VideoIdentity::required(&api)?;
                    let account = identity.account();
                    let folders = api
                        .favorites()
                        .favorite_folders(account.mid, account.cookie)?;
                    Ok((account.mid, folders))
                })
                .await;
            let _ = view.update(cx, |view, cx| {
                view.favorite_picker = result.into();
                cx.notify();
            });
        });
        self.favorite_picker = Read::Loading { _task: task };
        cx.notify();
    }

    fn set_video_favorite_folder(
        &mut self,
        mid: NonZeroU64,
        folder: Option<NonZeroU64>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !VideoIdentity::required(&crate::application(cx))
            .is_ok_and(|identity| identity.mid() == mid)
        {
            self.load_video_favorite_choices(cx);
            return;
        }
        self.edit_settings(window, cx, |settings| match folder {
            Some(id) => {
                settings.video.default_folders.insert(mid, id);
            }
            None => {
                settings.video.default_folders.remove(&mid);
            }
        });
    }

    #[cfg(any(target_os = "linux", windows))]
    fn video_association_control(&self, palette: Palette, cx: &Context<Self>) -> Div {
        use crate::{desktop::VideoAssociation, ui::settings::settings_switch};

        let (enabled, status, error) = match cx.global::<VideoAssociation>() {
            VideoAssociation::Loading => (false, Some("正在读取"), None),
            VideoAssociation::Ready(enabled, error) => (*enabled, None, error.as_ref()),
            VideoAssociation::Changing(enabled) => (*enabled, Some("正在更新"), None),
            VideoAssociation::Unavailable(error) => {
                return div()
                    .flex()
                    .flex_col()
                    .items_start()
                    .gap_1()
                    .child(
                        Button::new("retry-video-open-with")
                            .secondary()
                            .outline()
                            .label("重试")
                            .on_click(|_, _, cx| VideoAssociation::toggle(cx)),
                    )
                    .child(div().text_color(rgb(palette.muted)).child(error.clone()));
            }
        };
        div()
            .flex()
            .flex_col()
            .items_start()
            .gap_1()
            .child(
                settings_switch("video-open-with", "添加到系统打开方式", enabled, cx)
                    .disabled(status.is_some())
                    .on_change(|_, _, cx| VideoAssociation::toggle(cx)),
            )
            .children(status.map(|status| div().text_sm().child(status)))
            .children(error.map(|error| div().text_color(rgb(palette.muted)).child(error.clone())))
    }
}

fn settings_input(
    value: &str,
    placeholder: &'static str,
    masked: bool,
    window: &mut Window,
    cx: &mut Context<MainView>,
) -> Entity<InputState> {
    cx.new(|cx| {
        let mut input = InputState::new(window, cx)
            .placeholder(placeholder)
            .masked(masked);
        input.set_value(value.to_owned(), window, cx);
        input
    })
}

fn input_field(
    label: &'static str,
    id: &'static str,
    input: &Entity<InputState>,
    cx: &Context<MainView>,
) -> Div {
    field(label, None, inset_input(input, cx).accessibility_id(id), cx)
        .w(rems(15.))
        .max_w_full()
}

fn choices(items: impl IntoIterator<Item = impl IntoElement>) -> Div {
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .justify_end()
        .gap_2()
        .children(items)
}
