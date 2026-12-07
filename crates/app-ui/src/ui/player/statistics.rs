use std::fmt::Write as _;

use gpui_kit::{Div, div, prelude::*, px, rgb};
use media_core::playback::{
    AudioStreamInfo, DynamicRange, HardwareDecoder, PlaybackInfo, PlaybackStats, Status, VideoColor,
};

use crate::ui::{Palette, tabular_numbers};

pub(crate) const WIDTH: f32 = 360.;
const KEY_WIDTH: f32 = 84.;
const UNKNOWN: &str = "未报告";

pub(crate) fn body(status: Option<&Status>, media_id: Option<String>, palette: Palette) -> Div {
    let body = div().text_size(px(12.)).line_height(px(18.));
    match report(status, media_id) {
        Some(groups) => body.children(groups.into_iter().filter(|group| !group.is_empty()).map(
            |group| {
                div()
                    .px_2()
                    .py_1()
                    .border_t_1()
                    .border_color(rgb(palette.border))
                    .children(group.into_iter().map(|row| row.render(palette)))
            },
        )),
        None => body.px_2().py_1().text_color(rgb(palette.muted)).child(
            if status
                .is_some_and(|status| matches!(status.phase, media_core::playback::Phase::Loading))
            {
                "正在读取播放信息…"
            } else {
                "暂无播放统计"
            },
        ),
    }
}

pub(crate) fn changed(previous: &Status, current: &Status) -> bool {
    report(Some(previous), None) != report(Some(current), None)
}

pub(crate) fn copy_text(status: &Status, media_id: Option<String>) -> Option<String> {
    let groups = report(Some(status), media_id)?;
    let info = status.info.as_deref()?;
    let mut text = String::from("视频统计信息\n");
    for row in groups.into_iter().flatten() {
        let _ = write!(text, "\n{}  {}", row.key, row.value);
        if let Some(drops) = row.drops {
            let _ = write!(text, " · {}", drops.label);
        }
    }

    for (label, endpoint) in [
        ("视频 CDN URL", &info.video_cdn),
        ("音频 CDN URL", &info.audio_cdn),
    ] {
        write_field(
            &mut text,
            label,
            endpoint.as_ref().map(|cdn| cdn.url.as_str()),
        );
    }
    if let Some(video) = &info.video {
        write_field(&mut text, "视频编码标识", video.codec.as_deref());
        write_field(&mut text, "视频解码器", video.decoder.as_deref());
        write_field(
            &mut text,
            "硬解配置",
            video.hardware_decoder_mode.as_deref(),
        );
        write_field(&mut text, "源像素格式", video.color.pixel_format.as_deref());
        write_field(&mut text, "色彩矩阵", video.color.matrix.as_deref());
        write_field(&mut text, "传递函数", video.color.transfer.as_deref());
        if let Some(DynamicRange::DolbyVision {
            level: Some(level), ..
        }) = video.color.dynamic_range
        {
            let _ = write!(text, "\nDolby Vision Level  {level}");
        }
        for (label, count) in [
            ("mpv 解码丢帧", status.stats.decoder_dropped_frames),
            ("mpv 输出丢帧", status.stats.output_dropped_frames),
        ] {
            write_field(
                &mut text,
                label,
                count.map(|value| value.to_string()).as_deref(),
            );
        }
        text.push_str("\n帧率口径  播放器交付 / 片源");
    }
    if let Some(audio) = &info.audio {
        write_field(&mut text, "音频声道布局", audio.channels.as_deref());
    }
    Some(text)
}

fn write_field(text: &mut String, label: &str, field: Option<&str>) {
    if let Some(value) = field {
        let _ = write!(text, "\n{label}  {value}");
    }
}

