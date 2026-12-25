//! Exercise local ownership and storage only, using isolated directories.
mod common;
use common::{guest, public};
use mobile_client::{catalog::Browse, creator};
use std::num::NonZeroU64;

#[test]
fn local_and_search_blocks_have_distinct_scopes() -> Result<(), &'static str> {
    let (_dir, app) = guest()?;
    let uid = NonZeroU64::MIN;
    public(creator::hide(&app, uid, " Example\n"))?;
    use app_core::links::{LinkTarget, VideoLink};
    use app_core::search::{SearchItem, SearchKind, SearchPage};
    use mobile_client::blocks::{Scope, filter_search};
    public(Scope::Local.set(&app, uid, true))?;
    let other = NonZeroU64::new(92).ok_or("uid")?;
    let link = VideoLink::parse("BV1B7411m7LV").ok_or("video")?;
    let results = || SearchPage {
        items: [Some(uid), Some(other), None]
            .map(|owner| SearchItem {
                uid: owner,
                title: "search result".into(),
                kind: SearchKind::Article {
                    subtitle: String::new(),
                },
                target: LinkTarget::Video(link.clone()),
                cover: None,
            })
            .into(),
        has_next: true,
    };
    public(Scope::Search.set(&app, other, true))?;
    assert!(!public(creator::blocked(&app))?.contains_key(&other));
    let filtered = public(filter_search(&app, results()))?;
    assert!(filtered.has_next);
    assert_eq!(filtered.items.len(), 2);
    assert!(filtered.items.iter().all(|item| item.uid != Some(other)));
    assert!(filtered.items.iter().any(|item| item.uid.is_none()));
    let mut only_blocked = results();
    only_blocked.items.retain(|item| item.uid == Some(other));
    let empty = public(filter_search(&app, only_blocked))?;
    assert!(empty.items.is_empty() && empty.has_next);
    public(Scope::Search.set(&app, other, false))?;
    assert_eq!(public(filter_search(&app, results()))?.items.len(), 3);
    assert!(Scope::Platform(uid).set(&app, other, true).is_err());
    assert_eq!(
        public(creator::blocked(&app))?
            .get(&uid)
            .map(String::as_str),
        Some("Example · UID 1")
    );
    assert!(Browse::default().filters_creators());
    public(creator::unhide(&app, uid))?;
    assert!(public(creator::blocked(&app))?.is_empty());
    Ok(())
}
