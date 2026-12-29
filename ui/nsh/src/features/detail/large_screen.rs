use super::*;
use actions::Button;
use kit::focus::focus_chrome;
use ui_model::design::{self, ActionLeading, VideoActionLayout};

impl Details {
    pub(super) fn finished_panel(self) -> impl IntoElement {
        use design::finished::{CARD_GAP, RecommendationRow};
        use ui_nsh_widgets::FinishedPanel;

        dynamic(move || {
            let frame = self.layout.get();
            let size = [
                frame.player_w.min(frame.player_h * 16. / 9.),
                frame.player_h - 100.,
            ];
            let row = RecommendationRow::fit(
                size,
                self.player.is_fullscreen(),
                self.related.with(Vec::len),
            );
            let panel = FinishedPanel::Mobile {
                card_width: row.as_ref().map_or(0., |row| row.card_width),
                gap: CARD_GAP,
                hover: tokens::HOVER.rgba(),
            };
            let replay = crate::kit::controls::action_pill(
                self.shell.ui_ctx,
                REFRESH,
                FinishedPanel::REPLAY,
                || false,
                || false,
                move || {
                    self.player.key("play");
                },
            )
            .bg(tokens::SURFACE);
            let cards = (0..row.map_or(0, |row| row.count))
                .map(move |index| {
                    let cover = self.related_cover(move || index, 480);
                    panel
                        .card(
                            index,
                            move || {
                                self.related.with(|items| {
                                    items
                                        .get(index)
                                        .map_or_else(String::new, |c| c.title.clone())
                                })
                            },
                            move || {
                                self.related.with(|items| {
                                    items
                                        .get(index)
                                        .map_or_else(String::new, |c| c.owner.clone())
                                })
                            },
                            cover.thumbnail(),
                            None::<View>,
                        )
                        .on_press(move || {
                            self.shell.note_touch_input();
                            self.focus.set(Focus::Recommendation(index));
                            self.choose_in(Tab::Related, index);
                        })
                })
                .collect();
            panel.render(replay, cards)
        })
    }

    pub(super) fn toggle_theater(self) {
        self.player.set_theater(
            self.player.is_fullscreen_untracked() || !self.player.is_theater_untracked(),
        );
        self.focus.set(Focus::Player);
    }

