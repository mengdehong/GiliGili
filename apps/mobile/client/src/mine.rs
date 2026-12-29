use std::{num::NonZeroU64, time::Duration};

use crate::{
    Client,
    catalog::{self, Browse, Card, Target},
    creator,
};
use app_core::{
    Application, RequestError,
    accounts::{Identity, Purpose},
    list::Progress,
    snapshots::{SnapshotLoad, account_profile},
    space::content::{ContentKind, ContentPage},
};

pub struct HistoryPreview {
    pub items: Vec<Card>,
    pub warning: Option<&'static str>,
}

fn unfinished(progress: Option<Progress>, duration: Option<Duration>) -> bool {
    matches!(progress, Some(Progress::Elapsed(elapsed))
        if !elapsed.is_zero() && duration.is_none_or(|total| total.is_zero() || elapsed < total))
}

pub async fn history_preview(
    client: &Client,
    route: Browse,
    unfinished_only: bool,
) -> Result<HistoryPreview, RequestError> {
    const MAX_EMPTY_PAGES: usize = 3;
    let mut cursor = None;
    let mut previous = None;
    let mut preview = HistoryPreview {
        items: Vec::new(),
        warning: None,
    };
    for _ in 0..MAX_EMPTY_PAGES {
        let loaded = catalog::load_history(client, route.clone(), cursor, previous).await?;
        previous = loaded.history;
        preview.warning = preview
            .warning
            .or_else(|| previous.as_ref().and_then(|page| page.warning));
        preview.items = loaded.page.items;
        if unfinished_only {
            preview
                .items
                .retain(|card| unfinished(card.progress, card.duration));
        }
        cursor = loaded.page.next;
        if !unfinished_only || !preview.items.is_empty() || cursor.is_none() {
            return Ok(preview);
        }
    }
    preview
        .warning
        .get_or_insert("最近的记录中没有未看完的视频");
    Ok(preview)
}

#[derive(Clone)]
pub struct Summary {
    pub name: String,
    pub avatar: Option<String>,
    pub level: Option<u32>,
    pub following: Option<u64>,
    pub followers: Option<u64>,
    pub coins: Vec<Card>,
    pub likes: Vec<Card>,
}

pub struct MainAccount {
    pub mid: NonZeroU64,
    pub name: String,
    pub badges: Option<Badges>,
    pub refresh: bool,
}

pub struct Badges {
    pub avatar: Option<String>,
    pub vip: bool,
    pub coins: Option<String>,
    pub bcoins: Option<String>,
}

impl From<app_core::space::account::ProfileSummary> for Badges {
    fn from(data: app_core::space::account::ProfileSummary) -> Self {
        use app_core::space::account::Membership;
        Self {
            avatar: data
                .avatar
                .as_deref()
                .and_then(|url| crate::rich::thumbnail(url, 160)),
            vip: matches!(
                data.membership.at(chrono::Utc::now()),
                Membership::Active { .. }
            ),
            coins: data.coin_balance.map(|v| v.to_string()),
            bcoins: data
                .bcoin_balance
                .filter(|v| !v.is_zero())
                .map(|v| v.to_string()),
        }
    }
}

pub fn main_account(
    app: &Application,
    with_badges: bool,
) -> Result<Option<MainAccount>, RequestError> {
    let unavailable = |_| RequestError::Retryable("读取主账号失败".into());
    let accounts = app.accounts().map_err(unavailable)?;
    let Identity::Saved(mid) = accounts.selected(Purpose::Main).map_err(unavailable)? else {
        return Ok(None);
    };
    let name = accounts
        .accounts()
        .map_err(unavailable)?
        .into_iter()
        .find(|a| a.mid == mid)
        .map(|a| a.name)
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| format!("UID {mid}"));
    let (cached, refresh) = if with_badges {
        SnapshotLoad::Open.plan(|| account_profile(mid).read(app.snapshots()))
    } else {
        (None, false)
    };
    Ok(Some(MainAccount {
        mid,
        name,
        badges: cached.map(Into::into),
        refresh,
    }))
}

pub fn badges(app: &Application, mid: NonZeroU64) -> Result<Badges, RequestError> {
    app.verify_reader(Purpose::Main, Identity::Saved(mid))?;
    let revision = app.snapshots().revision();
    let data = app.account_summary(mid)?;
    app.verify_reader(Purpose::Main, Identity::Saved(mid))?;
    account_profile(mid).write_at(app.snapshots(), revision, &data);
    Ok(data.into())
}

