use super::*;
use app_core::network::ProxyMode;
use mobile_client::maintenance;
use ui_model::format::format_bytes;

#[derive(Clone, Copy)]
pub(super) struct Panel {
    usage: Signal<Option<Result<maintenance::CacheUsage, ()>>>,
    media: Signal<Option<u64>>,
    query: Task,
}

impl Panel {
    pub(super) fn new() -> Self {
        Self {
            usage: signal(None),
            media: signal(None),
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

    pub(super) fn media_summary(self) -> String {
        self.media.get().map_or_else(
            || "管理".into(),
            |bytes| format!("{} · 管理", format_bytes(bytes)),
        )
    }

    pub(super) fn enter(self, shell: Shell, page: Category) {
        self.query.cancel();
        if page == Category::Detail(Detail::Cache) {
            self.usage.set(None);
            self.media.set(None);
            let downloads = shell.client.get().downloads();
            shell.load(
                self.query,
                Priority::Interactive,
                move |app| {
                    let bytes = downloads.and_then(|queue| queue.media_bytes().ok());
                    Ok((maintenance::usage(app)?, bytes))
                },
                move |result| {
                    let stats = result.map(|(usage, bytes)| {
                        self.media.set(bytes);
                        usage
                    });
                    self.usage.set(Some(stats.map_err(|_| ())));
                },
            );
        }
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
        let next = setting.apply(&self.shell.preferences.get_untracked(), index);
        if setting == Setting::Visual(Visual::Colors) {
            return self.choose_colors(next);
        }
        self.persist(next)
    }

    pub(super) fn clear_search_history(self) {
        self.busy.set(true);
        self.message.set("清空中…".into());
        let client = self.shell.client.get();
        self.save.start(async move {
            let result = client
                .write(mobile_client::catalog::clear_search_history)
                .await;
            self.busy.set(false);
            self.message.set(match result {
                Ok(()) => "已清空搜索记录".into(),
                Err(_) => "清空失败，请重试".into(),
            });
        });
    }

    pub(super) fn clear_cache(self) {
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
}
