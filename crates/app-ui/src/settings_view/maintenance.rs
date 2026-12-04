use app_core::NetworkPrefs;
use app_core::updates::{Release, check_update, release_url};
use gpui_kit::{
    Context, Div, Entity, IntoElement, Subscription, Task, Window,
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

use crate::ui::settings::{
    action_footer, form_grid, form_status, hint, inset_input, settings_switch,
};

use super::{
    DataSettings, choices,
    controls::{field, numeric_input},
    settings_input,
};

const MIB: u64 = 1024 * 1024;
const PROXY: &str = "代理地址与端口";
const RETRIES: &str = "连接重试次数";
const RETRY_DELAY: &str = "重试间隔";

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
    network_error: Option<String>,
    cache_error: Option<String>,
    release_error: Option<String>,
    log: Option<Entity<TextareaState>>,
    log_error: Option<String>,
    _draft_events: [Subscription; 5],
}

impl MaintenanceSettings {
    pub(super) fn connection_matches(query: &str) -> bool {
        [PROXY, RETRIES, RETRY_DELAY]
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
        let release_events = cx.subscribe(&release_url, |view, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                view.maintenance.release_error = None;
                cx.notify();
            }
        });
        let [proxy_events, retries_events, retry_delay_events] = network_events;
        let draft_events = [
            proxy_events,
            retries_events,
            retry_delay_events,
            cache_events,
            release_events,
        ];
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
            network_error: None,
            cache_error: None,
            release_error: None,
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
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(field(
                PROXY,
                Some("留空时直连"),
                inset_input(&opts.proxy, cx).accessibility_id("network-proxy"),
                cx,
            ))
            .child(
                form_grid(row_width)
                    .child(field(
                        RETRIES,
                        None,
                        numeric_input(&opts.retries, "次", cx).accessibility_id("network-retries"),
                        cx,
                    ))
                    .child(field(
                        RETRY_DELAY,
                        None,
                        numeric_input(&opts.retry_delay, "ms", cx)
                            .accessibility_id("network-retry-delay"),
                        cx,
                    )),
            )
            .child(action_footer(
                Some(form_status(
                    changed,
                    opts.network_error.as_deref(),
                    "已保存",
                    cx,
                )),
                choices([Button::new("save-network")
                    .secondary()
                    .outline()
                    .small()
                    .label("保存网络配置")
                    .disabled(!changed || DataSettings::busy(cx))
                    .on_click(cx.listener(|view, _, window, cx| view.save_network(window, cx)))]),
            ))
    }

    pub(super) fn request_cache_usage(&self, cx: &Context<Self>) -> (String, Div) {
        let stats = crate::application(cx).catalog().cache_stats();
        let mib = |bytes: u64| bytes as f64 / MIB as f64;
        let usage = format!(
            "图片 {:.2} MiB · 网络响应 {:.2} MiB · 共用上限 {:.0} MiB",
            mib(stats.image_bytes),
            mib(stats.network_bytes),
            mib(stats.max_bytes),
        );
        let actions = choices([
            Button::new("refresh-request-cache")
                .secondary()
                .outline()
                .small()
                .label("刷新占用")
                .on_click(cx.listener(|_, _, _, cx| cx.notify())),
            Button::new("clear-request-cache")
                .danger()
                .outline()
                .small()
                .label("清除缓存")
                .on_click(cx.listener(|_, _, window, cx| {
                    crate::application(cx).catalog().clear_cache();
                    ui::clear_cover_assets(window, cx);
                    window.push_notification("已清除图片与网络请求缓存。", cx);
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
            "已应用 · 设为 0 可关闭缓存",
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
                    .label("应用上限")
                    .disabled(!changed || DataSettings::busy(cx))
                    .on_click(cx.listener(|view, _, window, cx| view.save_cache_limit(window, cx))),
            );
        (status, apply)
    }

    pub(super) fn update_startup_switch(&self, cx: &Context<Self>) -> Switch {
        settings_switch(
            "startup-update-check",
            "启动时检查更新",
            self.settings.updates.check_at_startup,
            cx,
        )
        .disabled(
            self.settings.updates.release_url.is_empty()
                || self.maintenance.update_request.is_some()
                || DataSettings::busy(cx),
        )
        .on_change(cx.listener(|view, checked: &bool, window, cx| {
            view.edit_settings(window, cx, |settings| {
                settings.updates.check_at_startup = *checked
            });
        }))
    }

    pub(super) fn release_url_controls(&self, cx: &Context<Self>) -> Div {
        let opts = &self.maintenance;
        let changed = opts.release_url.read(cx).value().trim() != self.settings.updates.release_url;
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                inset_input(&opts.release_url, cx)
                    .w_full()
                    .accessibility_id("update-release-url"),
            )
            .child(action_footer(
                Some(form_status(
                    changed,
                    opts.release_error.as_deref(),
                    "已保存",
                    cx,
                )),
                choices([Button::new("save-release-url")
                    .secondary()
                    .outline()
                    .small()
                    .label("保存发布地址")
                    .disabled(!changed || opts.update_request.is_some() || DataSettings::busy(cx))
                    .on_click(
                        cx.listener(|view, _, window, cx| view.save_release_url(window, cx)),
                    )]),
            ))
    }

    pub(super) fn update_controls(&self, cx: &Context<Self>) -> Div {
        let opts = &self.maintenance;
        let check = Button::new("check-update-now")
            .secondary()
            .outline()
            .small()
            .label("立即检查更新")
            .disabled(opts.update_request.is_some() || self.settings.updates.release_url.is_empty())
            .on_click(cx.listener(|view, _, window, cx| view.check_for_updates(false, window, cx)));
        let open = opts.release.as_ref().map(|release| {
            let url = release.page.clone();
            Button::new("open-update-release")
                .secondary()
                .outline()
                .small()
                .label(format!("打开 {} 的发布页面", release.version))
                .on_click(cx.listener(move |_, _, _, cx| cx.open_url(url.as_str())))
        });
        choices(std::iter::once(check).chain(open))
    }

    pub(super) fn update_description(&self, cx: &Context<Self>) -> Option<gpui_kit::AnyElement> {
        if self.settings.updates.release_url.is_empty() {
            Some("保存发布地址后可检查更新".into_any_element())
        } else {
            self.maintenance
                .update_notice
                .as_ref()
                .map(|notice| hint(notice.clone(), cx).into_any_element())
        }
    }

    pub(super) fn log_controls(&self, cx: &Context<Self>) -> Div {
        let opts = &self.maintenance;
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(action_footer(
                opts.log_error
                    .as_ref()
                    .map(|error| hint(error.clone(), cx).text_color(cx.theme().danger)),
                choices([
                    Button::new("read-error-log")
                        .secondary()
                        .outline()
                        .small()
                        .label("查看日志")
                        .on_click(
                            cx.listener(|view, _, window, cx| view.show_error_log(window, cx)),
                        ),
                    Button::new("clear-error-log")
                        .danger()
                        .outline()
                        .small()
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
                ]),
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

    fn save_release_url(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let field = self.maintenance.release_url.read(cx).value();
        let address = field.trim();
        if !address.is_empty()
            && let Err(error) = release_url(address)
        {
            self.maintenance.release_error = Some(error);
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
            self.maintenance.update_notice = None;
            self.maintenance.release_error = None;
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
