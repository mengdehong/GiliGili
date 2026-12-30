use super::*;
use crate::{
    host,
    picker::{Prompt, filter_dialog},
    sidebar::Sidebar,
};
use app_core::feed::preferences::FilterField;
use nsh_client::preferences::feed::{Change, MAX_INPUT, TextField};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Detail {
    Player,
    Danmaku,
    Captions,
    Skipping,
    Video,
    Discussion,
    Blacklist,
    Comments,
    Posts,
    Navigation,
    Typeface,
    Cloud,
    Badges,
    Inbox,
    Keywords,
    Cache,
    Records,
    Backup,
    WebDav,
    Interaction,
    Motion,
    Diagnostics,
    Sponsor,
    Engine,
    Decoding,
}

impl Detail {
    pub(super) fn info(self) -> (&'static str, &'static str) {
        match self {
            Self::Player => ("settings-player", "播放器高级设置"),
            Self::Danmaku => ("settings-danmaku-options", "弹幕样式与过滤"),
            Self::Captions => ("settings-caption-style", "字幕样式与位置"),
            Self::Skipping => ("settings-skipping", "自动跳过"),
            Self::Discussion => ("settings-discussion", "评论显示与阅读"),
            Self::Comments => ("settings-comment-filter", "评论屏蔽"),
            Self::Posts => ("settings-post-filter", "动态屏蔽"),
            Self::Blacklist => ("settings-blacklist", "用户黑名单"),
            Self::Video => ("settings-feed", "视频过滤"),
            Self::Typeface => ("settings-danmaku-style", "弹幕字号与样式"),
            Self::Cloud => ("settings-cloud", "云端屏蔽规则"),
            Self::Badges => ("settings-badges", "未读红点标记"),
            Self::Inbox => ("settings-inbox", ui_model::messages::ACCOUNT_SETTINGS),
            Self::Keywords => ("settings-message-words", ui_model::messages::KEYWORDS),
            Self::Cache => ("settings-cache", "缓存管理"),
            Self::Records => ("settings-records", "本机记录管理"),
            Self::Backup => ("settings-backup", "本地备份与恢复"),
            Self::WebDav => ("settings-webdav", "WebDAV 云备份"),
            Self::Interaction => ("settings-interaction", "更多播放设置"),
            Self::Motion => ("settings-danmaku-motion", "弹幕运动与交互"),
            Self::Diagnostics => ("settings-diagnostics", "版本与诊断信息"),
            Self::Engine => ("settings-engine", "编码、解码与缓冲"),
            Self::Decoding => ("settings-engine", "编码与解码"),
            Self::Sponsor => ("settings-sponsor", "空降助手 · SponsorBlock"),
            Self::Navigation => ("settings-navigation", "首页与导航"),
        }
    }

    pub(super) fn parent(self) -> Category {
        match self {
            Self::Discussion | Self::Comments | Self::Posts | Self::Video | Self::Blacklist => {
                Category::Content
            }
            Self::Navigation => Category::Appearance,
            Self::Typeface | Self::Cloud | Self::Motion => Category::Danmaku,
            Self::Player
            | Self::Danmaku
            | Self::Captions
            | Self::Skipping
            | Self::Sponsor
            | Self::Engine
            | Self::Decoding
            | Self::Interaction => Category::Playback,
            Self::Badges | Self::Inbox | Self::Keywords => Category::Accounts,
            Self::Cache | Self::Records | Self::Backup | Self::WebDav | Self::Diagnostics => {
                Category::System
            }
        }
    }

