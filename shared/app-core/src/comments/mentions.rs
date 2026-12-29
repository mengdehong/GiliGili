use std::{
    collections::{BTreeMap, HashSet},
    num::NonZeroU64,
    ops::Range,
};

pub fn mention_ranges<'a>(
    message: &'a str,
    mentions: &'a BTreeMap<String, NonZeroU64>,
) -> impl Iterator<Item = (Range<usize>, NonZeroU64)> + 'a {
    let mut end = 0;
    message.match_indices('@').filter_map(move |(start, _)| {
        if start < end
            || (start != end
                && message[..start].ends_with(|c: char| {
                    c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '/' | '-')
                }))
        {
            return None;
        }
        let tail = &message[start + 1..];
        let (name, uid) = mentions
            .iter()
            .filter(|(name, _)| {
                !name.is_empty()
                    && tail.strip_prefix(name.as_str()).is_some_and(|rest| {
                        !rest.starts_with(|ch: char| ch.is_alphanumeric() || matches!(ch, '_' | '-'))
                    })
            })
            .max_by_key(|(name, _)| name.len())?;
        end = start + 1 + name.len();
        Some((start..end, *uid))
    })
}

pub fn reaches_mention_limit(mentions: &BTreeMap<String, NonZeroU64>, limit: u16) -> bool {
    let limit = usize::from(limit);
    if limit == 0 || mentions.len() < limit {
        return false;
    }
    let mut users = HashSet::new();
    mentions.values().any(|uid| users.insert(uid) && users.len() >= limit)
}

