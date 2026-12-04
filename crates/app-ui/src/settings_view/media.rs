use std::num::NonZeroU64;

use app_core::{
    RequestError,
    links::{Bvid, VideoLink},
    pgc::PlaybackEpisode,
    streams::{AudioQuality, LiveQuality, StreamOptions, VideoQuality, VideoQualityPreference},
};
use gpui_kit::{
    AnyElement, Context, Div, Entity, SharedString, Task, Window,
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

use super::{
    Card,
    controls::{SELECT_WIDTH, control_border, inset_input},
    dropdown, segmented,
};

type MediaRow = (Card, &'static str, &'static str, AnyElement);

impl MainView {
    pub(super) fn media_rows(&self, cx: &Context<Self>) -> Vec<MediaRow> {
        let prefs = &self.settings.media;
        let mut rows = Vec::from(profile_rows(
            Card::PlaybackQuality,
            ["默认画质", "默认音质", "首选编码顺序", "直播默认画质"],
            &prefs.regular,
            |prefs| &mut prefs.regular,
            cx,
        ));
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
            (
                Card::PlaybackOutput,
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
                Card::PlaybackOutput,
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
                Card::PlaybackOutput,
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
            (
                Card::PlaybackOutput,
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
                Card::PlaybackOutput,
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
                Card::PlaybackNetwork,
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
                Card::PlaybackNetwork,
                "首选视频 CDN",
                "可在播放时切换线路",
                cdn_control(
                    "reset-cdn",
                    prefs.cdn_host.as_deref(),
                    |prefs| &mut prefs.cdn_host,
                    cx,
                )
                .into_any_element(),
            ),
            (
                Card::PlaybackNetwork,
                "首选直播 CDN",
                "可在直播间将当前线路设为默认",
                cdn_control(
                    "reset-live-cdn",
                    prefs.live_cdn.as_deref(),
                    |prefs| &mut prefs.live_cdn,
                    cx,
                )
                .into_any_element(),
            ),
            (
                Card::PlaybackNetwork,
                "点播缓冲大小",
                "",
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
                Card::PlaybackNetwork,
                "点播缓冲时长",
                "",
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
                Card::PlaybackNetwork,
                "直播缓冲大小",
                "",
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
                Card::PlaybackNetwork,
                "直播缓冲时长",
                "",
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
                Card::CellularQuality,
                "播放网络配置",
                "自动根据系统报告的计量连接选择蜂窝配置。",
                segmented(
                    "media-network",
                    NetworkProfile::ALL,
                    prefs.network,
                    |view, value, window, cx| {
                        view.edit_settings(window, cx, |settings| settings.media.network = value)
                    },
                    cx,
                )
                .into_any_element(),
            ),
        ]);
        if prefs.network != NetworkProfile::Regular {
            rows.extend(profile_rows(
                Card::CellularQuality,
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
        }
        rows.push((
            Card::PlaybackNetwork,
            "视频 CDN 测速",
            "",
            self.cdn_test_control(cx).into_any_element(),
        ));
        rows
    }
}

fn cdn_control(
    reset_id: &'static str,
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
        .gap_2()
        .child(
            Button::new(reset_id)
                .small()
                .secondary()
                .outline()
                .flex_none()
                .label("恢复自动")
                .on_click(cx.listener(move |view, _, window, cx| {
                    view.edit_settings(window, cx, |settings| *access(&mut settings.media) = None)
                })),
        )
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
}

fn profile_rows(
    card: Card,
    labels: [&'static str; 4],
    profile: &StreamPrefs,
    access: fn(&mut MediaPrefs) -> &mut StreamPrefs,
    cx: &Context<MainView>,
) -> [MediaRow; 4] {
    [
        (
            card,
            labels[0],
            "",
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
            card,
            labels[1],
            "",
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
            card,
            labels[2],
            "优先使用排在前面的视频编码",
            div()
                .id(labels[2])
                .flex()
                .flex_col()
                .w(SELECT_WIDTH)
                .max_w_full()
                .rounded_md()
                .border_1()
                .border_color(control_border(cx))
                .bg(cx.theme().background)
                .children(profile.codecs.iter().enumerate().map(|(index, &codec)| {
                    let size = profile.codecs.len();
                    div()
                        .id(("codec", index))
                        .flex()
                        .items_center()
                        .gap_1()
                        .px_2()
                        .py_0p5()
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
                                Button::new(label)
                                    .ghost()
                                    .icon(icon)
                                    .size(rems(1.75))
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
            card,
            labels[3],
            "",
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
