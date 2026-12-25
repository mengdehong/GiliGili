mod appearance;
mod cache_path;
mod cards;
mod cdn;
mod controls;
mod content;
mod danmaku;
mod data;
#[cfg(any(target_os = "linux", windows))]
mod desktop;
mod details;
mod diagnostics;
pub use details::{SettingsBreadcrumb, SettingsDetail};
mod dynamics;
mod feed;
mod host;
mod keywords;
mod maintenance;
mod media;
mod messages;
mod navigation;
mod network_data;
mod playback;
mod privacy;
mod search;
mod segments;
mod shortcuts;
#[cfg(windows)]
mod desktop_shortcut;
mod subtitles;
mod typography;
#[cfg(any(target_os = "linux", target_os = "macos", windows))]
mod uninstall;
mod updates;
mod view;
mod watching;

use std::num::NonZeroU64;

use app_core::{accounts::Purpose, favorites::Folder};
use gpui_kit::{
    Context, Div, Entity, Focusable, FontWeight, Window, base::input::InputState, div, prelude::*, px,
    rgb,
};
use platform::{APP_NAME, REPOSITORY_URL};
use ui_account as account_view;
use ui_core::{
    accounts::VideoIdentity,
    actions::Dismiss,
    incognito::Incognito,
    navigation::SettingsSection as Section,
    preferences::{self, Settings},
    services::{CurrentSettings, LocalHistory, application, local_data},
    snapshot::Read,
    sponsor,
};
use ui_kit::ui::{
    self, Palette,
    page::{PAGE_INSET as INSET, content_width},
    settings::{READING_WIDTH, SECTION_GAP, SECTION_PADDING, hint, section},
    theme::InterfaceFonts,
};

use cards::Card;
use host::{Block, Form};
use ui_nsh_widgets::settings::{Control, Row};
use controls::choice;
use data::DataSettings;
use feed::FeedSettings;
use messages::MessageSettings;
use watching::{PlaybackPanel, WatchRows};

pub use updates::{check_on_startup, init as init_updates};
#[cfg(target_os = "macos")]
pub use updates::check as check_for_updates;
pub use view::{SettingsEvent, SettingsPersistence, SettingsView, SettingsVisit};

const AUTO_CHECK: &str = "自动检查更新";
#[cfg(any(target_os = "linux", windows))]
const OPEN_WITH_TITLE: &str = "添加到视频文件的打开方式";
#[cfg(windows)]
const DEFAULT_APPS_TITLE: &str = "默认应用";

type ToggleField = fn(&mut Settings) -> &mut bool;

type FavoritePicker = Read<(NonZeroU64, Vec<Folder>)>;

impl SettingsView {
    fn settings_page(
        &self,
        visit: &SettingsVisit,
        width: f32,
        palette: Palette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let selected = visit.section.get();
        let scale = self.content_scale();
        let show_rail = width / scale >= 1080.
            && visit.detail.get().is_none()
            && visit.input.read(cx).value().trim().is_empty();
        let usable_width =
            content_width(width - if show_rail { 140. * scale } else { 0. }, scale).min(READING_WIDTH);
        let row_width = (usable_width - 2. * SECTION_PADDING).max(0.);
        let reading_column = || details::reading_column(scale);
        if let Some(detail) = visit.detail.get() {
            return self.detail_page(detail, visit, row_width, palette, cx);
        }
        let query = visit.input.read(cx).value().trim().to_lowercase();
        let filtering = !query.is_empty();
        let shortcut_page = selected == Section::Shortcuts && !filtering;
        let tabs = (!filtering).then(|| view::navigation(selected, false, cx)).flatten();
        let body = div()
            .id("settings")
            .track_focus(&self.focus_handle(cx))
            .min_w_0()
            .min_h_0()
            .flex_1()
            .flex()
            .flex_col()
            .pt(px(INSET * scale))
            .children(tabs.map(|tabs| reading_column().flex_none().mb(ui::rem(12.)).child(tabs)))
            .when(shortcut_page, |layout| {
                layout.child(
                    reading_column()
                        .flex_none()
                        .mb(SECTION_GAP)
                        .child(self.shortcut_toolbar(usable_width, palette, cx)),
                )
            })
            .child(ui::scroll_area(
                &visit.scroll,
                div().id("settings-options").min_w_0().w_full().child(if shortcut_page {
                    reading_column().pb(px(INSET * scale)).child(
                        self.shortcut_cards(palette, cx)
                            .id(Card::ShortcutGroups.heading())
                            .anchor_scroll(visit.anchor_for(Card::ShortcutGroups)),
                    )
                } else {
                    self.settings_options(visit, &query, row_width, reading_column(), palette, cx)
                }),
            ));
        div()
            .flex()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .children(
                show_rail
                    .then(|| view::navigation(selected, true, cx))
                    .flatten()
                    .map(|rail| div().w(px(140. * scale)).pt(px(INSET * scale)).child(rail)),
            )
            .child(body)
            .into_any_element()
    }

