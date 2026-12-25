//! Public video notes. Keep article contents, authors and URLs out of logs.
mod common;
use common::{guest, public};
use mobile_client::{article, catalog};
use std::num::NonZeroU32;
use ui_model::notes::Page;
#[test]
#[ignore = "public guest upload and notes"]
fn guest_video_notes() -> Result<(), &'static str> {
    let (_private, app) = guest()?;
    let query = std::env::var("GILIGILI_NOTES_SAMPLE").unwrap_or_else(|_| "BV1et411b73Z".into());
    let link = catalog::direct(&query).ok_or("upload")?;
    let detail = public(catalog::detail(&app, link, false))?;
    let target = detail.video.target().ok_or("target")?;
    let number = NonZeroU32::MIN;
    let data = Page::new(
        number,
        public(app.video_notes(&target, detail.video.owner_id, number))?,
    );
    eprintln!(
        "notes={} more={}",
        data.notes.len(),
        data.page_choices().next().is_some()
    );
    let note = data.notes.first().ok_or("no public notes")?;
    let doc = public(article::read(&app, note.source.into()))?;
    assert!(!doc.body.blocks.is_empty());
    eprintln!(
        "blocks={} title={}",
        doc.body.blocks.len(),
        !doc.title.is_empty()
    );
    Ok(())
}
