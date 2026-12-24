//! Read an actual four-way prompt, load the second edge and resolve its
//! playback tracks. No page body, path, media URL or variables are logged.
mod common;

use app_core::{
    interactive::Action,
    streams::{Codec, VideoQualityPreference},
};
use common::{guest, public};
use mobile_client::{catalog, playback::Playback};
use std::time::Duration;

#[test]
#[ignore = "reads the public story graph without starting a player"]
fn public_story() -> Result<(), &'static str> {
    let (_private, app) = guest()?;
    let link = catalog::direct("BV11t411n7EH").ok_or("link")?;
    let detail = public(catalog::detail(&app, link, true))?;
    assert!(detail.video.interactive && detail.history.is_none() && detail.resume.is_none());
    let (number, _) = public(detail.start())?;
    let open = |clip, selection| {
        public(Playback::open(
            &app,
            &detail,
            clip,
            &[Codec::Avc],
            VideoQualityPreference::Automatic,
            selection,
        ))
    };
    let mut root = open(catalog::Clip::from(number), None)?;
    assert!(!public(root.source(Duration::ZERO))?.access.is_limited());
    assert!(root.download_quality().is_none());
    let clip = root.clip().clone();
    let duration = clip.expected(&detail).ok_or("duration")?.as_secs_f64();
    let scene = clip.scene().ok_or("initial scene")?;
    assert!(scene.prompt(duration, duration, false).is_none());
    let prompt = scene
        .prompt(duration - 0.02, duration, true)
        .ok_or("question")?;
    assert_eq!(prompt.action, Action::Wait);
    let buttons = scene
        .buttons(prompt)
        .map(|(index, _)| index)
        .collect::<Vec<_>>();
    assert_eq!(buttons.len(), 4);
    let child = public(clip.follow(&app, prompt, buttons[1]))?;
    assert_ne!(public(clip.cid(&detail))?, public(child.cid(&detail))?);
    assert_eq!(child.expected(&detail), None);
    assert!(child.scene().ok_or("child")?.choose(prompt, 0).is_err());
    let mut next = open(child, Some(root.choices()))?;
    let source = public(next.source(Duration::ZERO))?;
    assert!(!source.access.is_limited() && !source.video.is_empty());
    eprintln!(
        "root options={} next video tracks={}",
        buttons.len(),
        next.quality_count()
    );
    Ok(())
}
