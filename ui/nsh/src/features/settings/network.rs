use super::*;
use app_core::network::ProxyMode;
use mobile_client::maintenance;
use ui_model::format::format_bytes;

#[derive(Clone, Copy)]
pub(super) struct Panel {
    usage: Signal<Option<Result<maintenance::CacheUsage, ()>>>,
    query: Task,
}

impl Panel {
    pub(super) fn new() -> Self {
        Self {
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