pub fn profile(app: &Application, mid: NonZeroU64) -> Result<Summary, RequestError> {
    let space = app.space_client()?;
    if space.uid() != Some(mid) {
        return Err(RequestError::Unavailable(
            "请使用当前主账号打开自己的空间。".into(),
        ));
    }
    let mut profile = space.profile(mid)?;
    if profile.uid != mid {
        return Err(RequestError::InvalidResponse("空间账号不匹配。".into()));
    }
    let check = || app.verify_reader(Purpose::Main, Identity::Saved(mid));
    let mut section = |kind| {
        check()?;
        recent(mid, &mut profile.previews, kind, || {
            space.content(mid, kind, "", None)
        })
    };
    let coins = section(ContentKind::RecentCoins)?;
    let likes = section(ContentKind::RecentLikes)?;
    check()?;
    Ok(Summary {
        name: profile.name,
        avatar: profile
            .avatar
            .as_deref()
            .and_then(|url| crate::rich::thumbnail(url, 160)),
        level: profile.level.map(u32::from),
        following: profile.following,
        followers: profile.followers,
        coins,
        likes,
    })
}

fn recent(
    mid: NonZeroU64,
    previews: &mut Vec<(ContentKind, ContentPage)>,
    kind: ContentKind,
    fetch: impl FnOnce() -> Result<ContentPage, RequestError>,
) -> Result<Vec<Card>, RequestError> {
    let page = if let Some(index) = previews.iter().position(|(section, _)| *section == kind) {
        previews.swap_remove(index).1
    } else {
        match fetch() {
            Ok(page) => page,
            Err(error) if error.needs_sign_in() => return Err(error),
            Err(error) => {
                log::warn!("account preview {kind:?}: {}", error.diagnostic());
                return Ok(Vec::new());
            }
        }
    };
    Ok(page
        .items
        .into_iter()
        .filter_map(|item| {
            let card = creator::card(mid.into(), item)?;
            matches!(card.target, Target::Online(_)).then_some(card)
        })
        .take(10)
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use app_core::{
        links::{LinkTarget, VideoId, VideoLink},
        space::content::{ContentItem, ItemTarget},
    };

    #[test]
    fn history_preview_keeps_only_started_and_unfinished_items() {
        let total = Some(Duration::from_secs(90));
        assert!(!unfinished(None, total));
        assert!(!unfinished(Some(Progress::Completed), total));
        for seconds in [0, 1, 89, 90, 100] {
            let at = Some(Progress::Elapsed(Duration::from_secs(seconds)));
            assert_eq!(unfinished(at, total), (1..90).contains(&seconds));
            assert_eq!(unfinished(at, None), seconds > 0);
            assert_eq!(unfinished(at, Some(Duration::ZERO)), seconds > 0);
        }
    }

    fn video(id: u64) -> ContentItem {
        let target = NonZeroU64::new(id).map_or(ItemTarget::None, |id| {
            ItemTarget::Link(LinkTarget::Video(VideoLink {
                id: VideoId::Av(id),
                part: None,
                start: None,
            }))
        });
        ContentItem {
            title: id.to_string(),
            description: String::new(),
            image: None,
            video_metadata: None,
            article_id: None,
            target,
        }
    }

    #[test]
    fn profile_previews_keep_the_first_ten_playable_items_in_order() {
        let mut previews = vec![
            (ContentKind::RecentLikes, ContentPage::done(vec![video(22)])),
            (
                ContentKind::RecentCoins,
                ContentPage::done((0..15).map(video).collect()),
            ),
        ];
        let mut load = |kind| {
            recent(NonZeroU64::MIN, &mut previews, kind, || {
                panic!("unexpected request")
            })
            .unwrap()
        };
        let coins = load(ContentKind::RecentCoins);
        assert_eq!(coins.len(), 10);
        assert_eq!(coins[0].title, "1");
        assert_eq!(coins[9].title, "10");
        let likes = load(ContentKind::RecentLikes);
        assert_eq!(likes.len(), 1);
        assert_eq!(likes[0].title, "22");
    }

    #[test]
    fn missing_preview_fetches_one_page_and_preserves_expired_sessions() {
        let load = |result| {
            recent(
                NonZeroU64::MIN,
                &mut Vec::new(),
                ContentKind::RecentLikes,
                || result,
            )
        };
        let cards = load(Ok(ContentPage::numbered(vec![video(8)], 1, true))).unwrap();
        assert_eq!(cards[0].title, "8");
        assert!(
            load(Err(RequestError::PermissionDenied))
                .unwrap()
                .is_empty()
        );
        assert!(matches!(
            load(Err(RequestError::SignIn(String::new()))),
            Err(RequestError::SignIn(_))
        ));
    }
}
