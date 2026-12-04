use std::num::NonZeroU64;

use app_core::{
    RequestError,
    links::{Bvid, VideoLink},
    pgc::PlaybackEpisode,
    streams::{AudioQuality, LiveQuality, StreamOptions, VideoQuality, VideoQualityPreference},
};
use gpui_kit::{
    AnyElement, Context, Div, Entity, SharedString, Stateful, Task, Window,
    assets::IconName,
    base::input::InputState,
    component::{
        ActiveTheme, Disableable, Sizable,
        button::{Button, ButtonVariants},
        tooltip::Tooltip,
    },
    div,
    prelude::*,
    rems,
};

use crate::{
    MainView,
    preferences::media::{MediaPrefs, NetworkProfile, StreamPrefs, WindowAudio},
};
use media_core::playback::{Buffer, HardwareDecode, SuperResolution, VideoSync, Volume};

use crate::ui::settings::{control_border, inset_input};

use super::{
    Card, choice,
    controls::{SELECT_WIDTH, step_control},
    sections::PlaybackPanel,
    segmented,
};

type MediaRow = (Card, &'static str, &'static str, AnyElement);

const NETWORK_STRATEGY: &str = "网络策略";
const VIDEO_QUALITY: &str = "默认画质";
const AUDIO_QUALITY: &str = "默认音质";
const LIVE_QUALITY: &str = "直播默认画质";
const CODEC_ORDER: &str = "首选编码顺序";

#[derive(Clone, Copy)]
struct BufferLabels {
    title: &'static str,
    size: &'static str,
    duration: &'static str,
}

