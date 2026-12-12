use ui_core::services::DataWork;

use std::{
    collections::BTreeSet,
    time::{Duration, Instant},
};

use app_core::segments::{
    Category, ConnectionError, PgcKind, Policy, Preferences, server_url, valid_user_id,
};
use gpui_kit::{
    Context, Div, Entity, Focusable, Stateful, Subscription, Task, Window,
    assets::IconName,
    base::input::{InputEvent, InputState},
    component::{
        Disableable, Icon, Sizable,
        button::{Button, ButtonVariants},
        switch::Switch,
        tooltip::Tooltip,
    },
    div,
    prelude::*,
    px, rems, rgb,
};

use crate::ui::{
    Palette,
    settings::{
        LABEL_SIZE, SECTION_PADDING, action_footer, form_grid, form_status, hint, inset_input,
        row_inset, settings_switch,
    },
    theme::segment_color,
};

use super::{
    choice, choices,
    controls::{field, numeric_input},
    input_field,
};
use crate::{SettingsView, sponsor};

pub(super) const SPONSOR_BLOCK_TITLE: &str = "空降助手 · SponsorBlock";
const COMMUNITY: &str = "社区服务";
const COMMUNITY_HELP: &str =
    "社区提供的片段标记，自动跳过赞助、推广等内容。\n启用后会向社区服务器发送视频标识。";
const SERVER: &str = "服务器地址";
const SERVER_HELP: &str = "公共社区服务器可能随时变更或停服，可自行填写社区镜像或自建服务地址。";
const USER_ID: &str = "私人用户 ID";
const MIN_DURATION: &str = "最短片段时长";
const PRIMARY: [Category; 6] = [
    Category::Sponsor,
    Category::Selfpromo,
    Category::Interaction,
    Category::Intro,
    Category::Outro,
    Category::PoiHighlight,
];

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Disclosure {
    Categories,
    Server,
}

impl Disclosure {
    fn title(self) -> &'static str {
        match self {
            Self::Categories => "更多片段类型",
            Self::Server => "服务器与高级设置",
        }
    }
}

pub(super) fn matches(query: &str) -> bool {
    [
        Disclosure::Categories.title(),
        Disclosure::Server.title(),
        COMMUNITY,
        SERVER,
        USER_ID,
        MIN_DURATION,
    ]
    .into_iter()
    .chain(Category::ALL.map(Category::label))
    .any(|label| label.to_lowercase().contains(query))
}

pub(crate) struct SegmentSettings {
    expanded: BTreeSet<Disclosure>,
    server: Entity<InputState>,
    user_id: Entity<InputState>,
    min_duration: Entity<InputState>,
    error: Option<&'static str>,
    probe: Probe,
    _input_events: [Subscription; 3],
}

enum Probe {
    Idle,
    Pending { _task: Task<()> },
    Complete(Result<Duration, ConnectionError>),
}

impl Probe {
    fn pending(&self) -> bool {
        matches!(self, Self::Pending { .. })
    }

    fn feedback(&self, palette: Palette, cx: &Context<SettingsView>) -> Option<Div> {
        Some(match self {
            Self::Idle => return None,
            Self::Pending { .. } => hint("正在测试连接…", cx),
            Self::Complete(Ok(elapsed)) => hint(format!("可用 · {} ms", elapsed.as_millis()), cx)
                .text_color(rgb(palette.success.ink)),
            Self::Complete(Err(error)) => {
                hint(error.to_string(), cx).text_color(rgb(palette.warning.ink))
            }
        })
    }
}

