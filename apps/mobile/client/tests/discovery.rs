//! Optional guest integration. Do not print queries, authors, URLs or user-entered data.
mod common;

use std::num::NonZeroU32;

use app_core::search::{Category, ContentSort, VideoDuration};
use common::{guest, public};
use mobile_client::{
    catalog::{self, Browse, Target},
    creator,
    search::{self, Query},
};

#[test]
#[ignore = "requires public network access"]
fn discover() -> Result<(), &'static str> {
    let (_roots, app) = guest()?;
    for (category, keyword) in [
        (Category::All, "Rust"),
        (Category::Bangumi, "三体"),
        (Category::Film, "流浪地球"),
        (Category::Live, "游戏"),
        (Category::User, "哔哩哔哩"),
    ] {
        let mut query = Query {
            term: keyword.into(),
            category,
            ..Default::default()
        };
        if category == Category::All {
            query.filters.order = Some(ContentSort::Views);
            query.filters.duration = Some(VideoDuration::UnderTenMinutes);
        }
        let page = public(search::results(&app, &query, NonZeroU32::MIN))?;
        eprintln!(
            "{category:?} items={} more={}",
            page.items.len(),
            page.next.is_some()
        );
        assert!(!page.items.is_empty());
        if category == Category::User {
            let Target::Creator(location) = page.items[0].target else {
                return Err("unexpected creator");
            };
            let uid = location.uid;
            let profile = public(creator::profile(&app, uid))?;
            assert!(profile.uid == uid);
            let uploads = public(catalog::browse(
                &app,
                &Browse::Creator(location.into()),
                None,
            ))?
            .page;
            eprintln!(
                "uploads={} more={}",
                uploads.items.len(),
                uploads.next.is_some()
            );
            if let Some(cursor) = uploads.next {
                let next = public(catalog::browse(
                    &app,
                    &Browse::Creator(location.into()),
                    Some(&cursor),
                ))?
                .page;
                eprintln!("next uploads={}", next.items.len());
                assert!(!next.items.is_empty());
            }
        }
    }
    Ok(())
}
