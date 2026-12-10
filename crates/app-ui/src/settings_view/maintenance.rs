use app_core::NetworkPrefs;
use gpui_kit::{
    Context, Div, Entity, Subscription, Window,
    base::input::{InputEvent, InputState, TextareaState},
    component::{
        ActiveTheme, Disableable, Sizable, WindowExt,
        button::{Button, ButtonVariant, ButtonVariants},
        input::Textarea,
    },
    div,
    prelude::*,
    rems,
};

use crate::{
    Incognito, LocalHistory, MainView, WatchedCleared, local_data, offline_view::CachePathEditor,
    preferences::Settings, ui,
};

use crate::ui::settings::{
    SECTION_PADDING, SettingRow, action_footer, form_status, hint, inset_input, row_inset,
};

use super::{
    DataSettings, choices,
    controls::{field, numeric_input},
    settings_input,
};

const MIB: u64 = 1024 * 1024;
const PROXY: &str = "代理地址与端口";
const PROXY_HELP: &str = "留空直连";
const RETRIES: &str = "重试次数";
const RETRY_DELAY: &str = "重试间隔";
pub(super) const LOG_TITLE: &str = "运行与错误日志";
pub(super) const CLEAR_WATCHED: &str = "清除本地已看区间";

pub(crate) struct MaintenanceSettings {
    pub(crate) cache_path: CachePathEditor,
    proxy: Entity<InputState>,
    retries: Entity<InputState>,
    retry_delay: Entity<InputState>,
    cache_limit: Entity<InputState>,
    network_error: Option<String>,
    cache_error: Option<String>,
    cache_cleared: bool,
    log: Option<Entity<TextareaState>>,
    log_error: Option<String>,
    _draft_events: [Subscription; 4],
}

impl MaintenanceSettings {
    pub(super) fn proxy_matches(query: &str) -> bool {
        [PROXY, PROXY_HELP, RETRIES, RETRY_DELAY]
            .iter()
            .any(|label| label.contains(query))
    }

    pub(crate) fn new(
        settings: &Settings,
        window: &mut Window,
        cx: &mut Context<MainView>,
    ) -> Self {
        let network = &settings.network;
        let proxy = settings_input(&proxy_address(network), "主机:端口", false, window, cx);
        let retries = settings_input(&network.retry_count.to_string(), "0", false, window, cx);
        let retry_delay = settings_input(
            &network.retry_delay_ms.to_string(),
            "500",
            false,
            window,
            cx,
        );
        let cache_limit = settings_input(
            &(network.cache_max_bytes / MIB).to_string(),
            "MiB",
            false,
            window,
            cx,
        );
        let network_events = [&proxy, &retries, &retry_delay].map(|input| {
            cx.subscribe(input, |view, _, event, cx| {
                if matches!(event, InputEvent::Change) {
                    view.maintenance.network_error = None;
                    cx.notify();
                }
            })
        });
        let cache_events = cx.subscribe(&cache_limit, |view, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                view.maintenance.cache_error = None;
                cx.notify();
            }
        });
        let [proxy_events, retries_events, retry_delay_events] = network_events;
        let draft_events = [
            proxy_events,
            retries_events,
            retry_delay_events,
            cache_events,
        ];
        Self {
            cache_path: CachePathEditor::new(window, cx),
            proxy,
            retries,
            retry_delay,
            cache_limit,
            network_error: None,
            cache_error: None,
            cache_cleared: false,
            log: None,
            log_error: None,
            _draft_events: draft_events,
        }
    }
}

