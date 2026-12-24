//! The device-only list is scoped to the main identity (including guest).
//! It never reads a session or submits a change to the online service.
use app_core::{
    RequestError, VideoCard, VideoDetail,
    accounts::Identity,
    links::{Bvid, VideoId, VideoLink},
};
use storage::accounts::saved::{Error, Shelf};

use crate::catalog::{Card, Cursor, Page, Target};

fn error(failure: Error) -> RequestError {
    match failure {
        Error::Changed => RequestError::Unavailable("主账号已切换，请重新打开片单。".into()),
        Error::Full => RequestError::Unavailable("本机片单已满，请先移除一些视频。".into()),
        _ => RequestError::Retryable("本机片单暂时不可用，请重试。".into()),
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct State {
    pub identity: Identity,
    pub present: bool,
}

impl State {
    pub fn message(self) -> &'static str {
        if self.present {
            "已加入本机片单"
        } else {
            "已从本机片单移除"
        }
    }
}

pub fn state(video: &Bvid) -> Result<State, RequestError> {
    let (identity, present) = Shelf::open()
        .and_then(|s| s.contains(video))
        .map_err(error)?;
    Ok(State { identity, present })
}

fn cover(address: Option<&str>) -> Option<String> {
    let url = app_core::original_image_url(address?)?;
    (app_core::bili_image_host(&url)
        && url.query().is_none()
        && url.fragment().is_none()
        && url.as_str().len() <= 2048)
        .then(|| url.into())
}

pub fn preview(video: &VideoDetail) -> VideoCard {
    VideoCard {
        bvid: video.bvid.clone(),
        title: video.title.clone(),
        owner: video.owner.clone(),
        owner_id: video.owner_id,
        cover: video.cover.clone(),
        duration: video
            .parts
            .iter()
            .try_fold(std::time::Duration::ZERO, |total, p| {
                total.checked_add(p.duration?)
            }),
        views: video.stats.as_ref().and_then(|s| s.views),
    }
}

pub fn set(mut card: VideoCard, identity: Identity, save: bool) -> Result<State, RequestError> {
    card.title = card.title.chars().take(512).collect();
    card.owner = card.owner.chars().take(128).collect();
    card.cover = cover(card.cover.as_deref());
    Shelf::open()
        .and_then(|mut s| s.set(identity, &card, save))
        .map_err(error)?;
    Ok(State {
        identity,
        present: save,
    })
}

pub(super) fn page(keyword: &str, before: Option<u64>) -> Result<(Identity, Page), RequestError> {
    let page = Shelf::open()
        .and_then(|s| s.page(keyword, before))
        .map_err(error)?;
    let items = page
        .items
        .into_iter()
        .map(|card| Card {
            target: Target::Online(VideoLink {
                id: VideoId::Bv(card.bvid),
                part: None,
                start: None,
            }),
            title: card.title,
            owner: card.owner,
            cover: card.cover,
            duration: card.duration,
            views: card.views,
            document: None,
            post: None,
            published: None,
            owner_id: card.owner_id,
            danmaku: None,
            history_key: None,
            progress: None,
            badge: None,
        })
        .collect();
    Ok((
        page.identity,
        Page {
            items,
            next: page.next.map(Cursor::Saved),
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn local_list_keeps_only_public_cover_addresses() {
        assert_eq!(
            cover(Some("//i0.hdslb.com/a.jpg@100w.jpg")).as_deref(),
            Some("https://i0.hdslb.com/a.jpg")
        );
        assert!(cover(Some("https://i0.hdslb.com/a?query=1")).is_none());
        assert!(cover(Some("https://outside.example/a.jpg")).is_none());
        assert!(cover(Some("file:///tmp/a.jpg")).is_none());
    }
}