const VOD_BUFFER: BufferLabels = BufferLabels {
    title: "点播缓冲",
    size: "点播缓冲大小",
    duration: "点播缓冲时长",
};
const LIVE_BUFFER: BufferLabels = BufferLabels {
    title: "直播缓冲",
    size: "直播缓冲大小",
    duration: "直播缓冲时长",
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum StreamPreset {
    #[default]
    Regular,
    Cellular,
}

impl StreamPreset {
    const ALL: [(Self, &'static str); 2] =
        [(Self::Regular, "常规网络"), (Self::Cellular, "蜂窝网络")];
}

pub(super) fn matches_quality(title: &str, query: &str) -> bool {
    StreamPreset::ALL
        .iter()
        .any(|(_, label)| label.contains(query))
        || title == NETWORK_STRATEGY
            && [VIDEO_QUALITY, AUDIO_QUALITY, LIVE_QUALITY, CODEC_ORDER]
                .into_iter()
                .any(|label| label.contains(query))
}

pub(super) fn matches_advanced(title: &str, query: &str) -> bool {
    [VOD_BUFFER, LIVE_BUFFER].into_iter().any(|labels| {
        title == labels.title
            && [labels.size, labels.duration]
                .into_iter()
                .any(|label| label.contains(query))
    })
}

impl MainView {
    pub(super) fn audio_rows(&self, cx: &Context<Self>) -> [MediaRow; 3] {
        let prefs = &self.settings.media;
        [
            (
                Card::PlaybackBehavior,
                "滚轮调节播放器音量",
                "",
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
                Card::PlaybackBehavior,
                "最高音量",
                "",
                Self::stepper(
                    "volume-limit",
                    "最高音量",
                    |settings| &mut settings.media.volume.limit,
                    prefs.volume.limit,
                    Volume::LIMIT_RANGE,
                    "%",
                    cx,
                )
                .into_any_element(),
            ),
            (
                Card::PlaybackBehavior,
                "多窗口音频",
                "立即生效。切换播放器时，后台画面继续播放。",
                segmented(
                    "window-audio",
                    WindowAudio::ALL,
                    prefs.window_audio,
                    |view, value, window, cx| {
                        view.edit_settings(window, cx, |settings| {
                            settings.media.window_audio = value
                        })
                    },
                    cx,
                )
                .into_any_element(),
            ),
        ]
    }

    pub(super) fn quality_rows(
        &self,
        panel: &Entity<PlaybackPanel>,
        cx: &Context<Self>,
    ) -> Vec<MediaRow> {
        let prefs = &self.settings.media;
        let preset = panel.read(cx).preset;
        let panel = panel.clone();
        let mut rows = vec![(
            Card::PlaybackQuality,
            NETWORK_STRATEGY,
            if cfg!(target_os = "linux") {
                "根据 NetworkManager 报告的计量连接自动切换。"
            } else {
                "自动切换在此平台使用常规预设。"
            },
            div()
                .min_w_0()
                .max_w_full()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_end()
                .gap_2()
                .child(
                    choice(
                        "media-network",
                        NETWORK_STRATEGY,
                        NetworkProfile::ALL,
                        (prefs.network, prefs.network.label()),
                        |view, value, window, cx| {
                            view.edit_settings(window, cx, |settings| {
                                settings.media.network = value
                            })
                        },
                        cx,
                    )
                    .dropdown(rems(8.)),
                )
                .child(
                    div()
                        .min_w_0()
                        .max_w_full()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(div().text_sm().child("编辑预设"))
                        .child(segmented(
                            "media-preset",
                            StreamPreset::ALL,
                            preset,
                            move |_, value, _, cx| {
                                panel.update(cx, |panel, _| panel.preset = value);
                                cx.notify();
                            },
                            cx,
                        )),
                )
                .into_any_element(),
        )];
        let (profile, access): (&StreamPrefs, fn(&mut MediaPrefs) -> &mut StreamPrefs) =
            match preset {
                StreamPreset::Regular => (&prefs.regular, |prefs| &mut prefs.regular),
                StreamPreset::Cellular => (&prefs.cellular, |prefs| &mut prefs.cellular),
            };
        rows.extend(profile_rows(preset, profile, access, cx));
        rows.extend([
            (
                Card::PlaybackQuality,
                "免登录 1080P",
                "",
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
                Card::PlaybackQuality,
                "番剧默认超分辨率",
                "硬件解码设为自动或自动（复制回内存）时可用。普通视频默认关闭，可在播放时单独开启。",
                segmented(
                    "default-super-resolution",
                    SuperResolution::ALL.map(|mode| (mode, mode.label())),
                    prefs.bangumi_super_resolution,
                    |view, value, window, cx| {
                        view.edit_settings(window, cx, |settings| {
                            settings.media.bangumi_super_resolution = value
                        })
                    },
                    cx,
                )
                .into_any_element(),
            ),
        ]);
        rows
    }

    pub(super) fn advanced_rows(&self, cx: &Context<Self>) -> Vec<MediaRow> {
        let prefs = &self.settings.media;
        vec![
            (
                Card::PlaybackAdvanced,
                "硬件解码模式",
                "",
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
                Card::PlaybackAdvanced,
                "音视频同步方式",
                "",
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
                Card::PlaybackAdvanced,
                "音频跟随视频 CDN",
                "",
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
                Card::PlaybackAdvanced,
                "首选视频 CDN",
                "可在播放时切换线路",
                cdn_control(
                    "reset-cdn",
                    "恢复自动选择视频 CDN",
                    prefs.cdn_host.as_deref(),
                    |prefs| &mut prefs.cdn_host,
                    cx,
                )
                .into_any_element(),
            ),
            (
                Card::PlaybackAdvanced,
                "首选直播 CDN",
                "可在直播间将当前线路设为默认",
                cdn_control(
                    "reset-live-cdn",
                    "恢复自动选择直播 CDN",
                    prefs.live_cdn.as_deref(),
                    |prefs| &mut prefs.live_cdn,
                    cx,
                )
                .into_any_element(),
            ),
            (
                Card::PlaybackAdvanced,
                VOD_BUFFER.title,
                "",
                buffer_control(
                    VOD_BUFFER,
                    prefs.vod_buffer,
                    |prefs| &mut prefs.vod_buffer,
                    cx,
                )
                .into_any_element(),
            ),
            (
                Card::PlaybackAdvanced,
                LIVE_BUFFER.title,
                "",
                buffer_control(
                    LIVE_BUFFER,
                    prefs.live_buffer,
                    |prefs| &mut prefs.live_buffer,
                    cx,
                )
                .into_any_element(),
            ),
            (
                Card::PlaybackAdvanced,
                "视频 CDN 测速",
                "",
                self.cdn_test_control(cx).into_any_element(),
            ),
        ]
    }
}

fn buffer_control(
    labels: BufferLabels,
    buffer: Buffer,
    access: fn(&mut MediaPrefs) -> &mut Buffer,
    cx: &Context<MainView>,
) -> Stateful<Div> {
    let field = |label, control| {
        div()
            .max_w_full()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_1()
            .child(div().text_sm().child(label))
            .child(control)
    };
    div()
        .id(labels.title)
        .min_w_0()
        .max_w_full()
        .flex()
        .flex_wrap()
        .justify_end()
        .gap_2()
        .child(field(
            "大小",
            step_control(
                "size",
                labels.size,
                buffer.mib,
                Buffer::MIB_RANGE,
                format!("{} MiB", buffer.mib),
                move |view, value, window, cx| {
                    view.edit_settings(window, cx, |settings| {
                        access(&mut settings.media).mib = value
                    })
                },
                cx,
            ),
        ))
        .child(field(
            "时长",
            step_control(
                "duration",
                labels.duration,
                buffer.seconds,
                Buffer::SECONDS_RANGE,
                format!("{} 秒", buffer.seconds),
                move |view, value, window, cx| {
                    view.edit_settings(window, cx, |settings| {
                        access(&mut settings.media).seconds = value
                    })
                },
                cx,
            ),
        ))
}

fn cdn_control(
    reset_id: &'static str,
    reset_label: &'static str,
    host: Option<&str>,
    access: fn(&mut MediaPrefs) -> &mut Option<String>,
    cx: &Context<MainView>,
) -> Div {
    let Some(host) = host else {
        return div()
            .text_sm()
            .text_color(cx.theme().muted_foreground)
            .child("自动");
    };
    let host = SharedString::from(host.to_owned());
    div()
        .flex()
        .justify_end()
        .items_center()
        .min_w_0()
        .max_w_full()
        .gap_2()
        .child(
            div()
                .id("cdn-host")
                .min_w_0()
                .max_w(SELECT_WIDTH)
                .rounded_md()
                .border_1()
                .border_color(control_border(cx))
                .bg(cx.theme().background)
                .px_2()
                .py_1()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .font_family(cx.theme().mono_font_family.clone())
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .child(host.clone())
                .tooltip(move |window, cx| Tooltip::new(host.clone()).build(window, cx)),
        )
        .child(
            Button::new(reset_id)
                .ghost()
                .small()
                .icon(IconName::RotateCcw)
                .flex_none()
                .tooltip(reset_label)
                .accessibility_label(reset_label)
                .on_click(cx.listener(move |view, _, window, cx| {
                    view.edit_settings(window, cx, |settings| *access(&mut settings.media) = None)
                })),
        )
}

fn profile_rows(
    preset: StreamPreset,
    profile: &StreamPrefs,
    access: fn(&mut MediaPrefs) -> &mut StreamPrefs,
    cx: &Context<MainView>,
) -> [MediaRow; 4] {
    let preset_id: usize = match preset {
        StreamPreset::Regular => 0,
        StreamPreset::Cellular => 1,
    };
    [
        (
            Card::PlaybackQuality,
            VIDEO_QUALITY,
            "",
            choice(
                ("video-quality", preset_id),
                VIDEO_QUALITY,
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
            Card::PlaybackQuality,
            AUDIO_QUALITY,
            "",
            choice(
                ("audio-quality", preset_id),
                AUDIO_QUALITY,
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
            Card::PlaybackQuality,
            LIVE_QUALITY,
            "",
            choice(
                ("live-quality", preset_id),
                LIVE_QUALITY,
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
        (
            Card::PlaybackQuality,
            CODEC_ORDER,
            "优先使用排在前面的视频编码",
            div()
                .id(("codec-order", preset_id))
                .flex()
                .flex_col()
                .w(SELECT_WIDTH)
                .max_w_full()
                .children(profile.codecs.iter().enumerate().map(|(index, &codec)| {
                    let size = profile.codecs.len();
                    div()
                        .id(("codec", index))
                        .flex()
                        .items_center()
                        .gap_1()
                        .px_2()
                        .h(rems(24. / 14.))
                        .when(index > 0, |row| {
                            row.border_t_1().border_color(control_border(cx))
                        })
                        .child(
                            div()
                                .w_4()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .font_family(cx.theme().mono_font_family.clone())
                                .child((index + 1).to_string()),
                        )
                        .child(div().flex_1().text_sm().child(codec.label()))
                        .children(
                            [
                                (-1, IconName::ArrowUp, "上移"),
                                (1, IconName::ArrowDown, "下移"),
                            ]
                            .map(|(step, icon, label)| {
                                let target = index
                                    .checked_add_signed(step)
                                    .filter(|&target| target < size);
                                let action = format!("{label} {}", codec.label());
                                Button::new(label)
                                    .ghost()
                                    .icon(icon)
                                    .size(rems(22. / 14.))
                                    .disabled(target.is_none())
                                    .tooltip(action.clone())
                                    .accessibility_label(action)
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

#[derive(Clone)]
pub(crate) struct CdnSample {
    pub(crate) bvid: Bvid,
    pub(crate) cid: NonZeroU64,
    pub(crate) episode: Option<PlaybackEpisode>,
    pub(crate) title: String,
}

type CdnResults = Vec<(String, Result<u64, RequestError>)>;

#[derive(Default)]
enum CdnTest {
    #[default]
    Idle,
    Running {
        _task: Task<()>,
    },
    Done(Result<CdnResults, RequestError>),
}

enum CdnTarget {
    Recent(CdnSample),
    Video(VideoLink),
}

pub(crate) struct CdnSettings {
    input: Entity<InputState>,
    sample: Option<CdnSample>,
    test: CdnTest,
}

impl CdnSettings {
    pub(crate) fn new(window: &mut Window, cx: &mut Context<MainView>) -> Self {
        Self {
            input: cx.new(|cx| InputState::new(window, cx).placeholder("视频链接或 BV 号")),
            sample: None,
            test: CdnTest::Idle,
        }
    }

    pub(crate) fn sample(&mut self, sample: CdnSample) {
        if self
            .sample
            .as_ref()
            .is_none_or(|old| old.bvid != sample.bvid || old.cid != sample.cid)
        {
            self.sample = Some(sample);
            self.test = CdnTest::Idle;
        }
    }
}

impl MainView {
    fn cdn_test_control(&self, cx: &Context<Self>) -> Div {
        let running = matches!(self.cdn_settings.test, CdnTest::Running { .. });
        let status = match &self.cdn_settings.test {
            CdnTest::Done(Ok(results)) if results.is_empty() => {
                vec!["本次播放地址未提供可测速的 CDN。".to_owned()]
            }
            CdnTest::Done(Ok(results)) => results
                .iter()
                .map(|(host, result)| {
                    let speed = match result {
                        Ok(bytes) => format!("{:.1} MiB/s", *bytes as f64 / 1_048_576.),
                        Err(error) => error.to_string(),
                    };
                    format!("{host} · {speed}")
                })
                .collect(),
            CdnTest::Done(Err(error)) => vec![format!("无法获取测速线路。{error}")],
            _ => Vec::new(),
        };
        div()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_2()
            .children(self.cdn_settings.sample.as_ref().map(|sample| {
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .truncate()
                    .child(format!("留空时测试最近播放的视频 · {}", sample.title))
            }))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(
                        inset_input(&self.cdn_settings.input, cx)
                            .w(rems(12.))
                            .accessibility_id("cdn-test-video")
                            .disabled(running),
                    )
                    .child(
                        Button::new("test-video-cdn")
                            .small()
                            .secondary()
                            .label(if running {
                                "正在测速…"
                            } else {
                                "测试 CDN"
                            })
                            .disabled(running)
                            .on_click(cx.listener(|view, _, _, cx| view.test_video_cdn(cx))),
                    ),
            )
            .children(status.into_iter().map(|line| div().text_sm().child(line)))
    }

    fn test_video_cdn(&mut self, cx: &mut Context<Self>) {
        if matches!(self.cdn_settings.test, CdnTest::Running { .. }) {
            return;
        }
        let value = self.cdn_settings.input.read(cx).value();
        let target = if value.trim().is_empty() {
            self.cdn_settings.sample.clone().map(CdnTarget::Recent)
        } else {
            VideoLink::parse(&value).map(CdnTarget::Video)
        };
        let Some(target) = target else {
            self.cdn_settings.test = CdnTest::Done(Err(RequestError::Unavailable(
                "请输入有效的视频链接或 BV 号。".into(),
            )));
            cx.notify();
            return;
        };
        let api = crate::application(cx);
        let prefs = self.settings.media.clone();
        let task = cx.spawn(async move |view, cx| {
            let resolve = api.clone();
            let endpoints = cx
                .background_executor()
                .spawn(async move {
                    let account = resolve.playback_account()?;
                    let profile = prefs.stream_profile();
                    let (bvid, cid, episode) = match target {
                        CdnTarget::Recent(sample) => (sample.bvid, sample.cid, sample.episode),
                        CdnTarget::Video(link) => {
                            let detail = resolve.catalog().detail_for_playback(
                                &link.id,
                                account.cookie.as_ref(),
                                account.authenticated,
                            )?;
                            let cid = detail
                                .part(link.part)
                                .map_err(RequestError::Unavailable)?
                                .cid;
                            (detail.bvid, cid, None)
                        }
                    };
                    let catalog = resolve.streams().stream_catalog(
                        &bvid,
                        cid,
                        episode,
                        StreamOptions {
                            guest_1080: prefs.guest_1080,
                            authenticated: account.authenticated,
                            cookie: account.cookie.as_ref(),
                            translation: None,
                        },
                    )?;
                    let selection = catalog.default_selection(
                        profile.video_quality,
                        profile.audio,
                        &profile.codecs,
                    );
                    Ok(catalog.cdn_probes(selection))
                })
                .await;
            let result = match endpoints {
                Ok(endpoints) => {
                    let tests = endpoints
                        .into_iter()
                        .map(|endpoint| {
                            let api = api.clone();
                            cx.background_executor().spawn(async move {
                                let result = api.streams().probe_cdn(&endpoint);
                                (endpoint.host, result)
                            })
                        })
                        .collect::<Vec<_>>();
                    let mut results = Vec::with_capacity(tests.len());
                    for test in tests {
                        results.push(test.await);
                    }
                    Ok(results)
                }
                Err(error) => Err(error),
            };
            let _ = view.update(cx, |view, cx| {
                view.cdn_settings.test = CdnTest::Done(result);
                cx.notify();
            });
        });
        self.cdn_settings.test = CdnTest::Running { _task: task };
        cx.notify();
    }
}
