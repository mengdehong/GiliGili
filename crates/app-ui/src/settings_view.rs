mod controls;
mod danmaku;
mod data;
mod feed;
mod maintenance;
mod media;
mod messages;
mod playback;
mod sections;
mod segments;
mod shortcuts;
mod typography;

pub(crate) use danmaku::RuleEditor;
pub(crate) use data::{DataRestored, DataSettings};
pub(crate) use feed::FeedSettings;
pub(crate) use maintenance::MaintenanceSettings;
pub(crate) use media::{CdnSample, CdnSettings};
pub(crate) use messages::{EditMessagePrefs, MessageSettings};
pub(crate) use sections::{OpenSettings, Section, Sections, more_settings};
pub(crate) use segments::SegmentSettings;
pub(crate) use shortcuts::ShortcutEditor;

use std::num::NonZeroU64;

use app_core::{accounts::Purpose, favorites::Folder};
use gpui_kit::{
    AnyElement, BoxShadow, Context, Div, Entity, FontWeight, Stateful, Window,
    assets::IconName,
    base::{Tab, Tabs, input::InputState},
    component::{
        ActiveTheme, Disableable, Icon, ThemeMode,
        button::{Button, ButtonVariants},
        switch::Switch,
    },
    div, point,
    prelude::*,
    px, relative, rems, rgb, white,
};

pub(crate) use controls::segmented;
use controls::{control_border, dropdown, inset_input};

use crate::{
    InterfaceFonts, MainView, PageContent, PageState,
    detail::VideoIdentity,
    navigation::{
        Destination, HomeTab, MineTab, Page, SidebarSlot,
        chrome::{INSET, content_width},
    },
    preferences::{
        Appearance, NavigationLayout, NavigationPrefs, Placement, Settings, parse_keywords,
    },
    ui::{
        self, Palette, Read,
        split::{HandleEdge, horizontal_split_handle},
    },
};

const RESTART: &str = "下次启动生效";
const READING_WIDTH: f32 = 800.;
const READING_PADDING: f32 = 40.;
const CARD_PADDING: f32 = 16.;

pub(super) type FavoritePicker = Read<(NonZeroU64, Vec<Folder>)>;

struct PlacementGroup {
    title: Option<&'static str>,
    entries: Vec<usize>,
    reorder: bool,
}

impl PlacementGroup {
    fn all(count: usize) -> Vec<Self> {
        vec![Self {
            title: None,
            entries: (0..count).collect(),
            reorder: true,
        }]
    }

    fn navigation(prefs: &NavigationPrefs) -> Vec<Self> {
        if prefs.layout == NavigationLayout::Bottom {
            return Self::all(prefs.destinations.len());
        }
        SidebarSlot::ALL
            .into_iter()
            .map(|slot| {
                let (title, reorder) = match slot {
                    SidebarSlot::Main => ("侧栏主入口", true),
                    SidebarSlot::Utilities => ("侧栏底部入口", true),
                    SidebarSlot::Profile => ("侧栏底部头像", false),
                    SidebarSlot::Toolbar => ("顶栏入口", false),
                };
                Self {
                    title: Some(title),
                    entries: prefs
                        .destinations
                        .iter()
                        .enumerate()
                        .filter_map(|(index, entry)| {
                            (entry.item.sidebar_slot() == slot).then_some(index)
                        })
                        .collect(),
                    reorder,
                }
            })
            .collect()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Card {
    Theme,
    Typography,
    Display,
    Navigation,
    Home,
    Library,
    PlaybackBehavior,
    PlaybackFullscreen,
    PlaybackSpeed,
    PlaybackQuality,
    Subtitles,
    DanmakuDisplay,
    DanmakuRules,
    PlaybackOutput,
    PlaybackNetwork,
    CellularQuality,
    Segments,
    Recommendations,
    FeedFilters,
    Blacklist,
    Interactions,
    Comments,
    CommentFilters,
    Dynamics,
    Window,
    Shortcuts,
    Links,
    Maintenance,
    Connection,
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
            Self::Navigation | Self::Home | Self::Library => Section::Navigation,
            Self::PlaybackBehavior
            | Self::PlaybackFullscreen
            | Self::PlaybackSpeed
            | Self::PlaybackQuality
            | Self::PlaybackOutput
            | Self::PlaybackNetwork
            | Self::CellularQuality
            | Self::Segments => Section::Playback,
            Self::Subtitles => Section::Subtitles,
            Self::DanmakuDisplay | Self::DanmakuRules => Section::Danmaku,
            Self::Recommendations | Self::FeedFilters | Self::Blacklist => Section::Feed,
            Self::Interactions | Self::Comments | Self::CommentFilters | Self::Dynamics => {
                Section::Community
            }
            Self::Window | Self::Shortcuts | Self::Links | Self::Maintenance => Section::Desktop,
            Self::Connection | Self::RequestCache => Section::Network,
            Self::Files | Self::Backup | Self::WebDav | Self::Reset => Section::Data,
        }
    }

