//! Opt-in probes. Never use a platform profile or print addresses, responses or account data.
mod common;

use common::{guest, public};
use mobile_client::live;
use std::num::NonZeroU32;

#[test]
#[ignore = "requires public network access"]
fn live_directory() -> Result<(), &'static str> {
    let (_roots, app) = guest()?;
    let areas = public(live::areas(&app))?;
    let area = areas.first().unwrap();
    let category = public(live::page(
        &app,
        live::Browse::Area {
            parent: area.id,
            child: area.children.first().map(|part| part.id),
        },
        NonZeroU32::MIN,
    ))?;
    let page = public(live::page(&app, live::Browse::Hot, NonZeroU32::MIN))?;
    eprintln!(
        "areas={} featured={} category={}",
        areas.len(),
        page.rooms.len(),
        category.rooms.len()
    );
    let card = page.rooms.iter().find(|card| card.live).unwrap();
    let room = public(live::room(
        &app,
        card.room,
        live::Quality::default(),
        &[
            app_core::streams::Codec::Avc,
            app_core::streams::Codec::Hevc,
        ],
        true,
    ))?;
    let Some(media) = room.playback else {
        eprintln!("room offline");
        return Ok(());
    };
    eprintln!(
        "quality={} choices={}",
        media.quality(),
        media.qualities().len()
    );
    assert!(!media.transports().is_empty());
    for transport in media.transports() {
        let source = public(media.source(transport))?;
        let known_cdn = source
            .urls
            .iter()
            .filter(|u| {
                app_core::https_url(u)
                    .and_then(|url| {
                        url.host_str().map(|name| {
                            name.ends_with(".bilivideo.com") || name.ends_with(".bilivideo.cn")
                        })
                    })
                    .unwrap_or_default()
            })
            .count();
        eprintln!(
            "{transport:?} sources={} known_cdn={known_cdn}",
            source.urls.len()
        );
        assert!(source.urls.len() <= 4);
    }
    Ok(())
}
