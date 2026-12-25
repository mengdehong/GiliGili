use super::*;
use crate::{
    picker::{Prompt, filter_dialog},
    sidebar::Sidebar,
};
use app_core::feed::preferences::FilterField;
use mobile_client::preferences::feed::{Change, MAX_INPUT, TextField};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Detail {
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
    Network,
    Cdn,
    Cache,
    Backup,
    Diagnostics,
    Sponsor,
}

impl Detail {
    pub(super) fn info(self) -> (&'static str, &'static str) {
        match self {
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
            Self::Cdn => ("settings-cdn", "CDN 测速"),
            Self::Network => ("settings-network", "网络连接"),
            Self::Cache => ("settings-cache", "缓存与本机记录"),
            Self::Backup => ("settings-backup", "备份与恢复"),
            Self::Diagnostics => ("settings-diagnostics", "版本与诊断信息"),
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
            Self::Typeface | Self::Cloud => Category::Danmaku,
            Self::Sponsor => Category::Playback,
            Self::Badges | Self::Inbox | Self::Keywords => Category::Accounts,
            Self::Network | Self::Cdn | Self::Cache | Self::Backup => Category::Data,
            Self::Diagnostics => Category::Privacy,
        }
    }

    pub(super) fn groups(self) -> &'static [Group] {
        use Setting::*;
        match self {
            Self::Blacklist => blocks::GROUPS,
            Self::Badges => {
                use app_core::messages::NoticeKind::*;
                &[(
                    "本机通知计数",
                    &[Badge(Reply), Badge(Mention), Badge(Like), Badge(System)],
                )]
            }
            Self::Inbox => messages::INBOX,
            Self::Keywords => messages::WORDS,
            Self::Cloud => &[
                ("主账号", &[CloudSync, CloudRefresh]),
                ("管理规则", &[CloudCopy, CloudUpload, CloudRemove]),
            ],
            Self::Sponsor => sponsor::GROUPS,
            Self::Diagnostics => &[("反馈问题", &[CopyInfo])],
            Self::Backup => &[
                ("本地文件", &[Export, Import]),
                (
                    "WebDAV",
                    &[
                        WebAddress,
                        WebUser,
                        WebPassword,
                        WebCheck,
                        WebUpload,
                        WebRestore,
                    ],
                ),
                ("重置", &[Reset]),
            ],
            Self::Network => &[
                ("接口请求", &[Proxy, Http2]),
                ("网络重试", &[RetryCount, RetryDelay]),
            ],
            Self::Cdn => &[("测速目标", &[CdnVideo, CdnStart])],
            Self::Cache => &[
                ("请求与页面缓存", &[CacheUsage, CacheLimit, ClearCache]),
                ("本机数据", &[OfflineMedia, LocalHistory, ClearSearch]),
            ],
            Self::Typeface => &[
                (
                    "弹幕字号",
                    &[
                        Comment(Control::WindowSize),
                        Comment(Control::FullscreenSize),
                    ],
                ),
                (
                    "字体与间距",
                    &[
                        Comment(Control::FontWeight),
                        Comment(Control::Outline),
                        Comment(Control::LineHeight),
                    ],
                ),
            ],
            Self::Discussion => &[
                ("显示评论区", &[VideoComments, SeriesComments]),
                ("评论信息", &[Location, Vip, Level, AuthorLiked]),
                ("阅读", &[FoldLines]),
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
                    "屏蔽与门槛",
                    &[
                        Filter(TextField::Titles),
                        Filter(TextField::Rule(FilterField::Pattern)),
                        Filter(TextField::Owners),
                        Filter(TextField::Rule(FilterField::OwnerPattern)),
                        Filter(TextField::Categories),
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
            Self::Network => network::proxy_name(&p.network.proxy).into(),
            Self::Cdn => "延迟与速率".into(),
            Self::Badges => {
                use app_core::messages::NoticeKind;
                use ui_model::messages::badge::BadgeSource;
                let enabled = NoticeKind::ALL
                    .into_iter()
                    .filter(|&kind| BadgeSource::Notice(kind).enabled(p.badges))
                    .count();
                if enabled == NoticeKind::ALL.len() {
                    "全部开启".into()
                } else if enabled == 0 {
                    "全部关闭".into()
                } else {
                    format!("已开启 {enabled} 项")
                }
            }
            Self::Cache if p.network.cache_max_bytes == 0 => "HTTP 缓存已停用".into(),
            Self::Cache => format!("上限 {}", Setting::CacheLimit.value(p)),
            Self::Blacklist => "屏蔽的 UP 主".into(),
            Self::Backup => "本机文件与 WebDAV".into(),
            Self::Diagnostics => env!("CARGO_PKG_VERSION").into(),
            Self::Sponsor => if p.sponsor.enabled() {
                "已开启"
            } else {
                "未开启"
            }
            .into(),
            Self::Cloud | Self::Inbox | Self::Keywords => String::new(),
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
    pub(super) setting: Signal<Option<Setting>>,
    input: ElementRef,
    draft: Signal<String>,
    pub(super) error: Signal<String>,
}

impl TextEdit {
    pub(super) fn new() -> Self {
        Self {
            setting: signal(None),
            input: element_ref(),
            draft: signal(String::new()),
            error: signal(String::new()),
        }
    }
}

impl Editor {
    pub(super) fn detail_header(self, page: Detail) -> View {
        let ctx = self.shell.ui_ctx;
        view()
            .test_id(match page {
                Detail::Blacklist => "blacklist-settings",
                Detail::Discussion => "discussion-settings",
                Detail::Comments => "comment-filters",
                Detail::Posts => "post-filters",
                Detail::Video => "feed-settings",
                Detail::Navigation => "navigation-settings",
                Detail::Typeface => "danmaku-settings",
                Detail::Cloud => "cloud-settings",
                Detail::Badges => "badge-settings",
                Detail::Inbox => "inbox-settings",
                Detail::Keywords => "message-words-settings",
                Detail::Cache => "cache-settings",
                Detail::Network => "network-settings",
                Detail::Cdn => "cdn-settings",
                Detail::Backup => "backup-settings",
                Detail::Diagnostics => "diagnostic-settings",
                Detail::Sponsor => "sponsor-settings",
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

    pub(super) fn leave_detail(self, page: Detail) {
        if self.busy.get_untracked() {
            return;
        }
        let offset = self
            .origin
            .get()
            .filter(|(parent, _)| *parent == page.parent());
        self.select(page.parent());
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
                Setting::Rates => prefs
                    .rates
                    .iter()
                    .map(|v| (f64::from(*v) / 100.).to_string())
                    .collect::<Vec<_>>()
                    .join(", "),
                Setting::Filter(field) => field.saved(&prefs.feed),
                _ => String::new(),
            });
        self.text.draft.set(draft);
        self.text.error.set(String::new());
        self.text.setting.set(Some(setting));
    }

    pub(super) fn close_text(self) {
        if self.busy.get_untracked() {
            return;
        }
        self.text.input.blur();
        dismiss_keyboard();
        self.text.setting.set(None);
        self.text.draft.set(String::new());
        self.text.error.set(String::new());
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
        if matches!(setting, Setting::SponsorServer | Setting::SponsorMinimum) {
            let change = if setting == Setting::SponsorServer {
                prefs.sponsor.set_address(value)
            } else {
                prefs.sponsor.set_minimum(value)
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
        if setting == Setting::Rates {
            match prefs.set_rates(value) {
                Ok(()) => self.persist_then(prefs.normalized(), move || self.close_text()),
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
        match key {
            "back" => self.close_text(),
            "ok" if self.shell.fullscreen_input => self.text.input.focus(),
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
            Setting::Rates => (
                "settings-rates-input",
                "用逗号分隔 0.25–4，如 0.75, 1, 1.5。始终保留 1×，留空恢复默认。",
                2400,
            ),
            Setting::Filter(field) => ("feed-input", feed::hint(field), MAX_INPUT),
            _ => ("settings-input", "", MAX_INPUT),
        };
        let prompt = match setting {
            Setting::WebPassword => {
                host_post("giligili.secure", Value::Bool(true));
                cleanup(|| host_post("giligili.secure", Value::Bool(false)));
                Prompt::Credential(setting.title(), limit, self.text.input, true)
            }
            Setting::CdnVideo
            | Setting::SponsorServer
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
