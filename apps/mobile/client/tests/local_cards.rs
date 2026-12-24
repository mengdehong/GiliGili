//! Exercise local ownership and storage only, using isolated directories.
mod common;
use app_core::{VideoCard, accounts::Identity, links::Bvid};
use common::{guest, public};
use mobile_client::{
    catalog::{self, Browse},
    creator, saved,
};
use std::num::NonZeroU64;

#[test]
fn blocked_creators_and_saved_membership_have_distinct_scopes() -> Result<(), &'static str> {
    let (_dir, app) = guest()?;
    let uid = NonZeroU64::MIN;
    let card = VideoCard {
        bvid: Bvid::parse("BV1B7411m7LV").ok_or("id")?,
        title: "Public example".into(),
        owner: "Example".into(),
        owner_id: Some(uid),
        cover: Some("https://i0.hdslb.com/bfs/archive/cover.jpg?token=discarded".into()),
        duration: None,
        views: Some(20),
    };
    assert!(saved::set(card.clone(), Identity::Saved(uid), true).is_err());
    assert!(!public(saved::state(&card.bvid))?.present);
    public(saved::set(card.clone(), Identity::Guest, true))?;
    public(creator::hide(&app, uid, " Example\n"))?;
    assert_eq!(
        public(creator::blocked(&app))?
            .get(&uid)
            .map(String::as_str),
        Some("Example · UID 1")
    );
    let shelf = Browse::Saved(String::new());
    assert!(!shelf.filters_creators());
    assert!(Browse::default().filters_creators());
    let list = public(catalog::browse(&app, &shelf, None))?.page;
    assert_eq!(list.items.len(), 1);
    let item = list.items[0].preview().ok_or("preview")?;
    assert!(item.cover.is_none());
    assert_eq!(item.owner_id, card.owner_id);
    assert_eq!(item.bvid, card.bvid);
    public(creator::unhide(&app, uid))?;
    assert!(public(creator::blocked(&app))?.is_empty());
    assert!(public(saved::state(&card.bvid))?.present);
    let removed = public(saved::set(item, Identity::Guest, false))?;
    assert!(!removed.present);
    assert!(
        public(catalog::browse(&app, &shelf, None))?
            .page
            .items
            .is_empty()
    );
    Ok(())
}
