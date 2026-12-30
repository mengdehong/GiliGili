use super::*;
use crate::{
    kit::controls::{ButtonVariant, button},
    theme::icons::{Brand, EXTERNAL, STAR, icon},
    updates::{CardSnapshot, PrimaryAction, ProgressBar, VERSION},
};
use ui_nsh_widgets::{
    focus::{focus_border_width, shows_focus},
    tokens::ControlContext,
};

const SUPPORT_TEXT: &str = "如果觉得好用，求个免费的 Star 支持～";
const SINGLE_LINE_MIN_WIDTH: f32 = 640.;
const PROGRESS_HEIGHT: f32 = 3.;

fn version_pill(ctx: Memo<policy::UiContext>) -> View {
    view()
        .px(px(6.))
        .py(px(2.))
        .flex_none()
        .rounded(px(tokens::radius::XS))
        .bg(tokens::SEGMENT_TROUGH)
        .child(
            text(format!("v{VERSION}"))
                .text_size(move || px(TypeScale::for_distance(ctx.get().distance).meta))
                .text_color(tokens::MUTED)
                .number_of_lines(1),
        )
}

fn link_button(
    ctx: Memo<policy::UiContext>,
    id: &'static str,
    leading: Option<&'static str>,
    caption: &'static str,
    variant: ButtonVariant,
    press: impl Fn() + 'static,
) -> View {
    let base = button(
        ctx,
        leading,
        caption,
        variant,
        || false,
        || false,
        || true,
        press,
    );
    base.test_id(id)
        .child(icon(EXTERNAL, 13., || tokens::MUTED.rgba()))
}

fn compact_cancel_label(label: &'static str, single_line: bool) -> &'static str {
    if single_line {
        return label;
    }
    match label {
        "取消检查" | "取消更新" => "取消",
        "丢弃安装包" => "丢弃",
        other => other,
    }
}

fn progress_slot(bar: Option<ProgressBar>) -> View {
    let active = bar.is_some();
    view()
        .w_full()
        .h(px(PROGRESS_HEIGHT))
        .rounded(px(PROGRESS_HEIGHT * 0.5))
        .overflow_hidden()
        .bg(move || {
            if active {
                tokens::SEGMENT_TROUGH.rgba()
            } else {
                tokens::transparent()
            }
        })
        .children(bar.map(|progress| {
            let fill = match progress {
                ProgressBar::Download(fraction) => view()
                    .h_full()
                    .w(relative(fraction.clamp(0.02, 1.)))
                    .rounded(px(PROGRESS_HEIGHT * 0.5))
                    .bg(tokens::ACCENT),
                ProgressBar::Busy => view()
                    .h_full()
                    .w(relative(0.35))
                    .rounded(px(PROGRESS_HEIGHT * 0.5))
                    .bg(move || tokens::ACCENT.rgba().opacity(0.65)),
            };
            view()
                .test_id("app-update-progress")
                .size_full()
                .child(fill)
        }))
}

fn render_update_card(
    ctx: Memo<policy::UiContext>,
    card: CardSnapshot,
    brand: Brand,
    single_line: bool,
    on_notes: impl Fn(String) + Copy + 'static,
    on_cancel: impl Fn() + Copy + 'static,
    on_action: impl Fn(PrimaryAction) + Copy + 'static,
) -> View {
    let row_h = move || px(ctx.get().controls().scale.pill_height.max(32.));
    let status_text = card.status;
    let failed = card.failed;
    let notes = card.notes_url.map(move |url| {
        link_button(
            ctx,
            "app-update-notes",
            None,
            "更新日志",
            ButtonVariant::Ghost,
            move || on_notes(url.clone()),
        )
    });
    let status = text(status_text)
        .test_id("app-update-status")
        .min_w_0()
        .flex_shrink(1.)
        .number_of_lines(1)
        .text_size(move || px(TypeScale::for_distance(ctx.get().distance).meta))
        .text_color(move || {
            if failed {
                tokens::status::DANGER.rgba()
            } else {
                tokens::MUTED.rgba()
            }
        });
    let percent = card.percent.map(move |value| {
        text(value)
            .test_id("app-update-percent")
            .flex_none()
            .text_size(move || px(TypeScale::for_distance(ctx.get().distance).meta))
            .text_color(tokens::MUTED)
            .number_of_lines(1)
    });
    let cancel_btn = card.cancel.map(move |label| {
        button(
            ctx,
            None,
            compact_cancel_label(label, single_line),
            ButtonVariant::Outlined,
            || false,
            || false,
            || true,
            on_cancel,
        )
        .test_id("app-update-cancel")
    });
    let action_btn = card.action.map(move |kind| {
        let variant = if kind.is_primary() {
            ButtonVariant::Primary
        } else {
            ButtonVariant::Outlined
        };
        button(
            ctx,
            None,
            kind.label(),
            variant,
            || false,
            || false,
            || true,
            move || on_action(kind),
        )
        .test_id("app-update-action")
    });

    let identity = view()
        .flex_none()
        .flex_row()
        .items_center()
        .gap(px(tokens::space::SM))
        .child(brand.badge())
        .child(
            text(app_core::APP_NAME)
                .text_size(move || px(TypeScale::for_distance(ctx.get().distance).body))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(tokens::INK)
                .number_of_lines(1),
        )
        .child(version_pill(ctx));

    let body = if single_line {
        view()
            .w_full()
            .h(row_h)
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(tokens::space::SM))
            .child(
                view()
                    .flex_none()
                    .flex_row()
                    .items_center()
                    .gap(px(tokens::space::XS))
                    .child(identity)
                    .children(notes),
            )
            .child(
                view()
                    .flex_1()
                    .min_w_0()
                    .flex_row()
                    .items_center()
                    .justify_end()
                    .gap(px(tokens::space::SM))
                    .child(status)
                    .children(percent)
                    .children(cancel_btn)
                    .children(action_btn),
            )
    } else {
        view()
            .w_full()
            .flex_col()
            .gap(px(tokens::space::XS))
            .child(
                view()
                    .w_full()
                    .h(row_h)
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(tokens::space::SM))
                    .child(identity)
                    .children(notes),
            )
            .child(
                view()
                    .w_full()
                    .h(row_h)
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(tokens::space::SM))
                    .child(
                        view()
                            .flex_1()
                            .min_w_0()
                            .flex_row()
                            .items_center()
                            .gap(px(tokens::space::XS))
                            .child(status)
                            .children(percent),
                    )
                    .child(
                        view()
                            .flex_none()
                            .flex_row()
                            .items_center()
                            .gap(px(tokens::space::XS))
                            .children(cancel_btn)
                            .children(action_btn),
                    ),
            )
    };

    view()
        .w_full()
        .flex_col()
        .gap(px(tokens::space::XS))
        .child(body)
        .child(progress_slot(card.bar))
}

