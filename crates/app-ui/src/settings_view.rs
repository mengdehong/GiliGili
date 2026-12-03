mod blacklist;
mod controls;
mod data;
mod feed;
mod maintenance;
mod media;
mod sections;
mod segments;
mod shortcuts;

pub(crate) use blacklist::BlacklistSettings;
pub(crate) use data::{DataRestored, DataSettings};
pub(crate) use feed::FeedSettings;
pub(crate) use maintenance::MaintenanceSettings;
use sections::Section;
pub(crate) use sections::Sections;
pub(crate) use segments::SegmentSettings;
pub(crate) use shortcuts::ShortcutEditor;

use std::num::NonZeroU64;

use app_core::favorites::Folder;
use gpui_kit::{
    AnyElement, Context, Div, Entity, FontWeight, Stateful, Window,
    assets::IconName,
    base::input::InputState,
    component::{
        Disableable,
        button::{Button, ButtonVariants},
        input::Input,
        switch::Switch,
    },
    div,
    prelude::*,
    px, rems, rgb,
};

use controls::{dropdown, segmented};

use crate::{
    MainView, PageContent, PageState, account_view,
    detail::VideoIdentity,
    navigation::{
        Destination, HomeTab,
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
const IMMEDIATE: &str = "立即生效";

pub(super) type FavoritePicker = Read<(NonZeroU64, Vec<Folder>)>;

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
        let reading_width = sidebar
            .map_or(available, |width| available - width - INSET)
            .min(720.);
        let query = input.read(cx).value().trim().to_lowercase();
        let filtering = !query.is_empty();
        let selected = sections.selected();
        let matches = |section, title: &str| {
            if filtering {
                title.to_lowercase().contains(&query)
            } else {
                section == selected
            }
        };
        let row = |section,
                   title: &'static str,
                   timing: &'static str,
                   controls: AnyElement,
                   stacked: bool| {
            matches(section, title).then(|| {
                let stacked = stacked || reading_width < 520.;
                div()
                    .flex()
                    .min_h(px(48. * scale))
                    .gap(px(12. * scale))
                    .py(px(8. * scale))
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
                            .when(timing != IMMEDIATE, |label| {
                                label.child(
                                    div()
                                        .text_size(px(12. * scale))
                                        .line_height(px(18. * scale))
                                        .text_color(rgb(palette.muted))
                                        .child(timing),
                                )
                            }),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .when(!stacked, |control| {
                                control.flex_none().max_w(px(reading_width * 0.68 * scale))
                            })
                            .child(controls),
                    )
            })
        };
        let group = |section, title, timing, controls| row(section, title, timing, controls, true);
        let row = |section, title, timing, controls| row(section, title, timing, controls, false);
        let options = [
            row(
                Section::Appearance,
                "界面主题",
                IMMEDIATE,
                segmented(
                    "appearance-theme",
                    Appearance::ALL,
                    settings.appearance,
                    |view, theme, window, cx| {
                        view.edit_settings(window, cx, |settings| settings.appearance = theme)
                    },
                    cx,
                )
                .into_any_element(),
            ),
            row(
                Section::Appearance,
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
            row(
                Section::Community,
                "账号与用途",
                "管理登录、推荐、取流和观看记录使用的身份",
                Button::new("open-settings-accounts")
                    .label("管理账号")
                    .icon(IconName::CircleUser)
                    .secondary()
                    .outline()
                    .on_click(cx.listener(|view, _, _, cx| {
                        account_view::open_or_focus(&mut view.account_window, cx)
                    }))
                    .into_any_element(),
            ),
            group(
                Section::Desktop,
                "快捷键",
                IMMEDIATE,
                self.shortcut_settings(palette, cx).into_any_element(),
            ),
            #[cfg(any(target_os = "linux", target_os = "macos"))]
            row(
                Section::Desktop,
                "链接打开方式",
                IMMEDIATE,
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
                Section::Desktop,
                "添加到系统打开方式",
                "在系统菜单中用 GiliGili 打开常用视频文件",
                self.video_association_control(palette, cx)
                    .into_any_element(),
            ),
            row(
                Section::Desktop,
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
                Section::Playback,
                "空降助手 · SponsorBlock",
                IMMEDIATE,
                self.segment_settings(palette, cx).into_any_element(),
            ),
            group(
                Section::Playback,
                "番剧片头与片尾",
                IMMEDIATE,
                self.pgc_segment_settings(cx).into_any_element(),
            ),
            row(
                Section::Data,
                "缓存路径",
                IMMEDIATE,
                self.cache_path_controls(palette, cx).into_any_element(),
            ),
            row(
                Section::Data,
                "设置备份与恢复",
                "恢复后重启可应用全部设置",
                self.json_backup_controls(app_core::backup::Format::Settings, cx)
                    .into_any_element(),
            ),
            row(
                Section::Data,
                "登录信息备份与恢复",
                "备份含登录凭据，请妥善保管",
                self.json_backup_controls(app_core::backup::Format::Accounts, cx)
                    .into_any_element(),
            ),
            row(
                Section::Data,
                "ZIP 数据包备份与恢复",
                "数据包含登录凭据，请妥善保管",
                self.archive_controls(cx).into_any_element(),
            ),
            group(
                Section::Data,
                "WebDAV 备份与恢复",
                "备份应用设置和视频偏好",
                self.webdav_controls(cx).into_any_element(),
            ),
            row(
                Section::Network,
                "图片与网络请求缓存",
                IMMEDIATE,
                self.request_cache_controls(cx).into_any_element(),
            ),
            group(
                Section::Network,
                "网络连接 · 代理、HTTP/2 与证书",
                RESTART,
                self.network_controls(cx).into_any_element(),
            ),
            row(
                Section::Desktop,
                "检查更新",
                IMMEDIATE,
                self.update_controls(cx).into_any_element(),
            ),
            row(
                Section::Desktop,
                "错误日志",
                IMMEDIATE,
                self.log_controls(cx).into_any_element(),
            ),
            row(
                Section::Appearance,
                "自定义字体文件",
                RESTART,
                self.font_file_controls(cx).into_any_element(),
            ),
            group(
                Section::Data,
                "重置设置与应用数据",
                "重置全部数据时应用会重启",
                self.reset_controls(cx).into_any_element(),
            ),
            row(
                Section::Community,
                "快速收藏与默认收藏夹",
                IMMEDIATE,
                self.video_favorite_settings(palette, cx).into_any_element(),
            ),
            row(
                Section::Community,
                "启用 AI 总结",
                IMMEDIATE,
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
                Section::Appearance,
                "Live Photo 预览",
                IMMEDIATE,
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
                Section::Navigation,
                "导航布局",
                IMMEDIATE,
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
                Section::Navigation,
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
            group(
                Section::Navigation,
                "全局导航入口显隐与排序",
                if settings.navigation.layout == NavigationLayout::Sidebar {
                    "下次启动生效 · 侧栏分组排序，搜索位于顶栏，头像位于底部"
                } else {
                    RESTART
                },
                self.order_editor(
                    &settings.navigation.destinations,
                    |settings| &mut settings.navigation.destinations,
                    Destination::label,
                    |entry| entry.item == Destination::Settings,
                    "destination",
                    cx,
                )
                .child(
                    Button::new("reset-navigation")
                        .secondary()
                        .outline()
                        .label("恢复默认导航")
                        .on_click(cx.listener(|view, _, window, cx| {
                            view.edit_settings(window, cx, |settings| {
                                settings.navigation.destinations =
                                    NavigationPrefs::default().destinations
                            })
                        })),
                )
                .into_any_element(),
            ),
            group(
                Section::Navigation,
                "首页标签页显隐与排序",
                RESTART,
                self.order_editor(
                    &settings.navigation.home_tabs,
                    |settings| &mut settings.navigation.home_tabs,
                    HomeTab::label,
                    |entry| {
                        entry.visible
                            && settings
                                .navigation
                                .home_tabs
                                .iter()
                                .filter(|entry| entry.visible)
                                .count()
                                == 1
                    },
                    "home-tab",
                    cx,
                )
                .child(
                    Button::new("reset-home-tabs")
                        .secondary()
                        .outline()
                        .label("恢复默认标签")
                        .on_click(cx.listener(|view, _, window, cx| {
                            view.edit_settings(window, cx, |settings| {
                                settings.navigation.home_tabs = NavigationPrefs::default().home_tabs
                            })
                        })),
                )
                .into_any_element(),
            ),
            group(
                Section::Navigation,
                "我的页面功能卡片",
                IMMEDIATE,
                div()
                    .flex()
                    .flex_wrap()
                    .gap_3()
                    .children(settings.library.iter().enumerate().map(|(index, entry)| {
                        Switch::new(("library-setting", index))
                            .label(entry.item.label())
                            .checked(entry.visible)
                            .on_change(cx.listener(move |view, &checked, window, cx| {
                                view.edit_settings(window, cx, |settings| {
                                    settings.library[index].visible = checked;
                                })
                            }))
                    }))
                    .into_any_element(),
            ),
            row(
                Section::Appearance,
                "界面缩放",
                IMMEDIATE,
                Self::stepper(
                    "scale",
                    "界面缩放",
                    |settings| &mut settings.scale,
                    settings.scale,
                    (50, 200, 10),
                    "%",
                    cx,
                )
                .into_any_element(),
            ),
            row(
                Section::Appearance,
                "横向布局",
                IMMEDIATE,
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
                Section::Appearance,
                "首页卡片宽度",
                IMMEDIATE,
                Self::stepper(
                    "home-width",
                    "首页卡片宽度",
                    |settings| &mut settings.home_card_width,
                    settings.home_card_width,
                    (160, 520, 20),
                    " px",
                    cx,
                )
                .into_any_element(),
            ),
            row(
                Section::Appearance,
                "其他列表卡片宽度",
                IMMEDIATE,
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
                Section::Navigation,
                "首页刷新按钮",
                IMMEDIATE,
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
                Section::Feed,
                "首页推荐来源",
                IMMEDIATE,
                segmented(
                    "settings-recommendation-source",
                    app_core::feed::Source::ALL.map(|value| (value, value.label())),
                    settings.feed.source,
                    |view, source, window, cx| {
                        view.choose_recommendation_source(source, window, cx)
                    },
                    cx,
                )
                .into_any_element(),
            ),
            row(
                Section::Feed,
                "刷新时保留已加载的推荐",
                IMMEDIATE,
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
                Section::Feed,
                "显示「上次看到这里」",
                "刷新时保留推荐内容后生效",
                self.settings_toggle(
                    "show-feed-marker",
                    "显示「上次看到这里」",
                    settings.feed.show_marker,
                    |settings| &mut settings.feed.show_marker,
                    cx,
                )
                .into_any_element(),
            ),
            group(
                Section::Feed,
                "推荐与热门过滤",
                IMMEDIATE,
                self.feed_filter_controls(palette, cx).into_any_element(),
            ),
            group(
                Section::Feed,
                "黑名单管理",
                "查看本地和主账号的平台黑名单",
                self.blacklist_controls(palette, cx).into_any_element(),
            ),
            row(
                Section::Navigation,
                "首页滚动时隐藏搜索与刷新",
                IMMEDIATE,
                self.settings_toggle(
                    "hide-top",
                    "首页滚动时隐藏搜索与刷新",
                    settings.hide_top_on_scroll,
                    |settings| &mut settings.hide_top_on_scroll,
                    cx,
                )
                .into_any_element(),
            ),
            row(
                Section::Navigation,
                "首页滚动时收起底栏",
                IMMEDIATE,
                self.settings_toggle(
                    "hide-bottom",
                    "首页滚动时收起底栏",
                    settings.hide_bottom_on_scroll,
                    |settings| &mut settings.hide_bottom_on_scroll,
                    cx,
                )
                .into_any_element(),
            ),
            #[cfg(not(target_os = "macos"))]
            row(
                Section::Desktop,
                "系统标题栏",
                RESTART,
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
                Section::Desktop,
                "托盘图标",
                RESTART,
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
                Section::Desktop,
                "退出时最小化",
                "立即生效，托盘已启用时关闭窗口会隐藏到托盘",
                self.settings_toggle(
                    "minimize-on-close",
                    "退出时最小化",
                    settings.window.minimize_on_close,
                    |settings| &mut settings.window.minimize_on_close,
                    cx,
                )
                .into_any_element(),
            ),
            row(
                Section::Community,
                "显示视频评论区",
                IMMEDIATE,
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
                Section::Community,
                "显示番剧评论区",
                IMMEDIATE,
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
                Section::Community,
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
                Section::Community,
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
                Section::Community,
                "动态和评论表情提示",
                IMMEDIATE,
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
                Section::Community,
                "动态图片底部显示来源",
                IMMEDIATE,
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
                Section::Community,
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
                Section::Community,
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
                Section::Community,
                "屏蔽带货动态",
                IMMEDIATE,
                self.settings_toggle(
                    "hide-commercial-dynamics",
                    "屏蔽带货动态",
                    settings.dynamics.hide_commercial,
                    |settings| &mut settings.dynamics.hide_commercial,
                    cx,
                )
                .into_any_element(),
            ),
            row(
                Section::Community,
                "评论图片底部显示来源",
                IMMEDIATE,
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
                Section::Community,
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
                Section::Community,
                "记录已发送评论",
                IMMEDIATE,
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
                Section::Community,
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
                Section::Community,
                "屏蔽带货评论",
                IMMEDIATE,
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
                Section::Community,
                "屏蔽复制视频简介的评论",
                IMMEDIATE,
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
                Section::Community,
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
                Section::Community,
                "屏蔽只包含 @ 用户的评论",
                IMMEDIATE,
                self.settings_toggle(
                    "hide-mention-only-comments",
                    "屏蔽只包含 @ 用户的评论",
                    settings.comments.hide_mentions_only,
                    |settings| &mut settings.comments.hide_mentions_only,
                    cx,
                )
                .into_any_element(),
            ),
        ];
        let window_audio = row(
            Section::Playback,
            "多窗口音频",
            IMMEDIATE,
            self.window_audio_controls(cx).into_any_element(),
        );
        let media = self
            .media_rows(cx)
            .into_iter()
            .filter_map(|(title, controls)| {
                group(Section::Playback, title, "下次播放生效", controls)
            })
            .collect::<Vec<_>>();
        let rows: Vec<_> = options
            .into_iter()
            .flatten()
            .chain(window_audio)
            .chain(media)
            .collect();
        let len = rows.len();
        let scroll = &page.scroll;
        let content = div()
            .w_full()
            .max_w(px(720. * scale))
            .mx_auto()
            .min_w_0()
            .min_h_0()
            .flex()
            .flex_1()
            .flex_col()
            .gap(px(16. * scale))
            .child(
                ui::input(input, palette)
                    .h(px(34. * scale))
                    .cleanable(true)
                    .accessibility_id("settings-search"),
            )
            .when(sidebar.is_none(), |content| {
                content.child(
                    div()
                        .h(px(32. * scale))
                        .flex_none()
                        .child(sections.picker()),
                )
            })
            .child(ui::scroll_area(
                scroll,
                div().id("settings-options").min_w_0().child(
                    div()
                        .pr(px(12. * scale))
                        .flex()
                        .flex_col()
                        .gap(px(8. * scale))
                        .child(
                            div()
                                .text_size(px(16. * scale))
                                .line_height(px(24. * scale))
                                .font_weight(FontWeight::MEDIUM)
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
                        .children(self.data_settings.notice().map(|message| {
                            div()
                                .text_sm()
                                .text_color(rgb(palette.muted))
                                .child(message.to_owned())
                        }))
                        .when(len == 0, |rows| {
                            rows.child(ui::notice(
                                palette,
                                "没有匹配的设置",
                                Some("试试其他关键词。"),
                            ))
                        })
                        .children(rows.into_iter().enumerate().map(|(index, row)| {
                            row.when(index + 1 < len, |row| {
                                row.border_b_1().border_color(rgb(palette.border))
                            })
                        })),
                ),
            ));
        div()
            .id("settings")
            .min_w_0()
            .min_h_0()
            .flex_1()
            .flex()
            .px(px(INSET * scale))
            .py(px(INSET * scale))
            .gap(px(INSET * scale))
            .when_some(sidebar, |layout, width| {
                layout.child(sections.sidebar(width, palette, scale, cx).child(
                    horizontal_split_handle(
                        "settings-split",
                        px(width * scale),
                        HandleEdge::Trailing,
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
        let content = div().flex().flex_col().gap_2().child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_2()
                .child(
                    self.settings_toggle(
                        "quick-video-favorite",
                        "快速收藏",
                        self.settings.video.quick_favorite,
                        |settings| &mut settings.video.quick_favorite,
                        cx,
                    )
                    .label("快速收藏"),
                )
                .child(
                    Button::new("load-video-favorite-default")
                        .secondary()
                        .outline()
                        .label("选择默认收藏夹")
                        .disabled(matches!(picker, Read::Loading { .. }))
                        .on_click(
                            cx.listener(|view, _, _, cx| view.load_video_favorite_choices(cx)),
                        ),
                ),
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
                    "default-video-folder",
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
            .items_center()
            .gap_2()
            .child(Input::new(input).w(rems(16.)).accessibility_id(id))
            .child(
                Button::new(format!("save-{id}"))
                    .primary()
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
        id: &'static str,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        div()
            .id(id)
            .flex()
            .flex_col()
            .gap_2()
            .children(entries.iter().enumerate().map(|(index, entry)| {
                let title = label(entry.item);
                let required = keep_visible(entry);
                let change_visibility = Switch::new(("visibility", index))
                    .disabled(required)
                    .accessibility_label(format!("显示{title}"))
                    .checked(entry.visible)
                    .on_change(cx.listener(move |view, &checked, window, cx| {
                        view.edit_settings(window, cx, |settings| {
                            entries_mut(settings)[index].visible = checked;
                        });
                    }));
                div()
                    .id(("placement", index))
                    .flex()
                    .items_center()
                    .justify_between()
                    .flex_wrap()
                    .gap_2()
                    .child(div().text_sm().child(title))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(change_visibility)
                            .children(
                                [
                                    (-1isize, IconName::ArrowUp, "上移"),
                                    (1, IconName::ArrowDown, "下移"),
                                ]
                                .map(|(step, icon, action)| {
                                    let target = index
                                        .checked_add_signed(step)
                                        .filter(|&target| target < entries.len());
                                    Button::new((action, index))
                                        .ghost()
                                        .icon(icon)
                                        .disabled(target.is_none())
                                        .tooltip(format!("{action} {title}"))
                                        .accessibility_label(format!("{action} {title}"))
                                        .on_click(cx.listener(move |view, _, window, cx| {
                                            if let Some(target) = target {
                                                view.edit_settings(window, cx, |settings| {
                                                    entries_mut(settings).swap(index, target)
                                                });
                                            }
                                        }))
                                }),
                            ),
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

fn input_field(label: &'static str, id: &'static str, input: &Entity<InputState>) -> Div {
    div()
        .flex()
        .flex_col()
        .gap_1()
        .w(rems(15.))
        .max_w_full()
        .child(div().text_sm().child(label))
        .child(Input::new(input).accessibility_id(id))
}

fn choices(items: impl IntoIterator<Item = Button>) -> Div {
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_2()
        .children(items)
}