    pub(super) fn large_workspace(self) -> View {
        let frame = self.inline;
        view()
            .absolute()
            .inset_0()
            .pointer_events(PointerEvents::BoxNone)
            .test_id("large-detail")
            .child(when(
                move || {
                    self.player.is_theater()
                        && !self.player.is_fullscreen()
                        && !self.shell.in_pip.get()
                        && !self.floating_player_only()
                },
                move || self.titlebar(),
            ))
            .child(when(
                move || {
                    !self.player_fills_window()
                        && !self.player.showing_story()
                        && (frame.get().two_pane || !self.tablet_upload())
                },
                move || {
                    when(move || frame.get().two_pane, move || self.wide_summary()).otherwise(
                        move || {
                            when(
                                move || self.stacked_actions(),
                                move || self.stacked_summary(),
                            )
                            .otherwise(move || self.summary(frame))
                        },
                    )
                },
            ))
            .child(
                self.inspector(
                    view().flex_none().child(
                        when(
                            move || self.split_recommendations() && self.tab.get() == Tab::Notes,
                            move || {
                                view()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(6.))
                                    .child(icon_button(
                                        self.shell.ui_ctx,
                                        BACK,
                                        "关闭笔记",
                                        move || matches!(self.focus.get(), Focus::Tab(_)),
                                        || false,
                                        move || {
                                            self.shell.note_touch_input();
                                            self.toggle_notes();
                                        },
                                    ))
                                    .child(label(
                                        "视频笔记",
                                        if self.shell.tv { 18. } else { 14. },
                                        tokens::INK,
                                    ))
                            },
                        )
                        .otherwise(move || {
                            when(
                                move || !self.tabs.get().is_empty(),
                                move || self.detail_tabs(),
                            )
                        }),
                    ),
                    self.sidebar_body(),
                    when(
                        move || {
                            !self.shell.tv
                                && !self.inspector_hidden()
                                && !self.split_recommendations()
                        },
                        move || {
                            if self.tablet_upload() {
                                self.discussion
                                    .phone_replies(self.panel, move || self.action_login())
                                    .into_element()
                            } else {
                                self.discussion.replies(self.panel).into_element()
                            }
                        },
                    ),
                )
                .test_id("detail-browser"),
            )
            .child(self.render_theater_sidebar())
            .child(when(
                move || {
                    self.split_recommendations()
                        && !self.player_fills_window()
                        && self.discussion.in_replies()
                },
                move || {
                    view()
                        .absolute()
                        .left(move || px(frame.get().x))
                        .top(move || px(frame.get().y + frame.get().player_h))
                        .w(move || px(frame.get().player_w))
                        .h(move || px(frame.get().summary_h))
                        .pointer_events(PointerEvents::BoxNone)
                        .items_center()
                        .child(
                            view()
                                .flex_1()
                                .w_full()
                                .max_w(move || px(self.shell.policy().comment_width()))
                                .child(self.discussion.workspace_replies(
                                    self.main_comments,
                                    self.workspace.actions().is_some(),
                                    move || self.action_login(),
                                )),
                        )
                },
            ))
    }

    pub(super) fn sidebar_body(self) -> View {
        let collapsed = computed(move || self.sidebar_collapsed());
        self.browser_body(std::convert::identity, move |tab| {
            if collapsed.get() {
                view().into_element()
            } else {
                self.section(tab)
            }
        })
        .test_id("detail-sidebar-body")
        .overflow_hidden()
        .max_h(move || {
            if collapsed.get() {
                return px(0.);
            }
            let height = self.inline.get().h;
            if !self.split_recommendations() {
                return px(height);
            }
            if self.shell.tv {
                let rows = self.count().clamp(1, 3) as f32;
                let preferred = match self.tab.get() {
                    Tab::Parts => {
                        rows * TV_PART_HEIGHT + (rows - 1.).max(0.) * tokens::space::XS + 12.
                    }
                    Tab::Seasons => rows * 56. + (rows - 1.).max(0.) * tokens::space::XS + 12.,
                    Tab::Collection | Tab::Queue => {
                        rows * 60. + (rows - 1.).max(0.) * tokens::space::XS + 12.
                    }
                    Tab::Notes => height * 0.55,
                    _ => height * 0.45,
                };
                return px(preferred.min(height * 0.48));
            }
            let preferred = match self.tab.get() {
                Tab::Parts => self.count().min(4) as f32 * PART_HEIGHT + design::GUTTER,
                Tab::Collection => self.count().saturating_sub(1).min(4) as f32 * 54. + 54.,
                Tab::Queue => self.count().min(4) as f32 * 54. + 56.,
                Tab::Danmaku => 5. * 40.,
                _ => height,
            };
            px(preferred.min(height * 0.5))
        })
    }

    fn summary_frame(self) -> View {
        let g = self.inline;
        view()
            .test_id("detail-left-info")
            .absolute()
            .left(move || px(g.get().x))
            .top(move || px(g.get().y + g.get().player_h))
            .w(move || px(g.get().player_w))
            .h(move || px(g.get().summary_h))
            .overflow_hidden()
    }

    fn summary(self, g: Memo<Layout>) -> View {
        let ctx = self.shell.ui_ctx;
        let data = self.data.get();
        let video = &data.video;
        let local = data.local().is_some();
        let owner = if local {
            "离线播放".to_owned()
        } else {
            video.owner.clone()
        };
        let stats = format_stats_line(video.stats.as_ref());
        let has_stats = !stats.is_empty();
        let preview = intro_preview(&video.description);
        let compact = move || g.get().summary_h < 100.;
        let tv = ctx.get_untracked().is_tv();
        let scale = TypeScale::for_distance(ctx.get_untracked().distance);
        let avatar = video.owner_avatar.clone();
        let show_profile = self.author().is_some();
        let author = view()
            .flex_row()
            .flex_1()
            .min_w_0()
            .items_center()
            .gap(px(tokens::space::SM))
            .when(show_profile, |v| {
                v.role(AccessibilityRole::Button)
                    .label("UP 主空间")
                    .on_press(move || {
                        self.shell.note_touch_input();
                        self.open_author();
                    })
            })
            .child((!local).then(|| rich::avatar(avatar.as_deref(), if tv { 32. } else { 26. })))
            .child(
                text(owner)
                    .text_size(px(scale.label))
                    .text_color(tokens::INK)
                    .number_of_lines(1)
                    .flex_shrink(1.)
                    .min_w_0(),
            );
        let actions = view()
            .test_id("detail-action-bar")
            .flex_row()
            .items_center()
            .gap(px(tokens::space::XS))
            .child(tv.then(|| {
                action_pill(
                    ctx,
                    PLAY,
                    "全屏播放",
                    || false,
                    move || self.focus.get() == Focus::Fullscreen,
                    move || self.player.set_full(true),
                )
                .test_id("detail-play-fullscreen")
            }))
            .child(self.can_download().then(|| {
                icon_button(
                    ctx,
                    DOWNLOAD,
                    "下载",
                    move || self.focus.get() == Focus::Download,
                    || false,
                    move || {
                        self.shell.note_touch_input();
                        self.player.request_download();
                    },
                )
                .test_id("download-open")
            }))
            .child(show_profile.then(|| {
                icon_button(
                    ctx,
                    PROFILE,
                    "UP 主空间",
                    move || self.focus.get() == Focus::Author,
                    || false,
                    move || {
                        self.shell.note_touch_input();
                        self.open_author();
                    },
                )
                .test_id("detail-creator")
            }))
            .child((!tv && !local).then(|| {
                icon_button(
                    ctx,
                    SHARE,
                    "分享",
                    || false,
                    || false,
                    move || {
                        self.shell.note_touch_input();
                        self.player.share_video();
                    },
                )
                .test_id("detail-share")
            }));
        self.summary_frame()
            .bg(tokens::BG)
            .border_b_1()
            .border_color(tokens::hairline)
            .px(px(tokens::space::MD))
            .pt(move || px(if compact() { 0. } else { tokens::space::SM }))
            .gap(px(tokens::space::XS))
            .child(when(
                move || g.get().summary_h >= 70.,
                move || {
                    text(move || self.player.display_title())
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(tokens::INK)
                        .text_size(px(scale.section))
                        .number_of_lines(move || if g.get().summary_h >= 150. { 2_u32 } else { 1 })
                },
            ))
            .child(
                view()
                    .w_full()
                    .flex_row()
                    .items_center()
                    .gap(px(tokens::space::XS))
                    .child(author)
                    .child(self.supporter_badge())
                    .child(actions),
            )
            .child(when(
                move || !compact() && (has_stats || self.online_viewers.get().is_some()),
                move || {
                    let stats = stats.clone();
                    text(move || {
                        let online = self
                            .online_viewers
                            .get()
                            .map(|count| format!("{count} 人正在看"));
                        match (stats.is_empty(), online) {
                            (false, Some(viewers)) => format!("{stats}  ·  {viewers}"),
                            (true, Some(viewers)) => viewers,
                            _ => stats.clone(),
                        }
                    })
                    .test_id("detail-stats-line")
                    .text_size(px(scale.meta))
                    .text_color(tokens::MUTED)
                    .number_of_lines(1)
                },
            ))
            .child((!preview.is_empty()).then(|| {
                when(
                    move || g.get().summary_h >= 190.,
                    move || {
                        text(preview.clone())
                            .test_id("detail-intro-preview")
                            .text_size(px(scale.body))
                            .text_color(tokens::MUTED)
                            .number_of_lines(2)
                    },
                )
            }))
    }
}

