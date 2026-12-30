//! Immutable preferences shared with playback. Compiled user patterns never
//! cross the native boundary and are reused by all windows of a session.
pub mod cloud;
mod controls;

use app_core::{Application, RequestError, links::Bvid};
pub use controls::Control;
pub use danmaku_core::preferences::{Rule, RuleKind, matching_rules};
use danmaku_core::{Filter, RuleError, preferences::Prefs};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::{fmt, num::NonZeroU64, sync::Arc};

pub fn recall_danmaku(
    app: &Application,
    bvid: &Bvid,
    cid: NonZeroU64,
    id: NonZeroU64,
    expected: NonZeroU64,
) -> Result<app_core::danmaku::ActionResult, RequestError> {
    crate::catalog::engagement::react_to_danmaku(
        app,
        bvid,
        cid,
        id,
        app_core::danmaku::Action::Recall,
        expected,
    )
}

#[derive(Clone)]
pub struct Comments {
    prefs: Arc<Prefs>,
    filter: Arc<Filter>,
}

impl PartialEq for Comments {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.prefs, &other.prefs) || self.prefs == other.prefs
    }
}
impl Eq for Comments {}

impl fmt::Debug for Comments {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Comments")
            .field("enabled", &self.prefs.enabled)
            .field("rule_count", &self.prefs.rules.len())
            .finish_non_exhaustive()
    }
}

impl Serialize for Comments {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.prefs.serialize(serializer)
    }
}
impl<'de> Deserialize<'de> for Comments {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Stored {
            Enabled(bool),
            Full {
                #[serde(default)]
                sync_rules: bool,
                #[serde(flatten)]
                prefs: Prefs,
            },
        }
        let mut prefs = match Stored::deserialize(deserializer)? {
            Stored::Enabled(enabled) => Prefs {
                enabled,
                sync_rules: false,
                ..Prefs::default()
            },
            Stored::Full { sync_rules, prefs } => Prefs {
                sync_rules,
                ..prefs
            },
        };
        prefs.normalize();
        prefs.scroll_duration = prefs.scroll_duration.clamp(40, 120);
        prefs.fixed_duration = prefs.fixed_duration.clamp(20, 100);
        let filter = Filter::compile(&prefs.rules)
            .map_err(|_| serde::de::Error::custom("invalid comment filter"))?;
        Ok(Self {
            prefs: Arc::new(prefs),
            filter: Arc::new(filter),
        })
    }
}

impl Comments {
    pub const MAX_RULES: usize = Filter::MAX_RULES;
    pub const MAX_LENGTH: usize = Filter::MAX_LENGTH;

    pub fn sync_rules(&self) -> bool {
        self.prefs.sync_rules
    }

    pub fn set_sync_rules(&mut self, enabled: bool) {
        if enabled != self.sync_rules() {
            Arc::make_mut(&mut self.prefs).sync_rules = enabled;
        }
    }

    pub fn enabled(&self) -> bool {
        self.prefs.enabled
    }
    pub fn avoid_subjects(&self) -> bool {
        self.enabled() && self.prefs.avoid_subjects
    }
    pub fn toggle(&mut self) {
        let prefs = Arc::make_mut(&mut self.prefs);
        prefs.enabled = !prefs.enabled;
    }
    pub fn rules(&self) -> &[Rule] {
        &self.prefs.rules
    }
    pub(crate) fn prefs(&self) -> &Prefs {
        &self.prefs
    }
    pub(crate) fn filter(&self) -> &Filter {
        &self.filter
    }

    /// Used by the write worker. Invalid edits do not replace the old matcher.
    pub(crate) fn edit_rule(
        &mut self,
        index: Option<usize>,
        next: Option<Rule>,
    ) -> Result<(), &'static str> {
        let mut rules = self.prefs.rules.clone();
        if let Some(i) = index {
            if i >= rules.len() {
                return Err("规则已变化，请重新选择");
            }
            rules.remove(i);
        }
        if let Some(rule) = next {
            if rules.contains(&rule) {
                return Err("规则已经存在");
            }
            rules.insert(index.unwrap_or(rules.len()), rule);
        }
        let filter = Filter::compile(&rules).map_err(|error| match error {
            RuleError::TooMany => "本机最多保存 100 条屏蔽规则",
            RuleError::TooLong => "每条规则最多 128 个字符",
            RuleError::Blank => "请输入要屏蔽的内容",
            RuleError::InvalidPattern => "正则表达式无效或过于复杂",
        })?;
        Arc::make_mut(&mut self.prefs).rules = rules;
        self.filter = Arc::new(filter);
        Ok(())
    }
}

impl Default for Comments {
    fn default() -> Self {
        Self {
            prefs: Arc::new(Prefs {
                sync_rules: false,
                ..Prefs::default()
            }),
            filter: Arc::new(Filter::default()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mobile_rule_sync_requires_saved_consent() {
        for document in ["true", "{}", r#"{"enabled":true}"#] {
            let config: Comments = serde_json::from_str(document).unwrap();
            assert!(!config.sync_rules());
        }
        let mut config = Comments::default();
        config.set_sync_rules(true);
        let encoded = serde_json::to_string(&config).unwrap();
        assert!(
            serde_json::from_str::<Comments>(&encoded)
                .unwrap()
                .sync_rules()
        );
    }

    #[test]
    fn boolean_documents_and_rule_updates_preserve_local_behavior() {
        let mut profile: Comments = serde_json::from_str("false").unwrap();
        assert!(!profile.enabled());
        profile
            .edit_rule(None, Some(Rule::Keyword("old".into())))
            .unwrap();
        let saved = profile.clone();
        assert!(
            profile
                .edit_rule(Some(0), Some(Rule::Regex("(".into())))
                .is_err()
        );
        assert!(
            profile
                .edit_rule(None, Some(Rule::Keyword("old".into())))
                .is_err()
        );
        assert_eq!(profile, saved);
        profile
            .edit_rule(Some(0), Some(Rule::Regex("(?i)word".into())))
            .unwrap();
        assert!(profile.filter.blocks("WORD", None));
        assert!(!saved.filter.blocks("WORD", None));
        assert!(saved.filter.blocks("old", None));
        assert!(!format!("{profile:?}").contains("word"));
        assert!(!profile.prefs.sync_rules);
    }
}
