use std::{
    collections::{HashMap, HashSet},
    num::NonZeroU64,
    time::Duration,
};

use app_core::danmaku::{Danmaku, Mode, UserHash};
use regex::{RegexSet, RegexSetBuilder};

use crate::preferences::{BlockType, Prefs, Rule};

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
    keywords: Vec<String>,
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
                Rule::Keyword(text) => filter.keywords.push(text.clone()),
                Rule::Regex(pattern) => patterns.push(pattern),
                Rule::User(uid) => {
                    filter.users.insert(UserHash::from_uid(*uid));
                }
            }
        }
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
        user.is_some_and(|user| self.users.contains(&user))
            || self.keywords.iter().any(|word| text.contains(word))
            || self.patterns.as_ref().is_some_and(|patterns| patterns.is_match(text))
    }

    pub fn select<'a>(
        &self,
        rows: impl IntoIterator<Item = &'a Danmaku>,
        prefs: &Prefs,
        uid: Option<UserHash>,
    ) -> Vec<Group<'a>> {
        self.select_with_cloud(rows, prefs, uid, None)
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
        let cues = filter.select(&rows, &prefs, None);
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
        let cues = Filter::default().select(&rows, &prefs, Some(UserHash::new(42)));
        assert_eq!(
            cues.iter()
                .map(|g| (g.row.id.get(), g.count, g.own))
                .collect::<Vec<_>>(),
            [(1, 3, false), (9, 1, true), (5, 1, false)]
        );
        assert_eq!(Filter::default().select(&rows, &Prefs::default(), None).len(), 5);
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
}