impl MainView {
    pub(super) fn network_controls(&self, row_width: f32, cx: &Context<Self>) -> Div {
        let opts = &self.maintenance;
        let network = &self.settings.network;
        let changed = opts.proxy.read(cx).value().trim() != proxy_address(network)
            || opts.retries.read(cx).value().trim() != network.retry_count.to_string()
            || opts.retry_delay.read(cx).value().trim() != network.retry_delay_ms.to_string();
        let proxy = field(
            div()
                .flex()
                .flex_wrap()
                .items_baseline()
                .gap_x_1()
                .child(PROXY)
                .child(hint(format!("· {PROXY_HELP}"), cx)),
            None,
            inset_input(&opts.proxy, cx).accessibility_id("network-proxy"),
            cx,
        );
        let retries = field(
            RETRIES,
            None,
            numeric_input(&opts.retries, "次", cx).accessibility_id("network-retries"),
            cx,
        )
        .flex_none()
        .w(rems(100. / 14.))
        .max_w_full();
        let retry_delay = field(
            RETRY_DELAY,
            None,
            numeric_input(&opts.retry_delay, "ms", cx).accessibility_id("network-retry-delay"),
            cx,
        )
        .flex_none()
        .w(rems(110. / 14.))
        .max_w_full();
        let fields = if row_width >= 440. {
            div()
                .flex()
                .items_end()
                .gap_x(rems(SECTION_PADDING / 14.))
                .child(proxy.flex_1())
                .child(retries)
                .child(retry_delay)
        } else {
            div().flex().flex_col().gap_3().child(proxy).child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_x(rems(SECTION_PADDING / 14.))
                    .gap_y_3()
                    .child(retries)
                    .child(retry_delay),
            )
        };
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(fields)
            .child(action_footer(
                Some(form_status(
                    changed,
                    opts.network_error.as_deref(),
                    "未修改",
                    cx,
                )),
                choices([Button::new("save-network")
                    .secondary()
                    .outline()
                    .small()
                    .label("保存配置")
                    .disabled(!changed || DataSettings::busy(cx))
                    .on_click(cx.listener(|view, _, window, cx| view.save_network(window, cx)))]),
            ))
    }

    pub(super) fn request_cache_usage(&self, cx: &Context<Self>) -> (Div, Div) {
        let api = crate::application(cx);
        let stats = api.catalog().cache_stats();
        let snapshots = api.snapshots().stats();
        let usage = div()
            .flex()
            .flex_col()
            .child(format!(
                "已解码图片 {}",
                ui::format_bytes(ui::decoded_image_cache_bytes(cx)),
            ))
            .child(format!(
                "HTTP 已用 {} / {}（两层重复内容只计一次）",
                ui::format_bytes(stats.image_bytes + stats.network_bytes),
                ui::format_bytes(stats.max_bytes),
            ))
            .child(format!(
                "磁盘图片 {} · 内存响应 {}",
                ui::format_bytes(stats.disk_bytes),
                ui::format_bytes(stats.memory_bytes),
            ))
            .child(format!(
                "页面快照 {} · {} 条",
                ui::format_bytes(snapshots.bytes),
                snapshots.entries
            ))
            .child(if self.maintenance.cache_cleared {
                "已清除图片、网络请求与页面快照"
            } else {
                "图片和页面快照可跨重启保留，无痕模式不写入磁盘缓存"
            });
        let actions = choices([
            Button::new("refresh-request-cache")
                .secondary()
                .outline()
                .small()
                .label("刷新")
                .on_click(cx.listener(|view, _, _, cx| {
                    view.maintenance.cache_cleared = false;
                    cx.notify();
                })),
            Button::new("clear-request-cache")
                .danger()
                .outline()
                .small()
                .label("清除缓存")
                .on_click(cx.listener(|view, _, window, cx| {
                    let api = crate::application(cx);
                    api.catalog().clear_cache();
                    api.snapshots().clear();
                    ui::clear_cover_assets(window, cx);
                    view.maintenance.cache_cleared = true;
                    cx.notify();
                })),
        ]);
        (usage, actions)
    }

    pub(super) fn request_cache_limit(&self, cx: &Context<Self>) -> (Div, Div) {
        let limit = self.settings.network.cache_max_bytes / MIB;
        let input = &self.maintenance.cache_limit;
        let changed = input.read(cx).value().trim() != limit.to_string();
        let status = form_status(
            changed,
            self.maintenance.cache_error.as_deref(),
            "即时生效 · 设为 0 将清空并停用 HTTP 缓存",
            cx,
        );
        let apply = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(
                numeric_input(input, "MiB", cx)
                    .w(rems(9.))
                    .max_w_full()
                    .accessibility_id("request-cache-limit"),
            )
            .child(
                Button::new("save-request-cache-limit")
                    .secondary()
                    .outline()
                    .small()
                    .label("应用")
                    .disabled(!changed || DataSettings::busy(cx))
                    .on_click(cx.listener(|view, _, window, cx| view.save_cache_limit(window, cx))),
            );
        (status, apply)
    }

    pub(super) fn clear_watched_button(&self, cx: &Context<Self>) -> Button {
        Button::new("clear-watched-coverage")
            .danger()
            .outline()
            .small()
            .label(CLEAR_WATCHED)
            .disabled(cx.global::<Incognito>().is_enabled() || DataSettings::busy(cx))
            .on_click(cx.listener(|_, _, window, cx| {
                window.open_alert_dialog(cx, |dialog, _, _| {
                    dialog
                        .confirm()
                        .centered()
                        .title(CLEAR_WATCHED)
                        .description("此操作清除所有账号在本机记录的已看区间，不会清除续播位置、离线文件或 B 站观看记录。")
                        .ok_text("清除")
                        .ok_variant(ButtonVariant::Danger)
                        .cancel_text("取消")
                        .on_ok(|_, window, cx| {
                            if cx.global::<Incognito>().is_enabled() || DataSettings::busy(cx) {
                                return true;
                            }
                            let result = cx.global::<LocalHistory>().store().and_then(|store| {
                                store.clear_watched_coverage().map_err(|error| error.to_string())
                            });
                            match result {
                                Ok(()) => {
                                    WatchedCleared::publish(cx);
                                    window.push_notification("已清除本地已看区间。", cx);
                                }
                                Err(error) => {
                                    local_data(cx).record_error("无法清除本地已看区间", &error);
                                    window.push_notification("无法清除本地已看区间。", cx);
                                }
                            }
                            true
                        })
                });
            }))
    }

    pub(super) fn log_row(&self, cx: &Context<Self>) -> Div {
        let opts = &self.maintenance;
        let size = match local_data(cx).error_log_size() {
            Ok(size) => format!("当前 {}", ui::format_bytes(size)),
            Err(_) => "无法读取大小".to_owned(),
        };
        let actions = choices([
            Button::new("read-error-log")
                .secondary()
                .outline()
                .small()
                .label("查看日志")
                .on_click(cx.listener(|view, _, window, cx| view.show_error_log(window, cx))),
            Button::new("clear-error-log")
                .danger()
                .outline()
                .small()
                .label("清理日志")
                .on_click(cx.listener(|view, _, window, cx| {
                    match local_data(cx).clear_error_log() {
                        Ok(()) => view.show_error_log(window, cx),
                        Err(error) => {
                            view.maintenance.log_error = Some(format!("无法清理日志。{error}"))
                        }
                    }
                    cx.notify();
                })),
        ]);
        div()
            .child(
                SettingRow::new(LOG_TITLE, actions)
                    .description(Some(
                        format!("记录异常与崩溃信息（{size}）").into_any_element(),
                    ))
                    .render(cx),
            )
            .when(opts.log.is_some() || opts.log_error.is_some(), |row| {
                row.child(
                    row_inset()
                        .pt_0()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .children(
                            opts.log_error
                                .as_ref()
                                .map(|error| hint(error.clone(), cx).text_color(cx.theme().danger)),
                        )
                        .children(opts.log.as_ref().map(|input| {
                            Textarea::new(input)
                                .readonly(true)
                                .h(rems(11.))
                                .accessibility_id("error-log-content")
                        })),
                )
            })
    }

    fn save_network(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let proxy = self.maintenance.proxy.read(cx).value();
        let parsed = (|| {
            let proxy = if proxy.trim().is_empty() {
                None
            } else {
                Some(
                    proxy
                        .trim()
                        .parse()
                        .map_err(|_| "请输入有效的 HTTP 代理主机和端口。")?,
                )
            };
            let retry_count = self
                .maintenance
                .retries
                .read(cx)
                .value()
                .trim()
                .parse::<u8>()
                .ok()
                .filter(|&count| count <= NetworkPrefs::MAX_RETRY_COUNT)
                .ok_or_else(|| {
                    format!(
                        "重试次数应在 0 至 {} 次之间。",
                        NetworkPrefs::MAX_RETRY_COUNT
                    )
                })?;
            let retry_delay_ms = self
                .maintenance
                .retry_delay
                .read(cx)
                .value()
                .trim()
                .parse::<u64>()
                .ok()
                .filter(|&delay| delay <= NetworkPrefs::MAX_RETRY_DELAY_MS)
                .ok_or_else(|| {
                    format!(
                        "重试间隔应在 0 至 {} 毫秒之间。",
                        NetworkPrefs::MAX_RETRY_DELAY_MS
                    )
                })?;
            Ok::<_, String>((proxy, retry_count, retry_delay_ms))
        })();
        self.maintenance.network_error = match parsed {
            Ok((proxy, retry_count, retry_delay_ms)) => {
                self.edit_settings(window, cx, |settings| {
                    settings.network.proxy = proxy;
                    settings.network.retry_count = retry_count;
                    settings.network.retry_delay_ms = retry_delay_ms;
                });
                if self.settings_error.is_none() {
                    let network = &self.settings.network;
                    let drafts = &self.maintenance;
                    for (input, value) in [
                        (&drafts.proxy, proxy_address(network)),
                        (&drafts.retries, network.retry_count.to_string()),
                        (&drafts.retry_delay, network.retry_delay_ms.to_string()),
                    ] {
                        set_draft(input, value, window, cx);
                    }
                }
                None
            }
            Err(error) => Some(error),
        };
        cx.notify();
    }

    fn save_cache_limit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let max = NetworkPrefs::MAX_CACHE_BYTES / MIB;
        let value = self.maintenance.cache_limit.read(cx).value();
        self.maintenance.cache_error = match value.trim().parse::<u64>() {
            Ok(limit) if limit <= max => {
                self.edit_settings(window, cx, |settings| {
                    settings.network.cache_max_bytes = limit * MIB
                });
                if self.settings_error.is_none() {
                    set_draft(
                        &self.maintenance.cache_limit,
                        (self.settings.network.cache_max_bytes / MIB).to_string(),
                        window,
                        cx,
                    );
                }
                None
            }
            _ => Some(format!("缓存上限应在 0 至 {max} MiB 之间。")),
        };
        cx.notify();
    }

    pub(crate) fn show_error_log(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match local_data(cx).read_error_log() {
            Ok(text) => {
                let log = self.maintenance.log.get_or_insert_with(|| {
                    cx.new(|cx| TextareaState::new(window, cx).placeholder("暂无错误记录"))
                });
                log.update(cx, |input, cx| input.set_value(text, window, cx));
                self.maintenance.log_error = None;
            }
            Err(error) => self.maintenance.log_error = Some(format!("无法读取日志。{error}")),
        }
        cx.notify();
    }
}

fn set_draft(
    input: &Entity<InputState>,
    value: String,
    window: &mut Window,
    cx: &mut Context<MainView>,
) {
    if input.read(cx).value().as_ref() != value.as_str() {
        input.update(cx, |input, cx| input.set_value(value, window, cx));
    }
}

fn proxy_address(prefs: &NetworkPrefs) -> String {
    prefs
        .proxy
        .as_ref()
        .map(ToString::to_string)
        .unwrap_or_default()
}