impl Editor {
    pub(super) fn open_external(self, url: String) {
        self.shell.open_external_url(
            url,
            Some(std::rc::Rc::new(move |msg| {
                self.message.set(msg.to_owned())
            })),
        );
    }

    pub(super) fn app_update_row(self, focused: impl Fn() -> bool + Copy + 'static) -> View {
        let ctx = self.shell.ui_ctx;
        let shell = self.shell;
        let brand = Brand::reveal();
        let install_supported = shell.caps.app_update;
        let can_open_url = !shell.tv;
        let focus_visible = move || shows_focus(ctx.get(), focused());
        let single_line =
            computed(move || !shell.tv && self.row_usable_width() >= SINGLE_LINE_MIN_WIDTH);
        view()
            .w_full()
            .flex_col()
            .py(px(tokens::space::XS))
            .rounded(px(tokens::radius::SM))
            .border(move || px(focus_border_width(ctx.get())))
            .border_color(move || {
                if focus_visible() {
                    tokens::FOCUS_RING.rgba()
                } else {
                    tokens::transparent()
                }
            })
            .bg(move || {
                if focus_visible() {
                    tokens::FOCUS_FILL.rgba()
                } else {
                    tokens::transparent()
                }
            })
            .child(dynamic(move || {
                let card = shell.updates.snapshot(install_supported, can_open_url);
                let wide = single_line.get();
                render_update_card(
                    ctx,
                    card,
                    brand,
                    wide,
                    move |url| {
                        shell.note_touch_input();
                        self.focus_item(Setting::AppUpdate);
                        self.open_external(url);
                    },
                    move || {
                        shell.note_touch_input();
                        self.focus_item(Setting::AppUpdate);
                        shell.updates.cancel();
                    },
                    move |kind| {
                        shell.note_touch_input();
                        self.focus_item(Setting::AppUpdate);
                        match kind {
                            PrimaryAction::Check => shell.start_update_check(),
                            PrimaryAction::Download => shell.start_update_download(),
                            PrimaryAction::Install => shell.install_update(),
                            PrimaryAction::Retry => shell.retry_update(),
                        }
                    },
                )
            }))
    }