impl Details {
    fn byline(self) -> View {
        let scale = TypeScale::for_distance(self.shell.policy_untracked().distance);
        let data = self.data.get();
        let video = &data.video;
        let stats = video.stats.as_ref();
        let time = video.published_at.map(mobile_client::rich::posted);
        let mut metadata = [
            time,
            stats
                .and_then(|s| s.views)
                .map(|v| format!("{} 播放", number(v))),
            stats
                .and_then(|s| s.danmaku)
                .map(|v| format!("{} 弹幕", number(v))),
        ]
        .into_iter()
        .flatten()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("  ·  ");
        if let Some(series) = data.series() {
            let info = &series.info;
            metadata = [
                info.stats.views.map(|n| format!("{} 播放", number(n))),
                info.stats.danmakus.map(|n| format!("{} 弹幕", number(n))),
                info.update.clone(),
            ]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join("  ·  ");
        }
        let multi = video.parts.len() > 1;
        let warning = video.warning.clone();
        view()
            .w_full()
            .flex_none()
            .gap(px(3.))
            .on_layout(move |b: &Bounds<Points>| {
                self.byline_height.replace(b.size.height.0);
            })
            .child(dynamic(move || {
                if self.data.get().local().is_some() {
                    return widgets::offline_badge("离线播放", scale.label / 14.);
                }
                let frame = self.inline.get();
                let width = if frame.two_pane {
                    frame.player_w.min(self.shell.policy().comment_width()) - 2. * tokens::space::SM
                } else {
                    frame.player_w - 2. * design::ITEM_GAP
                };
                if let Some(panel) = self.workspace.actions() {
                    panel.counts.get();
                }
                let items = self.workspace_actions();
                untracked(|| self.action_bar(items, width))
            }))
            .child(
                widgets::metadata(
                    move || {
                        let mut parts = Vec::with_capacity(3);
                        if !metadata.is_empty() {
                            parts.push(metadata.clone());
                        }
                        if let Some(count) = self.online_viewers.get() {
                            parts.push(format!("{count} 人正在看"));
                        }
                        if multi {
                            parts.push(format!("第 {} P", self.player.part.get()));
                        }
                        parts.join("  ·  ")
                    },
                    warning,
                    scale.meta,
                )
                .child(self.supporter_badge()),
            )
    }