fn report(status: Option<&Status>, media_id: Option<String>) -> Option<[Vec<Row>; 3]> {
    let status = status?;
    let info = status.info.as_deref()?;
    let stats = &status.stats;
    let video = info.video.as_ref().map_or_else(Vec::new, |video| {
        let mut rows = vec![
            Row::new(
                "视频流",
                join([
                    video
                        .resolution
                        .map(|[width, height]| format!("{width}×{height}")),
                    video.codec.as_deref().map(codec_name).map(str::to_owned),
                    stats
                        .video_bitrate
                        .map(|bps| format!("{:.1} Mbps", bps as f64 / 1_000_000.)),
                ]),
            ),
            Row {
                key: "帧率与掉帧",
                value: frame_rate(stats.render_fps, video.source_fps),
                drops: drop_count(stats),
            },
            Row::new("色彩空间", color_summary(&video.color)),
            Row::new(
                "解码方式",
                video.hardware_decoder.as_ref().map_or_else(
                    || UNKNOWN.to_owned(),
                    |decoder| match decoder {
                        HardwareDecoder::Software => "软解 (lavc)".to_owned(),
                        HardwareDecoder::Hardware(name) => format!("{} (硬解)", decoder_name(name)),
                    },
                ),
            ),
        ];
        if status.super_resolution != media_core::playback::SuperResolution::Off {
            rows.push(Row::new("超分辨率", status.super_resolution.label()));
        }
        rows
    });
    let audio = info.audio.as_ref().map_or_else(Vec::new, |audio| {
        let mut rows = vec![Row::new(
            "音频流",
            join([
                audio.codec.as_deref().map(codec_name).map(str::to_owned),
                audio.sample_rate.map(sample_rate),
                channels(audio),
                stats
                    .audio_bitrate
                    .map(|bps| format!("{:.0} kbps", bps as f64 / 1_000.)),
            ]),
        )];
        if info.video.is_some() {
            rows.push(Row::new(
                "音画偏移",
                stats.av_offset_seconds.map_or_else(
                    || UNKNOWN.to_owned(),
                    |seconds| format!("{:+.1} ms", seconds * 1_000.),
                ),
            ));
        }
        rows
    });
    let mut source = vec![Row::new("实时缓冲", buffer_summary(stats))];
    source.extend(cdn_rows(info));
    source.extend(media_id.map(|id| Row::new("媒体标识", id)));
    Some([video, audio, source])
}

#[derive(PartialEq, Eq)]
struct Row {
    key: &'static str,
    value: String,
    drops: Option<Drops>,
}

impl Row {
    fn new(key: &'static str, value: impl Into<String>) -> Self {
        Self {
            key,
            value: value.into(),
            drops: None,
        }
    }

    fn render(self, palette: Palette) -> Div {
        div()
            .flex()
            .items_center()
            .min_w_0()
            .h(px(22.))
            .child(
                div()
                    .w(px(KEY_WIDTH))
                    .flex_none()
                    .truncate()
                    .text_color(rgb(palette.muted))
                    .child(self.key),
            )
            .child(
                div()
                    .flex()
                    .min_w_0()
                    .items_center()
                    .gap_1()
                    .font_features(tabular_numbers())
                    .text_color(rgb(palette.ink))
                    .child(div().min_w_0().truncate().child(self.value))
                    .children(self.drops.map(|drops| {
                        div()
                            .min_w_0()
                            .truncate()
                            .when(drops.count > 0, |value| {
                                value.text_color(rgb(palette.warning.ink))
                            })
                            .child(format!("· {}", drops.label))
                    })),
            )
    }
}

#[derive(PartialEq, Eq)]
struct Drops {
    count: u64,
    label: String,
}

fn drop_count(stats: &PlaybackStats) -> Option<Drops> {
    let (key, count) = match (stats.decoder_dropped_frames, stats.output_dropped_frames) {
        (Some(decoder), Some(output)) => ("丢帧", decoder.saturating_add(output)),
        (Some(decoder), None) => ("解码丢帧", decoder),
        (None, Some(output)) => ("输出丢帧", output),
        (None, None) => return None,
    };
    Some(Drops {
        count,
        label: format!("{key} {count}"),
    })
}

fn frame_rate(render: Option<f64>, source: Option<f64>) -> String {
    if render.is_none() && source.is_none() {
        return UNKNOWN.to_owned();
    }
    let render = render.map_or_else(|| "—".to_owned(), |fps| format!("{fps:.1}"));
    let source = source.map_or_else(
        || "—".to_owned(),
        |fps| {
            format!("{fps:.2}")
                .trim_end_matches('0')
                .trim_end_matches('.')
                .to_owned()
        },
    );
    format!("{render} / {source} fps")
}

