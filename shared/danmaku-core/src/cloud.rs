use std::{
    collections::HashSet,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};

use aho_corasick::{AhoCorasick, AhoCorasickBuilder, AhoCorasickKind, MatchKind};
use app_core::danmaku::{BlockRule, BlockRules, RuleChange, UserHash};
use regex::{Regex, RegexSet};

use crate::preferences::Rule;

static NEXT_CLOUD_ID: AtomicU64 = AtomicU64::new(1);

#[derive(Default)]
pub(crate) enum KeywordMatcher {
    #[default]
    Empty,
    MatchAll,
    Automaton(AhoCorasick),
    Fallback(Vec<String>),
}

impl KeywordMatcher {
    pub(crate) fn new<'a>(words: impl IntoIterator<Item = &'a str>) -> Self {
        let mut non_empty = Vec::new();
        for word in words {
            if word.is_empty() {
                return Self::MatchAll;
            }
            non_empty.push(word);
        }
        if non_empty.is_empty() {
            return Self::Empty;
        }
        let kind = (non_empty.len() <= 1024).then_some(AhoCorasickKind::DFA);
        let automaton = AhoCorasickBuilder::new()
            .match_kind(MatchKind::Standard)
            .kind(kind)
            .build(&non_empty)
            .or_else(|_| {
                AhoCorasickBuilder::new()
                    .match_kind(MatchKind::Standard)
                    .build(&non_empty)
            });
        match automaton {
            Ok(automaton) => Self::Automaton(automaton),
            Err(_) => Self::Fallback(non_empty.into_iter().map(str::to_owned).collect()),
        }
    }

    #[inline]
    pub(crate) fn is_match(&self, text: &str) -> bool {
        match self {
            Self::Empty => false,
            Self::MatchAll => true,
            Self::Automaton(automaton) => automaton.is_match(text),
            Self::Fallback(words) => words.iter().any(|word| text.contains(word)),
        }
    }
}

#[derive(Default)]
enum PatternMatcher {
    #[default]
    Empty,
    Set(RegexSet),
    Fallback(Vec<Regex>),
}

impl PatternMatcher {
    fn from_valid<'a>(patterns: impl IntoIterator<Item = &'a str>) -> Self {
        let patterns: Vec<&str> = patterns.into_iter().collect();
        if patterns.is_empty() {
            return Self::Empty;
        }
        match RegexSet::new(&patterns) {
            Ok(set) => Self::Set(set),
            Err(_) => Self::Fallback(
                patterns
                    .into_iter()
                    .filter_map(|pattern| Regex::new(pattern).ok())
                    .collect(),
            ),
        }
    }

    #[inline]
    fn is_match(&self, text: &str) -> bool {
        match self {
            Self::Empty => false,
            Self::Set(set) => set.is_match(text),
            Self::Fallback(patterns) => patterns.iter().any(|pattern| pattern.is_match(text)),
        }
    }
}

#[derive(Default)]
struct CompiledMatcher {
    keywords: Arc<KeywordMatcher>,
    patterns: Arc<PatternMatcher>,
    users: Arc<HashSet<UserHash>>,
}

impl CompiledMatcher {
    #[inline]
    fn blocks(&self, text: &str, user: Option<UserHash>) -> bool {
        (!self.users.is_empty() && user.is_some_and(|user| self.users.contains(&user)))
            || self.keywords.is_match(text)
            || self.patterns.is_match(text)
    }
}

#[derive(Default)]
pub struct Matcher {
    keywords: Vec<String>,
    keyword_set: HashSet<String>,
    patterns: Vec<String>,
    pattern_set: HashSet<String>,
    users: HashSet<UserHash>,
    own: CompiledMatcher,
    combined: Option<(u64, CompiledMatcher)>,
}

impl Matcher {
    fn is_empty(&self) -> bool {
        self.keywords.is_empty() && self.patterns.is_empty() && self.users.is_empty()
    }

