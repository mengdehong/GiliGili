use super::*;
use crate::sidebar::Sidebar;
use app_core::dynamics::AttachmentKind;
use app_core::feed::preferences::FilterField;
use mobile_client::preferences::appearance::{
    AccentChoice, AppearanceMode, DarkTheme, FONT_SCALES, LightTheme,
};
use mobile_client::preferences::feed::TextField;
use mobile_client::preferences::navigation::MineStart;
use mobile_client::preferences::subtitles::CaptionStyle;
use ui_model::navigation::{FeedTab, FilmTab, LiveTab, PgcMode, with_last_tab};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Setting {
    Muted,
    Autoplay,
    EnterFullscreen,
    ExitFullscreen,
    ProgressStyle,
    VolumeBalance,
    VodSize,
    LiveSize,
    VodDuration,
    LiveDuration,
    PauseDisconnect,
    SystemControls,
    PrivateTitle,
    TrackButtons,
    Comment(Control),
    Rate,
    Rates,
    AudioQualityChoice,
    LiveQualityChoice,
    PreferredCodec,
    Hold,
    Quality,
    Remember,
    Proxy,
    Http2,
    RetryCount,
    RetryDelay,
    CdnVideo,
    CdnStart,
    CacheUsage,
    CacheLimit,
    ClearCache,
    OfflineMedia,
    LocalHistory,
    ClearSearch,
    CopyInfo,
    Repository,
    Feedback,
    Export,
    Import,
    Reset,
    WebAddress,
    WebUser,
    WebPassword,
    WebCheck,
    WebUpload,
    WebRestore,
    WatchSync,
    EndBehavior,
    Skip,
    Credits(PgcKind),
    Badge(app_core::messages::NoticeKind),
    Message(messages::Item),
    CloudSync,
    CloudRefresh,
    CloudCopy,
    CloudRemove,
    CloudUpload,
    SponsorEnabled,
    SponsorMinimum,
    SponsorServer,
    SponsorCheck,
    Community(app_core::segments::Category),
    SubtitlePolicy,
    CaptionPosition,
    CaptionScale,
    FullscreenScale,
    CaptionWeight,
    CaptionOutline,
    CaptionOpacity,
    CaptionSide,
    CaptionInset,
    DragCaptions,
    Rules,
    Feed,
    Navigation,
    SearchStart,
    DynamicsStart,
    LiveStart,
    AnimeStart,
    FilmStart,
    MineStart,
    Density,
    CardWidth(CardList),
    ThemeMode,
    DayTheme,
    NightTheme,
    AccentColor,
    FontSize,
    ManageAccounts,
    Space(mobile_client::creator::Section),
    QuickFavorite,
    FavoriteFolder,
    Shortcuts,
    Binding(ui_model::shortcuts::Shortcut, &'static str),
    ResetKeys,
    Visual(personal::Visual),
    Source,
    Keep,
    Search(Option<SearchHint>),
    More(Detail),
    Order(navigation::Group),
    Width(Sidebar),
    Filter(TextField),
    Exempt,
    Related,
    VideoComments,
    SeriesComments,
    Location,
    Vip,
    Level,
    AuthorLiked,
    RecordSent,
    CheckVisibility,
    Commercial,
    Description,
    MentionsOnly,
    CommercialPost,
    CommentWords,
    PostWords,
    FoldLines,
    MentionLimit,
    Attachment(AttachmentKind),
    Blocked(blocks::Kind),
    AddBlock(blocks::Kind),
}

impl Setting {
    pub(super) fn id(self) -> &'static str {
        self.info().0
    }

    pub(super) fn title(self) -> &'static str {
        self.info().1
    }

    fn info(self) -> (&'static str, &'static str) {
        match self {
            Self::Space(section) => (
                match section {
                    mobile_client::creator::Section::Profile => "settings-space-profile",
                    mobile_client::creator::Section::Security => "settings-space-security",
                    mobile_client::creator::Section::Privacy => "settings-space-privacy",
                    mobile_client::creator::Section::Coins => "settings-space-coins",
                    mobile_client::creator::Section::Experience => "settings-space-experience",
                },
                section.label(),
            ),
            Self::QuickFavorite => ("settings-quick-favorite", "快速收藏"),
            Self::FavoriteFolder => ("settings-favorite-folder", "默认收藏夹"),
            Self::VideoComments => ("settings-video-comments", "视频评论区"),
            Self::SeriesComments => ("settings-series-comments", "番剧与影视评论区"),
            Self::Location => ("settings-ip-location", "IP 属地"),
            Self::Vip => ("settings-vip", "大会员标识"),
            Self::Level => ("settings-level", "用户等级"),
            Self::AuthorLiked => ("settings-author-liked", "UP 主点赞"),
            Self::RecordSent => ("settings-record-sent", "记录已发送评论"),
            Self::CheckVisibility => ("settings-check-visibility", "发布后检查游客可见性"),
            Self::Commercial => ("settings-commercial", "屏蔽带货评论"),
            Self::Description => ("settings-description", "屏蔽复制视频简介的评论"),
            Self::MentionsOnly => ("settings-mentions-only", "屏蔽只包含 @ 用户的评论"),
            Self::CommercialPost => ("settings-commercial-post", "屏蔽带货动态"),
            Self::FoldLines => ("settings-fold-lines", "长评论折叠行数"),
            Self::MentionLimit => ("settings-mention-limit", "@ 人数过滤"),
            Self::CommentWords => ("settings-comment-words", "评论关键词"),
            Self::PostWords => ("settings-post-words", "动态关键词"),
            Self::Attachment(kind) => match kind {
                AttachmentKind::Game => ("settings-post-game", "游戏推广"),
                AttachmentKind::Product => ("settings-post-product", "商品"),
                AttachmentKind::SupporterLottery => ("settings-post-lottery", "充电抽奖"),
                AttachmentKind::Common => ("settings-post-common", "其他通用卡片"),
            },
            Self::More(detail) => detail.info(),
            Self::SearchStart => ("settings-search-start", "搜索默认分类"),
            Self::DynamicsStart => ("settings-dynamics-start", "动态默认子页"),
            Self::LiveStart => ("settings-live-start", "直播默认子页"),
            Self::AnimeStart => ("settings-anime-start", "番剧默认子页"),
            Self::FilmStart => ("settings-film-start", "影视默认子页"),
            Self::MineStart => ("settings-mine-start", "“我的”默认子页"),
            Self::Order(group) => (group.id(), group.title()),
            Self::Width(side) => (
                match side {
                    Sidebar::Navigation => "settings-rail-width",
                    Sidebar::Detail => "settings-detail-width",
                    Sidebar::Fullscreen => "settings-fullscreen-width",
                },
                side.title(),
            ),
            Self::Filter(field) => (
                match field {
                    TextField::Titles => "settings-title-words",
                    TextField::Categories => "settings-category-words",
                    TextField::Rule(FilterField::Pattern) => "settings-title-pattern",
                    TextField::Rule(FilterField::Duration) => "settings-min-duration",
                    TextField::Rule(FilterField::Views) => "settings-min-views",
                    TextField::Rule(FilterField::Likes) => "settings-min-likes",
                },
                field.label(),
            ),
            Self::Exempt => ("settings-exempt", "已关注 UP 主豁免"),
            Self::Related => ("settings-related", "同时过滤相关推荐"),
            Self::Blocked(kind) => kind.info(false),
            Self::AddBlock(kind) => kind.info(true),
            Self::Source => ("settings-source", "首页推荐来源"),
            Self::Keep => ("settings-keep", "刷新时保留已加载的推荐"),
            Self::Search(None) => ("settings-search-record", "记录搜索历史"),
            Self::Search(Some(SearchHint::Suggestions)) => {
                ("settings-search-suggestions", "搜索联想")
            }
            Self::Search(Some(SearchHint::Hot)) => ("settings-search-hot", "热搜"),
            Self::Search(Some(SearchHint::Discovery)) => ("settings-search-discovery", "搜索发现"),
            Self::Search(Some(SearchHint::Default)) => ("settings-search-default", "默认搜索词"),
            Self::ManageAccounts => ("settings-manage-accounts", "账号管理"),
            Self::Shortcuts => ("settings-shortcuts", "键盘快捷键"),
            Self::ResetKeys => ("settings-reset-keys", "恢复所有默认快捷键"),
            Self::Binding(action, id) => (id, keyboard::title(action)),
            Self::Muted => ("settings-muted", "默认静音"),
            Self::Autoplay => ("settings-autoplay", "自动播放"),
            Self::EnterFullscreen => ("settings-enter-fullscreen", "开始播放时进入全屏"),
            Self::ExitFullscreen => ("settings-exit-fullscreen", "播放结束时退出全屏"),
            Self::ProgressStyle => ("settings-progress-style", "控件收起时的进度条"),
            Self::VolumeBalance => ("settings-volume-balance", "自动平衡视频音量"),
            Self::VodSize => ("settings-vod-buffer-size", "点播缓冲大小"),
            Self::LiveSize => ("settings-live-buffer-size", "直播缓冲大小"),
            Self::VodDuration => ("settings-vod-buffer-duration", "点播缓冲时长"),
            Self::LiveDuration => ("settings-live-buffer-duration", "直播缓冲时长"),
            Self::PauseDisconnect => ("settings-pause-disconnect", "音频设备断开时自动暂停"),
            Self::SystemControls => ("settings-system-media", "接入系统媒体控制"),
            Self::PrivateTitle => ("settings-private-title", "隐藏锁屏和通知中的标题"),
            Self::TrackButtons => ("settings-track-buttons", "媒体键「上一曲 / 下一曲」"),
            Self::Comment(control) => (comment_setting(control).0, control.label()),
            Self::Rate => ("settings-rate", "播放倍速"),
            Self::Rates => ("settings-rates", "自定义倍速列表"),
            Self::AudioQualityChoice => ("settings-audio-quality", "默认音质"),
            Self::LiveQualityChoice => ("settings-live-quality", "直播清晰度"),
            Self::PreferredCodec => ("settings-codec", "首选视频编码"),
            Self::Hold => ("settings-hold", "长按临时倍速"),
            Self::Quality => ("settings-quality", "默认清晰度"),
            Self::Proxy => ("settings-proxy", "代理服务器"),
            Self::Http2 => ("settings-http2", "启用 HTTP/2"),
            Self::RetryCount => ("settings-retry-count", "失败重试次数"),
            Self::RetryDelay => ("settings-retry-delay", "重试间隔"),
            Self::CdnVideo => ("settings-cdn-video", "视频链接或 BV 号"),
            Self::CdnStart => ("settings-cdn-start", "测试播放线路"),
            Self::CacheUsage => ("settings-cache-usage", "HTTP 缓存 / 页面缓存"),
            Self::CacheLimit => ("settings-cache-limit", "HTTP 缓存上限"),
            Self::ClearCache => ("settings-clear-cache", "清理缓存"),
            Self::OfflineMedia => ("settings-offline-media", "离线下载"),
            Self::LocalHistory => ("settings-local-history", "本机观看历史"),
            Self::ClearSearch => ("settings-clear-search", "本机搜索记录"),
            Self::CopyInfo => ("settings-copy-info", "复制诊断信息"),
            Self::Repository => ("settings-repository", "项目主页"),
            Self::Feedback => ("settings-feedback", "问题反馈"),
            Self::Export => ("settings-export", "导出设置"),
            Self::Import => ("settings-import", "从文件恢复"),
            Self::Reset => ("settings-reset", "恢复默认设置"),
            Self::WebAddress => ("settings-webdav-address", "WebDAV 目录地址"),
            Self::WebUser => ("settings-webdav-user", "用户名"),
            Self::WebPassword => ("settings-webdav-password", "密码"),
            Self::WebCheck => ("settings-webdav-check", "测试连接"),
            Self::WebUpload => ("settings-webdav-upload", "上传设置"),
            Self::WebRestore => ("settings-webdav-restore", "从 WebDAV 恢复"),
            Self::Remember => ("settings-remember", "本机观看和搜索记录"),
            Self::WatchSync => ("settings-watch-sync", "同步观看进度到哔哩哔哩"),
            Self::EndBehavior => ("settings-end-behavior", "播完后"),
            Self::Skip => ("settings-skip", "快进与快退步长"),
            Self::Badge(kind) => {
                use app_core::messages::NoticeKind;
                let id = match kind {
                    NoticeKind::Reply => "settings-badge-reply",
                    NoticeKind::Mention => "settings-badge-mention",
                    NoticeKind::Like => "settings-badge-like",
                    NoticeKind::System => "settings-badge-system",
                };
                (id, kind.label())
            }
            Self::Message(item) => item.info(),
            Self::CloudSync => ("settings-cloud-enabled", "同步主账号的屏蔽规则"),
            Self::CloudRefresh => ("settings-cloud-refresh", "刷新云端规则"),
            Self::CloudCopy => ("settings-cloud-copy", "查看云端规则与复制到本机"),
            Self::CloudUpload => ("settings-cloud-upload", "复制本机规则到云端"),
            Self::CloudRemove => ("settings-cloud-remove", "删除云端规则"),
            Self::SponsorEnabled => ("settings-sponsor-enabled", "启用空降助手"),
            Self::SponsorMinimum => ("settings-sponsor-minimum", "最短片段时长"),
            Self::SponsorServer => ("settings-sponsor-address", "空降助手服务器"),
            Self::SponsorCheck => ("settings-sponsor-check", "测试服务器连接"),
            Self::Community(kind) => (sponsor::id(kind), kind.label()),
            Self::Credits(kind) => (
                match kind {
                    PgcKind::Opening => "settings-opening",
                    PgcKind::Ending => "settings-ending",
                },
                kind.label(),
            ),
            Self::SubtitlePolicy => ("settings-subtitles", "默认字幕"),
            Self::CaptionPosition => ("settings-caption-position", "字幕位置"),
            Self::CaptionScale => ("settings-caption-scale", "窗口字幕大小"),
            Self::FullscreenScale => ("settings-caption-fullscreen-scale", "全屏字幕大小"),
            Self::CaptionWeight => ("settings-caption-weight", "字幕字重"),
            Self::CaptionOutline => ("settings-caption-outline", "字幕描边"),
            Self::CaptionOpacity => ("settings-caption-opacity", "字幕背景不透明度"),
            Self::CaptionSide => ("settings-caption-side", "字幕左右留白"),
            Self::CaptionInset => ("settings-caption-inset", "字幕上下留白"),
            Self::DragCaptions => ("settings-drag-captions", "允许拖动字幕"),
            Self::Rules => ("settings-comment-rules", "弹幕屏蔽规则"),
            Self::Feed => ("settings-feed", "首页推荐与过滤"),
            Self::Navigation => ("settings-home-start", "启动时打开"),
            Self::ThemeMode => ("settings-mode", "外观模式"),
            Self::DayTheme => ("settings-light-theme", "浅色主题"),
            Self::NightTheme => ("settings-dark-theme", "深色主题"),
            Self::AccentColor => ("settings-accent", "强调色"),
            Self::Visual(item) => item.info(),
            Self::FontSize => ("settings-text-size", "文字大小"),
            Self::Density => ("settings-density", "卡片密度"),
            Self::CardWidth(CardList::Browse) => ("settings-browse-width", "浏览卡片最小宽度"),
            Self::CardWidth(CardList::Search) => ("settings-search-width", "搜索卡片最小宽度"),
        }
    }

    /// Helper description adapted to the active [`InputMode`] so touch phones
    /// never show remote-only hints and Apple TV never shows Android-only Menu hints.
    pub(super) fn description(self, input: InputMode) -> &'static str {
        match self {
            Self::DragCaptions => "在视频中上下拖动字幕，松手后保存为默认位置。",
            Self::VolumeBalance => "使用视频响度信息，减少切换视频时的音量落差。",
            Self::VodSize => "调大缓冲可能增加内存占用。",
            Self::LiveDuration => "缓冲时间越长，直播延迟可能越大。",
            Self::Blocked(kind) => kind.description(),
            Self::Visual(item) => item.description(),
            Self::QuickFavorite => {
                "设置默认收藏夹后，点击收藏可直接加入或移出，长按可选择其他收藏夹。"
            }
            Self::CheckVisibility => "发送评论或回复后，以游客身份检查是否可见。",
            Self::RecordSent => "在视频评论区的「我的」中查看。关闭后保留已记录的评论。",
            Self::CommercialPost => "同时隐藏转发这些动态的内容。",
            Self::PostWords => "检查标题、正文、附加卡片及转发原文。",
            Self::MentionLimit => "达到所选人数时隐藏评论。",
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
            Self::Rates => "播放器和快捷键共用。移除当前默认倍速后恢复为 1×。",
            Self::PreferredCodec => "仅使用设备支持的编码。首选编码不可用时按设备顺序回退。",
            Self::LiveQualityChoice => "自动模式下遇到持续卡顿会尝试降低清晰度。",
            Self::AudioQualityChoice => "不提供该音轨时选择接近的音质。",
            Self::Quality => "可用清晰度取决于片源和账号权限。",
            Self::WatchSync => {
                "使用观看记录账号续播并上报进度。游客、不记记录或云端暂停记录时不同步。"
            }
            Self::Proxy => "用于应用接口请求，不改变系统图片加载或原生播放器的网络设置。",
            Self::CdnStart => "最多测试 4 条线路，每条读取不超过 256 KiB 的视频数据。",
            Self::CacheUsage => "不含离线下载和系统图片缓存。",
            Self::ClearCache => "清理请求与页面缓存，保留下载和个人数据。",
            Self::CopyInfo => "仅复制上方环境信息，不含账号、播放记录或网络地址。",
            Self::Export => {
                "包含外观、导航、播放和屏蔽规则。文件为明文，不含账号、历史和网络配置。"
            }
            Self::Import => "仅支持移动端导出的 JSON 文件。",
            Self::Reset => "保留账号、记录与同步偏好、收藏夹关联和离线下载。",
            Self::WebAddress => "填写完整目录地址。地址和凭据只用于本次操作，离开此页后清除。",
            Self::WebUpload => "上传明文设置和过滤规则，使用独立的移动端备份文件。",
            Self::Remember => {
                "「本次不记」只在本次运行有效，「始终不记」在重启后仍生效。已有记录会保留。"
            }
            Self::SystemControls => {
                "关闭后不在系统中显示播放状态。主动开启后台音频时仍保留播放通知。"
            }
            Self::PrivateTitle => "不记进度时始终隐藏标题。下次播放生效。",
            Self::TrackButtons => "没有播放队列时使用快进快退。",
            Self::EndBehavior => "「跟随来源」仅在队列中连播。",
            Self::More(Detail::Badges) => "仅影响本机侧栏和消息页的计数，不会修改账号的提醒设置。",
            Self::Message(item) => item.help(),
            Self::CloudSync => "播放时同时使用本机与哔哩哔哩的规则。关闭后仅使用本机规则。",
            Self::CloudCopy => "支持复制关键词和兼容的正则。账号屏蔽的用户仅在云端生效。",
            Self::CloudUpload => "逐条选择并确认。不会自动上传本机规则。",
            Self::CloudRemove => "影响同一账号的其他设备，不会删除本机副本。",
            Self::SponsorEnabled => {
                "播放普通视频时向社区服务器发送视频和分 P 标识，按标记跳过或静音。番剧使用官方标记。"
            }
            Self::SponsorMinimum => "更短的片段仅在进度条上标记。",
            Self::Community(app_core::segments::Category::Jumpscare) => {
                "按社区标记临时静音，结束后恢复原音量。"
            }
            Self::Credits(PgcKind::Opening) => "片头片尾使用官方标记，跳过后可拖回重看。",
            Self::SubtitlePolicy => {
                "优先人工字幕。「仅静音 AI」只在静音且没有人工字幕时启用 AI 字幕。"
            }
            Self::Rules => "仅本机生效，在线和离线点播共用。",
            _ => "",
        }
    }

    pub(super) fn field(self, p: &Preferences) -> Field {
        use Field::*;
        match self {
            Self::VideoComments => toggle(p.comments.show_video, |p, v| p.comments.show_video = v),
            Self::SeriesComments => {
                toggle(p.comments.show_bangumi, |p, v| p.comments.show_bangumi = v)
            }
            Self::Location => toggle(p.comments.show_ip_location, |p, v| {
                p.comments.show_ip_location = v
            }),
            Self::Vip => toggle(p.comments.show_vip, |p, v| p.comments.show_vip = v),
            Self::Level => toggle(p.comments.show_level, |p, v| p.comments.show_level = v),
            Self::AuthorLiked => toggle(p.comments.show_author_liked, |p, v| {
                p.comments.show_author_liked = v
            }),
            Self::RecordSent => toggle(p.comments.record_sent, |p, v| p.comments.record_sent = v),
            Self::CheckVisibility => toggle(p.interactions.check_visibility, |p, v| {
                p.interactions.check_visibility = v
            }),
            Self::Commercial => toggle(p.comments.hide_commercial, |p, v| {
                p.comments.hide_commercial = v
            }),
            Self::Description => toggle(p.comments.hide_description, |p, v| {
                p.comments.hide_description = v
            }),
            Self::MentionsOnly => toggle(p.comments.hide_mentions_only, |p, v| {
                p.comments.hide_mentions_only = v
            }),
            Self::CommercialPost => toggle(p.dynamics.hide_commercial, |p, v| {
                p.dynamics.hide_commercial = v
            }),
            Self::FoldLines => choices(
                p.comments.fold_lines,
                (0..=30).map(|n| {
                    (
                        n,
                        if n == 0 {
                            "不折叠".into()
                        } else {
                            format!("{n} 行")
                        },
                    )
                }),
                |p, v| p.comments.fold_lines = v,
            ),
            Self::MentionLimit => choices(
                p.comments.mention_limit,
                (0..=30).map(|n| {
                    (
                        n,
                        if n == 0 {
                            "关闭".into()
                        } else {
                            format!("{n} 人")
                        },
                    )
                }),
                |p, v| p.comments.mention_limit = v,
            ),
            Self::CommentWords => Link(format!("{} 个", p.comments.keywords.len())),
            Self::PostWords => Link(format!("{} 个", p.dynamics.keywords.len())),
            Self::Attachment(kind) => {
                toggle(p.dynamics.hidden_cards.contains(&kind), move |p, b| {
                    if b {
                        p.dynamics.hidden_cards.insert(kind);
                    } else {
                        p.dynamics.hidden_cards.remove(&kind);
                    }
                })
            }
            Self::More(detail) => Link(detail.summary(p)),
            Self::SearchStart => choices(
                p.navigation.search_start,
                app_core::search::Category::ALL.map(|tab| (tab, tab.label())),
                |p, tab| p.navigation.search_start = tab,
            ),
            Self::DynamicsStart => choices(
                p.navigation.dynamics_start,
                with_last_tab(FeedTab::TABS),
                |p, tab| p.navigation.dynamics_start = tab,
            ),
            Self::LiveStart => choices(
                p.navigation.live_start,
                with_last_tab(LiveTab::TABS),
                |p, tab| p.navigation.live_start = tab,
            ),
            Self::AnimeStart => choices(
                p.navigation.anime_start,
                with_last_tab(PgcMode::ANIME_TABS),
                |p, tab| p.navigation.anime_start = tab,
            ),
            Self::FilmStart => choices(
                p.navigation.film_start,
                with_last_tab(FilmTab::tabs(FilmTab::DEFAULT_CATEGORY)),
                |p, tab| p.navigation.film_start = tab,
            ),
            Self::MineStart => choices(
                p.navigation.mine_start,
                [
                    (MineStart::Media, "媒体库"),
                    (MineStart::Favorites, "收藏"),
                    (MineStart::Profile, "空间"),
                ],
                |p, tab| p.navigation.mine_start = tab,
            ),
            Self::Order(_) => Link(String::new()),
            Self::Width(side) => Link(navigation::width_label(side, side.value(p.sidebars))),
            Self::Filter(field) => Link(feed::detail(field, &p.feed)),
            Self::Exempt => toggle(p.feed.filters.exempt_followed, |p, b| {
                p.feed.filters.exempt_followed = b
            }),
            Self::Related => toggle(p.feed.filters.apply_to_related, |p, b| {
                p.feed.filters.apply_to_related = b
            }),
            Self::Blocked(_) => Link("管理".into()),
            Self::AddBlock(_) => Link("输入 UID".into()),
            Self::Source => choices(
                p.feed.source,
                app_core::feed::preferences::FeedPrefs::SOURCES,
                |p, v| p.feed.source = v,
            ),
            Self::Keep => toggle(p.feed.keep_on_refresh, |p, b| p.feed.keep_on_refresh = b),
            Self::Search(hint) => Switch(p.search.is_some_and(|o| o.get(hint)), None),
            Self::Autoplay => toggle(p.autoplay, |p, b| p.autoplay = b),
            Self::EnterFullscreen => toggle(p.enter_fullscreen, |p, b| p.enter_fullscreen = b),
            Self::ExitFullscreen => toggle(p.exit_fullscreen, |p, b| p.exit_fullscreen = b),
            Self::ProgressStyle => choices(
                p.progress_style,
                ui_model::playlist::PROGRESS_STYLES,
                |p, v| p.progress_style = v,
            ),
            Self::Muted => toggle(p.muted, |p, b| p.muted = b),
            Self::VolumeBalance => toggle(p.volume_balance, |p, b| p.volume_balance = b),
            Self::VodSize | Self::LiveSize => {
                let live = self == Self::LiveSize;
                choices(
                    if live {
                        p.live_buffer.mib
                    } else {
                        p.vod_buffer.mib
                    },
                    mobile_client::preferences::BUFFER_MIB.map(|v| (v, format!("{v} MiB"))),
                    move |p, v| {
                        if live {
                            p.live_buffer.mib = v
                        } else {
                            p.vod_buffer.mib = v
                        }
                    },
                )
            }
            Self::VodDuration | Self::LiveDuration => {
                let live = self == Self::LiveDuration;
                choices(
                    if live {
                        p.live_buffer.seconds
                    } else {
                        p.vod_buffer.seconds
                    },
                    mobile_client::preferences::BUFFER_SECONDS.map(|v| (v, format!("{v} 秒"))),
                    move |p, v| {
                        if live {
                            p.live_buffer.seconds = v
                        } else {
                            p.vod_buffer.seconds = v
                        }
                    },
                )
            }
            Self::PauseDisconnect => toggle(p.system_media.pause_on_disconnect, |p, b| {
                p.system_media.pause_on_disconnect = b
            }),
            Self::SystemControls => {
                toggle(p.system_media.enabled, |p, b| p.system_media.enabled = b)
            }
            Self::PrivateTitle => toggle(p.system_media.hide_metadata, |p, b| {
                p.system_media.hide_metadata = b
            }),
            Self::TrackButtons => {
                use app_core::system_media::MediaTrackButtons;
                choices(
                    p.system_media.track_buttons,
                    [
                        (MediaTrackButtons::Episodes, "切换选集"),
                        (MediaTrackButtons::Seek, "快进快退"),
                    ],
                    |p, v| p.system_media.track_buttons = v,
                )
            }
            Self::Comment(control) if control.toggle() => {
                toggle(control.selected(&p.danmaku) == 1, move |p, b| {
                    control.apply(&mut p.danmaku, usize::from(b))
                })
            }
            Self::Comment(control) => Menu {
                selected: control.selected(&p.danmaku),
                labels: control.labels(&p.danmaku),
                write: Box::new(move |p, i| control.apply(&mut p.danmaku, i)),
            },
            Self::CloudSync => toggle(p.danmaku.sync_rules(), |p, enabled| {
                p.danmaku.set_sync_rules(enabled)
            }),
            Self::CloudRefresh | Self::CloudCopy | Self::CloudRemove | Self::CloudUpload => {
                Link(String::new())
            }
            Self::SponsorEnabled => toggle(p.sponsor.enabled(), |p, enabled| {
                p.sponsor.set_enabled(enabled)
            }),
            Self::Badge(kind) => {
                let badge = ui_model::messages::badge::BadgeSource::Notice(kind);
                toggle(badge.enabled(p.badges), move |p, enabled| {
                    *badge.flag(&mut p.badges) = enabled
                })
            }
            Self::Message(messages::Item::Toggle(_)) => Switch(false, None),
            Self::Message(_) | Self::Space(_) => Link(String::new()),
            Self::SponsorMinimum => Link(format!("{} 秒", p.sponsor.minimum())),
            Self::SponsorServer => Link(sponsor::address(p).into()),
            Self::SponsorCheck => Link(String::new()),
            Self::Community(kind) => choices(
                kind.visible_policy(kind.policy(&p.sponsor.categories)),
                kind.policies()
                    .iter()
                    .map(|&policy| (policy, kind.policy_label(policy))),
                move |p, policy| {
                    p.sponsor.categories.insert(kind, policy);
                },
            ),
            Self::Credits(kind) => choices(
                p.segments().for_pgc(kind),
                Policy::ALL.map(|v| (v, v.label())),
                move |p, v| match kind {
                    PgcKind::Opening => p.opening = v,
                    PgcKind::Ending => p.ending = v,
                },
            ),
            Self::Visual(item) => item.field(p),
            Self::ThemeMode => choices(p.appearance.mode, AppearanceMode::ALL, |p, v| {
                p.appearance.mode = v
            }),
            Self::DayTheme => choices(
                p.appearance.light,
                LightTheme::ALL.map(|v| (v, v.label())),
                |p, v| {
                    p.appearance.light = v;
                    p.appearance.source = Default::default();
                },
            ),
            Self::NightTheme => choices(
                p.appearance.dark,
                DarkTheme::ALL.map(|v| (v, v.label())),
                |p, v| {
                    p.appearance.dark = v;
                    p.appearance.source = Default::default();
                },
            ),
            Self::AccentColor => choices(p.appearance.accent, AccentChoice::ALL, |p, v| {
                p.appearance.accent = v;
                p.appearance.source = Default::default();
            }),
            Self::FontSize => choices(
                p.appearance.font_scale,
                std::iter::once((None, "跟随系统".to_owned()))
                    .chain(FONT_SCALES.iter().map(|&v| (Some(v), format!("{v}%")))),
                |p, v| p.appearance.font_scale = v,
            ),
            Self::Density => {
                let custom = p.card_widths.custom();
                choices(
                    (!custom).then_some(p.card_density),
                    CardDensity::ALL
                        .into_iter()
                        .map(|v| (Some(v), v.label()))
                        .chain(custom.then_some((None, "自定义"))),
                    |p, preset| {
                        if let Some(density) = preset {
                            p.card_density = density;
                            p.card_widths = Default::default();
                        }
                    },
                )
            }
            Self::CardWidth(list) => Link(format!("{} dp", p.card_width(list))),
            Self::WatchSync => toggle(p.watch_sync, |p, b| p.watch_sync = b),
            Self::Proxy => {
                use app_core::network::ProxyMode;
                Menu {
                    selected: match p.network.proxy {
                        ProxyMode::System => 0,
                        ProxyMode::Direct => 1,
                        ProxyMode::Manual(_) => 2,
                    },
                    labels: ["跟随系统", "直连", "手动代理"].map(String::from).to_vec(),
                    write: Box::new(|p, i| match i {
                        0 => p.network.proxy = ProxyMode::System,
                        1 => p.network.proxy = ProxyMode::Direct,
                        _ => {}
                    }),
                }
            }
            Self::Http2 => toggle(p.network.http2, |p, b| p.network.http2 = b),
            Self::RetryCount => choices(
                p.network.retry_count,
                (0..=app_core::NetworkPrefs::MAX_RETRY_COUNT).map(|v| {
                    (
                        v,
                        if v == 0 {
                            "不重试".into()
                        } else {
                            format!("{v} 次")
                        },
                    )
                }),
                |p, v| p.network.retry_count = v,
            ),
            Self::RetryDelay => {
                let mut delays: Vec<_> = (0..=app_core::NetworkPrefs::MAX_RETRY_DELAY_MS)
                    .step_by(100)
                    .collect();
                delays.push(p.network.retry_delay_ms);
                delays.sort_unstable();
                delays.dedup();
                choices(
                    p.network.retry_delay_ms,
                    delays.into_iter().map(|v| (v, format!("{v} 毫秒"))),
                    |p, v| p.network.retry_delay_ms = v,
                )
            }
            Self::CacheLimit => {
                let mut limits = mobile_client::maintenance::CACHE_LIMITS.to_vec();
                limits.push(p.network.cache_max_bytes);
                limits.sort_unstable();
                limits.dedup();
                choices(
                    p.network.cache_max_bytes,
                    limits.into_iter().map(|v| {
                        (
                            v,
                            if v == 0 {
                                "已停用".into()
                            } else {
                                ui_model::format::format_bytes(v)
                            },
                        )
                    }),
                    |p, v| p.network.cache_max_bytes = v,
                )
            }
            Self::Export
            | Self::Import
            | Self::WebAddress
            | Self::WebUser
            | Self::WebPassword
            | Self::WebCheck
            | Self::WebUpload
            | Self::WebRestore
            | Self::Reset
            | Self::CdnVideo
            | Self::CdnStart
            | Self::OfflineMedia
            | Self::CacheUsage => Link(String::new()),
            Self::LocalHistory => Link("管理".into()),
            Self::ClearSearch => Link("清空".into()),
            Self::ClearCache => Link("清理".into()),
            Self::CopyInfo => Link("复制".into()),
            Self::Feedback | Self::Repository => Link("GitHub".into()),
            Self::Remember => choices(
                p.history_mode,
                HistoryMode::ALL.map(|v| (v, v.label())),
                |p, v| p.history_mode = v,
            ),
            Self::EndBehavior => choices(p.end_behavior, END_BEHAVIORS, |p, v| p.end_behavior = v),
            Self::Hold => choices(
                p.hold_rate,
                p.rates
                    .iter()
                    .copied()
                    .chain([200, 400].into_iter().filter(|r| !p.rates.contains(r)))
                    .map(HoldRate::Fixed)
                    .chain([HoldRate::Double])
                    .map(|v| {
                        (
                            v,
                            match v {
                                HoldRate::Fixed(rate) => format!("{:.2}×", f64::from(rate) / 100.),
                                HoldRate::Double => "当前速度的两倍，最高 4×".to_owned(),
                            },
                        )
                    }),
                |p, v| p.hold_rate = v,
            ),
            Self::Rate => choices(
                p.rate_percent,
                p.rates
                    .iter()
                    .map(|&v| (v, format!("{:.2}×", f64::from(v) / 100.))),
                |p, v| p.rate_percent = v,
            ),
            Self::Rates => Link(format!("{} 档", p.rates.len())),
            Self::Quality => choices(
                p.quality,
                std::iter::once(VideoQualityPreference::Automatic)
                    .chain(
                        VideoQuality::ALL
                            .iter()
                            .copied()
                            .map(VideoQualityPreference::Fixed),
                    )
                    .map(|v| (v, v.label())),
                |p, v| p.quality = v,
            ),
            Self::AudioQualityChoice => choices(
                p.audio_quality,
                std::iter::once(AudioQualityPreference::Automatic)
                    .chain(
                        AudioQuality::ALL
                            .iter()
                            .map(|q| AudioQualityPreference::Fixed(q.code())),
                    )
                    .map(|v| (v, v.label())),
                |p, v| p.audio_quality = v,
            ),
            Self::LiveQualityChoice => choices(
                p.live_quality,
                std::iter::once(LiveQualityPreference::Automatic)
                    .chain(
                        LiveQuality::ALL
                            .iter()
                            .copied()
                            .map(LiveQualityPreference::Fixed),
                    )
                    .map(|v| (v, v.label())),
                |p, v| p.live_quality = v,
            ),
            Self::PreferredCodec => choices(
                p.preferred_codec,
                std::iter::once((None, "跟随设备"))
                    .chain(Codec::ALL.iter().map(|&v| (Some(v), v.label()))),
                |p, v| p.preferred_codec = v,
            ),
            Self::SubtitlePolicy => choices(p.subtitle_policy, SubtitlePolicy::ALL, |p, v| {
                p.subtitle_policy = v
            }),
            Self::CaptionPosition => choices(
                p.caption_position,
                p.caption_position.choices().map(|v| (v, v.label())),
                |p, v| p.caption_position = v,
            ),
            Self::DragCaptions => toggle(p.drag_captions, |p, v| p.drag_captions = v),
            Self::CaptionScale => choices(
                p.caption_scale,
                CAPTION_SCALES.map(|v| (v, format!("{v}%"))),
                |p, v| p.caption_scale = v,
            ),
            Self::FullscreenScale => choices(
                p.fullscreen_caption_scale,
                std::iter::once((None, "跟随窗口".to_owned()))
                    .chain(CAPTION_SCALES.map(|s| (Some(s), format!("{s}%")))),
                |p, v| p.fullscreen_caption_scale = v,
            ),
            Self::CaptionWeight => choices(
                p.caption_style.weight,
                CaptionStyle::WEIGHTS.map(|v| (v, v.to_string())),
                |p, v| p.caption_style.weight = v,
            ),
            Self::CaptionOutline => choices(
                p.caption_style.outline,
                (0..=media_core::playback::SubtitleOptions::MAX_OUTLINE).map(|v| {
                    (
                        v,
                        if v == 0 {
                            "无".into()
                        } else {
                            format!("{v}×")
                        },
                    )
                }),
                |p, v| p.caption_style.outline = v,
            ),
            Self::CaptionOpacity => choices(
                p.caption_style.opacity,
                CaptionStyle::OPACITIES.map(|v| (v, format!("{v}%"))),
                |p, v| p.caption_style.opacity = v,
            ),
            Self::CaptionSide => choices(
                p.caption_style.side_margin,
                CaptionStyle::SIDE_MARGINS.map(|v| (v, format!("{v}%"))),
                |p, v| p.caption_style.side_margin = v,
            ),
            Self::CaptionInset => choices(
                p.caption_style.bottom_margin,
                CaptionStyle::BOTTOM_MARGINS.map(|v| (v, format!("{v}%"))),
                |p, v| p.caption_style.bottom_margin = v,
            ),
            Self::Skip => choices(
                p.skip_seconds,
                SKIP_SECONDS.map(|v| (v, format!("{v} 秒"))),
                |p, v| p.skip_seconds = v,
            ),
            Self::QuickFavorite => {
                toggle(p.video.quick_favorite, |p, b| p.video.quick_favorite = b)
            }
            Self::ManageAccounts | Self::FavoriteFolder => Link(String::new()),
            Self::Shortcuts => Link("查看".into()),
            Self::ResetKeys => Link(
                if p.shortcuts.is_default() {
                    "默认"
                } else {
                    "自定义"
                }
                .into(),
            ),
            Self::Binding(action, _) => Link(keyboard::value(p, action)),
            Self::Feed => Link(feed::source_label(&p.feed).into()),
            Self::Navigation => Link(p.navigation.home_start.label().into()),
            Self::Rules => Link(format!("{} 条", p.danmaku.rules().len())),
        }
    }

    pub(super) fn value(self, p: &Preferences) -> String {
        match self {
            Self::Hold if p.hold_rate == HoldRate::Double => "当前 2×，最高 4×".into(),
            Self::Comment(control) => control.value(&p.danmaku),
            _ => self.field(p).value(),
        }
    }

    pub(super) fn apply(self, prefs: &Preferences, choice: usize) -> Preferences {
        let mut next = prefs.clone();
        match self.field(prefs) {
            Field::Switch(_, Some(write)) if choice < 2 => write(&mut next, choice == 1),
            Field::Menu { labels, write, .. } if choice < labels.len() => write(&mut next, choice),
            _ => {}
        }
        next
    }
}

