use app_core::{network::ProxyMode, backup::Format};
use gpui_kit::{Context, Div, Stateful, div, prelude::*};

use crate::{
    Card, DataSettings, SettingsDetail, SettingsView,
    maintenance::{CLEAR_WATCHED, MaintenanceSettings},
    ui::settings::{RowLayout, SECTION_GAP, SettingRow, hint, section},
};

const PATH: &str = "离线缓存目录";
const USAGE: &str = "缓存占用";
const LIMIT: &str = "HTTP 缓存上限";
const SYNC: &str = "手动同步设置与播放偏好";
const ZIP: &str = "完整备份";
const SETTINGS: &str = "应用设置";
const ACCOUNTS: &str = "登录凭证";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum NetworkPage {
    Proxy,
    Cache,
    LocalBackup,
    WebDav,
    Cleanup,
}

impl NetworkPage {
    pub(super) fn card(self) -> Card {
        match self {
            Self::Proxy => Card::Network,
            Self::Cache => Card::Storage,
            Self::LocalBackup | Self::WebDav | Self::Cleanup => Card::BackupAndReset,
        }
    }

    pub(super) fn title(self) -> &'static str {
        match self {
            Self::Proxy => "代理、协议与重试",
            Self::Cache => "缓存管理",
            Self::LocalBackup => "本地备份与恢复",
            Self::WebDav => "WebDAV 备份与恢复",
            Self::Cleanup => "清理与重置",
        }
    }

    fn matches(self, query: &str) -> bool {
        let labels: &[&str] = match self {
            Self::Proxy => return MaintenanceSettings::network_matches(query),
            Self::Cache => &[
                USAGE,
                LIMIT,
                "图片内存",
                "页面缓存",
                "网络缓存",
                "清除缓存",
                "刷新缓存",
                "清理缓存",
            ],
            Self::LocalBackup => &[
                ZIP,
                SETTINGS,
                ACCOUNTS,
                "仅应用设置",
                "仅登录凭证",
                "完整备份（ZIP）",
                "登录信息备份与恢复",
                "设置备份与恢复",
                "ZIP 数据包",
                "导入与导出",
                "导出 ZIP",
                "导入 ZIP",
                "导出 JSON",
                "导入 JSON",
                "复制 JSON",
                "手动输入 JSON",
                "从 JSON 文件导入",
                "导出到 JSON 文件",
                "从剪贴板导入",
            ],
            Self::WebDav if DataSettings::webdav_matches(query) => return true,
            Self::WebDav => &[SYNC, "保存配置", "立即备份至云端", "从云端恢复"],
            Self::Cleanup => &[
                CLEAR_WATCHED,
                "重置设置与数据",
                "重置偏好设置",
                "重置全部数据",
                "已看标记",
                "全部本地数据",
            ],
        };
        contains(labels, query)
    }

    fn summary(self, view: &SettingsView, cx: &Context<SettingsView>) -> String {
        match self {
            Self::Proxy => proxy_summary(&view.settings.network.proxy).into(),
            Self::Cache => format!(
                "已用 {}",
                crate::maintenance::cache_used(crate::application(cx).catalog().cache_stats())
            ),
            Self::LocalBackup => String::new(),
            Self::WebDav => view.webdav_summary(cx),
            Self::Cleanup => "已看区间 · 偏好 · 数据".into(),
        }
    }
}

fn contains(labels: &[&str], query: &str) -> bool {
    labels.iter().any(|label| label.to_lowercase().contains(query))
}

