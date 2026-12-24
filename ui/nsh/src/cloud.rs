use super::*;
use app_core::danmaku::RuleChange;
use mobile_client::comments::cloud::{self, CloudRules, Source};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Off,
    Guest,
    Loading,
    Ready,
    Failed,
    Writing,
    WriteFailed,
}

#[derive(Clone, Copy)]
pub(crate) struct Cloud {
    pub(crate) rules: Signal<Option<Arc<CloudRules>>>,
    phase: Signal<Phase>,
    retry: Stored<Option<Instant>>,
    read: Task,
    write: Task,
}

impl Cloud {
    pub(crate) fn new() -> Self {
        Self {
            rules: signal_with(None, SignalEquals::Never),
            phase: signal(Phase::Off),
            retry: stored(None),
            read: Task::new(),
            write: Task::new(),
        }
    }

    pub(crate) fn busy(self) -> bool {
        matches!(self.phase.get(), Phase::Loading | Phase::Writing)
    }

    pub(crate) fn guest(self) -> bool {
        self.phase.get() == Phase::Guest
    }

    pub(crate) fn summary(self) -> String {
        match self.phase.get() {
            Phase::Off => "未开启".into(),
            Phase::Guest => "请登录主账号".into(),
            Phase::Loading => "正在同步".into(),
            Phase::Failed if self.rules.with(Option::is_some) => "刷新失败 · 使用缓存".into(),
            Phase::Failed => "同步失败，点击重试".into(),
            Phase::Writing => "正在更新".into(),
            Phase::WriteFailed => "更新失败，请刷新".into(),
            Phase::Ready => self.rules.with(|rules| {
                let Some(rules) = rules else {
                    return "暂无规则".into();
                };
                let count = rules.data.rules.len();
                if rules.unsupported.is_empty() {
                    format!("{count} 条")
                } else {
                    format!("{count} 条 · {} 条不兼容", rules.unsupported.len())
                }
            }),
        }
    }
}

impl Shell {
    pub(super) fn observe_cloud(self) {
        let scope = computed(move || {
            (
                self.identity_epoch.get(),
                self.secure_storage && self.preferences.with(|p| p.danmaku.sync_rules()),
            )
        });
        effect(move || {
            let (_, enabled) = scope.get();
            let state = self.cloud;
            state.read.cancel();
            state.retry.replace(None);
            state.rules.set(None);
            state.phase.set(Phase::Off);
            if enabled {
                untracked(|| self.refresh_cloud(true));
            }
        });
    }

    pub(crate) fn refresh_cloud(self, force: bool) {
        let state = self.cloud;
        if !self.secure_storage
            || !self.preferences.with_untracked(|p| p.danmaku.sync_rules())
            || untracked(|| state.busy())
        {
            return;
        }
        if !force
            && (state.phase.get_untracked() == Phase::Guest
                || state.retry.get().is_some_and(|when| Instant::now() < when)
                || state
                    .rules
                    .with_untracked(|r| r.as_ref().is_some_and(|r| r.data.fresh())))
        {
            return;
        }
        let client = self.client.get();
        let epoch = self.identity_epoch.get_untracked();
        state.phase.set(Phase::Loading);
        state.read.start(async move {
            let source = client.read(Priority::Interactive, cloud::cached).await;
            if self.identity_epoch.get_untracked() != epoch {
                return;
            }
            let (uid, cached) = match source {
                Ok(Source::Guest) => {
                    state.rules.set(None);
                    state.phase.set(Phase::Guest);
                    return;
                }
                Ok(Source::Account(owner, rules)) => (owner, rules),
                Err(_) => {
                    state
                        .retry
                        .replace(Some(Instant::now() + Duration::from_secs(60)));
                    state.phase.set(Phase::Failed);
                    return;
                }
            };
            if !state
                .rules
                .with_untracked(|old| old.as_ref().is_some_and(|r| r.data.owner == uid))
            {
                state.rules.set(cached);
            }
            let result = client
                .read(Priority::Background, move |app| cloud::refresh(app, uid))
                .await;
            if self.identity_epoch.get_untracked() != epoch {
                return;
            }
            match result {
                Ok(rules) => {
                    state.rules.set(Some(rules));
                    state.phase.set(Phase::Ready);
                    state.retry.replace(None);
                }
                Err(error) => {
                    log::warn!("sync danmaku rules ({})", error.diagnostic());
                    state
                        .retry
                        .replace(Some(Instant::now() + Duration::from_secs(60)));
                    state.phase.set(Phase::Failed);
                }
            }
        });
    }

    pub(crate) fn change_cloud(self, source: Arc<CloudRules>, change: RuleChange) {
        let state = self.cloud;
        if untracked(|| state.busy())
            || !state
                .rules
                .with_untracked(|r| r.as_ref().is_some_and(|r| Arc::ptr_eq(r, &source)))
        {
            return;
        }
        let client = self.client.get();
        let epoch = self.identity_epoch.get_untracked();
        state.phase.set(Phase::Writing);
        state.write.start(async move {
            let result = client
                .write(move |app| cloud::change(app, &source, change))
                .await;
            if epoch != self.identity_epoch.get_untracked()
                || state.phase.get_untracked() != Phase::Writing
            {
                return;
            }
            match result {
                Ok(rules) => {
                    state.rules.set(Some(rules));
                    state.phase.set(Phase::Ready);
                    state.retry.replace(None);
                }
                Err(error) => {
                    log::warn!("change danmaku rule ({})", error.diagnostic());
                    state.phase.set(Phase::WriteFailed);
                }
            }
        });
    }
}
