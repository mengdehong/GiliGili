use app_core::streams::{AudioQuality, LiveQuality, VideoQuality, VideoQualityPreference};
use gpui_kit::{
    AnyElement, Context, Div,
    assets::IconName,
    component::{
        Disableable,
        button::{Button, ButtonVariants},
    },
    div,
    prelude::*,
};

use crate::{
    MainView,
    preferences::media::{MediaPrefs, NetworkProfile, StreamPrefs, WindowAudio},
};
use media_core::playback::{Buffer, HardwareDecode, SuperResolution, VideoSync, Volume};

use super::{choices, dropdown, segmented};

impl MainView {
    pub(super) fn window_audio_controls(&self, cx: &Context<Self>) -> Div {
        div()
            .flex()
            .flex_col()
            .items_start()
            .gap_2()
            .child(segmented(
                "window-audio",
                WindowAudio::ALL,
                self.settings.media.window_audio,
                |view, value, window, cx| {
                    view.edit_settings(window, cx, |settings| settings.media.window_audio = value)
                },
                cx,
            ))
            .child(
                div()
                    .text_sm()
                    .child("切换到另一个播放器时，后台画面继续播放。"),
            )
    }

    pub(super) fn media_rows(&self, cx: &Context<Self>) -> Vec<(&'static str, AnyElement)> {
        let prefs = &self.settings.media;
        let mut rows = vec![
            (
                "播放网络配置",
                div()
                    .flex()
                    .flex_col()
                    .items_start()
                    .gap_2()
                    .child(segmented(
                        "media-network",
                        NetworkProfile::ALL,
                        prefs.network,
                        |view, value, window, cx| {
                            view.edit_settings(window, cx, |settings| {
                                settings.media.network = value
                            })
                        },
                        cx,
                    ))
                    .child(
                        div()
                            .text_sm()
                            .child("自动根据系统报告的计量连接选择蜂窝配置"),
                    )
                    .into_any_element(),
            ),
            (
                "免登录 1080P",
                self.settings_toggle(
                    "guest-1080",
                    "免登录 1080P",
                    prefs.guest_1080,
                    |settings| &mut settings.media.guest_1080,
                    cx,
                )
                .into_any_element(),
            ),
            (
                "硬件解码模式",
                segmented(
                    "hardware-decode",
                    HardwareDecode::ALL.map(|mode| (mode, mode.label())),
                    prefs.hardware,
                    |view, value, window, cx| {
                        view.edit_settings(window, cx, |settings| settings.media.hardware = value)
                    },
                    cx,
                )
                .into_any_element(),
            ),
            (
                "番剧默认超分辨率",
                div()
                    .flex()
                    .flex_col()
                    .items_start()
                    .gap_2()
                    .child(segmented(
                        "default-super-resolution",
                        SuperResolution::ALL.map(|mode| (mode, mode.label())),
                        prefs.bangumi_super_resolution,
                        |view, value, window, cx| {
                            view.edit_settings(window, cx, |settings| {
                                settings.media.bangumi_super_resolution = value
                            })
                        },
                        cx,
                    ))
                    .child(
                        div()
                            .text_sm()
                            .child("超分辨率需要硬件解码。普通视频默认关闭，可在播放时单独开启。"),
                    )
                    .into_any_element(),
            ),
            (
                "音视频同步方式",
                segmented(
                    "video-sync",
                    VideoSync::ALL,
                    prefs.sync,
                    |view, value, window, cx| {
                        view.edit_settings(window, cx, |settings| settings.media.sync = value)
                    },
                    cx,
                )
                .into_any_element(),
            ),
            (
                "音频跟随视频 CDN",
                self.settings_toggle(
                    "audio-cdn",
                    "音频跟随视频 CDN",
                    prefs.audio_follows_cdn,
                    |settings| &mut settings.media.audio_follows_cdn,
                    cx,
                )
                .into_any_element(),
            ),
            (
                "首选视频 CDN",
                choices([Button::new("reset-cdn")
                    .secondary()
                    .outline()
                    .label("恢复自动")
                    .disabled(prefs.cdn_host.is_none())
                    .on_click(cx.listener(|view, _, window, cx| {
                        view.edit_settings(window, cx, |settings| settings.media.cdn_host = None)
                    }))])
                .child(
                    div()
                        .text_sm()
                        .child(prefs.cdn_host.clone().unwrap_or_else(|| "自动".into())),
                )
                .child(div().text_sm().child("可在播放时选择和测速"))
                .into_any_element(),
            ),
            (
                "首选直播 CDN",
                choices([Button::new("reset-live-cdn")
                    .secondary()
                    .outline()
                    .label("恢复自动")
                    .disabled(prefs.live_cdn.is_none())
                    .on_click(cx.listener(|view, _, window, cx| {
                        view.edit_settings(window, cx, |settings| settings.media.live_cdn = None)
                    }))])
                .child(
                    div()
                        .text_sm()
                        .child(prefs.live_cdn.clone().unwrap_or_else(|| "自动".into())),
                )
                .child(div().text_sm().child("可在直播间将当前线路设为默认"))
                .into_any_element(),
            ),
            (
                "点播缓冲大小",
                Self::stepper(
                    "vod-buffer-size",
                    "点播缓冲大小",
                    |settings| &mut settings.media.vod_buffer.mib,
                    prefs.vod_buffer.mib,
                    Buffer::MIB_RANGE,
                    " MiB",
                    cx,
                )
                .into_any_element(),
            ),
            (
                "点播缓冲时长",
                Self::stepper(
                    "vod-buffer-duration",
                    "点播缓冲时长",
                    |settings| &mut settings.media.vod_buffer.seconds,
                    prefs.vod_buffer.seconds,
                    Buffer::SECONDS_RANGE,
                    " 秒",
                    cx,
                )
                .into_any_element(),
            ),
            (
                "直播缓冲大小",
                Self::stepper(
                    "live-buffer-size",
                    "直播缓冲大小",
                    |settings| &mut settings.media.live_buffer.mib,
                    prefs.live_buffer.mib,
                    Buffer::MIB_RANGE,
                    " MiB",
                    cx,
                )
                .into_any_element(),
            ),
            (
                "直播缓冲时长",
                Self::stepper(
                    "live-buffer-duration",
                    "直播缓冲时长",
                    |settings| &mut settings.media.live_buffer.seconds,
                    prefs.live_buffer.seconds,
                    Buffer::SECONDS_RANGE,
                    " 秒",
                    cx,
                )
                .into_any_element(),
            ),
            (
                "滚轮调节播放器音量",
                self.settings_toggle(
                    "wheel-volume",
                    "滚轮调节播放器音量",
                    prefs.wheel_volume,
                    |settings| &mut settings.media.wheel_volume,
                    cx,
                )
                .into_any_element(),
            ),
            (
                "最高音量",
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(dropdown(
                        "volume-limit-preset",
                        "最高音量预设",
                        [100_u16, 150, 200, 250, 300].map(|value| (value, format!("{value}%"))),
                        (prefs.volume.limit, format!("{}%", prefs.volume.limit)),
                        |view, value, window, cx| {
                            view.edit_settings(window, cx, |settings| {
                                settings.media.volume.limit = value
                            })
                        },
                        cx,
                    ))
                    .child(Self::stepper(
                        "volume-limit",
                        "最高音量",
                        |settings| &mut settings.media.volume.limit,
                        prefs.volume.limit,
                        Volume::LIMIT_RANGE,
                        "%",
                        cx,
                    ))
                    .into_any_element(),
            ),
        ];
        rows.extend(profile_rows(
            ["默认画质", "默认音质", "首选编码顺序", "直播默认画质"],
            &prefs.regular,
            |prefs| &mut prefs.regular,
            cx,
        ));
        rows.extend(profile_rows(
            [
                "蜂窝网络画质",
                "蜂窝网络音质",
                "蜂窝网络首选编码顺序",
                "蜂窝网络直播画质",
            ],
            &prefs.cellular,
            |prefs| &mut prefs.cellular,
            cx,
        ));
        rows
    }
}

