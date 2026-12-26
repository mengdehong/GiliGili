mod accounts;
mod backup;
mod blocks;
mod cdn;
mod cloud;
mod details;
mod diagnostics;
pub(crate) mod feed;
mod fields;
mod keyboard;
mod large_screen;
mod messages;
mod navigation;
mod network;
mod personal;

mod preview;
mod rules;
mod search;
mod sponsor;
mod switches;

use backup::Confirm;
use details::{Detail, TextEdit};
use fields::{Field, Setting};
use personal::Visual;

use app_core::history::SearchHint;
use app_core::segments::{PgcKind, Policy};
use app_core::streams::{
    AudioQuality, AudioQualityPreference, Codec, LiveQuality, LiveQualityPreference, VideoQuality,
    VideoQualityPreference,
};
use mobile_client::comments::Control;
use mobile_client::preferences::{
    CAPTION_SCALES, CaptionPosition, CardDensity, CardList, HistoryMode, Preferences, SKIP_SECONDS,
};

use super::feed::{Browser, PageRail};
use super::*;
use crate::{
    kit::{
        controls::{switch_row, value_indicator},
        focus::reveal_focused,
        navigation::{toolbar, toolbar_button},
        picker::{choice_header, choice_panel},
        sheet::Popover,
    },
    policy::{Experience, InputMode, UiFamily},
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
    Keys,
    Data,
    Content,
    Accounts,
    Detail(Detail),
}

use ui_nsh_widgets::settings::{self, WIDTH as SETTINGS_WIDTH, divider as settings_divider};

fn raised() -> bool {
    crate::theme::local::backdrop().is_none() && dark()
}

fn settings_card(content: impl IntoElement + 'static) -> View {
    settings::card(content, raised)
}

type Group = (&'static str, &'static [Setting]);

