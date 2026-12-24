//! Bounded guest reads. No profile names, cursors or titles are printed.
mod common;

use app_core::RequestError;
use common::{guest, public};
use mobile_client::{
    catalog::{self, Browse, Home, Target},
    creator::{self, Location, Query, Shelf},
};

#[test]
#[ignore = "requires guest discovery and public creator catalogs"]
fn creator_shelves_and_nested_collection() -> Result<(), &'static str> {
    let (_dir, app) = guest()?;
    let popular = public(catalog::browse(&app, &Browse::Home(Home::Popular), None))?.page;
    let link = popular
        .items
        .into_iter()
        .find_map(|item| {
            if let Target::Online(link) = item.target {
                Some(link)
            } else {
                None
            }
        })
        .ok_or("upload")?;
    let data = public(catalog::detail(&app, link, false))?;
    let uid = data.video.owner_id.ok_or("owner")?;
    let profile = public(creator::profile(&app, uid))?;
    assert!(profile.uid == uid);
    eprintln!(
        "profile tabs={} previews={}",
        profile.tabs.len(),
        profile.previews.len()
    );
    let mut count = 0;
    for shelf in Shelf::MAIN {
        let query = Query::from(Location { uid, shelf });
        let result = creator::page(&app, &query, None);
        let page = match result {
            Ok(page) => page,
            Err(err) => {
                eprintln!("shelf={shelf:?} status={}", err.diagnostic());
                if matches!(err, RequestError::Cooldown { .. }) {
                    break;
                }
                continue;
            }
        };
        let images = page.items.iter().filter(|c| c.cover.is_some()).count();
        eprintln!(
            "shelf={shelf:?} items={} covers={images} more={}",
            page.items.len(),
            page.next.is_some()
        );
        count += page.items.len();
        if shelf == Shelf::Collections
            && let Some(Target::Creator(folder)) = page.items.first().map(|c| &c.target)
        {
            assert!(folder.uid == uid && matches!(folder.shelf, Shelf::List(_)));
            let list = public(creator::page(&app, &Query::from(*folder), None))?;
            eprintln!(
                "first_collection videos={} more={}",
                list.items
                    .iter()
                    .filter(|c| matches!(c.target, Target::Online(_)))
                    .count(),
                list.next.is_some()
            );
        }
    }
    if count == 0 {
        return Err("no readable shelf");
    }
    Ok(())
}
