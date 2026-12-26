use super::*;
use crate::kit::search::{search_field, search_surface};
use crate::kit::sheet::option_row;
use large_screen::Section;
use ui_model::shortcuts::{KeyMatch, ShortcutQuery};

#[derive(Clone, Copy, PartialEq, Eq)]
struct Hit {
    page: Category,
    group: &'static str,
    setting: Setting,
    key_match: Option<KeyMatch>,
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

    fn matches(self, query: &str, input: InputMode) -> bool {
        let aliases = match self.setting {
            Setting::More(Detail::Navigation) => "启动页 首页 导航栏 侧栏宽度",
            Setting::More(Detail::Sponsor) => "社区 片段 空降助手 赞助 推广 跳过 标记",
            Setting::Rules => "正则 关键词 UID 用户 黑名单",
            Setting::More(Detail::Blacklist) => "本机 仅在搜索中屏蔽 平台 黑名单 UID UP 主",
            Setting::AddBlock(_) => "添加 UID 用户",
            Setting::More(Detail::Cloud) => "哔哩哔哩 B站 弹幕屏蔽 同步 云端",
            Setting::More(Detail::Diagnostics) => "关于 系统 环境 设备 版本 解码器",
            Setting::Feedback | Setting::Repository => "GitHub 项目主页 仓库 问题反馈",
            Setting::Proxy => "SOCKS5 SOCKS5H HTTP 直连",
            Setting::More(Detail::Cdn) => "播放线路 CDN 网络 速度 节点 延迟 速率",
            Setting::CacheUsage => "缓存用量 占用 大小 空间",
            Setting::OfflineMedia => "离线缓存 占用 大小 空间 下载管理 清空播放进度",
            Setting::LocalHistory => "管理 清空观看记录 历史 续播进度",
            Setting::ClearSearch => "清空搜索历史 删除记录",
            Setting::Remember => "启动 开启 无痕模式 隐私 本次不记 始终不记",
            Setting::WatchSync => "历史 跨端 云端 续播 记录",
            Setting::More(Detail::Badges) | Setting::Badge(_) => "消息 未读 红点 标记 计数",
            Setting::ManageAccounts => "登录 用途 游客",
            Setting::More(Detail::Video) => "视频过滤规则 屏蔽 用户名 UP主 作者 正则",
            Setting::Filter(mobile_client::preferences::feed::TextField::Owners)
            | Setting::Filter(mobile_client::preferences::feed::TextField::Rule(
                app_core::feed::preferences::FilterField::OwnerPattern,
            )) => "用户名 作者 UP主 UP 主 正则 关键词 屏蔽 过滤",
            Setting::Quality => "分辨率 HDR 4K 8K 杜比",
            Setting::AudioQualityChoice => "Hi-Res 杜比 声音 比特率 kbps",
            Setting::PreferredCodec => "解码 HEVC AVC AV1 H264 H265",
            Setting::CheckVisibility => "评论 回复 发布后防吞检测",
            Setting::VolumeBalance => "响度 音量增益",
            Setting::DragCaptions => "拖拽字幕 字幕位置",
            Setting::ProgressStyle => "底部进度条 细线 隐藏",
            Setting::EnterFullscreen => "默认全屏 自动全屏",
            Setting::VodDuration | Setting::LiveDuration => "预读时间 网络卡顿",
            Setting::VodSize | Setting::LiveSize => "缓冲区 内存",
            Setting::Hold => "加速",
            Setting::PauseDisconnect => "耳机 拔出 蓝牙 音频输出",
            Setting::SystemControls => "锁屏标题 通知 控制中心 耳机 媒体键",
            Setting::PrivateTitle => "隐藏播放信息 标题 隐私",
            Setting::TrackButtons => "耳机 上一首 下一首 快进 快退 切换选集",
            Setting::Visual(Visual::Wallpaper) => "图片 背景模糊 遮罩 面板不透明度 导航栏不透明度",
            Setting::Visual(Visual::Colors) => {
                "跟随壁纸 配色来源 自动取色 预设主题 强调色 自定义主色 随机"
            }
            Setting::Visual(Visual::Seed) => "颜色生成 主题色 RGB 十六进制",
            Setting::Visual(Visual::Font) => "OTF TTF 文字",
            Setting::ThemeMode => "主题 跟随系统 暗色 夜间 日间",
            Setting::NightTheme => "OLED 黑色 松林",
            Setting::DayTheme => "薄荷 暖白 冰川蓝",
            Setting::AccentColor => "主题色 颜色 配色",
            Setting::FontSize => "字号 缩放 字体",
            Setting::CardWidth(_) => "自定义 密度 列数 布局 网格",
            _ => "",
        };
        let keys = format!(
            "{} {} {} {aliases} {}",
            self.location(),
            self.page.title(),
            self.setting.title(),
            self.setting.description(input)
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
        let shortcuts = (ctx.is_tablet() && !q.is_empty())
            .then(|| ShortcutQuery::new(&q, crate::features::shortcuts::secondary_modifier()));
        let mut hits = Vec::new();
        let mut seen = std::collections::HashSet::new();
        let mut pages = Vec::new();
        for section in Section::ALL {
            if section.tabs().is_empty() {
                pages.push(Category::from(section.target(Default::default())));
            } else {
                pages.extend(section.tabs().iter().copied().map(Category::from));
            }
        }
        let mut i = 0;
        while i < pages.len() {
            let page = pages[i];
            i += 1;
            if page == Category::Accounts && !self.shell.secure_storage {
                continue;
            }
            for &(group, settings) in page.groups(ctx.experience) {
                for &setting in settings {
                    if !matches!(setting, Setting::Message(_)) && !self.available(setting) {
                        continue;
                    }
                    if let Setting::More(detail) = setting
                        && !(detail == Detail::Navigation && self.shell.family == UiFamily::Phone)
                    {
                        pages.push(Category::Detail(detail));
                    }
                    let key_match = if let (Setting::Binding(action, _), Some(query)) =
                        (setting, &shortcuts)
                    {
                        mobile_client::preferences::keyboard::spec(action).and_then(
                            |(_, _, defaults)| {
                                self.shell.preferences.with_untracked(|p| {
                                    query.key_match(p.shortcuts.keys(action, defaults), defaults)
                                })
                            },
                        )
                    } else {
                        None
                    };
                    let hit = Hit {
                        page,
                        group,
                        setting,
                        key_match,
                    };
                    if (q.is_empty() || key_match.is_some() || hit.matches(&q, ctx.input))
                        && seen.insert(setting.id())
                    {
                        hits.push(hit);
                    }
                }
            }
        }
        if !q.is_empty() {
            hits.sort_by_key(|h| {
                (
                    h.key_match.unwrap_or(KeyMatch::Partial),
                    !h.setting.title().to_lowercase().contains(&q),
                )
            });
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
        self.select(hit.page);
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
            "ok" if current.is_none() && self.shell.fullscreen_input => {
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
        .auto_focus(!self.shell.fullscreen_input)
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
                move || item().map_or("", |v| v.setting.title()),
                move || match item() {
                    Some(Hit {
                        setting: Setting::Binding(action, _),
                        ..
                    }) if ctx.get().is_tablet() => {
                        self.shell.preferences.with(|p| keyboard::value(p, action))
                    }
                    Some(hit) => hit.location(),
                    None => String::new(),
                },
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
