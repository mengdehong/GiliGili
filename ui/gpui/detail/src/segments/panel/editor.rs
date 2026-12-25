use app_core::{
    RequestError,
    segments::{Action, Behavior, Category, SegmentSpec},
};
use gpui_kit::{
    AnyElement, Context, Div, Entity, Window,
    base::input::InputState,
    component::{
        Disableable,
        button::{Button, ButtonVariants},
        input::Input,
        menu::{DropdownMenu, PopupMenuItem},
    },
    div,
    prelude::*,
    px, rems, rgb,
};

use crate::Progress;
use ui_core::format::{format_time, parse_time};
use ui_kit::ui;

use super::{DetailView, Playback, Write, buttons, describe_time};

pub(super) struct Draft {
    id: usize,
    category: Category,
    action: Action,
    start: Entity<InputState>,
    end: Entity<InputState>,
}

#[derive(Clone, Copy)]
enum Boundary {
    Start,
    End,
}

#[derive(Clone, Copy)]
enum Fill {
    Current,
    Beginning,
    End,
}

impl DetailView {
    pub(super) fn segment_editor(&self, duration: f64, cx: &Context<Self>) -> Div {
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                ui::nested_vertical_scroll(div().id("segment-drafts"))
                    .max_h(rems(19.))
                    .flex()
                    .flex_col()
                    .gap_2()
                    .children(
                        self.segments
                            .panel
                            .drafts
                            .iter()
                            .enumerate()
                            .map(|(index, draft)| self.draft_row(index, draft, duration, cx)),
                    ),
            )
            .child(
                buttons()
                    .child(
                        Button::new("add-segment-draft").outline().label("添加片段").on_click(
                            cx.listener(|view, _, window, cx| view.add_segment_draft(window, cx)),
                        ),
                    )
                    .child(
                        Button::new("review-segment-draft")
                            .primary()
                            .label("检查并提交")
                            .on_click(
                                cx.listener(move |view, _, _, cx| view.review_segments(duration, cx)),
                            ),
                    )
                    .when(self.previewing_segment(), |row| {
                        row.child(
                            Button::new("stop-segment-preview")
                                .outline()
                                .label("停止预览")
                                .on_click(cx.listener(|view, _, _, cx| {
                                    view.cancel_segment_preview();
                                    cx.notify();
                                })),
                        )
                    })
                    .child(
                        Button::new("leave-segment-editor")
                            .outline()
                            .label("返回列表")
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.cancel_segment_preview();
                                view.segments.panel.editor = false;
                                view.segments.panel.feedback = None;
                                cx.notify();
                            })),
                    ),
            )
    }

    fn draft_row(
        &self,
        index: usize,
        draft: &Draft,
        duration: f64,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let id = draft.id;
        let view = cx.weak_entity();
        let category = draft.category;
        let action = draft.action;
        let category_button = Button::new("draft-category")
            .outline()
            .label(category.label())
            .accessibility_label("片段类别")
            .dropdown_menu_with_anchor(gpui_kit::Anchor::TopCenter, move |mut menu, _, _| {
                for category in Category::ALL {
                    let view = view.clone();
                    menu = menu.item(PopupMenuItem::new(category.label()).on_click(move |_, _, cx| {
                        let _ = view.update(cx, |view, cx| {
                            if let Some(draft) =
                                view.segments.panel.drafts.iter_mut().find(|draft| draft.id == id)
                            {
                                draft.category = category;
                                if !category.actions().contains(&draft.action) {
                                    draft.action = category.actions()[0];
                                }
                                cx.notify();
                            }
                        });
                    }));
                }
                menu.max_h(px(224.)).scrollable(true)
            });
        let view = cx.weak_entity();
        let action_button = Button::new("draft-action")
            .outline()
            .label(action.label())
            .accessibility_label("片段行为")
            .disabled(category.actions().len() == 1)
            .dropdown_menu_with_anchor(gpui_kit::Anchor::TopCenter, move |mut menu, _, _| {
                for &action in category.actions() {
                    let view = view.clone();
                    menu = menu.item(PopupMenuItem::new(action.label()).on_click(move |_, _, cx| {
                        let _ = view.update(cx, |view, cx| {
                            if let Some(draft) =
                                view.segments.panel.drafts.iter_mut().find(|draft| draft.id == id)
                                && draft.category.actions().contains(&action)
                            {
                                draft.action = action;
                                cx.notify();
                            }
                        });
                    }));
                }
                menu
            });

        use ui_nsh_widgets::player::SegmentFields;
        let fields = match action {
            Action::Full => SegmentFields::Full(describe_time(Behavior::Full, duration)),
            Action::Skip | Action::Mute => SegmentFields::Interval,
            _ => SegmentFields::Point,
        };
        let mut slots = vec![
            category_button.into_any_element(),
            action_button.into_any_element(),
            Button::new("preview-draft")
                .outline()
                .label("预览片段")
                .on_click(cx.listener(move |view, _, _, cx| view.preview_draft(id, duration, cx)))
                .into_any_element(),
            Button::new("remove-draft")
                .outline()
                .label("移除")
                .on_click(cx.listener(move |view, _, _, cx| {
                    view.cancel_segment_preview();
                    view.segments.panel.drafts.retain(|draft| draft.id != id);
                    cx.notify();
                }))
                .into_any_element(),
        ];
        for boundary in [Boundary::Start, Boundary::End]
            .into_iter()
            .take(fields.boundaries().len())
        {
            slots.extend(self.draft_time(draft, boundary, cx));
        }
        div()
            .id(("segment-draft", id))
            .p_2()
            .rounded_md()
            .bg(rgb(self.palette.player().background))
            .child(ui::nsh_host::Surface {
                id: "segment-fields".into(),
                model: DraftFields { index, fields, sizes: Vec::new() },
                palette: self.palette.player(),
                slots,
            })
    }

    fn draft_time(&self, draft: &Draft, boundary: Boundary, cx: &Context<Self>) -> Vec<AnyElement> {
        let (field, label, input) = match boundary {
            Boundary::Start => ("start", "开始时间", &draft.start),
            Boundary::End => ("end", "结束时间", &draft.end),
        };
        let id = draft.id;
        let mut controls = vec![
            Input::new(input)
                .w(rems(7.))
                .accessibility_id(format!("segment-{id}-{field}"))
                .into_any_element(),
        ];
        for (text, fill) in [
            ("当前位置", Fill::Current),
            ("视频开头", Fill::Beginning),
            ("视频结尾", Fill::End),
        ] {
            controls.push(
                Button::new(text)
                    .outline()
                    .label(text)
                    .accessibility_label(format!("{label} · {text}"))
                    .on_click(cx.listener(move |view, _, window, cx| {
                        view.fill_draft_time(id, boundary, fill, window, cx);
                    }))
                    .into_any_element(),
            );
        }
        controls
    }

    pub(super) fn add_segment_draft(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let panel = &mut self.segments.panel;
        let id = panel.next_draft;
        panel.next_draft += 1;
        let position = match &self.playback {
            Playback::Active { status, .. } => status
                .confirmed_position
                .map(|position| position.as_secs_f64())
                .unwrap_or_default(),
            _ => 0.,
        };
        let time = format_time(position);
        let start = cx.new(|cx| {
            let mut state = InputState::new(window, cx).placeholder("秒或 分:秒");
            state.set_value(time.clone(), window, cx);
            state
        });
        let end = cx.new(|cx| {
            let mut state = InputState::new(window, cx).placeholder("秒或 分:秒");
            state.set_value(time, window, cx);
            state
        });
        panel.drafts.push(Draft {
            id,
            category: Category::Sponsor,
            action: Action::Skip,
            start,
            end,
        });
        cx.notify();
    }

    fn fill_draft_time(
        &mut self,
        id: usize,
        boundary: Boundary,
        fill: Fill,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Playback::Active { status, progress, .. } = &self.playback else {
            return;
        };
        let value = match fill {
            Fill::Beginning => 0.,
            Fill::End => status.duration,
            Fill::Current => {
                if !matches!(progress, Progress::Following) || status.confirmed_position.is_none() {
                    self.segments.panel.feedback =
                        Some(RequestError::Unavailable("请等待播放位置确认后再填入当前位置。".into()));
                    cx.notify();
                    return;
                }
                status.position
            }
        };
        let Some(draft) = self.segments.panel.drafts.iter().find(|draft| draft.id == id) else {
            return;
        };
        let input = match boundary {
            Boundary::Start => &draft.start,
            Boundary::End => &draft.end,
        };
        input.update(cx, |input, cx| input.set_value(format_time(value), window, cx));
        self.segments.panel.feedback = None;
        cx.notify();
    }

    fn preview_draft(&mut self, id: usize, duration: f64, cx: &mut Context<Self>) {
        let Some(index) = self.segments.panel.drafts.iter().position(|draft| draft.id == id) else {
            return;
        };
        let spec = match self.segments.panel.drafts[index].spec(index, duration, cx) {
            Ok(spec) => spec,
            Err(error) => {
                self.segments.panel.feedback = Some(error);
                cx.notify();
                return;
            }
        };
        let behavior = spec.behavior();
        let [mut start, mut end] = behavior.times(duration);
        match behavior {
            Behavior::Poi(point) => {
                start = (point - 1.).max(0.);
                end = (point + 2.).min(duration);
            }
            Behavior::Full => end = duration.min(5.),
            _ => {}
        }
        self.segments.panel.feedback = None;
        self.preview_segment(start, end);
        cx.notify();
    }

    fn review_segments(&mut self, duration: f64, cx: &mut Context<Self>) {
        self.cancel_segment_preview();
        let panel = &mut self.segments.panel;
        let checked = panel
            .drafts
            .iter()
            .enumerate()
            .map(|(index, draft)| draft.spec(index, duration, cx))
            .collect::<Result<Vec<_>, _>>();
        match checked {
            Ok(segments) if !segments.is_empty() => {
                panel.feedback = None;
                panel.confirmation = Some(Write::Submit(segments));
            }
            Ok(_) => panel.feedback = Some(RequestError::Unavailable("请先添加要提交的片段。".into())),
            Err(error) => panel.feedback = Some(error),
        }
        cx.notify();
    }
}

