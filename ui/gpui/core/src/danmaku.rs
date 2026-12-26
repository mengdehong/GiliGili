use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use app_core::{
    accounts::{Identity, Purpose},
    danmaku::RuleChange,
    snapshots,
};
use gpui_kit::{App, Global, Task};

use crate::{
    accounts::AccountChanges,
    network::{Priority, ReadExecutor},
    services::{CurrentSettings, application, local_data},
};

pub use danmaku_core::cloud::{CloudRules, Matcher};
use danmaku_core::cloud::cloud_regex;

struct SyncError {
    message: &'static str,
    retry_after: Instant,
}

#[derive(Default)]
enum RuleSyncState {
    #[default]
    Disabled,
    Guest,
    Idle {
        rules: Option<Arc<CloudRules>>,
        sync_error: Option<SyncError>,
        write_error: Option<&'static str>,
    },
    Refreshing {
        rules: Option<Arc<CloudRules>>,
        _task: Task<()>,
    },
    Mutating {
        rules: Arc<CloudRules>,
        change: Arc<RuleChange>,
        _task: Task<()>,
    },
}

#[derive(Default)]
pub struct RuleSync {
    revision: u64,
    state: RuleSyncState,
    pub rules: Option<Arc<CloudRules>>,
    pub guest: bool,
    pub error: Option<&'static str>,
    pub pending: Option<Arc<RuleChange>>,
    pub write_error: Option<&'static str>,
}

impl Global for RuleSync {}

impl RuleSync {
    pub fn init(cx: &mut App) {
        cx.set_global(Self::default());
        cx.observe_global::<AccountChanges>(Self::reconcile).detach();
        cx.observe_global::<CurrentSettings>(Self::reconcile).detach();
        Self::reconcile(cx);
    }

    fn set_state(&mut self, next: RuleSyncState) {
        self.state = next;
        self.sync_projection();
    }

    fn sync_projection(&mut self) {
        match &self.state {
            RuleSyncState::Disabled => {
                self.rules = None;
                self.guest = false;
                self.error = None;
                self.pending = None;
                self.write_error = None;
            }
            RuleSyncState::Guest => {
                self.rules = None;
                self.guest = true;
                self.error = None;
                self.pending = None;
                self.write_error = None;
            }
            RuleSyncState::Idle { rules, sync_error, write_error } => {
                self.rules = rules.clone();
                self.guest = false;
                self.error = sync_error.as_ref().map(|err| err.message);
                self.pending = None;
                self.write_error = *write_error;
            }
            RuleSyncState::Refreshing { rules, .. } => {
                self.rules = rules.clone();
                self.guest = false;
                self.error = None;
                self.pending = None;
                self.write_error = None;
            }
            RuleSyncState::Mutating { rules, change, .. } => {
                self.rules = Some(rules.clone());
                self.guest = false;
                self.error = None;
                self.pending = Some(change.clone());
                self.write_error = None;
            }
        }
    }

    fn reconcile(cx: &mut App) {
        let revision = AccountChanges::revision(cx, Purpose::Main);
        let enabled = cx.global::<CurrentSettings>().0.danmaku.sync_rules;
        let state = cx.global::<Self>();
        let was_enabled = !matches!(state.state, RuleSyncState::Disabled);
        if state.revision != revision || was_enabled != enabled {
            let mut next = Self { revision, ..Self::default() };
            if enabled {
                next.set_state(RuleSyncState::Idle {
                    rules: None,
                    sync_error: None,
                    write_error: None,
                });
            }
            cx.set_global(next);
            if enabled {
                Self::refresh(cx);
            }
        }
    }

    pub fn loading(&self) -> bool {
        match &self.state {
            RuleSyncState::Refreshing { .. } => true,
            RuleSyncState::Disabled
            | RuleSyncState::Guest
            | RuleSyncState::Idle { .. }
            | RuleSyncState::Mutating { .. } => false,
        }
    }

