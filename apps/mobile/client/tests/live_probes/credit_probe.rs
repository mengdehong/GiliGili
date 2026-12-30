//! Locate a public episode with official clip boundaries. Log identifiers
//! and times only, never the media address or a platform response.
use crate::common::{guest, public};
use mobile_client::{
    catalog::{self, Browse, Home, Target},
    series,
};

#[test]
#[ignore = "public guest series metadata"]
fn official_boundaries() -> Result<(), &'static str> {
    let (_temp, app) = guest()?;
    let links = if let Ok(key) = std::env::var("GILIGILI_PROBE_EPISODE") {
        vec![series::direct(&key).ok_or("expected ep or ss followed by digits")?]
    } else {
        let page = public(catalog::browse(&app, &Browse::Home(Home::Anime), None))?.page;
        page.items
            .iter()
            .filter_map(|card| match card.target {
                Target::Series(link) => Some(link),
                _ => None,
            })
            .take(3)
            .collect()
    };
    for link in links {
        let season = public(app.viewing_season(link, false, false, None, false))?;
        let ep = match link {
            app_core::pgc::SeasonLink::Episode(id) => public(series::episode(&season, id))?,
            _ => series::selected(&season).ok_or("missing selected episode")?,
        };
        let media = public(series::streams(&app, &season, ep.id))?;
        eprintln!(
            "episode={} restricted={} segments={}",
            ep.id,
            media.access.is_limited(),
            media.pgc_segments.len()
        );
        if !media.access.is_limited() && !media.pgc_segments.is_empty() {
            for part in media.pgc_segments.iter().take(5) {
                eprintln!(
                    "boundary={:?} from={} to={}",
                    part.kind,
                    part.interval.start(),
                    part.interval.end()
                );
            }
            return Ok(());
        }
    }
    Err("no freely playable marked episode in this sample")
}
