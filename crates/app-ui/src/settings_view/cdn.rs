use std::num::NonZeroU64;

use app_core::{
    Application, RequestError,
    links::{Bvid, VideoLink},
    pgc::PlaybackEpisode,
    streams::{CdnEndpoint, Codec, StreamOptions},
};
use gpui_kit::{
    Context, Div, Entity, Task, Window,
    base::input::InputState,
    component::{
        ActiveTheme, Disableable, Sizable,
        button::{Button, ButtonVariants},
    },
    div,
    prelude::*,
    rems,
};

use crate::{MainView, preferences::media::MediaPrefs, ui::settings::inset_input};

#[derive(Clone)]
pub(crate) struct CdnSample {
    pub(crate) bvid: Bvid,
    pub(crate) cid: NonZeroU64,
    pub(crate) episode: Option<PlaybackEpisode>,
    pub(crate) title: String,
    pub(crate) quality: u32,
    pub(crate) codec: Option<Codec>,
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

impl CdnTarget {
    fn endpoints(
        self,
        app: &Application,
        prefs: &MediaPrefs,
    ) -> Result<Vec<CdnEndpoint>, RequestError> {
        let account = app.playback_account()?;
        let (bvid, cid, episode, track) = match self {
            Self::Recent(sample) => (
                sample.bvid,
                sample.cid,
                sample.episode,
                Some((sample.quality, sample.codec)),
            ),
            Self::Video(link) => {
                let detail = app.catalog().detail_for_playback(
                    &link.id,
                    account.cookie.as_ref(),
                    account.authenticated,
                )?;
                let cid = detail
                    .part(link.part)
                    .map_err(RequestError::Unavailable)?
                    .cid;
                (detail.bvid, cid, None, None)
            }
        };
        let catalog = app.streams().stream_catalog(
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
        let profile = prefs.stream_profile();
        let mut selection =
            catalog.default_selection(profile.video_quality, profile.audio, &profile.codecs);
        if let Some((quality, codec)) = track
            && let Some(video) = catalog.video_for_quality(quality, codec, &profile.codecs)
        {
            selection.video = video;
        }
        Ok(catalog.cdn_probes(selection))
    }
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
        if self.sample.as_ref().is_none_or(|old| {
            old.bvid != sample.bvid
                || old.cid != sample.cid
                || old.quality != sample.quality
                || old.codec != sample.codec
        }) {
            self.test = CdnTest::Idle;
        }
        self.sample = Some(sample);
    }
}

impl MainView {
    pub(super) fn cdn_test_control(&self, cx: &Context<Self>) -> Div {
        let running = matches!(self.cdn_settings.test, CdnTest::Running { .. });
        let status = match &self.cdn_settings.test {
            CdnTest::Done(Ok(results)) if results.is_empty() => {
                vec![div().text_sm().child("本次播放地址未提供可测速的 CDN。")]
            }
            CdnTest::Done(Ok(results)) => results
                .iter()
                .map(|(host, result)| {
                    let speed = match result {
                        Ok(bytes) => format!("{:.1} MiB/s", *bytes as f64 / 1_048_576.),
                        Err(error) => error.to_string(),
                    };
                    div()
                        .truncate()
                        .text_sm()
                        .child(format!("{host} · {speed}"))
                })
                .collect(),
            CdnTest::Done(Err(error)) => {
                vec![div().text_sm().child(format!("无法获取测速线路。{error}"))]
            }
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
            .children(status)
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
                .spawn(async move { target.endpoints(&resolve, &prefs) })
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
