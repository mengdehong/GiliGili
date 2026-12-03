use app_core::NetworkPrefs;
use app_core::updates::{Release, check_update, release_url};
use gpui_kit::{
    Context, Div, Entity, Task, Window,
    base::input::{InputState, TextareaState},
    component::{
        Disableable, WindowExt,
        button::{Button, ButtonVariants},
        input::Textarea,
        switch::Switch,
    },
    div,
    prelude::*,
    rems,
};

use crate::{MainView, local_data, offline_view::CachePathEditor, preferences::Settings, ui};

use super::{DataSettings, choices, input_field, settings_input};

const MIB: u64 = 1024 * 1024;

pub(crate) struct MaintenanceSettings {
    pub(crate) cache_path: CachePathEditor,
    proxy: Entity<InputState>,
    retries: Entity<InputState>,
    retry_delay: Entity<InputState>,
    cache_limit: Entity<InputState>,
    release_url: Entity<InputState>,
    release: Option<Release>,
    update_request: Option<Task<()>>,
    update_notice: Option<String>,
    network_notice: Option<String>,
    cache_notice: Option<String>,
    log: Option<Entity<TextareaState>>,
    log_error: Option<String>,
}

impl MaintenanceSettings {
    pub(crate) fn new(
        settings: &Settings,
        window: &mut Window,
        cx: &mut Context<MainView>,
    ) -> Self {
        let network = &settings.network;
        Self {
            cache_path: CachePathEditor::new(window, cx),
            proxy: settings_input(&proxy_address(network), "主机:端口", false, window, cx),
            retries: settings_input(&network.retry_count.to_string(), "0", false, window, cx),
            retry_delay: settings_input(
                &network.retry_delay_ms.to_string(),
                "500",
                false,
                window,
                cx,
            ),
            cache_limit: settings_input(
                &(network.cache_max_bytes / MIB).to_string(),
                "64",
                false,
                window,
                cx,
            ),
            release_url: settings_input(
                &settings.updates.release_url,
                "https://…",
                false,
                window,
                cx,
            ),
            release: None,
            update_request: None,
            update_notice: None,
            network_notice: None,
            cache_notice: None,
            log: None,
            log_error: None,
        }
    }
}

