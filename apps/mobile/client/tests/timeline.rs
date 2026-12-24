//! Optional probe of one public video in an isolated guest root.
mod common;

use std::num::NonZeroU32;

use common::{guest, public};
use mobile_client::{
    catalog::{self, Browse, Home, Target},
    timeline::{self, Timeline},
};

#[test]
#[ignore = "requires public chapter, heat and storyboard services"]
fn reads_guest_timeline_and_decodes_one_sheet() -> Result<(), &'static str> {
    let (_roots, app) = guest()?;
    let page = public(catalog::browse(&app, &Browse::Home(Home::Popular), None))?.page;
    let link = page
        .items
        .into_iter()
        .find_map(|card| match card.target {
            Target::Online(link) => Some(link),
            _ => None,
        })
        .ok_or("no public video")?;
    let detail = public(catalog::detail(&app, link, false))?;
    let timeline = public(Timeline::new(&detail, NonZeroU32::MIN))?;
    let chapters = public(timeline.chapters(&app))?;
    let heat = public(timeline.heat(&app))?;
    let board =
        public(timeline.storyboard(&app))?.ok_or("storyboard unavailable for this sample")?;
    let frame = board
        .frame_at(0.)
        .ok_or("storyboard has no usable first sheet")?;
    let sheet = public(timeline::decode_sheet(&app, frame.sheet, board.grid()))?;
    assert_eq!(
        sheet.rgba.len(),
        sheet.width as usize * sheet.height as usize * 4
    );
    eprintln!(
        "chapters={} heat_points={} sheet_width={} sheet_height={} rgba_bytes={}",
        chapters.len(),
        heat.as_ref().map_or(0, |heat| heat.points().len()),
        sheet.width,
        sheet.height,
        sheet.rgba.len()
    );
    Ok(())
}
