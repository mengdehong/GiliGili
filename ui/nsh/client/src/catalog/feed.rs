//! Map the shared feed to playable mobile targets. The recommendation cursor
//! is opaque: refreshing, opening and appending have different wire semantics.
use super::*;
use app_core::feed::{AppFeedback, FeedbackReason};
use std::{
    collections::VecDeque,
    sync::{Mutex, OnceLock},
};

const MAX_FEEDBACK_CACHE: usize = app_core::feed::MAX_FEED_CARDS * 2;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CardFeedback {
    pub app: Option<AppFeedback>,
    pub aid: Option<NonZeroU64>,
    pub categories: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FeedbackTarget {
    App(AppFeedback, FeedbackReason),
    WebDislike(NonZeroU64),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FeedbackReceipt {
    pub uid: NonZeroU64,
    pub target: FeedbackTarget,
}

impl FeedbackTarget {
    fn purpose(&self) -> Purpose {
        match self {
            Self::App(..) => Purpose::Recommendations,
            Self::WebDislike(_) => Purpose::Main,
        }
    }
}

fn feedback_cache() -> &'static Mutex<VecDeque<(String, CardFeedback)>> {
    static CACHE: OnceLock<Mutex<VecDeque<(String, CardFeedback)>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(VecDeque::new()))
}

#[cfg(any(test, feature = "test-fixtures"))]
pub fn clear_feedback_for_test() {
    feedback_cache()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clear();
}

pub fn remember_feedback(key: String, feedback: CardFeedback) {
    if feedback.app.is_none() && feedback.aid.is_none() && feedback.categories.is_empty() {
        return;
    }
    let mut cache = feedback_cache().lock().unwrap_or_else(|e| e.into_inner());
    if let Some(pos) = cache.iter().position(|(existing, _)| existing == &key) {
        cache.remove(pos);
    }
    while cache.len() >= MAX_FEEDBACK_CACHE {
        cache.pop_front();
    }
    cache.push_back((key, feedback));
}

pub fn card_feedback(card: &Card) -> CardFeedback {
    let key = card.target.key();
    let mut info = feedback_cache()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .rev()
        .find(|(existing, _)| existing == &key)
        .map(|(_, info)| info.clone())
        .unwrap_or_default();
    if info.aid.is_none()
        && let Target::Online(link) = &card.target
        && let VideoId::Av(aid) = link.id
    {
        info.aid = Some(aid);
    }
    info
}

pub fn submit_feedback(
    app: &Application,
    target: &FeedbackTarget,
) -> Result<FeedbackReceipt, RequestError> {
    let reader = Reader::selected(app, target.purpose())?;
    let uid = reader
        .uid()
        .ok_or_else(|| RequestError::SignIn("请先登录并选择对应账号用途。".into()))?;
    let key = reader.access_key()?;
    match target {
        FeedbackTarget::App(menu, reason) => {
            app.feed_actions().app_feedback(key, menu, reason, false)?
        }
        FeedbackTarget::WebDislike(aid) => app.feed_actions().web_dislike(key, *aid, false)?,
    }
    Ok(FeedbackReceipt {
        uid,
        target: target.clone(),
    })
}

pub fn undo_feedback(app: &Application, receipt: &FeedbackReceipt) -> Result<(), RequestError> {
    let reader = Reader::selected(app, receipt.target.purpose())?;
    if reader.uid() != Some(receipt.uid) {
        return Err(RequestError::Unavailable(
            "请切回提交反馈时使用的账号。".into(),
        ));
    }
    let key = reader.access_key()?;
    match &receipt.target {
        FeedbackTarget::App(menu, reason) => {
            app.feed_actions().app_feedback(key, menu, reason, true)
        }
        FeedbackTarget::WebDislike(aid) => app.feed_actions().web_dislike(key, *aid, true),
    }
}

pub(crate) fn home_page(
    app: &Application,
    home: Home,
    cursor: Option<&Cursor>,
    prefs: &FeedPrefs,
    refresh: Option<u32>,
) -> Result<Loaded, RequestError> {
    if let Home::Anime | Home::Film = home {
        let kind = if home == Home::Anime {
            BrowseKind::Anime
        } else {
            BrowseKind::Film
        };
        let page = series::recommendations(app, kind, page_number(cursor)?)?;
        return Ok(channels::seasons(page).into());
    }
    let request = request(home, cursor, refresh)?;
    let reader = Reader::selected(app, Purpose::Recommendations)?;
    let mut weekly_issues = Vec::new();
    let listing = match home {
        Home::Recommended => Listing::Recommended(crate::preferences::feed::source(
            prefs,
            reader.session.as_ref(),
        )),
        Home::Popular => Listing::Popular,
        Home::Ranking => Listing::Ranking(RankCategory::All),
        Home::Weekly => {
            weekly_issues = channels::issues_for(app, &reader)?;
            let Some(issue) = weekly_issues.first() else {
                return Ok(Page {
                    items: vec![],
                    next: None,
                }
                .into());
            };
            Listing::Weekly {
                number: issue.number,
                uid: reader.uid(),
            }
        }
        Home::Classics => Listing::Classics,
        Home::Anime | Home::Film => return Err(invalid()),
    };
    let page = list(app, listing, &reader, request, &prefs.filters)?;
    Ok(Loaded {
        issue: weekly_issues.first().cloned(),
        weekly_issues,
        ..page.into()
    })
}

