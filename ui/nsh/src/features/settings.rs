mod accounts;
mod backup;
mod blocks;
mod cdn;
mod cloud;
mod details;
mod diagnostics;
pub(crate) mod feed;
mod fields;
mod large_screen;
mod messages;
mod navigation;
mod network;
mod numeric;
mod personal;

mod preview;
mod rates;
mod rules;
mod search;
mod sponsor;
mod switches;
mod updates;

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
use nsh_client::comments::Control;
use nsh_client::preferences::{
    CAPTION_SCALES, CaptionPosition, CardDensity, CardList, HOLD_RATES, HistoryMode, Preferences,
    SKIP_SECONDS, format_rate,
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
    tokens::{self, ControlScale, TypeScale},
};
use media_core::playback::{HoldRate, SubtitlePolicy};
use nsh_core::element::ClipboardWrite;
use ui_model::playlist::END_BEHAVIORS;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Category {
    Playback,
    Appearance,
    Danmaku,
    Subtitles,
    System,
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

const FILTERS: Group = (
    "过滤与屏蔽",
    &[
        Setting::Comment(Control::Weight),
        Setting::Comment(Control::Merge),
        Setting::Comment(Control::Subjects),
        Setting::Rules,
        Setting::More(Detail::Cloud),
    ],
);
const TYPES: Group = (
    "弹幕类型",
    &[
        Setting::Comment(Control::Scroll),
        Setting::Comment(Control::Top),
        Setting::Comment(Control::Bottom),
        Setting::Comment(Control::Colored),
        Setting::Comment(Control::Advanced),
    ],
);
const CAPTION_STYLE: Group = (
    "样式与预览",
    &[
        Setting::CaptionScale,
        Setting::FullscreenScale,
        Setting::CaptionOpacity,
        Setting::Typography,
        Setting::CaptionWeight,
        Setting::CaptionOutline,
        Setting::CaptionSide,
        Setting::CaptionInset,
    ],
);

impl Category {
    #[cfg(test)]
    const PHONE: [Self; 7] = [
        Self::Playback,
        Self::Appearance,
        Self::Detail(Detail::Danmaku),
        Self::Detail(Detail::Captions),
        Self::Detail(Detail::Player),
        Self::Detail(Detail::Skipping),
        Self::System,
    ];

    fn title(self) -> &'static str {
        match self {
            Self::Playback => "播放",
            Self::Appearance => "外观与导航",
            Self::Danmaku => "弹幕与屏蔽",
            Self::Subtitles => "字幕设置",
            Self::System => self.page().category().label(),
            Self::Content => "内容",
            Self::Accounts => "账号",
            Self::Detail(page) => page.info().1,
        }
    }

    fn groups(self, experience: Experience) -> &'static [Group] {
        use Setting::*;
        match self {
            Self::Detail(page) => page.groups(),
            Self::Playback if experience == Experience::Phone => &[
                ("播放", &[Autoplay, Muted, EndBehavior, Rate, Hold, Skip]),
                ("画质与音质", &[SuperResolution, AudioQualityChoice]),
                (
                    "弹幕与字幕",
                    &[
                        Comment(Control::Enabled),
                        More(Detail::Danmaku),
                        SubtitlePolicy,
                        More(Detail::Captions),
                    ],
                ),
                ("其他", &[More(Detail::Skipping), More(Detail::Player)]),
            ],
            Self::Playback => {
                const QUALITY: Group = (
                    "画质与音质",
                    &[
                        Quality,
                        CellularQuality,
                        LiveQualityChoice,
                        AudioQualityChoice,
                        More(Detail::Engine),
                        More(Detail::Decoding),
                    ],
                );
                const PLAYBACK: Group = (
                    "播放与交互",
                    &[
                        Autoplay,
                        Muted,
                        EndBehavior,
                        WatchLaterAutoRemove,
                        Rate,
                        Hold,
                        Rates,
                        Skip,
                        More(Detail::Interaction),
                    ],
                );
                const AUDIO: Group = ("音量与同步", &[VolumeBalance, AudioDelay]);
                const SYSTEM: Group = (
                    "系统音频与媒体控制",
                    &[PauseDisconnect, SystemControls, PrivateTitle, TrackButtons],
                );
                if experience == Experience::Tv {
                    &[
                        QUALITY,
                        PLAYBACK,
                        AUDIO,
                        (
                            "自动跳过",
                            &[
                                Credits(PgcKind::Opening),
                                Credits(PgcKind::Ending),
                                SponsorEnabled,
                            ],
                        ),
                        SYSTEM,
                    ]
                } else {
                    &[
                        QUALITY,
                        ("画面增强", &[SuperResolution]),
                        PLAYBACK,
                        (
                            "自动跳过",
                            &[
                                Credits(PgcKind::Opening),
                                Credits(PgcKind::Ending),
                                More(Detail::Sponsor),
                            ],
                        ),
                        SYSTEM,
                    ]
                }
            }
            Self::Appearance if experience == Experience::Tv => {
                &[("外观与启动", &[FontSize, Navigation])]
            }
            Self::Appearance => personal::GROUPS,
            Self::Danmaku => &[
                (
                    "弹幕设置",
                    &[
                        Comment(Control::Enabled),
                        Comment(Control::Opacity),
                        Comment(Control::Area),
                    ],
                ),
                (
                    "显示效果",
                    &[
                        Comment(Control::Style),
                        More(Detail::Typeface),
                        More(Detail::Motion),
                    ],
                ),
                FILTERS,
                TYPES,
            ],
            Self::Subtitles => &[
                ("字幕策略", &[SubtitlePolicy, CaptionPosition, DragCaptions]),
                CAPTION_STYLE,
            ],
            Self::System => &[
                ("网络与下载", &[Proxy, WifiOnlyDownload]),
                (
                    "存储与数据",
                    &[
                        More(Detail::Cache),
                        OfflineMedia,
                        ClearOfflineFiles,
                        More(Detail::Records),
                        Remember,
                        ClipboardLinks,
                    ],
                ),
                ("备份与恢复", &[More(Detail::Backup), More(Detail::WebDav)]),
                (
                    "关于与更新",
                    &[
                        AppUpdate,
                        UpdateChannel,
                        AutoCheckUpdates,
                        SupportLinks,
                        Shortcuts,
                        More(Detail::Diagnostics),
                    ],
                ),
                ("重置", &[Reset, ClearAllData]),
            ],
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
                        More(Detail::Video),
                        More(Detail::Comments),
                        More(Detail::Posts),
                        More(Detail::Blacklist),
                    ],
                ),
            ],
            Self::Accounts if experience == Experience::Tv => &[
                ("家庭成员与账号", &[ManageAccounts]),
                ("记录与同步", &[Remember, WatchSync]),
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
                        Space(nsh_client::creator::Section::Profile),
                        Space(nsh_client::creator::Section::Privacy),
                        Space(nsh_client::creator::Section::Security),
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
    Shortcuts,
    Account(account::Entry),
    AccountAction,
    AccountPurpose,
    AccountRemove,
    Text(Setting),
    Search,
    Rules,
    Feed,
    ErrorLog,
}