    pub(super) fn groups(self) -> &'static [Group] {
        use Setting::*;
        const DECODING: Group = ("编码与解码", &[PreferredCodec, HardwareDecode]);
        const BUFFERING: Group = (
            "网络缓冲",
            &[VodSize, VodDuration, LiveSize, LiveDuration, ResetBuffers],
        );
        const AUDIO: Group = ("音量与同步", &[VolumeBalance, AudioDelay]);
        const SPEED: Group = (
            "速度与时长",
            &[
                Comment(Control::Duration),
                Comment(Control::FixedDuration),
                Comment(Control::FixedSpeed),
            ],
        );
        const TRACKS: Group = (
            "滚动与轨道",
            &[Comment(Control::Convert), Comment(Control::Massive)],
        );
        const SIZES: Group = (
            "弹幕字号",
            &[
                Comment(Control::WindowSize),
                Comment(Control::FullscreenSize),
            ],
        );
        const FONT: Group = (
            "字体与间距",
            &[
                Comment(Control::FontWeight),
                Comment(Control::Outline),
                Comment(Control::LineHeight),
            ],
        );
        match self {
            Self::Player => &[
                ("默认画质", &[Quality, CellularQuality, LiveQualityChoice]),
                AUDIO,
                (
                    "系统媒体控制",
                    &[SystemControls, PrivateTitle, TrackButtons],
                ),
                DECODING,
                BUFFERING,
            ],
            Self::Danmaku => &[
                (
                    "显示效果",
                    &[
                        Comment(Control::Style),
                        Comment(Control::Opacity),
                        Comment(Control::Area),
                    ],
                ),
                FILTERS,
                TYPES,
                SIZES,
                FONT,
                SPEED,
                TRACKS,
            ],
            Self::Captions => &[("位置", &[CaptionPosition, DragCaptions]), CAPTION_STYLE],
            Self::Skipping => &[
                (
                    "番剧与影视",
                    &[Credits(PgcKind::Opening), Credits(PgcKind::Ending)],
                ),
                ("社区片段", &[More(Detail::Sponsor)]),
            ],
            Self::Blacklist => blocks::GROUPS,
            Self::Badges => {
                use app_core::messages::NoticeKind::*;
                use ui_model::messages::badge::BadgeSource::*;
                &[(
                    "本机通知计数",
                    &[
                        Badge(Private),
                        Badge(Notice(Reply)),
                        Badge(Notice(Mention)),
                        Badge(Notice(Like)),
                        Badge(Notice(System)),
                    ],
                )]
            }
            Self::Inbox => messages::INBOX,
            Self::Keywords => messages::WORDS,
            Self::Cloud => &[
                ("主账号", &[CloudSync, CloudRefresh]),
                ("管理规则", &[CloudCopy, CloudUpload, CloudRemove]),
            ],
            Self::Sponsor => sponsor::GROUPS,
            Self::Engine | Self::Decoding => &[DECODING, BUFFERING],
            Self::Diagnostics => &[
                ("运行日志", &[ErrorLog, ClearErrorLog]),
                ("反馈问题", &[CopyInfo]),
                ("CDN 测速", &[CdnVideo, CdnStart]),
            ],
            Self::Interaction => &[
                (
                    "全屏与控件",
                    &[EnterFullscreen, ExitFullscreen, ProgressStyle],
                ),
                AUDIO,
            ],
            Self::Motion => &[SPEED, TRACKS],
            Self::Backup => &[("本地文件", &[Export, Import])],
            Self::WebDav => &[(
                "WebDAV",
                &[
                    WebAddress,
                    WebUser,
                    WebPassword,
                    WebCheck,
                    WebUpload,
                    WebRestore,
                ],
            )],
            Self::Cache => &[("缓存占用", &[CacheUsage, ClearCache])],
            Self::Records => &[("本机记录", &[LocalHistory, ClearSearch])],
            Self::Typeface => &[SIZES, FONT],
            Self::Discussion => &[
                ("显示评论区", &[VideoComments, SeriesComments]),
                ("评论信息", &[Location, Vip, Level, AuthorLiked]),
                ("阅读", &[FoldLines, FoldDepth]),
            ],
            Self::Comments => &[(
                "评论过滤规则",
                &[
                    CommentWords,
                    Commercial,
                    Description,
                    MentionLimit,
                    MentionsOnly,
                ],
            )],
            Self::Posts => &[
                ("动态过滤规则", &[PostWords, CommercialPost]),
                (
                    "隐藏附加卡片",
                    &[
                        Attachment(app_core::dynamics::AttachmentKind::Game),
                        Attachment(app_core::dynamics::AttachmentKind::Product),
                        Attachment(app_core::dynamics::AttachmentKind::SupporterLottery),
                        Attachment(app_core::dynamics::AttachmentKind::Common),
                    ],
                ),
            ],
            Self::Video => &[
                ("过滤范围", &[Exempt, Related]),
                (
                    "关键词与正则",
                    &[
                        Filter(TextField::Titles),
                        Filter(TextField::Rule(FilterField::Pattern)),
                        Filter(TextField::Owners),
                        Filter(TextField::Rule(FilterField::OwnerPattern)),
                        Filter(TextField::Categories),
                    ],
                ),
                (
                    "视频门槛",
                    &[
                        Filter(TextField::Rule(FilterField::Duration)),
                        Filter(TextField::Rule(FilterField::Views)),
                        Filter(TextField::Rule(FilterField::Likes)),
                    ],
                ),
            ],
            Self::Navigation => &[
                (
                    "启动与导航",
                    &[
                        Navigation,
                        Order(navigation::Group::Tabs),
                        Order(navigation::Group::Rail),
                        Order(navigation::Group::PhoneBar),
                    ],
                ),
                (
                    "默认子页",
                    &[
                        SearchStart,
                        DynamicsStart,
                        LiveStart,
                        AnimeStart,
                        FilmStart,
                        MineStart,
                    ],
                ),
                (
                    "侧栏宽度",
                    &[
                        Width(Sidebar::Navigation),
                        Width(Sidebar::Detail),
                        Width(Sidebar::Fullscreen),
                    ],
                ),
            ],
        }
    }

    pub(super) fn summary(self, p: &Preferences) -> String {
        match self {
            Self::Player => "画质、音频与解码".into(),
            Self::Danmaku => Control::Style.value(&p.danmaku),
            Self::Captions => format!("{} · {}%", p.caption_position.label(), p.caption_scale),
            Self::Skipping => if p.sponsor.enabled() {
                "空降助手已开启"
            } else if p.opening == p.ending {
                p.opening.label()
            } else {
                "自定义"
            }
            .into(),
            Self::Discussion => match (p.comments.show_video, p.comments.show_bangumi) {
                (true, true) => "视频与番剧",
                (true, false) => "仅视频",
                (false, true) => "仅番剧",
                _ => "已关闭",
            }
            .into(),
            Self::Comments => {
                let c = &p.comments;
                let n = [
                    c.hide_commercial,
                    c.hide_description,
                    c.hide_mentions_only,
                    c.mention_limit > 0,
                ]
                .into_iter()
                .filter(|v| *v)
                .count();
                summary(c.keywords.len(), n)
            }
            Self::Posts => summary(
                p.dynamics.keywords.len(),
                usize::from(p.dynamics.hide_commercial) + p.dynamics.hidden_cards.len(),
            ),
            Self::Navigation => p.navigation.home_start.label().into(),
            Self::Engine | Self::Decoding => format!(
                "{} · {}",
                p.preferred_codec.map_or("自动", |codec| codec.label()),
                nsh_client::preferences::hardware_decode_label(p.hardware_decode)
            ),
            Self::Badges => {
                use ui_model::messages::badge::BadgeSource;
                let enabled = BadgeSource::ALL
                    .into_iter()
                    .filter(|&source| source.enabled(p.badges))
                    .count();
                if enabled == BadgeSource::ALL.len() {
                    "全部开启".into()
                } else if enabled == 0 {
                    "全部关闭".into()
                } else {
                    format!("已开启 {enabled} 项")
                }
            }
            Self::Records => "观看与搜索".into(),
            Self::Blacklist => "屏蔽的 UP 主".into(),
            Self::Backup => "JSON 文件".into(),
            Self::WebDav => "上传与恢复".into(),
            Self::Interaction => "音量与音画同步".into(),
            Self::Motion => format!(
                "滚动 {} · 固定 {}",
                Control::Duration.value(&p.danmaku),
                Control::FixedDuration.value(&p.danmaku)
            ),
            Self::Diagnostics => env!("CARGO_PKG_VERSION").into(),
            Self::Sponsor => if p.sponsor.enabled() {
                "已开启"
            } else {
                "未开启"
            }
            .into(),
            Self::Cache | Self::Cloud | Self::Inbox | Self::Keywords => String::new(),
            Self::Typeface => format!(
                "{} / {}",
                Control::WindowSize.value(&p.danmaku),
                Control::FullscreenSize.value(&p.danmaku)
            ),
            Self::Video => {
                let f = &p.feed.filters;
                let count = f.titles.len()
                    + f.owners.len()
                    + f.categories.len()
                    + usize::from(f.title_pattern.is_some())
                    + usize::from(f.owner_pattern.is_some());
                let limits = [f.min_views > 0, f.min_seconds > 0, f.min_like_percent > 0]
                    .into_iter()
                    .filter(|v| *v)
                    .count();
                match (count, limits) {
                    (0, 0) => "未设置规则".into(),
                    (0, _) => format!("{limits} 项门槛"),
                    (_, 0) => format!("{count} 条规则"),
                    _ => format!("{count} 条规则 · {limits} 项门槛"),
                }
            }
        }
    }
}

