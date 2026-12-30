use libmpv2::{Error as MpvError, MpvInitializer, mpv_error};
use media_core::playback::{OutputOptions, RenderPrecision, stream};

pub const BACKWARD_CACHE_MIB: u16 = 32;
pub(crate) const GAIN_FILTER_LABEL: &str = "@gili-gain";

pub fn configure(
    init: &MpvInitializer,
    output: &OutputOptions,
    user_agent: &str,
    online: bool,
    live: bool,
    gain: f64,
) -> libmpv2::Result<()> {
    init.set_property("config", "no")?;
    init.set_property("force-window", "no")?;
    init.set_property("osd-level", 0_i64)?;
    for name in [
        "osc",
        "ytdl",
        "load-scripts",
        "load-stats-overlay",
        "load-console",
        "load-auto-profiles",
        "load-select",
        "load-positioning",
        "load-commands",
        "load-context-menu",
        "input-default-bindings",
        "osd-bar",
    ] {
        match init.set_option(name, "no") {
            Ok(()) | Err(MpvError::Raw(mpv_error::OptionNotFound)) => {}
            Err(error) => return Err(error),
        }
    }
    init.set_option("sub-auto", "no")?;
    init.set_option("sub-visibility", false)?;
    init.set_option("sid", "no")?;
    for name in ["secondary-sub-visibility", "secondary-sid"] {
        match init.set_option(name, "no") {
            Ok(()) | Err(MpvError::Raw(mpv_error::OptionNotFound)) => {}
            Err(error) => return Err(error),
        }
    }
    init.set_property("idle", "yes")?;
    init.set_property("keep-open", if live { "no" } else { "yes" })?;
    init.set_property("tls-verify", "yes")?;
    if online {
        init.set_option("stream-lavf-o", "http_proxy=")?;
        init.set_option("demuxer-lavf-o", "http_proxy=")?;
        if live {
            for (name, value) in [
                ("demuxer-lavf-probesize", "262144"),
                ("demuxer-lavf-analyzeduration", "0.5"),
                ("cache-pause-wait", "0.2"),
            ] {
                match init.set_option(name, value) {
                    Ok(()) | Err(MpvError::Raw(mpv_error::OptionNotFound)) => {}
                    Err(error) => return Err(error),
                }
            }
        }
        match init.set_option("curl-enabled", "no") {
            Ok(()) | Err(MpvError::Raw(mpv_error::OptionNotFound)) => {}
            Err(error) => return Err(error),
        }
    }
    init.set_property(
        "network-timeout",
        if live {
            4.0
        } else {
            stream::VOD_TIMEOUT.as_secs_f64()
        },
    )?;
    init.set_property("audio-client-name", "GiliGili")?;
    init.set_property("user-agent", user_agent)?;
    init.set_option("volume-max", f64::from(output.volume.limit))?;
    init.set_property("video-sync", "audio")?;
    let size = format!("{}MiB", output.buffer.mib);
    init.set_option("demuxer-max-bytes", size.as_str())?;
    let backwards = format!("{}MiB", output.buffer.mib.min(BACKWARD_CACHE_MIB));
    init.set_option("demuxer-max-back-bytes", if live { "0" } else { backwards.as_str() })?;
    init.set_option("demuxer-donate-buffer", "no")?;
    init.set_option("cache-secs", f64::from(output.buffer.seconds))?;
    if let Some(frames) = output.hardware_frames {
        match init.set_option("hwdec-extra-frames", u16::from(frames).to_string().as_str()) {
            Ok(()) | Err(MpvError::Raw(mpv_error::OptionNotFound)) => {}
            Err(error) => return Err(error),
        }
    }
    if let Some(format) = match output.render_precision {
        RenderPrecision::Auto => None,
        RenderPrecision::TenBit if cfg!(target_os = "linux") => Some("rgb10a2"),
        RenderPrecision::TenBit => Some("rgb10_a2"),
        RenderPrecision::EightBit => Some("rgba8"),
    } {
        match init.set_option("fbo-format", format) {
            Ok(()) | Err(MpvError::Raw(mpv_error::OptionNotFound)) => {}
            Err(error) => return Err(error),
        }
    }
    if online {
        init.set_option("cache", "yes")?;
        if !live && output.buffer.seconds >= 8 {
            let threshold = f64::from(output.buffer.seconds) * 0.75;
            match init.set_option("demuxer-hysteresis-secs", threshold) {
                Ok(()) | Err(MpvError::Raw(mpv_error::OptionNotFound)) => {}
                Err(error) => return Err(error),
            }
        }
    }
    let audio_delay_ms = media_core::playback::clamp_audio_delay_ms(output.audio_delay_ms);
    if audio_delay_ms != 0 {
        init.set_option("audio-delay", f64::from(audio_delay_ms) / 1000.)?;
    }
    if gain != 0. {
        match init.set_option("volume-gain", gain) {
            Ok(()) => {}
            Err(MpvError::Raw(mpv_error::OptionNotFound)) => {
                init.set_option("af", format!("{GAIN_FILTER_LABEL}:volume={gain}dB").as_str())?;
            }
            Err(error) => return Err(error),
        }
    }
    Ok(())
}
