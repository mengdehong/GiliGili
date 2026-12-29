use std::{
    collections::{HashMap, HashSet},
    num::NonZeroU64,
    time::Duration,
};

use app_core::danmaku::{Danmaku, Mode, UserHash};
use regex::{RegexSet, RegexSetBuilder};

use crate::{
    cloud::KeywordMatcher,
    preferences::{BlockType, Prefs, Rule},
};

pub const MERGE_WINDOW: Duration = Duration::from_secs(5);

#[derive(Debug, PartialEq, Eq)]
pub enum RuleError {
    TooMany,
    TooLong,
    Blank,
    InvalidPattern,
}

/// Compile once, outside any UI/layout callback. Literal keywords retain the
/// desktop substring semantics. User hashes are never exported to the host.
#[derive(Default)]
pub struct Filter {
    keywords: KeywordMatcher,
    patterns: Option<RegexSet>,
    users: HashSet<UserHash>,
}

pub struct Group<'a> {
    pub row: &'a Danmaku,
    pub own: bool,
    pub count: usize,
}

impl Filter {
    pub const MAX_RULES: usize = 100;
    pub const MAX_LENGTH: usize = 128;

    pub fn compile(rules: &[Rule]) -> Result<Self, RuleError> {
        if rules.len() > Self::MAX_RULES {
            return Err(RuleError::TooMany);
        }
        let mut filter = Self::default();
        let mut keywords = Vec::new();
        let mut patterns = Vec::new();
        for rule in rules {
            if let Rule::Keyword(s) | Rule::Regex(s) = rule {
                if s.trim().is_empty() {
                    return Err(RuleError::Blank);
                }
                if s.chars().count() > Self::MAX_LENGTH {
                    return Err(RuleError::TooLong);
                }
            }
            match rule {
                Rule::Keyword(text) => keywords.push(text.as_str()),
                Rule::Regex(pattern) => patterns.push(pattern),
                Rule::User(uid) => {
                    filter.users.insert(UserHash::from_uid(*uid));
                }
            }
        }
        filter.keywords = KeywordMatcher::new(keywords);
        if !patterns.is_empty() {
            filter.patterns = Some(
                RegexSetBuilder::new(patterns)
                    .size_limit(2 * 1024 * 1024)
                    .dfa_size_limit(512 * 1024)
                    .nest_limit(64)
                    .build()
                    .map_err(|_| RuleError::InvalidPattern)?,
            );
        }
        Ok(filter)
    }

    pub fn blocks(&self, text: &str, user: Option<UserHash>) -> bool {
        (!self.users.is_empty() && user.is_some_and(|user| self.users.contains(&user)))
            || self.keywords.is_match(text)
            || self.patterns.as_ref().is_some_and(|patterns| patterns.is_match(text))
    }

    pub fn select_with_cloud<'a>(
        &self,
        rows: impl IntoIterator<Item = &'a Danmaku>,
        prefs: &Prefs,
        uid: Option<UserHash>,
        cloud: Option<&crate::cloud::CloudRules>,
    ) -> Vec<Group<'a>> {
        if !prefs.enabled || prefs.opacity == 0 {
            return Vec::new();
        }
        group_rows(
            rows,
            uid,
            prefs.merge,
            |row| {
                allows_style(row, prefs.cloud_level, |kind| prefs.blocked.contains(&kind))
                    && !self.blocks(row.display_text(), row.user_hash)
                    && !cloud
                        .is_some_and(|rules| rules.matcher.blocks(row.display_text(), row.user_hash))
            },
            |row, own| Group { row, own, count: 1 },
            |group, _, _| group.count += 1,
        )
    }
}

/// Include temporary overrides through the caller's lookup without cloning preferences.
pub fn allows_style(row: &Danmaku, cloud_level: u16, blocked: impl Fn(BlockType) -> bool) -> bool {
    let kind = match row.mode {
        Mode::Scroll | Mode::Reverse => BlockType::Scroll,
        Mode::Top => BlockType::Top,
        Mode::Bottom => BlockType::Bottom,
        Mode::Advanced => BlockType::Advanced,
        Mode::Other(_) => return false,
    };
    !(blocked(kind)
        || ((row.colorful || row.color != 0xffffff) && blocked(BlockType::Colored))
        || (cloud_level > 0 && row.weight < i32::from(cloud_level)))
}

