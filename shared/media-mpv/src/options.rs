use libmpv2::{Error as MpvError, MpvInitializer, mpv_error};
use media_core::playback::{OutputOptions, stream};

pub const BACKWARD_CACHE_MIB: u16 = 8;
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
    init.set_property("idle", "yes")?;
    init.set_property("keep-open", if live { "no" } else { "yes" })?;
    init.set_property("tls-verify", "yes")?;
    if online {
        init.set_option("stream-lavf-o", "http_proxy=")?;
        init.set_option("demuxer-lavf-o", "http_proxy=")?;
        match init.set_option("curl-enabled", "no") {
            Ok(()) | Err(MpvError::Raw(mpv_error::OptionNotFound)) => {}
            Err(error) => return Err(error),
        }
    }
    init.set_property(
        "network-timeout",
        if live {
            8.0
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
    if gain != 0. {
        match init.set_option("volume-gain", gain) {
            Ok(()) => {}
            Err(MpvError::Raw(mpv_error::OptionNotFound)) => {
                init.set_option(
                    "af",
                    format!("{GAIN_FILTER_LABEL}:volume={gain}dB").as_str(),
                )?;
            }
            Err(error) => return Err(error),
        }
    }
    Ok(())
}