    pub fn on_video(cx: &mut App) {
        let Some(state) = cx.try_global::<Self>() else {
            return;
        };
        let should_refresh = match &state.state {
            RuleSyncState::Idle { rules, sync_error, .. } => {
                !rules.as_ref().is_some_and(|rules| rules.data.fresh())
                    && !sync_error
                        .as_ref()
                        .is_some_and(|err| err.retry_after > Instant::now())
            }
            RuleSyncState::Disabled
            | RuleSyncState::Guest
            | RuleSyncState::Refreshing { .. }
            | RuleSyncState::Mutating { .. } => false,
        };
        if should_refresh {
            Self::refresh(cx);
        }
    }

    fn attach_cached_rules(&mut self, cached: Arc<CloudRules>) {
        if let RuleSyncState::Refreshing { rules, .. } = &mut self.state {
            *rules = Some(cached);
            self.sync_projection();
        }
    }

    fn finish(&mut self, result: Result<Option<Arc<CloudRules>>, &'static str>) {
        let existing = match std::mem::take(&mut self.state) {
            RuleSyncState::Disabled | RuleSyncState::Guest => None,
            RuleSyncState::Idle { rules, .. } | RuleSyncState::Refreshing { rules, .. } => rules,
            RuleSyncState::Mutating { rules, .. } => Some(rules),
        };
        let next = match result {
            Ok(Some(rules)) => RuleSyncState::Idle {
                rules: Some(rules),
                sync_error: None,
                write_error: None,
            },
            Ok(None) => RuleSyncState::Guest,
            Err(message) => RuleSyncState::Idle {
                rules: existing,
                sync_error: Some(SyncError {
                    message,
                    retry_after: Instant::now() + Duration::from_mins(1),
                }),
                write_error: None,
            },
        };
        self.set_state(next);
    }