fn profile_rows(
    labels: [&'static str; 4],
    profile: &StreamPrefs,
    access: fn(&mut MediaPrefs) -> &mut StreamPrefs,
    cx: &Context<MainView>,
) -> [(&'static str, AnyElement); 4] {
    [
        (
            labels[0],
            dropdown(
                labels[0],
                labels[0],
                std::iter::once(VideoQualityPreference::Automatic)
                    .chain(
                        VideoQuality::ALL
                            .iter()
                            .copied()
                            .map(VideoQualityPreference::Fixed),
                    )
                    .map(|value| (value, value.label())),
                (profile.video_quality, profile.video_quality.label()),
                move |view, value, window, cx| {
                    view.edit_settings(window, cx, |settings| {
                        access(&mut settings.media).video_quality = value;
                    })
                },
                cx,
            )
            .into_any_element(),
        ),
        (
            labels[1],
            dropdown(
                labels[1],
                labels[1],
                AudioQuality::ALL
                    .iter()
                    .map(|&value| (value, audio_label(value))),
                (profile.audio, audio_label(profile.audio)),
                move |view, value, window, cx| {
                    view.edit_settings(window, cx, |settings| {
                        access(&mut settings.media).audio = value;
                    })
                },
                cx,
            )
            .into_any_element(),
        ),
        (
            labels[2],
            div()
                .id(labels[2])
                .flex()
                .flex_col()
                .gap_1()
                .children(profile.codecs.iter().enumerate().map(|(index, &codec)| {
                    let size = profile.codecs.len();
                    div()
                        .id(("codec", index))
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(div().text_sm().w_24().child(codec.label()))
                        .children(
                            [
                                (-1, IconName::ArrowUp, "上移"),
                                (1, IconName::ArrowDown, "下移"),
                            ]
                            .map(|(step, icon, label)| {
                                let target = index
                                    .checked_add_signed(step)
                                    .filter(|&target| target < size);
                                Button::new(label)
                                    .ghost()
                                    .icon(icon)
                                    .disabled(target.is_none())
                                    .accessibility_label(format!("{label} {}", codec.label()))
                                    .on_click(cx.listener(move |view, _, window, cx| {
                                        if let Some(target) = target {
                                            view.edit_settings(window, cx, |settings| {
                                                access(&mut settings.media)
                                                    .codecs
                                                    .swap(index, target)
                                            });
                                        }
                                    }))
                            }),
                        )
                }))
                .into_any_element(),
        ),
        (
            labels[3],
            dropdown(
                labels[3],
                labels[3],
                LiveQuality::ALL.iter().map(|&value| (value, value.label())),
                (profile.live, profile.live.label()),
                move |view, value, window, cx| {
                    view.edit_settings(window, cx, |settings| {
                        access(&mut settings.media).live = value;
                    })
                },
                cx,
            )
            .into_any_element(),
        ),
    ]
}

fn audio_label(quality: AudioQuality) -> String {
    match quality {
        AudioQuality::Dolby | AudioQuality::Dolby30255 => {
            format!("{} ({})", quality.label(), quality.code())
        }
        _ => quality.label().to_owned(),
    }
}
