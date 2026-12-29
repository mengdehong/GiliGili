use app_core::{
    RequestError,
    streams::{CdnMeasurement, CdnTarget},
};
use gpui_kit::{
    Context, Div, Entity, Task, Window,
    base::input::InputState,
    component::{ActiveTheme, Disableable},
    div,
    prelude::*,
};

use ui_core::playback::CdnSample;

use crate::{
    SettingsView,
    ui::settings::{inset_input, SettingRow, RowLayout, SECTION_GAP, section, hint},
};

pub(super) const SUMMARY: &str = "测试节点延迟与速率";

type CdnResults = Vec<(String, Result<CdnMeasurement, RequestError>)>;

#[derive(Default)]
enum CdnTest {
    #[default]
    Idle,
    Running {
        _task: Task<()>,
    },
    Done(Result<CdnResults, RequestError>),
}

pub(crate) struct CdnSettings {
    input: Entity<InputState>,
    sample: Option<CdnSample>,
    test: CdnTest,
}

impl CdnSettings {
    pub(crate) fn new(window: &mut Window, cx: &mut Context<SettingsView>) -> Self {
        Self {
            input: cx.new(|cx| InputState::new(window, cx).placeholder("视频链接或 BV 号")),
            sample: None,
            test: CdnTest::Idle,
        }
    }

    pub(super) fn summary(&self) -> String {
        match &self.test {
            CdnTest::Idle => SUMMARY.into(),
            CdnTest::Running { .. } => "正在测速…".into(),
            CdnTest::Done(Ok(results)) if results.is_empty() => "暂无可测线路".into(),
            CdnTest::Done(Ok(results)) => {
                let count = results.iter().filter(|(_, result)| result.is_ok()).count();
                format!("{count} / {} 条线路可用", results.len())
            }
            CdnTest::Done(Err(_)) => "测速失败".into(),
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

impl SettingsView {
    pub(super) fn cdn_test_control(&self, cx: &Context<Self>) -> Div {
        let running = matches!(self.cdn_settings.test, CdnTest::Running { .. });
        let input = inset_input(&self.cdn_settings.input, cx)
            .w_full()
            .accessibility_id("cdn-test-video")
            .disabled(running);
        let test = crate::controls::secondary_button("test-video-cdn")
            .flex_none()
            .label(if running { "正在测速…" } else { "测试 CDN" })
            .disabled(running)
            .on_click(cx.listener(|view, _, _, cx| view.test_video_cdn(cx)));
        let form = div()
            .flex()
            .items_center()
            .gap_2()
            .child(div().flex_1().min_w_0().child(input))
            .child(test);
        let sample = self.cdn_settings.sample.as_ref().map(|sample| {
            div()
                .truncate()
                .child(format!("留空时测试最近播放的视频 · {}", sample.title))
                .into_any_element()
        });
        let row = SettingRow::new("视频链接或 BV 号", form)
            .layout(RowLayout::Editor)
            .status(sample)
            .render(cx);
        let mut body =
            div()
                .flex()
                .flex_col()
                .gap(SECTION_GAP)
                .child(section("测速目标", None, [row], cx));
        if let CdnTest::Done(result) = &self.cdn_settings.test {
            let results = match result {
                Ok(results) if results.is_empty() => {
                    vec![hint("本次播放地址未提供可测速的 CDN。", cx).p_3()]
                }
                Ok(results) => results
                    .iter()
                    .map(|(host, result)| {
                        let status = match result {
                            Ok(sample) => div()
                                .flex()
                                .items_center()
                                .gap_3()
                                .text_sm()
                                .font_features(crate::ui::tabular_numbers())
                                .child(
                                    div()
                                        .min_w(crate::ui::rem(76.))
                                        .text_right()
                                        .child(format!("{} ms", sample.latency.as_millis())),
                                )
                                .child(div().min_w(crate::ui::rem(104.)).text_right().child(format!(
                                    "{:.1} MiB/s",
                                    sample.bytes_per_second as f64 / 1_048_576.
                                ))),
                            Err(error) => hint(error.to_string(), cx).text_color(cx.theme().danger),
                        };
                        SettingRow::new(host.clone(), status).render(cx)
                    })
                    .collect(),
                Err(error) => vec![
                    hint(format!("无法获取测速线路。{error}"), cx)
                        .p_3()
                        .text_color(cx.theme().danger),
                ],
            };
            body = body.child(section("测速结果", None, results, cx));
        }
        body
    }

    fn test_video_cdn(&mut self, cx: &mut Context<Self>) {
        if matches!(self.cdn_settings.test, CdnTest::Running { .. }) {
            return;
        }
        let value = self.cdn_settings.input.read(cx).value();
        let target = CdnTarget::parse(&value, self.cdn_settings.sample.as_ref());
        let Some(target) = target else {
            self.cdn_settings.test =
                CdnTest::Done(Err(RequestError::Unavailable("请输入有效的视频链接或 BV 号。".into())));
            cx.notify();
            return;
        };
        let api = crate::application(cx);
        let prefs = self.settings.media.stream.clone();
        let task = cx.spawn(async move |view, cx| {
            let resolve = api.clone();
            let endpoints = cx
                .background_executor()
                .spawn(async move {
                    target.endpoints(&resolve, prefs.video_quality, prefs.audio, &prefs.codecs)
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
