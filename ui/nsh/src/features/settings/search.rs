use super::*;
use crate::kit::search::{search_field, search_surface};
use crate::kit::sheet::option_row;
use large_screen::Section;

#[derive(Clone, Copy, PartialEq, Eq)]
struct Hit {
    page: Category,
    group: &'static str,
    setting: Setting,
}

fn hit_title(hit: Hit, ctx: crate::policy::UiContext) -> &'static str {
    if !ctx.is_tv()
        && let Some(label) = hit.setting.danmaku_visibility()
    {
        return label;
    }
    if ctx.is_tablet() {
        match hit.setting {
            Setting::Remember if hit.page == Category::Accounts => return "启动时开启无痕模式",
            Setting::Space(nsh_client::creator::Section::Privacy) => return "个人空间隐私",
            _ => {}
        }
    }
    hit.setting.title()
}

impl Hit {
    fn location(self) -> String {
        let section = self.page.page().category().label();
        if section == self.group {
            section.to_owned()
        } else {
            format!("{section} · {}", self.group)
        }
    }

    fn matches(self, query: &str, input: InputMode, keyboard_navigation: bool, tv: bool) -> bool {
        let aliases = match self.setting {
            Setting::More(Detail::Player) => "播放引擎 画质 硬解 缓冲 音量 音画同步 系统媒体控制",
            Setting::More(Detail::Skipping) => "片头 片尾 空降助手 SponsorBlock",
            Setting::More(Detail::Interaction) => "音量 音画同步",
            Setting::More(Detail::Motion) => "滚动速度 时长 轨道",
            Setting::More(Detail::WebDav) => "云备份 备份与恢复",
            Setting::More(Detail::Navigation) => "启动页 首页 导航栏 底部栏 侧栏宽度",
            Setting::More(Detail::Sponsor) => "社区 片段 空降助手 赞助 推广 跳过 标记",
            Setting::SponsorEnabled => "社区 片段 空降助手 SponsorBlock 赞助 推广 跳过 标记 WebDAV",
            Setting::SponsorUserId
            | Setting::SponsorCopyUserId
            | Setting::SponsorRegenerateUserId => "空降助手 SponsorBlock 私人用户 ID 提交 投票",
            Setting::Rules => "正则 关键词 UID 用户 黑名单",
            Setting::Comment(Control::Weight) => "智能云屏蔽 按权重屏蔽 弹幕过滤",
            Setting::Reset => "重置偏好 重置设置",
            Setting::FoldLines => "评论折叠 长评论 不折叠",
            Setting::FoldDepth => "评论折叠 回复折叠 不折叠",
            Setting::More(Detail::Blacklist) => "本机 仅在搜索中屏蔽 平台 黑名单 UID UP 主",
            Setting::AddBlock(_) => "添加 UID 用户",
            Setting::More(Detail::Cloud) => "哔哩哔哩 B站 弹幕屏蔽 同步 云端",
            Setting::More(Detail::Diagnostics) => {
                "关于 系统 环境 设备 版本 解码器 运行日志 错误日志"
            }
            Setting::ErrorLog | Setting::ClearErrorLog => {
                "运行日志 错误日志 诊断 排查 查看 复制 清理"
            }
            Setting::ClearAllData => "清除全部数据 重置全部 清空 账号 历史 偏好 壁纸 字体 离线下载",
            Setting::AppUpdate => "关于 更新 检查更新 当前版本 新版本 下载更新 安装更新",
            Setting::UpdateChannel => "关于 更新 通道 渠道 正式版 预览版 preview stable",
            Setting::AutoCheckUpdates => "关于 更新 自动检查 启动检查 新版本",
            Setting::SupportLinks => "关于 GitHub Star 问题反馈 支持",
            Setting::Proxy => "SOCKS5 SOCKS5H HTTP 直连",
            Setting::CdnStart => "播放线路 CDN 网络 速度 节点 延迟 速率",
            Setting::CacheUsage => "缓存用量 占用 大小 空间",
            Setting::OfflineMedia => "离线缓存 占用 大小 空间 下载管理 清空播放进度",
            Setting::ClearOfflineFiles => "离线缓存 残留 清理 本地文件 空间",
            Setting::WifiOnlyDownload => "无线 流量 移动网络 蜂窝 离线下载 WiFi 仅Wi-Fi",
            Setting::LocalHistory => "管理 清空观看记录 历史 续播进度",
            Setting::ClearSearch => "清空搜索历史 删除记录",
            Setting::Remember => "启动 开启 无痕模式 隐私 暂停 不记 本次不记 始终不记",
            Setting::WatchSync => "历史 跨端 云端 续播 记录 关闭 B 站历史记录",
            Setting::WatchLaterAutoRemove => "稍后再看 待看 自动移出 播完 列表",
            Setting::More(Detail::Badges) | Setting::Badge(_) => {
                "消息 未读 红点 标记 计数 私信 回复 @我 点赞 通知"
            }
            Setting::ManageAccounts => "登录 家庭成员 切换 游客",
            Setting::More(Detail::Video) => "视频过滤规则 屏蔽 用户名 UP主 作者 正则",
            Setting::Filter(nsh_client::preferences::feed::TextField::Owners)
            | Setting::Filter(nsh_client::preferences::feed::TextField::Rule(
                app_core::feed::preferences::FilterField::OwnerPattern,
            )) => "用户名 作者 UP主 UP 主 正则 关键词 屏蔽 过滤",
            Setting::More(Detail::Engine) => "播放缓冲 网络缓冲 播放引擎 解码设置",
            Setting::More(Detail::Decoding) => "播放引擎 解码设置",
            Setting::LiveQualityChoice => "直播清晰度",
            Setting::Quality => "默认清晰度 分辨率 HDR 4K 8K 杜比",
            Setting::CellularQuality => "移动网络 蜂窝 流量 4G 5G 清晰度 分辨率",
            Setting::AudioQualityChoice => "Hi-Res 杜比 声音 比特率 kbps",
            Setting::PreferredCodec => "首选视频编码 解码 HEVC AVC AV1 H264 H265",
            Setting::HardwareDecode => "硬解 软解 兼容硬解 解码方式 GPU CPU 硬件加速",
            Setting::SuperResolution => "超分 Anime4K 番剧 通用增强 画质 FSRCNNX ArtCNN",
            Setting::CheckVisibility => "评论 回复 发布后防吞检测",
            Setting::VolumeBalance => "响度 音量增益",
            Setting::AudioDelay => {
                "音频延迟 唇音同步 回音壁 蓝牙 音响 耳机 毫秒 audio delay sync ms"
            }
            Setting::DragCaptions => "拖拽字幕 字幕位置",
            Setting::ProgressStyle => "底部进度条 细线 隐藏",
            Setting::EnterFullscreen => "默认全屏 自动全屏",
            Setting::Comment(Control::Convert) => "固定转滚动 固定弹幕 顶部弹幕 底部弹幕",
            Setting::Comment(Control::Duration) => "滚动弹幕时长 倍速 秒",
            Setting::VodDuration | Setting::LiveDuration => "预读时间 网络卡顿",
            Setting::VodSize | Setting::LiveSize => "缓冲区 内存",
            Setting::ResetBuffers => "恢复默认 重置 缓冲",
            Setting::Hold => "加速",
            Setting::PauseDisconnect => "耳机 拔出 蓝牙 音频输出",
            Setting::SystemControls => "锁屏标题 通知 控制中心 耳机 媒体键",
            Setting::PrivateTitle => "隐藏播放信息 标题 隐私",
            Setting::ClipboardLinks => "剪贴板 复制 粘贴 分享 短链接",
            Setting::TrackButtons => "耳机 上一首 下一首 快进 快退 切换选集",
            Setting::Visual(Visual::Wallpaper) => {
                "图片 背景模糊 遮罩浓度 界面不透明度 面板不透明度 导航栏不透明度"
            }
            Setting::Visual(Visual::Colors) => {
                "跟随壁纸 配色来源 自动取色 预设主题 强调色 自定义主色 随机"
            }
            Setting::Visual(Visual::Seed) => "颜色生成 主题色 RGB 十六进制",
            Setting::Visual(Visual::Font) => "OTF TTF 文字",
            Setting::ThemeMode => "主题 跟随系统 暗色 夜间 日间",
            Setting::NightTheme => "OLED 黑色 松林",
            Setting::DayTheme => "薄荷 暖白 冰川蓝",
            Setting::AccentColor => "主题色 颜色 配色",
            Setting::Navigation => "启动页 首页 默认页",
            Setting::FontSize => "字号 缩放 字体 标准 大 超大",
            Setting::CardWidth(_) => "自定义 密度 列数 布局 网格",
            Setting::Shortcuts => "快捷键 速查 键盘 键位 帮助",
            item if !tv => item.danmaku_visibility().unwrap_or_default(),
            _ => "",
        };
        let keys = format!(
            "{} {} {} {aliases} {}",
            self.location(),
            self.page.title(),
            self.setting.title(),
            self.setting.description(input, keyboard_navigation, tv)
        )
        .to_lowercase();
        query.split_whitespace().all(|word| keys.contains(word))
    }
}

