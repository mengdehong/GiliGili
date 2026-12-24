use super::*;
use app_core::{
    links::{VideoId, VideoLink},
    streams::CdnTarget,
};
use mobile_client::maintenance::Node;

#[derive(Clone, PartialEq)]
enum Report {
    Idle,
    Running,
    Error(String),
    Done(Vec<(String, String)>),
}

#[derive(Clone, Copy)]
pub(super) struct Panel {
    target: Signal<Option<VideoLink>>,
    report: Signal<Report>,
    request: Task,
}

impl Panel {
    pub(super) fn new(shell: Shell) -> Self {
        let panel = Self {
            target: signal(None),
            report: signal(Report::Idle),
            request: Task::new(),
        };
        effect(move || {
            shell.identity_epoch.get();
            panel.clear();
        });
        panel
    }

    pub(super) fn clear(self) {
        self.request.cancel();
        self.target.set(None);
        self.report.set(Report::Idle);
    }

    pub(super) fn draft(self) -> String {
        self.target.with_untracked(|v| {
            v.as_ref()
                .map_or_else(String::new, |link| link.to_url().to_string())
        })
    }

    pub(super) fn label(self) -> &'static str {
        self.report.with(|v| match v {
            Report::Idle => "开始",
            Report::Running => "取消",
            _ => "重新测试",
        })
    }

    pub(super) fn title(self, shell: Shell) -> String {
        if let Some(link) = self.target.get() {
            let id = match link.id {
                VideoId::Bv(bvid) => bvid.to_string(),
                VideoId::Av(aid) => format!("av{aid}"),
            };
            return match link.part {
                Some(part) => format!("{id} · P{part}"),
                None => id,
            };
        }
        shell.identity_epoch.get();
        shell.cdn_sample.with(|sample| {
            sample
                .as_ref()
                .map_or_else(|| "未设置".to_owned(), |s| format!("最近 · {}", s.title))
        })
    }

    fn complete(self, result: Result<Vec<Node>, RequestError>) {
        let report = match result {
            Err(e) => Report::Error(format!("无法获取播放线路 · {}", describe(&e))),
            Ok(nodes) if nodes.is_empty() => Report::Error("当前画质没有可供测试的播放线路".into()),
            Ok(nodes) => Report::Done(
                nodes
                    .into_iter()
                    .map(|node| {
                        let status = match node.sample {
                            Ok(v) => format!(
                                "{} ms · {:.1} MiB/s",
                                v.latency.as_millis(),
                                v.bytes_per_second as f64 / 1048576.
                            ),
                            Err(RequestError::Retryable(_)) => "测速失败".into(),
                            Err(e) => describe(&e),
                        };
                        (node.host, status)
                    })
                    .collect(),
            ),
        };
        self.report.set(report);
    }
}

impl Editor {
    pub(super) fn set_cdn_target(self, value: &str) {
        let target = if value.trim().is_empty() {
            None
        } else {
            let Some(mut link) = VideoLink::parse(value) else {
                self.text.error.set("请输入有效的视频链接或 BV 号。".into());
                return;
            };
            link.start = None;
            Some(link)
        };
        self.cdn.clear();
        self.cdn.target.set(target);
        self.close_text();
    }

    pub(super) fn test_cdn(self) {
        let panel = self.cdn;
        if panel
            .report
            .with_untracked(|x| matches!(x, Report::Running))
        {
            panel.request.cancel();
            panel.report.set(Report::Idle);
            return;
        }
        let target = panel
            .target
            .get_untracked()
            .map(CdnTarget::Video)
            .or_else(|| self.shell.cdn_sample.get().map(CdnTarget::Recent));
        let Some(target) = target else {
            self.edit_text(Setting::CdnVideo);
            return;
        };
        let client = self.shell.client.get();
        let epoch = self.shell.identity_epoch.get_untracked();
        let options = self
            .shell
            .preferences
            .with_untracked(|p| p.streams(&self.shell.codecs.get()));
        panel.report.set(Report::Running);
        panel.request.start(async move {
            let result = client.test_cdn(target, options).await;
            if self.shell.identity_epoch.get_untracked() == epoch {
                panel.complete(result);
            }
        })
    }

    pub(super) fn cdn_report(self) -> impl IntoElement {
        let ctx = self.shell.ui_ctx;
        dynamic(move || {
            let rows = match self.cdn.report.get() {
                Report::Idle => return None,
                Report::Running => vec![("正在测试播放线路…".to_owned(), String::new())],
                Report::Error(error) => vec![(error, String::new())],
                Report::Done(rows) => rows,
            };
            let count = rows.len();
            Some(
                view()
                    .w_full()
                    .items_center()
                    .pt(px(tokens::space::MD))
                    .child(grouped_surface(
                        ctx,
                        view().w_full().test_id("cdn-report").children(
                            rows.into_iter().enumerate().map(move |(i, (name, value))| {
                                let size =
                                    move || px(TypeScale::for_distance(ctx.get().distance).body);
                                view()
                                    .w_full()
                                    .child(
                                        view()
                                            .w_full()
                                            .when(ctx.get().content_width() > 560., |v| {
                                                v.flex_row().items_center().justify_between()
                                            })
                                            .py(px(tokens::space::SM))
                                            .px(px(tokens::space::MD))
                                            .gap(px(tokens::space::XS))
                                            .child(
                                                text(name)
                                                    .min_w_0()
                                                    .flex_shrink(1.)
                                                    .text_color(tokens::INK)
                                                    .text_size(size),
                                            )
                                            .children((!value.is_empty()).then(|| {
                                                text(value)
                                                    .text_color(tokens::MUTED)
                                                    .text_size(size)
                                            })),
                                    )
                                    .children((i + 1 < count).then(crate::kit::controls::divider))
                            }),
                        ),
                    )),
            )
        })
    }
}