    pub fn local(rules: &[Rule], cloud: Option<&CloudRules>) -> Self {
        let mut matcher = Self::default();
        let mut raw_patterns = Vec::new();
        for rule in rules
            .iter()
            .filter(|rule| !cloud.is_some_and(|cloud| cloud.contains(rule)))
        {
            match rule {
                Rule::Keyword(text) => {
                    matcher.keyword_set.insert(text.clone());
                    matcher.keywords.push(text.clone());
                }
                Rule::Regex(pattern) => raw_patterns.push(pattern.as_str()),
                Rule::User(uid) => {
                    matcher.users.insert(UserHash::from_uid(*uid));
                }
            }
        }
        let own_patterns = if raw_patterns.is_empty() {
            PatternMatcher::Empty
        } else if let Ok(set) = RegexSet::new(&raw_patterns) {
            for &pattern in &raw_patterns {
                matcher.pattern_set.insert(pattern.to_owned());
                matcher.patterns.push(pattern.to_owned());
            }
            PatternMatcher::Set(set)
        } else {
            let mut valid = Vec::new();
            for pattern in raw_patterns {
                if let Ok(regex) = Regex::new(pattern) {
                    matcher.pattern_set.insert(pattern.to_owned());
                    matcher.patterns.push(pattern.to_owned());
                    valid.push(regex);
                }
            }
            match RegexSet::new(matcher.patterns.iter().map(String::as_str)) {
                Ok(set) => PatternMatcher::Set(set),
                Err(_) if valid.is_empty() => PatternMatcher::Empty,
                Err(_) => PatternMatcher::Fallback(valid),
            }
        };
        matcher.own = CompiledMatcher {
            keywords: Arc::new(KeywordMatcher::new(matcher.keywords.iter().map(String::as_str))),
            patterns: Arc::new(own_patterns),
            users: Arc::new(matcher.users.clone()),
        };
        if let Some(cloud) = cloud
            && !matcher.is_empty()
            && !cloud.matcher.is_empty()
        {
            let keywords = if matcher.keywords.is_empty() {
                cloud.matcher.own.keywords.clone()
            } else if cloud.matcher.keywords.is_empty() {
                matcher.own.keywords.clone()
            } else {
                Arc::new(KeywordMatcher::new(
                    matcher
                        .keywords
                        .iter()
                        .chain(&cloud.matcher.keywords)
                        .map(String::as_str),
                ))
            };
            let patterns = if matcher.patterns.is_empty() {
                cloud.matcher.own.patterns.clone()
            } else if cloud.matcher.patterns.is_empty() {
                matcher.own.patterns.clone()
            } else {
                Arc::new(PatternMatcher::from_valid(
                    matcher
                        .patterns
                        .iter()
                        .chain(&cloud.matcher.patterns)
                        .map(String::as_str),
                ))
            };
            let users = if matcher.users.is_empty() {
                cloud.matcher.own.users.clone()
            } else if cloud.matcher.users.is_empty() {
                matcher.own.users.clone()
            } else {
                let mut merged = matcher.users.clone();
                merged.extend(cloud.matcher.users.iter().copied());
                Arc::new(merged)
            };
            matcher.combined = Some((cloud.id, CompiledMatcher { keywords, patterns, users }));
        }
        matcher
    }

    pub fn blocks_with_cloud(
        &self,
        cloud: Option<&CloudRules>,
        text: &str,
        user: Option<UserHash>,
    ) -> bool {
        match cloud {
            Some(cloud) if self.is_empty() => cloud.matcher.blocks(text, user),
            Some(cloud) => match &self.combined {
                Some((id, combined)) if *id == cloud.id => combined.blocks(text, user),
                _ => self.blocks(text, user) || cloud.matcher.blocks(text, user),
            },
            None => self.blocks(text, user),
        }
    }

    pub fn blocks(&self, text: &str, user: Option<UserHash>) -> bool {
        self.own.blocks(text, user)
    }
}

fn local_pattern(pattern: &str) -> Option<std::borrow::Cow<'_, str>> {
    let Some((body, flags)) = pattern.strip_prefix('/').and_then(|text| text.rsplit_once('/')) else {
        return Some(pattern.into());
    };
    if body.is_empty() || !flags.chars().all(|flag| "gimsu".contains(flag)) {
        return None;
    }
    let flags: String = "ims".chars().filter(|flag| flags.contains(*flag)).collect();
    if flags.is_empty() {
        Some(body.into())
    } else {
        Some(format!("(?{flags}){body}").into())
    }
}

pub fn cloud_regex(pattern: &str) -> Option<Regex> {
    Regex::new(&local_pattern(pattern)?).ok()
}

pub struct CloudRules {
    id: u64,
    pub data: BlockRules,
    pub matcher: Matcher,
    pub unsupported: HashSet<usize>,
    pub counts: [usize; 3],
}

impl CloudRules {
    pub fn contains(&self, rule: &Rule) -> bool {
        match rule {
            Rule::Keyword(word) => self.matcher.keyword_set.contains(word),
            Rule::Regex(pattern) => self.matcher.pattern_set.contains(pattern),
            Rule::User(uid) => self.matcher.users.contains(&UserHash::from_uid(*uid)),
        }
    }