#[derive(Clone, Copy)]
pub(super) struct Search {
    query: Signal<String>,
    results: Signal<Vec<Hit>>,
    selected: Signal<Option<usize>>,
    field: ElementRef,
    list: ElementRef,
    reveal: Task,
}

impl Search {
    pub(super) fn new() -> Self {
        Self {
            query: signal(String::new()),
            results: signal(vec![]),
            selected: signal(None),
            field: element_ref(),
            list: element_ref(),
            reveal: Task::new(),
        }
    }

    pub(super) fn reset(self) {
        self.field.blur();
        dismiss_keyboard();
    }
}

impl Editor {
    fn find(self, term: &str) {
        let q = term.trim().to_lowercase();
        let ctx = self.shell.policy_untracked();
        let mut hits = Vec::new();
        let mut seen = std::collections::HashSet::new();
        let mut pages = Vec::new();
        for section in Section::ALL {
            let tabs = self.section_tabs(section);
            if tabs.is_empty() {
                pages.push(Category::from(section.target(Default::default())));
            } else {
                pages.extend(tabs.iter().copied().map(Category::from));
            }
        }
        let mut i = 0;
        while i < pages.len() {
            let page = pages[i];
            i += 1;
            if page == Category::Accounts && !self.shell.caps.secure_storage {
                continue;
            }
            for &(group, settings) in page.groups(ctx.experience) {
                for setting in settings.iter().copied().flat_map(|setting| {
                    let rates =
                        (ctx.is_phone() && setting == Setting::Rate).then_some(Setting::Rates);
                    std::iter::once(setting).chain(rates)
                }) {
                    if !matches!(setting, Setting::Message(_)) && !self.available(page, setting) {
                        continue;
                    }
                    if ctx.is_tablet()
                        && matches!(
                            setting,
                            Setting::Space(
                                nsh_client::creator::Section::Profile
                                    | nsh_client::creator::Section::Security
                            )
                        )
                    {
                        continue;
                    }
                    if let Setting::More(detail) = setting
                        && !(detail == Detail::Badges && ctx.is_tablet())
                    {
                        pages.push(Category::Detail(detail));
                    }
                    let hit = Hit {
                        page,
                        group,
                        setting,
                    };
                    if (q.is_empty()
                        || hit.matches(
                            &q,
                            ctx.input,
                            ctx.supports_keyboard_navigation(),
                            self.shell.tv,
                        ))
                        && seen.insert(setting.id())
                    {
                        hits.push(hit);
                    }
                }
            }
        }
        if !q.is_empty() {
            hits.sort_by_key(|h| !hit_title(*h, ctx).to_lowercase().contains(&q));
        }
        self.search.query.set(term.to_owned());
        self.search.results.set(hits);
        self.search.selected.set(None);
        self.search.list.scroll_to_offset(px(0.), false);
    }