    fn stacked_summary(self) -> View {
        let scale = TypeScale::for_distance(self.shell.policy_untracked().distance);
        self.summary_frame()
            .px(px(design::ITEM_GAP))
            .pt(px(design::SMALL_GAP))
            .gap(px(4.))
            .child(
                label(
                    move || self.player.display_title(),
                    scale.section,
                    tokens::INK,
                )
                .font_weight(FontWeight::MEDIUM),
            )
            .child(self.byline())
    }

    fn titlebar(self) -> View {
        let ctx = self.shell.ui_ctx;
        let scale = TypeScale::for_distance(ctx.get_untracked().distance);
        use kit::navigation as chrome;
        chrome::toolbar_at(
            ctx,
            move || !self.player.is_theater(),
            chrome::actions()
                .child(
                    chrome::history_button(
                        ctx,
                        false,
                        || true,
                        move || self.focus.get() == Focus::Back,
                        move || {
                            self.shell.note_touch_input();
                            self.back();
                        },
                    )
                    .test_id("detail-back"),
                )
                .child(self.browser.map(|b| {
                    chrome::history_button(
                        ctx,
                        true,
                        move || b.detail_can_forward(),
                        move || self.focus.get() == Focus::Forward,
                        move || {
                            self.shell.note_touch_input();
                            b.detail_forward();
                        },
                    )
                    .test_id("detail-forward")
                })),
            view().items_center().child(
                label(
                    move || self.player.display_title(),
                    scale.label,
                    tokens::INK,
                )
                .font_weight(FontWeight::MEDIUM),
            ),
            chrome::actions()
                .child(when(
                    move || self.theater_active(),
                    move || {
                        chrome::toolbar_button(
                            ctx,
                            PANEL_RIGHT,
                            "视频侧栏",
                            || false,
                            move || self.theater.is_open(),
                            move || {
                                self.shell.note_touch_input();
                                self.toggle_theater_sidebar();
                            },
                        )
                        .test_id("detail-sidebar-toggle")
                    },
                ))
                .child(when(
                    move || self.can_toggle_theater(),
                    move || {
                        dynamic(move || {
                            let active = self.player.is_theater();
                            chrome::toolbar_button(
                                ctx,
                                MEDIA_VIDEO,
                                if active {
                                    "退出影院模式"
                                } else {
                                    "影院模式"
                                },
                                || false,
                                move || active,
                                move || {
                                    self.shell.note_touch_input();
                                    self.toggle_theater();
                                },
                            )
                            .test_id("detail-theater")
                        })
                    },
                ))
                .child(self.browser.map(|b| {
                    chrome::toolbar_button(
                        ctx,
                        SEARCH,
                        "搜索",
                        move || self.focus.get() == Focus::Search,
                        || false,
                        move || {
                            self.shell.note_touch_input();
                            b.detail_search();
                        },
                    )
                    .test_id("detail-search")
                }))
                .child(
                    chrome::toolbar_button(
                        ctx,
                        REFRESH,
                        "刷新",
                        move || self.focus.get() == Focus::Refresh,
                        || false,
                        move || {
                            self.shell.note_touch_input();
                            self.refresh_workspace();
                        },
                    )
                    .test_id("detail-refresh"),
                ),
        )
    }