    pub fn copy_change(rule: &Rule) -> Option<RuleChange> {
        match rule {
            Rule::Keyword(text) => Some(RuleChange::AddKeyword(text.clone())),
            Rule::Regex(pattern) => {
                let encoded = match pattern.strip_prefix("(?").and_then(|rest| rest.split_once(')')) {
                    Some((flags, body))
                        if !flags.is_empty() && flags.chars().all(|c| "ims".contains(c)) =>
                    {
                        format!("/{body}/{flags}")
                    }
                    _ if pattern.starts_with('/') => format!("/{pattern}/"),
                    _ => pattern.clone(),
                };
                (local_pattern(&encoded)?.as_ref() == pattern).then_some(RuleChange::AddRegex(encoded))
            }
            Rule::User(_) => None,
        }
    }

    pub fn local_rule(&self, index: usize) -> Option<Rule> {
        match &self.data.rules.get(index)?.value {
            BlockRule::Keyword(text) => Some(Rule::Keyword(text.clone())),
            BlockRule::Regex(pattern) if !self.unsupported.contains(&index) => {
                Some(Rule::Regex(local_pattern(pattern)?.into_owned()))
            }
            _ => None,
        }
    }

    pub fn compile(data: BlockRules) -> Arc<Self> {
        let mut matcher = Matcher::default();
        let mut unsupported = HashSet::new();
        let mut counts = [0; 3];
        let mut candidates = Vec::new();
        for (index, rule) in data.rules.iter().enumerate() {
            match &rule.value {
                BlockRule::Keyword(text) => {
                    counts[0] += 1;
                    matcher.keyword_set.insert(text.clone());
                    matcher.keywords.push(text.clone());
                }
                BlockRule::Regex(pattern) => {
                    counts[1] += 1;
                    match local_pattern(pattern) {
                        Some(translated) => candidates.push((index, translated.into_owned())),
                        None => {
                            unsupported.insert(index);
                        }
                    }
                }
                BlockRule::User(hash) => {
                    counts[2] += 1;
                    matcher.users.insert(*hash);
                }
            }
        }
        let compiled_patterns = if candidates.is_empty() {
            PatternMatcher::Empty
        } else if let Ok(set) = RegexSet::new(candidates.iter().map(|(_, p)| p.as_str())) {
            for (_, pattern) in candidates {
                matcher.pattern_set.insert(pattern.clone());
                matcher.patterns.push(pattern);
            }
            PatternMatcher::Set(set)
        } else {
            let mut valid = Vec::new();
            for (index, pattern) in candidates {
                match Regex::new(&pattern) {
                    Ok(regex) => {
                        matcher.pattern_set.insert(pattern.clone());
                        matcher.patterns.push(pattern);
                        valid.push(regex);
                    }
                    Err(_) => {
                        unsupported.insert(index);
                    }
                }
            }
            match RegexSet::new(matcher.patterns.iter().map(String::as_str)) {
                Ok(set) => PatternMatcher::Set(set),
                Err(_) if valid.is_empty() => PatternMatcher::Empty,
                Err(_) => PatternMatcher::Fallback(valid),
            }
        };
        matcher.own = CompiledMatcher {
            keywords: Arc::new(KeywordMatcher::new(matcher.keywords.iter().map(String::as_str))),
            patterns: Arc::new(compiled_patterns),
            users: Arc::new(matcher.users.clone()),
        };
        Arc::new(Self {
            id: NEXT_CLOUD_ID.fetch_add(1, Ordering::Relaxed),
            data,
            matcher,
            unsupported,
            counts,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{num::NonZeroU64, time::Duration};

    fn entries(rules: Vec<BlockRule>) -> Vec<app_core::danmaku::AccountRule> {
        rules
            .into_iter()
            .map(|value| app_core::danmaku::AccountRule { id: None, value })
            .collect()
    }

    #[test]
    fn copied_rules_keep_flags_and_remain_active_without_the_cloud() {
        let uid = NonZeroU64::MIN;
        let cloud = CloudRules::compile(BlockRules {
            owner: uid,
            rules: entries(vec![
                BlockRule::Keyword("剧透".into()),
                BlockRule::Regex("/spoiler/i".into()),
                BlockRule::User(UserHash::from_uid(uid)),
                BlockRule::Regex("[".into()),
            ]),
            synced_at: media_core::time::system_now(),
            valid_for: Duration::from_hours(1),
        });
        assert!(cloud.local_rule(2).is_none());
        assert!(cloud.local_rule(3).is_none());
        let local = [
            cloud.local_rule(0).unwrap(),
            cloud.local_rule(1).unwrap(),
            Rule::User(uid),
            Rule::Keyword("本地".into()),
        ];
        assert_eq!(
            CloudRules::copy_change(&local[0]),
            Some(RuleChange::AddKeyword("剧透".into()))
        );
        assert_eq!(
            CloudRules::copy_change(&local[1]),
            Some(RuleChange::AddRegex("/spoiler/i".into()))
        );
        assert_eq!(CloudRules::copy_change(&local[2]), None);
        let combined = Matcher::local(&local, Some(&cloud));
        assert!(combined.blocks_with_cloud(Some(&cloud), "本地", None));
        assert!(combined.blocks_with_cloud(Some(&cloud), "前方剧透", None));
        assert!(combined.blocks_with_cloud(Some(&cloud), "Spoiler", None));
        assert!(!combined.blocks_with_cloud(Some(&cloud), "正常内容", None));
        assert_eq!(combined.keywords, ["本地"]);
        assert!(combined.patterns.is_empty() && combined.users.is_empty());
        let offline = Matcher::local(&local, None);
        assert!(offline.blocks("剧透", None));
        assert!(offline.blocks("Spoiler", None));
        assert!(offline.blocks("你好", Some(UserHash::from_uid(uid))));
    }

    #[test]
    fn cloud_rules_match_display_text_and_author_without_changing_local_rules() {
        let hash = UserHash::from_uid(NonZeroU64::new(42).unwrap());
        let cloud = CloudRules::compile(BlockRules {
            owner: NonZeroU64::MIN,
            rules: entries(vec![
                BlockRule::Keyword("剧透".into()),
                BlockRule::Regex("/^广告/".into()),
                BlockRule::Regex("[".into()),
                BlockRule::Regex("/spoiler/i".into()),
                BlockRule::User(hash),
            ]),
            synced_at: media_core::time::system_now(),
            valid_for: Duration::from_hours(24),
        });
        let local = Matcher::local(&[Rule::Keyword("本地".into())], None);
        assert_eq!(cloud.unsupported, HashSet::from([2]));
        assert!(cloud.matcher.blocks("Spoiler", None));
        assert!(cloud.matcher.blocks("前方剧透", None));
        assert!(cloud.matcher.blocks("广告来了", None));
        assert!(cloud.matcher.blocks("你好", Some(hash)));
        assert!(!cloud.matcher.blocks("本地", None));
        assert!(local.blocks("本地", None));
        assert!(!local.blocks("前方剧透", Some(hash)));
    }

    #[test]
    fn matcher_handles_empty_keywords_case_sensitivity_invalid_regexes_and_different_cloud_sets() {
        let empty = Matcher::local(&[Rule::Keyword(String::new())], None);
        assert!(empty.blocks("", None));
        assert!(empty.blocks("anything", None));

        let cloud_a = CloudRules::compile(BlockRules {
            owner: NonZeroU64::MIN,
            rules: entries(vec![
                BlockRule::Keyword("CloudA".into()),
                BlockRule::Regex("/^alpha[0-9]+/".into()),
                BlockRule::Regex("[invalid".into()),
            ]),
            synced_at: media_core::time::system_now(),
            valid_for: Duration::from_hours(1),
        });
        let cloud_b = CloudRules::compile(BlockRules {
            owner: NonZeroU64::MIN,
            rules: entries(vec![
                BlockRule::Keyword("CloudB".into()),
                BlockRule::Regex("/beta/i".into()),
            ]),
            synced_at: media_core::time::system_now(),
            valid_for: Duration::from_hours(1),
        });
        let local = Matcher::local(
            &[
                Rule::Keyword("CaseKey".into()),
                Rule::Regex("(".into()),
                Rule::Regex("(?i)gamma[0-9]+".into()),
            ],
            Some(&cloud_a),
        );
        assert!(local.blocks_with_cloud(Some(&cloud_a), "CaseKey", None));
        assert!(!local.blocks_with_cloud(Some(&cloud_a), "casekey", None));
        assert!(local.blocks_with_cloud(Some(&cloud_a), "GAMMA42", None));
        assert!(local.blocks_with_cloud(Some(&cloud_a), "has CloudA", None));
        assert!(local.blocks_with_cloud(Some(&cloud_a), "alpha99", None));
        assert!(!local.blocks_with_cloud(Some(&cloud_a), "has CloudB", None));
        assert!(local.blocks_with_cloud(Some(&cloud_b), "has CloudB", None));
        assert!(local.blocks_with_cloud(Some(&cloud_b), "BETA", None));
        assert!(!local.blocks_with_cloud(Some(&cloud_b), "has CloudA", None));
    }

    mod property_tests {
        use super::*;
        use proptest::prelude::*;

        fn arb_regex_body() -> impl Strategy<Value = String> {
            prop_oneof![
                "[a-zA-Z0-9_]{1,8}",
                "[a-z]{1,4}/[a-z]{1,4}",
                Just("^foo[0-9]+$".into()),
                Just("剧透|广告".into()),
                Just("/leading".into()),
                Just("".into()),
            ]
        }

        fn arb_regex_pattern() -> impl Strategy<Value = String> {
            (
                prop_oneof![
                    Just(""),
                    Just("(?i)"),
                    Just("(?m)"),
                    Just("(?s)"),
                    Just("(?im)"),
                    Just("(?is)"),
                    Just("(?ms)"),
                    Just("(?ims)"),
                    Just("(?si)"),
                    Just("/"),
                ],
                arb_regex_body(),
            )
                .prop_map(|(prefix, body)| format!("{prefix}{body}"))
        }

        fn arb_local_rule() -> impl Strategy<Value = Rule> {
            prop_oneof![
                prop_oneof![Just("剧透"), Just("广告"), Just("abc"), Just("123")]
                    .prop_map(|s| Rule::Keyword(s.into())),
                prop_oneof![
                    Just("(?i)spoiler"),
                    Just("^abc"),
                    Just("[0-9]+"),
                    Just("["),
                    Just("/slash"),
                ]
                .prop_map(|s| Rule::Regex(s.into())),
                (1u64..=5).prop_map(|uid| Rule::User(NonZeroU64::new(uid).unwrap())),
            ]
        }

        fn arb_cloud_block_rule() -> impl Strategy<Value = BlockRule> {
            prop_oneof![
                prop_oneof![Just("剧透"), Just("广告"), Just("xyz")]
                    .prop_map(|s| BlockRule::Keyword(s.into())),
                prop_oneof![
                    Just("/spoiler/i"),
                    Just("/^abc/"),
                    Just("[0-9]+"),
                    Just("["),
                    Just("//"),
                    Just("/abc/z"),
                    Just("//slash/"),
                ]
                .prop_map(|s| BlockRule::Regex(s.into())),
                (1u64..=5).prop_map(|uid| {
                    BlockRule::User(UserHash::from_uid(NonZeroU64::new(uid).unwrap()))
                }),
            ]
        }

        proptest! {
            #![proptest_config(ProptestConfig {
                cases: 96,
                failure_persistence: None,
                ..ProptestConfig::default()
            })]

            #[test]
            fn copy_change_regex_round_trips_through_cloud_compile(
                pattern in arb_regex_pattern(),
            ) {
                let rule = Rule::Regex(pattern.clone());
                if let Some(RuleChange::AddRegex(encoded)) = CloudRules::copy_change(&rule)
                    && Regex::new(&pattern).is_ok()
                {
                    let cloud = CloudRules::compile(BlockRules {
                        owner: NonZeroU64::MIN,
                        rules: entries(vec![BlockRule::Regex(encoded)]),
                        synced_at: media_core::time::system_now(),
                        valid_for: Duration::from_secs(3600),
                    });
                    prop_assert!(cloud.unsupported.is_empty());
                    prop_assert_eq!(cloud.local_rule(0), Some(Rule::Regex(pattern.clone())));
                    prop_assert!(cloud.contains(&Rule::Regex(pattern)));
                }
            }

            #[test]
            fn local_deduplication_against_cloud_preserves_blocking_semantics(
                local_rules in prop::collection::vec(arb_local_rule(), 0..=8),
                cloud_rules in prop::collection::vec(arb_cloud_block_rule(), 0..=8),
                samples in prop::collection::vec(
                    (
                        prop_oneof![
                            Just("正常内容".into()),
                            Just("前方剧透".into()),
                            Just("Spoiler".into()),
                            Just("abc123".into()),
                            Just("/slash".into()),
                            "[a-zA-Z0-9剧透/]{0,12}",
                        ],
                        prop::option::of(
                            (1u64..=6)
                                .prop_map(|uid| UserHash::from_uid(NonZeroU64::new(uid).unwrap())),
                        ),
                    ),
                    1..=12,
                ),
            ) {
                let cloud = CloudRules::compile(BlockRules {
                    owner: NonZeroU64::MIN,
                    rules: entries(cloud_rules),
                    synced_at: media_core::time::system_now(),
                    valid_for: Duration::from_secs(3600),
                });
                let dedup = Matcher::local(&local_rules, Some(&cloud));
                let plain = Matcher::local(&local_rules, None);
                for (text, user) in samples {
                    prop_assert_eq!(
                        dedup.blocks_with_cloud(Some(&cloud), &text, user),
                        plain.blocks(&text, user) || cloud.matcher.blocks(&text, user),
                    );
                }
            }
        }
    }
}