fn color_summary(color: &VideoColor) -> String {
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

fn decoder_name(decoder: &str) -> String {
    match decoder.strip_suffix("-copy").unwrap_or(decoder) {
        "videotoolbox" => "VideoToolbox",
        "d3d11va" => "D3D11VA",
        "dxva2" => "DXVA2",
        "vaapi" => "VA-API",
        "nvdec" => "NVDEC",
        "vulkan" => "Vulkan",
        other => other,
    }
    .to_owned()
        + if decoder.ends_with("-copy") {
            "-copy"
        } else {
            ""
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

fn buffer_summary(stats: &PlaybackStats) -> String {
    let buffer = match (stats.buffer_seconds, stats.buffer_bytes) {
        (Some(seconds), Some(bytes)) => Some(format!(
            "{seconds:.1} 秒 ({:.1} MiB)",
            bytes as f64 / 1_048_576.
        )),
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

fn cdn_rows(info: &PlaybackInfo) -> Vec<Row> {
    match (&info.video_cdn, &info.audio_cdn) {
        (Some(video), Some(audio)) if video.host != audio.host => vec![
            Row::new("视频 CDN", video.host.clone()),
            Row::new("音频 CDN", audio.host.clone()),
        ],
        (Some(endpoint), _) | (_, Some(endpoint)) => vec![Row::new("CDN", endpoint.host.clone())],
        (None, None) => Vec::new(),
    }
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
    use std::sync::Arc;

    use media_core::playback::{CdnEndpoint, VideoStreamInfo};

    use super::*;

    #[test]
    fn shared_cdn_has_one_row_and_two_clipboard_urls() {
        let endpoint = |host, url: &str| CdnEndpoint {
            host: String::from(host),
            url: url.to_owned(),
        };
        let mut info = PlaybackInfo {
            video_cdn: Some(endpoint("media.example", "https://media.example/video.m4s")),
            audio_cdn: Some(endpoint("media.example", "https://media.example/audio.m4s")),
            ..PlaybackInfo::default()
        };
        let status = Status {
            info: Some(Arc::new(info.clone())),
            ..Status::default()
        };
        let copied =
            copy_text(&status, Some("BV1xx411c7mD · CID 1".to_owned())).unwrap_or_default();
        assert!(copied.contains("\nCDN  media.example\n"));
        assert!(copied.contains("\n视频 CDN URL  https://media.example/video.m4s"));
        assert!(copied.contains("\n音频 CDN URL  https://media.example/audio.m4s"));
        assert!(copied.contains("\n媒体标识  BV1xx411c7mD · CID 1"));
        assert_eq!(cdn_rows(&info).len(), 1);

        info.audio_cdn = Some(endpoint("audio.example", "https://audio.example/audio.m4s"));
        let keys: Vec<_> = cdn_rows(&info).into_iter().map(|row| row.key).collect();
        assert_eq!(keys, ["视频 CDN", "音频 CDN"]);
    }

    #[test]
    fn copied_stats_report_current_values_and_skip_control_bar_settings() {
        let info = PlaybackInfo {
            video: Some(VideoStreamInfo {
                source_fps: Some(60.),
                hardware_decoder: Some(HardwareDecoder::Hardware("videotoolbox".to_owned())),
                ..VideoStreamInfo::default()
            }),
            audio: Some(AudioStreamInfo {
                codec: Some("eac3".to_owned()),
                sample_rate: Some(48_000),
                channels: Some("5.1(side)".to_owned()),
                ..AudioStreamInfo::default()
            }),
            ..PlaybackInfo::default()
        };
        let mut status = Status {
            speed: 1.5,
            volume: Some(90),
            info: Some(Arc::new(info)),
            stats: PlaybackStats {
                render_fps: Some(59.9),
                decoder_dropped_frames: Some(0),
                output_dropped_frames: Some(0),
                audio_bitrate: Some(192_000),
                buffer_seconds: Some(24.5),
                input_bytes_per_second: Some(3_400_000),
                ..PlaybackStats::default()
            },
            ..Status::default()
        };
        let initial = copy_text(&status, None).unwrap_or_default();
        assert!(initial.contains("帧率与掉帧  59.9 / 60 fps · 丢帧 0"));
        assert!(initial.contains("mpv 解码丢帧  0"));
        assert!(initial.contains("mpv 输出丢帧  0"));
        assert!(initial.contains("解码方式  VideoToolbox (硬解)"));
        assert!(initial.contains("音频流  E-AC-3 · 48 kHz · 5.1ch · 192 kbps"));
        assert!(initial.contains("音画偏移  未报告"));
        assert!(initial.contains("实时缓冲  24.5 秒 · 3.4 MB/s"));
        assert!(!initial.contains("倍速"));
        assert!(!initial.contains("音量"));

        status.stats.av_offset_seconds = Some(0.0012);
        status.stats.buffer_seconds = Some(4.5);
        let next = copy_text(&status, None).unwrap_or_default();
        assert!(next.contains("音画偏移  +1.2 ms"));
        assert!(next.contains("实时缓冲  4.5 秒 · 3.4 MB/s"));
    }
}
