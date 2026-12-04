use app_core::segments::{Category, PgcKind, Policy, Preferences, server_url, valid_user_id};
use gpui_kit::{
    Context, Div, Entity, Subscription, Window,
    base::input::{InputEvent, InputState},
    component::{
        Disableable, Sizable,
        button::{Button, ButtonVariants},
        switch::Switch,
    },
    div,
    prelude::*,
    rems,
};

use crate::ui::settings::{action_footer, form_grid, form_status};

use super::{
    DataSettings, choice, choices,
    controls::{field, numeric_input},
    input_field,
};
use crate::MainView;

pub(crate) struct SegmentSettings {
    server: Entity<InputState>,
    user_id: Entity<InputState>,
    min_duration: Entity<InputState>,
    error: Option<&'static str>,
    _input_events: [Subscription; 3],
}

impl SegmentSettings {
    pub(crate) fn new(
        prefs: &Preferences,
        window: &mut Window,
        cx: &mut Context<MainView>,
    ) -> Self {
        let server = cx.new(|cx| {
            let mut input = InputState::new(window, cx);
            input.set_value(prefs.server.clone(), window, cx);
            input
        });
        let user_id = cx.new(|cx| {
            let mut input = InputState::new(window, cx)
                .masked(true)
                .placeholder("至少 30 个字符");
            input.set_value(prefs.user_id.clone(), window, cx);
            input
        });
        let min_duration = cx.new(|cx| {
            let mut input = InputState::new(window, cx);
            input.set_value(prefs.min_duration.to_string(), window, cx);
            input
        });
        let input_events = [&server, &user_id, &min_duration].map(|input| {
            cx.subscribe(input, |view, _, event, cx| {
                if matches!(event, InputEvent::Change) {
                    view.segment_settings.error = None;
                    cx.notify();
                }
            })
        });
        Self {
            server,
            user_id,
            min_duration,
            error: None,
            _input_events: input_events,
        }
    }

    fn min_duration(&self, cx: &Context<MainView>) -> Option<f64> {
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

impl MainView {
    pub(super) fn sponsor_block_switch(&self, cx: &Context<Self>) -> Switch {
        self.settings_toggle(
            "sponsor-block-enabled",
            "启用 SponsorBlock 空降助手",
            self.settings.segments.enabled,
            |settings| &mut settings.segments.enabled,
            cx,
        )
    }

    pub(super) fn segment_settings(&self, row_width: f32, cx: &Context<Self>) -> Div {
        let fields = &self.segment_settings;
        let prefs = &self.settings.segments;
        let changed = fields.server.read(cx).value().trim() != prefs.server
            || fields.user_id.read(cx).value().trim() != prefs.user_id
            || fields.min_duration(cx) != Some(prefs.min_duration);

        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(input_field("服务器地址", "sponsor-block-server", &fields.server, cx).w_full())
            .child(
                form_grid(row_width)
                    .child(
                        input_field("私人用户 ID", "sponsor-block-user-id", &fields.user_id, cx)
                            .w_full(),
                    )
                    .child(field(
                        "最短片段时长",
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
                    .disabled(!changed || DataSettings::busy(cx))
                    .label("应用设置")
                    .on_click(
                        cx.listener(|view, _, window, cx| view.save_segment_settings(window, cx)),
                    )]),
            ))
            .child(form_grid(row_width).children(Category::ALL.map(|category| {
                self.segment_policy(PolicySetting::Community(category), category.label(), cx)
            })))
    }

    pub(super) fn pgc_segment_settings(&self, cx: &Context<Self>) -> Div {
        div()
            .flex()
            .flex_wrap()
            .gap_x_3()
            .gap_y_2()
            .max_w_full()
            .children(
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
        div()
            .flex()
            .justify_between()
            .gap_2()
            .items_center()
            .min_w_0()
            .child(div().text_sm().child(visible_label))
            .child(div().w(rems(7.)).flex_none().child(choice(
                format!("segment-policy-{label}"),
                label,
                Policy::ALL.map(|policy| (policy, policy.label())),
                (current, current.label()),
                move |view, policy, window, cx| {
                    view.edit_settings(window, cx, |settings| {
                        setting.set(&mut settings.segments, policy)
                    });
                },
                cx,
            )))
    }

    fn save_segment_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let fields = &self.segment_settings;
        let server = fields.server.read(cx).value().trim().to_owned();
        let user_id = fields.user_id.read(cx).value().trim().to_owned();
        let min_duration = fields.min_duration(cx);
        self.segment_settings.error = server_url(&server)
            .err()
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
}
