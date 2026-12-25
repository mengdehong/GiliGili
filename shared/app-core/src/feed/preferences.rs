use crate::{accounts::Account, history::BlockedCreators};
use std::{collections::HashSet, num::NonZeroU64};
use super::{Card, Source};
use regex::{Regex, RegexBuilder};
use serde::{Deserialize, Serialize};

pub fn parse_keywords(input: &str) -> Vec<String> {
    input
        .split([',', '，', '\n'])
        .map(str::trim)
        .filter(|word| !word.is_empty())
        .map(str::to_lowercase)
        .collect()
}

pub fn append_keywords(words: &mut Vec<String>, input: &str) {
    for word in parse_keywords(input) {
        if !words.contains(&word) {
            words.push(word);
        }
    }
}

pub fn contains_keyword(keywords: &[String], text: &str) -> bool {
    if keywords.is_empty() {
        return false;
    }
    let text = text.to_lowercase();
    keywords.iter().any(|keyword| text.contains(keyword))
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default)]
pub struct FeedPrefs {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<Source>,
    pub keep_on_refresh: bool,
    pub filters: Filters,
}

impl FeedPrefs {
    pub fn source_for(&self, account: Option<&Account>) -> Source {
        self.source
            .unwrap_or_else(|| Source::for_account(account.map(|account| account.method)))
    }

