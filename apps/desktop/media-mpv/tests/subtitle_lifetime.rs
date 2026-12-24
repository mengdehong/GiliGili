use std::fs;

use media_core::playback::Backend;
use media_mpv::MpvBackend;

#[test]
fn prepared_subtitle_lives_until_the_last_playback_handle_is_dropped() {
    let vtt = "WEBVTT\n\n00:00:00.000 --> 00:00:01.000\nGiliGili\n";
    let selected = MpvBackend::default().prepare_vtt(vtt).unwrap();
    let path = selected.path().to_owned();
    let playing = selected.clone();

    drop(selected);
    assert_eq!(fs::read_to_string(playing.path()).unwrap(), vtt);

    drop(playing);
    assert!(!path.try_exists().unwrap());
}