    fn wide_byline(self) -> View {
        let scale = TypeScale::for_distance(self.shell.ui_ctx.get_untracked().distance);
        self.byline().child(when(
            move || self.about_expanded.get(),
            move || {
                let current = self.data.get();
                view()
                    .test_id("detail-inline-description")
                    .w_full()
                    .gap(px(6.))
                    .py(px(8.))
                    .child(
                        text(move || self.player.display_title())
                            .text_size(px(scale.section))
                            .text_color(tokens::INK),
                    )
                    .child(self.bvid(current.video.bvid.to_string(), scale.meta))
                    .child(self.description_body(&current.description, scale.body))
                    .child(self.credits(&current, scale.body))
                    .child(
                        current
                            .video
                            .stats
                            .as_ref()
                            .and_then(|v| v.shares)
                            .map(|n| {
                                label(format!("分享 {}", number(n)), scale.meta, tokens::MUTED)
                            }),
                    )
            },
        ))
    }

    fn wide_summary(self) -> View {
        let ctx = self.shell.ui_ctx;
        let titlebar = self.titlebar();
        let chrome = view()
            .absolute()
            .inset_0()
            .pointer_events(PointerEvents::BoxNone)
            .child(titlebar)
            .child(self.browser.map(|b| {
                view()
                    .flex_row()
                    .flex_1()
                    .min_h_0()
                    .pointer_events(PointerEvents::BoxNone)
                    .child(dynamic(move || b.detail_rail()))
            }));
        if self.tablet_upload() {
            return chrome;
        }
        let summary = self
            .summary_frame()
            .child(if !self.shell.tv && self.comments_enabled() {
                if self.data.get().is_course() {
                    view().flex_1().items_center().child(
                        view()
                            .flex_1()
                            .w_full()
                            .max_w(move || px(ctx.get().comment_width()))
                            .child(
                                when(self.course_comments_opened, move || {
                                    self.main_conversation(self.wide_byline())
                                })
                                .otherwise(move || {
                                    scroll()
                                        .scrollable(move || !self.modal_open())
                                        .element_ref(&self.main_comments)
                                        .flex_1()
                                        .child(self.wide_byline())
                                        .child(
                                            view().pt(px(12.)).flex_row().child(
                                                action_pill(
                                                    ctx,
                                                    COMMENT,
                                                    "加载课程评论",
                                                    || false,
                                                    || false,
                                                    move || {
                                                        self.shell.note_touch_input();
                                                        self.course_comments_opened.set(true);
                                                        self.discussion.show();
                                                    },
                                                )
                                                .test_id("course-load-comments"),
                                            ),
                                        )
                                }),
                            ),
                    )
                } else {
                    view().flex_1().items_center().child(
                        view()
                            .flex_1()
                            .w_full()
                            .max_w(move || px(ctx.get().comment_width()))
                            .child(self.main_conversation(self.wide_byline())),
                    )
                }
            } else {
                view().flex_1().child(
                    scroll()
                        .scrollable(move || !self.modal_open())
                        .element_ref(&self.main_comments)
                        .on_scroll_drag_start(move |_: &Point<Points>| {
                            self.shell.note_touch_input()
                        })
                        .flex_1()
                        .on_scroll(move |e: &ScrollEvent| {
                            self.main_offset.replace(e.offset.y.0);
                        })
                        .child(self.wide_byline()),
                )
            });
        chrome.child(summary)
    }

