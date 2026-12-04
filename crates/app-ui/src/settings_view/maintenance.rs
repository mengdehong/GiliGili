use app_core::NetworkPrefs;
use app_core::updates::{Release, check_update, release_url};
use gpui_kit::{
    Context, Div, Entity, Subscription, Task, Window,
    base::input::{InputEvent, InputState, TextareaState},
    component::{
        ActiveTheme, Disableable, Sizable, WindowExt,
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
    _draft_events: [Subscription; 5],
}

impl MaintenanceSettings {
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
            "64",
            false,
            window,
            cx,
        );
        let release_url = settings_input(
            &settings.updates.release_url,
            "https://…",
            false,
            window,
            cx,
        );
        let draft_events =
            [&proxy, &retries, &retry_delay, &cache_limit, &release_url].map(|input| {
                cx.subscribe(input, |_, _, event, cx| {
                    if matches!(event, InputEvent::Change) {
                        cx.notify();
                    }
                })
            });
        Self {
            cache_path: CachePathEditor::new(window, cx),
            proxy,
            retries,
            retry_delay,
            cache_limit,
            release_url,
            release: None,
            update_request: None,
            update_notice: None,
            network_notice: None,
            cache_notice: None,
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
        let stacked = row_width < 440.;
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .flex()
                    .gap_2()
                    .when(stacked, |fields| fields.flex_col())
                    .children(
                        [
                            ("代理地址与端口", "network-proxy", &opts.proxy),
                            ("连接重试次数", "network-retries", &opts.retries),
                            ("重试间隔（毫秒）", "network-retry-delay", &opts.retry_delay),
                        ]
                        .map(|(label, id, input)| {
                            input_field(label, id, input, cx)
                                .min_w_0()
                                .when(stacked, |field| field.w_full())
                                .when(!stacked, |field| field.flex_1())
                        }),
                    ),
            )
            .child(action_footer(
                opts.network_notice.as_deref(),
                [Button::new("save-network")
                    .secondary()
                    .outline()
                    .label("保存网络配置")
                    .disabled(!changed || DataSettings::busy(cx))
                    .on_click(cx.listener(|view, _, window, cx| view.save_network(window, cx)))],
                cx,
            ))
    }

    pub(super) fn request_cache_controls(&self, cx: &Context<Self>) -> Div {
        let stats = crate::application(cx).catalog().cache_stats();
        let mib = |bytes: u64| bytes as f64 / MIB as f64;
        let limit = self.settings.network.cache_max_bytes / MIB;
        let changed = self.maintenance.cache_limit.read(cx).value().trim() != limit.to_string();
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(maintenance_text(
                format!(
                    "图片请求 {:.2} MiB · 网络响应 {:.2} MiB · 共用上限 {:.0} MiB",
                    mib(stats.image_bytes),
                    mib(stats.network_bytes),
                    mib(stats.max_bytes),
                ),
                cx,
            ))
            .child(input_field(
                "内存缓存上限（MiB，0 为关闭）",
                "request-cache-limit",
                &self.maintenance.cache_limit,
                cx,
            ))
            .child(action_footer(
                self.maintenance.cache_notice.as_deref(),
                [
                    Button::new("refresh-request-cache")
                        .ghost()
                        .label("刷新占用")
                        .on_click(cx.listener(|_, _, _, cx| cx.notify())),
                    Button::new("clear-request-cache")
                        .danger()
                        .outline()
                        .label("清除缓存")
                        .on_click(cx.listener(|view, _, window, cx| {
                            crate::application(cx).catalog().clear_cache();
                            ui::clear_cover_assets(window, cx);
                            view.maintenance.cache_notice =
                                Some("已清除图片与网络请求缓存。".into());
                            cx.notify();
                        })),
                    Button::new("save-request-cache-limit")
                        .secondary()
                        .outline()
                        .label("保存缓存上限")
                        .disabled(!changed || DataSettings::busy(cx))
                        .on_click(
                            cx.listener(|view, _, window, cx| view.save_cache_limit(window, cx)),
                        ),
                ],
                cx,
            ))
    }

    pub(super) fn update_controls(&self, cx: &Context<Self>) -> Div {
        let opts = &self.maintenance;
        let busy = opts.update_request.is_some();
        let address = &self.settings.updates.release_url;
        let missing = address.is_empty();
        let changed = opts.release_url.read(cx).value().trim() != address.as_str();
        let settings_busy = DataSettings::busy(cx);
        let open_release = opts.release.as_ref().map(|release| {
            let url = release.page.clone();
            Button::new("open-update-release")
                .ghost()
                .label(format!("打开 {} 的发布页面", release.version))
                .on_click(cx.listener(move |_, _, _, cx| cx.open_url(url.as_str())))
        });
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(div().text_sm().child("启动时检查更新"))
                    .child(
                        Switch::new("startup-update-check")
                            .accessibility_label("启动时检查更新")
                            .checked(self.settings.updates.check_at_startup)
                            .disabled(busy || missing || settings_busy)
                            .on_change(cx.listener(|view, checked: &bool, window, cx| {
                                view.edit_settings(window, cx, |settings| {
                                    settings.updates.check_at_startup = *checked
                                });
                            })),
                    ),
            )
            .child(
                input_field(
                    "发布地址（GitHub Releases JSON）",
                    "update-release-url",
                    &opts.release_url,
                    cx,
                )
                .w_full(),
            )
            .child(action_footer(
                opts.update_notice.as_deref(),
                open_release.into_iter().chain([
                    Button::new("check-update-now")
                        .ghost()
                        .label("立即检查更新")
                        .disabled(busy || missing)
                        .on_click(cx.listener(|view, _, window, cx| {
                            view.check_for_updates(false, window, cx)
                        })),
                    Button::new("save-release-url")
                        .secondary()
                        .outline()
                        .label("保存发布地址")
                        .disabled(!changed || busy || settings_busy)
                        .on_click(
                            cx.listener(|view, _, window, cx| view.save_release_url(window, cx)),
                        ),
                ]),
                cx,
            ))
    }

    pub(super) fn log_controls(&self, cx: &Context<Self>) -> Div {
        let opts = &self.maintenance;
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(action_footer(
                opts.log_error.as_deref(),
                [
                    Button::new("read-error-log")
                        .ghost()
                        .label("查看日志")
                        .on_click(
                            cx.listener(|view, _, window, cx| view.show_error_log(window, cx)),
                        ),
                    Button::new("clear-error-log")
                        .danger()
                        .outline()
                        .label("清理日志")
                        .on_click(cx.listener(|view, _, window, cx| {
                            match local_data(cx).clear_error_log() {
                                Ok(()) => view.show_error_log(window, cx),
                                Err(error) => {
                                    view.maintenance.log_error =
                                        Some(format!("无法清理日志。{error}"))
                                }
                            }
                            cx.notify();
                        })),
                ],
                cx,
            ))
            .children(opts.log.as_ref().map(|input| {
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
                self.settings_error.is_none().then(|| {
                    let network = &self.settings.network;
                    let drafts = &self.maintenance;
                    for (input, value) in [
                        (&drafts.proxy, proxy_address(network)),
                        (&drafts.retries, network.retry_count.to_string()),
                        (&drafts.retry_delay, network.retry_delay_ms.to_string()),
                    ] {
                        set_draft(input, value, window, cx);
                    }
                    "已保存网络配置。".into()
                })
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
                self.settings_error.is_none().then(|| {
                    set_draft(
                        &self.maintenance.cache_limit,
                        (self.settings.network.cache_max_bytes / MIB).to_string(),
                        window,
                        cx,
                    );
                    "已设置缓存上限。".into()
                })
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
            set_draft(
                &self.maintenance.release_url,
                self.settings.updates.release_url.clone(),
                window,
                cx,
            );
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

fn maintenance_text(text: String, cx: &Context<MainView>) -> Div {
    div()
        .text_sm()
        .text_color(cx.theme().foreground.alpha(0.6))
        .child(text)
}

fn action_footer(
    notice: Option<&str>,
    buttons: impl IntoIterator<Item = Button>,
    cx: &Context<MainView>,
) -> Div {
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_2()
        .children(notice.map(|notice| maintenance_text(notice.to_owned(), cx)))
        .child(
            choices(buttons.into_iter().map(|button| button.small()))
                .ml_auto()
                .justify_end(),
        )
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
