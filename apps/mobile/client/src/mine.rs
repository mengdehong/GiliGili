use std::num::NonZeroU64;

use crate::{
    catalog::{Card, Target, image_source},
    creator,
};
use app_core::{
    Application, RequestError,
    accounts::{Identity, Purpose},
    space::content::{ContentKind, ContentPage},
};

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

pub fn badges(app: &Application, mid: NonZeroU64) -> Result<(bool, Option<String>), RequestError> {
    use app_core::space::account::Membership;
    app.verify_reader(Purpose::Main, Identity::Saved(mid))?;
    let data = app.account_summary(mid)?;
    app.verify_reader(Purpose::Main, Identity::Saved(mid))?;
    let vip = matches!(
        data.membership.at(chrono::Utc::now()),
        Membership::Active { .. }
    );
    Ok((vip, data.coin_balance.map(|v| v.to_string())))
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
        avatar: profile.avatar.as_deref().and_then(image_source),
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