impl SegmentSettings {
    pub(crate) fn new(prefs: &Preferences, window: &mut Window, cx: &mut Context<SettingsView>) -> Self {
        let server = cx.new(|cx| {
            let mut input = InputState::new(window, cx).placeholder(Preferences::DEFAULT_SERVER);
            input.set_value(prefs.server.clone(), window, cx);
            input
        });
        let user_id = cx.new(|cx| {
            let mut input = InputState::new(window, cx).masked(true).placeholder("至少 30 个字符");
            input.set_value(prefs.user_id.clone(), window, cx);
            input
        });
        let min_duration = cx.new(|cx| {
            let mut input = InputState::new(window, cx);
            input.set_value(prefs.min_duration.to_string(), window, cx);
            input
        });
        let input_events =
            [(&server, true), (&user_id, false), (&min_duration, false)].map(|(input, is_server)| {
                cx.subscribe(input, move |view, _, event, cx| {
                    if matches!(event, InputEvent::Change) {
                        view.segment_settings.error = None;
                        if is_server {
                            view.segment_settings.probe = Probe::Idle;
                        }
                        cx.notify();
                    }
                })
            });
        Self {
            expanded: BTreeSet::new(),
            server,
            user_id,
            min_duration,
            error: None,
            probe: Probe::Idle,
            _input_events: input_events,
        }
    }

    fn min_duration(&self, cx: &Context<SettingsView>) -> Option<f64> {
        self.min_duration
            .read(cx)
            .value()
            .trim()
            .parse::<f64>()
            .ok()
            .filter(|duration| duration.is_finite() && *duration >= 0.)
    }
}

#[derive(Clone, Copy)]
enum PolicySetting {
    Community(Category),
    Pgc(PgcKind),
}

impl PolicySetting {
    fn label(self) -> &'static str {
        match self {
            Self::Community(category) => category.label(),
            Self::Pgc(kind) => kind.label(),
        }
    }

    fn get(self, prefs: &Preferences) -> Policy {
        match self {
            Self::Community(category) => prefs.for_category(category),
            Self::Pgc(kind) => prefs.for_pgc(kind),
        }
    }

    fn policy_label(self, policy: Policy) -> &'static str {
        match (self, policy) {
            (Self::Community(_), Policy::ShowOnly) => "仅标记",
            (Self::Community(_), Policy::Disabled) => "关闭",
            _ => policy.label(),
        }
    }

    fn set(self, prefs: &mut Preferences, policy: Policy) {
        match self {
            Self::Community(category) => {
                prefs.categories.insert(category, policy);
            }
            Self::Pgc(PgcKind::Opening) => prefs.opening = policy,
            Self::Pgc(PgcKind::Ending) => prefs.ending = policy,
        }
    }
}

impl SettingsView {
    fn sponsor_block_switch(&self, cx: &Context<Self>) -> Switch {
        settings_switch(
            "sponsor-block-enabled",
            "启用 SponsorBlock 空降助手",
            self.settings.segments.enabled,
            cx,
        )
        .on_change(cx.listener(|view, &enabled, window, cx| {
            let previous = view.settings.segments.server.clone();
            view.edit_settings(window, cx, |settings| settings.segments.set_enabled(enabled));
            let server = &view.settings.segments.server;
            if *server != previous {
                view.segment_settings.server.update(cx, |input, cx| {
                    input.set_value(server.clone(), window, cx);
                });
            }
            if !view.settings.segments.enabled {
                view.segment_settings.expanded.clear();
                view.segment_settings.probe = Probe::Idle;
            } else if view.settings.segments.configured_server().is_none() {
                view.segment_settings.expanded.insert(Disclosure::Server);
            }
        }))
    }