pub fn only_mentions(message: &str, mentions: &BTreeMap<String, NonZeroU64>) -> bool {
    let mut cursor = 0;
    let mut found = false;
    for (range, _) in mention_ranges(message, mentions) {
        let gap = &message[cursor..range.start];
        if cursor == 0
            && gap.trim() == "回复"
            && let Some(body) = message[range.end..].trim_start().strip_prefix([':', '：'])
        {
            cursor = message.len() - body.len();
            continue;
        }
        if !gap.trim_start().chars().all(|ch| ch == '@') {
            return false;
        }
        found = true;
        cursor = range.end;
    }
    found && message[cursor..].trim().is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aliases_for_one_account_count_as_one_person() {
        let mut names =
            BTreeMap::from([("旧昵称".into(), NonZeroU64::MIN), ("新昵称".into(), NonZeroU64::MIN)]);
        assert!(!reaches_mention_limit(&names, 0));
        assert!(reaches_mention_limit(&names, 1));
        assert!(!reaches_mention_limit(&names, 2));
        names.insert("另一位用户".into(), NonZeroU64::new(2).unwrap());
        assert!(reaches_mention_limit(&names, 2));
    }

    #[test]
    fn repeated_mentions_keep_extra_at_signs_out_of_click_targets() {
        let text = "@sl星宫六喰 @sl星宫六喰 @@@@@@@@sl星宫六喰";
        let uid = NonZeroU64::new(570041658).unwrap();
        let names = BTreeMap::from([("sl星宫六喰".into(), uid)]);
        let hits = mention_ranges(text, &names)
            .map(|(range, id)| (&text[range], id))
            .collect::<Vec<_>>();
        assert_eq!(hits, [("@sl星宫六喰", uid); 3]);
        assert!(only_mentions(text, &names));
        assert!(!only_mentions("@@@", &names));
        assert!(!only_mentions("@sl星宫六喰 @@@", &names));
        assert!(!only_mentions("@@@sl星宫六喰 你好", &names));
    }

    #[test]
    fn names_are_matched_at_boundaries_and_longest_first() {
        let names = BTreeMap::from([
            ("小明".into(), NonZeroU64::MIN),
            ("小明 同学".into(), NonZeroU64::MIN),
            ("Alice".into(), NonZeroU64::MIN),
        ]);
        let text = "回复@小明 同学：@Alice@小明，test@Alice @Alice2 https://example.org/@Alice";
        let hits = mention_ranges(text, &names)
            .map(|(range, _)| &text[range])
            .collect::<Vec<_>>();
        assert_eq!(hits, ["@小明 同学", "@Alice", "@小明"]);
    }

    #[test]
    fn mentions_require_actual_names_and_a_nonempty_body() {
        let uid = NonZeroU64::new(1).unwrap();
        let mentions =
            BTreeMap::from([("小明".into(), uid), ("小明 同学".into(), uid), ("Alice".into(), uid)]);
        assert!(only_mentions(" @小明 同学 @Alice\n", &mentions));
        assert!(only_mentions("回复 @小明 同学： @Alice@小明", &mentions));
        assert!(!only_mentions("回复 @小明:", &mentions));
        assert!(!only_mentions("@小明 后续文字", &mentions));
        assert!(!only_mentions("@Alice@example.com", &mentions));
        assert!(!only_mentions("@Alice2", &mentions));
        assert!(!only_mentions("@普通文本", &mentions));
    }

    mod property_tests {
        use super::*;
        use proptest::prelude::*;

        fn mention_map_strategy() -> impl Strategy<Value = BTreeMap<String, NonZeroU64>> {
            let name = prop_oneof![
                Just(String::new()),
                Just("a".to_owned()),
                Just("ab".to_owned()),
                Just("Alice".to_owned()),
                Just("Alice Bob".to_owned()),
                Just("小明".to_owned()),
                Just("小明 同学".to_owned()),
                Just("星宫六喰".to_owned()),
                "[a-zA-Z0-9\u{4e00}-\u{9fff} _-]{0,12}",
            ];
            prop::collection::btree_map(
                name,
                (1u64..=8).prop_map(|id| NonZeroU64::new(id).unwrap()),
                0..=8,
            )
        }

        fn message_with_mentions_strategy(names: Vec<String>) -> BoxedStrategy<String> {
            let base = prop_oneof![
                Just("@".to_owned()),
                Just("@@".to_owned()),
                Just(" ".to_owned()),
                Just("回复 ".to_owned()),
                Just("：".to_owned()),
                Just(":".to_owned()),
                Just("a".to_owned()),
                Just("_".to_owned()),
                Just("-".to_owned()),
                Just(".".to_owned()),
                Just("/".to_owned()),
                Just("，".to_owned()),
                Just("🎉".to_owned()),
                "[a-zA-Z0-9@\u{4e00}-\u{9fff} :：_-]{0,8}",
            ];
            let token = if names.is_empty() {
                base.boxed()
            } else {
                prop_oneof![base, prop::sample::select(names).prop_map(|n| format!("@{n}")),].boxed()
            };
            prop::collection::vec(token, 0..=16)
                .prop_map(|parts| parts.concat())
                .boxed()
        }

        proptest! {
            #![proptest_config(ProptestConfig {
                cases: 128,
                failure_persistence: None,
                ..ProptestConfig::default()
            })]

            #[test]
            fn mention_ranges_returns_valid_non_overlapping_longest_utf8_matches(
                (mentions, message) in mention_map_strategy().prop_flat_map(|map| {
                    let keys: Vec<_> = map.keys().cloned().collect();
                    (Just(map), message_with_mentions_strategy(keys))
                }),
            ) {
                let ranges: Vec<_> = mention_ranges(&message, &mentions).collect();
                let mut prev_end = 0usize;
                for (range, uid) in &ranges {
                    prop_assert!(range.start < range.end);
                    prop_assert!(range.end <= message.len());
                    prop_assert!(message.is_char_boundary(range.start));
                    prop_assert!(message.is_char_boundary(range.end));
                    prop_assert!(prev_end <= range.start);
                    prev_end = range.end;

                    let slice = &message[range.clone()];
                    prop_assert!(slice.starts_with('@'));
                    let matched_name = &slice[1..];
                    prop_assert!(!matched_name.is_empty());
                    prop_assert_eq!(mentions.get(matched_name), Some(uid));

                    let rest = &message[range.end..];
                    prop_assert!(
                        !rest.starts_with(|ch: char| ch.is_alphanumeric() || matches!(ch, '_' | '-'))
                    );

                    let tail = &message[range.start + 1..];
                    for candidate in mentions.keys() {
                        if candidate.len() > matched_name.len()
                            && let Some(after) = tail.strip_prefix(candidate.as_str())
                        {
                            prop_assert!(
                                after.starts_with(|ch: char| ch.is_alphanumeric() || matches!(ch, '_' | '-'))
                            );
                        }
                    }
                }

                if only_mentions(&message, &mentions) {
                    prop_assert!(!ranges.is_empty());
                }
            }

            #[test]
            fn reaches_mention_limit_counts_unique_users(
                mentions in mention_map_strategy(),
                limit in 0u16..=10,
            ) {
                let unique: HashSet<_> = mentions.values().copied().collect();
                prop_assert_eq!(
                    reaches_mention_limit(&mentions, limit),
                    limit > 0 && unique.len() >= usize::from(limit)
                );
            }
        }
    }
}