    fn action_bar(self, items: Vec<Focus>, width: f32) -> View {
        let base = view().w_full().test_id("detail-action-bar").gap(px(4.));
        let leading = items.partition_point(|item| {
            matches!(
                item,
                Focus::Author | Focus::Action(Button::Follow | Button::Subscribe | Button::Reviews)
            )
        });
        let layout = VideoActionLayout::new(
            width,
            (leading > 0).then_some(if self.data.get().series().is_some() {
                ActionLeading::Season
            } else {
                ActionLeading::Owner
            }),
        );
        let compact = if self.shell.tv {
            width < 660.
        } else {
            layout.compact
        };
        let control = |&item| self.action_control(item, width, compact);
        if self.shell.tv {
            return base.flex_row().gap(px(2.)).items_center().children(
                items
                    .iter()
                    .filter(|item| **item != Focus::Supporter)
                    .map(control),
            );
        }
        let tools = &items[leading..];
        let reactions = tools.partition_point(|item| {
            matches!(
                item,
                Focus::Action(Button::Like | Button::Coin | Button::Favorite)
            )
        });
        widgets::action_bar(
            (leading > 0).then(|| widgets::creator_strip(items[..leading].iter().map(control), 4.)),
            tools[..reactions].iter().map(control),
            tools[reactions..].iter().map(control),
            layout.inline,
        )
    }