fn invalid() -> RequestError {
    RequestError::Unavailable("首页分页位置无效，请刷新。".into())
}

fn request(
    home: Home,
    cursor: Option<&Cursor>,
    refresh: Option<u32>,
) -> Result<PageRequest, RequestError> {
    match (home, cursor, refresh) {
        (_, None, None) => Ok(PageRequest::Initial),
        (_, None, Some(index)) => Ok(PageRequest::Refresh(index)),
        (Home::Recommended, Some(Cursor::Recommendation(index)), None) => {
            Ok(PageRequest::More(*index))
        }
        (Home::Popular | Home::Classics, Some(Cursor::Page(number)), None) => {
            Ok(PageRequest::More(number.get()))
        }
        _ => Err(invalid()),
    }
}

fn map_feed_page(listing: Listing, page: app_core::feed::Page, filters: &Filters) -> Page {
    let scope = listing.scope();
    let record_feedback = matches!(listing, Listing::Recommended(_));
    let mut items = Vec::with_capacity(page.cards.len());
    for card in page.cards {
        if !filters.allows(&card, scope) {
            continue;
        }
        let meta = CardFeedback {
            app: record_feedback.then(|| card.app_feedback.clone()).flatten(),
            aid: record_feedback.then_some(card.aid).flatten(),
            categories: card.categories.clone(),
        };
        if let Some(mapped) = Card::feed(card) {
            remember_feedback(mapped.target.key(), meta);
            items.push(mapped);
        }
    }
    Page {
        items,
        next: match listing {
            Listing::Recommended(_) => page.next.map(Cursor::Recommendation),
            _ => page.next.and_then(NonZeroU32::new).map(Cursor::Page),
        },
    }
}

pub(crate) fn list(
    app: &Application,
    listing: Listing,
    reader: &Reader,
    request: PageRequest,
    filters: &Filters,
) -> Result<Page, RequestError> {
    let page = listing.fetch(app, request, reader)?;
    Ok(map_feed_page(listing, page, filters))
}

pub(super) fn list_cached(
    app: &Application,
    listing: Listing,
    reader: &Reader,
    filters: &Filters,
    snapshot: app_core::snapshots::Snapshot<app_core::feed::Page>,
    mode: app_core::snapshots::SnapshotLoad,
) -> Result<(Page, bool), RequestError> {
    let revision = app.snapshots().revision();
    let (cached, refresh) = mode.plan(|| snapshot.read(app.snapshots()));
    if let Some(page) = cached {
        return Ok((map_feed_page(listing, page, filters), refresh));
    }
    let page = listing.fetch(app, PageRequest::Initial, reader)?;
    let identity = reader.uid().map_or(Identity::Guest, Identity::Saved);
    if app
        .verify_reader(Purpose::Recommendations, identity)
        .is_ok()
    {
        snapshot.write_at(app.snapshots(), revision, &page);
    }
    Ok((map_feed_page(listing, page, filters), false))
}

#[cfg(test)]
mod tests {
    use super::*;
    use app_core::feed::FeedbackKind;

    #[test]
    fn refresh_is_distinct_from_append_and_cross_feed_cursors_fail() {
        let next = Cursor::Recommendation(17);
        assert!(matches!(
            request(Home::Recommended, None, Some(17)),
            Ok(PageRequest::Refresh(17))
        ));
        assert!(matches!(
            request(Home::Recommended, Some(&next), None),
            Ok(PageRequest::More(17))
        ));
        assert!(request(Home::Recommended, Some(&next), Some(1)).is_err());
        assert!(request(Home::Popular, Some(&next), None).is_err());
        assert!(request(Home::Ranking, Some(&Cursor::Page(NonZeroU32::MIN)), None).is_err());
    }

    #[test]
    fn feedback_metadata_is_retained_by_card_key_and_falls_back_to_av_id()
    -> Result<(), &'static str> {
        let aid = NonZeroU64::new(424242).ok_or("aid")?;
        let reason = FeedbackReason {
            label: "不感兴趣".into(),
            kind: FeedbackKind::Dislike,
            id: NonZeroU64::MIN,
            extend: None,
        };
        let app_menu = AppFeedback {
            goto: "av".into(),
            id: aid,
            reasons: vec![reason.clone()],
        };
        let link = direct("https://www.bilibili.com/video/BV1B7411m7LV").ok_or("link")?;
        let card = Card {
            target: Target::Online(link),
            title: "测试推荐".into(),
            owner: "作者".into(),
            published: None,
            owner_id: None,
            danmaku: None,
            cover: None,
            duration: None,
            views: None,
            document: None,
            post: None,
            viewed_at: None,
            history_key: None,
            progress: None,
            badge: None,
        };
        remember_feedback(
            card.target.key(),
            CardFeedback {
                app: Some(app_menu.clone()),
                aid: Some(aid),
                categories: vec!["音乐".into()],
            },
        );
        let found = card_feedback(&card);
        assert_eq!(found.app, Some(app_menu));
        assert_eq!(found.aid, Some(aid));
        assert_eq!(found.categories, vec!["音乐".to_owned()]);

        let av_card = Card {
            target: Target::Online(direct("av998877").ok_or("av link")?),
            ..card
        };
        let av_found = card_feedback(&av_card);
        assert!(av_found.app.is_none());
        assert_eq!(av_found.aid, NonZeroU64::new(998877));
        Ok(())
    }
}