/// Deduplicate before filtering. The first occurrence anchors the merge window.
/// Renderers can retain delayed occurrences or only a count, in a single pass.
pub fn group_rows<'a, T>(
    rows: impl IntoIterator<Item = &'a Danmaku>,
    uid: Option<UserHash>,
    merge: bool,
    allows: impl Fn(&Danmaku) -> bool,
    create: impl Fn(&'a Danmaku, bool) -> T,
    repeat: impl Fn(&mut T, NonZeroU64, Duration),
) -> Vec<T> {
    let mut rows: Vec<_> = rows.into_iter().collect();
    if !rows.is_sorted_by_key(|row| (row.position, row.id)) {
        rows.sort_by_key(|row| (row.position, row.id));
    }
    let mut seen = HashSet::with_capacity(rows.len());
    let mut latest = HashMap::<_, (Duration, usize)>::new();
    let mut cues = Vec::new();
    for row in rows {
        if !seen.insert(row.id) || !allows(row) {
            continue;
        }
        let own = uid.is_some() && uid == row.user_hash;
        if merge && !own && row.advanced.is_none() {
            let key = (row.text.as_str(), row.picture.as_deref());
            if let Some(&(start, index)) = latest.get(&key)
                && row.position - start <= MERGE_WINDOW
            {
                repeat(&mut cues[index], row.id, row.position - start);
                continue;
            }
            latest.insert(key, (row.position, cues.len()));
        }
        cues.push(create(row, own));
    }
    cues
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(id: u64, ms: u64, text: &str) -> Danmaku {
        Danmaku {
            id: NonZeroU64::new(id).unwrap(),
            position: Duration::from_millis(ms),
            mode: Mode::Scroll,
            font_size: None,
            color: 0xffffff,
            colorful: false,
            likes: 0,
            user_hash: None,
            text: text.into(),
            advanced: None,
            picture: None,
            weight: 0,
        }
    }

    #[test]
    fn filtering_precedes_grouping_while_identity_deduplication_precedes_both() {
        let mut prefs = Prefs { merge: true, cloud_level: 1, ..Prefs::default() };
        let mut blocked = line(1, 1, "abracadabra");
        let mut reverse = line(2, 2, "ok");
        let mut colored = line(3, 3, "ok");
        let mut black = line(4, 4, "ok");
        let mut one = line(5, 5, "ok");
        for row in [&mut blocked, &mut reverse, &mut colored, &mut black, &mut one] {
            row.weight = 1;
        }
        reverse.mode = Mode::Reverse;
        colored.colorful = true;
        black.color = 0x303030;
        one.mode = Mode::Top;
        prefs.blocked.extend([BlockType::Scroll, BlockType::Colored]);
        let duplicate = Danmaku { id: blocked.id, ..one.clone() };
        let too_low = Danmaku { mode: Mode::Bottom, ..line(6, 6, "low") };
        let rows = [blocked, duplicate, reverse, colored, black, one, too_low];
        let filter = Filter::compile(&[Rule::Keyword("cad".into())]).unwrap();
        let cues = filter.select_with_cloud(&rows, &prefs, None, None);
        assert_eq!(cues.len(), 1);
        assert_eq!(cues[0].row.id.get(), 5);
        assert_eq!(cues[0].count, 1);
    }

    #[test]
    fn five_seconds_is_inclusive_and_does_not_slide_or_absorb_the_current_user() {
        let mut own = line(9, 2, "hi");
        own.user_hash = Some(UserHash::new(42));
        let rows = [
            line(5, 5002, "hi"),
            line(4, 5001, "hi"),
            line(2, 2001, "hi"),
            line(1, 1, "hi"),
            own,
        ];
        let prefs = Prefs { merge: true, ..Prefs::default() };
        let cues = Filter::default().select_with_cloud(&rows, &prefs, Some(UserHash::new(42)), None);
        assert_eq!(
            cues.iter()
                .map(|g| (g.row.id.get(), g.count, g.own))
                .collect::<Vec<_>>(),
            [(1, 3, false), (9, 1, true), (5, 1, false)]
        );
        assert_eq!(
            Filter::default()
                .select_with_cloud(&rows, &Prefs::default(), None, None)
                .len(),
            5
        );
    }

    #[test]
    fn local_rules_are_literal_unless_explicitly_regular_expressions() {
        let uid = NonZeroU64::new(9).unwrap();
        let filter = Filter::compile(&[
            Rule::Keyword("a.*b".into()),
            Rule::Regex("(?i)^x[0-9]+".into()),
            Rule::User(uid),
        ])
        .unwrap();
        assert!(filter.blocks("literal a.*b", None));
        assert!(filter.blocks("X321", None));
        assert!(filter.blocks("", Some(UserHash::from_uid(uid))));
        assert!(!filter.blocks("a-b", None));
        assert!(Filter::compile(&[Rule::Regex("(".into())]).is_err());
        assert!(Filter::compile(&[Rule::Regex("[a-z]{999999}".into())]).is_err());
        assert!(Filter::compile(&[Rule::Keyword(" ".into())]).is_err());
        assert!(Filter::compile(&[Rule::Keyword("好".repeat(129))]).is_err());
        assert!(Filter::compile(&vec![Rule::Keyword("a".into()); 101]).is_err());
    }

    #[test]
    fn select_with_cloud_matches_literal_metacharacters_unicode_and_cloud_rules() {
        use app_core::danmaku::{AccountRule, BlockRule, BlockRules};
        use std::time::SystemTime;

        let filter = Filter::compile(&[
            Rule::Keyword("[vip]+".into()),
            Rule::Keyword("剧透".into()),
            Rule::Regex("^ads_[0-9]+".into()),
        ])
        .unwrap();
        let cloud = crate::cloud::CloudRules::compile(BlockRules {
            owner: NonZeroU64::MIN,
            rules: vec![
                AccountRule {
                    id: None, value: BlockRule::Keyword("引战".into())
                },
                AccountRule {
                    id: None,
                    value: BlockRule::Regex("/spam/i".into()),
                },
            ],
            synced_at: SystemTime::now(),
            valid_for: Duration::from_hours(1),
        });
        let rows = [
            line(1, 10, "contains [vip]+ literal"),
            line(2, 20, "vvvip should pass"),
            line(3, 30, "前方剧透"),
            line(4, 40, "ads_123"),
            line(5, 50, "不要引战"),
            line(6, 60, "SPAM message"),
            line(7, 70, "正常弹幕"),
        ];
        let kept: Vec<_> = filter
            .select_with_cloud(&rows, &Prefs::default(), None, Some(&cloud))
            .into_iter()
            .map(|group| group.row.id.get())
            .collect();
        assert_eq!(kept, [2, 7]);
    }

    #[test]
    fn compile_accepts_exact_limits_and_rejects_one_over() {
        assert!(Filter::compile(&vec![Rule::Keyword("a".into()); Filter::MAX_RULES]).is_ok());
        assert_eq!(
            Filter::compile(&vec![Rule::Keyword("a".into()); Filter::MAX_RULES + 1]).err(),
            Some(RuleError::TooMany)
        );
        assert!(Filter::compile(&[Rule::Keyword("好".repeat(Filter::MAX_LENGTH))]).is_ok());
        assert_eq!(
            Filter::compile(&[Rule::Keyword("好".repeat(Filter::MAX_LENGTH + 1))]).err(),
            Some(RuleError::TooLong)
        );
        assert!(Filter::compile(&[Rule::Regex("a".repeat(Filter::MAX_LENGTH))]).is_ok());
        assert_eq!(
            Filter::compile(&[Rule::Regex("a".repeat(Filter::MAX_LENGTH + 1))]).err(),
            Some(RuleError::TooLong)
        );
    }

    #[test]
    fn disabled_or_zero_opacity_returns_empty_independently() {
        let rows = [line(1, 100, "visible")];
        let filter = Filter::default();
        assert_eq!(filter.select_with_cloud(&rows, &Prefs::default(), None, None).len(), 1);
        assert!(
            filter
                .select_with_cloud(
                    &rows,
                    &Prefs { enabled: false, opacity: 100, ..Prefs::default() },
                    None,
                    None,
                )
                .is_empty()
        );
        assert!(
            filter
                .select_with_cloud(
                    &rows,
                    &Prefs { enabled: true, opacity: 0, ..Prefs::default() },
                    None,
                    None,
                )
                .is_empty()
        );
    }

    #[test]
    fn colored_block_and_zero_cloud_level_enforce_independently() {
        let mut white = line(1, 10, "ok");
        white.mode = Mode::Top;
        let mut colorful = white.clone();
        colorful.colorful = true;
        let mut tinted = white.clone();
        tinted.color = 0x303030;
        let mut both = tinted.clone();
        both.colorful = true;

        let block_colored = |kind| kind == BlockType::Colored;
        assert!(allows_style(&white, 0, block_colored));
        assert!(!allows_style(&colorful, 0, block_colored));
        assert!(!allows_style(&tinted, 0, block_colored));
        assert!(!allows_style(&both, 0, block_colored));

        for weight in [-10, -1, 0, 5] {
            let mut row = white.clone();
            row.weight = weight;
            assert!(allows_style(&row, 0, |_| false));
        }
        let mut zero_weight = white.clone();
        zero_weight.weight = 0;
        assert!(!allows_style(&zero_weight, 1, |_| false));
        zero_weight.weight = 1;
        assert!(allows_style(&zero_weight, 1, |_| false));
    }

    #[test]
    fn group_rows_reports_exact_elapsed_delay_from_anchor() {
        let rows = [
            line(1, 10_000, "same"),
            line(2, 13_500, "same"),
            line(3, 15_000, "same"),
            line(4, 15_001, "same"),
        ];
        let groups = group_rows(
            &rows,
            None,
            true,
            |_| true,
            |row, _| (row.id.get(), Vec::new()),
            |anchor, repeated, delay| anchor.1.push((repeated.get(), delay)),
        );
        assert_eq!(
            groups,
            [
                (1, vec![(2, Duration::from_millis(3_500)), (3, Duration::from_millis(5_000)),],),
                (4, vec![]),
            ]
        );
    }

    mod property_tests {
        use super::*;
        use crate::cloud::CloudRules;
        use app_core::danmaku::{
            AccountRule, Advanced, BlockRule, BlockRules, Coordinate, Layer, Trajectory,
        };
        use proptest::prelude::*;
        use std::{collections::BTreeSet, sync::Arc, time::SystemTime};

        fn arb_mode() -> impl Strategy<Value = Mode> {
            prop_oneof![
                Just(Mode::Scroll),
                Just(Mode::Reverse),
                Just(Mode::Top),
                Just(Mode::Bottom),
                Just(Mode::Advanced),
                Just(Mode::Other(99)),
            ]
        }

        fn arb_block_type() -> impl Strategy<Value = BlockType> {
            prop_oneof![
                Just(BlockType::Scroll),
                Just(BlockType::Top),
                Just(BlockType::Bottom),
                Just(BlockType::Colored),
                Just(BlockType::Advanced),
            ]
        }

        fn arb_text() -> impl Strategy<Value = String> {
            prop_oneof![
                Just("hi".into()),
                Just("剧透".into()),
                Just("spoiler".into()),
                Just("abc".into()),
                Just("123".into()),
                Just("🎉".into()),
                "[a-zA-Z0-9剧透🎉]{0,8}",
            ]
        }

        fn arb_user_hash() -> impl Strategy<Value = Option<UserHash>> {
            prop_oneof![
                Just(None),
                (1u64..=5).prop_map(|uid| Some(UserHash::from_uid(NonZeroU64::new(uid).unwrap()))),
            ]
        }

        fn make_advanced(text: String) -> Arc<Advanced> {
            Arc::new(Advanced {
                layer: Layer { segment: 1, order: 0 },
                text,
                family: None,
                trajectory: Trajectory::Line {
                    from: [Coordinate::Relative(0.0), Coordinate::Relative(0.0)],
                    to: [Coordinate::Relative(1.0), Coordinate::Relative(1.0)],
                },
                alpha: (1.0, 1.0),
                duration: 2.0,
                travel: 1.0,
                delay: 0.0,
                ease_in: false,
                outline: true,
                rotation: 0.0,
                horizontal_scale: 1.0,
            })
        }

        fn arb_rows() -> impl Strategy<Value = Vec<Danmaku>> {
            prop::collection::vec(
                (
                    0u64..=20_000,
                    arb_mode(),
                    prop_oneof![Just(0xffffffu32), Just(0x303030u32), Just(0xff0000u32)],
                    any::<bool>(),
                    -5i32..=12,
                    arb_user_hash(),
                    arb_text(),
                    any::<bool>(),
                ),
                0..=24,
            )
            .prop_map(|items| {
                items
                    .into_iter()
                    .enumerate()
                    .map(|(i, (ms, mode, color, colorful, weight, user_hash, text, adv))| {
                        let advanced = adv.then(|| make_advanced(text.clone()));
                        Danmaku {
                            id: NonZeroU64::new((i + 1) as u64).unwrap(),
                            position: Duration::from_millis(ms),
                            mode,
                            font_size: None,
                            color,
                            colorful,
                            likes: 0,
                            user_hash,
                            text,
                            advanced,
                            picture: None,
                            weight,
                        }
                    })
                    .collect()
            })
        }

        fn arb_valid_rule() -> impl Strategy<Value = Rule> {
            prop_oneof![
                prop_oneof![Just("hi"), Just("剧透"), Just("a"), Just("123")]
                    .prop_map(|s| Rule::Keyword(s.into())),
                prop_oneof![Just("(?i)spoiler"), Just("^[0-9]+$"), Just("ab")]
                    .prop_map(|s| Rule::Regex(s.into())),
                (1u64..=5).prop_map(|uid| Rule::User(NonZeroU64::new(uid).unwrap())),
            ]
        }

        fn arb_prefs() -> impl Strategy<Value = Prefs> {
            (
                any::<bool>(),
                any::<bool>(),
                prop_oneof![Just(0u16), Just(1u16), Just(50u16), Just(100u16)],
                prop::collection::btree_set(arb_block_type(), 0..=5),
                0u16..=11,
            )
                .prop_map(|(enabled, merge, opacity, blocked, cloud_level)| Prefs {
                    enabled,
                    merge,
                    opacity,
                    blocked,
                    cloud_level,
                    ..Prefs::default()
                })
        }

        fn arb_cloud_rules() -> impl Strategy<Value = Option<Vec<BlockRule>>> {
            prop::option::of(prop::collection::vec(
                prop_oneof![
                    prop_oneof![Just("剧透"), Just("abc")].prop_map(|s| BlockRule::Keyword(s.into())),
                    prop_oneof![Just("/spoiler/i"), Just("/^123/")]
                        .prop_map(|s| BlockRule::Regex(s.into())),
                    (1u64..=5).prop_map(|uid| {
                        BlockRule::User(UserHash::from_uid(NonZeroU64::new(uid).unwrap()))
                    }),
                ],
                0..=4,
            ))
        }

        fn compile_cloud(rules: Option<Vec<BlockRule>>) -> Option<Arc<CloudRules>> {
            rules.map(|rules| {
                CloudRules::compile(BlockRules {
                    owner: NonZeroU64::MIN,
                    rules: rules.into_iter().map(|value| AccountRule { id: None, value }).collect(),
                    synced_at: SystemTime::now(),
                    valid_for: Duration::from_secs(3600),
                })
            })
        }

        fn arb_any_rule() -> impl Strategy<Value = Rule> {
            prop_oneof![
                prop_oneof![
                    Just("".into()),
                    Just("   \t\n ".into()),
                    Just("ok".into()),
                    Just("好".repeat(Filter::MAX_LENGTH)),
                    Just("好".repeat(Filter::MAX_LENGTH + 1)),
                    "\\PC{0,135}",
                ]
                .prop_map(Rule::Keyword),
                prop_oneof![
                    Just("".into()),
                    Just("  ".into()),
                    Just("(".into()),
                    Just("[".into()),
                    Just("(?".into()),
                    Just("a+".into()),
                    Just("a".repeat(Filter::MAX_LENGTH)),
                    Just("a".repeat(Filter::MAX_LENGTH + 1)),
                ]
                .prop_map(Rule::Regex),
                (1u64..=100).prop_map(|uid| Rule::User(NonZeroU64::new(uid).unwrap())),
            ]
        }

        proptest! {
            #![proptest_config(ProptestConfig {
                cases: 96,
                failure_persistence: None,
                ..ProptestConfig::default()
            })]

            #[test]
            fn select_with_cloud_is_permutation_invariant_idempotent_and_enforces_filters(
                rows in arb_rows(),
                seed in any::<u64>(),
                prefs in arb_prefs(),
                uid in arb_user_hash(),
                rules in prop::collection::vec(arb_valid_rule(), 0..=4),
                cloud_rules in arb_cloud_rules(),
            ) {
                let cloud = compile_cloud(cloud_rules);
                let filter = Filter::compile(&rules).unwrap();
                let mut permuted = rows.clone();
                let mut state = seed | 1;
                for i in (1..permuted.len()).rev() {
                    state ^= state << 13;
                    state ^= state >> 7;
                    state ^= state << 17;
                    let j = (state as usize) % (i + 1);
                    permuted.swap(i, j);
                }

                let first = filter.select_with_cloud(&rows, &prefs, uid, cloud.as_deref());
                let from_permuted = filter.select_with_cloud(&permuted, &prefs, uid, cloud.as_deref());
                let summary = |groups: &[Group<'_>]| -> Vec<(NonZeroU64, bool, usize)> {
                    groups.iter().map(|g| (g.row.id, g.own, g.count)).collect()
                };
                prop_assert_eq!(summary(&first), summary(&from_permuted));

                if !prefs.enabled || prefs.opacity == 0 {
                    prop_assert!(first.is_empty());
                }

                let mut seen_ids = HashSet::new();
                for pair in first.windows(2) {
                    prop_assert!(
                        (pair[0].row.position, pair[0].row.id) < (pair[1].row.position, pair[1].row.id)
                    );
                }
                for group in &first {
                    prop_assert!(seen_ids.insert(group.row.id));
                    let style_allowed = allows_style(group.row, prefs.cloud_level, |kind| {
                        prefs.blocked.contains(&kind)
                    });
                    prop_assert!(style_allowed);
                    prop_assert!(!filter.blocks(group.row.display_text(), group.row.user_hash));
                    let cloud_blocked = cloud.as_deref().is_some_and(|c| {
                        c.matcher.blocks(group.row.display_text(), group.row.user_hash)
                    });
                    prop_assert!(!cloud_blocked);
                    prop_assert_eq!(group.own, uid.is_some() && uid == group.row.user_hash);
                }

                let second = filter.select_with_cloud(
                    first.iter().map(|g| g.row),
                    &prefs,
                    uid,
                    cloud.as_deref(),
                );
                let first_ids: Vec<_> = first.iter().map(|g| (g.row.id, g.own)).collect();
                let second_ids: Vec<_> = second.iter().map(|g| (g.row.id, g.own)).collect();
                prop_assert_eq!(second_ids, first_ids);
                prop_assert!(second.iter().all(|g| g.count == 1));
            }

            #[test]
            fn merge_conserves_counts_and_reports_valid_delays(
                rows in arb_rows(),
                prefs in arb_prefs(),
                uid in arb_user_hash(),
                rules in prop::collection::vec(arb_valid_rule(), 0..=3),
                cloud_rules in arb_cloud_rules(),
            ) {
                let cloud = compile_cloud(cloud_rules);
                let filter = Filter::compile(&rules).unwrap();
                let unmerged_prefs = Prefs { merge: false, ..prefs.clone() };
                let merged_prefs = Prefs { merge: true, ..prefs };
                let unmerged = filter.select_with_cloud(&rows, &unmerged_prefs, uid, cloud.as_deref());
                let merged = filter.select_with_cloud(&rows, &merged_prefs, uid, cloud.as_deref());

                prop_assert_eq!(merged.iter().map(|g| g.count).sum::<usize>(), unmerged.len());
                for group in &merged {
                    if group.count > 1 {
                        prop_assert!(!group.own);
                        prop_assert!(group.row.advanced.is_none());
                    }
                }

                let positions: HashMap<_, _> = rows.iter().map(|r| (r.id, r.position)).collect();
                let grouped = group_rows(
                    &rows,
                    uid,
                    true,
                    |row| allows_style(row, unmerged_prefs.cloud_level, |k| unmerged_prefs.blocked.contains(&k)),
                    |row, _| (row.position, Vec::new()),
                    |anchor, id, delay| anchor.1.push((id, delay)),
                );
                for (anchor_pos, repeats) in grouped {
                    for (id, delay) in repeats {
                        prop_assert_eq!(delay, positions[&id] - anchor_pos);
                        prop_assert!(delay <= MERGE_WINDOW);
                    }
                }
            }

            #[test]
            fn tightening_rules_blocks_or_cloud_level_is_monotone(
                rows in arb_rows(),
                prefs in arb_prefs(),
                uid in arb_user_hash(),
                base_rules in prop::collection::vec(arb_valid_rule(), 0..=3),
                extra_rule in arb_valid_rule(),
                extra_block in arb_block_type(),
                extra_cloud in 0u16..=11,
                cloud_rules in arb_cloud_rules(),
            ) {
                let cloud = compile_cloud(cloud_rules);
                let prefs = Prefs { merge: false, ..prefs };
                let base_filter = Filter::compile(&base_rules).unwrap();
                let mut stricter_rules = base_rules;
                stricter_rules.push(extra_rule);
                let stricter_filter = Filter::compile(&stricter_rules).unwrap();

                let ids = |filter: &Filter, p: &Prefs| -> BTreeSet<NonZeroU64> {
                    filter
                        .select_with_cloud(&rows, p, uid, cloud.as_deref())
                        .into_iter()
                        .map(|g| g.row.id)
                        .collect()
                };

                let base_ids = ids(&base_filter, &prefs);
                prop_assert!(ids(&stricter_filter, &prefs).is_subset(&base_ids));

                let mut blocked_prefs = prefs.clone();
                blocked_prefs.blocked.insert(extra_block);
                prop_assert!(ids(&base_filter, &blocked_prefs).is_subset(&base_ids));

                let mut cloud_prefs = prefs;
                cloud_prefs.cloud_level = cloud_prefs.cloud_level.max(extra_cloud);
                prop_assert!(ids(&base_filter, &cloud_prefs).is_subset(&base_ids));
            }

            #[test]
            fn compile_enforces_limits_and_never_panics(
                rules in prop::collection::vec(arb_any_rule(), 0..=105),
            ) {
                let result = Filter::compile(&rules);
                if rules.len() > Filter::MAX_RULES {
                    prop_assert_eq!(result.err(), Some(RuleError::TooMany));
                    return Ok(());
                }
                for rule in &rules {
                    if let Rule::Keyword(s) | Rule::Regex(s) = rule {
                        if s.trim().is_empty() {
                            prop_assert_eq!(result.err(), Some(RuleError::Blank));
                            return Ok(());
                        }
                        if s.chars().count() > Filter::MAX_LENGTH {
                            prop_assert_eq!(result.err(), Some(RuleError::TooLong));
                            return Ok(());
                        }
                    }
                }
                if let Err(err) = result {
                    prop_assert_eq!(err, RuleError::InvalidPattern);
                }
            }
        }
    }
}