    pub(super) fn support_links_row(self, focused: impl Fn() -> bool + Copy + 'static) -> View {
        let ctx = self.shell.ui_ctx;
        let shell = self.shell;
        let focus_visible = move || shows_focus(ctx.get(), focused());
        view()
            .w_full()
            .flex_row()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(tokens::space::SM))
            .py(px(tokens::space::XS))
            .rounded(px(tokens::radius::SM))
            .border(move || px(focus_border_width(ctx.get())))
            .border_color(move || {
                if focus_visible() {
                    tokens::FOCUS_RING.rgba()
                } else {
                    tokens::transparent()
                }
            })
            .bg(move || {
                if focus_visible() {
                    tokens::FOCUS_FILL.rgba()
                } else {
                    tokens::transparent()
                }
            })
            .child(
                text(SUPPORT_TEXT)
                    .flex_1()
                    .min_w(px(160.))
                    .text_size(move || px(TypeScale::for_distance(ctx.get().distance).meta))
                    .text_color(tokens::MUTED),
            )
            .child(
                view()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap(px(tokens::space::SM))
                    .child(link_button(
                        ctx,
                        "settings-feedback",
                        None,
                        "问题反馈",
                        ButtonVariant::Outlined,
                        move || {
                            shell.note_touch_input();
                            self.focus_item(Setting::SupportLinks);
                            self.open_external(format!("{}/issues", app_core::REPOSITORY_URL));
                        },
                    ))
                    .child(link_button(
                        ctx,
                        "settings-star",
                        Some(STAR),
                        "Star",
                        ButtonVariant::Outlined,
                        move || {
                            shell.note_touch_input();
                            self.focus_item(Setting::SupportLinks);
                            self.open_external(app_core::REPOSITORY_URL.to_owned());
                        },
                    )),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nsh_engine::EngineConfig;
    use nsh_testing::{Headless, windowed_root};

    #[derive(Clone, Default)]
    struct CardHarness;

    fn sample_cards() -> Vec<CardSnapshot> {
        vec![
            CardSnapshot {
                status: "尚未检查更新".into(),
                failed: false,
                action: Some(PrimaryAction::Check),
                cancel: None,
                notes_url: None,
                bar: None,
                percent: None,
            },
            CardSnapshot {
                status: "正在检查更新".into(),
                failed: false,
                action: None,
                cancel: Some("取消检查"),
                notes_url: None,
                bar: None,
                percent: None,
            },
            CardSnapshot {
                status: "发现新版本 v0.2.0-preview.8 · 下载完成后可选择何时安装".into(),
                failed: false,
                action: Some(PrimaryAction::Download),
                cancel: None,
                notes_url: Some(
                    "https://github.com/mengdehong/GiliGili/releases/tag/v0.2.0-preview.8".into(),
                ),
                bar: None,
                percent: None,
            },
            CardSnapshot {
                status: "正在下载 v0.2.0-preview.8 · 12.3 / 45.6 MB · 4.2 MB/s".into(),
                failed: false,
                action: None,
                cancel: Some("取消更新"),
                notes_url: None,
                bar: Some(ProgressBar::Download(0.27)),
                percent: Some("27%".into()),
            },
            CardSnapshot {
                status: "v0.2.0-preview.8 已就绪 · 未授予安装未知应用权限".into(),
                failed: false,
                action: Some(PrimaryAction::Install),
                cancel: Some("丢弃安装包"),
                notes_url: None,
                bar: None,
                percent: None,
            },
            CardSnapshot {
                status: "正在安装 v0.2.0-preview.8 · 请在系统提示中确认安装".into(),
                failed: false,
                action: None,
                cancel: None,
                notes_url: None,
                bar: Some(ProgressBar::Busy),
                percent: None,
            },
            CardSnapshot {
                status: "更新失败 · 网络连接超时，请检查代理或稍后重试，这是一段很长的错误提示"
                    .into(),
                failed: true,
                action: Some(PrimaryAction::Retry),
                cancel: None,
                notes_url: None,
                bar: None,
                percent: None,
            },
        ]
    }

    impl Component for CardHarness {
        type Props = ();
        type Event = NoEvent;

        fn view(_: (), _: Scope<NoEvent>) -> impl IntoElement {
            let brand = Brand::reveal();
            let cards = stored(sample_cards());
            let index = signal(0usize);
            let ctx = policy::reactive_context(policy::DeviceKind::Handheld, signal(false), None);
            let single_line = computed(move || ctx.get().viewport.width.0 >= SINGLE_LINE_MIN_WIDTH);
            view()
                .size_full()
                .flex_col()
                .child(
                    view()
                        .test_id("update-card-frame")
                        .w_full()
                        .child(dynamic(move || {
                            let card = cards.with(|list| list[index.get()].clone());
                            render_update_card(
                                ctx,
                                card,
                                brand,
                                single_line.get(),
                                |_| {},
                                || {},
                                |_| {},
                            )
                        })),
                )
                .child(
                    button(
                        ctx,
                        None,
                        "next",
                        ButtonVariant::Outlined,
                        || false,
                        || false,
                        || true,
                        move || {
                            let len = cards.with(|list| list.len());
                            index.update(|i| *i = (*i + 1) % len);
                        },
                    )
                    .test_id("next-card-state"),
                )
        }
    }

    #[test]
    fn update_card_height_stays_constant_across_all_states() -> Result<(), String> {
        let count = sample_cards().len();
        for width in [360.0_f32, 420.0_f32, 760.0_f32] {
            let mut cfg = EngineConfig::new(windowed_root::<CardHarness>());
            cfg.viewport = Size {
                width: px(width),
                height: px(400.),
            };
            let mut ui = Headless::start(cfg).map_err(|_| "start headless")?;
            ui.wait_for("id:update-card-frame")?;
            let baseline = ui
                .screen()
                .layout("id:update-card-frame")?
                .ok_or("missing baseline layout")?
                .bounds
                .size
                .height
                .0;
            for step in 1..count {
                ui.press("id:next-card-state")?;
                let height = ui
                    .screen()
                    .layout("id:update-card-frame")?
                    .ok_or("missing state layout")?
                    .bounds
                    .size
                    .height
                    .0;
                assert!(
                    (height - baseline).abs() < 0.5,
                    "width={width} state={step} jumped from {baseline} to {height}"
                );
            }
        }
        Ok(())
    }
}