type Write<T> = Box<dyn Fn(&mut Preferences, T)>;

pub(super) enum Field {
    Switch(bool, Option<Write<bool>>),
    Menu {
        selected: usize,
        labels: Vec<String>,
        write: Write<usize>,
    },
    Link(String),
}

impl Field {
    pub(super) fn selected(&self) -> usize {
        match self {
            Self::Switch(b, _) => usize::from(*b),
            Self::Menu { selected, .. } => *selected,
            Self::Link(_) => 0,
        }
    }
    pub(super) fn count(&self) -> usize {
        match self {
            Self::Switch(..) => 2,
            Self::Menu { labels, .. } => labels.len(),
            Self::Link(_) => 0,
        }
    }
    pub(super) fn value(self) -> String {
        match self {
            Self::Switch(true, _) => "开启".to_owned(),
            Self::Switch(false, _) => "关闭".to_owned(),
            Self::Menu {
                labels, selected, ..
            } => labels.into_iter().nth(selected).unwrap_or_default(),
            Self::Link(value) => value,
        }
    }
}

fn toggle(checked: bool, write: impl Fn(&mut Preferences, bool) + 'static) -> Field {
    Field::Switch(checked, Some(Box::new(write)))
}

pub(super) fn choices<T: Copy + PartialEq + 'static>(
    current: T,
    entries: impl IntoIterator<Item = (T, impl Into<String>)>,
    change: impl Fn(&mut Preferences, T) + 'static,
) -> Field {
    let (values, labels): (Vec<_>, Vec<_>) =
        entries.into_iter().map(|(v, s)| (v, s.into())).unzip();
    let selected = values
        .iter()
        .position(|v| *v == current)
        .unwrap_or_default();
    Field::Menu {
        selected,
        labels,
        write: Box::new(move |p, i| {
            if let Some(&value) = values.get(i) {
                change(p, value)
            }
        }),
    }
}