    pub(super) fn sponsor_block_rows(
        &self,
        row_width: f32,
        palette: Palette,
        cx: &Context<Self>,
    ) -> impl Iterator<Item = Stateful<Div>> {
        let prefs = &self.settings.segments;
        let header = row_inset()
            .id("sponsor-block-header")
            .flex()
            .items_center()
            .gap_2()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_x_2()
                    .child(div().text_size(LABEL_SIZE).child(SPONSOR_BLOCK_TITLE))
                    .child(
                        div()
                            .id("sponsor-community-info")
                            .flex()
                            .items_start()
                            .gap_0p5()
                            .text_color(rgb(palette.muted))
                            .hover(|style| style.text_color(rgb(palette.ink)))
                            .child(hint(COMMUNITY, cx).px_2().rounded_full().bg(rgb(palette.hover)))
                            .child(Icon::new(IconName::Info).size(rems(0.85)))
                            .tooltip(|window, cx| {
                                Tooltip::new(COMMUNITY_HELP)
                                    .text_center()
                                    .py_1()
                                    .max_w(window.viewport_size().width - px(32.))
                                    .build(window, cx)
                            }),
                    ),
            )
            .child(self.sponsor_block_switch(cx).flex_none());
        let mut rows = vec![header];
        if !prefs.enabled {
            return rows.into_iter();
        }
        let notice = sponsor::notice(prefs, cx);
        if let Some(notice) = notice {
            rows.push(self.sponsor_notice(notice, palette, cx));
        }
        let host = prefs.configured_server().map(|server| server.authority().to_owned());
        let server_summary = match (notice, host) {
            (Some(notice), Some(host)) => format!("{} · {host}", notice.label()),
            (Some(notice), None) => notice.label().to_owned(),
            (None, host) => host.unwrap_or_default(),
        };
        let server_summary = div()
            .min_w_0()
            .flex()
            .items_center()
            .gap_1()
            .children(notice.map(|_| {
                div()
                    .size(px(6.))
                    .flex_none()
                    .rounded_full()
                    .bg(rgb(palette.warning.ink))
            }))
            .child(
                hint(server_summary, cx)
                    .min_w_0()
                    .truncate()
                    .when(notice.is_some(), |summary| summary.text_color(rgb(palette.warning.ink))),
            );
        rows.extend([
            row_inset()
                .id("sponsor-block-primary")
                .child(self.category_grid(PRIMARY, row_width, cx)),
            self.segment_disclosure(
                Disclosure::Categories,
                hint(format!("{} 项", Category::ALL.len() - PRIMARY.len()), cx).truncate(),
                || {
                    self.category_grid(
                        Category::ALL.into_iter().filter(|category| !PRIMARY.contains(category)),
                        row_width,
                        cx,
                    )
                },
                cx,
            ),
            self.segment_disclosure(
                Disclosure::Server,
                server_summary,
                || self.segment_server_form(row_width, palette, cx),
                cx,
            ),
        ]);
        rows.into_iter()
    }

    fn sponsor_notice(
        &self,
        notice: sponsor::Notice,
        palette: Palette,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        row_inset()
            .id("sponsor-block-notice")
            .bg(rgb(palette.warning.tint))
            .flex()
            .items_center()
            .gap_2()
            .child(
                Icon::new(IconName::TriangleAlert)
                    .size(rems(1.))
                    .flex_none()
                    .text_color(rgb(palette.warning.ink)),
            )
            .child(
                hint(notice.message(), cx)
                    .flex_1()
                    .min_w_0()
                    .text_color(rgb(palette.warning.ink)),
            )
            .child(
                Button::new("configure-sponsor-server")
                    .ghost()
                    .small()
                    .label("去配置")
                    .on_click(cx.listener(|view, _, window, cx| {
                        view.segment_settings.expanded.insert(Disclosure::Server);
                        view.recheck_sponsor_server(cx);
                        cx.defer_in(window, |view, window, cx| {
                            view.segment_settings.server.read(cx).focus_handle(cx).focus(window, cx);
                        });
                        cx.notify();
                    })),
            )
    }

    fn category_grid(
        &self,
        categories: impl IntoIterator<Item = Category>,
        row_width: f32,
        cx: &Context<Self>,
    ) -> Div {
        form_grid(row_width)
            .gap_y_2()
            .children(categories.into_iter().map(|category| {
                self.segment_policy(PolicySetting::Community(category), category.label(), cx)
            }))
    }

    fn segment_disclosure(
        &self,
        disclosure: Disclosure,
        summary: Div,
        content: impl FnOnce() -> Div,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let open = self.segment_settings.expanded.contains(&disclosure);
        let title = disclosure.title();
        div()
            .id(title)
            .child(
                Button::new("toggle")
                    .ghost()
                    .w_full()
                    .h(rems(40. / 14.))
                    .px(rems(SECTION_PADDING / 14.))
                    .accessibility_label(title)
                    .aria_expanded(open)
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div().flex_1().min_w_0().truncate().text_size(LABEL_SIZE).child(title),
                            )
                            .child(summary.min_w_0().max_w(rems(16.)))
                            .child(
                                Icon::new(if open {
                                    IconName::ChevronDown
                                } else {
                                    IconName::ChevronRight
                                })
                                .size(rems(12. / 14.)),
                            ),
                    )
                    .on_click(cx.listener(move |view, _, _, cx| {
                        let expanded = &mut view.segment_settings.expanded;
                        if !expanded.insert(disclosure) {
                            expanded.remove(&disclosure);
                        } else if disclosure == Disclosure::Server {
                            view.recheck_sponsor_server(cx);
                        }
                        cx.notify();
                    })),
            )
            .children(open.then(|| row_inset().child(content())))
    }

    fn segment_server_form(&self, row_width: f32, palette: Palette, cx: &Context<Self>) -> Div {
        let fields = &self.segment_settings;
        let prefs = &self.settings.segments;
        let changed = fields.server.read(cx).value().trim() != prefs.server
            || fields.user_id.read(cx).value().trim() != prefs.user_id
            || fields.min_duration(cx) != Some(prefs.min_duration);

        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(div().text_size(LABEL_SIZE).child(SERVER))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_2()
                            .child(
                                div().flex_1().min_w(rems(11.)).max_w_full().child(
                                    inset_input(&fields.server, cx)
                                        .accessibility_id("sponsor-block-server")
                                        .w_full(),
                                ),
                            )
                            .child(
                                Button::new("restore-sponsor-server")
                                    .ghost()
                                    .small()
                                    .label("恢复默认地址")
                                    .disabled(
                                        fields.server.read(cx).value().trim()
                                            == Preferences::DEFAULT_SERVER,
                                    )
                                    .on_click(cx.listener(|view, _, window, cx| {
                                        view.segment_settings.server.update(cx, |input, cx| {
                                            input.set_value(Preferences::DEFAULT_SERVER, window, cx);
                                        });
                                    })),
                            )
                            .child(
                                Button::new("test-sponsor-server")
                                    .secondary()
                                    .outline()
                                    .small()
                                    .label("测试连接")
                                    .disabled(
                                        fields.server.read(cx).value().trim().is_empty()
                                            || fields.probe.pending(),
                                    )
                                    .on_click(
                                        cx.listener(|view, _, _, cx| view.test_sponsor_server(cx)),
                                    ),
                            ),
                    )
                    .child(hint(SERVER_HELP, cx))
                    .children(fields.probe.feedback(palette, cx)),
            )
            .child(
                form_grid(row_width)
                    .child(input_field(USER_ID, "sponsor-block-user-id", &fields.user_id, cx).w_full())
                    .child(field(
                        MIN_DURATION,
                        None,
                        numeric_input(&fields.min_duration, "秒", cx)
                            .accessibility_id("sponsor-block-min-duration"),
                        cx,
                    )),
            )
            .child(action_footer(
                Some(form_status(changed, fields.error, "已应用", cx)),
                choices([Button::new("save-sponsor-block")
                    .secondary()
                    .outline()
                    .small()
                    .disabled(!changed || DataWork::busy(cx))
                    .label("应用设置")
                    .on_click(
                        cx.listener(|view, _, window, cx| view.save_segment_settings(window, cx)),
                    )]),
            ))
    }

    pub(super) fn pgc_segment_settings(&self, cx: &Context<Self>) -> Div {
        div().flex().flex_wrap().gap_x_3().gap_y_2().max_w_full().children(
            [(PgcKind::Opening, "片头"), (PgcKind::Ending, "片尾")]
                .map(|(kind, label)| self.segment_policy(PolicySetting::Pgc(kind), label, cx)),
        )
    }

    fn segment_policy(
        &self,
        setting: PolicySetting,
        visible_label: &'static str,
        cx: &Context<Self>,
    ) -> Div {
        let label = setting.label();
        let current = setting.get(&self.settings.segments);
        let (color, muted) = match setting {
            PolicySetting::Community(category) => (
                Some(segment_color(category)),
                matches!(current, Policy::ShowOnly | Policy::Disabled),
            ),
            PolicySetting::Pgc(_) => (None, false),
        };
        div()
            .flex()
            .justify_between()
            .gap_2()
            .items_center()
            .min_w_0()
            .child(
                div()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap_2()
                    .children(color.map(|color| div().size(px(6.)).flex_none().rounded_full().bg(color)))
                    .child(div().text_sm().child(visible_label)),
            )
            .child(
                div().w(rems(7.)).flex_none().child(
                    choice(
                        format!("segment-policy-{label}"),
                        label,
                        Policy::ALL.map(|policy| (policy, setting.policy_label(policy))),
                        (current, setting.policy_label(current)),
                        move |view, policy, window, cx| {
                            view.edit_settings(window, cx, |settings| {
                                setting.set(&mut settings.segments, policy)
                            });
                        },
                        cx,
                    )
                    .muted(muted),
                ),
            )
    }

    fn save_segment_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let fields = &self.segment_settings;
        let server = fields.server.read(cx).value().trim().to_owned();
        let user_id = fields.user_id.read(cx).value().trim().to_owned();
        let min_duration = fields.min_duration(cx);
        let server_error = if server.is_empty() {
            None
        } else {
            server_url(&server).err()
        };
        self.segment_settings.error = server_error
            .or_else(|| {
                (!user_id.is_empty() && !valid_user_id(&user_id))
                    .then_some("私人用户 ID 至少需要 30 个字符，且不能包含空白。")
            })
            .or_else(|| min_duration.is_none().then_some("请输入有效的非负时长。"));
        if self.segment_settings.error.is_some() {
            cx.notify();
            return;
        }
        self.edit_settings(window, cx, |settings| {
            settings.segments.server = server;
            settings.segments.user_id = user_id;
            settings.segments.min_duration = min_duration.unwrap_or_default();
        });
    }

    pub(crate) fn recheck_sponsor_server(&mut self, cx: &mut Context<Self>) {
        if matches!(
            sponsor::notice(&self.settings.segments, cx),
            Some(sponsor::Notice::ConnectionFailed)
        ) && self.segment_settings.server.read(cx).value().trim() == self.settings.segments.server
        {
            self.test_sponsor_server(cx);
        }
    }

    fn test_sponsor_server(&mut self, cx: &mut Context<Self>) {
        let fields = &mut self.segment_settings;
        if fields.probe.pending() {
            return;
        }
        let Ok(server) = server_url(&fields.server.read(cx).value()) else {
            fields.probe = Probe::Complete(Err(ConnectionError::InvalidAddress));
            cx.notify();
            return;
        };
        let attempt = sponsor::connection(cx).update(cx, |state, _| state.begin_probe(&server));
        let api = crate::application(cx);
        let task = cx.spawn(async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let start = Instant::now();
                    api.segments().probe_server(&server).map(|()| start.elapsed())
                })
                .await;
            let _ = view.update(cx, |view, cx| {
                if let Some(attempt) = attempt {
                    sponsor::finish(attempt, result.map(|_| ()), cx);
                }
                view.segment_settings.probe = Probe::Complete(result);
                cx.notify();
            });
        });
        fields.probe = Probe::Pending { _task: task };
        cx.notify();
    }
}
