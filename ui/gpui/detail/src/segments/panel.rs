mod editor;

use app_core::{
    RequestError,
    segments::{Behavior, Category, Policy, SegmentSpec, Vote},
};
use gpui_kit::{
    Context, Div, Task, Window,
    component::{
        Disableable, Icon, Selectable, WindowExt,
        button::{Button, ButtonVariants},
        menu::{DropdownMenu, PopupMenuItem},
    },
    div,
    prelude::*,
    px, rems, rgb,
};

use super::{Clip, DetailView, Playback};
use crate::chrome::ControlPanel;
use ui_core::format::format_time;
use ui_kit::ui;
use editor::Draft;

#[derive(Default)]
pub(super) struct Panel {
    editor: bool,
    drafts: Vec<Draft>,
    next_draft: usize,
    confirmation: Option<Write>,
    pending: Option<Task<()>>,
    feedback: Option<RequestError>,
}

enum Write {
    Vote { uuid: String, vote: Vote, detail: String },
    Submit(Vec<SegmentSpec>),
}

impl Write {
    fn label(&self) -> &'static str {
        match self {
            Self::Vote { vote: Vote::Category(_), .. } => "确认更改类别",
            Self::Vote { .. } => "确认投票",
            Self::Submit(_) => "确认提交",
        }
    }
}

impl DetailView {
    pub(crate) fn segment_panel_open(&self) -> bool {
        self.control_menu.active() == Some(ControlPanel::Segments)
    }

    pub(crate) fn editing_segments(&self) -> bool {
        self.segment_panel_open() && self.segments.panel.editor
    }

    pub(crate) fn close_segment_panel(&mut self) {
        self.segments.panel.confirmation = None;
        self.cancel_segment_preview();
    }

    pub(crate) fn segments_button(&self, cx: &Context<Self>) -> Option<Button> {
        if !self.segments.community_enabled()
            && !self
                .segments
                .clips
                .pgc
                .iter()
                .any(|clip| self.segments.prefs.for_pgc(clip.kind) != Policy::Disabled)
            || self.segments.video.is_none()
        {
            return None;
        }
        let open = self.segment_panel_open();
        Some(
            Button::new("sponsor-block-segments")
                .outline()
                .label("空降片段")
                .accessibility_label("空降片段")
                .on_click(cx.listener(|view, _, window, cx| {
                    if view.segment_panel_open() {
                        view.close_control_panel();
                    } else {
                        view.control_menu.replace_content(ControlPanel::Segments);
                        if view.editing_segments() {
                            view.release_segment_effects();
                        }
                    }
                    view.show_controls(window, cx);
                    cx.notify();
                }))
                .selected(open),
        )
    }

    pub(crate) fn manual_segment_button(&self, cx: &Context<Self>) -> Option<Button> {
        let label = match self.manual_segment()? {
            Behavior::Skip(_) => "跳过片段",
            Behavior::Mute(_) => "静音片段",
            _ => return None,
        };
        Some(
            Button::new("sponsor-block-manual")
                .primary()
                .label(label)
                .on_click(cx.listener(|view, _, window, cx| {
                    view.close_control_panel();
                    view.use_manual_segment();
                    window.focus(&view.focus, cx);
                    cx.notify();
                })),
        )
    }

    pub(crate) fn segment_panel_width(&self) -> f32 {
        let panel = &self.segments.panel;
        if panel.editor || panel.confirmation.is_some() {
            540.
        } else {
            340.
        }
    }