impl Draft {
    fn spec(
        &self,
        index: usize,
        duration: f64,
        cx: &Context<DetailView>,
    ) -> Result<SegmentSpec, RequestError> {
        let time = |input: &Entity<InputState>| {
            parse_time(&input.read(cx).value())
                .filter(|seconds| *seconds <= duration || (*seconds - duration).abs() <= 0.0005)
                .map(|seconds| seconds.min(duration))
        };
        let start = if self.action == Action::Full {
            Some(0.)
        } else {
            time(&self.start)
        };
        let end = match self.action {
            Action::Full | Action::Poi => start,
            Action::Skip | Action::Mute => time(&self.end),
        };
        start
            .zip(end)
            .and_then(|(start, end)| SegmentSpec::new(self.category, self.action, [start, end]))
            .ok_or_else(|| {
                RequestError::Unavailable(format!("请检查片段 {} 的起止时间及行为。", index + 1))
            })
    }
}

#[derive(PartialEq)]
struct DraftFields {
    index: usize,
    fields: ui_nsh_widgets::player::SegmentFields,
    sizes: Vec<gpui_kit::Size<gpui_kit::Pixels>>,
}

impl ui::nsh_host::Widget for DraftFields {
    fn measure_slots(&mut self, items: &mut [AnyElement], window: &mut Window, cx: &mut gpui_kit::App) {
        self.sizes = crate::video::measure_controls(items, window, cx);
    }