fn proxy_summary(mode: &ProxyMode) -> &'static str {
    match mode {
        ProxyMode::System => "跟随系统",
        ProxyMode::Manual(_) => "手动代理",
        ProxyMode::Direct => "直连",
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Item {
    Detail(NetworkPage),
    OfflinePath,
}

impl Item {
    const ALL: [Self; 6] = [
        Self::Detail(NetworkPage::Proxy),
        Self::Detail(NetworkPage::Cache),
        Self::OfflinePath,
        Self::Detail(NetworkPage::LocalBackup),
        Self::Detail(NetworkPage::WebDav),
        Self::Detail(NetworkPage::Cleanup),
    ];

    fn location(self) -> (Card, &'static str) {
        match self {
            Self::Detail(page) => (page.card(), page.title()),
            Self::OfflinePath => (Card::Storage, PATH),
        }
    }

    fn matches(self, query: &str) -> bool {
        if query.is_empty() {
            return false;
        }
        match self {
            Self::Detail(page) => {
                page.matches(query)
                    || SettingsDetail::NetworkData(page)
                        .entry_title()
                        .to_lowercase()
                        .contains(query)
            }
            Self::OfflinePath => contains(
                &[
                    "本地存储",
                    "缓存路径",
                    "选择目录",
                    "更改目录",
                    "目录操作",
                    "手动输入路径",
                    "恢复默认目录",
                    "打开路径",
                    "复制路径",
                ],
                query,
            ),
        }
    }
}

impl SettingsView {
    pub(super) fn network_data_rows(
        &self,
        query: &str,
        matches: impl Fn(Card, &str) -> bool,
        cx: &Context<Self>,
    ) -> Vec<(Card, Stateful<Div>)> {
        let caps = platform::capabilities();
        Item::ALL
            .into_iter()
            .filter(|item| match item {
                Item::Detail(NetworkPage::Proxy) => caps.network_proxy,
                Item::OfflinePath => caps.local_filesystem,
                _ => true,
            })
            .filter_map(|item| {
                let (card, title) = item.location();
                if !matches(card, title) && !item.matches(query) {
                    return None;
                }
                let row = match item {
                    Item::Detail(page) => {
                        let summary = hint(page.summary(self, cx), cx).truncate();
                        div().child(SettingsDetail::NetworkData(page).entry(summary, cx))
                    }
                    Item::OfflinePath => {
                        let (actions, details) = self.cache_path_controls(cx);
                        div().child(SettingRow::new(title, actions).render(cx)).child(details)
                    }
                };
                Some((card, row.id(title)))
            })
            .collect()
    }

    pub(super) fn network_data_detail(&self, page: NetworkPage, cx: &Context<Self>) -> Div {
        let mut body = div().flex().flex_col().gap(SECTION_GAP);
        if let Some(message) = self.data_settings.notice(Some(page)) {
            body = body.child(hint(message.to_owned(), cx));
        }
        match page {
            NetworkPage::Proxy => body.child(section("网络请求", None, [self.network_controls(cx)], cx)),
            NetworkPage::Cache => {
                let (usage, actions) = self.request_cache_usage(cx);
                let (status, controls) = self.request_cache_limit(cx);
                let limit = SettingRow::new(LIMIT, controls)
                    .status(Some(status.into_any_element()))
                    .render(cx);
                body.child(section(
                    USAGE,
                    Some(actions.into_any_element()),
                    usage.into_iter().chain([limit]),
                    cx,
                ))
            }
            NetworkPage::LocalBackup => {
                let json = |format, label: &'static str, help: &'static str| {
                    let layout = if self.data_settings.editing_json(format) {
                        RowLayout::Editor
                    } else {
                        RowLayout::Inline
                    };
                    SettingRow::new(label, self.json_backup_controls(format, cx))
                        .help(help)
                        .layout(layout)
                        .render(cx)
                        .id(label)
                };
                let mut rows = Vec::new();
                if platform::capabilities().local_filesystem {
                    rows.push(
                        SettingRow::new(ZIP, self.archive_controls(cx))
                            .help("ZIP 包含应用设置、播放偏好、登录凭证、搜索记录、已发评论记录、本地黑名单和自定义字体，不含离线视频。请妥善保管备份文件")
                            .render(cx)
                            .id(ZIP),
                    );
                }
                rows.push(json(
                    Format::Settings,
                    SETTINGS,
                    "以 JSON 导入或导出应用设置和播放偏好，不含登录凭证。恢复后需重启应用",
                ));
                rows.push(json(
                    Format::Accounts,
                    ACCOUNTS,
                    "仅以 JSON 导入或导出登录凭证。请妥善保管文件和剪贴板内容",
                ));
                body.child(section("导入与导出", None, rows, cx))
            }
            NetworkPage::WebDav => {
                let body = body.child(section("WebDAV 连接", None, [self.webdav_rows(cx)], cx));
                if self.settings.webdav.prefs.address.is_empty() {
                    return body;
                }
                let (status, controls) = self.webdav_sync_controls(cx);
                body.child(section(
                    "备份与恢复",
                    None,
                    [SettingRow::new(SYNC, controls)
                        .status(Some(status.into_any_element()))
                        .render(cx)],
                    cx,
                ))
            }
            NetworkPage::Cleanup => body
                .child(section("播放记录", None, [self.watched_coverage_row(cx)], cx))
                .child(section("重置", None, self.reset_rows(cx), cx)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Section;

    #[test]
    fn network_and_data_has_three_groups_and_each_detail_returns_to_system() {
        let items = Item::ALL.map(Item::location);
        assert_eq!(
            items.map(|(card, _)| card.heading()).as_slice(),
            [
                "网络连接",
                "缓存与存储",
                "缓存与存储",
                "备份与重置",
                "备份与重置",
                "备份与重置",
            ]
        );
        for item in Item::ALL {
            let (card, title) = item.location();
            assert!(card.visible_in(Section::NetworkData));
            assert!(!card.visible_in(Section::General));
            assert!(!card.visible_in(Section::Playback));
            assert!(!item.matches(""));
            if let Item::Detail(page) = item {
                let detail = SettingsDetail::NetworkData(page);
                assert_eq!(detail.section().category().label(), "系统");
                assert_eq!(detail.section(), Section::NetworkData);
                assert_eq!(detail.title(), title);
            }
        }
        let manual = ProxyMode::Manual("127.0.0.1:7890".parse().unwrap());
        assert_eq!(proxy_summary(&manual), "手动代理");
        assert!(!proxy_summary(&manual).contains("127.0.0.1"));
    }

    #[test]
    fn searching_inside_a_detail_returns_the_matching_entry() {
        for (query, expected) in [
            ("传输协议", Item::Detail(NetworkPage::Proxy)),
            ("HTTP/2", Item::Detail(NetworkPage::Proxy)),
            ("http2", Item::Detail(NetworkPage::Proxy)),
            ("代理与重试", Item::Detail(NetworkPage::Proxy)),
            ("重试基础间隔", Item::Detail(NetworkPage::Proxy)),
            ("重试间隔", Item::Detail(NetworkPage::Proxy)),
            ("HTTP 缓存上限", Item::Detail(NetworkPage::Cache)),
            ("缓存路径", Item::OfflinePath),
            ("登录信息备份与恢复", Item::Detail(NetworkPage::LocalBackup)),
            ("复制 JSON", Item::Detail(NetworkPage::LocalBackup)),
            ("测试连接", Item::Detail(NetworkPage::WebDav)),
            ("保存配置", Item::Detail(NetworkPage::WebDav)),
            ("WebDAV 云备份", Item::Detail(NetworkPage::WebDav)),
            ("仅登录凭证", Item::Detail(NetworkPage::LocalBackup)),
            ("手动同步设置与播放偏好", Item::Detail(NetworkPage::WebDav)),
            ("重置偏好设置", Item::Detail(NetworkPage::Cleanup)),
            ("本地已看区间", Item::Detail(NetworkPage::Cleanup)),
        ] {
            let query = query.to_lowercase();
            let found = Item::ALL
                .into_iter()
                .filter(|item| {
                    let (card, title) = item.location();
                    title.to_lowercase().contains(&query)
                        || card.heading().contains(&query)
                        || card.matches_location(&query)
                        || item.matches(&query)
                })
                .collect::<Vec<_>>();
            assert_eq!(found, [expected], "{query}");
        }
    }
}

#[cfg(all(test, debug_assertions))]
mod interaction_tests {
    use super::*;
    use crate::SettingsEvent;
    use gpui_kit::{EventEmitter, Modifiers, TestAppContext, TestDispatcher, Window, component::Root, px};
    use std::{cell::Cell, rc::Rc};

    struct Entries;
    impl EventEmitter<SettingsEvent> for Entries {}

    impl Render for Entries {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            div().w(px(500.)).children(Item::ALL.into_iter().filter_map(|item| {
                let Item::Detail(page) = item else { return None };
                Some(SettingsDetail::NetworkData(page).entry(hint("状态摘要", cx), cx))
            }))
        }
    }

    #[test]
    fn clicking_a_summary_opens_its_own_settings_page() -> Result<(), &'static str> {
        let mut app = TestAppContext::build(TestDispatcher::new(0), None);
        app.update(gpui_kit::init);
        let selected = Rc::new(Cell::new(None));
        let (entries, _events) = app.update(|cx| {
            let entries = cx.new(|_| Entries);
            let current = selected.clone();
            let events = cx.subscribe(&entries, move |_, event: &SettingsEvent, _| {
                if let SettingsEvent::OpenDetail(SettingsDetail::NetworkData(page)) = event {
                    current.set(Some(*page));
                }
            });
            (entries, events)
        });
        let (_, cx) = app.add_window_view(|window, cx| Root::new(entries, window, cx));
        cx.run_until_parked();
        for item in Item::ALL {
            let Item::Detail(page) = item else { continue };
            let mut point = cx
                .debug_bounds(SettingsDetail::NetworkData(page).entry_title())
                .ok_or("missing settings entry")?
                .center();
            point.x = px(430.);
            cx.simulate_click(point, Modifiers::default());
            cx.run_until_parked();
            assert_eq!(selected.take(), Some(page));
        }
        Ok(())
    }
}