    pub(super) fn open_search(self) {
        if self.busy.get_untracked() {
            return;
        }
        self.focus.set(FocusArea::Search);
        self.open_overlay(Overlay::Search);
        self.find("");
    }

    pub(super) fn close_search(self) {
        if self.busy.get_untracked() {
            return;
        }
        self.close_overlay();
        self.focus.set(FocusArea::Search);
    }

    fn locate(self, index: usize) {
        let Some(hit) = self
            .search
            .results
            .with_untracked(|items| items.get(index).copied())
        else {
            return;
        };
        self.close_search();
        if matches!(hit.setting,Setting::Visual(item) if item.effect()) {
            self.effects.set(true);
        }
        if hit.setting.precise_caption() {
            self.typography.set(true);
        }
        self.select(hit.page);
        if hit.setting == Setting::Rates && self.shell.family == UiFamily::Phone {
            self.focus_item(Setting::Rate);
            self.edit_text(Setting::Rates);
            return;
        }
        self.focus_item(hit.setting);
        self.search.reveal.start(async move {
            next_frame().await;
            if self.focus.get_untracked() == FocusArea::Item(hit.setting) {
                self.highlight.set(Some(hit.setting));
            }
        });
    }

    pub(super) fn search_button(self) -> View {
        toolbar_button(
            self.shell.ui_ctx,
            SEARCH,
            "搜索设置",
            move || self.focused(FocusArea::Search),
            || false,
            move || {
                self.shell.note_touch_input();
                self.open_search();
            },
        )
        .test_id("settings-search")
    }