    fn action_control(self, item: Focus, width: f32, compact: bool) -> View {
        let ctx = self.shell.ui_ctx;
        let tv = self.shell.tv;
        let scale = TypeScale::for_distance(ctx.get_untracked().distance);
        let data = self.data.get();
        let video = &data.video;
        let focused = move || self.focus.get() == item;
        let press = move || {
            self.shell.note_touch_input();
            self.submit_workspace(item)
        };
        let size = if tv { 44. } else { 36. };
        if item == Focus::Author {
            let name = video.owner.clone();
            let size_avatar = if tv { 32. } else { 28. };
            let row = widgets::creator(
                name.clone(),
                rich::avatar(video.owner_avatar.as_deref(), size_avatar),
                size_avatar,
                scale.label,
            )
            .label(format!("打开 {name} 的空间"))
            .on_press(press)
            .when(tv, |v| v.flex_1())
            .flex_shrink(1.)
            .h(px(size));
            return focus_chrome(row, ctx, focused, || false, tokens::radius::SM);
        }
        let (id, name, glyph) = match item {
            Focus::Action(b) => b.info(),
            Focus::Download => Button::Download.info(),
            Focus::Notes => ("detail-notes", "笔记", EDIT),
            _ => ("detail-description", "详情", CHEVRON_DOWN),
        };
        let panel = self.workspace.actions();
        let active = move || match (panel, item) {
            (Some(p), Focus::Action(Button::Follow)) => p.following() == Some(true),
            (Some(p), Focus::Action(button)) => p.active(button),
            (_, Focus::Description) => self.about_expanded.get(),
            (_, Focus::Notes) => self.tab.get() == Tab::Notes,
            _ => false,
        };
        let subscribe = item == Focus::Action(Button::Subscribe);
        let season_name = if data
            .series()
            .is_some_and(|s| s.info.kind == app_core::pgc::SeasonKind::Anime)
        {
            "追番"
        } else {
            "追剧"
        };
        let is_follow = item == Focus::Action(Button::Follow) || subscribe;
        let show_count = !compact || !tv && width >= 500.;
        let show_name = if tv { width >= 840. } else { !compact };
        let caption = match item {
            Focus::Action(button @ (Button::Coin | Button::Like | Button::Favorite))
                if show_count =>
            {
                let count = panel.map_or_else(
                    || name.to_owned(),
                    |p| {
                        p.adjusted_count(
                            button,
                            video.stats.as_ref(),
                            self.shell.policy_untracked().is_tablet(),
                        )
                    },
                );
                Some(if show_name && count != name {
                    format!("{name} {count}")
                } else {
                    count
                })
            }
            Focus::Action(Button::Reviews) => Some(
                data.series()
                    .and_then(|s| s.info.rating)
                    .map_or_else(|| "评价".into(), |r| format!("{:.1} 评价", r.score)),
            ),
            Focus::Description if tv && !compact => Some(name.to_owned()),
            _ => None,
        };
        let highlighted = move || subscribe || (!is_follow && active());
        let tint = move || {
            (if highlighted() {
                tokens::ACCENT
            } else if item == Focus::Action(Button::Follow) && active() {
                tokens::MUTED
            } else {
                tokens::INK
            })
            .rgba()
        };
        let row = view()
            .test_id(id)
            .when(item == Focus::Action(Button::Coin), |v| {
                if let Some(panel) = panel {
                    v.element_ref(&panel.coin_anchor())
                } else {
                    v
                }
            })
            .role(AccessibilityRole::Button)
            .label(name)
            .on_press(press)
            .when(item == Focus::Action(Button::Like), |v| {
                if tv {
                    v.on_long_press(move || {
                        if let Some(panel) = panel {
                            panel.triple(self)
                        }
                    })
                } else {
                    let pending = stored(None);
                    widgets::hold_to_triple(
                        v,
                        || tokens::ACCENT.rgba(),
                        move || {
                            self.shell.note_touch_input();
                            let next = panel.and_then(|p| p.prepare_triple(self));
                            let ok = next.is_some();
                            pending.replace(next);
                            ok
                        },
                        move || {
                            if let (Some(panel), Some(status)) = (panel, pending.replace(None)) {
                                panel.submit_triple(self, status);
                            }
                        },
                    )
                }
            })
            .when(item == Focus::Action(Button::Favorite), |v| {
                v.on_long_press(move || {
                    if let Some(panel) = panel {
                        self.shell.note_touch_input();
                        panel.manage_folders(self);
                    }
                })
            })
            .accessibility_state(move || selection(active() || shows_focus(ctx.get(), focused())))
            .tooltip(kit::controls::icon_hint(name))
            .flex_none()
            .flex_row()
            .gap(px(4.))
            .items_center()
            .justify_center()
            .h(px(size))
            .min_w(px(size))
            .px(px(if compact { 2. } else { 5. }))
            .child(
                (!tv && item == Focus::Description).then(|| label(name, scale.meta, tokens::INK)),
            )
            .child((!is_follow).then(|| {
                dynamic(move || {
                    let source = match item {
                        Focus::Description if active() => CHEVRON_UP,
                        Focus::Action(button) => button.glyph(active()),
                        _ => glyph,
                    };
                    icon(source, if tv { 20. } else { 16. }, tint)
                })
            }))
            .child(is_follow.then(|| {
                text(move || {
                    if subscribe {
                        match panel.and_then(actions::Panel::follow_status) {
                            Some(status) if status != app_core::pgc::FollowStatus::Unfollowed => {
                                format!("已{season_name} · {}", status.label())
                            }
                            _ => season_name.into(),
                        }
                    } else if active() {
                        "已关注".to_owned()
                    } else {
                        "关注".to_owned()
                    }
                })
                .text_size(px(scale.meta))
                .text_color(tint)
                .number_of_lines(1)
            }))
            .child(caption.map(|caption| {
                text(caption)
                    .text_color(tint)
                    .text_size(px(scale.meta))
                    .number_of_lines(1)
            }));
        let reaction = matches!(
            item,
            Focus::Action(Button::Like | Button::Coin | Button::Favorite)
        );
        focus_chrome(
            row,
            ctx,
            focused,
            move || !reaction && highlighted(),
            tokens::radius::SM,
        )
    }