impl Category {
    #[cfg(test)]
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
            Self::Keys | Self::Data => self.page().label(),
            Self::Content => "内容",
            Self::Accounts => "账号",
            Self::Detail(page) => page.info().1,
        }
    }

    fn groups(self, experience: Experience) -> &'static [Group] {
        use Setting::*;
        match self {
            Self::Detail(page) => page.groups(),
            Self::Playback => &[
                ("播放与画质", &[Autoplay, Muted, Quality]),
                ("播放与交互", &[Rate, Hold, Skip, Rates]),
                (
                    "音画偏好",
                    &[
                        AudioQualityChoice,
                        LiveQualityChoice,
                        PreferredCodec,
                        VolumeBalance,
                    ],
                ),
                (
                    "连播与跳过",
                    &[
                        EndBehavior,
                        Credits(PgcKind::Opening),
                        Credits(PgcKind::Ending),
                        More(Detail::Sponsor),
                    ],
                ),
                (
                    "全屏与控件",
                    &[EnterFullscreen, ExitFullscreen, ProgressStyle],
                ),
                (
                    "系统媒体控制",
                    &[PauseDisconnect, SystemControls, PrivateTitle, TrackButtons],
                ),
                ("播放缓冲", &[VodSize, VodDuration, LiveSize, LiveDuration]),
            ],
            Self::Appearance if experience == Experience::Tv => &[
                (
                    "排版与布局",
                    &[More(details::Detail::Navigation), Density, FontSize],
                ),
                (
                    "主题与颜色",
                    &[ThemeMode, DayTheme, NightTheme, AccentColor],
                ),
            ],
            Self::Appearance => personal::GROUPS,
            Self::Danmaku => &[
                (
                    "弹幕与屏蔽",
                    &[Comment(Control::Enabled), Rules, More(Detail::Cloud)],
                ),
                (
                    "显示效果",
                    &[
                        Comment(Control::Style),
                        More(Detail::Typeface),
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
            Self::Subtitles => &[
                (
                    "字幕设置",
                    &[
                        SubtitlePolicy,
                        CaptionPosition,
                        CaptionScale,
                        FullscreenScale,
                        DragCaptions,
                    ],
                ),
                (
                    "字幕样式",
                    &[
                        CaptionWeight,
                        CaptionOutline,
                        CaptionOpacity,
                        CaptionSide,
                        CaptionInset,
                    ],
                ),
            ],

            Self::Privacy => &[
                ("记录与隐私", &[Remember]),
                (
                    "关于 GiliGili",
                    &[More(Detail::Diagnostics), Feedback, Repository],
                ),
            ],
            Self::Keys => keyboard::GROUPS,
            Self::Data => &[(
                "网络与数据",
                &[
                    More(Detail::Network),
                    More(Detail::Cdn),
                    More(Detail::Cache),
                    More(Detail::Backup),
                ],
            )],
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
                (
                    "评论与互动",
                    &[
                        QuickFavorite,
                        FavoriteFolder,
                        More(Detail::Discussion),
                        RecordSent,
                        CheckVisibility,
                    ],
                ),
                (
                    "屏蔽与过滤",
                    &[
                        Feed,
                        More(Detail::Video),
                        More(Detail::Comments),
                        More(Detail::Posts),
                        More(Detail::Blacklist),
                    ],
                ),
            ],
            Self::Accounts => &[
                ("账号与用途", &[ManageAccounts]),
                ("记录与同步", &[Remember, WatchSync]),
                (
                    "消息",
                    &[
                        More(Detail::Badges),
                        More(Detail::Inbox),
                        More(Detail::Keywords),
                    ],
                ),
                (
                    "个人空间",
                    &[
                        Space(mobile_client::creator::Section::Profile),
                        Space(mobile_client::creator::Section::Privacy),
                        Space(mobile_client::creator::Section::Security),
                    ],
                ),
            ],
        }
    }

    fn items(self, experience: Experience) -> impl Iterator<Item = Setting> {
        self.groups(experience)
            .iter()
            .flat_map(|(_, items)| items.iter().copied())
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FocusArea {
    Back,
    Search,
    Parent,
    Category(large_screen::Section),
    Tab(Category),
    Item(Setting),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Overlay {
    Picker(Setting),
    Navigation,
    Confirm(Confirm),
    Folders,
    Cloud,
    Messages(messages::Item),
    Keyboard(ui_model::shortcuts::Shortcut),
    Shortcuts,
    Account,
    Text(Setting),
    Search,
    Rules,
    Feed,
}

impl Overlay {
    fn delegates_events(self) -> bool {
        match self {
            Self::Account | Self::Shortcuts => true,
            Self::Picker(_)
            | Self::Navigation
            | Self::Confirm(_)
            | Self::Folders
            | Self::Cloud
            | Self::Messages(_)
            | Self::Keyboard(_)
            | Self::Text(_)
            | Self::Search
            | Self::Rules
            | Self::Feed => false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SurfaceAction {
    Delegated,
    BlockedByBusy,
    Overlay(Overlay),
    Base,
}

fn route_surface(overlay: Option<Overlay>, busy: bool) -> SurfaceAction {
    match overlay {
        Some(active) if active.delegates_events() => SurfaceAction::Delegated,
        _ if busy => SurfaceAction::BlockedByBusy,
        Some(active) => SurfaceAction::Overlay(active),
        None => SurfaceAction::Base,
    }
}

#[derive(Clone, Copy)]
struct Editor {
    rail: PageRail,
    shell: Shell,
    overlay: Signal<Option<Overlay>>,
    rules: rules::Rules,
    feed: feed::Panel,
    navigation: navigation::Panel,
    category: Signal<Category>,
    viewing: Stored<ui_model::settings::SettingsSection>,
    system: Stored<ui_model::settings::SettingsSection>,
    anchors: Stored<std::collections::BTreeMap<&'static str, ElementRef>>,
    picker_refresh: Signal<()>,
    accounts: accounts::Panel,
    network: network::Panel,
    cdn: cdn::Panel,
    messages: messages::Panel,
    keyboard: keyboard::Panel,
    effects: Signal<bool>,
    visuals: Memo<mobile_client::preferences::appearance::Local>,
    colors: Memo<mobile_client::preferences::appearance::Source>,
    system_controls: Memo<bool>,
    backup: backup::Panel,
    cloud: cloud::Panel,
    yes: Signal<bool>,
    search: search::Search,
    offset: Stored<Points>,
    origin: Stored<Option<(Category, Points)>>,
    restore: Task,
    text: TextEdit,
    highlight: Signal<Option<Setting>>,
    focus: Signal<FocusArea>,
    choice: Signal<usize>,
    busy: Signal<bool>,
    message: Signal<String>,
    list: ElementRef,
    choices: ElementRef,
    save: Task,
}

fn editor(shell: Shell, browser: Option<Browser>) -> Editor {
    let busy = signal(false);
    let overlay = signal(None);
    Editor {
        rail: PageRail::new(browser, Primary::Settings, move || busy.get()),
        shell,
        overlay,
        rules: rules::Rules::new(shell, overlay),
        feed: feed::Panel::new(shell),
        navigation: navigation::Panel::new(shell),
        category: signal(Category::Playback),
        viewing: stored(ui_model::settings::SettingsSection::Playback),
        system: stored(ui_model::settings::SettingsSection::General),
        anchors: stored(Default::default()),
        picker_refresh: signal_with((), SignalEquals::Never),
        accounts: accounts::Panel::new(shell),
        network: network::Panel::new(),
        cdn: cdn::Panel::new(shell),
        messages: messages::Panel::new(shell),
        keyboard: keyboard::Panel::new(shell),
        effects: signal(true),
        visuals: computed(move || shell.preferences.with(|p| p.visuals)),
        colors: computed(move || shell.preferences.with(|p| p.appearance.source)),
        system_controls: computed(move || shell.preferences.with(|p| p.system_media.enabled)),
        backup: backup::Panel::new(),
        cloud: cloud::Panel::new(shell),
        yes: signal(false),
        search: search::Search::new(),
        offset: stored(px(0.)),
        origin: stored(None),
        restore: Task::new(),
        text: TextEdit::new(),
        highlight: signal(None),
        focus: signal(FocusArea::Item(Setting::Autoplay)),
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
    on_host_event("giligili.key", move |event| {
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
                    .child(text(move || editor.message.get()).text_color(tokens::INK))
            },
        ))
}

pub(super) fn page(
    shell: Shell,
    browser: Browser,
    close: impl Fn() + Copy + 'static,
) -> impl IntoElement {
    page_for(shell, Some(browser), close)
}

pub(super) fn page_for(
    shell: Shell,
    browser: Option<Browser>,
    close: impl Fn() + Copy + 'static,
) -> impl IntoElement {
    let editor = editor(shell, browser);
    if browser.is_none() {
        editor.select(Category::Danmaku);
    } else if shell.policy_untracked().is_tablet() && shell.secure_storage {
        editor.select(Category::Accounts);
    }
    editor.observe_accounts();
    on_host_event("giligili.key", move |event| {
        if lifecycle() != Lifecycle::Background
            && !editor.overlay_delegates_events()
            && let Some(key) = event.as_str()
        {
            editor.key(step_key(key, false), close);
        }
    });
    on_back_press(move || {
        if lifecycle() == Lifecycle::Background || editor.overlay_delegates_events() {
            return false;
        }
        editor.back(close);
        true
    });

    on_host_event("giligili.shortcut", move |event| {
        if let Some(key) = event.as_str() {
            editor.capture(key);
        }
    });
    editor.observe_messages();
    let ctx = shell.ui_ctx;

    view()
        .test_id("settings")
        .size_full()
        .bg(tokens::BG)
        .child(crate::theme::local::wallpaper())
        .child(
            view()
                .flex_1()
                .flex_col()
                .accessibility_elements_hidden(move || editor.overlay.get().is_some())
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
                        UiFamily::LargeScreen => view()
                            .flex_1()
                            .flex_row()
                            .min_w_0()
                            .child(dynamic(move || {
                                if editor.has_rail() {
                                    view().justify_center().child(
                                        text("设置")
                                            .text_color(tokens::INK)
                                            .font_weight(FontWeight::SEMIBOLD),
                                    )
                                } else {
                                    editor.categories(false)
                                }
                            }))
                            .into_element(),
                        UiFamily::Phone => text("设置")
                            .text_size(move || {
                                px(TypeScale::for_distance(ctx.get().distance).page_title)
                            })
                            .text_color(tokens::INK)
                            .font_weight(FontWeight::SEMIBOLD)
                            .number_of_lines(1)
                            .into_element(),
                    },
                    crate::kit::navigation::actions()
                        .child(
                            text(move || {
                                if editor.busy.get() {
                                    "正在处理…".to_owned()
                                } else {
                                    editor.message.get()
                                }
                            })
                            .max_w(move || {
                                px(ctx.get().safe_width()
                                    * if ctx.get().is_phone() { 0.45 } else { 0.35 })
                            })
                            .text_size(move || px(TypeScale::for_distance(ctx.get().distance).meta))
                            .text_color(tokens::MUTED)
                            .number_of_lines(1),
                        )
                        .child(editor.search_button()),
                ))
                .child(match shell.family {
                    UiFamily::Phone => {
                        settings::phone(editor.categories(false), editor.settings_body())
                    }
                    UiFamily::LargeScreen => {
                        let rail = view().child(when(
                            move || editor.has_rail(),
                            move || editor.categories(true),
                        ));
                        editor.rail.body(
                            ctx,
                            settings::shell(Some(rail), editor.settings_body()),
                            move || editor.overlay.get() == Some(Overlay::Account),
                        )
                    }
                }),
        )
        .child(dynamic(move || {
            editor.overlay.get().map(|overlay| {
                if matches!(overlay, Overlay::Picker(_)) {
                    editor.picker_refresh.get();
                }
                untracked(|| editor.overlay_view(overlay, browser))
            })
        }))
}

impl Editor {
    fn overlay_delegates_events(self) -> bool {
        self.overlay
            .get_untracked()
            .is_some_and(Overlay::delegates_events)
    }

    fn open_overlay(self, next: Overlay) {
        if self.overlay.get_untracked() != Some(next) {
            self.close_overlay();
            self.overlay.set(Some(next));
        }
    }

    fn close_overlay(self) {
        match self.overlay.get_untracked() {
            Some(Overlay::Text(_)) => self.text.reset(),
            Some(Overlay::Search) => self.search.reset(),
            Some(Overlay::Folders) => self.accounts.reset(),
            Some(Overlay::Cloud) => self.cloud.reset(),
            Some(Overlay::Messages(_)) => self.messages.reset(),
            Some(Overlay::Navigation) => self.navigation.reset(),
            Some(Overlay::Confirm(_)) => self.backup.clear_candidate(),
            Some(
                Overlay::Picker(_)
                | Overlay::Keyboard(_)
                | Overlay::Shortcuts
                | Overlay::Account
                | Overlay::Rules
                | Overlay::Feed,
            )
            | None => {}
        }
        self.overlay.set(None);
    }

    fn dismiss_overlay(self) {
        if self.busy.get_untracked() {
            return;
        }
        self.close_overlay();
    }

    fn overlay_view(self, overlay: Overlay, browser: Option<Browser>) -> AnyElement {
        match overlay {
            Overlay::Picker(setting) => self.dialog(setting).into_element(),
            Overlay::Navigation => self.navigation_view().into_element(),
            Overlay::Confirm(action) => self.confirm_dialog(action).into_element(),
            Overlay::Folders => self.folder_view().into_element(),
            Overlay::Cloud => self.cloud_view().into_element(),
            Overlay::Messages(_) => self.message_picker().into_element(),
            Overlay::Keyboard(_) => self.binding_picker().into_element(),
            Overlay::Shortcuts => {
                super::shortcuts::help(self.shell, move || self.close_overlay()).into_element()
            }
            Overlay::Account => {
                account::page(self.shell, browser, false, move || self.close_overlay())
                    .into_element()
            }
            Overlay::Text(setting) => self.text_dialog(setting).into_element(),
            Overlay::Search => self.search_view().into_element(),
            Overlay::Rules => self.rules.view().into_element(),
            Overlay::Feed => self.feed.view(move || self.close_overlay()).into_element(),
        }
    }
    fn visible(self, setting: Setting) -> bool {
        self.available(setting)
            && (!matches!(setting, Setting::Visual(item) if item.effect()) || self.effects.get())
    }

    fn available(self, setting: Setting) -> bool {
        match setting {
            Setting::Feed => self.shell.family == UiFamily::Phone,
            Setting::More(Detail::Video) => self.shell.family != UiFamily::Phone,

            Setting::MineStart | Setting::DynamicsStart => {
                self.shell.policy_untracked().is_tablet() && self.shell.secure_storage
            }
            Setting::SearchStart
            | Setting::LiveStart
            | Setting::AnimeStart
            | Setting::FilmStart => self.shell.policy_untracked().is_tablet(),
            Setting::Export | Setting::Import => !self.shell.tv,
            Setting::QuickFavorite
            | Setting::FavoriteFolder
            | Setting::RecordSent
            | Setting::CheckVisibility
            | Setting::WatchSync
            | Setting::More(Detail::Cloud)
            | Setting::ManageAccounts => self.shell.secure_storage,
            Setting::Feedback | Setting::Repository => !self.shell.tv,
            Setting::CopyInfo => self.shell.clipboard,
            Setting::CardWidth(_)
            | Setting::FoldDepth
            | Setting::EnterFullscreen
            | Setting::ExitFullscreen
            | Setting::ProgressStyle => self.shell.policy_untracked().is_tablet(),
            Setting::DragCaptions => {
                self.shell.caption_drag && self.shell.policy_untracked().is_tablet()
            }
            Setting::VolumeBalance
            | Setting::VodSize
            | Setting::VodDuration
            | Setting::LiveSize
            | Setting::LiveDuration => self.shell.can_tune_playback(),
            Setting::PauseDisconnect => self.shell.audio_disconnect,
            Setting::SystemControls => self.shell.system_media,
            Setting::PrivateTitle | Setting::TrackButtons => {
                self.shell.system_media && self.system_controls.get()
            }
            Setting::OfflineMedia => self.shell.offline,
            Setting::Binding(action, _) => {
                !self.shell.tv && super::shortcuts::available(self.shell, action)
            }
            Setting::Blocked(blocks::Kind::Platform)
            | Setting::AddBlock(blocks::Kind::Platform) => self.shell.secure_storage,
            Setting::ResetKeys => !self.shell.tv,
            Setting::DayTheme | Setting::NightTheme | Setting::AccentColor => {
                self.shell.tv
                    || self.colors.get() == mobile_client::preferences::appearance::Source::Preset
            }
            Setting::Visual(Visual::Seed | Visual::Random) => {
                self.colors.get() == mobile_client::preferences::appearance::Source::Generated
            }

            Setting::Visual(item) => !self.shell.tv && item.available(self.visuals.get()),
            Setting::Message(item) => self.messages.available(item),
            Setting::Space(_) => {
                self.shell.secure_storage && self.shell.policy_untracked().is_tablet()
            }
            _ => true,
        }
    }

    fn stacked(self) -> bool {
        !self.shell.tv && self.rail.content_width(self.shell.ui_ctx.get()) < 610.
    }

    fn settings_group(self, cat: Category) -> View {
        let ctx = self.shell.ui_ctx;
        let input = ctx.get().input;
        let mut content = view().w_full().items_center();
        let group = |title: &'static str, items: &[Setting]| {
            let switches = self.switches(title, items);
            let separate = items.len() - switches.map_or(0, |(_, fields)| fields.len());
            let rows = items[..separate]
                .iter()
                .copied()
                .enumerate()
                .map(|(i, setting)| self.setting_row(setting, input, i + 1 < items.len()));
            settings::section(
                ctx,
                (separate > 0).then_some(title),
                rows.chain(switches.map(|(name, fields)| self.switch_buttons(name, fields, input))),
                None,
                raised,
            )
        };
        match cat {
            Category::Detail(Detail::Typeface) => content = content.child(self.preview(false)),
            Category::Subtitles => content = content.child(self.preview(true)),
            Category::Detail(Detail::Diagnostics) => content = content.child(self.diagnostics()),
            _ => {}
        }
        for &(title, items) in cat.groups(ctx.get().experience) {
            let visible = items
                .iter()
                .copied()
                .filter(|item| {
                    self.visible(*item) && *item != Setting::Visual(Visual::ClearWallpaper)
                })
                .collect::<Vec<_>>();
            if !visible.is_empty() {
                content = content.child(group(title, &visible));
            }
        }
        if cat == Category::Detail(Detail::Cdn) {
            content = content.child(self.cdn_report());
        }
        content
    }

    fn setting_row(self, setting: Setting, input: InputMode, show_divider: bool) -> View {
        let ctx = self.shell.ui_ctx;
        let focused = move || self.focused(FocusArea::Item(setting));
        let anchor = element_ref();
        self.anchors.with(|refs| refs.insert(setting.id(), anchor));
        let title = setting.title();
        let (unavailable, note) = self.setting_help(setting, input);
        let press = move || {
            self.shell.note_touch_input();
            self.focus_item(setting);
            self.activate(setting);
        };
        let field = self.shell.preferences.with_untracked(|p| setting.field(p));
        let row = if matches!(field, Field::Switch(..)) {
            switch_row(
                ctx,
                None,
                title,
                note,
                focused,
                move || self.checked(setting),
                move || !unavailable && !self.busy.get(),
                press,
            )
        } else {
            let value = move || {
                self.shell.preferences.with(|prefs| match setting {
                    Setting::ManageAccounts => self.accounts.name(),
                    Setting::Message(item) => self.messages.summary(item),
                    Setting::Visual(Visual::Font) => crate::theme::local::font_name(),
                    Setting::Visual(Visual::Wallpaper)
                        if crate::theme::local::wallpaper_error() =>
                    {
                        "无法读取，请更换".into()
                    }
                    Setting::More(Detail::Inbox | Detail::Keywords) => {
                        if self.accounts.main().is_some() {
                            "主账号".into()
                        } else {
                            "登录主账号".into()
                        }
                    }
                    Setting::Space(_) => {
                        if self.accounts.main().is_some() {
                            "前往".into()
                        } else {
                            "登录主账号".into()
                        }
                    }
                    Setting::Blocked(blocks::Kind::Platform)
                    | Setting::AddBlock(blocks::Kind::Platform)
                        if self.accounts.main().is_none() =>
                    {
                        "登录主账号".into()
                    }
                    Setting::CdnVideo => self.cdn.title(self.shell),
                    Setting::CdnStart => self.cdn.label().into(),
                    Setting::More(Detail::Backup) if self.shell.tv => "WebDAV".into(),
                    Setting::CacheUsage => self.network.summary(),
                    Setting::OfflineMedia => self.network.media_summary(),
                    Setting::CloudRefresh | Setting::More(Detail::Cloud) => {
                        self.shell.cloud.summary()
                    }
                    Setting::WebAddress | Setting::WebUser | Setting::WebPassword => {
                        self.backup.summary(setting)
                    }
                    Setting::FavoriteFolder => self.accounts.folder(prefs),
                    Setting::Order(group) => group.summary(prefs, self.shell),
                    _ => setting.value(prefs),
                })
            };
            let selector = matches!(field, Field::Menu { .. });
            let slider = !self.shell.tv && setting.slider() && field.count() > 1;
            let stepper = !self.shell.tv && setting == Setting::FontSize;
            let inline = selector && self.inline_choices(setting) && field.count() <= 4;
            let stacked = self.stacked()
                && (slider || stepper || inline || setting == Setting::Visual(Visual::Wallpaper));
            let mut trailing = if slider {
                self.range(setting, field, stacked)
            } else if stepper {
                self.font_stepper(field.count())
            } else if inline {
                let labels = computed(move || {
                    self.shell.preferences.with(|p| match setting.field(p) {
                        Field::Menu { labels, .. } => labels,
                        _ => Vec::new(),
                    })
                });
                let selected =
                    computed(move || self.shell.preferences.with(|p| setting.field(p).selected()));
                view().when(stacked, |v| v.w_full()).child(dynamic(move || {
                    let labels = labels.get();
                    self.segments(setting, labels, selected, stacked)
                }))
            } else {
                value_indicator(ctx, value, selector)
            };
            if selector && self.shell.family == UiFamily::LargeScreen {
                trailing = trailing.element_ref(&anchor);
                let picker = Some(Overlay::Picker(setting));
                if self.overlay.get_untracked() == picker {
                    after_answer(move || {
                        if self.overlay.get_untracked() == picker {
                            self.picker_refresh.set(());
                        }
                    });
                }
            }
            if personal::has_swatch(setting) && !inline {
                trailing = view()
                    .flex_row()
                    .items_center()
                    .gap(px(tokens::space::SM))
                    .child(when(
                        move || ctx.get().safe_width() >= 340.,
                        move || self.swatch(setting, || None),
                    ))
                    .child(trailing);
            }
            if setting == Setting::Visual(Visual::Wallpaper)
                && self.visuals.get().wallpaper().is_some()
            {
                let clear = Setting::Visual(Visual::ClearWallpaper);
                trailing = view()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap(px(6.))
                    .child(crate::theme::local::thumbnail())
                    .child(trailing)
                    .child(
                        kit::controls::button(
                            ctx,
                            None,
                            "移除",
                            kit::controls::ButtonVariant::Ghost,
                            move || self.focused(FocusArea::Item(clear)),
                            move || self.highlight.get() == Some(clear),
                            move || !self.busy.get(),
                            move || self.activate(clear),
                        )
                        .h(px(32.))
                        .test_id(clear.id())
                        .element_ref(&self.setting_target(clear)),
                    )
                    .child(
                        kit::controls::button(
                            ctx,
                            None,
                            move || {
                                if self.effects.get() {
                                    "效果 ⌃"
                                } else {
                                    "效果 ⌄"
                                }
                            },
                            kit::controls::ButtonVariant::Ghost,
                            || false,
                            || false,
                            move || !self.busy.get(),
                            move || self.effects.set(!self.effects.get_untracked()),
                        )
                        .h(px(32.))
                        .test_id("settings-effects"),
                    );
            }
            if let Setting::Community(kind) = setting {
                trailing = view()
                    .flex_row()
                    .items_center()
                    .gap(px(tokens::space::SM))
                    .child(
                        view()
                            .size(px(8.))
                            .rounded(px(4.))
                            .bg(rgb(ui_model::design::theme::segment_color(kind))),
                    )
                    .child(trailing);
            }
            kit::controls::control_row(ctx, None, title, note, trailing, focused, stacked)
                .role(AccessibilityRole::Button)
                .accessibility_state(move || crate::style::selection(focused()))
                .on_press(press)
                .label(move || format!("{}，{}", title, value()))
                .disabled(move || self.busy.get())
        };
        let id = if setting == Setting::Navigation && self.shell.family == UiFamily::Phone {
            "settings-navigation"
        } else {
            setting.id()
        };
        settings::row(
            ctx,
            id,
            self.setting_target(setting),
            move || self.highlight.get() == Some(setting),
            show_divider,
            row,
        )
    }

    fn setting_help(self, setting: Setting, input: InputMode) -> (bool, kit::controls::RowNote) {
        let unavailable = matches!(setting, Setting::Search(_))
            && self
                .shell
                .preferences
                .with_untracked(|p| p.search.is_none());
        let note = if unavailable {
            kit::controls::RowNote::Subtitle(Some("未能读取搜索偏好，请重新启动后重试。".into()))
        } else {
            match setting.description(input) {
                "" => kit::controls::RowNote::Subtitle(None),
                help => kit::controls::RowNote::Help(setting.id(), help),
            }
        };
        (unavailable, note)
    }

    fn checked(self, setting: Setting) -> bool {
        if let Setting::Message(messages::Item::Toggle(key)) = setting {
            self.messages.checked(key)
        } else {
            self.shell
                .preferences
                .with(|prefs| setting.field(prefs).selected() == 1)
        }
    }

    fn setting_target(self, setting: Setting) -> ElementRef {
        let target = reveal_focused(self.shell.ui_ctx, move || {
            self.focused(FocusArea::Item(setting))
        });
        effect(move || {
            if self.highlight.get() == Some(setting) {
                target.reveal(
                    RevealOptions::default()
                        .vertical(ScrollAlignment::Center)
                        .animated(false),
                );
            }
        });
        target
    }

    fn focused(self, area: FocusArea) -> bool {
        self.shell.keys.get()
            && !self.rail.focused()
            && self.focus.get() == area
            && self.overlay.get().is_none()
    }

    fn inline_choices(self, setting: Setting) -> bool {
        !self.shell.tv
            && matches!(
                setting,
                Setting::ThemeMode
                    | Setting::NightTheme
                    | Setting::DayTheme
                    | Setting::Density
                    | Setting::Visual(Visual::Colors)
                    | Setting::Source
                    | Setting::CaptionPosition
                    | Setting::Skip
                    | Setting::TrackButtons
                    | Setting::Remember
                    | Setting::ProgressStyle
                    | Setting::PreferredCodec
            )
    }

    fn focus_item(self, setting: Setting) {
        self.highlight.set(None);
        self.focus.set(FocusArea::Item(setting));
    }

    fn back(self, close: impl Fn()) {
        match route_surface(self.overlay.get_untracked(), self.busy.get_untracked()) {
            SurfaceAction::Delegated | SurfaceAction::BlockedByBusy => {}
            SurfaceAction::Overlay(overlay) => match overlay {
                Overlay::Keyboard(_) | Overlay::Picker(_) => self.close_overlay(),
                Overlay::Messages(_) => self.message_back(),
                Overlay::Cloud => self.cloud_back(),
                Overlay::Confirm(_) => self.confirm_action(false),
                Overlay::Folders => self.close_folders(),
                Overlay::Text(_) => self.close_text(),
                Overlay::Search => self.close_search(),
                Overlay::Navigation => self.navigation_back(),
                Overlay::Feed => self.feed.back(|| self.close_overlay()),
                Overlay::Rules => self.rules.back(),
                Overlay::Account | Overlay::Shortcuts => {}
            },
            SurfaceAction::Base => {
                if self.rail.key("back", false) {
                    return;
                }
                if let Category::Detail(detail) = self.category.get_untracked() {
                    self.leave_detail(detail);
                } else {
                    close();
                }
            }
        }
    }

    fn settings_error(self, error: RequestError) {
        self.message.set(match error {
            RequestError::Unavailable(message) | RequestError::Retryable(message) => message,
            _ => describe(&error),
        });
    }

    fn persist(self, prefs: Preferences) {
        self.persist_then(prefs, move || {
            if matches!(self.overlay.get_untracked(), Some(Overlay::Picker(_))) {
                self.close_overlay();
            }
        });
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
                    if self.category.get_untracked() == Category::Detail(Detail::Cache) {
                        self.network
                            .enter(self.shell, self.category.get_untracked());
                    }
                    self.message.set("已保存".into());
                    saved();
                }
                Err(error) => {
                    self.shell.preferences.set(client.preferences());
                    match self.overlay.get_untracked() {
                        Some(Overlay::Picker(_)) => self.close_overlay(),
                        Some(Overlay::Text(_)) => self.text.error.set("保存失败，请重试".into()),
                        Some(
                            Overlay::Navigation
                            | Overlay::Confirm(_)
                            | Overlay::Folders
                            | Overlay::Cloud
                            | Overlay::Messages(_)
                            | Overlay::Keyboard(_)
                            | Overlay::Shortcuts
                            | Overlay::Account
                            | Overlay::Search
                            | Overlay::Rules
                            | Overlay::Feed,
                        )
                        | None => {}
                    }
                    self.settings_error(error);
                }
            }
        });
    }

    fn activate(self, setting: Setting) {
        if self.busy.get_untracked() {
            return;
        }
        match setting {
            Setting::CdnVideo => return self.edit_text(setting),
            Setting::CdnStart => return self.test_cdn(),
            Setting::CacheUsage => {
                return self
                    .network
                    .enter(self.shell, Category::Detail(Detail::Cache));
            }
            Setting::CloudRefresh
            | Setting::CloudCopy
            | Setting::CloudRemove
            | Setting::CloudUpload => return self.open_cloud(setting),
            Setting::Visual(item) if self.visual_action(item) => return,
            Setting::CopyInfo => return self.copy_info(),
            Setting::Repository | Setting::Feedback => return self.open_project(setting),
            Setting::SponsorCheck => return self.check_sponsor(),
            Setting::SponsorMinimum | Setting::SponsorServer => return self.edit_text(setting),
            Setting::ClearCache => return self.ask(Confirm::Cache),
            Setting::ClearSearch => return self.ask(Confirm::SearchHistory),
            Setting::LocalHistory => return self.rail.open_history(),
            Setting::OfflineMedia => return self.rail.select(Primary::Downloads),
            Setting::Reset => return self.ask(Confirm::Reset),
            Setting::ResetKeys => return self.ask(Confirm::Bindings),
            Setting::Binding(action, _) => return self.bind(action, None),
            Setting::Import | Setting::Export => return self.document(setting),
            Setting::WebCheck | Setting::WebUpload | Setting::WebRestore => {
                return self.transfer(setting);
            }
            Setting::WebAddress | Setting::WebUser | Setting::WebPassword => {
                return self.edit_text(setting);
            }
            Setting::Message(item) => return self.message_item(item),
            Setting::Space(section) => {
                if let Some(uid) = self.accounts.main() {
                    self.rail.open_space(uid, section);
                } else {
                    self.open_overlay(Overlay::Account);
                }
                return;
            }
            Setting::FavoriteFolder => return self.open_folders(),
            Setting::More(Detail::Navigation) if self.shell.family == UiFamily::Phone => {
                return self.open_navigation();
            }
            Setting::More(detail) => return self.select(Category::Detail(detail)),
            Setting::Order(group) => return self.open_order(group),
            Setting::Width(side) => return self.open_width(side),
            Setting::CardWidth(_)
            | Setting::Filter(_)
            | Setting::CommentWords
            | Setting::PostWords
            | Setting::Rates => {
                return self.edit_text(setting);
            }
            Setting::Blocked(kind) => return self.block_item(kind, false),
            Setting::AddBlock(kind) => return self.block_item(kind, true),
            _ => {}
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
            self.open_overlay(Overlay::Account);
            return;
        }
        if setting == Setting::Shortcuts {
            self.open_overlay(Overlay::Shortcuts);
            return;
        }
        if setting == Setting::Navigation {
            self.open_navigation();
            return;
        }
        if setting == Setting::Feed {
            self.close_overlay();
            self.feed.show(0);
            self.open_overlay(Overlay::Feed);
            return;
        }
        if setting == Setting::Rules {
            self.close_overlay();
            self.rules.show();
            return;
        }
        let prefs = self.shell.preferences.get_untracked();
        match setting.field(&prefs) {
            Field::Switch(checked, _) => self.persist(setting.apply(&prefs, usize::from(!checked))),
            Field::Menu { selected, .. } => {
                self.choice.set(selected);
                self.open_overlay(Overlay::Picker(setting));
            }
            Field::Link(_) => {}
        }
    }

    fn adjust(self, setting: Setting, forward: bool) {
        let prefs = self.shell.preferences.get_untracked();
        let field = setting.field(&prefs);
        if matches!(field, Field::Link(_)) || setting == Setting::Remember {
            if forward {
                self.activate(setting);
            }
            return;
        }
        if matches!(field, Field::Switch(..)) {
            return self.activate(setting);
        }
        let count = field.count();
        let current = field.selected();
        if count > 0 {
            let choice = if forward {
                (current + 1) % count
            } else {
                (current + count - 1) % count
            };
            self.choose_option(setting, choice);
        }
    }

    fn key(self, key: &str, close: impl Fn()) {
        self.shell.note_key_event(key);
        match route_surface(self.overlay.get_untracked(), self.busy.get_untracked()) {
            SurfaceAction::Delegated | SurfaceAction::BlockedByBusy => {}
            SurfaceAction::Overlay(overlay) => match overlay {
                Overlay::Keyboard(_) => self.binding_key(key),
                Overlay::Messages(_) => self.message_key(key),
                Overlay::Cloud => self.cloud_key(key),
                Overlay::Confirm(_) => {
                    crate::kit::sheet::confirmation_key(key, self.yes, move |yes| {
                        self.confirm_action(yes)
                    });
                }
                Overlay::Folders => self.folder_key(key),
                Overlay::Text(setting) => self.text_key(setting, key),
                Overlay::Search => self.search_key(key),
                Overlay::Navigation => self.navigation_key(key),
                Overlay::Feed => self.feed.key(key, || self.close_overlay()),
                Overlay::Rules => self.rules.key(key),
                Overlay::Picker(setting) => {
                    if key == "back" {
                        self.close_overlay();
                        return;
                    }
                    let count = self
                        .shell
                        .preferences
                        .with_untracked(|p| setting.field(p).count());
                    let selected = self.choice.get_untracked();
                    match key {
                        "up" | "left" => self.choice.set(selected.saturating_sub(1)),
                        "down" | "right" => self.choice.set((selected + 1).min(count - 1)),
                        "ok" => self.choose_option(setting, selected),
                        _ => {}
                    }
                    self.choices.scroll_to_index(
                        self.choice.get_untracked() as u32,
                        Percentage(0.5),
                        px(0.),
                        false,
                    );
                }
                Overlay::Account | Overlay::Shortcuts => {}
            },
            SurfaceAction::Base => {
                if key == "back" {
                    self.back(close);
                    return;
                }
                let focus = self.focus.get_untracked();
                if self.rail.key(key, focus == FocusArea::Back) {
                    return;
                }
                if self.large_key(key, focus) {
                    return;
                }
                match (focus, key) {
                    (FocusArea::Back, "ok") => self.back(close),
                    (FocusArea::Item(item), "left" | "right") => self.adjust(item, key == "right"),
                    (FocusArea::Item(item), "ok" | "toggle") => self.activate(item),
                    _ => {}
                }
            }
        }
    }

    fn move_item(self, item: Setting, key: &str, items: &[Setting], above: FocusArea) {
        if let Some(target) = settings::neighbor(items, item, key) {
            self.focus_item(target)
        } else if key == "up" && items.first() == Some(&item) {
            self.focus.set(above)
        }
    }

    fn dialog(self, setting: Setting) -> View {
        let ctx = self.shell.ui_ctx;
        let Field::Menu {
            labels, selected, ..
        } = self.shell.preferences.with_untracked(|p| setting.field(p))
        else {
            return view();
        };
        let count = labels.len();
        let labels = stored(labels);
        let dismiss = move || {
            self.shell.note_touch_input();
            self.dismiss_overlay();
        };

        let rows = settings::choice_list(
            ctx,
            labels,
            selected,
            self.choice,
            move || !self.busy.get(),
            move |index| {
                self.shell.note_touch_input();
                self.choice.set(index);
                self.choose_option(setting, index);
            },
            move |at, row| {
                row.children(
                    personal::has_swatch(setting)
                        .then(|| self.swatch(setting, move || Some(at.index()))),
                )
                .bind_test_id(move || format!("setting-choice-{}", at.index()))
            },
        )
        .element_ref(&self.choices)
        .content_padding_x(px(tokens::space::SM))
        .content_padding_y(px(tokens::space::SM))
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
            Setting::Quality
                .apply(
                    &original,
                    VideoQuality::ALL
                        .iter()
                        .position(|v| *v == VideoQuality::P720)
                        .unwrap()
                        + 1
                )
                .quality,
            VideoQualityPreference::Fixed(VideoQuality::P720)
        );
        let private = Setting::Remember.apply(&original, 1);
        assert!(!private.remember());
        assert_eq!(private.history_mode, HistoryMode::Paused);
        assert_eq!(private.quality, original.quality);
        assert_eq!(private.rate_percent, original.rate_percent);
        assert_eq!(Setting::Skip.apply(&original, 99), original);
        for setting in Category::PHONE
            .into_iter()
            .flat_map(|cat| cat.items(Experience::Phone))
        {
            for choice in 0..setting.field(&original).count() {
                let edited = setting.apply(&original, choice);
                assert_eq!(setting.field(&edited).selected(), choice);
                if setting == Setting::Visual(Visual::Colors) && choice != 0 {
                    assert_eq!(
                        edited.normalized().appearance.source,
                        mobile_client::preferences::appearance::Source::Preset
                    );
                } else {
                    assert_eq!(edited.clone().normalized(), edited);
                }
            }
        }
    }

    #[test]
    fn overlay_routing_enforces_uniform_busy_gating_and_single_active_surface() {
        let managed = [
            Overlay::Picker(Setting::Quality),
            Overlay::Navigation,
            Overlay::Confirm(Confirm::Reset),
            Overlay::Folders,
            Overlay::Cloud,
            Overlay::Messages(messages::Item::Words),
            Overlay::Keyboard(ui_model::shortcuts::Shortcut::Mute),
            Overlay::Text(Setting::Proxy),
            Overlay::Search,
            Overlay::Rules,
            Overlay::Feed,
        ];
        for overlay in managed {
            assert!(!overlay.delegates_events(), "{overlay:?}");
            assert_eq!(
                route_surface(Some(overlay), false),
                SurfaceAction::Overlay(overlay)
            );
            assert_eq!(
                route_surface(Some(overlay), true),
                SurfaceAction::BlockedByBusy
            );
        }

        for delegated in [Overlay::Account, Overlay::Shortcuts] {
            assert!(delegated.delegates_events(), "{delegated:?}");
            assert_eq!(
                route_surface(Some(delegated), false),
                SurfaceAction::Delegated
            );
            assert_eq!(
                route_surface(Some(delegated), true),
                SurfaceAction::Delegated
            );
        }

        assert_eq!(route_surface(None, false), SurfaceAction::Base);
        assert_eq!(route_surface(None, true), SurfaceAction::BlockedByBusy);
    }
}
