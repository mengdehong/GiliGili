use super::*;
use crate::kit::controls::ButtonVariant;
use crate::sidebar::Sidebar;
use app_core::dynamics::AttachmentKind;
use app_core::feed::preferences::FilterField;
use media_core::playback::Buffer;
use nsh_client::preferences::appearance::{
    AccentChoice, AppearanceMode, DarkTheme, FONT_SCALES, LightTheme,
};
use nsh_client::preferences::feed::TextField;
use nsh_client::preferences::navigation::MineStart;
use nsh_client::preferences::subtitles::CaptionStyle;
use ui_model::comments::FoldLimit;
use ui_model::navigation::{FeedTab, FilmTab, LiveTab, PgcMode, with_last_tab};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Setting {
    Muted,
    Autoplay,
    EnterFullscreen,
    ExitFullscreen,
    ProgressStyle,
    VolumeBalance,
    AudioDelay,
    VodSize,
    LiveSize,
    VodDuration,
    LiveDuration,
    ResetBuffers,
    PauseDisconnect,
    SystemControls,
    PrivateTitle,
    ClipboardLinks,
    TrackButtons,
    Comment(Control),
    Rate,
    Rates,
    AudioQualityChoice,
    LiveQualityChoice,
    PreferredCodec,
    HardwareDecode,
    SuperResolution,
    Hold,
    Quality,
    CellularQuality,
    Remember,
    Proxy,
    CdnVideo,
    CdnStart,
    CacheUsage,
    ClearCache,
    OfflineMedia,
    ClearOfflineFiles,
    WifiOnlyDownload,
    LocalHistory,
    ClearSearch,
    CopyInfo,
    ErrorLog,
    ClearErrorLog,
    AppUpdate,
    UpdateChannel,
    AutoCheckUpdates,
    SupportLinks,
    Export,
    Import,
    Reset,
    ClearAllData,
    WebAddress,
    WebUser,
    WebPassword,
    WebCheck,
    WebUpload,
    WebRestore,
    WatchSync,
    EndBehavior,
    WatchLaterAutoRemove,
    Skip,
    Credits(PgcKind),
    Badge(ui_model::messages::badge::BadgeSource),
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
    SponsorUserId,
    SponsorCopyUserId,
    SponsorRegenerateUserId,
    Community(app_core::segments::Category),
    SubtitlePolicy,
    CaptionPosition,
    CaptionScale,
    FullscreenScale,
    Typography,
    CaptionWeight,
    CaptionOutline,
    CaptionOpacity,
    CaptionSide,
    CaptionInset,
    DragCaptions,
    Rules,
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
    Space(nsh_client::creator::Section),
    QuickFavorite,
    FavoriteFolder,
    Shortcuts,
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
    FoldDepth,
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
                    nsh_client::creator::Section::Profile => "settings-space-profile",
                    nsh_client::creator::Section::Security => "settings-space-security",
                    nsh_client::creator::Section::Privacy => "settings-space-privacy",
                    nsh_client::creator::Section::Coins => "settings-space-coins",
                    nsh_client::creator::Section::Experience => "settings-space-experience",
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
            Self::FoldDepth => ("settings-fold-depth", "树形回复折叠层数"),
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
                    TextField::Owners => "settings-owner-words",
                    TextField::Categories => "settings-category-words",
                    TextField::Rule(FilterField::Pattern) => "settings-title-pattern",
                    TextField::Rule(FilterField::OwnerPattern) => "settings-owner-pattern",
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
            Self::Muted => ("settings-muted", "默认静音"),
            Self::Autoplay => ("settings-autoplay", "自动播放"),
            Self::EnterFullscreen => ("settings-enter-fullscreen", "开始播放时进入全屏"),
            Self::ExitFullscreen => ("settings-exit-fullscreen", "播放结束时退出全屏"),
            Self::ProgressStyle => ("settings-progress-style", "控件收起时的进度条"),
            Self::VolumeBalance => ("settings-volume-balance", "自动平衡视频音量"),
            Self::AudioDelay => ("settings-audio-delay", "音画同步偏移"),
            Self::VodSize => ("settings-vod-buffer-size", "点播缓冲大小"),
            Self::LiveSize => ("settings-live-buffer-size", "直播缓冲大小"),
            Self::VodDuration => ("settings-vod-buffer-duration", "点播缓冲时长"),
            Self::LiveDuration => ("settings-live-buffer-duration", "直播缓冲时长"),
            Self::ResetBuffers => ("settings-reset-buffers", "恢复默认缓冲设置"),
            Self::PauseDisconnect => ("settings-pause-disconnect", "音频设备断开时自动暂停"),
            Self::SystemControls => ("settings-system-media", "接入系统媒体控制"),
            Self::PrivateTitle => ("settings-private-title", "隐藏锁屏和通知中的播放信息"),
            Self::ClipboardLinks => ("settings-clipboard-links", "回到应用时识别 B 站链接"),
            Self::TrackButtons => ("settings-track-buttons", "媒体键「上一曲 / 下一曲」"),
            Self::Comment(Control::Weight) => (comment_setting(Control::Weight).0, "智能云屏蔽"),
            Self::Comment(control) => (comment_setting(control).0, control.label()),
            Self::Rate => ("settings-rate", "播放倍速"),
            Self::Rates => ("settings-rates", "自定义倍速列表"),
            Self::AudioQualityChoice => ("settings-audio-quality", "默认音质"),
            Self::LiveQualityChoice => ("settings-live-quality", "直播默认画质"),
            Self::PreferredCodec => ("settings-codec", "首选编码"),
            Self::HardwareDecode => ("settings-hardware-decode", "硬件解码模式"),
            Self::SuperResolution => ("settings-super-resolution", "超分辨率"),
            Self::Hold => ("settings-hold", "长按临时倍速"),
            Self::Quality => ("settings-quality", "默认画质"),
            Self::CellularQuality => ("settings-cellular-quality", "移动网络画质"),
            Self::Proxy => ("settings-proxy", "代理设置"),
            Self::CdnVideo => ("settings-cdn-video", "视频链接或 BV 号"),
            Self::CdnStart => ("settings-cdn-start", "测试播放线路"),
            Self::CacheUsage => ("settings-cache-usage", "资源缓存 / 页面缓存"),
            Self::ClearCache => ("settings-clear-cache", "清理缓存"),
            Self::OfflineMedia => ("settings-offline-media", "离线下载"),
            Self::ClearOfflineFiles => ("settings-clear-offline-files", "清理已有离线文件"),
            Self::WifiOnlyDownload => ("settings-wifi-only-download", "仅 Wi-Fi 下载"),
            Self::LocalHistory => ("settings-local-history", "本机观看历史"),
            Self::ClearSearch => ("settings-clear-search", "本机搜索记录"),
            Self::CopyInfo => ("settings-copy-info", "复制诊断信息"),
            Self::ErrorLog => ("settings-error-log", "查看运行日志"),
            Self::ClearErrorLog => ("settings-clear-error-log", "清理运行日志"),
            Self::AppUpdate => ("settings-app-update", "检查更新"),
            Self::UpdateChannel => ("settings-update-channel", "更新通道"),
            Self::AutoCheckUpdates => ("settings-auto-check-updates", "自动检查更新"),
            Self::SupportLinks => ("settings-support", "问题反馈与支持"),
            Self::Export => ("settings-export", "导出设置"),
            Self::Import => ("settings-import", "从文件恢复"),
            Self::Reset => ("settings-reset", "恢复默认设置"),
            Self::ClearAllData => ("settings-clear-all-data", "清除全部数据"),
            Self::WebAddress => ("settings-webdav-address", "WebDAV 目录地址"),
            Self::WebUser => ("settings-webdav-user", "用户名"),
            Self::WebPassword => ("settings-webdav-password", "密码"),
            Self::WebCheck => ("settings-webdav-check", "测试连接"),
            Self::WebUpload => ("settings-webdav-upload", "上传设置"),
            Self::WebRestore => ("settings-webdav-restore", "从 WebDAV 恢复"),
            Self::Remember => ("settings-remember", "本机观看和搜索记录"),
            Self::WatchSync => ("settings-watch-sync", "同步本机观看记录"),
            Self::EndBehavior => ("settings-end-behavior", "播完后"),
            Self::WatchLaterAutoRemove => {
                ("settings-watch-later-auto-remove", "稍后再看播完自动移出")
            }
            Self::Skip => ("settings-skip", "快进与快退步长"),
            Self::Badge(source) => {
                use app_core::messages::NoticeKind;
                use ui_model::messages::badge::BadgeSource;
                let id = match source {
                    BadgeSource::Private => "settings-badge-private",
                    BadgeSource::Notice(NoticeKind::Reply) => "settings-badge-reply",
                    BadgeSource::Notice(NoticeKind::Mention) => "settings-badge-mention",
                    BadgeSource::Notice(NoticeKind::Like) => "settings-badge-like",
                    BadgeSource::Notice(NoticeKind::System) => "settings-badge-system",
                };
                (id, source.label())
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
            Self::SponsorUserId => ("settings-sponsor-user-id", "私人用户 ID"),
            Self::SponsorCopyUserId => ("settings-sponsor-copy-user-id", "复制私人用户 ID"),
            Self::SponsorRegenerateUserId => {
                ("settings-sponsor-regenerate-user-id", "重新生成私人用户 ID")
            }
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
            Self::Typography => ("settings-typography", "字幕精细排版"),
            Self::CaptionWeight => ("settings-caption-weight", "字幕字重"),
            Self::CaptionOutline => ("settings-caption-outline", "字幕描边"),
            Self::CaptionOpacity => ("settings-caption-opacity", "字幕背景不透明度"),
            Self::CaptionSide => ("settings-caption-side", "字幕左右留白"),
            Self::CaptionInset => ("settings-caption-inset", "字幕上下留白"),
            Self::DragCaptions => ("settings-drag-captions", "允许拖动字幕"),
            Self::Rules => ("settings-comment-rules", "弹幕屏蔽规则"),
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

    pub(super) fn description(
        self,
        input: InputMode,
        keyboard_navigation: bool,
        tv: bool,
    ) -> &'static str {
        match self {
            Self::DragCaptions => "在视频中上下拖动字幕，松手后保存为默认位置。",
            Self::VolumeBalance => {
                "使用视频响度信息，减少切换视频时的音量落差。仅作用于点播，下次播放生效。"
            }
            Self::AudioDelay => {
                "微调音频相对画面的延迟，适配蓝牙耳机、音响与回音壁。声音偏慢调负值，偏快调正值。"
            }
            Self::VodSize => "限制点播预读数据量，调大可能增加内存占用。下次播放生效。",
            Self::VodDuration => "网络不稳定时可增加预读时长。下次播放生效。",
            Self::LiveSize => "限制直播预读数据量，调大可能增加内存占用。下次进入直播间生效。",
            Self::LiveDuration => {
                "直播卡顿时可适当增加，缓冲越长直播延迟可能越大。下次进入直播间生效。"
            }
            Self::ResetBuffers => {
                static HELP: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
                    format!(
                        "恢复为点播 {} MiB / {} 秒、直播 {} MiB / {} 秒。",
                        Buffer::VOD.mib,
                        Buffer::VOD.seconds,
                        Buffer::LIVE.mib,
                        Buffer::LIVE.seconds
                    )
                });
                &HELP
            }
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
            Self::Search(None) => "关闭「本机观看和搜索记录」或暂停记录时暂停保存，已有记录保留。",
            Self::Search(Some(SearchHint::Suggestions)) => {
                "仅在搜索页打开联想后，才会向哔哩哔哩发送输入中的关键词。"
            }
            Self::Comment(control) => comment_setting(control).1,
            Self::Hold => match input {
                InputMode::PointerKeyboard if keyboard_navigation => {
                    "按住画面或右方向键加速，松开恢复。"
                }
                InputMode::Touch | InputMode::PointerKeyboard => "长按画面加速，松开恢复。",
                InputMode::DpadRemote => "按住遥控器右方向键加速，松开恢复。",
                InputMode::SiriRemote => "按住遥控器右侧加速，松开恢复。",
            },
            Self::Rates if keyboard_navigation && input == InputMode::PointerKeyboard => {
                "播放器和快捷键共用。移除当前默认倍速后恢复为 1×。"
            }
            Self::Rates => "移除当前默认倍速后恢复为 1×。",
            Self::PreferredCodec => "仅使用设备支持的编码。首选编码不可用时按设备顺序回退。",
            Self::HardwareDecode => {
                "自动模式优先使用硬件解码，遇到画面异常可切换为兼容硬解或软件解码。"
            }
            Self::SuperResolution => {
                "番剧与国创自动使用 Anime4K，其余视频使用通用增强。开启会增加 GPU 功耗。"
            }
            Self::LiveQualityChoice => "自动模式下遇到持续卡顿会尝试降低清晰度。",
            Self::AudioQualityChoice => "不提供该音轨时选择接近的音质。",
            Self::Quality => "可用清晰度取决于片源和账号权限。",
            Self::CellularQuality => "使用移动网络或计费网络时的默认清晰度。",
            Self::WatchSync => {
                "使用观看记录账号续播并上报进度。游客、不记记录或云端暂停记录时不同步。"
            }
            Self::Proxy => "用于应用接口请求，不改变系统图片加载或原生播放器的网络设置。",
            Self::CdnStart => "最多测试 4 条线路，每条读取不超过 256 KiB 的视频数据。",
            Self::CacheUsage => "不含离线下载和系统图片缓存。",
            Self::ClearCache => "清理资源与页面缓存，保留个人数据。",
            Self::ClearOfflineFiles => "删除此前已下载到本机的残留离线缓存文件。",
            Self::WifiOnlyDownload => "开启后仅在 Wi-Fi 或有线网络下下载，使用移动网络时自动暂停。",
            Self::CopyInfo => "仅复制上方环境信息，不含账号、播放记录或网络地址。",
            Self::ErrorLog => "仅记录本机运行警告、错误与异常位置，不含账号凭据或签名链接。",
            Self::ClearErrorLog => "清除本机保存的运行日志，不影响账号、观看记录或设置。",
            Self::UpdateChannel => "正式版更稳定；预览版可提前体验新功能，可能存在尚未解决的问题。",
            Self::AutoCheckUpdates => "启动后检查新版本，15 分钟内不重复检查。不会自动下载或安装。",
            Self::Export => {
                "包含外观、导航、播放、空降助手、过滤和代理设置。文件为明文，不含账号和历史。"
            }
            Self::Import => "仅支持移动端导出的 JSON 文件。",
            Self::Reset => "保留账号、记录与同步偏好、收藏夹关联和离线下载。",
            Self::ClearAllData => {
                "删除本机账号、观看与搜索历史、偏好设置、壁纸与字体、运行日志及离线下载，重启应用后生效。"
            }
            Self::WebAddress => "填写完整目录地址。地址和凭据只用于本次操作，离开此页后清除。",
            Self::WebUpload => "上传明文设置、空降助手、过滤和代理设置，使用独立的移动端备份文件。",
            Self::WebRestore => "从 WebDAV 拉取同步的播放、过滤、空降助手和代理设置。",
            Self::Remember => "关闭后暂停保存本机观看与搜索记录，已有记录保留。",
            Self::SystemControls => {
                "关闭后不在系统中显示播放状态。主动开启后台音频时仍保留播放通知。"
            }
            Self::PrivateTitle => "隐藏标题、UP 主和封面。不记进度时始终隐藏。下次播放生效。",
            Self::ClipboardLinks => {
                "仅在前台识别新复制的链接，系统可能询问粘贴权限。确认前不会联网，关闭后仍可分享或手动粘贴。"
            }
            Self::TrackButtons => "没有播放队列时使用快进快退。",
            Self::EndBehavior => "「跟随来源」仅在队列中连播。",
            Self::WatchLaterAutoRemove => "视频播放完成后自动从稍后再看列表移出。",
            Self::More(Detail::Badges) => "仅影响本机侧栏和消息页的计数，不会修改账号的提醒设置。",
            Self::Message(item) => item.help(),
            Self::CloudSync => "播放时同时使用本机与哔哩哔哩的规则。关闭后仅使用本机规则。",
            Self::CloudCopy => "支持复制关键词和兼容的正则。账号屏蔽的用户仅在云端生效。",
            Self::CloudUpload => "逐条选择并确认。不会自动上传本机规则。",
            Self::CloudRemove => "影响同一账号的其他设备，不会删除本机副本。",
            Self::SponsorEnabled if tv => {
                "开启后使用默认社区服务器与跳过策略；细项策略与自定义服务器可通过 WebDAV 同步。"
            }
            Self::SponsorEnabled => {
                "播放普通视频时向社区服务器发送视频和分 P 标识，按标记跳过或静音。番剧使用官方标记。"
            }
            Self::SponsorMinimum => "更短的片段仅在进度条上标记。",
            Self::SponsorUserId => {
                "提交片段或投票时自动生成，也可填写已有 ID。仅保存在本机，不随设置备份导出。"
            }
            Self::SponsorCopyUserId => "复制当前私人用户 ID 到剪贴板，用于在其他设备恢复同一身份。",
            Self::SponsorRegenerateUserId => {
                "生成新的随机私人用户 ID。替换后原有投票和提交记录归属不会迁移。"
            }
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
        self.field_for(p, false)
    }

    pub(super) fn field_for(self, p: &Preferences, tv: bool) -> Field {
        if tv && self == Self::FontSize {
            let tier = crate::theme::tv_font_tier(p.appearance.font_scale);
            return Field::Menu {
                selected: tier,
                labels: crate::theme::TV_FONT_TIERS
                    .into_iter()
                    .map(|(label, _)| label.to_owned())
                    .collect(),
                write: Box::new(|p, i| {
                    if let Some(&(_, scale)) = crate::theme::TV_FONT_TIERS.get(i) {
                        p.appearance.font_scale = Some(scale);
                    }
                }),
            };
        }
        use ButtonVariant::{Destructive, Outlined};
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
            Self::FoldLines => folding(p.comments.fold_lines, FoldLimit::Lines, |p, v| {
                p.comments.fold_lines = v
            }),
            Self::FoldDepth => folding(p.comments.fold_depth, FoldLimit::Depth, |p, v| {
                p.comments.fold_depth = v
            }),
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
            Self::AudioDelay => {
                use media_core::playback::{
                    AUDIO_DELAY_MAX_MS, AUDIO_DELAY_MIN_MS, AUDIO_DELAY_STEP_MS,
                    format_audio_delay_ms,
                };
                let steps = ((AUDIO_DELAY_MAX_MS - AUDIO_DELAY_MIN_MS) / AUDIO_DELAY_STEP_MS) + 1;
                choices(
                    p.audio_delay_ms,
                    (0..steps).map(|index| {
                        let ms = AUDIO_DELAY_MIN_MS + index * AUDIO_DELAY_STEP_MS;
                        let label = if ms == 0 {
                            "0 ms（同步）".into()
                        } else {
                            format_audio_delay_ms(ms)
                        };
                        (ms, label)
                    }),
                    |p, v| p.audio_delay_ms = v,
                )
            }
            Self::VodSize | Self::LiveSize => {
                let live = self == Self::LiveSize;
                choices(
                    if live {
                        p.live_buffer.mib
                    } else {
                        p.vod_buffer.mib
                    },
                    nsh_client::preferences::BUFFER_MIB.map(|v| (v, format!("{v} MiB"))),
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
                    nsh_client::preferences::BUFFER_SECONDS.map(|v| (v, format!("{v} 秒"))),
                    move |p, v| {
                        if live {
                            p.live_buffer.seconds = v
                        } else {
                            p.vod_buffer.seconds = v
                        }
                    },
                )
            }
            Self::ResetBuffers => Action("恢复默认", Outlined),
            Self::PauseDisconnect => toggle(p.system_media.pause_on_disconnect, |p, b| {
                p.system_media.pause_on_disconnect = b
            }),
            Self::SystemControls => {
                toggle(p.system_media.enabled, |p, b| p.system_media.enabled = b)
            }
            Self::ClipboardLinks => toggle(p.clipboard_links, |p, b| p.clipboard_links = b),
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
            Self::Badge(badge) => toggle(badge.enabled(p.badges), move |p, enabled| {
                *badge.flag(&mut p.badges) = enabled
            }),
            Self::Message(
                messages::Item::Toggle(_)
                | messages::Item::SystemNotifications
                | messages::Item::NotificationPreview,
            ) => Switch(false, None),
            Self::Message(_) | Self::Space(_) => Link(String::new()),
            Self::SponsorMinimum => Link(format!("{} 秒", p.sponsor.minimum())),
            Self::SponsorServer => Link(sponsor::address(p).into()),
            Self::SponsorCheck => Action("测试", Outlined),
            Self::SponsorUserId => Link(sponsor::user_id_summary(p)),
            Self::SponsorCopyUserId => Copy,
            Self::SponsorRegenerateUserId => Action("重新生成", Outlined),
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
            Self::WifiOnlyDownload => toggle(p.wifi_only_download, |p, b| p.wifi_only_download = b),
            Self::Typography
            | Self::WebAddress
            | Self::WebUser
            | Self::WebPassword
            | Self::ErrorLog
            | Self::CdnVideo
            | Self::OfflineMedia
            | Self::CacheUsage => Link(String::new()),
            Self::CdnStart => Action("开始", Outlined),
            Self::ClearOfflineFiles => Action("清理", Destructive),
            Self::LocalHistory => Link("管理".into()),
            Self::Export => Action("导出", Outlined),
            Self::Import => Action("选择文件", Outlined),
            Self::WebCheck => Action("测试", Outlined),
            Self::WebUpload => Action("上传", Outlined),
            Self::WebRestore => Action("恢复", Outlined),
            Self::Reset => Action("重置", Destructive),
            Self::ClearSearch => Action("清空", Destructive),
            Self::ClearCache | Self::ClearErrorLog => Action("清理", Destructive),
            Self::ClearAllData => Action("清除", Destructive),
            Self::CopyInfo => Copy,
            Self::AppUpdate | Self::SupportLinks => Link(String::new()),
            Self::UpdateChannel => choices(
                p.update_channel,
                [
                    (
                        app_core::updates::UpdateChannel::Stable,
                        crate::updates::channel_label(app_core::updates::UpdateChannel::Stable),
                    ),
                    (
                        app_core::updates::UpdateChannel::Preview,
                        crate::updates::channel_label(app_core::updates::UpdateChannel::Preview),
                    ),
                ],
                |p, v| p.update_channel = v,
            ),
            Self::AutoCheckUpdates => toggle(p.auto_check_updates, |p, b| p.auto_check_updates = b),
            Self::Remember => toggle(p.history_mode == HistoryMode::Remember, |p, remember| {
                p.history_mode = HistoryMode::from(remember);
            }),
            Self::EndBehavior => choices(p.end_behavior, END_BEHAVIORS, |p, v| p.end_behavior = v),
            Self::WatchLaterAutoRemove => toggle(p.watch_later_auto_remove, |p, b| {
                p.watch_later_auto_remove = b
            }),
            Self::Hold => {
                let saved = match p.hold_rate {
                    HoldRate::Fixed(rate) if HOLD_RATES.contains(&rate) => None,
                    HoldRate::Fixed(rate) => Some((p.hold_rate, format_rate(rate))),
                    HoldRate::Double => Some((p.hold_rate, "当前×2".into())),
                };
                let presets = HOLD_RATES.map(|rate| (HoldRate::Fixed(rate), format_rate(rate)));
                choices(p.hold_rate, presets.into_iter().chain(saved), |p, v| {
                    p.hold_rate = v
                })
            }
            Self::Rate => choices(
                p.rate_percent,
                p.playback_rates(tv, p.rate_percent)
                    .into_iter()
                    .map(|v| (v, format_rate(v))),
                |p, v| p.rate_percent = v,
            ),
            Self::Rates => Link(format!("{} 档", p.playback_rates(tv, p.rate_percent).len())),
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
            Self::CellularQuality => choices(
                p.cellular_quality,
                std::iter::once(VideoQualityPreference::Automatic)
                    .chain(
                        VideoQuality::ALL
                            .iter()
                            .copied()
                            .map(VideoQualityPreference::Fixed),
                    )
                    .map(|v| (v, v.label())),
                |p, v| p.cellular_quality = v,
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
                std::iter::once((None, "自动"))
                    .chain(Codec::ALL.iter().map(|&v| (Some(v), v.label()))),
                |p, v| p.preferred_codec = v,
            ),
            Self::HardwareDecode => {
                use media_core::playback::HardwareDecode as Mode;
                choices(
                    p.hardware_decode,
                    [Mode::Auto, Mode::AutoCopy, Mode::Off]
                        .map(|v| (v, nsh_client::preferences::hardware_decode_label(v))),
                    |p, v| p.hardware_decode = v,
                )
            }
            Self::SuperResolution => choices(
                p.super_resolution,
                nsh_client::preferences::SuperResolutionMode::ALL.map(|v| (v, v.label())),
                |p, v| p.super_resolution = v,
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
            Self::Navigation => Link(p.navigation.home_start.label().into()),
            Self::Rules => Link(format!("{} 条", p.danmaku.rules().len())),
        }
    }

    pub(super) fn value(self, p: &Preferences) -> String {
        self.value_for(p, false)
    }

    pub(super) fn value_for(self, p: &Preferences, tv: bool) -> String {
        match self {
            Self::Hold if p.hold_rate == HoldRate::Double => "当前 2×，最高 4×".into(),
            Self::Comment(control) => control.value(&p.danmaku),
            _ => self.field_for(p, tv).value(),
        }
    }

    #[cfg(test)]
    pub(super) fn apply(self, prefs: &Preferences, choice: usize) -> Preferences {
        self.apply_for(prefs, choice, false)
    }

    pub(super) fn apply_for(self, prefs: &Preferences, choice: usize, tv: bool) -> Preferences {
        let mut next = prefs.clone();
        match self.field_for(prefs, tv) {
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
    Action(&'static str, ButtonVariant),
    Copy,
}

impl Field {
    pub(super) fn selected(&self) -> usize {
        match self {
            Self::Switch(b, _) => usize::from(*b),
            Self::Menu { selected, .. } => *selected,
            Self::Link(_) | Self::Action(..) | Self::Copy => 0,
        }
    }
    pub(super) fn count(&self) -> usize {
        match self {
            Self::Switch(..) => 2,
            Self::Menu { labels, .. } => labels.len(),
            Self::Link(_) | Self::Action(..) | Self::Copy => 0,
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
            Self::Action(label, _) => label.into(),
            Self::Copy => String::new(),
        }
    }
}

fn toggle(checked: bool, write: impl Fn(&mut Preferences, bool) + 'static) -> Field {
    Field::Switch(checked, Some(Box::new(write)))
}

fn folding(current: u16, limit: FoldLimit, write: fn(&mut Preferences, u16)) -> Field {
    choices(
        current,
        limit.choices(current).map(|n| (n, limit.label(n))),
        write,
    )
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
        Control::Duration => ("settings-dm-duration", "默认 1× 为 7 秒滚过屏幕。"),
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
        Control::Advanced => ("settings-dm-advanced", ""),
    }
}

impl Setting {
    pub(super) fn stepper(self) -> bool {
        matches!(
            self,
            Self::AudioDelay
                | Self::VodSize
                | Self::VodDuration
                | Self::LiveSize
                | Self::LiveDuration
                | Self::MentionLimit
        )
    }

    pub(super) fn precise_caption(self) -> bool {
        matches!(
            self,
            Self::CaptionWeight | Self::CaptionOutline | Self::CaptionSide | Self::CaptionInset
        )
    }

    pub(super) fn slider(self) -> bool {
        matches!(
            self,
            Self::Visual(
                Visual::Blur | Visual::Mask | Visual::ChromeOpacity | Visual::SurfaceOpacity
            ) | Self::Comment(
                Control::Opacity
                    | Control::FontWeight
                    | Control::Weight
                    | Control::Duration
                    | Control::FixedDuration
                    | Control::WindowSize
                    | Control::FullscreenSize
                    | Control::Outline
                    | Control::LineHeight
            ) | Self::FontSize
                | Self::CaptionWeight
                | Self::CaptionOutline
                | Self::CaptionOpacity
                | Self::CaptionScale
                | Self::FullscreenScale
                | Self::CaptionInset
                | Self::CaptionSide
        )
    }

    pub(super) fn slider_style(self, compact: bool) -> settings::SliderStyle {
        match self {
            Self::Comment(Control::Weight) => settings::SliderStyle::Levels,
            _ if compact => settings::SliderStyle::Compact,
            _ => settings::SliderStyle::Standard,
        }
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
        settings::segments(
            setting.id(),
            labels,
            move || selected.get(),
            stacked,
            personal::has_swatch(setting),
            move |i| self.swatch(setting, move || Some(i)),
            move || !self.busy.get(),
            move |i, active| {
                self.shell.note_touch_input();
                self.focus_item(setting);
                if !active {
                    self.choose_option(setting, i);
                }
            },
        )
    }
}
