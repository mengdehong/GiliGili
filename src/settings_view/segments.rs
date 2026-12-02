use giligili::bilibili::segments::{
    Category, PgcKind, Policy, Preferences, server_url, valid_user_id,
};
use gpui_kit::{
    Context, Div, Entity, Window,
    base::input::InputState,
    component::{
        button::Button,
        checkbox::Checkbox,
        menu::{DropdownMenu, PopupMenuItem},
    },
    div,
    prelude::*,
    rems, rgb,
};

use crate::{MainView, ui::Palette};
use super::input_field;

pub(crate) struct SegmentSettings {
    server: Entity<InputState>,
    user_id: Entity<InputState>,
    min_duration: Entity<InputState>,
    error: Option<&'static str>,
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
        Self {
            server,
            user_id,
            min_duration,
            error: None,
        }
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
    pub(super) fn segment_settings(&self, palette: Palette, cx: &Context<Self>) -> Div {
        let fields = &self.segment_settings;
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                Checkbox::new("sponsor-block-enabled")
                    .label("启用 SponsorBlock 空降助手")
                    .checked(self.settings.segments.enabled)
                    .on_change(cx.listener(|view, enabled: &bool, window, cx| {
                        view.edit_settings(window, cx, |settings| {
                            settings.segments.enabled = *enabled
                        });
                    })),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_3()
                    .child(input_field(
                        "服务器地址",
                        "sponsor-block-server",
                        &fields.server,
                    ))
                    .child(input_field(
                        "私人用户 ID",
                        "sponsor-block-user-id",
                        &fields.user_id,
                    ))
                    .child(input_field(
                        "最短片段时长（秒）",
                        "sponsor-block-min-duration",
                        &fields.min_duration,
                    )),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(
                        Button::new("save-sponsor-block")
                            .label("保存空降助手设置")
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.save_segment_settings(window, cx)
                            })),
                    )
                    .children(
                        fields.error.map(|error| {
                            div().text_sm().text_color(rgb(palette.accent)).child(error)
                        }),
                    ),
            )
            .child(
                div().flex().flex_wrap().gap_3().children(
                    Category::ALL.map(|category| {
                        self.segment_policy(PolicySetting::Community(category), cx)
                    }),
                ),
            )
    }

    pub(super) fn pgc_segment_settings(&self, cx: &Context<Self>) -> Div {
        div().flex().flex_wrap().gap_3().children(
            [PgcKind::Opening, PgcKind::Ending]
                .map(|kind| self.segment_policy(PolicySetting::Pgc(kind), cx)),
        )
    }

    fn segment_policy(&self, setting: PolicySetting, cx: &Context<Self>) -> Div {
        let label = setting.label();
        let current = setting.get(&self.settings.segments);
        let view = cx.weak_entity();
        div()
            .flex()
            .justify_between()
            .gap_2()
            .items_center()
            .w(rems(15.))
            .max_w_full()
            .child(div().text_sm().child(label))
            .child(
                Button::new(format!("segment-policy-{label}"))
                    .outline()
                    .label(current.label())
                    .accessibility_label(format!("{label} · {}", current.label()))
                    .dropdown_menu(move |mut menu, _, _| {
                        for policy in Policy::ALL {
                            let view = view.clone();
                            menu = menu.item(PopupMenuItem::new(policy.label()).on_click(
                                move |_, window, cx| {
                                    let _ = view.update(cx, |view, cx| {
                                        view.edit_settings(window, cx, |settings| {
                                            setting.set(&mut settings.segments, policy)
                                        });
                                    });
                                },
                            ));
                        }
                        menu
                    }),
            )
    }

    fn save_segment_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let fields = &self.segment_settings;
        let server = fields.server.read(cx).value().trim().to_owned();
        let user_id = fields.user_id.read(cx).value().trim().to_owned();
        let min_duration = fields
            .min_duration
            .read(cx)
            .value()
            .trim()
            .parse::<f64>()
            .ok()
            .filter(|duration| duration.is_finite() && *duration >= 0.);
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

