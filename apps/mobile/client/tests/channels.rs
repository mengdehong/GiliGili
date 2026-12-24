//! Public online checks. The probe never persists pages or records media addresses.
mod common;

use app_core::{
    feed::RankCategory,
    pgc_browse::{FilmCategory, IndexCategory},
};
use common::{guest, public};
use mobile_client::{
    catalog::{self, Browse, Channel, channels},
    series,
};
use std::sync::Arc;

#[test]
#[ignore = "requires the public catalog"]
fn directories_and_paged_indexes() -> Result<(), &'static str> {
    let (_root, app) = guest()?;
    let open =
        |channel| public(catalog::browse(&app, &Browse::Channel(channel), None)).map(|p| p.page);
    let rank = open(Channel::Rank(RankCategory::Tech))?;
    assert!(!rank.items.is_empty() && rank.next.is_none());
    eprintln!("rank items={}", rank.items.len());
    let days = public(channels::schedule(&app))?;
    let episodes: usize = days.iter().map(|day| day.page.items.len()).sum();
    eprintln!("days={} scheduled={episodes}", days.len());
    assert!(episodes > 0);
    for (i, category) in [
        IndexCategory::Anime,
        IndexCategory::Film(FilmCategory::Movie),
    ]
    .into_iter()
    .enumerate()
    {
        let mut filters = public(series::index_filters(&app, category))?;
        let groups = filters.groups().len();
        let field = filters
            .groups()
            .iter()
            .position(|field| field.options().count() > 1)
            .ok_or("no options")?;
        assert!(filters.select(field, 1));
        let channel = Channel::Index(category, Arc::new(filters));
        let first = open(channel.clone())?;
        let cursor = first.next.as_ref().ok_or("no continuation")?;
        let second = public(catalog::browse(
            &app,
            &Browse::Channel(channel),
            Some(cursor),
        ))?
        .page;
        eprintln!(
            "index={i} filters={groups} first={} next={}",
            first.items.len(),
            second.items.len()
        );
        assert!(!first.items.is_empty() && !second.items.is_empty());
    }
    let issues = public(channels::issues(&app))?;
    assert!(
        issues
            .windows(2)
            .all(|pair| pair[0].number > pair[1].number)
    );
    eprintln!("issues={}", issues.len());
    let selected = issues.get(1).ok_or("no previous issue")?.clone();
    let page = open(Channel::Weekly(selected))?;
    assert!(!page.items.is_empty() && page.next.is_none());
    eprintln!("issues={} previous={}", issues.len(), page.items.len());
    Ok(())
}
