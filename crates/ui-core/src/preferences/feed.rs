use app_core::feed::{Card, Source};
use regex::{Regex, RegexBuilder};
use serde::{Deserialize, Serialize};

use super::contains_keyword;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default)]
pub struct FeedPrefs {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<Source>,
    pub keep_on_refresh: bool,
    pub filters: Filters,
}

impl FeedPrefs {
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

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default)]
pub struct Filters {
    pub titles: Vec<String>,
    pub title_pattern: Option<TitlePattern>,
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
pub struct TitlePattern(Regex);

impl TitlePattern {
    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }
}

impl TryFrom<String> for TitlePattern {
    type Error = regex::Error;

    fn try_from(pattern: String) -> Result<Self, Self::Error> {
        RegexBuilder::new(&pattern).case_insensitive(true).build().map(Self)
    }
}

impl From<TitlePattern> for String {
    fn from(pattern: TitlePattern) -> Self {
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
                .is_some_and(|pattern| pattern.0.is_match(&card.title));
        let category_matches = card
            .categories
            .iter()
            .any(|name| contains_keyword(&self.categories, name));
        let too_short =
            duration_filtered && card.duration.is_some_and(|duration| duration < self.min_seconds);
        !(title_matches || category_matches || too_short || low_views || low_likes)
    }
}

#[cfg(test)]
mod tests {
    use app_core::{feed::CardTarget, links::VideoId};

    use super::*;
    use crate::preferences::parse_keywords;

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
            owner: String::new(),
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
        assert!(scopes.iter().all(|scope| !title_keywords.allows(&card, *scope)));
        assert!(scopes.iter().all(|scope| !title_regex.allows(&card, *scope)));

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
        let disabled = Filters { apply_to_related: false, ..categories };
        assert!(disabled.allows(&followed, Scope::Related));
        assert!(title_keywords.allows(&followed, Scope::Recommendation(Source::App)));
        assert!(!title_keywords.allows(&followed, Scope::Browse));
        let related_disabled = Filters { apply_to_related: false, ..title_keywords };
        assert!(related_disabled.allows(&followed, Scope::Related));
    }
}
