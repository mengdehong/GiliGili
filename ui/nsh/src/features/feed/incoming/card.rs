use super::*;
use nsh_base::dialog;

fn logo() -> impl IntoElement {
    svg(ImageSrc::svg_markup(include_str!(
        "../../../../../../assets/brand/logo.svg"
    )))
    .size(px(28.))
}

impl Inbox {
    fn close_button(self) -> View {
        view()
            .size(px(tokens::MIN_TOUCH_TARGET))
            .items_center()
            .justify_center()
            .test_id("incoming-close")
            .role(AccessibilityRole::Button)
            .label("关闭链接提示")
            .active(|v| v.opacity(0.65))
            .on_press(move || self.dismiss())
            .child(
                view()
                    .size(px(26.))
                    .rounded(px(13.))
                    .items_center()
                    .justify_center()
                    .bg(rgba(0xffffff18))
                    .child(icon(CLOSE, 17., || rgb(0xffffff))),
            )
    }

    pub(super) fn capsule(self) -> View {
        spawn(async move {
            timer(std::time::Duration::from_secs(10)).await;
            if self.compact.get_untracked() {
                self.dismiss();
            }
        });
        view()
            .absolute()
            .inset_0()
            .pointer_events(PointerEvents::BoxNone)
            .pt(|| safe_area().top + px(6.))
            .items_center()
            .child(
                glass::surface(self.browser.shell.incoming_glass_fill(), true, move || {
                    self.dismiss()
                })
                .flex_row()
                .items_center()
                .child(
                    view()
                        .h(px(tokens::MIN_TOUCH_TARGET))
                        .flex_row()
                        .items_center()
                        .gap(px(8.))
                        .pl(px(8.))
                        .test_id("incoming-capsule")
                        .role(AccessibilityRole::Button)
                        .label("展开哔哩哔哩链接")
                        .on_press(move || self.compact.set(false))
                        .on_long_press(move || self.compact.set(false))
                        .child(logo())
                        .child(
                            text(move || {
                                self.pending.with(|p| match p {
                                    Some(Prompt::Resolved(_, _)) => "解析完成",
                                    Some(Prompt::Resolving) => "正在解析…",
                                    Some(Prompt::Failed(_)) => "重试解析",
                                    Some(Prompt::Unsupported) => "未识别链接",
                                    _ => "B 站链接",
                                })
                            })
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(0xffffff))
                            .text_size(px(14.)),
                        )
                        .child(icon(CHEVRON_DOWN, 15., || rgb(0xc2dcff))),
                )
                .child(self.close_button()),
            )
    }

    pub(super) fn surface(self) -> impl IntoElement {
        let panel = glass::surface(self.browser.shell.incoming_glass_fill(), false, move || {
            self.compact.set(true)
        })
        .w_full()
        .max_w(px(408.))
        .test_id("incoming-card")
        .px(px(glass::INSET))
        .pt(px(8.))
        .pb(px(glass::INSET))
        .gap(px(8.))
        .on_press(|| {})
        .child(
            view()
                .flex_row()
                .items_center()
                .mr(px(-8.))
                .child(
                    view()
                        .flex_row()
                        .h(px(tokens::MIN_TOUCH_TARGET))
                        .gap(px(6.))
                        .items_center()
                        .flex_1()
                        .test_id("incoming-collapse")
                        .role(AccessibilityRole::Button)
                        .label("收起链接卡片")
                        .on_press(move || self.compact.set(true))
                        .child(logo())
                        .child(
                            text("GiliGili")
                                .text_size(px(14.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(0xffffff)),
                        )
                        .child(view().flex_1())
                        .child(icon(LINK, 15., || rgb(0xe0eaf6)))
                        .child(
                            text(move || {
                                self.pending.with(|p| match p {
                                    Some(
                                        Prompt::Confirm(Incoming::Short(link))
                                        | Prompt::Failed(link),
                                    ) => link.host().to_owned(),
                                    _ => "哔哩哔哩".into(),
                                })
                            })
                            .text_size(px(13.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(0xe0eaf6)),
                        ),
                )
                .child(self.close_button()),
        )
        .child(dynamic(move || {
            self.pending.get().map(|prompt| self.card(prompt))
        }));
        dialog()
            .animation(nsh_core::ModalAnimation::None)
            .auto_focus(false)
            .on_cancel(move || self.dismiss())
            .child(
                view()
                    .flex_1()
                    .items_center()
                    .pl(|| safe_area().left + px(12.))
                    .pr(|| safe_area().right + px(12.))
                    .pt(|| safe_area().top + px(6.))
                    .child(
                        view()
                            .absolute()
                            .inset_0()
                            .bg(rgba(0x060e202e))
                            .on_press(move || self.dismiss()),
                    )
                    .child(panel),
            )
    }

    fn card(self, prompt: Prompt) -> View {
        let cancel = match &prompt {
            Prompt::Confirm(_) => "忽略",
            Prompt::Resolving => "取消",
            _ => "关闭",
        };
        let mut poster = None;
        let mut listen = false;
        let (title, subtitle, primary) = match prompt {
            Prompt::Confirm(Incoming::Short(_)) => (
                "打开哔哩哔哩链接？".into(),
                "确认后联网解析短链接".into(),
                Some("解析链接"),
            ),
            Prompt::Confirm(Incoming::Content(target)) | Prompt::Resolved(target, None) => {
                listen =
                    matches!(target, Target::Online(_)) && self.browser.shell.caps.online_audio;
                let title = if matches!(target, Target::Online(_)) {
                    "打开分享的视频？"
                } else {
                    "打开分享的内容？"
                };
                (
                    title.into(),
                    Incoming::Content(target).description(),
                    Some("打开"),
                )
            }
            Prompt::Resolved(target, Some(data)) => {
                listen =
                    matches!(target, Target::Online(_)) && self.browser.shell.caps.online_audio;
                poster = data.cover;
                let mut subtitle = data.owner;
                if let Some(duration) = data.duration {
                    subtitle.push_str(&format!(" · {}", clock(duration.as_secs())));
                }
                if let Target::Online(link) = target {
                    if let Some(p) = link.part {
                        subtitle.push_str(&format!(" · P{p}"));
                    }
                    if let Some(t) = link.start {
                        subtitle.push_str(&format!(" · 从 {} 开始", clock(t.as_secs())));
                    }
                }
                (data.title, subtitle, Some("播放"))
            }
            Prompt::Resolving => ("正在解析链接…".into(), "仅打开支持的站内内容".into(), None),
            Prompt::Unsupported => (
                "未识别到支持的链接".into(),
                "请分享哔哩哔哩的站内内容".into(),
                None,
            ),
            Prompt::Failed(_) => (
                "暂时无法解析".into(),
                "请检查网络后重试".into(),
                Some("重试"),
            ),
        };
        let mut buttons = view().flex_row().gap(px(10.));
        if listen {
            buttons = buttons.child(action(
                "incoming-listen",
                "听视频",
                Some(HEADSET),
                false,
                move || self.accept(true),
            ));
        } else {
            buttons = buttons.child(action("incoming-cancel", cancel, None, false, move || {
                self.dismiss()
            }));
        }
        if let Some(label) = primary {
            buttons = buttons.child(action(
                "incoming-accept",
                label,
                (label == "播放").then_some(PLAY_SOLID),
                true,
                move || self.accept(false),
            ));
        }
        view()
            .map(glass::reveal)
            .gap(px(16.))
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(12.))
                    .child(poster.map(|src| {
                        image(ImageSrc::from(src))
                            .w(px(82.))
                            .h(px(58.))
                            .rounded(px(10.))
                            .object_fit(nsh_core::ResizeMode::Cover)
                    }))
                    .child(
                        view()
                            .flex_1()
                            .min_w_0()
                            .gap(px(4.))
                            .child(
                                text(title)
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(0xffffff))
                                    .text_size(px(17.))
                                    .number_of_lines(2),
                            )
                            .child(
                                text(subtitle)
                                    .text_color(rgb(0xe0eaf6))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_size(px(14.))
                                    .number_of_lines(2),
                            ),
                    ),
            )
            .child(buttons)
    }
}

fn action(
    id: &'static str,
    label: &'static str,
    glyph: Option<&'static str>,
    primary: bool,
    press: impl Fn() + 'static,
) -> View {
    let ink = rgb(if primary { 0x091d2b } else { 0xffffff });
    glass::control(primary)
        .test_id(id)
        .role(AccessibilityRole::Button)
        .flex_1()
        .flex_row()
        .gap(px(6.))
        .h(px(tokens::MIN_TOUCH_TARGET))
        .rounded(px(glass::BUTTON_RADIUS))
        .items_center()
        .justify_center()
        .on_press(press)
        .child(glyph.map(|source| icon(source, 17., move || ink)))
        .child(
            text(label)
                .text_size(px(14.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(ink),
        )
}
