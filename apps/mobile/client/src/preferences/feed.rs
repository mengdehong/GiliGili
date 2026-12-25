//! Edits are validated on the private settings writer. Regex compilation,
//! storage and cache invalidation never run in a view callback.
use super::*;
use crate::Client;
use app_core::feed::{
    Source,
    preferences::{FilterField, parse_keywords},
};

pub(crate) fn source(prefs: &FeedPrefs, session: Option<&app_core::accounts::Session>) -> Source {
    prefs.source.unwrap_or_else(|| {
        if session
            .and_then(|s| s.access_key())
            .is_some_and(|key| !key.is_empty())
        {
            Source::App
        } else {
            Source::Web
        }
    })
}

pub const MAX_INPUT: u32 = 240;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextField {
    Titles,
    Categories,
    Rule(FilterField),
}

impl TextField {
    pub fn label(self) -> &'static str {
        match self {
            Self::Titles => "标题关键词",
            Self::Categories => "分区关键词",
            Self::Rule(field) => field.label(),
        }
    }

    pub fn saved(self, prefs: &FeedPrefs) -> String {
        match self {
            Self::Titles => prefs.filters.titles.join(","),
            Self::Categories => prefs.filters.categories.join(","),
            Self::Rule(field) => field.saved(&prefs.filters),
        }
    }

    fn apply(self, prefs: &mut FeedPrefs, text: &str) -> Result<(), &'static str> {
        if text.chars().count() > MAX_INPUT as usize {
            return Err("内容过长，请缩短后再试");
        }
        let filters = &mut prefs.filters;
        match self {
            Self::Titles | Self::Categories => {
                let mut words = Vec::new();
                for word in parse_keywords(text) {
                    if !words.contains(&word) {
                        words.push(word);
                    }
                }
                if words.join(",").chars().count() > MAX_INPUT as usize {
                    return Err("关键词过长，请缩短后再试");
                }
                if self == Self::Titles {
                    filters.titles = words;
                } else {
                    filters.categories = words;
                }
            }
            Self::Rule(field) => field
                .parse(text)
                .map_err(|_| match field {
                    FilterField::Pattern => "正则表达式无效，请修改后再试",
                    FilterField::Likes => "请输入 0 到 100 的整数",
                    _ => "请输入非负整数",
                })?
                .apply(filters),
        }
        Ok(())
    }
}

pub enum Change {
    Source(Option<Source>),
    Keep(bool),
    Exempt(bool),
    Related(bool),
    Text(TextField, String),
}

impl Change {
    fn apply(self, prefs: &mut FeedPrefs) -> Result<(), &'static str> {
        match self {
            Self::Source(source) => prefs.source = source,
            Self::Keep(keep) => prefs.keep_on_refresh = keep,
            Self::Exempt(exempt) => prefs.filters.exempt_followed = exempt,
            Self::Related(related) => prefs.filters.apply_to_related = related,
            Self::Text(field, text) => field.apply(prefs, &text)?,
        }
        Ok(())
    }
}

impl Client {
    pub async fn edit_feed(
        &self,
        expected: FeedPrefs,
        change: Change,
    ) -> Result<Preferences, &'static str> {
        let state = self.preferences.clone();
        self.write(move |_| {
            let mut current = state.lock().unwrap_or_else(|e| e.into_inner()).clone();
            if current.feed != expected {
                return Ok(Err("推荐设置已变化，请重新打开"));
            }
            if let Err(reason) = change.apply(&mut current.feed) {
                return Ok(Err(reason));
            }
            if current.feed != expected {
                current.save()?;
                if current.feed.source != expected.source
                    || current.feed.filters != expected.filters
                {
                    crate::snapshots::invalidate();
                }
                *state.lock().unwrap_or_else(|e| e.into_inner()) = current.clone();
            }
            Ok(Ok(current))
        })
        .await
        .map_err(|_| "保存失败，请重试")?
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn automatic_feed_follows_app_credentials_and_respects_overrides() {
        use app_core::accounts::{Account, Cookies, LoginMethod, Session};
        let session = |key: Option<String>| {
            Session::new(
                Account {
                    mid: 1.try_into().unwrap(),
                    name: "test".into(),
                    method: LoginMethod::App,
                },
                Cookies::parse("SESSDATA=test").unwrap(),
                key,
            )
        };
        let mut prefs = FeedPrefs::default();
        let app = session(Some("app".into()));
        assert_eq!(source(&prefs, Some(&app)), Source::App);
        assert_eq!(source(&prefs, None), Source::Web);
        assert_eq!(source(&prefs, Some(&session(None))), Source::Web);
        for manual in [Source::Desktop, Source::Web, Source::App] {
            prefs.source = Some(manual);
            assert_eq!(source(&prefs, Some(&app)), manual);
            assert_eq!(source(&prefs, None), manual);
        }
    }

    #[test]
    fn validated_edits_survive_a_settings_round_trip_without_overwriting_other_keys() {
        let mut prefs = Preferences::default();
        for change in [
            Change::Source(Some(Source::Desktop)),
            Change::Keep(false),
            Change::Exempt(false),
            Change::Related(false),
            Change::Text(TextField::Titles, "GPUI，猜测, gpui".into()),
            Change::Text(TextField::Categories, "日常".into()),
            Change::Text(TextField::Rule(FilterField::Pattern), "^abc".into()),
            Change::Text(TextField::Rule(FilterField::Likes), "6".into()),
        ] {
            change.apply(&mut prefs.feed).unwrap();
        }
        let before = prefs.clone();
        assert_eq!(prefs.feed.filters.titles, ["gpui", "猜测"]);
        for (field, text) in [
            (TextField::Titles, "x".repeat(241)),
            (TextField::Rule(FilterField::Pattern), "[".into()),
            (TextField::Rule(FilterField::Likes), "101".into()),
        ] {
            assert!(field.apply(&mut prefs.feed, &text).is_err());
        }
        assert_eq!(prefs, before);
        let value = prefs
            .encode(serde_json::json!({"unrelated": true}))
            .unwrap();
        assert_eq!(value["unrelated"], true);
        assert_eq!(Preferences::decode(value).unwrap(), prefs);
    }
}