    fn main_conversation(self, byline: View) -> View {
        let ctx = self.shell.ui_ctx;
        let size = TypeScale::for_distance(ctx.get_untracked().distance).label;
        let selected = move || self.focus.get() == Focus::CommentHeading;
        let title = view()
            .test_id("detail-main-comments")
            .role(AccessibilityRole::Button)
            .label(move || self.comment_title())
            .px(px(6.))
            .h(px(if self.shell.tv { 42. } else { 36. }))
            .flex_row()
            .gap(px(5.))
            .items_center()
            .on_press(move || {
                self.shell.note_touch_input();
                self.focus.set(Focus::CommentHeading);
                self.read_comments.update(|v| *v = !*v);
            })
            .child(
                label(move || self.comment_title(), size, tokens::INK)
                    .font_weight(FontWeight::MEDIUM),
            )
            .child(dynamic(move || {
                icon(
                    if self.read_comments.get() { SMALL } else { BIG },
                    14.,
                    || tokens::META.rgba(),
                )
            }));
        let heading = view()
            .w_full()
            .child(byline)
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(focus_chrome(
                        title,
                        ctx,
                        selected,
                        || false,
                        tokens::radius::SM,
                    ))
                    .child(self.discussion.toolbar_without_count(
                        move || match self.focus.get() {
                            Focus::CommentTool(tool) => Some(tool),
                            _ => None,
                        },
                        move |t| self.comment_tool(t, false),
                    )),
            )
            .child(self.workspace.actions().map(|_| {
                self.discussion.workspace_editor(
                    self.main_comments,
                    move || self.focus.get() == Focus::Editor,
                    move || self.action_login(),
                )
            }));
        self.discussion.workspace_conversation(
            self.main_comments,
            |list| {
                list.header(heading)
                    .element_ref(&self.main_comments)
                    .on_scroll(move |event: &ScrollEvent| {
                        self.main_offset.replace(event.offset.y.0);
                        if !self.shell.keys.get_untracked()
                            && !self.discussion.in_replies()
                            && keyboard_height().0 == 0.
                        {
                            if event.offset.y.0 > 48. {
                                self.read_comments.set(true);
                            } else if event.offset.y.0 <= 0.
                                && !matches!(self.focus.get_untracked(), Focus::CommentHeading)
                            {
                                self.read_comments.set(false);
                            }
                        }
                    })
                    .on_viewable_items_change(move |event: &ViewableItems| {
                        if let Some((first, _)) = event.viewable {
                            self.main_comment_start.replace(first);
                        }
                    })
                    .on_scroll_drag_start(move |_: &Point<Points>| self.shell.note_touch_input())
            },
            move |i| self.focus.get() == Focus::MainComment(i),
            move |i| {
                self.focus.set(Focus::MainComment(i));
                self.discussion.open(i)
            },
            move |i, action| self.focus.get() == Focus::CommentAction(i, action),
            move || self.action_login(),
        )
    }

    pub(super) fn sidebar_recommendations(self) -> View {
        let scale = TypeScale::for_distance(self.shell.policy_untracked().distance);
        view()
            .test_id("detail-sidebar-recommendations")
            .flex_grow(if self.shell.tv { 1.6 } else { 1. })
            .basis(px(0.))
            .min_h_0()
            .bg(tokens::BG)
            .overflow_hidden()
            .border_t(move || px(if self.sidebar_collapsed() { 0. } else { 1. }))
            .border_color(tokens::hairline)
            .child(
                label(
                    "相关推荐",
                    if self.shell.tv { scale.body } else { 16. },
                    tokens::INK,
                )
                .font_weight(FontWeight::MEDIUM)
                .when(self.shell.tv, |v| v.m(px(10.)))
                .when(!self.shell.tv, |v| {
                    v.mt(px(design::GUTTER))
                        .mb(px(design::SMALL_GAP))
                        .line_height(px(24.))
                }),
            )
            .child(self.recommendation_rows(false, true))
    }
}
