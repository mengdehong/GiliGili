use super::*;
use crate::kit::sheet::{confirmation_dialog, confirmation_key};
use app_core::network::ProxyMode;
use mobile_client::maintenance;
use ui_model::format::format_bytes;

#[derive(Clone, Copy)]
pub(super) struct Panel {
    pub(super) confirm: Signal<bool>,
    yes: Signal<bool>,
    usage: Signal<Option<Result<maintenance::CacheUsage, ()>>>,
    query: Task,
}

impl Panel {
    pub(super) fn new() -> Self {
        Self {
            confirm: signal(false),
            yes: signal(false),
            usage: signal(None),
            query: Task::new(),
        }
    }

    pub(super) fn summary(self) -> String {
        match self.usage.get() {
            None => "正在统计".into(),
            Some(Err(())) => "重新统计".into(),
            Some(Ok(stats)) => format!(
                "{} / {}",
                format_bytes(stats.http),
                format_bytes(stats.pages)
            ),
        }
    }

    pub(super) fn enter(self, shell: Shell, page: Category) {
        self.query.cancel();
        if page == Category::Detail(Detail::Cache) {
            self.usage.set(None);
            shell.load(
                self.query,
                Priority::Interactive,
                maintenance::usage,
                move |result| {
                    self.usage.set(Some(result.map_err(|_| ())));
                },
            );
        }
    }

    pub(super) fn ask(self) {
        self.yes.set(false);
        self.confirm.set(true);
    }
}

pub(super) fn proxy_name(mode: &ProxyMode) -> &'static str {
    match mode {
        ProxyMode::System => "跟随系统",
        ProxyMode::Direct => "直连",
        ProxyMode::Manual(_) => "手动代理",
    }
}

impl Editor {
    pub(super) fn choose_option(self, setting: Setting, index: usize) {
        if self.busy.get_untracked() {
            return;
        }
        if setting == Setting::Proxy && index == 2 {
            self.picker.set(None);
            return self.edit_text(setting);
        }
        self.persist(setting.apply(&self.shell.preferences.get_untracked(), index))
    }

    fn clear_cache(self, yes: bool) {
        self.network.confirm.set(false);
        if !yes || self.busy.get_untracked() {
            return;
        }
        self.network.query.cancel();
        self.busy.set(true);
        self.message.set("清理中…".into());
        let client = self.shell.client.get();
        self.save.start(async move {
            let result = client.write(maintenance::clear_cache).await;
            self.busy.set(false);
            match result {
                Ok(stats) => {
                    self.network.usage.set(Some(Ok(stats)));
                    self.message.set("已清理".into());
                }
                Err(_) => self.message.set("清理失败，请重试".into()),
            }
        });
    }

    pub(super) fn cache_key(self, key: &str) {
        confirmation_key(key, self.network.yes, move |v| self.clear_cache(v))
    }

    pub(super) fn cache_dialog(self) -> View {
        confirmation_dialog(
            self.shell,
            "清理请求与页面缓存？",
            Some("再次浏览时将重新加载内容。保留离线下载、账号、观看记录和设置。".into()),
            "清理",
            true,
            self.network.yes,
            move || !self.busy.get(),
            move |v| self.clear_cache(v),
        )
        .test_id("settings-confirm-cache")
    }
}
