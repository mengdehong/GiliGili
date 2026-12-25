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

#[derive(Default)]
pub struct RuleSync {
    revision: u64,
    enabled: bool,
    pub rules: Option<Arc<CloudRules>>,
    pub guest: bool,
    pub error: Option<&'static str>,
    retry_after: Option<Instant>,
    request: Option<Task<()>>,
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

    fn reconcile(cx: &mut App) {
        let revision = AccountChanges::revision(cx, Purpose::Main);
        let enabled = cx.global::<CurrentSettings>().0.danmaku.sync_rules;
        let state = cx.global::<Self>();
        if state.revision != revision || state.enabled != enabled {
            cx.set_global(Self { revision, enabled, ..Self::default() });
            if enabled {
                Self::refresh(cx);
            }
        }
    }

    pub fn loading(&self) -> bool {
        self.request.is_some()
    }

    pub fn on_video(cx: &mut App) {
        let Some(state) = cx.try_global::<Self>() else {
            return;
        };
        if !state.guest
            && !state.rules.as_ref().is_some_and(|rules| rules.data.fresh())
            && !state.retry_after.is_some_and(|deadline| deadline > Instant::now())
        {
            Self::refresh(cx);
        }
    }

    fn finish(&mut self, result: Result<Option<Arc<CloudRules>>, &'static str>) {
        self.request = None;
        match result {
            Ok(rules) => {
                self.guest = rules.is_none();
                self.rules = rules;
                self.error = None;
                self.retry_after = None;
            }
            Err(error) => {
                self.error = Some(error);
                self.retry_after = Some(Instant::now() + Duration::from_mins(1));
            }
        }
    }

    pub fn change(source: &Arc<CloudRules>, change: RuleChange, cx: &mut App) -> bool {
        let state = cx.global::<Self>();
        if state.loading()
            || state.pending.is_some()
            || !state.enabled
            || state.revision != AccountChanges::revision(cx, Purpose::Main)
            || !state.rules.as_ref().is_some_and(|rules| Arc::ptr_eq(rules, source))
        {
            return false;
        }
        let change = Arc::new(change);
        let source = source.clone();
        let api = application(cx);
        let state = cx.global_mut::<Self>();
        state.pending = Some(change.clone());
        state.write_error = None;
        cx.spawn(async move |cx| {
            let write = change.clone();
            let result = cx
                .background_executor()
                .spawn(async move {
                    if let RuleChange::AddRegex(pattern) = write.as_ref()
                        && cloud_regex(pattern).is_none()
                    {
                        return Err("正则表达式无效或不兼容");
                    }
                    api.change_danmaku_rule(&source.data, &write)
                        .map(CloudRules::compile)
                        .map_err(|error| error.diagnostic())
                })
                .await;
            cx.update(|cx| {
                let state = cx.global_mut::<Self>();
                if !state
                    .pending
                    .as_ref()
                    .is_some_and(|pending| Arc::ptr_eq(pending, &change))
                {
                    return;
                }
                state.pending = None;
                match result {
                    Ok(updated) => {
                        state.rules = Some(updated);
                        Self::refresh(cx);
                    }
                    Err(error) => {
                        state.write_error = Some(error);
                        local_data(cx).record_error("修改 B 站弹幕屏蔽规则失败", error);
                    }
                }
            });
        })
        .detach();
        true
    }

    pub fn refresh(cx: &mut App) {
        let state = cx.global::<Self>();
        if !state.enabled || state.loading() || state.pending.is_some() {
            return;
        }
        let load_cache = state.rules.is_none();
        let api = application(cx);
        let request = cx.spawn(async move |cx| {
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
                    if rules.is_some() {
                        cx.update(|cx| cx.global_mut::<Self>().rules = rules);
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
        let state = cx.global_mut::<Self>();
        state.error = None;
        state.write_error = None;
        state.request = Some(request);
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
}