    fn heading(self) -> &'static str {
        match self {
            Self::Theme => "主题与动效",
            Self::Typography => "字体与缩放",
            Self::Display => "布局与预览",
            Self::Navigation => "全局导航",
            Self::Home => "首页",
            Self::Library => "我的",
            Self::PlaybackBehavior => "播放行为",
            Self::PlaybackFullscreen => "全屏",
            Self::PlaybackSpeed => "倍速",
            Self::Subtitles => "字幕策略与样式",
            Self::DanmakuDisplay => "弹幕渲染",
            Self::DanmakuRules => "弹幕屏蔽规则",
            Self::PlaybackQuality => "画质与音质",
            Self::PlaybackOutput => "播放与解码",
            Self::PlaybackNetwork => "网络与缓冲",
            Self::CellularQuality => "蜂窝网络策略",
            Self::Segments => "片头片尾与空降助手",
            Self::Recommendations => "推荐行为",
            Self::FeedFilters => "内容过滤",
            Self::Blacklist => "黑名单",
            Self::Interactions => "视频互动",
            Self::Comments => "评论显示与行为",
            Self::CommentFilters => "评论过滤",
            Self::Dynamics => "动态",
            Self::Window => "窗口与托盘",
            Self::Shortcuts => "快捷键",
            Self::Links => "链接与文件关联",
            Self::Maintenance => "更新与诊断",
            Self::Connection => "网络连接",
            Self::RequestCache => "内存缓存",
            Self::Files => "本地存储",
            Self::Backup => "导入与导出",
            Self::WebDav => "远程备份",
            Self::Reset => "重置",
        }
    }

    fn timing(self) -> Option<&'static str> {
        match self {
            Self::PlaybackQuality
            | Self::PlaybackOutput
            | Self::PlaybackNetwork
            | Self::CellularQuality => Some("修改后下次播放生效"),
            Self::Connection => Some(RESTART),
            Self::Window => Some(if cfg!(target_os = "macos") {
                "托盘图标修改后重启生效"
            } else {
                "系统标题栏与托盘图标修改后重启生效"
            }),
            _ => None,
        }
    }
}

