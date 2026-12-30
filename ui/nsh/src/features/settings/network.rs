use super::*;
use nsh_client::maintenance;
use ui_model::format::format_bytes;

#[derive(Clone, Copy)]
pub(super) struct Panel {
    usage: Signal<Option<Result<maintenance::CacheUsage, ()>>>,
    media: Signal<Option<u64>>,
    residual_offline: Signal<Option<u64>>,
    query: Task,
}

impl Panel {
    pub(super) fn new() -> Self {
        Self {
            usage: signal(None),
            media: signal(None),
            residual_offline: signal(None),
            query: Task::new(),
        }
    }

    pub(super) fn summary(self, details: bool) -> String {
        match self.usage.get() {
            None => "正在统计".into(),
            Some(Err(())) => "重新统计".into(),
            Some(Ok(stats)) if !details => format_bytes(stats.http.saturating_add(stats.pages)),
            Some(Ok(stats)) => format!(
                "{} / {}",
                format_bytes(stats.http),
                format_bytes(stats.pages)
            ),
        }
    }

    pub(super) fn media_summary(self) -> String {
        self.media.get().map_or_else(|| "管理".into(), format_bytes)
    }

    pub(super) fn has_residual_offline(self) -> bool {
        self.residual_offline.get().is_some()
    }

    pub(super) fn residual_offline_bytes(self) -> Option<u64> {
        self.residual_offline.get()
    }

    pub(super) fn residual_offline_summary(self) -> String {
        self.residual_offline.get().map_or_else(
            || "清理".into(),
            |bytes| format!("{} · 清理", format_bytes(bytes)),
        )
    }

    pub(super) fn enter(self, shell: Shell, page: Category) {
        self.query.cancel();
        if matches!(page, Category::System | Category::Detail(Detail::Cache)) {
            let system = page == Category::System;
            let client = shell.client.get();
            let check_residual = system && !shell.caps.offline;
            shell.load_local(
                self.query,
                move |app| {
                    let bytes = system
                        .then(|| {
                            client
                                .downloads()
                                .and_then(|queue| queue.media_bytes().ok())
                        })
                        .flatten();
                    let residual = check_residual
                        .then(|| client.diagnostics().residual_offline_bytes())
                        .flatten();
                    Ok((maintenance::usage(app)?, bytes, residual))
                },
                move |result| {
                    let stats = result.map(|(usage, bytes, residual)| {
                        if system {
                            self.media.set(bytes);
                            self.residual_offline.set(residual);
                        }
                        usage
                    });
                    self.usage.set(Some(stats.map_err(|_| ())));
                },
            );
        }
    }
}

impl Editor {
    pub(super) fn choose_option(self, setting: Setting, index: usize) {
        if self.busy.get_untracked() {
            return;
        }
        if setting == Setting::Proxy && index == 2 {
            return self.edit_text(setting);
        }
        let next = setting.apply_for(
            &self.shell.preferences.get_untracked(),
            index,
            self.shell.tv,
        );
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
                .write(nsh_client::catalog::clear_search_history)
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

    pub(super) fn clear_residual_offline(self) {
        self.network.query.cancel();
        self.busy.set(true);
        self.message.set("清理中…".into());
        let client = self.shell.client.get();
        let diag_client = client.clone();
        self.save.start(async move {
            let result = client
                .write(move |_| diag_client.diagnostics().clear_residual_offline())
                .await;
            self.busy.set(false);
            match result {
                Ok(()) => {
                    self.network.residual_offline.set(None);
                    self.focus_item(Setting::More(Detail::Cache));
                    self.message.set("已清理已有离线文件".into());
                }
                Err(_) => self.message.set("清理失败，请重试".into()),
            }
        });
    }
}