impl MainView {
    pub(super) fn network_controls(&self, cx: &Context<Self>) -> Div {
        let opts = &self.maintenance;
        let network = &self.settings.network;
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_3()
                    .child(input_field("代理地址与端口", "network-proxy", &opts.proxy))
                    .child(input_field(
                        "连接重试次数",
                        "network-retries",
                        &opts.retries,
                    ))
                    .child(input_field(
                        "重试间隔（毫秒）",
                        "network-retry-delay",
                        &opts.retry_delay,
                    )),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_3()
                    .child(
                        Switch::new("network-http2")
                            .label("启用 HTTP/2")
                            .checked(network.http2)
                            .on_change(cx.listener(|view, enabled: &bool, window, cx| {
                                view.edit_settings(window, cx, |settings| {
                                    settings.network.http2 = *enabled
                                });
                            })),
                    )
                    .child(
                        Switch::new("network-verify-cert")
                            .label("验证 TLS 证书")
                            .checked(network.verify_certificates)
                            .on_change(cx.listener(|view, enabled: &bool, window, cx| {
                                view.edit_settings(window, cx, |settings| {
                                    settings.network.verify_certificates = *enabled
                                });
                            })),
                    ),
            )
            .child(choices([Button::new("save-network")
                .primary()
                .label("保存网络配置")
                .disabled(DataSettings::busy(cx))
                .on_click(cx.listener(|view, _, window, cx| {
                    view.save_network(window, cx)
                }))]))
            .children(
                opts.network_notice
                    .as_ref()
                    .map(|notice| div().text_sm().child(notice.clone())),
            )
    }

    pub(super) fn request_cache_controls(&self, cx: &Context<Self>) -> Div {
        let stats = crate::application(cx).catalog().cache_stats();
        let mib = |bytes: u64| bytes as f64 / MIB as f64;
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(div().text_sm().child(format!(
                "图片请求 {:.2} MiB · 网络响应 {:.2} MiB · 共用上限 {:.0} MiB",
                mib(stats.image_bytes),
                mib(stats.network_bytes),
                mib(stats.max_bytes),
            )))
            .child(input_field(
                "内存缓存上限（MiB，0 为关闭）",
                "request-cache-limit",
                &self.maintenance.cache_limit,
            ))
            .child(choices([
                Button::new("save-request-cache-limit")
                    .primary()
                    .label("保存缓存上限")
                    .disabled(DataSettings::busy(cx))
                    .on_click(cx.listener(|view, _, window, cx| view.save_cache_limit(window, cx))),
                Button::new("refresh-request-cache")
                    .ghost()
                    .label("刷新占用")
                    .on_click(cx.listener(|_, _, _, cx| cx.notify())),
                Button::new("clear-request-cache")
                    .danger()
                    .outline()
                    .label("清除缓存")
                    .on_click(cx.listener(|view, _, _, cx| {
                        crate::application(cx).catalog().clear_cache();
                        ui::clear_cover_assets(cx);
                        view.maintenance.cache_notice = Some("已清除图片与网络请求缓存。".into());
                        cx.notify();
                    })),
            ]))
            .children(
                self.maintenance
                    .cache_notice
                    .as_ref()
                    .map(|notice| div().text_sm().child(notice.clone())),
            )
    }

    pub(super) fn update_controls(&self, cx: &Context<Self>) -> Div {
        let busy = self.maintenance.update_request.is_some();
        let missing = self.settings.updates.release_url.is_empty();
        let settings_busy = DataSettings::busy(cx);
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(input_field(
                "发布地址（GitHub Releases JSON）",
                "update-release-url",
                &self.maintenance.release_url,
            ))
            .child(
                Switch::new("startup-update-check")
                    .label("启动时检查更新")
                    .checked(self.settings.updates.check_at_startup)
                    .disabled(busy || missing || settings_busy)
                    .on_change(cx.listener(|view, checked: &bool, window, cx| {
                        view.edit_settings(window, cx, |settings| {
                            settings.updates.check_at_startup = *checked
                        });
                    })),
            )
            .child(choices([
                Button::new("save-release-url")
                    .primary()
                    .label("保存发布地址")
                    .disabled(busy || settings_busy)
                    .on_click(cx.listener(|view, _, window, cx| view.save_release_url(window, cx))),
                Button::new("check-update-now")
                    .secondary()
                    .outline()
                    .label("立即检查更新")
                    .disabled(busy || missing)
                    .on_click(
                        cx.listener(|view, _, window, cx| {
                            view.check_for_updates(false, window, cx)
                        }),
                    ),
            ]))
            .children(
                self.maintenance
                    .update_notice
                    .as_ref()
                    .map(|notice| div().text_sm().child(notice.clone())),
            )
            .children(self.maintenance.release.as_ref().map(|release| {
                let url = release.page.clone();
                Button::new("open-update-release")
                    .ghost()
                    .label(format!("打开 {} 的发布页面", release.version))
                    .on_click(cx.listener(move |_, _, _, cx| cx.open_url(url.as_str())))
            }))
    }

    pub(super) fn log_controls(&self, cx: &Context<Self>) -> Div {
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(choices([
                Button::new("read-error-log")
                    .secondary()
                    .outline()
                    .label("查看日志")
                    .on_click(cx.listener(|view, _, window, cx| view.show_error_log(window, cx))),
                Button::new("clear-error-log")
                    .danger()
                    .outline()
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
            ]))
            .children(
                self.maintenance
                    .log_error
                    .as_ref()
                    .map(|error| div().text_sm().child(error.clone())),
            )
            .children(self.maintenance.log.as_ref().map(|input| {
                Textarea::new(input)
                    .readonly(true)
                    .h(rems(11.))
                    .accessibility_id("error-log-content")
            }))
    }

    pub(crate) fn check_for_updates(
        &mut self,
        startup: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if self.maintenance.update_request.is_some() || self.settings.updates.release_url.is_empty()
        {
            return;
        }
        let address = self.settings.updates.release_url.clone();
        let api = crate::application(cx);
        self.maintenance.release = None;
        self.maintenance.update_notice = Some("正在检查更新…".into());
        self.maintenance.update_request = Some(cx.spawn_in(window, async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn(
                    async move { check_update(api.updates(), &address, env!("CARGO_PKG_VERSION")) },
                )
                .await;
            let _ = view.update_in(cx, |view, window, cx| {
                view.maintenance.update_request = None;
                view.maintenance.update_notice = match result {
                    Ok(Some(release)) => {
                        let message = format!("发现新版本 {}。", release.version);
                        if startup {
                            window.push_notification(message.clone(), cx);
                        }
                        view.maintenance.release = Some(release);
                        Some(message)
                    }
                    Ok(None) => Some(format!(
                        "当前版本 {} 已是最新版本。",
                        env!("CARGO_PKG_VERSION")
                    )),
                    Err(error) => {
                        local_data(cx).record_error("检查更新失败", &error);
                        Some(format!("检查更新失败。{error}"))
                    }
                };
                cx.notify();
            });
        }));
        cx.notify();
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
        self.maintenance.network_notice = match parsed {
            Ok((proxy, retry_count, retry_delay_ms)) => {
                self.edit_settings(window, cx, |settings| {
                    settings.network.proxy = proxy;
                    settings.network.retry_count = retry_count;
                    settings.network.retry_delay_ms = retry_delay_ms;
                });
                self.settings_error
                    .is_none()
                    .then(|| "已保存，重启后生效。".into())
            }
            Err(error) => Some(error),
        };
        cx.notify();
    }

    fn save_cache_limit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let max = NetworkPrefs::MAX_CACHE_BYTES / MIB;
        let value = self.maintenance.cache_limit.read(cx).value();
        self.maintenance.cache_notice = match value.trim().parse::<u64>() {
            Ok(limit) if limit <= max => {
                self.edit_settings(window, cx, |settings| {
                    settings.network.cache_max_bytes = limit * MIB
                });
                self.settings_error
                    .is_none()
                    .then(|| "已设置缓存上限。".into())
            }
            _ => Some(format!("缓存上限应在 0 至 {max} MiB 之间。")),
        };
        cx.notify();
    }

    fn save_release_url(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let field = self.maintenance.release_url.read(cx).value();
        let address = field.trim();
        if !address.is_empty()
            && let Err(error) = release_url(address)
        {
            self.maintenance.update_notice = Some(error);
            cx.notify();
            return;
        }
        self.edit_settings(window, cx, |settings| {
            settings.updates.release_url = address.to_owned();
            if address.is_empty() {
                settings.updates.check_at_startup = false;
            }
        });
        if self.settings_error.is_none() {
            self.maintenance.release = None;
            self.maintenance.update_notice = Some("已保存发布地址。".into());
        }
        cx.notify();
    }

    fn show_error_log(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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

fn proxy_address(prefs: &NetworkPrefs) -> String {
    prefs
        .proxy
        .as_ref()
        .map(ToString::to_string)
        .unwrap_or_default()
}