    fn settings_options(
        &self,
        visit: &SettingsVisit,
        query: &str,
        row_width: f32,
        reading_column: Div,
        palette: Palette,
        cx: &mut Context<Self>,
    ) -> Div {
        let selected = visit.section.get();
        let filtering = !query.is_empty();
        let settings = &self.settings;
        let scale = self.content_scale();
        let show_shortcut_link = filtering
            && [
                Section::Shortcuts.label(),
                Section::Shortcuts.category().label(),
                "按键",
                "组合键",
            ]
            .iter()
            .any(|label| label.contains(query));
        let show_accounts = if filtering {
            Section::Accounts.label() == query
                || [
                    "登录",
                    "已保存账号",
                    "账号用途",
                    "账号管理",
                    "分场景指定账号",
                    "添加账号",
                    account_view::GUEST_MODE,
                    "匿名",
                ]
                .into_iter()
                .chain(Purpose::ALL.map(Purpose::label))
                .any(|label| label.contains(query))
        } else {
            selected == Section::Accounts
        };
        let show_cloud = if filtering {
            Section::Accounts.label().contains(query)
                || privacy::matches(query)
                || MessageSettings::matches(query)
        } else {
            selected == Section::Accounts
        };
        let (tray_label, taskbar, tray, hide, minimize) = if cfg!(target_os = "macos") {
            ("菜单栏图标", "Dock", "菜单栏", "隐藏到菜单栏", "最小化到菜单栏")
        } else {
            ("托盘图标", "任务栏", "系统托盘", "隐藏到托盘", "最小化到托盘")
        };
        let matches = |card: Card, title: &str| {
            if filtering {
                if card == Card::WindowAndSystem
                    && match title {
                        "最小化主窗口时" => {
                            taskbar.to_lowercase().contains(query)
                                || tray.contains(query)
                                || minimize.contains(query)
                        }
                        "关闭主窗口时" => {
                            ["退出应用", hide].iter().any(|label| label.contains(query))
                        }
                        _ => false,
                    }
                {
                    return true;
                }
                #[cfg(windows)]
                if card == Card::WindowAndSystem
                    && ((title == DEFAULT_APPS_TITLE
                        && (OPEN_WITH_TITLE.contains(query) || "文件关联".contains(query)))
                        || (title == desktop_shortcut::TITLE && desktop_shortcut::search_matches(query)))
                {
                    return true;
                }
                title.to_lowercase().contains(query)
                    || card.heading().to_lowercase().contains(query)
                    || card.matches_location(query)
                    || matches!(card, Card::Theme | Card::Wallpaper | Card::Layout)
                        && appearance::matches_display(title, query)
                    || title == messages::UNREAD_BADGES
                        && crate::preferences::message_badge::BadgeSource::ALL.into_iter().any(
                            |source| {
                                source.label().contains(query) || source.short_label().contains(query)
                            },
                        )
                    || content::matches(card, title, query)
                    || watching::matches_setting(card, title, query)
            } else {
                card.visible_in(selected)
            }
        };
        let (diagnostics, environment) = diagnostics::rows(
            matches,
            || local_data(cx).error_log_size().ok(),
            || self.cdn_settings.summary(),
            cx,
        );
        #[cfg(not(target_os = "macos"))]
        let titlebar_available = platform::desktop::system_titlebar_available(cx);
        let mut privacy = Form::default();
        if matches(Card::Privacy, "启动时开启无痕模式") {
            privacy.bind(
                Row::new("启动时开启无痕模式", Control::Toggle(settings.persistent_incognito)),
                cx,
                |_, value, _, cx| {
                    cx.emit(SettingsEvent::SetIncognito(if value != 0 {
                        Incognito::Persistent
                    } else {
                        Incognito::Off
                    }));
                },
            );
        }
        if matches(Card::Privacy, privacy::WATCH_SYNC) {
            self.watch_sync_control(&mut privacy, cx);
        }
        if matches(Card::Privacy, messages::UNREAD_BADGES) {
            self.badge_choices(&mut privacy, cx);
        }
        #[cfg(target_os = "linux")]
        if matches(Card::Privacy, messages::NOTIFICATION_PREVIEW) {
            privacy.toggle(
                messages::NOTIFICATION_PREVIEW,
                settings.messages.notification_preview,
                |s| &mut s.messages.notification_preview,
                cx,
            );
        }
        let mut feed = Form::default();
        let source = "首页推荐来源";
        if matches(Card::Recommendations, source) {
            feed.choice(
                source,
                "扫码登录自动选桌面端，其余选 Web 端。",
                preferences::feed::FeedPrefs::SOURCES,
                settings.feed.source,
                cx,
                |_, value, _, cx| cx.emit(SettingsEvent::ChooseRecommendationSource(value)),
            );
        }
        let keep = "刷新时保留已加载的推荐";
        if matches(Card::Recommendations, keep) {
            feed.toggle(keep, settings.feed.keep_on_refresh, |s| &mut s.feed.keep_on_refresh, cx);
        }
        self.search_setting_rows(&mut feed, matches, cx);
        let mut comments = self.comment_choices(matches, cx);
        if matches(Card::Comments, "快速收藏") {
            comments.toggle(
                "快速收藏",
                settings.video.quick_favorite,
                |s| &mut s.video.quick_favorite,
                cx,
            );
            if settings.video.quick_favorite {
                self.video_favorite_settings(&mut comments, cx);
            }
        }
        let fields: [(_, _, _, ToggleField); 3] = [
            (
                "记录已发送评论",
                "在评论区顶部的「我的」中查看。",
                settings.comments.record_sent,
                |s| &mut s.comments.record_sent,
            ),
            (
                "评论与动态图片显示来源",
                "",
                settings.interactions.image_source,
                |s| &mut s.interactions.image_source,
            ),
            (
                "发布后防吞检测",
                "发布后检查内容在游客模式下是否可见。",
                settings.interactions.check_visibility,
                |s| &mut s.interactions.check_visibility,
            ),
        ];
        for (title, help, checked, field) in fields {
            if matches(Card::Comments, title) {
                comments.toggle(title, checked, field, cx);
                comments.help(help);
            }
        }
        let mut system = Form::default();
        let window_setting = |label| matches(Card::WindowAndSystem, label);
        #[cfg(not(target_os = "macos"))]
        {
            if window_setting("系统标题栏") {
                let mut row = Row::new(
                    "系统标题栏",
                    Control::Toggle(titlebar_available && settings.window.system_titlebar),
                );
                row.enabled = titlebar_available;
                row.help = if !titlebar_available {
                    "当前桌面环境需要使用应用内标题栏"
                } else if cfg!(target_os = "linux") {
                    "修改后重启生效"
                } else {
                    ""
                };
                system.bind(row, cx, |view, i, window, cx| {
                    view.edit_settings(window, cx, |s| s.window.system_titlebar = i != 0)
                });
            }
            if !(titlebar_available && settings.window.system_titlebar) && window_setting("窗口控制按钮")
            {
                use platform::desktop::WindowControls;
                let mut row = Row::new(
                    "窗口控制按钮",
                    Control::Toggle(settings.window.controls == WindowControls::Auto),
                );
                if cfg!(target_os = "linux") {
                    row.help = "开启后，按钮的显示和排列遵循桌面环境设置";
                }
                system.bind(row, cx, |view, i, window, cx| {
                    view.edit_settings(window, cx, |s| {
                        s.window.controls = if i != 0 {
                            WindowControls::Auto
                        } else {
                            WindowControls::Hide
                        }
                    })
                });
            }
        }
        if window_setting(tray_label) {
            let mut row = Row::new(tray_label, Control::Toggle(settings.window.tray));
            row.help = if cfg!(target_os = "macos") {
                "关闭后，仅在主窗口隐藏到菜单栏时显示图标"
            } else {
                "关闭后，仅在主窗口隐藏到托盘时显示图标"
            };
            system.bind(row, cx, |view, i, window, cx| {
                view.edit_settings(window, cx, |s| s.window.tray = i != 0)
            });
        }
        if window_setting("最小化主窗口时") {
            use platform::desktop::MinimizeTarget;
            system.choice(
                "最小化主窗口时",
                if cfg!(target_os = "macos") {
                    "菜单栏图标不可用时，窗口会最小化到 Dock"
                } else {
                    "托盘不可用时，窗口会最小化到任务栏"
                },
                [(MinimizeTarget::Taskbar, taskbar), (MinimizeTarget::Tray, tray)],
                settings.window.minimize,
                cx,
                |view, value, window, cx| view.edit_settings(window, cx, |s| s.window.minimize = value),
            );
        }
        if window_setting("关闭主窗口时") {
            use platform::desktop::CloseBehavior;
            system.choice(
                "关闭主窗口时",
                if cfg!(target_os = "macos") {
                    "选择隐藏到菜单栏后，若图标不可用，主窗口会最小化到 Dock"
                } else {
                    "选择隐藏到托盘后，若托盘不可用，主窗口会最小化到任务栏"
                },
                [(CloseBehavior::KeepRunning, hide), (CloseBehavior::Quit, "退出应用")],
                settings.window.close,
                cx,
                |view, value, window, cx| view.edit_settings(window, cx, |s| s.window.close = value),
            );
        }
        #[cfg(windows)]
        if window_setting(desktop_shortcut::TITLE) {
            desktop_shortcut::controls(&mut system, cx);
        }
        #[cfg(any(target_os = "linux", windows))]
        if desktop::can_register_associations() && window_setting(OPEN_WITH_TITLE) {
            self.video_association_control(&mut system, cx);
        }
        #[cfg(windows)]
        if matches!(platform::package::is_packaged(), Ok(true)) && window_setting(DEFAULT_APPS_TITLE) {
            system.bind(
                Row::new(DEFAULT_APPS_TITLE, Control::Actions(vec!["在 Windows 中管理"])),
                cx,
                |_, _, _, cx| match platform::package::default_apps_settings_url() {
                    Ok(url) => cx.open_url(url.as_str()),
                    Err(error) => eprintln!("无法生成 Windows 默认应用设置地址：{error}"),
                },
            );
        }
        let mut about = Form::default();
        if updates::supports_automatic_check() && matches(Card::AboutAndUpdates, AUTO_CHECK) {
            let mut auto = Row::new(AUTO_CHECK, Control::Toggle(settings.auto_check_updates));
            auto.help = "每次启动时检查新版本，不会自动下载或安装";
            about.bind(auto, cx, |view, i, window, cx| {
                view.edit_settings(window, cx, |s| s.auto_check_updates = i != 0)
            });
        }
        if updates::SUPPORT_KEYWORDS
            .into_iter()
            .any(|title| matches(Card::AboutAndUpdates, title))
        {
            updates::repository_footer(&mut about, cx);
        }
        #[cfg(any(target_os = "linux", target_os = "macos", windows))]
        {
            let detail = SettingsDetail::Uninstall;
            if [detail.title(), uninstall::BUTTON_LABEL]
                .into_iter()
                .any(|title| matches(detail.parent(), title))
                && platform::uninstall::Target::detect().is_some()
            {
                about.entry(detail, "选择要移除的数据", cx);
            }
        }
        let form = |card, id: &'static str, form: Form| {
            (!form.is_empty()).then_some((card, Block::Form(id, form)))
        };
        let options = [
            form(Card::Privacy, "privacy", privacy),
            form(Card::Recommendations, "recommendations", feed),
            form(Card::Comments, "comments", comments),
            form(Card::WindowAndSystem, "window-and-system", system),
            form(Card::Diagnostics, "diagnostics", diagnostics),
            environment.map(|r| (Card::Diagnostics, Block::native(r))),
            ["检查更新", "当前版本", crate::APP_NAME]
                .into_iter()
                .any(|title| matches(Card::AboutAndUpdates, title))
                .then(|| (Card::AboutAndUpdates, Block::Form("app-update-card", self.update_card(cx)))),
            form(Card::AboutAndUpdates, "about", about),
        ];
        let watching = WatchRows::new(visit, query, &matches, row_width).render(self, palette, cx);
        let appearance = if filtering || selected == Section::Appearance {
            let mut rows = self.display_rows(&matches, palette, cx);
            rows.extend(self.navigation_rows(&matches, palette, cx));
            rows
        } else {
            Vec::new()
        };
        let mut cards: Vec<(Card, Vec<_>)> = Vec::new();
        for (card, row) in options
            .into_iter()
            .flatten()
            .chain(appearance.into_iter().map(|(card, row)| (card, Block::native(row))))
            .chain(form(Card::Filters, "filters", self.filter_entries(matches, cx)))
            .chain(watching)
            .chain(self.network_data_rows(query, matches, cx))
        {
            if let Some((_, rows)) = cards.iter_mut().find(|(group, _)| *group == card) {
                match (rows.last_mut(), row) {
                    (Some(Block::Form(_, first)), Block::Form(_, next)) => first.append(next),
                    (_, row) => rows.push(row),
                }
            } else {
                cards.push((card, vec![row]));
            }
        }
        let show_data_notice = cards
            .iter()
            .any(|(card, _)| matches!(card, Card::Theme | Card::Wallpaper | Card::Layout));
        reading_column
            .flex()
            .flex_col()
            .gap(SECTION_GAP)
            .pb(px(INSET * scale))
            .when(filtering, |column| {
                column.child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(palette.muted))
                        .child("搜索结果"),
                )
            })
            .when(show_shortcut_link, |content| {
                let mut shortcuts = Form::default();
                shortcuts.bind(
                    Row::new("应用与播放器按键", Control::entry("搜索快捷键")),
                    cx,
                    |_, _, _, cx| cx.emit(SettingsEvent::OpenShortcutSearch),
                );
                content.child(shortcuts.render(
                    "find-shortcuts",
                    Some(Section::Shortcuts.label()),
                    None,
                    self.narrow(),
                ))
            })
            .children(
                self.settings_error.as_ref().map(|error| {
                    div().text_sm().text_color(rgb(palette.danger.ink)).child(error.clone())
                }),
            )
            .when(show_data_notice, |content| {
                content.children(
                    self.data_settings
                        .notice(None)
                        .map(|message| hint(message.to_owned(), cx)),
                )
            })
            .when(show_accounts, |content| {
                self.account_view
                    .update(cx, |accounts, cx| accounts.set_palette(palette, cx));
                content.child(self.account_view.clone())
            })
            .when(
                cards.is_empty() && !show_accounts && !show_cloud && !show_shortcut_link,
                |rows| rows.child(ui::notice(palette, "没有匹配的设置", None)),
            )
            .children(cards.into_iter().map(|(card, rows)| {
                Block::section(card, rows, row_width < 540., cx)
                    .id(card.heading())
                    .anchor_scroll(visit.anchor_for(card))
            }))
            .when(show_cloud, |column| {
                column.child(
                    self.cloud_settings(cx)
                        .id(Card::Cloud.heading())
                        .anchor_scroll(visit.anchor_for(Card::Cloud)),
                )
            })
    }

    fn video_favorite_settings(&self, form: &mut Form, cx: &Context<Self>) {
        let mut row = Row::new("默认收藏夹", Control::Actions(vec!["选择收藏夹"]));
        row.nested = true;
        match &self.favorite_picker {
            Read::Idle => {}
            Read::Loading { .. } => {
                row.enabled = false;
                row.subtitle = Some("正在加载收藏夹…".into());
            }
            Read::Failed(error) => row.status = Some(error.to_string()),
            Read::Ready((_, folders)) if folders.is_empty() => {
                row.subtitle = Some("当前账号暂无收藏夹。".into())
            }
            Read::Ready((mid, folders)) => {
                let mid = *mid;
                let current = self.settings.video.default_folders.get(&mid).copied();
                let (values, labels): (Vec<_>, Vec<_>) = std::iter::once((None, "未设置".to_owned()))
                    .chain(folders.iter().map(|folder| (Some(folder.id), folder.title.clone())))
                    .unzip();
                let selected = values.iter().position(|v| *v == current);
                let value = selected.map(|i| labels[i].clone()).unwrap_or_else(|| "未设置".into());
                row.control = Control::Picker {
                    labels,
                    selected,
                    value,
                    action: Some("刷新收藏夹"),
                };
                form.bind(row, cx, move |view, index, window, cx| {
                    if let Some(&folder) = values.get(index) {
                        view.set_video_favorite_folder(mid, folder, window, cx);
                    } else {
                        view.load_video_favorite_choices(cx);
                    }
                });
                return;
            }
        }
        form.bind(row, cx, |view, _, _, cx| view.load_video_favorite_choices(cx));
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
                    let folders = api.favorites().favorite_folders(account.mid, account.cookie)?;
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
        if !VideoIdentity::required(&crate::application(cx)).is_ok_and(|identity| identity.mid() == mid)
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
    fn video_association_control(&self, form: &mut Form, cx: &Context<Self>) {
        use crate::desktop::VideoAssociation;
        let mut row = Row::new(OPEN_WITH_TITLE, Control::Toggle(false));
        match cx.global::<VideoAssociation>() {
            VideoAssociation::Loading => {
                row.enabled = false;
                row.subtitle = Some("正在读取".into());
            }
            VideoAssociation::Ready(enabled, error) => {
                row.control = Control::Toggle(*enabled);
                row.status = error.clone();
            }
            VideoAssociation::Changing(enabled) => {
                row.control = Control::Toggle(*enabled);
                row.enabled = false;
                row.subtitle = Some("正在更新".into());
            }
            VideoAssociation::Unavailable(error) => {
                row.control = Control::Actions(vec!["重试"]);
                row.status = Some(error.clone());
            }
        }
        form.bind(row, cx, |_, _, _, cx| VideoAssociation::toggle(cx));
    }
}

fn settings_input(
    value: &str,
    placeholder: &'static str,
    masked: bool,
    window: &mut Window,
    cx: &mut Context<SettingsView>,
) -> Entity<InputState> {
    cx.new(|cx| {
        let mut input = InputState::new(window, cx).placeholder(placeholder).masked(masked);
        input.set_value(value.to_owned(), window, cx);
        input
    })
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