    pub(crate) fn segment_panel(&self, cx: &Context<Self>) -> Option<Div> {
        let Playback::Active { status, .. } = &self.playback else {
            return None;
        };
        if !self.segment_panel_open() || status.duration <= 0. {
            return None;
        }
        let panel = &self.segments.panel;
        let mut layout = div()
            .pt_1()
            .flex()
            .flex_col()
            .gap_1()
            .border_t_1()
            .border_color(rgb(self.palette.player().border));

        if panel.pending.is_some() {
            layout = layout.child(div().text_sm().child("正在发送…"));
        }
        if let Some(error) = &panel.feedback {
            layout = layout.child(
                div()
                    .text_sm()
                    .text_color(rgb(self.palette.player().danger.ink))
                    .child(error.to_string()),
            );
        }
        if let Some(confirmation) = &panel.confirmation {
            layout = layout.child(self.segment_confirmation(confirmation, status.duration, cx));
        } else if panel.pending.is_none() {
            layout = layout.child(if panel.editor {
                self.segment_editor(status.duration, cx)
            } else {
                self.segment_list(status.duration, cx)
            });
        }
        Some(layout)
    }

    fn segment_list(&self, duration: f64, cx: &Context<Self>) -> Div {
        let notice = self.segment_notice(cx);
        let enabled = self.segments.community_enabled()
            && !matches!(notice, Some(ui_core::sponsor::Notice::NotConfigured));
        let clips = self
            .segments
            .clips
            .visible(&self.segments.prefs, duration)
            .collect::<Vec<_>>();
        let palette = self.palette.player();
        let loading = self.segments.request.is_some();
        let issue = notice
            .map(|notice| notice.message().to_owned())
            .or_else(|| self.segments.error.as_ref().map(ToString::to_string));
        let warning = issue.is_some() && !loading;
        let settings = notice.is_some()
            && !loading
            && !ui_core::sponsor::connection(cx)
                .read(cx)
                .can_lookup(std::time::Instant::now());
        let status = if loading {
            "正在加载片段…".to_owned()
        } else if let Some(message) = issue {
            message
        } else if clips.is_empty() {
            "当前分 P 暂无片段".to_owned()
        } else {
            format!("{} 个片段", clips.len())
        };
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_2()
                    .py_1()
                    .text_color(rgb(if warning {
                        palette.warning.ink
                    } else {
                        palette.muted
                    }))
                    .when(warning, |row| {
                        row.child(
                            Icon::empty()
                                .path("iconoir/warning-circle.svg")
                                .size(ui::rem(16.))
                                .flex_none(),
                        )
                    })
                    .child(div().flex_1().min_w_0().child(status))
                    .when(settings, |row| {
                        row.child(ui::settings::more_settings_button(
                            ui_core::navigation::SettingsSection::Playback,
                            "播放设置",
                            palette,
                        ))
                    })
                    .when(enabled && !settings, |row| {
                        let refresh = ui::player::menu_action(Button::new("refresh-segments"))
                            .ghost()
                            .icon(Icon::empty().path("iconoir/refresh.svg"))
                            .disabled(loading)
                            .on_click(cx.listener(|view, _, _, cx| view.fetch_segments(true, cx)));
                        row.child(if warning {
                            refresh.label("重试").text_color(rgb(palette.accent))
                        } else {
                            refresh
                                .w(ui::player::MENU_ROW_HEIGHT)
                                .accessibility_label("刷新片段")
                                .tooltip("刷新片段")
                        })
                    }),
            )
            .when(!clips.is_empty(), |panel| {
                panel.child(
                    ui::nested_vertical_scroll(div().id("segment-list"))
                        .max_h(rems(16.))
                        .flex()
                        .flex_col()
                        .gap_1()
                        .children(clips.into_iter().enumerate().map(|(index, (clip, behavior, _))| {
                            self.segment_row(index, clip, behavior, duration, cx)
                        })),
                )
            })
            .when(enabled, |panel| {
                panel.child(
                    div().pt_1().border_t_1().border_color(rgb(palette.border)).child(
                        ui::player::menu_row(Button::new("submit-segments").label("提交片段"), "plus")
                            .child(Icon::empty().path("iconoir/chevron-right.svg").size(ui::rem(14.)))
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.segments.panel.editor = true;
                                view.segments.panel.feedback = None;
                                view.release_segment_effects();
                                if view.segments.panel.drafts.is_empty() {
                                    view.add_segment_draft(window, cx);
                                }
                                cx.notify();
                            })),
                    ),
                )
            })
    }

    fn segment_row(
        &self,
        index: usize,
        clip: Clip<'_>,
        behavior: Behavior,
        duration: f64,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let label = clip.label();
        let time = describe_time(behavior, duration);
        let community = match clip {
            Clip::Community(record) => Some(record),
            Clip::Pgc(_) => None,
        };
        div()
            .id(("segment-row", index))
            .flex()
            .flex_col()
            .gap_1()
            .px_2()
            .py_2()
            .rounded_md()
            .bg(rgb(self.palette.player().background))
            .child(ui::nsh_host::Surface {
                id: "segment-summary".into(),
                palette: self.palette.player(),
                model: SegmentSummary(
                    format!("{time} · {label} · {}", behavior.action().label()),
                    community.and_then(|s| s.description.clone()),
                ),
                slots: vec![],
            })
            .child(
                buttons()
                    .when(behavior != Behavior::Full, |row| {
                        let target = behavior.times(duration)[0];
                        let text = if matches!(behavior, Behavior::Poi(_)) {
                            "跳到精彩时刻"
                        } else {
                            "跳到起点"
                        };
                        row.child(
                            ui::player::menu_action(Button::new("locate-segment"))
                                .ghost()
                                .label(text)
                                .on_click(cx.listener(move |view, _, window, cx| {
                                    view.seek_to(target);
                                    window.focus(&view.focus, cx);
                                    cx.notify();
                                })),
                        )
                    })
                    .when_some(
                        community.and_then(|segment| {
                            segment.uuid.as_ref().map(|id| (segment.spec.category(), id))
                        }),
                        |row, (category, uuid)| {
                            let action = behavior.action();
                            let choices = Category::ALL
                                .into_iter()
                                .filter(move |choice| {
                                    *choice != category && choice.actions().contains(&action)
                                })
                                .collect::<Vec<_>>();
                            let row = row.children([("赞成", Vote::Up), ("反对", Vote::Down)].map(
                                |(text, vote)| {
                                    let uuid = uuid.clone();
                                    let detail = format!("{text} · {label} · {time}");
                                    ui::player::menu_action(Button::new(text))
                                        .ghost()
                                        .label(text)
                                        .on_click(cx.listener(move |view, _, _, cx| {
                                            view.review_vote(uuid.clone(), vote, detail.clone());
                                            cx.notify();
                                        }))
                                },
                            ));
                            if choices.is_empty() {
                                return row;
                            }
                            let view = cx.weak_entity();
                            let uuid = uuid.clone();
                            row.child(
                                ui::player::menu_action(Button::new("change-segment-category"))
                                    .ghost()
                                    .label("更改类别")
                                    .dropdown_menu_with_anchor(
                                        gpui_kit::Anchor::TopCenter,
                                        move |mut menu, _, _| {
                                            for &choice in &choices {
                                                let view = view.clone();
                                                let uuid = uuid.clone();
                                                let detail =
                                                    format!("{time} · {label} → {}", choice.label());
                                                menu = menu.item(
                                                    PopupMenuItem::new(choice.label()).on_click(
                                                        move |_, _, cx| {
                                                            let _ = view.update(cx, |view, cx| {
                                                                view.review_vote(
                                                                    uuid.clone(),
                                                                    Vote::Category(choice),
                                                                    detail.clone(),
                                                                );
                                                                cx.notify();
                                                            });
                                                        },
                                                    ),
                                                );
                                            }
                                            menu.max_h(px(224.)).scrollable(true)
                                        },
                                    ),
                            )
                        },
                    ),
            )
    }

    fn review_vote(&mut self, uuid: String, vote: Vote, detail: String) {
        self.segments.panel.feedback = None;
        self.segments.panel.confirmation = Some(Write::Vote { uuid, vote, detail });
    }

    fn segment_confirmation(&self, write: &Write, duration: f64, cx: &Context<Self>) -> Div {
        let content = match write {
            Write::Vote { detail, .. } => vec![detail.clone()],
            Write::Submit(segments) => segments
                .iter()
                .map(|spec| {
                    let timing = describe_time(spec.behavior(), duration);
                    format!(
                        "{timing} · {} · {}",
                        spec.category().label(),
                        spec.behavior().action().label()
                    )
                })
                .collect(),
        };
        let back = match write {
            Write::Vote { .. } => "取消",
            Write::Submit(_) => "返回编辑",
        };
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                ui::nested_vertical_scroll(div().id("segment-review-items"))
                    .max_h(rems(12.))
                    .flex()
                    .flex_col()
                    .gap_1()
                    .children(content.into_iter().map(|item| div().text_sm().child(item))),
            )
            .child(
                buttons()
                    .child(
                        Button::new("confirm-segment-write")
                            .primary()
                            .label(write.label())
                            .on_click(cx.listener(move |view, _, window, cx| {
                                view.send_segment_write(duration, window, cx)
                            })),
                    )
                    .child(Button::new("cancel-segment-write").outline().label(back).on_click(
                        cx.listener(|view, _, _, cx| {
                            view.segments.panel.confirmation = None;
                            cx.notify();
                        }),
                    )),
            )
    }

    fn send_segment_write(&mut self, duration: f64, window: &Window, cx: &mut Context<Self>) {
        if self.segments.panel.pending.is_some() || !self.segments.community_enabled() {
            return;
        }
        let Some(video) = self.segments.video.clone() else {
            return;
        };
        let panel = &mut self.segments.panel;
        let Some(write) = panel.confirmation.take() else {
            return;
        };
        let (server, user_id) =
            (self.segments.prefs.server.clone(), self.segments.prefs.user_id.clone());
        let api = self.api.clone();
        let target = video.clone();
        let submission = matches!(write, Write::Submit(_));
        panel.pending = Some(cx.spawn_in(window, async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    match write {
                        Write::Vote { uuid, vote, .. } => api
                            .segments()
                            .vote_segment(&server, &user_id, &uuid, vote)
                            .map(|()| "已发送投票。"),
                        Write::Submit(segments) => api
                            .segments()
                            .submit_segments(
                                &server,
                                &user_id,
                                &video.bvid,
                                video.cid,
                                duration,
                                &segments,
                            )
                            .map(|()| "已提交片段。"),
                    }
                })
                .await;
            let _ = view.update_in(cx, |view, window, cx| {
                if view.segments.video.as_ref() != Some(&target) {
                    return;
                }
                view.segments.panel.pending = None;
                match result {
                    Ok(message) => {
                        view.segments.panel.feedback = None;
                        if submission {
                            view.segments.panel.drafts.clear();
                            view.segments.panel.editor = false;
                        }
                        view.fetch_segments(true, cx);
                        window.push_notification(message, cx);
                    }
                    Err(error) => view.segments.panel.feedback = Some(error),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }
}

fn buttons() -> Div {
    div().flex().flex_wrap().items_center().gap_2()
}

fn describe_time(behavior: Behavior, duration: f64) -> String {
    let [start, end] = behavior.times(duration);
    if matches!(behavior, Behavior::Poi(_)) {
        format_time(start)
    } else {
        format!("{}–{}", format_time(start), format_time(end))
    }
}

#[derive(PartialEq)]
struct SegmentSummary(String, Option<String>);
impl ui::nsh_host::Widget for SegmentSummary {
    fn render(&self) -> nsh_core::element::View {
        ui_nsh_widgets::player::segment_summary(
            self.0.clone(),
            self.1.clone(),
            ui::nsh_host::desktop_scale(),
        )
    }
}
