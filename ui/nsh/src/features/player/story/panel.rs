use super::*;

impl Player {
    pub(in crate::features) fn showing_story(self) -> bool {
        self.surface.get() == PlayerSurface::Story
            && self.story.state.with(StoryState::is_prompt)
            && !self.shell.in_pip.get()
    }

    pub(in crate::features) fn story_layer(
        self,
        bounds: impl Fn() -> (f32, f32, f32, f32) + Copy + 'static,
        close: impl Fn() + Copy + 'static,
    ) -> impl IntoElement {
        let active_panel = computed(move || {
            if self.shell.in_pip.get() || self.surface.get() != PlayerSurface::Story {
                return None;
            }
            self.story.state.with(StoryState::panel)
        });
        dynamic(move || {
            active_panel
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
        let loading = move || {
            crate::kit::status::Notice::Loading.panel(self.shell.ui_ctx, "正在加载剧情分支…", None)
        };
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
                    .bg(BAR)
                    .p(px(10.))
                    .gap(px(6.))
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .gap(px(6.))
                            .child(
                                crate::kit::controls::sized_icon_button(
                                    self.shell.ui_ctx,
                                    BACK,
                                    "返回",
                                    44.,
                                    || false,
                                    || false,
                                    close,
                                )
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
                                    self.story
                                        .state
                                        .with(StoryState::remaining)
                                        .map_or_else(String::new, |s| format!("{s} 秒"))
                                },
                                size - 1.,
                                ACCENT,
                            )),
                    )
                    .child(
                        when(move || story.state.with(StoryState::is_submitting), loading)
                            .otherwise(move || {
                                view()
                                    .flex_1()
                                    .child(dynamic(move || {
                                        story.state.with(|s| s.error().map(str::to_owned)).map(
                                            |msg| {
                                                label(msg, size - 1., MUTED)
                                                    .number_of_lines(3)
                                                    .px(px(12.))
                                                    .pb(px(10.))
                                            },
                                        )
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
                                                    story.state.with(StoryState::focus_index)
                                                        == at.index(),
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
                                                        tokens::FOCUS_RING.rgba()
                                                    } else {
                                                        transparent()
                                                    }
                                                })
                                                .bg(move || {
                                                    if focused() {
                                                        tokens::FOCUS_FILL.rgba()
                                                    } else if row().is_some_and(|r| {
                                                        matches!(r.pick, Pick::Follow(_))
                                                    }) {
                                                        tokens::RAISED.rgba()
                                                    } else {
                                                        transparent()
                                                    }
                                                })
                                                .hover(|s| s.bg(tokens::HOVER))
                                                .on_press(move || {
                                                    let i = at.index();
                                                    let panel = data.get();
                                                    if let Some(row) = panel.rows.get(i) {
                                                        self.shell.note_touch_input();
                                                        story.state.update(|state| {
                                                            if let StoryState::Prompt {
                                                                focus,
                                                                ..
                                                            } = state
                                                            {
                                                                *focus = i;
                                                            }
                                                        });
                                                        self.choose_story(&panel, row.pick, false);
                                                    }
                                                })
                                                .child(
                                                    text(label)
                                                        .text_size(px(size))
                                                        .number_of_lines(4)
                                                        .text_color(move || {
                                                            (if focused() {
                                                                ACCENT
                                                            } else {
                                                                match row().map(|r| r.pick) {
                                                                    Some(Pick::Follow(_)) => {
                                                                        PRIMARY
                                                                    }
                                                                    _ => MUTED,
                                                                }
                                                            })
                                                            .rgba()
                                                        }),
                                                )
                                        })
                                        .flex_1()
                                        .element_ref(&story.list)
                                        .key_at(Some)
                                        .estimated_item_size(px(if tv { 68. } else { 56. })),
                                    )
                            }),
                    ),
            )
    }
}
