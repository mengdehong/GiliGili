//! Only the suggestion tab may send an unfinished keyword. Keep all navigation
//! targets local, and do not turn words supplied by discovery into deep links.
use app_core::{
    Application, RequestError,
    accounts::{Identity, Purpose},
    history::{SearchHint, SearchRecords},
    links::LinkTarget,
    search::{SearchDefault, SearchDefaultAction},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Options {
    pub recording: bool,
    pub suggestions: bool,
    pub hot: bool,
    pub discovery: bool,
    pub default_word: bool,
}

impl Options {
    pub fn read(store: &dyn SearchRecords) -> app_core::history::HistoryResult<Self> {
        Ok(Self {
            recording: store.search_recording_enabled()?,
            suggestions: store.search_hint_visible(SearchHint::Suggestions)?,
            hot: store.search_hint_visible(SearchHint::Hot)?,
            discovery: store.search_hint_visible(SearchHint::Discovery)?,
            default_word: store.search_hint_visible(SearchHint::Default)?,
        })
    }

    pub fn get(self, hint: Option<SearchHint>) -> bool {
        match hint {
            None => self.recording,
            Some(SearchHint::Hot) => self.hot,
            Some(SearchHint::Suggestions) => self.suggestions,
            Some(SearchHint::Discovery) => self.discovery,
            Some(SearchHint::Default) => self.default_word,
        }
    }
}

impl crate::Client {
    pub async fn change_search(
        &self,
        hint: Option<SearchHint>,
        enabled: bool,
    ) -> Result<crate::Preferences, RequestError> {
        let state = self.preferences.clone();
        self.write(move |app| {
            let failed = || RequestError::Retryable("无法保存搜索偏好，请重试。".into());
            let store = app.history().map_err(|_| failed())?;
            match hint {
                Some(hint) => store.set_search_hint_visible(hint, enabled),
                None => store.set_search_recording_enabled(enabled),
            }
            .map_err(|_| failed())?;
            let result = Options::read(store.as_ref());
            let mut prefs = state.lock().unwrap_or_else(|e| e.into_inner());
            prefs.search = result.ok();
            prefs.search.ok_or_else(failed)?;
            Ok(prefs.clone())
        })
        .await
    }
}

pub fn default_word(app: &Application) -> Result<Option<SearchDefault>, RequestError> {
    let identity = reader(app)?;
    let cookie = app.search_cookie(false)?;
    let item = app.search().search_default(cookie.as_ref())?;
    app.verify_reader(Purpose::Recommendations, identity)?;
    Ok(item.filter(|item| {
        let valid = |s: &str| !words(vec![s.to_owned()], 1).is_empty();
        valid(&item.label)
            && match &item.action {
                SearchDefaultAction::Search(term) => valid(term),
                SearchDefaultAction::Open(link) => {
                    crate::catalog::Target::from_link(link.clone()).is_some()
                }
            }
    }))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Hot,
    Discovery,
    Suggestions,
}

pub fn suggestible(term: &str) -> bool {
    let term = term.trim();
    if !(2..=64).contains(&term.chars().count())
        || term
            .chars()
            .any(|c| !c.is_alphanumeric() && !matches!(c, ' ' | '-' | '+' | '·'))
        || term
            .chars()
            .all(|c| c.is_ascii_digit() || matches!(c, ' ' | '-' | '+'))
        || term.split_ascii_whitespace().any(|part| {
            let part = part.to_ascii_lowercase();
            matches!(part.as_str(), "http" | "https" | "www" | "b23")
                || part.starts_with("bv1")
                || LinkTarget::parse(&part).is_some()
                || super::page_target(&part).is_some()
        })
    {
        return false;
    }
    // IDs such as BV are case sensitive. Check the exact input as well.
    !term
        .split_ascii_whitespace()
        .any(|part| LinkTarget::parse(part).is_some())
}

fn words(candidates: Vec<String>, maximum: usize) -> Vec<String> {
    let mut out = Vec::with_capacity(maximum);
    for candidate in candidates.into_iter().take(128) {
        let text = candidate.trim();
        if text.is_empty()
            || text.chars().count() > 100
            || text.contains(char::is_control)
            || app_core::search::looks_like_url(text)
            || super::page_target(text).is_some()
            || LinkTarget::parse(text).is_some()
            || out.iter().any(|s| s == text)
        {
            continue;
        }
        out.push(text.to_owned());
        if out.len() == maximum {
            break;
        }
    }
    out
}

fn reader(app: &Application) -> Result<Identity, RequestError> {
    app.accounts()
        .and_then(|store| store.selected(Purpose::Recommendations))
        .map_err(|_| RequestError::Retryable("无法读取搜索身份。".into()))
}

pub fn load(app: &Application, source: Source, term: &str) -> Result<Vec<String>, RequestError> {
    if source == Source::Suggestions && !suggestible(term) {
        return Ok(Vec::new());
    }
    let identity = reader(app)?;
    let cookie = app.search_cookie(false)?;
    let search = app.search();
    let (items, limit) = match source {
        Source::Hot => (search.search_hot(cookie.as_ref())?, 30),
        Source::Discovery => (search.search_discovery(cookie.as_ref())?, 24),
        Source::Suggestions => (search.search_suggestions(term.trim(), cookie.as_ref())?, 12),
    };
    if identity != reader(app)? {
        return Err(RequestError::Unavailable(
            "搜索账号已更改，请重新搜索。".into(),
        ));
    }
    Ok(words(items, limit))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn incomplete_queries_never_forward_links_direct_commands_or_numeric_identifiers() {
        for text in [
            "",
            "x",
            " https://www.bilibili.com/",
            "b23.tv/test",
            "//example.org",
            "example.com/a",
            "活动?token=1",
            "user@example.org",
            "live:123",
            "av42",
            "BV1xx",
            "ep123",
            "ss123",
            "cv345",
            " BV1xx411c7mD ",
            "第一集 av123",
            "132 1234 5678",
            "AB\nCD",
            &"字".repeat(65),
        ] {
            assert!(
                !suggestible(text),
                "unexpected suggestion request for {text}"
            );
        }
        for text in [
            "Rust",
            " C++ ",
            "深海",
            "3D 动画",
            "哆啦A梦",
            &"字".repeat(64),
        ] {
            assert!(suggestible(text), "missing suggestions for {text}");
        }
    }

    #[test]
    fn suggestions_are_bounded_deduplicated_keywords_not_commands() {
        let words = words(
            [
                "",
                "\n",
                " 标题 ",
                "标题",
                "a\nb",
                "b23.tv/a",
                "https://example.org",
                "av123",
                "ep42",
                "live:123",
                &"字".repeat(101),
                "下一项",
                "超额",
            ]
            .map(String::from)
            .to_vec(),
            2,
        );
        assert_eq!(words, ["标题", "下一项"]);
    }
}