    fn finish_change(
        &mut self,
        result: Result<Arc<CloudRules>, &'static str>,
    ) -> Option<Result<(), &'static str>> {
        let previous = match std::mem::take(&mut self.state) {
            RuleSyncState::Mutating { rules, .. } => rules,
            other => {
                self.set_state(other);
                return None;
            }
        };
        match result {
            Ok(updated) => {
                self.set_state(RuleSyncState::Idle {
                    rules: Some(updated),
                    sync_error: None,
                    write_error: None,
                });
                Some(Ok(()))
            }
            Err(error) => {
                self.set_state(RuleSyncState::Idle {
                    rules: Some(previous),
                    sync_error: None,
                    write_error: Some(error),
                });
                Some(Err(error))
            }
        }
    }

    pub fn change(source: &Arc<CloudRules>, change: RuleChange, cx: &mut App) -> bool {
        let state = cx.global::<Self>();
        let can_change = state.revision == AccountChanges::revision(cx, Purpose::Main)
            && match &state.state {
                RuleSyncState::Idle { rules: Some(rules), .. } => Arc::ptr_eq(rules, source),
                RuleSyncState::Disabled
                | RuleSyncState::Guest
                | RuleSyncState::Idle { rules: None, .. }
                | RuleSyncState::Refreshing { .. }
                | RuleSyncState::Mutating { .. } => false,
            };
        if !can_change {
            return false;
        }
        let change = Arc::new(change);
        let source = source.clone();
        let api = application(cx);
        let write = change.clone();
        let request_source = source.clone();
        let task = cx.spawn(async move |cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    if let RuleChange::AddRegex(pattern) = write.as_ref()
                        && cloud_regex(pattern).is_none()
                    {
                        return Err("正则表达式无效或不兼容");
                    }
                    api.change_danmaku_rule(&request_source.data, &write)
                        .map(CloudRules::compile)
                        .map_err(|error| error.diagnostic())
                })
                .await;
            cx.update(|cx| {
                match cx.global_mut::<Self>().finish_change(result) {
                    Some(Ok(())) => Self::refresh(cx),
                    Some(Err(error)) => {
                        local_data(cx).record_error("修改 B 站弹幕屏蔽规则失败", error);
                    }
                    None => {}
                }
            });
        });
        cx.global_mut::<Self>().set_state(RuleSyncState::Mutating {
            rules: source,
            change,
            _task: task,
        });
        true
    }

    pub fn refresh(cx: &mut App) {
        let existing = match &cx.global::<Self>().state {
            RuleSyncState::Guest => None,
            RuleSyncState::Idle { rules, .. } => rules.clone(),
            RuleSyncState::Disabled
            | RuleSyncState::Refreshing { .. }
            | RuleSyncState::Mutating { .. } => return,
        };
        let load_cache = existing.is_none();
        let api = application(cx);
        let task = cx.spawn(async move |cx| {
            let reader = api.clone();
            let cached = cx
                .background_executor()
                .spawn(async move {
                    let identity = reader.accounts()?.selected(Purpose::Main)?;
                    let rules = match identity {
                        Identity::Saved(uid) if load_cache => snapshots::danmaku_rules(uid)
                            .read(reader.snapshots())
                            .into_value()
                            .filter(|data| data.owner == uid)
                            .map(CloudRules::compile),
                        _ => None,
                    };
                    Ok::<_, String>((identity, rules))
                })
                .await;
            let result = match cached {
                Ok((Identity::Guest, _)) => Ok(None),
                Err(_) => Err("无法读取主账号"),
                Ok((Identity::Saved(uid), rules)) => {
                    if let Some(rules) = rules {
                        cx.update(|cx| cx.global_mut::<Self>().attach_cached_rules(rules));
                    }
                    cx.background_executor()
                        .spawn_read(Priority::Background, async move {
                            api.refresh_danmaku_rules(uid)
                                .map(CloudRules::compile)
                                .map(Some)
                                .map_err(|error| error.diagnostic())
                        })
                        .await
                }
            };
            cx.update(|cx| {
                if let Err(error) = result {
                    local_data(cx).record_error("同步 B 站弹幕屏蔽规则失败", error);
                }
                cx.global_mut::<Self>().finish(result);
            });
        });
        cx.global_mut::<Self>().set_state(RuleSyncState::Refreshing {
            rules: existing,
            _task: task,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{num::NonZeroU64, time::SystemTime};
    use app_core::danmaku::{BlockRule, BlockRules};

    fn entries(rules: Vec<BlockRule>) -> Vec<app_core::danmaku::AccountRule> {
        rules
            .into_iter()
            .map(|value| app_core::danmaku::AccountRule { id: None, value })
            .collect()
    }

    #[test]
    fn sync_failure_keeps_cached_rules_until_replaced_or_signed_out() {
        let mut sync = RuleSync::default();
        let rules = |rules| {
            CloudRules::compile(BlockRules {
                owner: NonZeroU64::MIN,
                rules: entries(rules),
                synced_at: SystemTime::now(),
                valid_for: Duration::from_hours(1),
            })
        };
        sync.finish(Ok(Some(rules(vec![BlockRule::Keyword("剧透".into())]))));
        sync.finish(Err("断网"));
        assert!(sync.rules.as_ref().unwrap().matcher.blocks("剧透", None));
        sync.finish(Ok(Some(rules(vec![]))));
        assert!(!sync.rules.as_ref().unwrap().matcher.blocks("剧透", None));
        assert!(sync.error.is_none());
        sync.finish(Ok(None));
        assert!(sync.guest && sync.rules.is_none());
    }

    #[test]
    fn failed_mutation_preserves_rules_and_records_write_error() {
        let mut sync = RuleSync::default();
        let compiled = CloudRules::compile(BlockRules {
            owner: NonZeroU64::MIN,
            rules: entries(vec![BlockRule::Keyword("剧透".into())]),
            synced_at: SystemTime::now(),
            valid_for: Duration::from_hours(1),
        });
        sync.set_state(RuleSyncState::Mutating {
            rules: compiled.clone(),
            change: Arc::new(RuleChange::AddKeyword("测试".into())),
            _task: Task::ready(()),
        });
        assert!(sync.pending.is_some());
        assert!(!sync.loading());

        assert_eq!(sync.finish_change(Err("写入失败")), Some(Err("写入失败")));
        assert!(sync.pending.is_none());
        assert_eq!(sync.write_error, Some("写入失败"));
        assert!(Arc::ptr_eq(sync.rules.as_ref().unwrap(), &compiled));
    }
}