impl Overlay {
    fn delegates_events(self) -> bool {
        match self {
            Self::Account(_) | Self::Shortcuts => true,
            Self::Picker(_)
            | Self::Navigation
            | Self::Confirm(_)
            | Self::Folders
            | Self::Cloud
            | Self::Messages(_)
            | Self::AccountAction
            | Self::AccountPurpose
            | Self::AccountRemove
            | Self::Text(_)
            | Self::Search
            | Self::Rules
            | Self::Feed
            | Self::ErrorLog => false,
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CopyStatus {
    Copied,
    Failed,
}

#[derive(Clone, Copy)]
struct Editor {
    rail: PageRail,
    shell: Shell,
    defaults: Stored<Preferences>,
    overlay: Signal<Option<Overlay>>,
    rules: rules::Rules,
    feed: feed::Panel,
    navigation: navigation::Panel,
    category: Signal<Category>,
    viewing: Stored<ui_model::settings::SettingsSection>,
    anchors: Stored<std::collections::BTreeMap<&'static str, ElementRef>>,
    picker_refresh: Signal<()>,
    accounts: accounts::Panel,
    network: network::Panel,
    diagnostics: diagnostics::Panel,
    cdn: cdn::Panel,
    messages: messages::Panel,
    effects: Signal<bool>,
    typography: Signal<bool>,
    visuals: Memo<nsh_client::preferences::appearance::Local>,
    colors: Memo<nsh_client::preferences::appearance::Source>,
    system_controls: Memo<bool>,
    custom_buffers: Memo<bool>,
    backup: backup::Panel,
    cloud: cloud::Panel,
    yes: Signal<bool>,
    search: search::Search,
    offset: Stored<Points>,
    origins: Stored<Vec<(Category, Points)>>,
    restore: Task,
    text: TextEdit,
    rates: Signal<Vec<u16>>,
    highlight: Signal<Option<Setting>>,
    focus: Signal<FocusArea>,
    choice: Signal<usize>,
    busy: Signal<bool>,
    message: Signal<String>,
    copied: Signal<Option<(Setting, CopyStatus)>>,
    copy_task: Task,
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
        defaults: stored(Preferences::default()),
        overlay,
        rules: rules::Rules::new(shell, overlay),
        feed: feed::Panel::new(shell),
        navigation: navigation::Panel::new(shell),
        category: signal(Category::Playback),
        viewing: stored(ui_model::settings::SettingsSection::Playback),
        anchors: stored(Default::default()),
        picker_refresh: signal_with((), SignalEquals::Never),
        accounts: accounts::Panel::new(shell),
        network: network::Panel::new(),
        diagnostics: diagnostics::Panel::new(),
        cdn: cdn::Panel::new(shell),
        messages: messages::Panel::new(shell),
        effects: signal(true),
        typography: signal(false),
        visuals: computed(move || shell.preferences.with(|p| p.visuals)),
        colors: computed(move || shell.preferences.with(|p| p.appearance.source)),
        system_controls: computed(move || shell.preferences.with(|p| p.system_media.enabled)),
        custom_buffers: computed(move || shell.preferences.with(Preferences::has_custom_buffers)),
        backup: backup::Panel::new(),
        cloud: cloud::Panel::new(shell),
        yes: signal(false),
        search: search::Search::new(),
        offset: stored(px(0.)),
        origins: stored(Vec::new()),
        restore: Task::new(),
        text: TextEdit::new(),
        rates: signal(Vec::new()),
        highlight: signal(None),
        focus: signal(FocusArea::Item(Setting::Quality)),
        choice: signal(0),
        busy,
        message: signal(String::new()),
        copied: signal(None),
        copy_task: Task::new(),
        list: element_ref(),
        choices: element_ref(),
        save: Task::new(),
    }
}

fn format_settings_error(error: RequestError) -> String {
    match error {
        RequestError::Unavailable(message) | RequestError::Retryable(message) => message,
        _ => describe(&error),
    }
}

fn save_preferences(
    shell: Shell,
    save: Task,
    busy: Signal<bool>,
    message: Signal<String>,
    prefs: Preferences,
    on_saved: impl FnOnce() + 'static,
    on_error: impl FnOnce() + 'static,
) {
    if busy.get_untracked() {
        return;
    }
    busy.set(true);
    message.set(String::new());
    let client = shell.client.get();
    let expected = shell.preferences.get_untracked();
    save.start(async move {
        let result = client.update_preferences(expected, prefs.clone()).await;
        busy.set(false);
        match result {
            Ok(()) => {
                shell.preferences.set(prefs.normalized());
                message.set("已保存".into());
                on_saved();
            }
            Err(error) => {
                shell.preferences.set(client.preferences());
                on_error();
                message.set(format_settings_error(error));
            }
        }
    });
}

pub(super) fn recording(shell: Shell, close: impl Fn() + Copy + 'static) -> View {
    use crate::picker::{Choice, Picker};
    let busy = signal(false);
    let message = signal(String::new());
    let save = Task::new();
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
        if !busy.get_untracked() {
            close()
        }
    };
    let choose = move |i| {
        let mut prefs = shell.preferences.get_untracked();
        if let Some(&mode) = HistoryMode::ALL.get(i) {
            prefs.history_mode = mode;
        }
        save_preferences(shell, save, busy, message, prefs, close, || {});
    };
    shell.on_key(move |key| picker.key(key, back, choose));
    on_back_press(move || {
        back();
        true
    });
    view()
        .absolute()
        .inset_0()
        .child(picker.view(back, choose))
        .child(when(
            move || !message.get().is_empty(),
            move || {
                view()
                    .absolute()
                    .bottom(px(12.))
                    .w_full()
                    .items_center()
                    .child(text(move || message.get()).text_color(tokens::INK))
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
    let viewing_page = |category| match category {
        Category::Danmaku if shell.family == UiFamily::Phone => Category::Detail(Detail::Danmaku),
        Category::Subtitles if shell.family == UiFamily::Phone => {
            Category::Detail(Detail::Captions)
        }
        _ => category,
    };
    if browser.is_none() {
        editor.select(viewing_page(Category::Danmaku));
    } else if shell.policy_untracked().is_tablet() && shell.caps.secure_storage {
        editor.select(Category::Accounts);
    }
    let root = if browser.is_none() {
        crate::kit::transition::page(shell.ui_ctx)
    } else {
        view()
    }
    .size_full();
    #[cfg(feature = "screenshots")]
    let root = if let Some(route) = shell.screenshot_route.get() {
        let category = match route.as_str() {
            "settings-account" if shell.caps.secure_storage => Some(Category::Accounts),
            "settings-appearance" => Some(Category::Appearance),
            "settings-playback" => Some(Category::Playback),
            "settings-danmaku" => Some(viewing_page(Category::Danmaku)),
            "settings-subtitles" => Some(viewing_page(Category::Subtitles)),
            "settings-content" => Some(Category::Content),
            "settings-system" => Some(Category::System),
            "settings-keys" if shell.supports_shortcuts() => Some(Category::System),
            "settings-cache" => Some(Category::Detail(Detail::Cache)),
            _ => None,
        };
        if let Some(category) = category {
            editor.select(category);
            if route == "settings-keys" {
                editor.activate(Setting::Shortcuts);
            }
        }
        let valid = category == Some(editor.category.get_untracked());
        super::feed::screenshots::report(root, move || if valid { "ready" } else { "error" })
    } else {
        root
    };
    editor.observe_accounts();
    shell.on_key(move |key| {
        if lifecycle() != Lifecycle::Background && !editor.overlay_delegates_events() {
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

    editor.observe_messages();
    let ctx = shell.ui_ctx;

    root.test_id("settings")
        .bg(tokens::BG)
        .child(crate::theme::local::wallpaper())
        .child(
            view()
                .flex_1()
                .flex_col()
                .map(crate::kit::transition::reveal(
                    ctx,
                    move || match editor.overlay.get() {
                        Some(Overlay::Account(entry)) => entry != account::Entry::Authorize,
                        Some(Overlay::Rules) => true,
                        _ => false,
                    },
                    move || editor.overlay.get().is_some(),
                ))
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
                    view()
                        .flex_1()
                        .flex_row()
                        .min_w_0()
                        .child(editor.categories(false)),
                    crate::kit::navigation::actions()
                        .child((shell.family == UiFamily::LargeScreen).then(|| {
                            text(move || editor.status())
                                .max_w(move || px(ctx.get().safe_width() * 0.35))
                                .text_size(move || {
                                    px(TypeScale::for_distance(ctx.get().distance).meta)
                                })
                                .text_color(tokens::MUTED)
                                .number_of_lines(1)
                        }))
                        .child(editor.search_button()),
                ))
                .child(match shell.family {
                    UiFamily::Phone => editor
                        .settings_body()
                        .pl(move || px(ctx.get().safe_area.left))
                        .pr(move || px(ctx.get().safe_area.right)),
                    UiFamily::LargeScreen => editor.rail.body(
                        ctx,
                        settings::shell(None, editor.settings_body()),
                        move || matches!(editor.overlay.get(), Some(Overlay::Account(_))),
                    ),
                }),
        )
        .child((shell.family == UiFamily::Phone).then(|| editor.phone_status()))
        .child(dynamic(move || {
            editor.overlay.get().map(|overlay| {
                if matches!(overlay, Overlay::Picker(_)) {
                    editor.picker_refresh.get();
                }
                untracked(|| editor.overlay_view(overlay, browser))
            })
        }))
}

fn should_stack_setting(
    tv: bool,
    setting: Setting,
    usable: f32,
    has_wallpaper: bool,
    label_w: f32,
    control_width: f32,
) -> bool {
    if tv {
        return false;
    }
    if usable < 296. {
        return true;
    }
    if setting == Setting::Visual(Visual::Wallpaper) {
        return usable < 460. && has_wallpaper;
    }
    if personal::has_swatch(setting) && usable < 460. {
        return true;
    }
    label_w + 10. + control_width > usable
}

impl Editor {
    fn status(self) -> String {
        if self.busy.get() {
            "正在处理…".to_owned()
        } else {
            self.message.get()
        }
    }

    fn phone_status(self) -> impl IntoElement {
        let ctx = self.shell.ui_ctx;
        dynamic(move || {
            let message = self.status();
            if message.is_empty() {
                return None;
            }
            let visible = signal(true);
            if !self.busy.get_untracked() {
                spawn(async move {
                    timer(std::time::Duration::from_secs(3)).await;
                    visible.set(false);
                });
            }
            Some(
                view()
                    .absolute()
                    .inset_0()
                    .items_center()
                    .justify_end()
                    .pb(move || {
                        px(ctx.get().overscan_padding().bottom.max(keyboard_height().0)
                            + tokens::space::LG)
                    })
                    .pointer_events(PointerEvents::None)
                    .child(when(
                        move || visible.get() && self.overlay.get().is_none(),
                        move || ui_nsh_widgets::status::toast(ctx, message.clone()),
                    )),
            )
        })
    }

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
            Some(Overlay::AccountAction | Overlay::AccountPurpose | Overlay::AccountRemove) => {
                self.accounts.reset_account_overlays()
            }
            Some(Overlay::Cloud) => self.cloud.reset(),
            Some(Overlay::Messages(_)) => self.messages.reset(),
            Some(Overlay::Navigation) => self.navigation.reset(),
            Some(Overlay::Confirm(_)) => self.backup.clear_candidate(),
            Some(Overlay::ErrorLog) => self.diagnostics.reset_viewer(),
            Some(
                Overlay::Picker(_)
                | Overlay::Shortcuts
                | Overlay::Account(_)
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
            Overlay::Shortcuts => {
                super::shortcuts::help(self.shell, move || self.close_overlay()).into_element()
            }
            Overlay::Account(entry) => {
                account::entry_page(self.shell, browser, entry, self.message, move || {
                    self.close_overlay()
                })
                .into_element()
            }
            Overlay::AccountAction => self.account_action_view().into_element(),
            Overlay::AccountPurpose => self.account_purpose_view().into_element(),
            Overlay::AccountRemove => self.account_remove_view().into_element(),
            Overlay::Text(setting) => self.text_dialog(setting).into_element(),
            Overlay::Search => self.search_view().into_element(),
            Overlay::Rules => self.rules.view().into_element(),
            Overlay::Feed => self.feed.view(move || self.close_overlay()).into_element(),
            Overlay::ErrorLog => self.error_log_view().into_element(),
        }
    }
    fn visible(self, setting: Setting) -> bool {
        self.available(self.category.get_untracked(), setting)
            && (!setting.precise_caption() || self.typography.get())
            && (!matches!(setting, Setting::Visual(item) if item.effect()) || self.effects.get())
    }

    fn available(self, page: Category, setting: Setting) -> bool {
        match setting {
            Setting::More(
                Detail::Badges
                | Detail::Inbox
                | Detail::Keywords
                | Detail::Video
                | Detail::Comments
                | Detail::Posts
                | Detail::Blacklist
                | Detail::Sponsor
                | Detail::Interaction
                | Detail::Navigation,
            ) => !self.shell.tv,
            Setting::More(Detail::Backup) | Setting::Export | Setting::Import => {
                self.shell.caps.local_backup
            }
            Setting::Proxy => self.shell.caps.network_proxy,
            Setting::ErrorLog | Setting::ClearErrorLog => self.shell.caps.error_log,
            Setting::ClearAllData => self.shell.caps.clear_app_data,
            Setting::AppUpdate | Setting::UpdateChannel | Setting::AutoCheckUpdates => {
                self.shell.caps.update_check
            }
            Setting::Badge(_)
            | Setting::CdnVideo
            | Setting::CdnStart
            | Setting::Rules
            | Setting::Exempt
            | Setting::Related
            | Setting::Filter(_)
            | Setting::CommentWords
            | Setting::Commercial
            | Setting::Description
            | Setting::MentionLimit
            | Setting::MentionsOnly
            | Setting::PostWords
            | Setting::CommercialPost
            | Setting::Attachment(_)
            | Setting::SponsorMinimum
            | Setting::SponsorServer
            | Setting::SponsorCheck
            | Setting::SponsorUserId
            | Setting::SponsorRegenerateUserId
            | Setting::Community(_)
            | Setting::Density
            | Setting::FoldLines
            | Setting::ThemeMode
            | Setting::WebUpload => !self.shell.tv,

            Setting::Order(navigation::Group::PhoneBar) => self.shell.family == UiFamily::Phone,
            Setting::Order(navigation::Group::Tabs | navigation::Group::Rail)
            | Setting::Width(_) => self.shell.policy_untracked().is_tablet(),

            Setting::MineStart | Setting::DynamicsStart => {
                self.shell.policy_untracked().is_tablet() && self.shell.caps.secure_storage
            }
            Setting::SearchStart
            | Setting::LiveStart
            | Setting::AnimeStart
            | Setting::FilmStart => self.shell.policy_untracked().is_tablet(),
            Setting::RecordSent | Setting::CheckVisibility => {
                !self.shell.tv && self.shell.caps.secure_storage
            }
            Setting::QuickFavorite
            | Setting::FavoriteFolder
            | Setting::WatchSync
            | Setting::More(Detail::Cloud)
            | Setting::ManageAccounts => self.shell.caps.secure_storage,
            Setting::WatchLaterAutoRemove => self.shell.tv && self.shell.caps.secure_storage,
            Setting::Remember => page == Category::Accounts || !self.shell.caps.secure_storage,
            Setting::SupportLinks => !self.shell.tv,
            Setting::CopyInfo => self.shell.caps.clipboard,
            Setting::SponsorCopyUserId => !self.shell.tv && self.shell.caps.clipboard,
            Setting::CardWidth(_)
            | Setting::FoldDepth
            | Setting::EnterFullscreen
            | Setting::ExitFullscreen
            | Setting::ProgressStyle => self.shell.policy_untracked().is_tablet(),
            Setting::DragCaptions => self.shell.caps.caption_drag && !self.shell.tv,
            Setting::CellularQuality => !self.shell.tv,
            Setting::More(Detail::Engine) => self.shell.can_tune_buffers(),
            Setting::More(Detail::Decoding) => !self.shell.can_tune_buffers(),
            Setting::SuperResolution => !self.shell.tv,
            Setting::VolumeBalance => self.shell.can_balance_volume(),
            Setting::AudioDelay => true,
            Setting::VodSize | Setting::VodDuration | Setting::LiveSize | Setting::LiveDuration => {
                self.shell.can_tune_buffers()
            }
            Setting::ResetBuffers => self.shell.can_tune_buffers() && self.custom_buffers.get(),
            Setting::PauseDisconnect => self.shell.caps.audio_disconnect,
            Setting::SystemControls => self.shell.caps.system_media,
            Setting::ClipboardLinks => self.shell.supports_clipboard_links(),
            Setting::PrivateTitle | Setting::TrackButtons => {
                self.shell.caps.system_media && self.system_controls.get()
            }
            Setting::OfflineMedia => self.shell.caps.offline,
            Setting::WifiOnlyDownload => self.shell.caps.offline && !self.shell.tv,
            Setting::ClearOfflineFiles => {
                !self.shell.caps.offline && self.network.has_residual_offline()
            }
            Setting::Blocked(blocks::Kind::Platform)
            | Setting::AddBlock(blocks::Kind::Platform) => {
                !self.shell.tv && self.shell.caps.secure_storage
            }
            Setting::Blocked(_) | Setting::AddBlock(_) => !self.shell.tv,
            Setting::DayTheme | Setting::NightTheme | Setting::AccentColor => {
                !self.shell.tv
                    && self.colors.get() == nsh_client::preferences::appearance::Source::Preset
            }
            Setting::Visual(Visual::Seed | Visual::Random) => {
                !self.shell.tv
                    && self.colors.get() == nsh_client::preferences::appearance::Source::Generated
            }

            Setting::Visual(item) => !self.shell.tv && item.available(self.visuals.get()),
            Setting::Message(item) => {
                !self.shell.tv && self.messages.available(item, self.shell.tv)
            }
            Setting::Shortcuts => self.shell.supports_shortcuts(),
            Setting::Space(_) => {
                self.shell.caps.secure_storage && !self.shell.tv && self.rail.has_browser()
            }
            _ => true,
        }
    }

    fn detail_width(self) -> f32 {
        let ctx = self.shell.ui_ctx.get();
        let limit = if ctx.is_tv() {
            SETTINGS_WIDTH
        } else {
            tokens::space::SETTINGS_MAX_WIDTH
        };
        self.rail
            .content_width(ctx)
            .clamp(0., limit + 2. * tokens::space::XXL)
    }

    fn row_usable_width(self) -> f32 {
        let ctx = self.shell.ui_ctx.get();
        let width = self.detail_width();
        let inset = settings::detail_padding(width)
            + settings::row_padding(ctx)
            + ui_nsh_widgets::focus::focus_border_width(ctx);
        (width - 2. * inset).max(0.)
    }

    fn row_stacked(
        self,
        setting: Setting,
        title: &str,
        has_help: bool,
        control_width: f32,
    ) -> bool {
        if self.shell.tv {
            return false;
        }
        let ctx = self.shell.ui_ctx.get();
        let usable = self.row_usable_width();
        if usable < 296. {
            return true;
        }
        let scale = font_scale();
        let body = TypeScale::for_distance(ctx.distance).body * scale;
        let label_w = measure_text(&format!("400 {body}px sans-serif"), title).0
            + if has_help { 26. } else { 0. };
        should_stack_setting(
            self.shell.tv,
            setting,
            usable,
            self.visuals.get().wallpaper().is_some(),
            label_w,
            control_width,
        )
    }

    fn paired_folds(self) -> bool {
        self.shell.ui_ctx.get().is_tablet()
            && self.row_usable_width() >= 320. * font_scale().max(1.)
    }

    fn settings_group(self, cat: Category) -> View {
        let ctx = self.shell.ui_ctx;
        let input = ctx.get().input;
        let mut content = view().w_full().items_center();
        let group = |title: &'static str, items: &[Setting]| {
            if matches!(items, [Setting::FoldLines, Setting::FoldDepth]) && self.paired_folds() {
                let pair = view()
                    .w_full()
                    .flex_row()
                    .children(items.iter().map(|&item| {
                        view()
                            .flex_1()
                            .min_w_0()
                            .child(self.setting_row(item, input, false))
                    }));
                return settings::section(ctx, Some("评论折叠"), [pair], None, raised);
            }
            let switches = self.switches(title, items);
            let separate = items.len() - switches.map_or(0, |(_, fields)| fields.len());
            let rows = items[..separate]
                .iter()
                .copied()
                .enumerate()
                .map(|(i, setting)| self.setting_row(setting, input, i + 1 < items.len()));
            settings::section_with_aside(
                ctx,
                (separate > 0).then_some(title),
                self.group_reset(items),
                rows.chain(switches.map(|(name, fields)| self.switch_buttons(name, fields, input))),
                None,
                raised,
            )
        };
        if cat == Category::Accounts && ctx.get().is_tablet() {
            return self.tablet_accounts_view();
        }
        match cat {
            Category::Detail(Detail::Typeface | Detail::Danmaku) => {
                content = content.child(self.preview(false))
            }
            Category::Subtitles | Category::Detail(Detail::Captions) => {
                content = content.child(self.preview(true))
            }
            Category::Detail(Detail::Diagnostics) => content = content.child(self.diagnostics()),
            Category::Detail(Detail::WebDav) if self.shell.tv => {
                content = content.child(self.tv_synced_summary())
            }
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
        if cat == Category::Detail(Detail::Diagnostics) && !self.shell.tv {
            content = content.child(self.cdn_report());
        }
        content
    }

    fn setting_row(self, setting: Setting, input: InputMode, show_divider: bool) -> View {
        let ctx = self.shell.ui_ctx;
        let focused = move || self.focused(FocusArea::Item(setting));
        let anchor = element_ref();
        self.anchors.with(|refs| refs.insert(setting.id(), anchor));
        let title = match setting {
            Setting::Hold if self.shell.family == UiFamily::Phone => "长按倍速",
            Setting::Skip if self.shell.family == UiFamily::Phone => "快进快退",
            Setting::FoldLines if self.paired_folds() => "长评论",
            Setting::FoldDepth if self.paired_folds() => "树形回复",
            _ => setting.title(),
        };
        let (unavailable, note) = self.setting_help(setting, input);
        let press = move || {
            self.shell.note_touch_input();
            self.focus_item(setting);
            self.activate(setting);
        };
        let row_field = move |p: &Preferences| {
            let mut field = setting.field_for(p, self.shell.tv);
            if setting == Setting::Source
                && self.shell.family == UiFamily::Phone
                && let Field::Menu { labels, .. } = &mut field
            {
                for label in labels {
                    label.truncate(label.trim_end_matches('端').trim_end().len());
                }
            }
            field
        };
        let field = self.shell.preferences.with_untracked(row_field);
        let row = if setting == Setting::AppUpdate {
            self.app_update_row(focused)
        } else if setting == Setting::SupportLinks {
            self.support_links_row(focused)
        } else if matches!(field, Field::Switch(..)) {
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
                    Setting::SponsorRegenerateUserId => if prefs.sponsor.has_valid_user_id() {
                        "重新生成"
                    } else {
                        "立即生成"
                    }
                    .into(),
                    Setting::More(Detail::WebDav) if self.shell.tv => "只读同步".into(),
                    Setting::More(Detail::Interaction)
                        if self.shell.policy_untracked().is_tablet() =>
                    {
                        "全屏、控件与音量".into()
                    }
                    Setting::Typography => if self.typography.get() {
                        "收起"
                    } else {
                        "展开"
                    }
                    .into(),
                    Setting::More(Detail::Cache) => self.network.summary(false),
                    Setting::CacheUsage => self.network.summary(true),
                    Setting::ErrorLog => self.diagnostics.size_summary(),
                    Setting::OfflineMedia => self.network.media_summary(),
                    Setting::ClearOfflineFiles => self.network.residual_offline_summary(),
                    Setting::CloudRefresh | Setting::More(Detail::Cloud) => {
                        self.shell.cloud.summary()
                    }
                    Setting::WebAddress | Setting::WebUser | Setting::WebPassword => {
                        self.backup.summary(setting)
                    }
                    Setting::FavoriteFolder => self.accounts.folder(prefs),
                    Setting::Order(group) => group.summary(prefs, self.shell),
                    Setting::SponsorCopyUserId if !prefs.sponsor.has_valid_user_id() => {
                        "未生成".into()
                    }
                    Setting::CopyInfo | Setting::SponsorCopyUserId => match self.copied.get() {
                        Some((item, CopyStatus::Copied)) if item == setting => "已复制".into(),
                        Some((item, CopyStatus::Failed)) if item == setting => "复制失败".into(),
                        _ => String::new(),
                    },
                    _ => setting.value_for(prefs, self.shell.tv),
                })
            };
            let selector = matches!(field, Field::Menu { .. });
            let slider = !self.shell.tv && setting.slider() && field.count() > 1;
            let stepper = !self.shell.tv && setting.stepper() && field.count() > 1;
            let inline = selector && self.inline_choices(setting) && field.count() <= 4;
            let compact_slider = self.detail_width() < 560.;
            let has_help = matches!(note, kit::controls::RowNote::Help(..));
            let stacked = if slider {
                let control_w = setting.slider_style(compact_slider).width();
                self.row_stacked(setting, title, has_help, control_w)
            } else if stepper {
                let control_w = 190. * font_scale().max(1.);
                self.row_stacked(setting, title, has_help, control_w)
            } else if inline {
                let labels_now = match &field {
                    Field::Menu { labels, .. } => labels.as_slice(),
                    _ => &[],
                };
                let control_w = settings::segments_width(labels_now, personal::has_swatch(setting));
                self.row_stacked(setting, title, has_help, control_w)
            } else if setting == Setting::Visual(Visual::Wallpaper) {
                self.row_stacked(setting, title, has_help, 0.)
            } else {
                false
            };
            let mut trailing = if matches!(field, Field::Copy) {
                self.copy_indicator(setting)
            } else if setting == Setting::CacheUsage {
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(tokens::space::XS))
                    .child(
                        text(value)
                            .text_size(
                                move || px(TypeScale::for_distance(ctx.get().distance).label),
                            )
                            .text_color(tokens::MUTED)
                            .number_of_lines(1),
                    )
                    .child(dynamic(move || {
                        let size = ControlScale::for_distance(ctx.get().distance).icon * 0.78;
                        crate::style::icon(tokens::icons::REFRESH, size, || tokens::META.rgba())
                    }))
            } else if let Field::Action(caption, variant) = field {
                let button_view = if matches!(
                    setting,
                    Setting::CdnStart | Setting::SponsorRegenerateUserId
                ) {
                    kit::controls::button(
                        ctx,
                        None,
                        value,
                        variant,
                        || false,
                        || false,
                        move || !self.busy.get(),
                        press,
                    )
                } else {
                    kit::controls::button(
                        ctx,
                        None,
                        caption,
                        variant,
                        || false,
                        || false,
                        move || !self.busy.get(),
                        press,
                    )
                }
                .label(title)
                .test_id(&format!("{}-action", setting.id()));
                if setting == Setting::ClearOfflineFiles {
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(tokens::space::SM))
                        .child(dynamic(move || {
                            self.network.residual_offline_bytes().map(|bytes| {
                                text(ui_model::format::format_bytes(bytes))
                                    .text_size(move || {
                                        px(TypeScale::for_distance(ctx.get().distance).label)
                                    })
                                    .text_color(tokens::MUTED)
                                    .number_of_lines(1)
                            })
                        }))
                        .child(button_view)
                } else {
                    button_view
                }
            } else if setting == Setting::Typography {
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(tokens::space::XS))
                    .child(text(value).text_size(px(13.)).text_color(tokens::ACCENT))
                    .child(tokens::icons::rotating_chevron(
                        move || self.typography.get(),
                        16.,
                        || tokens::ACCENT.rgba(),
                    ))
            } else if slider {
                self.range(setting, field, stacked, compact_slider)
            } else if stepper {
                self.stepper(setting)
            } else if inline {
                let labels = computed(move || {
                    self.shell.preferences.with(|p| match row_field(p) {
                        Field::Menu { labels, .. } => labels,
                        _ => Vec::new(),
                    })
                });
                let selected = computed(move || {
                    self.shell
                        .preferences
                        .with(|p| setting.field_for(p, self.shell.tv).selected())
                });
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
            let disabled = move || {
                self.busy.get()
                    || (setting == Setting::UpdateChannel && self.shell.updates.channel_locked())
            };
            kit::controls::control_row(ctx, None, title, note, trailing, focused, stacked)
                .role(AccessibilityRole::Button)
                .accessibility_state(move || crate::style::selection(focused()))
                .on_press(press)
                .label(move || {
                    let current = value();
                    if current.is_empty() {
                        title.into()
                    } else {
                        format!("{title}，{current}")
                    }
                })
                .disabled(disabled)
                .opacity(move || if disabled() { 0.5_f32 } else { 1. })
        };
        settings::row(
            ctx,
            setting.id(),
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
            match setting.description(
                input,
                self.shell.supports_keyboard_navigation(),
                self.shell.tv,
            ) {
                "" => kit::controls::RowNote::Subtitle(None),
                help if self.shell.tv && setting == Setting::SponsorEnabled => {
                    kit::controls::RowNote::Subtitle(Some(help.into()))
                }
                help => kit::controls::RowNote::Help(setting.id(), help),
            }
        };
        (unavailable, note)
    }

    fn checked(self, setting: Setting) -> bool {
        match setting {
            Setting::Message(messages::Item::Toggle(key)) => self.messages.checked(key),
            Setting::Message(messages::Item::SystemNotifications) => {
                self.shell.preferences.with(|p| p.system_notifications)
            }
            Setting::Message(messages::Item::NotificationPreview) => self
                .shell
                .preferences
                .with(|p| p.badges.notification_preview),
            _ => self
                .shell
                .preferences
                .with(|prefs| setting.field(prefs).selected() == 1),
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
                    | Setting::Comment(Control::Style | Control::Area)
                    | Setting::CaptionPosition
                    | Setting::Hold
                    | Setting::Skip
                    | Setting::TrackButtons
                    | Setting::ProgressStyle
                    | Setting::PreferredCodec
                    | Setting::HardwareDecode
                    | Setting::SuperResolution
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
                Overlay::Picker(_) => self.close_overlay(),
                Overlay::Messages(_) => self.message_back(),
                Overlay::Cloud => self.cloud_back(),
                Overlay::Confirm(_) => self.confirm_action(false),
                Overlay::Folders => self.close_folders(),
                Overlay::Text(_) => self.close_text(),
                Overlay::Search => self.close_search(),
                Overlay::Navigation => self.navigation_back(),
                Overlay::Feed => self.feed.back(|| self.close_overlay()),
                Overlay::Rules => self.rules.back(),
                Overlay::ErrorLog => self.dismiss_overlay(),
                Overlay::AccountAction | Overlay::AccountPurpose | Overlay::AccountRemove => {
                    self.dismiss_overlay()
                }
                Overlay::Account(_) | Overlay::Shortcuts => {}
            },
            SurfaceAction::Base => {
                if self.rail.key("back", false) {
                    return;
                }
                match self.category.get_untracked() {
                    Category::Detail(Detail::Danmaku)
                        if !self.rail.has_browser()
                            && self.origins.with(|stack| stack.is_empty()) =>
                    {
                        close()
                    }
                    Category::Detail(detail) => self.leave_detail(detail),
                    _ => close(),
                }
            }
        }
    }

    fn settings_error(self, error: RequestError) {
        self.message.set(format_settings_error(error));
    }

    fn persist(self, prefs: Preferences) {
        self.persist_then(prefs, move || {
            if matches!(self.overlay.get_untracked(), Some(Overlay::Picker(_))) {
                self.close_overlay();
            }
        });
    }

    fn persist_then(self, prefs: Preferences, saved: impl FnOnce() + 'static) {
        save_preferences(
            self.shell,
            self.save,
            self.busy,
            self.message,
            prefs,
            saved,
            move || match self.overlay.get_untracked() {
                Some(Overlay::Picker(_)) => self.close_overlay(),
                Some(Overlay::Text(_)) => self.text.error.set("保存失败，请重试".into()),
                Some(
                    Overlay::Navigation
                    | Overlay::Confirm(_)
                    | Overlay::Folders
                    | Overlay::Cloud
                    | Overlay::Messages(_)
                    | Overlay::Shortcuts
                    | Overlay::Account(_)
                    | Overlay::AccountAction
                    | Overlay::AccountPurpose
                    | Overlay::AccountRemove
                    | Overlay::Search
                    | Overlay::Rules
                    | Overlay::Feed
                    | Overlay::ErrorLog,
                )
                | None => {}
            },
        );
    }

    fn activate(self, setting: Setting) {
        if self.busy.get_untracked() {
            return;
        }
        match setting {
            Setting::Typography => {
                self.typography.set(!self.typography.get_untracked());
                return;
            }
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
            Setting::ErrorLog => return self.open_error_log(),
            Setting::ClearErrorLog => return self.clear_error_log(),
            Setting::AppUpdate => return self.shell.run_update_primary_action(),
            Setting::UpdateChannel if self.shell.updates.channel_locked() => return,
            Setting::SupportLinks => {
                return self.open_external(app_core::REPOSITORY_URL.to_owned());
            }
            Setting::SponsorCheck => return self.check_sponsor(),
            Setting::SponsorCopyUserId => return self.copy_sponsor_user_id(),
            Setting::SponsorRegenerateUserId => return self.regenerate_sponsor_user_id(),
            Setting::SponsorMinimum | Setting::SponsorServer | Setting::SponsorUserId => {
                return self.edit_text(setting);
            }
            Setting::ClearCache => return self.ask(Confirm::Cache),
            Setting::ClearSearch => return self.ask(Confirm::SearchHistory),
            Setting::LocalHistory => return self.rail.open_history(),
            Setting::OfflineMedia => return self.rail.select(Primary::Downloads),
            Setting::ClearOfflineFiles => return self.ask(Confirm::OfflineFiles),
            Setting::Reset => return self.ask(Confirm::Reset),
            Setting::ResetBuffers => {
                let mut prefs = self.shell.preferences.get_untracked();
                if !prefs.has_custom_buffers() {
                    return;
                }
                prefs.reset_buffers();
                self.persist_then(prefs, move || {
                    if self.focus.get_untracked() == FocusArea::Item(Setting::ResetBuffers) {
                        self.focus_item(Setting::LiveDuration);
                    }
                });
                return;
            }
            Setting::ClearAllData => return self.ask(Confirm::ClearAllData),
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
                    self.open_overlay(Overlay::Account(account::Entry::Directory));
                }
                return;
            }
            Setting::FavoriteFolder => return self.open_folders(),
            Setting::More(Detail::Badges) if self.shell.policy_untracked().is_tablet() => return,
            Setting::More(detail) => return self.open_detail(detail),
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
            self.open_overlay(Overlay::Account(account::Entry::Directory));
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
        if setting == Setting::Rules {
            self.close_overlay();
            self.rules.show();
            return;
        }
        let prefs = self.shell.preferences.get_untracked();
        match setting.field_for(&prefs, self.shell.tv) {
            Field::Switch(checked, _) => {
                self.persist(setting.apply_for(&prefs, usize::from(!checked), self.shell.tv))
            }
            Field::Menu { selected, .. } => {
                self.choice.set(selected);
                self.open_overlay(Overlay::Picker(setting));
            }
            Field::Link(_) | Field::Action(..) | Field::Copy => {}
        }
    }

    pub(super) fn copy_setting(
        self,
        setting: Setting,
        data: String,
        written: &'static str,
        requested: &'static str,
        failed: &'static str,
    ) {
        if !self.shell.caps.clipboard {
            return;
        }
        let answer = set_clipboard_text(data);
        self.copy_task.start(async move {
            let (status, message) = match answer.await {
                ClipboardWrite::Written => (CopyStatus::Copied, written),
                ClipboardWrite::Requested => (CopyStatus::Copied, requested),
                ClipboardWrite::Failed => (CopyStatus::Failed, failed),
            };
            self.copied.set(Some((setting, status)));
            self.message.set(message.into());
            timer(std::time::Duration::from_secs(2)).await;
            if self.copied.get_untracked() == Some((setting, status)) {
                self.copied.set(None);
            }
        });
    }

    fn copy_indicator(self, setting: Setting) -> View {
        let ctx = self.shell.ui_ctx;
        let state = move || {
            self.copied
                .get()
                .and_then(|(item, status)| (item == setting).then_some(status))
        };
        let icon_id = format!("{}-icon", setting.id());
        view()
            .flex_row()
            .items_center()
            .gap(px(tokens::space::XS))
            .child(dynamic(move || {
                let text_size = move || px(TypeScale::for_distance(ctx.get().distance).label);
                if setting == Setting::SponsorCopyUserId
                    && !self
                        .shell
                        .preferences
                        .with(|p| p.sponsor.has_valid_user_id())
                {
                    return text("未生成")
                        .text_size(text_size)
                        .text_color(tokens::MUTED)
                        .number_of_lines(1)
                        .into_element();
                }
                let size = ControlScale::for_distance(ctx.get().distance).icon * 0.85;
                match state() {
                    Some(CopyStatus::Copied) => view()
                        .flex_row()
                        .items_center()
                        .gap(px(tokens::space::XS))
                        .child(
                            text("已复制")
                                .text_size(text_size)
                                .text_color(tokens::ACCENT)
                                .number_of_lines(1),
                        )
                        .child(crate::style::icon(tokens::icons::DONE, size, || {
                            tokens::ACCENT.rgba()
                        }))
                        .into_element(),
                    Some(CopyStatus::Failed) => view()
                        .flex_row()
                        .items_center()
                        .gap(px(tokens::space::XS))
                        .child(
                            text("复制失败")
                                .text_size(text_size)
                                .text_color(tokens::status::DANGER)
                                .number_of_lines(1),
                        )
                        .child(crate::style::icon(tokens::icons::COPY, size, || {
                            tokens::status::DANGER.rgba()
                        }))
                        .into_element(),
                    None => view()
                        .test_id(&icon_id)
                        .child(crate::style::icon(tokens::icons::COPY, size, || {
                            tokens::MUTED.rgba()
                        }))
                        .into_element(),
                }
            }))
    }

    fn adjust(self, setting: Setting) {
        if setting == Setting::UpdateChannel && self.shell.updates.channel_locked() {
            return;
        }
        let prefs = self.shell.preferences.get_untracked();
        let field = setting.field_for(&prefs, self.shell.tv);
        if !matches!(field, Field::Menu { .. }) {
            self.activate(setting);
            return;
        }
        let count = field.count();
        let current = field.selected();
        if count > 0 {
            self.choose_option(setting, (current + 1) % count);
        }
    }

    fn key(self, key: &str, close: impl Fn()) {
        self.shell.note_key_event(key);
        match route_surface(self.overlay.get_untracked(), self.busy.get_untracked()) {
            SurfaceAction::Delegated | SurfaceAction::BlockedByBusy => {}
            SurfaceAction::Overlay(overlay) => match overlay {
                Overlay::Messages(_) => self.message_key(key),
                Overlay::Cloud => self.cloud_key(key),
                Overlay::Confirm(Confirm::Reset) if !self.shell.tv => self.reset_key(key),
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
                Overlay::ErrorLog => self.error_log_key(key),
                Overlay::AccountAction => self.account_action_key(key),
                Overlay::AccountPurpose => self.account_purpose_key(key),
                Overlay::AccountRemove => self.account_remove_key(key),
                Overlay::Picker(setting) => {
                    if key == "back" {
                        self.close_overlay();
                        return;
                    }
                    let count = self
                        .shell
                        .preferences
                        .with_untracked(|p| setting.field_for(p, self.shell.tv).count());
                    let customize =
                        self.shell.family == UiFamily::Phone && setting == Setting::Rate;
                    let selected = self.choice.get_untracked();
                    match key {
                        "ok" if customize && selected == count => self.activate(Setting::Rates),
                        "up" | "left" => self.choice.set(selected.saturating_sub(1)),
                        "down" | "right" => self
                            .choice
                            .set((selected + 1).min(count - 1 + usize::from(customize))),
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
                Overlay::Account(_) | Overlay::Shortcuts => {}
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
                    (FocusArea::Item(item), "right") => self.adjust(item),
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
        } = self
            .shell
            .preferences
            .with_untracked(|p| setting.field_for(p, self.shell.tv))
        else {
            return view();
        };
        let count = labels.len();
        let dismiss = move || {
            self.shell.note_touch_input();
            self.dismiss_overlay();
        };
        if !self.shell.tv && setting == Setting::Rate {
            let grid_rows = count.div_ceil(4).max(1);
            let grid =
                view()
                    .w_full()
                    .p(px(tokens::space::MD))
                    .child(kit::controls::speed_chip_grid(
                        ctx,
                        "setting-choice",
                        labels,
                        move |index| index == selected,
                        move |index| self.shell.keys.get() && self.choice.get() == index,
                        move || !self.busy.get(),
                        move |index| {
                            self.shell.note_touch_input();
                            self.choice.set(index);
                            self.choose_option(setting, index);
                        },
                    ));
            if self.shell.family == UiFamily::LargeScreen
                && ctx.get_untracked().safe_width() >= 600.
                && let Some(anchor) = self.anchors.with(|refs| refs.get(setting.id()).copied())
            {
                return Popover {
                    id: "settings-picker",
                    anchor,
                    title: setting.title().into(),
                    back: false,
                    width: 284.,
                    rows: grid_rows + 1,
                }
                .view(
                    ctx,
                    view().test_id("choice-panel").w_full().child(grid),
                    |_| {},
                    dismiss,
                );
            }
            let header = choice_header(ctx, setting.title(), dismiss).when(
                self.shell.family == UiFamily::Phone,
                |header| {
                    header.child(
                        kit::controls::button(
                            ctx,
                            None,
                            Setting::Rates.title(),
                            kit::controls::ButtonVariant::Ghost,
                            move || self.shell.keys.get() && self.choice.get() == count,
                            || false,
                            move || !self.busy.get(),
                            move || self.activate(Setting::Rates),
                        )
                        .test_id(Setting::Rates.id()),
                    )
                },
            );
            return choice_panel(
                ctx,
                "settings-picker",
                move || grid_rows + 1,
                header,
                grid,
                dismiss,
            );
        }
        let labels = stored(labels);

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
                .description(InputMode::Touch, false, false)
                .contains("遥控器")
        );
        assert!(
            !Setting::EndBehavior
                .description(InputMode::SiriRemote, true, true)
                .contains("按上键")
        );
        assert!(
            !Setting::Comment(Control::Enabled)
                .description(InputMode::Touch, false, false)
                .contains("遥控器")
        );
        assert!(
            !Setting::Comment(Control::Enabled)
                .description(InputMode::SiriRemote, true, true)
                .contains("按上键")
        );
        assert!(
            !Setting::More(Detail::Video)
                .description(InputMode::SiriRemote, true, true)
                .contains("菜单键")
        );
        assert!(
            !Setting::More(Detail::Video)
                .description(InputMode::SiriRemote, true, true)
                .contains("长按")
        );
        assert!(
            !Setting::Skip
                .description(InputMode::Touch, false, false)
                .contains("方向键")
        );
        assert!(
            !Setting::Hold
                .description(InputMode::SiriRemote, true, true)
                .contains("画面")
        );
        assert!(
            !Setting::Rates
                .description(InputMode::Touch, false, false)
                .contains("快捷键")
        );
        assert!(
            !Setting::Rates
                .description(InputMode::Touch, true, false)
                .contains("快捷键")
        );
        assert!(
            Setting::Rates
                .description(InputMode::PointerKeyboard, true, false)
                .contains("快捷键")
        );
        assert!(
            !Setting::Hold
                .description(InputMode::PointerKeyboard, false, false)
                .contains("方向键")
        );
        assert!(
            Setting::SponsorEnabled
                .description(InputMode::DpadRemote, true, true)
                .contains("WebDAV")
        );
        assert!(
            !Setting::SponsorEnabled
                .description(InputMode::Touch, false, false)
                .contains("WebDAV")
        );
    }

    #[test]
    fn imported_playback_and_comment_options_keep_the_saved_selection() {
        let mut prefs = Preferences::default();
        for (rate, label) in [
            (HoldRate::Fixed(250), "2.5×"),
            (HoldRate::Fixed(400), "4×"),
            (HoldRate::Double, "当前×2"),
        ] {
            prefs.hold_rate = rate;
            let field = Setting::Hold.field(&prefs);
            let selected = field.selected();
            assert_eq!(field.value(), label);
            assert_eq!(Setting::Hold.apply(&prefs, selected).hold_rate, rate);
        }
        prefs.comments.fold_lines = 7;
        prefs.comments.fold_depth = 30;
        for (setting, value) in [(Setting::FoldLines, "7 行"), (Setting::FoldDepth, "30 层")] {
            let field = setting.field(&prefs);
            assert_eq!(field.count(), 5);
            assert_eq!(field.value(), value);
            let updated = setting.apply(&prefs, 0);
            assert_eq!(setting.field(&updated).count(), 4);
        }
    }

    #[test]
    fn edits_change_only_the_selected_setting_and_keep_discrete_choices_valid() {
        let original = Preferences::default();
        assert!(Setting::Muted.apply(&original, 1).muted);
        assert_eq!(Setting::Rate.apply(&original, 5).rate_percent, 200);
        assert_eq!(Setting::Rate.apply(&original, 6).rate_percent, 300);
        let mut legacy_rate = original.clone();
        legacy_rate.rate_percent = 250;
        let Field::Menu {
            labels: legacy_labels,
            selected: legacy_selected,
            ..
        } = Setting::Rate.field(&legacy_rate)
        else {
            panic!("rate field should be a menu");
        };
        assert_eq!(legacy_labels[legacy_selected], "2.5×");
        let Field::Menu {
            labels: hold_labels,
            ..
        } = Setting::Hold.field(&original)
        else {
            panic!("hold field should be a menu");
        };
        assert_eq!(hold_labels, ["1.5×", "2×", "3×"]);
        let Field::Menu { labels, .. } = Setting::Skip.field(&original) else {
            panic!("skip field should be a menu");
        };
        assert_eq!(labels, ["5 秒", "10 秒", "15 秒"]);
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
        let private = Setting::Remember.apply(&original, 0);
        assert!(!private.remember());
        assert_eq!(private.history_mode, HistoryMode::Disabled);
        assert_eq!(private.quality, original.quality);
        assert_eq!(private.rate_percent, original.rate_percent);
        let restored = Setting::Remember.apply(&private, 1);
        assert!(restored.remember());
        assert_eq!(restored.history_mode, HistoryMode::Remember);
        let mut paused = original.clone();
        paused.history_mode = HistoryMode::Paused;
        assert_eq!(Setting::Remember.field(&paused).selected(), 0);
        assert_eq!(
            Setting::Remember.apply(&paused, 1).history_mode,
            HistoryMode::Remember
        );
        assert_eq!(
            Setting::Remember.apply(&paused, 0).history_mode,
            HistoryMode::Disabled
        );
        assert_eq!(Setting::Skip.apply(&original, 99), original);
        for setting in Category::PHONE
            .into_iter()
            .flat_map(|cat| cat.items(Experience::Phone))
        {
            for choice in 0..setting.field(&original).count() {
                let edited = setting.apply(&original, choice);
                if setting == Setting::Proxy && choice == 2 {
                    assert_eq!(edited, original);
                    continue;
                }
                assert_eq!(setting.field(&edited).selected(), choice, "{setting:?}");
                if setting == Setting::Visual(Visual::Colors) && choice != 0 {
                    assert_eq!(
                        edited.normalized().appearance.source,
                        nsh_client::preferences::appearance::Source::Preset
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
            Overlay::Text(Setting::Proxy),
            Overlay::Search,
            Overlay::Rules,
            Overlay::Feed,
            Overlay::ErrorLog,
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

        for delegated in [
            Overlay::Account(account::Entry::Directory),
            Overlay::Shortcuts,
        ] {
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

    #[test]
    fn swatch_settings_stack_on_phone_portrait_while_compact_controls_stay_inline() {
        let usable_411 = 411. - 24. - 24.;
        assert!(should_stack_setting(
            false,
            Setting::DayTheme,
            usable_411,
            false,
            56.,
            260.
        ));
        assert!(should_stack_setting(
            false,
            Setting::NightTheme,
            usable_411,
            false,
            56.,
            280.
        ));
        assert!(!should_stack_setting(
            false,
            Setting::DayTheme,
            640.,
            false,
            56.,
            350.
        ));
        assert!(!should_stack_setting(
            false,
            Setting::ThemeMode,
            usable_411,
            false,
            56.,
            170.
        ));
        assert!(!should_stack_setting(
            false,
            Setting::PreferredCodec,
            usable_411,
            false,
            108.,
            200.
        ));
    }
}