    fn render(&self) -> nsh_core::element::View {
        use nsh_core::prelude::*;
        use ui::nsh_host::{desktop_scale, slot};
        let scale = desktop_scale();
        let controls =
            |row: usize| {
                view()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap(px(7. * scale))
                    .children(self.sizes.iter().enumerate().skip(row * 4).take(4).map(
                        |(index, size)| {
                            slot(index)
                                .flex_none()
                                .w(px(size.width.into()))
                                .max_w_full()
                                .h(px(size.height.into()))
                        },
                    ))
            };
        self.fields.editor(scale, self.index, controls(0), |i| controls(i + 1))
    }
}

#[cfg(all(test, debug_assertions))]
#[test]
fn wrapped_native_segment_inputs_keep_their_own_rows() {
    use gpui_kit::{Render, TestAppContext, TestDispatcher};
    struct Editor([Entity<InputState>; 2]);
    impl Render for Editor {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let mut slots = ["类别", "行为", "预览片段", "移除"]
                .map(|name| Button::new(name).outline().label(name).into_any_element())
                .into_iter()
                .collect::<Vec<_>>();
            for (index, input) in self.0.iter().enumerate() {
                slots.push(
                    div()
                        .debug_selector(move || format!("input-{index}"))
                        .child(Input::new(input).w(rems(7.)))
                        .into_any_element(),
                );
                for name in ["当前位置", "视频开头", "视频结尾"] {
                    slots.push(
                        div()
                            .debug_selector(move || format!("{name}-{index}"))
                            .child(Button::new(name).outline().label(name))
                            .into_any_element(),
                    );
                }
            }
            div().w(px(300.)).child(ui::nsh_host::Surface {
                id: "fields".into(),
                model: DraftFields {
                    index: 0,
                    fields: ui_nsh_widgets::player::SegmentFields::Interval,
                    sizes: Vec::new(),
                },
                palette: ui::Palette::DARK,
                slots,
            })
        }
    }
    let mut app = TestAppContext::build(TestDispatcher::new(0), None);
    app.update(gpui_kit::init);
    let (_, cx) = app.add_window_view(|window, cx| {
        Editor(std::array::from_fn(|_| cx.new(|cx| InputState::new(window, cx))))
    });
    cx.run_until_parked();
    let start = cx.debug_bounds("input-0").unwrap();
    let last = cx.debug_bounds("视频结尾-0").unwrap();
    let end = cx.debug_bounds("input-1").unwrap();
    assert!(start.size.width > px(60.) && start.bottom() <= last.top());
    assert!(last.bottom() <= end.top() && last.right() <= px(300.));
}
