use app_core::{
    RequestError,
    streams::{CdnMeasurement, CdnTarget},
};
use gpui_kit::{Context, Div, Task, div, prelude::*};
use ui_core::playback::CdnSample;
use ui_nsh_widgets::settings::{Editor, FieldKind, Edit};
use crate::{
    SettingsView, Form, Control, Row,
    host::{self, Draft},
    ui::settings::{section, SECTION_GAP},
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

#[derive(Default)]
pub(crate) struct CdnSettings {
    input: Draft,
    sample: Option<CdnSample>,
    test: CdnTest,
}

impl CdnSettings {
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
        let editor = Editor {
            title: "视频链接或 BV 号",
            help: "",
            placeholder: "视频链接或 BV 号",
            enabled: !running,
            kind: FieldKind::Action(if running { "正在测速…" } else { "测试 CDN" }),
            error: None,
        };
        let input = host::editor(editor, &self.cdn_settings.input, cx, |view, event, _, cx| {
            if let Edit::Submit(text) = event {
                view.test_video_cdn(&text, cx);
            }
        });
        let mut sample = Form::default();
        if let Some(recent) = &self.cdn_settings.sample {
            let mut row = Row::new("留空时测试最近播放的视频", Control::Actions(Vec::new()));
            row.subtitle = Some(recent.title.to_string());
            sample.bind(row, cx, |_, _, _, _| {});
        }
        let target = div()
            .child(input)
            .children((!sample.is_empty()).then(|| sample.render("cdn-recent", None, None, false)));
        let mut body =
            div()
                .flex()
                .flex_col()
                .gap(SECTION_GAP)
                .child(section("测速目标", None, [target], cx));
        if let CdnTest::Done(result) = &self.cdn_settings.test {
            let mut form = Form::default();
            let mut add = |host: &str, result: Result<String, String>| {
                let mut row = Row::new("CDN", Control::Actions(Vec::new()));
                row.subtitle = Some(host.to_owned());
                match result {
                    Ok(v) => row.control = Control::Value(v),
                    Err(e) => row.status = Some(e),
                }
                form.bind(row, cx, |_, _, _, _| {});
            };
            match result {
                Ok(items) if items.is_empty() => {
                    add("本次播放地址未提供可测速的 CDN。", Ok(String::new()))
                }
                Ok(items) => {
                    for (host, sample) in items {
                        add(
                            host,
                            sample
                                .as_ref()
                                .map(|s| {
                                    format!(
                                        "{} ms · {:.1} MiB/s",
                                        s.latency.as_millis(),
                                        s.bytes_per_second as f64 / 1_048_576.
                                    )
                                })
                                .map_err(ToString::to_string),
                        );
                    }
                }
                Err(e) => add("测速失败", Err(format!("无法获取测速线路。{e}"))),
            }
            body = body.child(form.render("cdn-results", Some("测速结果"), None, self.narrow()));
        }
        body
    }

    fn test_video_cdn(&mut self, value: &str, cx: &mut Context<Self>) {
        if matches!(self.cdn_settings.test, CdnTest::Running { .. }) {
            return;
        }
        let target = CdnTarget::parse(value, self.cdn_settings.sample.as_ref());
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
