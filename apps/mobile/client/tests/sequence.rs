//! Public sample indices and counts only. The directory rotates, so no
//! particular title, chapter or collection is required to exist.
mod common;

use std::num::NonZeroU32;

use common::{guest, public};
use mobile_client::{
    catalog::{self, Browse, Home, Target},
    playlist::Queue,
    timeline::Timeline,
};

#[test]
#[ignore = "reads public upload and episode metadata in an isolated guest profile"]
fn identities_and_neighbors_in_guest_catalogs() -> Result<(), &'static str> {
    let (_dir, app) = guest()?;
    let page = public(catalog::browse(&app, &Browse::Home(Home::Popular), None))?.page;
    let mut uploads = 0;
    let mut collections = 0;
    let mut chapters = 0;
    for (index, card) in page.items.iter().take(7).enumerate() {
        let Target::Online(link) = &card.target else {
            continue;
        };
        let Ok(data) = catalog::detail(&app, link.clone(), false) else {
            continue;
        };
        let Ok((part, _)) = data.start() else {
            continue;
        };
        let found = Timeline::new(&data, part)
            .and_then(|t| t.chapters(&app))
            .unwrap_or_default()
            .len();
        let entries = data
            .video
            .collection
            .as_ref()
            .map_or(0, |c| c.episodes.len());
        eprintln!(
            "popular={index} parts={} chapters={found} collection={entries}",
            data.video.parts.len()
        );
        if let Some(collection) = data
            .video
            .collection
            .as_ref()
            .filter(|c| c.episodes.len() > 1)
        {
            let queue = Queue::collection(collection, data.collection_history.continuation())
                .ok_or("collection queue")?;
            assert_eq!(queue.list().current_index(), 0);
            assert_eq!(queue.list().next_index(), Some(1));
            if let Some(position) = data.collection_index(part) {
                assert!(position < entries);
            }
            collections += 1;
        }
        uploads += 1;
        chapters += found;
        if chapters > 0 && collections > 0 {
            break;
        }
    }
    assert!(uploads > 0);
    let anime = public(catalog::browse(&app, &Browse::Home(Home::Anime), None))?.page;
    let mut works = 0;
    for (index, card) in anime.items.iter().take(3).enumerate() {
        let Target::Series(link) = card.target else {
            continue;
        };
        let Ok(data) = catalog::season(&app, link, None, false) else {
            continue;
        };
        let series = data.series().ok_or("season missing")?;
        assert_eq!(
            series.episode(series.active_index()).unwrap().id,
            series.selected
        );
        let next = data.adjacent(NonZeroU32::MIN, true, true).is_some();
        if next {
            assert!(data.adjacent(NonZeroU32::MIN, true, false).is_some());
        }
        eprintln!(
            "anime={index} works={} sections={} episodes={} next_auto={next}",
            series.info.seasons.len(),
            series.info.sections.len(),
            series.len()
        );
        works += 1;
        if next {
            break;
        }
    }
    assert!(works > 0);
    Ok(())
}