fn comment_setting(control: Control) -> (&'static str, &'static str) {
    match control {
        Control::Enabled => ("settings-danmaku", ""),
        Control::Style => ("settings-dm-style", ""),
        Control::WindowSize => ("settings-dm-window-size", ""),
        Control::FullscreenSize => ("settings-dm-fullscreen-size", ""),
        Control::FontWeight => ("settings-dm-font-weight", ""),
        Control::Outline => ("settings-dm-outline", "以标准预设的描边为 100%。"),
        Control::LineHeight => ("settings-dm-line-height", ""),
        Control::Opacity => ("settings-dm-opacity", ""),
        Control::Area => ("settings-dm-area", ""),
        Control::Subjects => ("settings-dm-subjects", "下载在线遮罩会额外消耗流量。"),
        Control::Duration => ("settings-dm-duration", ""),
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

impl Setting {
    pub(super) fn slider(self) -> bool {
        matches!(
            self,
            Self::Visual(
                Visual::Blur | Visual::Mask | Visual::ChromeOpacity | Visual::SurfaceOpacity
            ) | Self::Comment(
                Control::Opacity
                    | Control::Area
                    | Control::Duration
                    | Control::FixedDuration
                    | Control::WindowSize
                    | Control::FullscreenSize
                    | Control::Outline
                    | Control::LineHeight
            ) | Self::CaptionOpacity
                | Self::CaptionScale
                | Self::FullscreenScale
                | Self::CaptionInset
                | Self::CaptionSide
        )
    }
}

impl Editor {
    pub(super) fn segments(
        self,
        setting: Setting,
        labels: Vec<String>,
        selected: Memo<usize>,
        stacked: bool,
    ) -> View {
        let swatch = personal::has_swatch(setting);
        let two_columns = stacked && swatch;
        view()
            .flex_row()
            .items_center()
            .flex_wrap()
            .when(stacked, |v| v.w_full())
            .when(!stacked, |v| v.max_w(px(430.)))
            .rounded(px(10.))
            .p(px(2.))
            .bg(move || tokens::INK.rgba().opacity(0.04))
            .children(labels.into_iter().enumerate().map(move |(i, label)| {
                let active = move || selected.get() == i;
                view()
                    .flex_row()
                    .items_center()
                    .justify_center()
                    .when(two_columns, |v| v.w(relative(0.5)))
                    .px(px(if two_columns { 2. } else { 10. }))
                    .min_h(px(30.))
                    .gap(px(6.))
                    .rounded(px(8.))
                    .role(AccessibilityRole::Button)
                    .label(label.clone())
                    .accessibility_state(move || crate::style::selection(active()))
                    .disabled(move || self.busy.get())
                    .bg(move || {
                        if active() {
                            tokens::ACCENT.rgba().opacity(0.12)
                        } else {
                            tokens::transparent()
                        }
                    })
                    .hover(|v| v.bg(tokens::HOVER))
                    .active(|v| v.opacity(0.7))
                    .children(swatch.then(|| self.swatch(setting, move || Some(i))))
                    .child(
                        text(label)
                            .number_of_lines(1)
                            .text_size(px(13.))
                            .text_color(move || {
                                if active() {
                                    tokens::ACCENT.rgba()
                                } else {
                                    tokens::INK.rgba().opacity(0.78)
                                }
                            }),
                    )
                    .test_id(&format!("{}-option-{i}", setting.id()))
                    .on_press(move || {
                        self.shell.note_touch_input();
                        self.focus_item(setting);
                        if !active() {
                            self.choose_option(setting, i);
                        }
                    })
            }))
    }

    pub(super) fn range(self, setting: Setting, field: Field, stacked: bool) -> View {
        use nsh_base::{SliderValue, slider};
        let Field::Menu { labels, .. } = field else {
            unreachable!()
        };
        let count = labels.len();
        let preview = signal(None::<usize>);
        let current = move || {
            preview
                .get()
                .unwrap_or_else(|| self.shell.preferences.with(|p| setting.field(p).selected()))
        };
        view()
            .flex_row()
            .items_center()
            .gap(px(12.))
            .when(stacked, |v| v.w_full())
            .when(!stacked, |v| v.w(px(322.)))
            .child(
                view().flex_1().child(
                    slider()
                        .min(0.)
                        .max((count - 1) as f64)
                        .step(1.)
                        .disabled(move || self.busy.get())
                        .accessibility_label(setting.title())
                        .value(move || SliderValue::Single(current() as f64))
                        .track_style(|s| s.w_full().h(px(34.)).justify_center())
                        .indicator_style(|s| {
                            s.h(px(3.))
                                .rounded_full()
                                .bg(move || tokens::ACCENT.rgba().opacity(0.2))
                        })
                        .range_style(|s| s.h_full().rounded_full().bg(tokens::ACCENT))
                        .thumb_style(|s| s.size(px(14.)).rounded_full().bg(tokens::ACCENT))
                        .on_change(move |v: &SliderValue| preview.set(Some(v.end() as usize)))
                        .on_change_end(move |v: &SliderValue| {
                            preview.set(None);
                            self.focus_item(setting);
                            if current() != v.end() as usize {
                                self.choose_option(setting, v.end() as usize);
                            }
                        }),
                ),
            )
            .child(
                text(move || {
                    preview
                        .get()
                        .and_then(|i| labels.get(i).cloned())
                        .unwrap_or_else(|| self.shell.preferences.with(|p| setting.value(p)))
                })
                .w(px(64.))
                .text_size(px(13.))
                .text_color(tokens::INK),
            )
    }

    pub(super) fn font_stepper(self, count: usize) -> View {
        let item = Setting::FontSize;
        let index = move || self.shell.preferences.with(|p| item.field(p).selected());
        let step = move |label: &'static str, name: &'static str, delta: i32| {
            let target = move || {
                if delta == 0 {
                    0
                } else if index() == 0 {
                    1 + FONT_SCALES
                        .partition_point(|v| *v < 100)
                        .saturating_add_signed(delta as isize)
                        .min(FONT_SCALES.len() - 1)
                } else {
                    (index() as i32 + delta).clamp(0, count as i32 - 1) as usize
                }
            };
            kit::controls::button(
                self.shell.ui_ctx,
                None,
                label,
                kit::controls::ButtonVariant::Ghost,
                || false,
                || false,
                move || !self.busy.get() && target() != index(),
                move || self.choose_option(item, target()),
            )
            .label(name)
            .test_id(&format!("settings-scale-{delta}"))
            .h(px(32.))
        };
        view()
            .flex_row()
            .items_center()
            .gap(px(4.))
            .child(step("↻", "跟随系统", 0))
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .rounded(px(9.))
                    .bg(move || tokens::INK.rgba().opacity(0.045))
                    .child(step("−", "缩小文字", -1))
                    .child(
                        view().min_w(px(68.)).items_center().child(
                            text(move || self.shell.preferences.with(|p| item.value(p)))
                                .text_size(px(13.))
                                .text_color(tokens::INK),
                        ),
                    )
                    .child(step("+", "放大文字", 1)),
            )
    }
}
