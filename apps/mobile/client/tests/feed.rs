//! Fetch public home listings through the same reader as GPUI. No account
//! writes, media resolution, page bodies or search terms enter the report.
mod common;
use app_core::feed::{Source, preferences::FeedPrefs};
use common::{guest, public};
use mobile_client::catalog::{self, Browse, Home};

#[test]
#[ignore = "requires the public recommendation services"]
fn public_sources_and_filters() -> Result<(), &'static str> {
    let (_temporary, app) = guest()?;
    let home = Browse::Home(Home::Recommended);
    let mut unavailable = false;
    for source in [Source::Web, Source::Desktop, Source::App] {
        let mut prefs = FeedPrefs {
            source: Some(source),
            ..FeedPrefs::default()
        };
        let check = || {
            let first = public(catalog::browse_with_feed(&app, &home, None, &prefs))?.page;
            let cursor = first.next.as_ref().ok_or("no continuation")?;
            let next = public(catalog::browse_with_feed(&app, &home, Some(cursor), &prefs))?.page;
            if first.items.is_empty() || next.items.is_empty() || next.next.as_ref() == Some(cursor)
            {
                return Err("no additional playable cards");
            }
            Ok((first.items.len(), next.items.len()))
        };
        let (first, next) = match check() {
            Ok(counts) => counts,
            Err(reason) => {
                eprintln!("source={source:?} unavailable={reason}");
                unavailable = true;
                continue;
            }
        };
        prefs.filters.title_pattern = Some("(?s).*".to_owned().try_into().map_err(|_| "rule")?);
        prefs.filters.exempt_followed = false;
        let filtered = public(catalog::browse_with_feed(&app, &home, None, &prefs))?.page;
        assert!(filtered.items.is_empty() && filtered.next.is_some());
        eprintln!("source={source:?} first={first} next={next} filtered=0");
    }
    if unavailable {
        return Err("one or more sources unavailable");
    }
    Ok(())
}