fn summary(words: usize, n: usize) -> String {
    match (words, n) {
        (0, 0) => "未开启屏蔽".into(),
        (0, _) => format!("{n} 项规则"),
        (_, 0) => format!("{words} 个关键词"),
        _ => format!("{words} 个词 · {n} 项规则"),
    }
}

#[derive(Clone, Copy)]
pub(super) struct TextEdit {
    pub(super) input: ElementRef,
    pub(super) draft: Signal<String>,
    pub(super) error: Signal<String>,
}

impl TextEdit {
    pub(super) fn new() -> Self {
        Self {
            input: element_ref(),
            draft: signal(String::new()),
            error: signal(String::new()),
        }
    }

    pub(super) fn reset(self) {
        self.input.blur();
        dismiss_keyboard();
        self.draft.set(String::new());
        self.error.set(String::new());
    }
}

impl Editor {
    pub(super) fn detail_header(self, page: Detail) -> View {
        let ctx = self.shell.ui_ctx;
        view()
            .test_id(match page {
                Detail::Player => "player-settings",
                Detail::Danmaku | Detail::Typeface => "danmaku-settings",
                Detail::Captions => "caption-settings",
                Detail::Skipping => "skipping-settings",
                Detail::Blacklist => "blacklist-settings",
                Detail::Discussion => "discussion-settings",
                Detail::Comments => "comment-filters",
                Detail::Posts => "post-filters",
                Detail::Video => "feed-settings",
                Detail::Navigation => "navigation-settings",

                Detail::Cloud => "cloud-settings",
                Detail::Badges => "badge-settings",
                Detail::Inbox => "inbox-settings",
                Detail::Keywords => "message-words-settings",
                Detail::Cache => "cache-settings",
                Detail::Records => "records-settings",
                Detail::Backup => "backup-settings",
                Detail::WebDav => "webdav-settings",
                Detail::Interaction => "interaction-settings",
                Detail::Motion => "motion-settings",
                Detail::Diagnostics => "diagnostic-settings",
                Detail::Sponsor => "sponsor-settings",
                Detail::Engine | Detail::Decoding => "engine-settings",
            })
            .flex_none()
            .w_full()
            .flex_row()
            .items_center()
            .h(move || px(ctx.get().sheet_row_height()))
            .child(
                toolbar_button(
                    ctx,
                    BACK,
                    "返回上级设置",
                    move || self.focused(FocusArea::Parent),
                    || false,
                    move || {
                        self.shell.note_touch_input();
                        self.leave_detail(page);
                    },
                )
                .test_id("settings-parent"),
            )
            .child(
                text(page.info().1)
                    .text_size(move || px(TypeScale::for_distance(ctx.get().distance).section))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(tokens::INK),
            )
    }