    pub(super) fn search_key(self, key: &str) {
        let search = self.search;
        let current = search.selected.get_untracked();
        let count = search.results.with_untracked(Vec::len);
        let next = match key {
            "back" => return self.close_search(),
            "ok" if current.is_none() && self.shell.caps.fullscreen_input => {
                return search.field.focus();
            }
            "ok" => return self.locate(current.unwrap_or(0)),
            "up" => current.and_then(|i| i.checked_sub(1)),
            "pageUp" => current.map(|i| i.saturating_sub(5)),
            "down" | "pageDown" if count > 0 => Some(current.map_or(0, |i| {
                (i + if key == "down" { 1 } else { 5 }).min(count - 1)
            })),
            _ => return,
        };
        search.selected.set(next);
        if let Some(i) = next {
            search.field.blur();
            dismiss_keyboard();
            search
                .list
                .scroll_to_index(i as u32, Percentage(0.5), px(0.), false);
        } else {
            search.field.focus();
        }
    }

    pub(super) fn search_view(self) -> View {
        let search = self.search;
        let ctx = self.shell.ui_ctx;
        let count = move || search.results.with(Vec::len);
        let back = move || self.close_search();
        let field = search_field(ctx, "搜索设置", 64, move || {
            search.selected.get().is_none()
        })
        .test_id("settings-query")
        .element_ref(&search.field)
        .auto_focus(!self.shell.caps.fullscreen_input)
        .value(move || search.query.get())
        .on_focus(move || search.selected.set(None))
        .on_change(move |s: &str| self.find(s))
        .on_submit(move |s: &str| {
            self.find(s);
            self.locate(0)
        });
        let rows = list(count, move |at| {
            let item = move || search.results.with(|v| v.get(at.index()).copied());
            option_row(
                ctx,
                None,
                move || item().map_or("", |v| hit_title(v, ctx.get())),
                move || item().map_or_else(String::new, Hit::location),
                move || search.selected.get() == Some(at.index()),
                || false,
                true,
                || true,
                move || {
                    self.shell.note_touch_input();
                    self.locate(at.index())
                },
            )
            .bind_test_id(move || format!("find-{}", item().map_or("", |v| v.setting.id())))
        })
        .flex_1()
        .min_h_0()
        .keyboard_taps(KeyboardTaps::Handled)
        .element_ref(&search.list)
        .estimated_item_size(move || px(ctx.get().sheet_row_height()));
        search_surface(
            ctx,
            move || Some(count()),
            false,
            back,
            view()
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .child(toolbar_button(ctx, BACK, "返回", || false, || false, back))
                        .child(field),
                )
                .child(when(
                    move || count() == 0,
                    move || {
                        view().p(px(tokens::space::LG)).items_center().child(label(
                            "没有匹配的设置",
                            15.,
                            tokens::MUTED,
                        ))
                    },
                ))
                .child(rows),
        )
    }
}
