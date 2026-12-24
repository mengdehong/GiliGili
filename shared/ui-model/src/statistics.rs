//! Text shared by the desktop, Android and TV playback reports. These
//! helpers take only track metadata and counters, never signed media URLs.
use media_core::playback::{AudioStreamInfo, DynamicRange, PlaybackStats, VideoColor, VideoStreamInfo};

pub const AUDIO_TITLE: &str = "音频统计信息";
pub const UNKNOWN: &str = "未报告";

pub fn title(audio_only: bool) -> &'static str {
    if audio_only {
        AUDIO_TITLE
    } else {
        "视频统计信息"
    }
}

pub fn video_summary(video: &VideoStreamInfo, stats: &PlaybackStats) -> String {
    join([
        video.resolution.map(|[width, height]| format!("{width}×{height}")),
        video.codec.as_deref().map(codec_name).map(str::to_owned),
        stats
            .video_bitrate
            .map(|bps| format!("{:.1} Mbps", bps as f64 / 1_000_000.)),
    ])
}

pub fn audio_summary(audio: &AudioStreamInfo, stats: &PlaybackStats) -> String {
    join([
        audio.codec.as_deref().map(codec_name).map(str::to_owned),
        audio.sample_rate.map(sample_rate),
        channels(audio),
        stats
            .audio_bitrate
            .map(|bps| format!("{:.0} kbps", bps as f64 / 1_000.)),
    ])
}

pub fn frame_rate(render: Option<f64>, source: Option<f64>) -> String {
    if render.is_none() && source.is_none() {
        return UNKNOWN.to_owned();
    }
    let render = render.map_or_else(|| "—".to_owned(), |fps| format!("{fps:.1}"));
    let source = source.map_or_else(|| "—".to_owned(), source_fps);
    format!("{render} / {source} fps")
}

pub fn source_fps(fps: f64) -> String {
    format!("{fps:.3}")
        .trim_end_matches('0')
        .trim_end_matches('.')
        .to_owned()
}

pub fn color_summary(color: &VideoColor) -> String {
    join([
        color
            .primaries
            .as_deref()
            .map(|value| match value {
                "bt.709" => "BT.709",
                "bt.2020" => "BT.2020",
                "dci-p3" => "DCI-P3",
                "display-p3" => "Display P3",
                other => other,
            })
            .map(str::to_owned),
        color.bit_depth.map(|bits| format!("{bits}-bit")),
        color.dynamic_range.as_ref().map(|range| match range {
            DynamicRange::Sdr => "SDR".to_owned(),
            DynamicRange::Pq => "HDR (PQ)".to_owned(),
            DynamicRange::Hlg => "HLG".to_owned(),
            DynamicRange::Hdr10 => "HDR10".to_owned(),
            DynamicRange::DolbyVision { profile, .. } => format!("Dolby Vision P{profile}"),
        }),
    ])
}

fn codec_name(codec: &str) -> &str {
    match codec {
        "h264" => "H.264 (AVC)",
        "hevc" => "H.265 (HEVC)",
        "av1" => "AV1",
        "vp9" => "VP9",
        "aac" => "AAC",
        "ac3" => "AC-3",
        "eac3" => "E-AC-3",
        "flac" => "FLAC",
        "opus" => "Opus",
        other => other,
    }
}

fn sample_rate(hz: u32) -> String {
    let khz = f64::from(hz) / 1_000.;
    format!("{khz} kHz")
}

fn channels(audio: &AudioStreamInfo) -> Option<String> {
    if let Some(layout) = audio.channels.as_deref() {
        let layout = layout.split_once('(').map_or(layout, |(base, _)| base);
        match layout {
            "mono" => return Some("1.0ch".to_owned()),
            "stereo" => return Some("2.0ch".to_owned()),
            layout
                if layout.split_once('.').is_some_and(|(main, lfe)| {
                    main.parse::<u8>().is_ok() && lfe.parse::<u8>().is_ok()
                }) =>
            {
                return Some(format!("{layout}ch"));
            }
            _ => {}
        }
    }
    audio.channel_count.map(|count| format!("{count}ch"))
}

pub fn buffer_summary(stats: &PlaybackStats) -> String {
    let buffer = match (stats.buffer_seconds, stats.buffer_bytes) {
        (Some(seconds), Some(bytes)) => {
            Some(format!("{seconds:.1} 秒 ({:.1} MiB)", bytes as f64 / 1_048_576.))
        }
        (Some(seconds), None) => Some(format!("{seconds:.1} 秒")),
        (None, Some(bytes)) => Some(format!("{:.1} MiB", bytes as f64 / 1_048_576.)),
        (None, None) => None,
    };
    join([
        buffer,
        stats.input_bytes_per_second.map(|bytes| {
            if (1..100_000).contains(&bytes) {
                format!("{:.1} kB/s", bytes as f64 / 1_000.)
            } else {
                format!("{:.1} MB/s", bytes as f64 / 1_000_000.)
            }
        }),
    ])
}

fn join(parts: impl IntoIterator<Item = Option<String>>) -> String {
    let parts = parts.into_iter().flatten().collect::<Vec<_>>();
    if parts.is_empty() {
        UNKNOWN.to_owned()
    } else {
        parts.join(" · ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn absent_data_is_distinct_from_an_empty_buffer() {
        let mut stats = PlaybackStats::default();
        assert_eq!(buffer_summary(&stats), UNKNOWN);
        assert_eq!(audio_summary(&AudioStreamInfo::default(), &stats), UNKNOWN);
        assert_eq!(video_summary(&VideoStreamInfo::default(), &stats), UNKNOWN);
        stats.buffer_seconds = Some(0.);
        assert_eq!(buffer_summary(&stats), "0.0 秒");
    }

    #[test]
    fn track_metadata_does_not_assume_measured_frame_rate() {
        let video = VideoStreamInfo {
            resolution: Some([1920, 1080]),
            source_fps: Some(24_000. / 1001.),
            codec: Some("h264".into()),
            ..Default::default()
        };
        let audio = AudioStreamInfo {
            codec: Some("aac".into()),
            sample_rate: Some(44100),
            channel_count: Some(2),
            ..Default::default()
        };
        let stats = PlaybackStats {
            video_bitrate: Some(2_500_000),
            ..Default::default()
        };
        assert_eq!(video_summary(&video, &stats), "1920×1080 · H.264 (AVC) · 2.5 Mbps");
        assert_eq!(audio_summary(&audio, &stats), "AAC · 44.1 kHz · 2ch");
        assert_eq!(frame_rate(None, video.source_fps), "— / 23.976 fps");
    }
}
