//! Inspect real options without starting a transfer or retaining any media.
mod common;

use common::{guest, public};
use mobile_client::{
    catalog::{self, Target},
    downloads::{Downloads, Field},
    search::{self, Query},
};
use std::num::NonZeroU32;

#[test]
#[ignore = "uses the guest catalog and download permissions"]
fn prepare_public_catalog_without_submitting() -> Result<(), &'static str> {
    let (_root, app) = guest()?;
    let downloads = public(Downloads::open(app.clone()))?;
    public(downloads.set_foreground(true))?;
    let query = Query {
        term: "Rust".into(),
        ..Default::default()
    };
    let results = public(search::results(&app, &query, NonZeroU32::MIN))?;
    let mut prepared = 0;
    for card in results.items.iter().take(3) {
        let Target::Online(link) = &card.target else {
            continue;
        };
        let detail = public(catalog::detail(&app, link.clone(), false))?;
        let (part, _) = public(detail.start())?;
        let mut selection = public(downloads.selection(&detail, part, (16, Some(30280))))?;
        let initial = selection.visible();
        let scopes = selection.choices(Field::Group).0.len();
        let video = selection.choices(Field::Quality).0.len();
        let audio = selection.choices(Field::Audio).0.len();
        eprintln!(
            "visible={initial} scopes={scopes} video={video} audio={audio} size={}",
            selection.current_bytes().is_some()
        );
        if selection.count() != 1 || video == 0 || selection.current_index().is_none() {
            return Err("no current item");
        }
        selection.batch()?;
        selection.select_all();
        let total = selection.count();
        selection.clear();
        selection.only_current();
        if selection.count() != 1 {
            return Err("current selection not restored");
        }
        prepared += 1;
        if total > 1 {
            break;
        }
    }
    public(downloads.set_foreground(false))?;
    if !public(downloads.snapshot(""))?.rows.is_empty() {
        return Err("preparing started a transfer");
    }
    if prepared == 0 {
        return Err("no uploads");
    }
    Ok(())
}