    fn parent(self, page: Detail) -> Category {
        match page {
            Detail::Cloud if self.shell.family == UiFamily::Phone => {
                Category::Detail(Detail::Danmaku)
            }
            Detail::Sponsor if self.shell.family == UiFamily::Phone => {
                Category::Detail(Detail::Skipping)
            }
            _ => page.parent(),
        }
    }

    pub(super) fn open_detail(self, page: Detail) {
        self.origins
            .with(|stack| stack.push((self.category.get_untracked(), self.offset.get())));
        self.show(Category::Detail(page));
    }

    pub(super) fn leave_detail(self, page: Detail) {
        if self.busy.get_untracked() {
            return;
        }
        let parent = self.parent(page);
        let offset = self
            .origins
            .with(|stack| stack.pop())
            .filter(|(cat, _)| *cat == parent);
        self.show(parent);
        let row = Setting::More(page);
        self.focus_item(row);
        self.restore.start(async move {
            next_frame().await;
            if self.focus.get_untracked() != FocusArea::Item(row) {
                return;
            }
            if let Some((_, y)) = offset {
                self.list.scroll_to_offset(y, false);
            } else {
                self.highlight.set(Some(row));
            }
        });
    }

    pub(super) fn edit_text(self, setting: Setting) {
        let draft = self
            .shell
            .preferences
            .with_untracked(|prefs| match setting {
                Setting::SponsorServer => sponsor::address(prefs).into(),
                Setting::SponsorMinimum => prefs.sponsor.minimum().to_string(),
                Setting::SponsorUserId => prefs.sponsor.user_id().to_owned(),
                Setting::CardWidth(list) => prefs.card_width(list).to_string(),
                Setting::WebAddress => self.backup.address.get_untracked(),
                Setting::WebUser => self.backup.user.get_untracked(),
                Setting::CdnVideo => self.cdn.draft(),
                Setting::Proxy => match &prefs.network.proxy {
                    app_core::network::ProxyMode::Manual(url) => url.to_string(),
                    _ => String::new(),
                },
                Setting::CommentWords => prefs.comments.keywords.join(","),
                Setting::PostWords => prefs.dynamics.keywords.join(","),
                Setting::Visual(Visual::Seed) => {
                    prefs.appearance.seed.map(personal::hex).unwrap_or_default()
                }
                Setting::Rates => {
                    self.rates
                        .set(prefs.playback_rates(self.shell.tv, prefs.rate_percent));
                    self.choice.set(0);
                    String::new()
                }
                Setting::Filter(field) => field.saved(&prefs.feed),
                _ => String::new(),
            });
        self.close_overlay();
        self.text.draft.set(draft);
        self.text.error.set(String::new());
        self.open_overlay(Overlay::Text(setting));
    }

