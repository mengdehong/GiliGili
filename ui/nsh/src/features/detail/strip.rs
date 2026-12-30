use super::*;

#[derive(Clone)]
pub(crate) struct AudioPreview {
    pub title: String,
    pub cover: Option<String>,
}

#[derive(Clone)]
pub(super) enum Strip {
    Loading {
        switching: bool,
        preview: Option<AudioPreview>,
    },
    Failed {
        preview: Option<AudioPreview>,
    },
    Ready(std::rc::Rc<Details>),
}

impl Strip {
    pub(super) fn details(&self) -> Option<Details> {
        match self {
            Self::Ready(details) => Some(**details),
            _ => None,
        }
    }

    pub(super) fn preview(&self) -> Option<&AudioPreview> {
        match self {
            Self::Loading { preview, .. } | Self::Failed { preview } => preview.as_ref(),
            Self::Ready(_) => None,
        }
    }
}

fn poster(src: Option<ImageSrc>) -> View {
    view()
        .w(px(60.))
        .h(px(36.))
        .rounded(px(tokens::radius::SM))
        .overflow_hidden()
        .items_center()
        .justify_center()
        .bg(ACTIVE)
        .child(icon(SOUND, 18., || ACCENT.rgba()))
        .child(src.map(|src| {
            image(src)
                .absolute()
                .inset_0()
                .size_full()
                .object_fit(nsh_core::ResizeMode::Cover)
        }))
}

impl Navigation {
    pub fn audio_key(self, key: &str) -> bool {
        let Some(strip) = self.audio.get_untracked() else {
            return false;
        };
        if self.audio_queue_open.get_untracked() && matches!(key, "back" | "escape") {
            self.audio_queue_open.set(false);
            return true;
        }
        if !matches!(key, "pause" | "play" | "toggle" | "previous" | "next") {
            return false;
        }
        if let Some(d) = strip.details() {
            d.player.audio_key(key);
        }
        true
    }

    pub fn audio_strip(self, shell: Shell) -> impl IntoElement {
        dynamic(move || {
            let strip = self.audio.get()?;
            let ctx = shell.ui_ctx;
            let player = strip.details().map(|d| d.player);
            let preview_title = strip.preview().map(|p| p.title.clone());
            let resume = view()
                .flex_1()
                .min_w_0()
                .h_full()
                .flex_row()
                .gap(px(tokens::space::SM))
                .items_center()
                .role(AccessibilityRole::Button)
                .test_id("audio-strip-resume")
                .label(move || {
                    player
                        .map(|p| format!("返回播放器 · {}", p.display_title()))
                        .or_else(|| preview_title.as_ref().map(|t| format!("返回播放器 · {t}")))
                        .unwrap_or_else(|| "返回播放器".to_owned())
                })
                .on_press(move || {
                    shell.note_touch_input();
                    self.audio_queue_open.set(false);
                    self.audio.set(None);
                });
            let resume = match player {
                Some(player) => {
                    let time = computed(move || player.audio_time());
                    resume.child(poster(player.audio_poster(160))).child(
                        view()
                            .flex_1()
                            .min_w_0()
                            .gap(px(2.))
                            .child(label(move || player.display_title(), 14., PRIMARY))
                            .child(label(move || time.get(), 12., MUTED)),
                    )
                }
                None => {
                    let status = match &strip {
                        Strip::Failed { .. } => "加载失败，点此查看",
                        Strip::Loading {
                            switching: true, ..
                        } => "正在切集…",
                        Strip::Loading {
                            switching: false, ..
                        } => "正在加载音频…",
                        Strip::Ready(_) => "",
                    };
                    if let Some(preview) = strip.preview().cloned() {
                        resume
                            .child(poster(preview.cover.map(ImageSrc::from)))
                            .child(
                                view()
                                    .flex_1()
                                    .min_w_0()
                                    .gap(px(2.))
                                    .child(label(preview.title, 14., PRIMARY))
                                    .child(label(status, 12., MUTED)),
                            )
                    } else {
                        resume.child(label(status, 14., PRIMARY))
                    }
                }
            };
            Some(
                view()
                    .test_id("audio-strip")
                    .h(px(56.))
                    .flex_shrink_0()
                    .flex_row()
                    .items_center()
                    .pl(move || {
                        let policy = ctx.get();
                        px(12.
                            + if policy.uses_bottom_nav() {
                                policy.overscan_padding().left
                            } else {
                                0.
                            })
                    })
                    .pr(move || px(4. + ctx.get().overscan_padding().right))
                    .bg(tokens::BG)
                    .child(resume)
                    .child(player.map(|p| p.audio_controls()))
                    .child(player.filter(|p| p.has_episodes()).map(|_| {
                        icon_button(
                            ctx,
                            LIST,
                            "播放列表",
                            || false,
                            || false,
                            move || {
                                shell.note_touch_input();
                                self.audio_queue_open.set(true);
                            },
                        )
                        .test_id("audio-strip-list")
                    }))
                    .child(
                        icon_button(
                            ctx,
                            CLOSE,
                            "关闭音频播放",
                            || false,
                            || false,
                            move || self.close_audio(),
                        )
                        .test_id("audio-strip-close"),
                    )
                    .child(
                        view()
                            .absolute()
                            .top_0()
                            .left_0()
                            .right_0()
                            .h(px(2.))
                            .bg(tokens::hairline)
                            .child(player.map(|p| {
                                view()
                                    .h_full()
                                    .bg(ACCENT)
                                    .w(move || relative(p.played_fraction()))
                            })),
                    ),
            )
        })
    }

    pub fn audio_queue(self, shell: Shell) -> impl IntoElement {
        dynamic(move || {
            if !self.audio_queue_open.get() {
                return None;
            }
            let d = self.audio.get()?.details()?;
            let tab = d.drawer_backing_tab(FullscreenDrawerTab::Episodes);
            let first = d.episode_offset(tab);
            let count = d.count_for(tab).saturating_sub(first);
            let close = move || self.audio_queue_open.set(false);
            let ctx = shell.ui_ctx;
            Some(adaptive_sheet(
                ctx,
                SheetConfig::new("audio-queue", "播放列表"),
                close,
                list(count, move |at| {
                    kit::sheet::sheet_row(
                        ctx,
                        None,
                        move || d.episode_label(tab, at.index() + first),
                        None,
                        || false,
                        move || d.active_episode(tab) == Some(at.index()),
                        false,
                        true,
                        move || {
                            shell.note_touch_input();
                            close();
                            if d.active_episode(tab) != Some(at.index()) {
                                d.choose_in(tab, at.index() + first);
                            }
                        },
                    )
                    .bind_test_id(move || format!("audio-episode-{}", at.index()))
                })
                .flex_1()
                .initial_scroll_index(d.active_episode(tab).unwrap_or_default())
                .estimated_item_size(px(ctx.get_untracked().sheet_row_height()))
                .content_padding(px(tokens::space::SM))
                .row_gap(px(tokens::space::XS)),
            ))
        })
    }
}
