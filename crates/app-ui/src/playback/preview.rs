use std::io;

use gpui_kit::{App, Window};
use media_core::{
    playback::{Mode, Options, Player, Start, SuperResolution, Updates, VideoOptions},
    source::Source,
};

use crate::{application, playback_backend, preferences::media::MediaPrefs};

pub(crate) fn start_muted_preview(
    source: Source,
    title: String,
    mode: Mode,
    [width, height]: [f32; 2],
    prefs: &MediaPrefs,
    window: &Window,
    cx: &App,
) -> io::Result<(Box<dyn Player>, Updates)> {
    let mut output = prefs.output(matches!(mode, Mode::Live { .. }), SuperResolution::Off);
    output.volume.level = 0;
    let options = Options {
        start: Start::default(),
        mode,
        video: VideoOptions::default(),
        output,
        target: window.video_target(),
        startup_trace: None,
    };
    let (player, updates) = playback_backend(cx).start(
        source,
        title,
        options,
        application(cx).catalog().user_agent(),
    )?;
    player.audio_gate().set_muted(true);
    player.resize(width, height, window.scale_factor());
    Ok((player, updates))
}