    pub(super) fn close_text(self) {
        if self.busy.get_untracked() {
            return;
        }
        self.close_overlay();
    }

    fn submit(self, setting: Setting, value: &str) {
        if self.busy.get_untracked() {
            return;
        }
        if setting == Setting::Visual(Visual::Seed) {
            return self.submit_seed(value);
        }
        if setting == Setting::Message(messages::Item::Add) {
            return self.add_word(value);
        }
        let client = self.shell.client.get();
        let mut prefs = self.shell.preferences.get_untracked();
        if matches!(
            setting,
            Setting::WebAddress | Setting::WebUser | Setting::WebPassword
        ) {
            match self.backup.input(setting, value) {
                Ok(()) => {
                    self.message.set(String::new());
                    self.close_text();
                }
                Err(error) => self.text.error.set(error.into()),
            }
            return;
        }
        if matches!(
            setting,
            Setting::SponsorServer | Setting::SponsorMinimum | Setting::SponsorUserId
        ) {
            let change = match setting {
                Setting::SponsorServer => prefs.sponsor.set_address(value),
                Setting::SponsorMinimum => prefs.sponsor.set_minimum(value),
                Setting::SponsorUserId => prefs.sponsor.set_user_id(value),
                _ => Ok(()),
            };
            match change {
                Ok(()) => self.persist_then(prefs, move || self.close_text()),
                Err(error) => self.text.error.set(error.into()),
            }
            return;
        }
        if let Setting::AddBlock(kind) = setting {
            return self.add_block(kind, value);
        }
        if setting == Setting::CdnVideo {
            return self.set_cdn_target(value);
        }
        if setting == Setting::Proxy {
            match value.parse() {
                Ok(proxy) => {
                    prefs.network.proxy = app_core::network::ProxyMode::Manual(proxy);
                    self.persist_then(prefs, move || self.close_text());
                }
                Err(error) => self.text.error.set(String::from(error)),
            }
            return;
        }
        if let Setting::CardWidth(list) = setting {
            match prefs.card_widths.set(list, value) {
                Ok(()) => self.persist_then(prefs, move || self.close_text()),
                Err(error) => self.text.error.set(error.into()),
            }
            return;
        }
        if matches!(setting, Setting::CommentWords | Setting::PostWords) {
            let mut keywords = Vec::new();
            app_core::feed::preferences::append_keywords(&mut keywords, value);
            if keywords.join(",").chars().count() > MAX_INPUT as usize {
                self.text.error.set("关键词过长，请缩短后再试".into());
                return;
            }
            if setting == Setting::CommentWords {
                prefs.comments.keywords = keywords
            } else {
                prefs.dynamics.keywords = keywords
            }
            self.persist_then(prefs, move || self.close_text());
            return;
        }
        let value = value.to_owned();
        if let Setting::Filter(field) = setting {
            self.busy.set(true);
            self.save.start(async move {
                let result = client
                    .edit_feed(prefs.feed, Change::Text(field, value))
                    .await;
                self.busy.set(false);
                match result {
                    Ok(next) => {
                        self.shell.preferences.set(next);
                        self.close_text();
                        self.message.set("已保存".into());
                    }
                    Err(error) => self.text.error.set(error.into()),
                }
            })
        }
    }

