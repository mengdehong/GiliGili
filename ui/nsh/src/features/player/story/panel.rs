use super::*;

impl Player {
    pub(in crate::features) fn showing_story(self) -> bool {
        self.story.panel.with(Option::is_some) && !self.shell.in_pip.get()
    }

    pub(in crate::features) fn story_layer(
        self,
        bounds: impl Fn() -> (f32, f32, f32, f32) + Copy + 'static,
        close: impl Fn() + Copy + 'static,
    ) -> impl IntoElement {
        dynamic(move || {
            if self.shell.in_pip.get() {
                return None;
            }
            self.story
                .panel
                .get()
                .map(|panel| untracked(|| self.question_panel(bounds, panel, close)))
        })
    }

    fn question_panel(
        self,
        bounds: impl Fn() -> (f32, f32, f32, f32) + Copy + 'static,
        data: Arc<Panel>,
        close: impl Fn() + Copy + 'static,
    ) -> View {
        let story = self.story;
        let tv = self.shell.tv;
        let count = data.rows.len();
        let question = data.question.clone();
        let data = stored(data);
        let size = if tv { 19. } else { 16. };
        view()
            .absolute()
            .inset_0()
            .test_id("story-panel")
            .child(view().absolute().inset_0().on_press(|| {}))
            .child(
                view()
                    .absolute()
                    .test_id("story-choices")
                    .left(move || px(bounds().0))
                    .top(move || px(bounds().1))
                    .w(move || px(bounds().2))
                    .h(move || px(bounds().3))
                    .bg(rgb(BAR))
                    .p(px(10.))
                    .gap(px(6.))
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .gap(px(6.))
                            .child(
                                action(BACK, "返回", 44., || false, || false, close)
                                    .test_id("story-back"),
                            )
                            .child(
                                label(question, size + 1., PRIMARY)
                                    .font_weight(FontWeight::BOLD)
                                    .number_of_lines(2)
                                    .flex_1(),
                            )
                            .child(label(
                                move || {
                                    if story.busy.get() || story.error.get().is_some() {
                                        String::new()
                                    } else {
                                        story
                                            .remaining
                                            .get()
                                            .map_or_else(String::new, |s| format!("{s} 秒"))
                                    }
                                },
                                size - 1.,
                                ACCENT,
                            )),
                    )
                    .child(
                        when(story.busy, move || waiting("正在加载剧情分支…")).otherwise(
                            move || {
                                view()
                                    .flex_1()
                                    .child(dynamic(move || {
                                        story.error.get().map(|msg| {
                                            label(msg, size - 1., MUTED)
                                                .number_of_lines(3)
                                                .px(px(12.))
                                                .pb(px(10.))
                                        })
                                    }))
                                    .child(
                                        list(count, move |at| {
                                            let row = move || {
                                                let index = at.index();
                                                data.with(|d| d.rows.get(index).cloned())
                                            };
                                            let label =
                                                move || row().map(|r| r.label).unwrap_or_default();
                                            let focused = move || {
                                                kit::focus::shows_focus(
                                                    self.shell.policy(),
                                                    story.focus.get() == at.index(),
                                                )
                                            };
                                            view()
                                                .w_full()
                                                .min_h(px(if tv { 62. } else { 50. }))
                                                .bind_test_id(move || {
                                                    format!("story-row-{}", at.index())
                                                })
                                                .role(AccessibilityRole::Button)
                                                .label(label)
                                                .accessibility_state(move || selection(focused()))
                                                .px(px(14.))
                                                .py(px(10.))
                                                .mb(px(5.))
                                                .justify_center()
                                                .rounded(px(tokens::radius::MD))
                                                .border(move || {
                                                    px(kit::focus::focus_border_width(
                                                        self.shell.policy(),
                                                    ))
                                                })
                                                .border_color(move || {
                                                    if focused() {
                                                        rgb(tokens::FOCUS_RING)
                                                    } else {
                                                        transparent()
                                                    }
                                                })
                                                .bg(move || {
                                                    if focused() {
                                                        rgb(tokens::FOCUS_FILL)
                                                    } else if row().is_some_and(|r| {
                                                        matches!(r.pick, Pick::Follow(_))
                                                    }) {
                                                        rgb(tokens::RAISED)
                                                    } else {
                                                        transparent()
                                                    }
                                                })
                                                .hover(|s| s.bg(rgb(tokens::HOVER)))
                                                .on_press(move || {
                                                    let i = at.index();
                                                    let panel = data.get();
                                                    if let Some(row) = panel.rows.get(i) {
                                                        self.shell.note_touch_input();
                                                        story.focus.set(i);
                                                        self.choose_story(&panel, row.pick, false);
                                                    }
                                                })
                                                .child(
                                                    text(label)
                                                        .text_size(px(size))
                                                        .number_of_lines(4)
                                                        .text_color(move || {
                                                            rgb(if focused() {
                                                                ACCENT
                                                            } else {
                                                                match row().map(|r| r.pick) {
                                                                    Some(Pick::Follow(_)) => {
                                                                        PRIMARY
                                                                    }
                                                                    _ => MUTED,
                                                                }
                                                            })
                                                        }),
                                                )
                                        })
                                        .flex_1()
                                        .element_ref(&story.list)
                                        .key_at(Some)
                                        .estimated_item_size(px(if tv { 68. } else { 56. })),
                                    )
                            },
                        ),
                    ),
            )
    }
}
