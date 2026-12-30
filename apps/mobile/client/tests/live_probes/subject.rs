//! Public sample, in-memory masks only. Never log media links or responses.

use crate::common::{guest, public};
use mobile_client::{
    catalog::{self, Target},
    incoming::{self, Incoming},
    subjects::Subjects,
};

#[test]
#[ignore = "uses public video metadata and an optional subject track"]
fn guest_subjects() -> Result<(), &'static str> {
    let (_dir, app) = guest()?;
    let Some(Incoming::Content(Target::Online(link))) = incoming::parse("BV1GJ411x7h7") else {
        return Err("source");
    };
    let detail = public(catalog::detail(&app, link, false))?;
    let (part, _) = public(detail.start())?;
    let data =
        public(Subjects::open(&app, &detail, part, 12_000))?.ok_or("no public subject track")?;
    assert!(data.covers(12_000));
    // Exercise the native contract using fitted picture bounds. A fixed
    // test rectangle covering the picture must hit the annotated subject.
    let mut batch = [0.; 34];
    batch[..9].copy_from_slice(&[2., data.key() as f64, 12_000., 19_000., 0., 0., 1., 0., 1.]);
    assert!(danmaku_core::batch::plan(&mut batch));
    assert!(batch[2] >= 2.);
    eprintln!("visible_subject_intervals={}", batch[2] / 2.);
    let later = data.advance(45_000);
    assert!(later.covers(45_000));
    assert_ne!(later.key(), data.key());
    drop(data);
    assert!(!danmaku_core::batch::plan(&mut batch));
    Ok(())
}