    pub(super) fn text_key(self, setting: Setting, key: &str) {
        if setting == Setting::Rates {
            return self.rates_key(key);
        }
        match key {
            "back" => self.close_text(),
            "ok" if self.shell.caps.fullscreen_input => self.text.input.focus(),
            "ok" | "down" => self.submit(setting, &self.text.draft.get_untracked()),
            _ => {}
        }
    }

    pub(super) fn text_dialog(self, setting: Setting) -> View {
        let (id, hint, limit) = match setting {
            Setting::AddBlock(kind) => ("settings-block-uid", kind.description(), 20),
            Setting::Message(messages::Item::Add) => (
                "settings-message-word-input",
                "添加到哔哩哔哩主账号，其他设备也会使用这个词。",
                self.messages.limit(),
            ),
            Setting::CommentWords | Setting::PostWords => (
                "settings-words",
                "多个词用逗号分隔，忽略大小写。留空可清除。",
                MAX_INPUT,
            ),
            Setting::SponsorServer => (
                "settings-sponsor-address-input",
                "仅支持 HTTPS，留空恢复默认服务器。",
                1024,
            ),
            Setting::SponsorMinimum => (
                "settings-sponsor-minimum-input",
                "单位为秒。更短的片段仅做标记。",
                12,
            ),
            Setting::SponsorUserId => (
                "settings-sponsor-user-id-input",
                "至少 30 个字符且不含空白。留空可清除。",
                128,
            ),
            Setting::WebAddress => (
                "settings-webdav-address-input",
                "如 https://example.org/dav/。HTTP 连接会明文传输凭据和文件。",
                2048,
            ),
            Setting::WebUser => ("settings-webdav-user-input", "匿名访问可留空。", 256),
            Setting::WebPassword => (
                "settings-webdav-password-input",
                "输入应用专用密码。留空可清除。",
                512,
            ),
            Setting::CdnVideo => (
                "settings-cdn-input",
                "留空使用本次打开应用后最近播放的在线视频。",
                1024,
            ),
            Setting::Proxy => (
                "settings-proxy-input",
                "输入地址和端口，如 http://127.0.0.1:7890。支持 HTTP、SOCKS5 和 SOCKS5H，不含账号密码。",
                512,
            ),
            Setting::Visual(Visual::Seed) => {
                ("settings-color-input", "六位十六进制，如 #4385D9。", 7)
            }
            Setting::CardWidth(_) => (
                "settings-width-input",
                "输入 160–520 dp 的整数，留空跟随密度。选择密度预设会重置两项宽度。",
                8,
            ),
            Setting::Rates => return self.rates_dialog(),
            Setting::Filter(field) => ("feed-input", feed::hint(field), MAX_INPUT),
            _ => ("settings-input", "", MAX_INPUT),
        };
        let prompt = match setting {
            Setting::WebPassword => {
                host::post(host::SECURE, Value::Bool(true));
                cleanup(|| host::post(host::SECURE, Value::Bool(false)));
                Prompt::Credential(setting.title(), limit, self.text.input, true)
            }
            Setting::CdnVideo
            | Setting::SponsorServer
            | Setting::SponsorUserId
            | Setting::WebAddress
            | Setting::WebUser
            | Setting::Proxy => Prompt::Credential(setting.title(), limit, self.text.input, false),
            _ => Prompt::Save(setting.title(), limit, self.text.input),
        };
        filter_dialog(
            self.shell,
            self.text.draft,
            id,
            prompt,
            move || {
                let error = self.text.error.get();
                if self.busy.get() {
                    "正在保存…".to_owned()
                } else if error.is_empty() {
                    hint.to_owned()
                } else {
                    error
                }
            },
            move || self.close_text(),
            move |v| self.submit(setting, v),
        )
    }
}