    pub const SOURCES: [(Option<Source>, &'static str); 4] = [
        (None, "自动"),
        (Some(Source::App), Source::App.label()),
        (Some(Source::Web), Source::Web.label()),
        (Some(Source::Desktop), Source::Desktop.label()),
    ];
}

impl Default for FeedPrefs {
    fn default() -> Self {
        Self {
            source: None,
            keep_on_refresh: true,
            filters: Filters::default(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default)]
pub struct Filters {
    pub titles: Vec<String>,
    pub title_pattern: Option<TextPattern>,
    pub owners: Vec<String>,
    pub owner_pattern: Option<TextPattern>,
    pub categories: Vec<String>,
    pub min_seconds: u64,
    pub min_views: u64,
    pub min_like_percent: u8,
    pub exempt_followed: bool,
    pub apply_to_related: bool,
}

impl Default for Filters {
    fn default() -> Self {
        Self {
            titles: Vec::new(),
            title_pattern: None,
            owners: Vec::new(),
            owner_pattern: None,
            categories: Vec::new(),
            min_seconds: 0,
            min_views: 0,
            min_like_percent: 0,
            exempt_followed: true,
            apply_to_related: true,
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(try_from = "String", into = "String")]
pub struct TextPattern(Regex);

impl PartialEq for TextPattern {
    fn eq(&self, other: &Self) -> bool {
        self.as_str() == other.as_str()
    }
}

impl Eq for TextPattern {}

impl TextPattern {
    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }

    pub fn is_match(&self, text: &str) -> bool {
        self.0.is_match(text)
    }
}

impl TryFrom<String> for TextPattern {
    type Error = regex::Error;

    fn try_from(pattern: String) -> Result<Self, Self::Error> {
        RegexBuilder::new(&pattern)
            .case_insensitive(true)
            .size_limit(2 * 1024 * 1024)
            .dfa_size_limit(512 * 1024)
            .nest_limit(64)
            .build()
            .map(Self)
    }
}

impl From<TextPattern> for String {
    fn from(pattern: TextPattern) -> Self {
        pattern.as_str().to_owned()
    }
}

#[derive(Clone, Copy)]
pub enum Scope {
    Recommendation(Source),
    Browse,
    Related,
}

impl Filters {
    pub fn active(&self) -> bool {
        !self.titles.is_empty()
            || self.title_pattern.is_some()
            || !self.owners.is_empty()
            || self.owner_pattern.is_some()
            || !self.categories.is_empty()
            || self.min_seconds > 0
            || self.min_views > 0
            || self.min_like_percent > 0
    }

    pub fn related_eq(&self, other: &Self) -> bool {
        self.apply_to_related == other.apply_to_related
            && (!self.apply_to_related
                || (self.titles == other.titles
                    && self.title_pattern == other.title_pattern
                    && self.owners == other.owners
                    && self.owner_pattern == other.owner_pattern
                    && self.categories == other.categories
                    && self.min_seconds == other.min_seconds
                    && self.min_views == other.min_views))
    }

    pub fn estimated_bytes(&self) -> usize {
        self.titles
            .iter()
            .chain(&self.owners)
            .chain(&self.categories)
            .map(|name| std::mem::size_of_val(name) + name.len())
            .sum::<usize>()
            + self
                .title_pattern
                .as_ref()
                .map_or(0, |pattern| pattern.as_str().len())
            + self
                .owner_pattern
                .as_ref()
                .map_or(0, |pattern| pattern.as_str().len())
    }

    pub fn visible(
        &self,
        card: &Card,
        scope: Scope,
        local: &BlockedCreators,
        platform: &HashSet<NonZeroU64>,
    ) -> bool {
        card.owner_id
            .is_none_or(|uid| !platform.contains(&uid) && !local.contains_key(&uid))
            && self.allows(card, scope)
    }

    pub fn allows(&self, card: &Card, scope: Scope) -> bool {
        match scope {
            Scope::Recommendation(_) if card.followed && self.exempt_followed => return true,
            Scope::Related if !self.apply_to_related => return true,
            _ => {}
        }

        let duration_filtered = matches!(scope, Scope::Recommendation(_) | Scope::Related);
        let low_views = card.views.is_some_and(|views| views < self.min_views);
        let like_filtered =
            matches!(scope, Scope::Recommendation(Source::Web | Source::Desktop) | Scope::Browse);
        let low_likes = like_filtered
            && card.likes.zip(card.views).is_some_and(|(likes, views)| {
                u128::from(likes) * 100 < u128::from(views) * u128::from(self.min_like_percent)
            });
        let title_matches = contains_keyword(&self.titles, &card.title)
            || self
                .title_pattern
                .as_ref()
                .is_some_and(|pattern| pattern.is_match(&card.title));
        let owner = card.owner.trim();
        let owner_matches = !owner.is_empty()
            && (contains_keyword(&self.owners, owner)
                || self
                    .owner_pattern
                    .as_ref()
                    .is_some_and(|pattern| pattern.is_match(owner)));
        let category_matches = card
            .categories
            .iter()
            .any(|name| contains_keyword(&self.categories, name));
        let too_short =
            duration_filtered && card.duration.is_some_and(|duration| duration < self.min_seconds);
        !(title_matches || owner_matches || category_matches || too_short || low_views || low_likes)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FilterField {
    Pattern,
    OwnerPattern,
    Duration,
    Views,
    Likes,
}

impl FilterField {
    pub const THRESHOLDS: [(Self, &'static str); 3] =
        [(Self::Duration, "秒"), (Self::Views, "次"), (Self::Likes, "%")];
    pub const ALL: [Self; 5] = [
        Self::Pattern,
        Self::OwnerPattern,
        Self::Duration,
        Self::Views,
        Self::Likes,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Pattern => "标题正则",
            Self::OwnerPattern => "UP 主名正则",
            Self::Duration => "最短时长",
            Self::Views => "最低播放量",
            Self::Likes => "最低点赞率",
        }
    }

    pub fn placeholder(self) -> &'static str {
        match self {
            Self::Pattern | Self::OwnerPattern => "留空关闭正则过滤",
            _ => "不限",
        }
    }

    pub fn saved(self, filters: &Filters) -> String {
        let value = match self {
            Self::Pattern => {
                return filters
                    .title_pattern
                    .as_ref()
                    .map_or("", TextPattern::as_str)
                    .to_owned();
            }
            Self::OwnerPattern => {
                return filters
                    .owner_pattern
                    .as_ref()
                    .map_or("", TextPattern::as_str)
                    .to_owned();
            }
            Self::Duration => filters.min_seconds,
            Self::Views => filters.min_views,
            Self::Likes => u64::from(filters.min_like_percent),
        };
        if value == 0 {
            String::new()
        } else {
            value.to_string()
        }
    }

    pub fn parse(self, input: &str) -> Result<FilterChange, String> {
        let value = input.trim();
        if matches!(self, Self::Pattern | Self::OwnerPattern) {
            let pattern = (!value.is_empty())
                .then(|| TextPattern::try_from(value.to_owned()))
                .transpose()
                .map_err(|error| format!("{}表达式无效。{error}", self.label()))?;
            return Ok(match self {
                Self::Pattern => FilterChange::Pattern(pattern),
                Self::OwnerPattern => FilterChange::OwnerPattern(pattern),
                _ => unreachable!(),
            });
        }
        let n = if value.is_empty() {
            0
        } else {
            value
                .parse::<u64>()
                .map_err(|_| format!("{}需要输入非负整数。", self.label()))?
        };
        match self {
            Self::Duration => Ok(FilterChange::Duration(n)),
            Self::Views => Ok(FilterChange::Views(n)),
            Self::Likes if n <= 100 => Ok(FilterChange::Likes(n as u8)),
            Self::Likes => Err("最低点赞率应在 0 至 100 之间。".to_owned()),
            Self::Pattern | Self::OwnerPattern => unreachable!(),
        }
    }
}

pub enum FilterChange {
    Pattern(Option<TextPattern>),
    OwnerPattern(Option<TextPattern>),
    Duration(u64),
    Views(u64),
    Likes(u8),
}

impl FilterChange {
    pub fn apply(self, filters: &mut Filters) {
        match self {
            Self::Pattern(pattern) => filters.title_pattern = pattern,
            Self::OwnerPattern(pattern) => filters.owner_pattern = pattern,
            Self::Duration(n) => filters.min_seconds = n,
            Self::Views(n) => filters.min_views = n,
            Self::Likes(n) => filters.min_like_percent = n,
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::{feed::CardTarget, links::VideoId};

    use super::*;

    #[test]
    fn filter_edits_are_atomic_and_empty_text_resets_each_field() {
        let mut filters = Filters::default();
        for (field, value, invalid) in [
            (FilterField::Duration, "30", "-10"),
            (FilterField::Views, "1000", "100000000000000000000"),
            (FilterField::Likes, "100", "101"),
            (FilterField::Pattern, "^test", "["),
            (FilterField::OwnerPattern, "说电影$|精选", "["),
        ] {
            field.parse(value).unwrap().apply(&mut filters);
            assert_eq!(field.saved(&filters), value);
            assert!(field.parse(invalid).is_err());
            assert_eq!(field.saved(&filters), value);
            assert!(filters.active());
            field.parse(" ").unwrap().apply(&mut filters);
            assert!(!filters.active());
        }
    }

    #[test]
    fn default_recommendations_do_not_persist_a_manual_source() {
        let prefs = serde_json::to_value(FeedPrefs::default()).unwrap();
        assert_eq!(prefs.get("source"), None);
    }

    #[test]
    fn supplied_categories_apply_in_every_enabled_scope() {
        let card = Card {
            target: CardTarget::Video(VideoId::Av(1_u64.try_into().unwrap())),
            title: "GPUI Tutorial 2026".into(),
            cover: None,
            owner: "Daily说电影Bot".into(),
            owner_id: None,
            aid: None,
            cid: None,
            duration: None,
            views: None,
            danmaku: None,
            likes: None,
            published: None,
            categories: vec!["科技".into(), "软件·应用".into(), "PC".into()],
            reason: None,
            badge: None,
            followed: false,
            app_feedback: None,
        };
        let scopes = [
            Scope::Recommendation(Source::App),
            Scope::Recommendation(Source::Web),
            Scope::Recommendation(Source::Desktop),
            Scope::Browse,
            Scope::Related,
        ];
        let title_keywords = Filters {
            titles: parse_keywords("教程， TuTorial"),
            ..Filters::default()
        };
        let title_regex = Filters {
            title_pattern: Some("^gpui.*[0-9]{4}$".to_owned().try_into().unwrap()),
            ..Filters::default()
        };
        let owner_keywords = Filters {
            owners: parse_keywords("影评， 说电影"),
            ..Filters::default()
        };
        let owner_regex = Filters {
            owner_pattern: Some("^daily.*bot$".to_owned().try_into().unwrap()),
            ..Filters::default()
        };
        assert!(scopes.iter().all(|scope| !title_keywords.allows(&card, *scope)));
        assert!(scopes.iter().all(|scope| !title_regex.allows(&card, *scope)));
        assert!(scopes.iter().all(|scope| !owner_keywords.allows(&card, *scope)));
        assert!(scopes.iter().all(|scope| !owner_regex.allows(&card, *scope)));

        let match_all_owner = Filters {
            owners: parse_keywords("daily"),
            owner_pattern: Some(".*".to_owned().try_into().unwrap()),
            ..Filters::default()
        };
        let missing_owner = Card { owner: "   ".into(), ..card.clone() };
        assert!(scopes.iter().all(|scope| match_all_owner.allows(&missing_owner, *scope)));

        let categories = Filters {
            categories: parse_keywords("软件"),
            ..Filters::default()
        };
        assert!(scopes.iter().all(|scope| !categories.allows(&card, *scope)));
        for (keyword, allowed) in [("科技", false), ("pc", false), ("科技 / 软件", true)] {
            let filters = Filters {
                categories: parse_keywords(keyword),
                ..Filters::default()
            };
            assert_eq!(filters.allows(&card, Scope::Browse), allowed);
        }
        let missing = Card { categories: Vec::new(), ..card.clone() };
        assert!(scopes.iter().all(|scope| categories.allows(&missing, *scope)));

        let followed = Card { followed: true, ..card };
        assert!(categories.allows(&followed, Scope::Recommendation(Source::Web)));
        assert!(!categories.allows(&followed, Scope::Browse));
        assert!(owner_keywords.allows(&followed, Scope::Recommendation(Source::App)));
        assert!(!owner_keywords.allows(&followed, Scope::Browse));
        assert!(owner_regex.allows(&followed, Scope::Recommendation(Source::Desktop)));
        assert!(!owner_regex.allows(&followed, Scope::Browse));
        let owner_related_disabled = Filters { apply_to_related: false, ..owner_regex };
        assert!(owner_related_disabled.allows(&followed, Scope::Related));

        let disabled = Filters { apply_to_related: false, ..categories };
        assert!(disabled.allows(&followed, Scope::Related));
        assert!(title_keywords.allows(&followed, Scope::Recommendation(Source::App)));
        assert!(!title_keywords.allows(&followed, Scope::Browse));
        let related_disabled = Filters { apply_to_related: false, ..title_keywords };
        assert!(related_disabled.allows(&followed, Scope::Related));

        let uid = NonZeroU64::MIN;
        let local = BlockedCreators::from([(uid, "test".to_owned())]);
        let platform = HashSet::from([uid]);
        assert!(related_disabled.visible(&followed, Scope::Related, &local, &platform));
        let known = Card { owner_id: Some(uid), ..followed };
        for scope in scopes {
            assert!(!related_disabled.visible(&known, scope, &local, &HashSet::new()));
            assert!(!related_disabled.visible(&known, scope, &BlockedCreators::new(), &platform));
        }
    }

    #[test]
    fn related_equality_tracks_owner_rules_and_legacy_json_defaults() {
        let base = Filters::default();
        let with_owner_word = Filters { owners: vec!["营销".into()], ..base.clone() };
        let with_owner_regex = Filters {
            owner_pattern: Some("^营销".to_owned().try_into().unwrap()),
            ..base.clone()
        };
        let only_exempt_changed = Filters { exempt_followed: false, min_like_percent: 5, ..base.clone() };
        assert!(with_owner_word.active());
        assert!(with_owner_regex.active());
        assert!(!base.related_eq(&with_owner_word));
        assert!(!base.related_eq(&with_owner_regex));
        assert!(base.related_eq(&only_exempt_changed));

        let disabled_a = Filters { apply_to_related: false, ..base };
        let disabled_b = Filters { apply_to_related: false, ..with_owner_regex };
        assert!(disabled_a.related_eq(&disabled_b));

        let decoded: Filters = serde_json::from_str(r#"{"titles":["测试"]}"#).unwrap();
        assert_eq!(decoded.titles, ["测试"]);
        assert!(decoded.owners.is_empty());
        assert!(decoded.owner_pattern.is_none());
    }
}