impl MainView {
    pub fn settings_page(
        &self,
        input: &Entity<InputState>,
        sections: &Sections,
        page: &PageState,
        width: f32,
        palette: Palette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let settings = &self.settings;
        let scale = settings.scale();
        let available = content_width(width, scale);
        let sidebar = sections.sidebar_width(available);
        let sidebar_inset = sidebar.map_or(0., |_| INSET);
        let viewport_width = width / scale - sidebar.unwrap_or_default() - sidebar_inset;
        let column_width = viewport_width.clamp(0., READING_WIDTH);
        let usable_width = (column_width - 2. * READING_PADDING).max(0.);
        let row_width = (usable_width - 2. * CARD_PADDING).max(0.);
        let reading_column = || {
            div()
                .w_full()
                .max_w(px(READING_WIDTH * scale))
                .mx_auto()
                .px(px(READING_PADDING * scale))
        };
        let query = input.read(cx).value().trim().to_lowercase();
        let filtering = !query.is_empty();
        let selected = sections.selected();
        let show_accounts = if filtering {
            [Section::Accounts.label(), "已保存账号", "账号用途"]
                .into_iter()
                .chain(Purpose::ALL.map(Purpose::label))
                .any(|label| label.contains(&query))
        } else {
            selected == Section::Accounts
        };
        let show_messages = if filtering {
            [
                Section::Messages.label(),
                "消息入口的未读标记",
                "收到的赞",
                "系统通知",
                "账号消息设置",
                "消息屏蔽词",
            ]
            .into_iter()
            .any(|label| label.contains(&query))
        } else {
            selected == Section::Messages
        };
        let mine_start = settings.mine_start();
        let muted = cx.theme().foreground.alpha(0.55);
        let matches = |card: Card, title: &str| {
            if filtering {
                title.to_lowercase().contains(&query)
                    || card.heading().to_lowercase().contains(&query)
            } else {
                card.section() == selected
            }
        };
        let row = |card: Card,
                   title: &'static str,
                   description: Option<AnyElement>,
                   controls: AnyElement,
                   group: bool| {
            matches(card, title).then(|| {
                let stacked = group || (card != Card::Segments && row_width < 360.);
                let row = div()
                    .id(title)
                    .flex()
                    .min_h(px(52. * scale))
                    .gap(px(12. * scale))
                    .py(px(10. * scale))
                    .when(stacked, |row| row.flex_col())
                    .when(!stacked, |row| row.items_center().justify_between())
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .text_size(px(14. * scale))
                                    .line_height(px(22. * scale))
                                    .child(title),
                            )
                            .children(description.map(|description| {
                                div()
                                    .text_size(px(12. * scale))
                                    .line_height(px(18. * scale))
                                    .text_color(muted)
                                    .child(description)
                            })),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .when(!stacked, |control| {
                                control.flex_none().max_w(px(row_width * 0.68 * scale))
                            })
                            .when(!group, |control| control.flex().justify_end())
                            .child(controls),
                    );
                (card, row)
            })
        };
        let describe = |text: &str| (!text.is_empty()).then(|| text.to_owned().into_any_element());
        let group = |card, title, description, controls| {
            row(card, title, describe(description), controls, true)
        };
        let custom_row =
            |card, title, description, controls| row(card, title, description, controls, false);
        let row = |card, title, description, controls| {
            custom_row(card, title, describe(description), controls)
        };
        let fonts = cx.global::<InterfaceFonts>();
        let system_font = format!("默认 · {}", fonts.default);
        let selected_font = fonts.selected(settings).map(str::to_owned);
        let shown_font = selected_font.clone().unwrap_or_else(|| system_font.clone());
        let focus_ring = cx.theme().ring;
        let options = [
            group(
                Card::Theme,
                "界面主题",
                "",
                Tabs::new("appearance-theme")
                    .grid()
                    .grid_cols(if column_width > 700. { 3 } else { 2 })
                    .gap(px(8. * scale))
                    .aria_label("界面主题")
                    .children(Appearance::ALL.into_iter().enumerate().map(
                        |(index, (appearance, label))| {
                            let preview = Palette::for_appearance(appearance, window);
                            let selected = appearance == settings.appearance;
                            Tab::new(label)
                                .w_full()
                                .min_w_0()
                                .h(px(88. * scale))
                                .p(px(8. * scale))
                                .rounded(px(8. * scale))
                                .text_size(px(13. * scale))
                                .line_height(px(18. * scale))
                                .border_1()
                                .border_color(rgb(palette.border))
                                .bg(rgb(palette.surface))
                                .selected(selected)
                                .set_position(index + 1, Appearance::ALL.len())
                                .accessibility_label(label)
                                .styles(|styles| {
                                    styles.selected(|tab| {
                                        tab.bg(rgb(palette.selection))
                                            .border_color(rgb(palette.accent))
                                    })
                                })
                                .hover(move |tab| {
                                    tab.bg(rgb(if selected {
                                        palette.selection
                                    } else {
                                        palette.hover
                                    }))
                                })
                                .focus_visible(move |tab| {
                                    tab.shadow(vec![BoxShadow {
                                        color: focus_ring,
                                        offset: point(px(0.), px(0.)),
                                        blur_radius: px(0.),
                                        spread_radius: px(2.),
                                        inset: true,
                                    }])
                                })
                                .child(
                                    div()
                                        .w_full()
                                        .min_w_0()
                                        .flex()
                                        .flex_col()
                                        .gap(px(6. * scale))
                                        .child(
                                            div()
                                                .flex()
                                                .h(px(44. * scale))
                                                .rounded_md()
                                                .overflow_hidden()
                                                .border_1()
                                                .border_color(rgb(preview.border))
                                                .bg(rgb(preview.background))
                                                .child(
                                                    div()
                                                        .w(px(24. * scale))
                                                        .flex_none()
                                                        .border_r_1()
                                                        .border_color(rgb(preview.border))
                                                        .bg(rgb(preview.chrome)),
                                                )
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .flex()
                                                        .flex_col()
                                                        .justify_center()
                                                        .gap_1()
                                                        .px_2()
                                                        .child(
                                                            div()
                                                                .w(relative(0.33))
                                                                .h_1()
                                                                .rounded_sm()
                                                                .bg(rgb(preview.accent)),
                                                        )
                                                        .child(
                                                            div()
                                                                .w(relative(0.75))
                                                                .h_2()
                                                                .rounded_sm()
                                                                .bg(rgb(preview.popover)),
                                                        ),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .justify_between()
                                                .child(div().truncate().child(label))
                                                .when(selected, |label| {
                                                    label.child(
                                                        Icon::new(IconName::Check)
                                                            .size(px(14. * scale)),
                                                    )
                                                }),
                                        ),
                                )
                                .on_click(cx.listener(move |view, _, window, cx| {
                                    view.edit_settings(window, cx, |settings| {
                                        settings.appearance = appearance
                                    })
                                }))
                        },
                    ))
                    .into_any_element(),
            ),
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
                describe("点击百分比恢复默认"),
                self.scale_controls(palette, window, cx).into_any_element(),
            ),
            custom_row(
                Card::Typography,
                "界面字体",
                Some(
                    div()
                        .font_family(fonts.resolve(settings).to_owned())
                        .child("哔哩哔哩 · Aa 123")
                        .into_any_element(),
                ),
                dropdown(
                    "interface-font",
                    "界面字体",
                    std::iter::once((None, system_font)).chain(
                        fonts
                            .installed
                            .iter()
                            .map(|family| (Some(family.clone()), family.clone())),
                    ),
                    (selected_font, shown_font),
                    |view, font, window, cx| {
                        view.edit_settings(window, cx, |settings| settings.font_family = font);
                    },
                    cx,
                )
                .searchable()
                .into_any_element(),
            ),
            custom_row(
                Card::Typography,
                "自定义字体",
                Some(self.font_file_description(palette, cx).into_any_element()),
                self.font_file_controls(palette, window, cx)
                    .into_any_element(),
            ),
            row(
                Card::Display,
                "横向布局",
                "",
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
                "",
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
                "其他列表卡片宽度",
                "",
                Self::stepper(
                    "list-width",
                    "其他列表卡片宽度",
                    |settings| &mut settings.list_card_width,
                    settings.list_card_width,
                    (160, 520, 20),
                    " px",
                    cx,
                )
                .into_any_element(),
            ),
            row(
                Card::Display,
                "Live Photo 预览",
                "",
                segmented(
                    "live-photo",
                    crate::preferences::LivePhotoPreview::ALL,
                    settings.live_photo,
                    |view, preview, window, cx| {
                        view.edit_settings(window, cx, |settings| settings.live_photo = preview)
                    },
                    cx,
                )
                .into_any_element(),
            ),
            row(
                Card::Navigation,
                "导航布局",
                "",
                segmented(
                    "navigation-layout",
                    [
                        (NavigationLayout::Sidebar, "左侧栏"),
                        (NavigationLayout::Bottom, "底部导航"),
                    ],
                    settings.navigation.layout,
                    |view, layout, window, cx| {
                        view.edit_settings(window, cx, |settings| {
                            settings.navigation.layout = layout
                        })
                    },
                    cx,
                )
                .into_any_element(),
            ),
            row(
                Card::Navigation,
                "默认启动页",
                RESTART,
                dropdown(
                    "startup-page",
                    "默认启动页",
                    Destination::ALL.map(|value| (value, value.label())),
                    (
                        settings.navigation.startup,
                        settings.navigation.startup.label(),
                    ),
                    |view, destination, window, cx| {
                        view.edit_settings(window, cx, |settings| {
                            settings.navigation.startup = destination
                        })
                    },
                    cx,
                )
                .into_any_element(),
            ),
            row(
                Card::Library,
                "「我的」默认页",
                "",
                dropdown(
                    "mine-start-page",
                    "「我的」默认页",
                    settings.mine_tabs().map(|tab| (tab, tab.label())),
                    (mine_start, mine_start.label()),
                    |view, tab, window, cx| {
                        view.edit_settings(window, cx, |settings| {
                            settings.navigation.mine_start = tab
                        })
                    },
                    cx,
                )
                .into_any_element(),
            ),
            group(
                Card::Navigation,
                "全局导航入口显隐与排序",
                "",
                self.order_editor(
                    &settings.navigation.destinations,
                    |settings| &mut settings.navigation.destinations,
                    Destination::label,
                    |entry| entry.item == Destination::Settings,
                    PlacementGroup::navigation(&settings.navigation),
                    "destination",
                    cx,
                )
                .child(choices([Button::new("reset-navigation")
                    .secondary()
                    .outline()
                    .label("恢复默认导航")
                    .on_click(cx.listener(|view, _, window, cx| {
                        view.edit_settings(window, cx, |settings| {
                            settings.navigation.destinations =
                                NavigationPrefs::default().destinations
                        })
                    }))]))
                .into_any_element(),
            ),
            row(
                Card::Home,
                "首页刷新按钮",
                "",
                self.settings_toggle(
                    "home-refresh",
                    "首页刷新按钮",
                    settings.home_refresh,
                    |settings| &mut settings.home_refresh,
                    cx,
                )
                .into_any_element(),
            ),
            row(
                Card::Home,
                "首页滚动时隐藏刷新",
                "",
                self.settings_toggle(
                    "hide-top",
                    "首页滚动时隐藏刷新",
                    settings.hide_top_on_scroll,
                    |settings| &mut settings.hide_top_on_scroll,
                    cx,
                )
                .into_any_element(),
            ),
            row(
                Card::Home,
                "首页滚动时收起底栏",
                "",
                self.settings_toggle(
                    "hide-bottom",
                    "首页滚动时收起底栏",
                    settings.hide_bottom_on_scroll,
                    |settings| &mut settings.hide_bottom_on_scroll,
                    cx,
                )
                .into_any_element(),
            ),
            group(
                Card::Home,
                "首页标签页显隐与排序",
                "",
                self.order_editor(
                    &settings.navigation.home_views,
                    |settings| &mut settings.navigation.home_views,
                    HomeTab::label,
                    |entry| {
                        entry.visible
                            && settings
                                .navigation
                                .home_views
                                .iter()
                                .filter(|entry| entry.visible)
                                .count()
                                == 1
                    },
                    PlacementGroup::all(settings.navigation.home_views.len()),
                    "home-tab",
                    cx,
                )
                .child(choices([Button::new("reset-home-tabs")
                    .secondary()
                    .outline()
                    .label("恢复默认标签")
                    .on_click(cx.listener(|view, _, window, cx| {
                        view.edit_settings(window, cx, |settings| {
                            settings.navigation.home_views = NavigationPrefs::default().home_views
                        })
                    }))]))
                .into_any_element(),
            ),
            row(
                Card::Recommendations,
                "首页推荐来源",
                "扫码登录的推荐账号默认使用桌面端 / PC",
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
                Card::Recommendations,
                "显示「上次看到这里」",
                "开启「刷新时保留已加载的推荐」后可设置",
                self.settings_toggle(
                    "show-feed-marker",
                    "显示「上次看到这里」",
                    settings.feed.show_marker,
                    |settings| &mut settings.feed.show_marker,
                    cx,
                )
                .disabled(!settings.feed.keep_on_refresh)
                .into_any_element(),
            ),
            row(
                Card::FeedFilters,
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
                Card::FeedFilters,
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
            group(
                Card::FeedFilters,
                "推荐与热门过滤",
                "",
                self.feed_filter_controls(row_width, palette, cx)
                    .into_any_element(),
            ),
            row(
                Card::Blacklist,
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
                "动态和评论表情提示",
                "",
                self.settings_toggle(
                    "comment-emote-hints",
                    "动态和评论表情提示",
                    settings.comments.emote_hints,
                    |settings| &mut settings.comments.emote_hints,
                    cx,
                )
                .into_any_element(),
            ),
            row(
                Card::Comments,
                "评论图片底部显示来源",
                "",
                self.settings_toggle(
                    "comment-export-footer",
                    "评论图片底部显示来源",
                    settings.comments.export_footer,
                    |settings| &mut settings.comments.export_footer,
                    cx,
                )
                .into_any_element(),
            ),
            row(
                Card::Comments,
                "发评后检查评论可见性",
                "发送后以游客身份查询评论",
                self.settings_toggle(
                    "comment-visibility-check",
                    "发评后检查评论可见性",
                    settings.comments.check_after_send,
                    |settings| &mut settings.comments.check_after_send,
                    cx,
                )
                .into_any_element(),
            ),
            row(
                Card::Comments,
                "记录已发送评论",
                "",
                self.settings_toggle(
                    "record-sent-comments",
                    "记录已发送评论",
                    settings.comments.record_sent,
                    |settings| &mut settings.comments.record_sent,
                    cx,
                )
                .into_any_element(),
            ),
            row(
                Card::CommentFilters,
                "评论关键词过滤",
                "隐藏包含任一关键词的评论",
                self.keyword_control(
                    &self.comment_keywords,
                    "comment-keywords",
                    |settings| &mut settings.comments.keywords,
                    cx,
                )
                .into_any_element(),
            ),
            row(
                Card::CommentFilters,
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
                Card::CommentFilters,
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
                Card::CommentFilters,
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
                Card::CommentFilters,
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
            row(
                Card::Dynamics,
                "动态图片底部显示来源",
                "",
                self.settings_toggle(
                    "dynamic-export-footer",
                    "动态图片底部显示来源",
                    settings.dynamics.export_footer,
                    |settings| &mut settings.dynamics.export_footer,
                    cx,
                )
                .into_any_element(),
            ),
            row(
                Card::Dynamics,
                "发布和转发后检查动态可见性",
                "以游客身份查询公开动态",
                self.settings_toggle(
                    "dynamic-visibility-check",
                    "发布和转发后检查动态可见性",
                    settings.dynamics.check_after_publish,
                    |settings| &mut settings.dynamics.check_after_publish,
                    cx,
                )
                .into_any_element(),
            ),
            row(
                Card::Dynamics,
                "动态关键词过滤",
                "隐藏标题、正文或转发原文包含任一关键词的动态",
                self.keyword_control(
                    &self.dynamic_keywords,
                    "dynamic-keywords",
                    |settings| &mut settings.dynamics.keywords,
                    cx,
                )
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
                Card::Window,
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
            row(
                Card::Window,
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
                Card::Window,
                "退出时最小化",
                "启用托盘图标后，关闭窗口时隐藏到托盘",
                self.settings_toggle(
                    "minimize-on-close",
                    "退出时最小化",
                    settings.window.minimize_on_close,
                    |settings| &mut settings.window.minimize_on_close,
                    cx,
                )
                .disabled(!settings.window.tray)
                .into_any_element(),
            ),
            row(
                Card::Shortcuts,
                "应用与播放器按键",
                "",
                self.shortcut_actions(cx).into_any_element(),
            ),
            #[cfg(any(target_os = "linux", target_os = "macos"))]
            row(
                Card::Links,
                "链接打开方式",
                "",
                segmented(
                    "browser-mode",
                    crate::webview::BrowserMode::OPTIONS,
                    settings.browser,
                    |view, mode, window, cx| {
                        view.edit_settings(window, cx, |settings| settings.browser = mode)
                    },
                    cx,
                )
                .into_any_element(),
            ),
            #[cfg(any(target_os = "linux", windows))]
            row(
                Card::Links,
                "添加到系统打开方式",
                "在系统菜单中用 GiliGili 打开常用视频文件",
                self.video_association_control(palette, cx)
                    .into_any_element(),
            ),
            row(
                Card::Links,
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
                    .on_click(|_, window, cx| crate::desktop::register_link_protocol(window, cx))
                    .into_any_element(),
            ),
            group(
                Card::Maintenance,
                "检查更新",
                "",
                self.update_controls(cx).into_any_element(),
            ),
            group(
                Card::Maintenance,
                "错误日志",
                "",
                self.log_controls(cx).into_any_element(),
            ),
            row(
                Card::Connection,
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
            row(
                Card::Connection,
                "验证 TLS 证书",
                "",
                self.settings_toggle(
                    "network-verify-cert",
                    "验证 TLS 证书",
                    settings.network.verify_certificates,
                    |settings| &mut settings.network.verify_certificates,
                    cx,
                )
                .into_any_element(),
            ),
            group(
                Card::Connection,
                "代理与连接重试",
                "",
                self.network_controls(row_width, cx).into_any_element(),
            ),
            group(
                Card::RequestCache,
                "图片与网络请求缓存",
                "",
                self.request_cache_controls(cx).into_any_element(),
            ),
            group(
                Card::Files,
                "缓存路径",
                "",
                self.cache_path_controls(palette, cx).into_any_element(),
            ),
            row(
                Card::Backup,
                "ZIP 数据包备份与恢复",
                "数据包含登录凭据，请妥善保管",
                self.archive_controls(cx).into_any_element(),
            ),
            group(
                Card::Backup,
                "设置备份与恢复",
                "恢复后重启可应用全部设置",
                self.json_backup_controls(app_core::backup::Format::Settings, cx)
                    .into_any_element(),
            ),
            group(
                Card::Backup,
                "登录信息备份与恢复",
                "备份含登录凭据，请妥善保管",
                self.json_backup_controls(app_core::backup::Format::Accounts, cx)
                    .into_any_element(),
            ),
            group(
                Card::WebDav,
                "WebDAV 备份与恢复",
                "备份应用设置和视频偏好",
                self.webdav_controls(row_width, cx).into_any_element(),
            ),
            row(
                Card::Reset,
                "重置设置与应用数据",
                "重置全部数据时应用会重启",
                self.reset_controls(cx).into_any_element(),
            ),
        ];
        let library = settings
            .library
            .iter()
            .enumerate()
            .filter_map(|(index, entry)| {
                let label = entry.item.label();
                row(
                    Card::Library,
                    label,
                    "",
                    Switch::new(("library-setting", index))
                        .accessibility_label(label)
                        .checked(entry.visible)
                        .on_change(cx.listener(move |view, &checked, window, cx| {
                            view.edit_settings(window, cx, |settings| {
                                settings.library[index].visible = checked
                            })
                        }))
                        .into_any_element(),
                )
            });
        let playback = if filtering || matches!(selected, Section::Playback | Section::Subtitles) {
            self.playback_rows(palette, cx)
        } else {
            Vec::new()
        };
        let danmaku = if filtering || selected == Section::Danmaku {
            self.danmaku_rows(palette, cx)
        } else {
            Vec::new()
        };
        let player = playback.into_iter().chain(danmaku).filter_map(
            |(card, title, description, controls)| {
                if card == Card::DanmakuRules || matches!(title, "字幕预览" | "自定义倍速")
                {
                    group(card, title, description, controls)
                } else {
                    row(card, title, description, controls)
                }
            },
        );
        let media =
            self.media_rows(cx)
                .into_iter()
                .filter_map(|(card, title, description, controls)| {
                    row(card, title, description, controls)
                });
        let pgc_segments = row(
            Card::Segments,
            "番剧片头与片尾",
            "",
            self.pgc_segment_settings(cx).into_any_element(),
        );
        let sponsor_block_title = "空降助手 · SponsorBlock";
        let sponsor_block = row(
            Card::Segments,
            sponsor_block_title,
            "",
            self.sponsor_block_switch(cx).into_any_element(),
        );
        let mut cards: Vec<(Card, Vec<_>)> = Vec::new();
        for (card, row) in options
            .into_iter()
            .flatten()
            .chain(library)
            .chain(player)
            .chain(media)
            .chain(pgc_segments)
            .chain(sponsor_block)
        {
            if let Some((_, rows)) = cards.iter_mut().find(|(group, _)| *group == card) {
                rows.push(row);
            } else {
                cards.push((card, vec![row]));
            }
        }
        let card_background = match cx.theme().mode {
            ThemeMode::Light => white(),
            ThemeMode::Dark => cx.theme().background.blend(white().alpha(0.045)),
        };
        let show_data_notice = cards
            .iter()
            .any(|(card, _)| card.section() == Section::Data || *card == Card::Typography);
        let search = inset_input(input, cx)
            .h(px(34. * scale))
            .prefix(
                Icon::new(IconName::Search)
                    .size(px(14. * scale))
                    .text_color(rgb(palette.muted)),
            )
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
            .gap(px(18. * scale))
            .children(compact_controls)
            .child(ui::scroll_area(
                &page.scroll,
                div().id("settings-options").min_w_0().w_full().child(
                    reading_column()
                        .flex()
                        .flex_col()
                        .gap(px(20. * scale))
                        .pb(px(INSET * scale))
                        .child(
                            div()
                                .text_size(px(26. * scale))
                                .line_height(px(34. * scale))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(if filtering {
                                    "搜索结果"
                                } else {
                                    selected.label()
                                }),
                        )
                        .children(self.settings_error.as_ref().map(|error| {
                            div()
                                .text_sm()
                                .text_color(rgb(palette.danger.ink))
                                .child(error.clone())
                        }))
                        .when(show_data_notice, |content| {
                            content.children(self.data_settings.notice().map(|message| {
                                div().text_sm().text_color(muted).child(message.to_owned())
                            }))
                        })
                        .when(show_accounts, |content| {
                            self.account_view.update(cx, |accounts, cx| {
                                accounts.set_layout(usable_width * scale, palette, cx)
                            });
                            content.child(self.account_view.clone())
                        })
                        .when(show_messages, |content| {
                            self.message_settings
                                .update(cx, |settings, cx| settings.set_palette(palette, cx));
                            content.child(self.message_settings.clone())
                        })
                        .when(
                            cards.is_empty() && !show_accounts && !show_messages,
                            |rows| {
                                rows.child(ui::notice(
                                    palette,
                                    "没有匹配的设置",
                                    Some("试试其他关键词。"),
                                ))
                            },
                        )
                        .children(cards.into_iter().map(|(card, rows)| {
                            let detail = match card {
                                Card::Segments
                                    if settings.segments.enabled
                                        && matches(card, sponsor_block_title) =>
                                {
                                    Some(
                                        self.segment_settings(row_width, palette, cx)
                                            .into_any_element(),
                                    )
                                }
                                Card::Shortcuts => self
                                    .shortcut_settings(palette, cx)
                                    .map(IntoElement::into_any_element),
                                _ => None,
                            };
                            let body = div()
                                .id(("settings-card", card as usize))
                                .bg(card_background)
                                .border_1()
                                .border_color(control_border(cx))
                                .rounded(px(10. * scale))
                                .px(px(CARD_PADDING * scale))
                                .flex()
                                .flex_col()
                                .children(rows.into_iter().enumerate().map(|(index, row)| {
                                    row.when(index != 0, |row| {
                                        row.border_t_1()
                                            .border_color(cx.theme().foreground.alpha(0.05))
                                    })
                                }))
                                .children(
                                    detail.map(|detail| div().pb(px(14. * scale)).child(detail)),
                                );
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(8. * scale))
                                .child(
                                    div()
                                        .flex()
                                        .flex_wrap()
                                        .items_center()
                                        .justify_between()
                                        .gap_x_3()
                                        .px_1()
                                        .child(
                                            div()
                                                .text_sm()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .child(card.heading()),
                                        )
                                        .children(card.timing().map(|timing| {
                                            div().text_xs().text_color(muted).child(timing)
                                        })),
                                )
                                .child(body)
                        })),
                ),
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
                layout.child(sections.sidebar(width, search, palette, scale, cx).child(
                    horizontal_split_handle(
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
                    ),
                ))
            })
            .child(content)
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
                dropdown(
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

    fn keyword_control(
        &self,
        input: &Entity<InputState>,
        id: &'static str,
        keywords: fn(&mut Settings) -> &mut Vec<String>,
        cx: &Context<Self>,
    ) -> Div {
        let field = input.clone();
        div()
            .flex()
            .flex_wrap()
            .justify_end()
            .items_center()
            .gap_2()
            .child(
                inset_input(input, cx)
                    .w(rems(16.))
                    .max_w_full()
                    .accessibility_id(id),
            )
            .child(
                Button::new(format!("save-{id}"))
                    .secondary()
                    .outline()
                    .label("保存")
                    .on_click(cx.listener(move |view, _, window, cx| {
                        let words = parse_keywords(&field.read(cx).value());
                        view.edit_settings(window, cx, |settings| *keywords(settings) = words);
                    })),
            )
    }

    #[cfg(any(target_os = "linux", windows))]
    fn video_association_control(&self, palette: Palette, cx: &Context<Self>) -> Div {
        use crate::desktop::VideoAssociation;

        let (enabled, status, error) = match cx.global::<VideoAssociation>() {
            VideoAssociation::Loading => (false, Some("正在读取…"), None),
            VideoAssociation::Ready(enabled, error) => (*enabled, None, error.as_ref()),
            VideoAssociation::Changing(enabled) => (*enabled, Some("正在更新…"), None),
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
                Switch::new("video-open-with")
                    .accessibility_label("添加到系统打开方式")
                    .checked(enabled)
                    .disabled(status.is_some())
                    .on_change(|_, _, cx| VideoAssociation::toggle(cx)),
            )
            .children(status.map(|status| div().text_sm().child(status)))
            .children(error.map(|error| div().text_color(rgb(palette.muted)).child(error.clone())))
    }

    fn order_editor<T: Copy + 'static>(
        &self,
        entries: &[Placement<T>],
        entries_mut: fn(&mut Settings) -> &mut Vec<Placement<T>>,
        label: fn(T) -> &'static str,
        keep_visible: impl Fn(&Placement<T>) -> bool,
        groups: Vec<PlacementGroup>,
        id: &'static str,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        div()
            .id(id)
            .flex()
            .flex_col()
            .gap_3()
            .children(groups.into_iter().map(|group| {
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .children(group.title.map(|title| {
                        div()
                            .text_sm()
                            .text_color(cx.theme().muted_foreground)
                            .child(title)
                    }))
                    .child(
                        div()
                            .rounded_md()
                            .border_1()
                            .border_color(control_border(cx))
                            .bg(cx.theme().background)
                            .children(group.entries.iter().enumerate().map(
                                |(position, &index)| {
                                    let entry = &entries[index];
                                    let title = label(entry.item);
                                    div()
                                        .id(("placement", index))
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .gap_2()
                                        .px_3()
                                        .py_1()
                                        .when(position > 0, |row| {
                                            row.border_t_1().border_color(control_border(cx))
                                        })
                                        .child(div().text_sm().child(title))
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap_1()
                                                .child(
                                                    Switch::new(("visibility", index))
                                                        .disabled(keep_visible(entry))
                                                        .accessibility_label(format!("显示{title}"))
                                                        .checked(entry.visible)
                                                        .on_change(cx.listener(
                                                            move |view, &checked, window, cx| {
                                                                view.edit_settings(
                                                                    window,
                                                                    cx,
                                                                    |settings| {
                                                                        entries_mut(settings)
                                                                            [index]
                                                                            .visible = checked;
                                                                    },
                                                                );
                                                            },
                                                        )),
                                                )
                                                .when(group.reorder, |controls| {
                                                    controls.children(
                                                        [
                                                            (-1, IconName::ArrowUp, "上移"),
                                                            (1, IconName::ArrowDown, "下移"),
                                                        ]
                                                        .map(|(step, icon, action)| {
                                                            let target = position
                                                                .checked_add_signed(step)
                                                                .and_then(|position| {
                                                                    group.entries.get(position)
                                                                })
                                                                .copied();
                                                            Button::new((action, index))
                                                                .ghost()
                                                                .icon(icon)
                                                                .size(rems(1.75))
                                                                .disabled(target.is_none())
                                                                .tooltip(format!(
                                                                    "{action} {title}"
                                                                ))
                                                                .accessibility_label(format!(
                                                                    "{action} {title}"
                                                                ))
                                                                .on_click(cx.listener(
                                                                    move |view, _, window, cx| {
                                                                        if let Some(target) = target
                                                                        {
                                                                            view.edit_settings(
                                                                                window,
                                                                                cx,
                                                                                |settings| {
                                                                                    entries_mut(
                                                                                        settings,
                                                                                    )
                                                                                    .swap(
                                                                                        index,
                                                                                        target,
                                                                                    );
                                                                                },
                                                                            );
                                                                        }
                                                                    },
                                                                ))
                                                        }),
                                                    )
                                                }),
                                        )
                                },
                            )),
                    )
            }))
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
    div()
        .flex()
        .flex_col()
        .gap_1()
        .w(rems(15.))
        .max_w_full()
        .child(div().text_sm().child(label))
        .child(inset_input(input, cx).accessibility_id(id))
}

fn choices(items: impl IntoIterator<Item = Button>) -> Div {
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .justify_end()
        .gap_2()
        .children(items)
}
