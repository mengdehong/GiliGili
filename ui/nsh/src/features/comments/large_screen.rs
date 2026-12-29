use super::*;
use app_core::comments::Vote;
use mobile_client::replies::Edit;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::features) enum Interaction {
    Like,
    Dislike,
    Reply,
}

impl Discussion {
    pub(in crate::features) fn workspace_editor(
        self,
        panel: ElementRef,
        focused: impl Fn() -> bool + Copy + 'static,
        login: impl Fn() + Copy + 'static,
    ) -> View {
        self.phone.panel.replace(panel);
        kit::focus::focus_ring_only(
            view().child(when(
                move || self.inline(panel).is_none(),
                move || self.composer(None, login),
            )),
            self.shell.ui_ctx,
            focused,
            tokens::radius::SM,
        )
    }

    pub(in crate::features) fn workspace_replies(
        self,
        list: ElementRef,
        writable: bool,
        login: impl Fn() + Copy + 'static,
    ) -> impl IntoElement {
        self.layer(list, writable, login)
    }

    pub(in crate::features) fn view(
        self,
        panel: ElementRef,
        attach: impl FnOnce(List) -> List,
        focused: impl Fn(usize) -> bool + Copy + 'static,
        press: impl Fn(usize) + Copy + 'static,
    ) -> View {
        self.conversation(panel, attach, focused, move |row, index, pinned| {
            self.card(
                row,
                (index, pinned),
                focused,
                press,
                |_, _| false,
                None::<fn()>,
            )
        })
    }

    fn conversation(
        self,
        panel: ElementRef,
        attach: impl FnOnce(List) -> List,
        focused: impl Fn(usize) -> bool + Copy + 'static,
        render: impl Fn(Arc<Comment>, usize, bool) -> View + Copy + 'static,
    ) -> View {
        view()
            .flex_1()
            .min_h_0()
            .child(self.status())
            .child(
                self.wrap_pull_refresh(
                    attach(self.discussion_list(panel, render))
                        .flex_1()
                        .content_padding(px(tokens::space::SM))
                        .row_gap(px(tokens::space::XS))
                        .estimated_item_size(px(116.)),
                ),
            )
            .child(self.continuation(focused))
            .child(self.reply_editor(panel))
            .child(self.list_status(focused))
    }

    fn card(
        self,
        row: Arc<Comment>,
        (index, pinned): (usize, bool),
        focused: impl Fn(usize) -> bool + Copy + 'static,
        press: impl Fn(usize) + Copy + 'static,
        action_focus: impl Fn(usize, Interaction) -> bool + Copy + 'static,
        login: Option<impl Fn() + Copy + 'static>,
    ) -> View {
        let ctx = self.shell.ui_ctx;
        let scale = tokens::TypeScale::for_distance(ctx.get_untracked().distance);
        let id = row.id;
        let (comment_text, has_large_emote) = self.comment_body(&row, scale.body, false);
        let line_height = ui_nsh_widgets::rich_text::line_height_for(scale.body, has_large_emote);
        let body = if self.shell.tv {
            comment_text
                .max_w(move || px(ui_model::design::COMMENT_BODY_WIDTH * ctx.get().rail_scale()))
                .line_height(px(line_height))
                .number_of_lines(0)
                .into_element()
        } else {
            let expanded = signal(self.is_expanded(id));
            let lines = self.lines();
            let folded = row.folded;
            let content = if folded {
                let row_for_fold = row.clone();
                let font = scale.body;
                let toggle = move || {
                    let next = self.toggle_expanded(id);
                    expanded.set(next);
                };
                view().min_w_0().child(dynamic(move || {
                    let is_open = expanded.get();
                    let (rendered, large) = self.comment_body(&row_for_fold, font, is_open);
                    let lh = ui_nsh_widgets::rich_text::line_height_for(font, large);
                    ui_nsh_widgets::rich_text::expandable(
                        rendered,
                        id.to_string(),
                        lines,
                        lh,
                        expanded,
                        true,
                        toggle,
                    )
                }))
            } else {
                ui_nsh_widgets::rich_text::expandable(
                    comment_text,
                    id.to_string(),
                    lines,
                    line_height,
                    expanded,
                    false,
                    move || {
                        let next = self.toggle_expanded(id);
                        expanded.set(next);
                    },
                )
            };
            content
                .max_w(move || px(ui_model::design::COMMENT_BODY_WIDTH * ctx.get().rail_scale()))
                .into_element()
        };
        let mut card = self.item(&row, index, false, pinned, body);
        card.meta = prose::posted(row.posted_at);
        if let Some(ip) = &row.ip_location {
            card.meta.push_str(&format!(" · {ip}"));
        }
        let desktop = ctx.get_untracked().is_tablet();
        if login.is_some() {
            card = Self::actions(card, &row, true);
        } else {
            card.meta.push_str(&format!(" · {} 赞", number(row.likes)));
            if !self.shell.tv && self.has_thread(&row) {
                let caption = if row.reply_count > 0 {
                    number(row.reply_count)
                } else {
                    String::new()
                };
                card = card.action(CardAction::Thread, caption, false);
            } else if !self.shell.tv && self.folded(&row) {
                card = card.action(CardAction::Open, "查看全文", false);
            }
        }
        let interaction = |kind| match kind {
            CardAction::Like => Some(Interaction::Like),
            CardAction::Dislike => Some(Interaction::Dislike),
            CardAction::Reply | CardAction::Thread => Some(Interaction::Reply),
            _ => None,
        };
        let menu_row = row.clone();
        card.render(
            ctx,
            move || !self.in_replies() && focused(index),
            move |kind| interaction(kind).is_some_and(|kind| action_focus(index, kind)),
            move |kind| {
                self.shell.note_touch_input();
                if kind == CardAction::More
                    && let Some(login) = login
                {
                    if let Some(sharing) = self.sharing {
                        sharing.with(|s| (s.focus)(index));
                    }
                    self.comment_menu(&menu_row, None, move || press(index), login);
                } else if kind == CardAction::Thread {
                    press(index)
                } else if let Some((kind, login)) = interaction(kind).zip(login) {
                    self.interact(index, kind, login)
                } else {
                    press(index)
                }
            },
        )
        .when(desktop, |v| {
            v.child(
                view()
                    .absolute()
                    .bottom_0()
                    .left(px(58.))
                    .right(px(14.))
                    .h(move || px(1. / pixel_ratio().max(1.)))
                    .bg(tokens::hairline)
                    .pointer_events(PointerEvents::None),
            )
        })
        .test_id(&format!("comment-{index}"))
    }

    pub(in crate::features) fn interact(
        self,
        index: usize,
        action: Interaction,
        login: impl Fn() + Copy + 'static,
    ) {
        let Some(row) = self.rows.with_untracked(|rows| rows.get(index).cloned()) else {
            return;
        };
        match action {
            Interaction::Like | Interaction::Dislike => self.write(
                Edit::Vote {
                    id: row.id,
                    previous: row.vote,
                    button: if action == Interaction::Like {
                        Vote::Like
                    } else {
                        Vote::Dislike
                    },
                },
                None,
                login,
            ),
            Interaction::Reply => {
                self.reply(None, row.id, row.author.name.clone(), login);
                self.phone.panel.get().scroll_to_offset(px(0.), false);
            }
        }
    }

    pub(in crate::features) fn workspace_conversation(
        self,
        panel: ElementRef,
        attach: impl FnOnce(List) -> List,
        focused: impl Fn(usize) -> bool + Copy + 'static,
        press: impl Fn(usize) + Copy + 'static,
        action_focus: impl Fn(usize, Interaction) -> bool + Copy + 'static,
        login: impl Fn() + Copy + 'static,
    ) -> View {
        let writable = self.topic.is_some_and(Topic::phone_interactions);
        self.conversation(panel, attach, focused, move |row, index, pinned| {
            self.card(
                row,
                (index, pinned),
                focused,
                press,
                action_focus,
                writable.then_some(login),
            )
        })
        .child(self.modal_layer(login))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::features::comments::phone::tests::{item, video};
    use mobile_client::replies::Change;
    use nsh_core::platform::Os;
    use nsh_engine::EngineConfig;
    use nsh_testing::{Headless, windowed_root};
    use serde_json::json;
    use std::time::Duration;

    #[component]
    fn WorkspaceFixture() -> impl IntoElement {
        with_shell(|shell| {
            let video = video();
            let topic = Topic::phone_video(&video).unwrap();
            let d = Discussion::new(shell, Some(topic), Links::new(shell, true, || {}));
            let panel = element_ref();
            let login_count = signal(0usize);
            let focused_action = signal(None::<Interaction>);
            let read_only = signal(false);
            on_host_event("giligili.testVote", move |value| {
                let next = match value.as_str() {
                    Some("like") => Vote::Like,
                    Some("dislike") => Vote::Dislike,
                    _ => Vote::None,
                };
                d.changed(&Change::Vote {
                    id: NonZeroU64::MIN,
                    next,
                });
            });
            on_host_event("giligili.testFocusAction", move |value| {
                focused_action.set(match value.as_str() {
                    Some("like") => Some(Interaction::Like),
                    Some("dislike") => Some(Interaction::Dislike),
                    Some("reply") => Some(Interaction::Reply),
                    _ => None,
                });
            });
            on_host_event("giligili.testReadOnly", move |value| {
                read_only.set(value.as_bool().unwrap_or(false));
            });
            shell.load(
                Task::new(),
                Priority::Interactive,
                move |app| topic.bind(app, None),
                move |result| {
                    d.bound.set(Some(result.unwrap()));
                    let mut row = item();
                    row.likes = 5;
                    d.rows.set(vec![Arc::new(row)]);
                },
            );
            view()
                .size_full()
                .child(text(move || format!("login:{}", login_count.get())))
                .child(when(read_only, move || {
                    d.view(panel, |list| list, |_| false, |_| {})
                }))
                .child(when(
                    move || !read_only.get(),
                    move || {
                        d.workspace_conversation(
                            panel,
                            |list| list,
                            |_| false,
                            |_| {},
                            move |i, kind| i == 0 && focused_action.get() == Some(kind),
                            move || login_count.update(|n| *n += 1),
                        )
                    },
                ))
        })
    }

    #[test]
    fn tablet_top_level_comment_renders_dislike_action_and_updates_vote_state() -> Result<(), String>
    {
        let private = crate::fixture_root();
        let root = windowed_root::<WorkspaceFixture>().capabilities_json(
            r#"{"host":["giligili.environment","giligili.getEnvironment","giligili.codecs","giligili.testVote","giligili.testFocusAction","giligili.testReadOnly"]}"#,
        );
        let mut cfg = EngineConfig::new(root);
        cfg.environment.os = Os::Android;
        cfg.viewport = Size {
            width: px(820.),
            height: px(660.),
        };
        cfg.support_dir = Some(private.runtime());
        cfg.data_dir = Some(private.state());
        cfg.host
            .send(
                "giligili.environment",
                json!({
                    "tv": false,
                    "smallest_width_dp": 820,
                    "secure_storage": false,
                    "offline_replay": true,
                    "files": private.files(),
                    "cache": private.cache()
                }),
            )
            .map_err(|_| "launch")?;
        cfg.host
            .handle("giligili.codecs", |call| call.resolve(json!(["video/avc"])));
        let mut ui = Headless::start(cfg).map_err(|e| e.to_string())?;
        ui.first_render()?;
        ui.wait_for_within("id:comment-dislike-0", Duration::from_secs(5))?;

        for id in [
            "id:comment-like-0",
            "id:comment-dislike-0",
            "id:comment-reply-0",
            "id:comment-thread-0",
            "id:comment-more-0",
        ] {
            let layout = ui.screen().layout(id)?.ok_or(id)?;
            assert!(!layout.hidden && !layout.clipped, "{id}");
        }
        let like = ui.screen().layout("id:comment-like-0")?.unwrap().bounds;
        let dislike = ui.screen().layout("id:comment-dislike-0")?.unwrap().bounds;
        let reply = ui.screen().layout("id:comment-reply-0")?.unwrap().bounds;
        let thread = ui.screen().layout("id:comment-thread-0")?.unwrap().bounds;
        let more = ui.screen().layout("id:comment-more-0")?.unwrap().bounds;
        assert!(
            more.origin.y.0 < like.origin.y.0 && more.origin.x.0 > reply.origin.x.0,
            "more menu button should sit at top-right of author row: more={more:?}, like={like:?}"
        );
        assert!(
            like.origin.x.0 < dislike.origin.x.0 && dislike.origin.x.0 < reply.origin.x.0,
            "operations row should order Like -> Dislike -> Reply: like={like:?}, dislike={dislike:?}, reply={reply:?}"
        );
        assert!(
            thread.origin.y.0 > like.origin.y.0,
            "view replies button should sit below operations row: thread={thread:?}, like={like:?}"
        );
        assert!(
            !ui.screen()
                .accessibility_state("id:comment-dislike-0")?
                .selected
        );
        assert!(ui.shows("5"));

        ui.press("id:comment-dislike-0")?;
        assert!(ui.shows("login:1"));
        assert!(
            !ui.screen()
                .accessibility_state("id:comment-dislike-0")?
                .selected
        );

        ui.send_host_event("giligili.testVote", json!("like"))?;
        assert!(
            ui.screen()
                .accessibility_state("id:comment-like-0")?
                .selected
        );
        assert!(
            !ui.screen()
                .accessibility_state("id:comment-dislike-0")?
                .selected
        );
        assert!(ui.shows("6"));

        ui.send_host_event("giligili.testVote", json!("dislike"))?;
        assert!(
            !ui.screen()
                .accessibility_state("id:comment-like-0")?
                .selected
        );
        assert!(
            ui.screen()
                .accessibility_state("id:comment-dislike-0")?
                .selected
        );
        assert!(ui.shows("5"));

        ui.send_host_event("giligili.testVote", json!("none"))?;
        assert!(
            !ui.screen()
                .accessibility_state("id:comment-dislike-0")?
                .selected
        );

        ui.send_host_event("giligili.testFocusAction", json!("dislike"))?;
        ui.send_host_event("giligili.testReadOnly", json!(true))?;
        assert!(ui.screen().id("id:comment-dislike-0").is_err());
        assert!(ui.screen().id("id:comment-like-0").is_err());
        Ok(())
    }

    #[component]
    fn PullRefreshLargeScreenFixture() -> impl IntoElement {
        with_shell(|shell| {
            let video = video();
            let topic = Topic::phone_video(&video).unwrap();
            let d = Discussion::new(shell, Some(topic), Links::new(shell, true, || {}));
            let panel = element_ref();
            let mut row = item();
            row.id = NonZeroU64::new(51).unwrap();
            row.message = "平板初始评论".into();
            row.previews.clear();

            shell.load(
                Task::new(),
                Priority::Interactive,
                move |app| topic.bind(app, None),
                move |result| {
                    d.bound.set(Some(result.unwrap()));
                    d.rows.set(vec![Arc::new(row.clone())]);
                    d.load.set(DiscussionLoad::Ready(TailState::Exhausted));
                },
            );

            on_host_event("giligili.cancelRequest", move |_| {
                d.request.cancel();
            });
            on_host_event("giligili.finishRefreshOk", move |_| {
                d.request.cancel();
                let bound = d.bound.get_untracked().unwrap();
                let mut fresh = item();
                fresh.id = NonZeroU64::new(52).unwrap();
                fresh.message = "平板刷新评论".into();
                fresh.previews.clear();
                let epoch = d.epoch.current();
                d.finish_load(
                    LoadMode::Refresh,
                    epoch,
                    Ok((
                        bound,
                        mobile_client::replies::DiscussionPage {
                            items: vec![fresh],
                            next: None,
                            total: Some(1),
                            located: None,
                            sent: Vec::new(),
                            unavailable: false,
                        },
                    )),
                );
            });

            view()
                .size_full()
                .child(text(move || format!("refreshing:{}", d.is_refreshing())))
                .child(if shell.tv {
                    d.view(panel, |list| list, |_| false, |_| {})
                } else {
                    d.workspace_conversation(
                        panel,
                        |list| list,
                        |_| false,
                        |_| {},
                        |_, _| false,
                        || {},
                    )
                })
        })
    }

    #[test]
    fn tablet_pull_to_refresh_works_and_tv_disables_pull_refresh() -> Result<(), String> {
        let storage = crate::fixture_root();
        let start = |tv: bool, width: f32| -> Result<(tempfile::TempDir, Headless), String> {
            let private = tempfile::tempdir().map_err(|e| e.to_string())?;
            let dir = private.path();
            let root = windowed_root::<PullRefreshLargeScreenFixture>().capabilities_json(
                r#"{"host":["giligili.environment","giligili.getEnvironment","giligili.codecs","giligili.cancelRequest","giligili.finishRefreshOk"]}"#,
            );
            let mut cfg = EngineConfig::new(root);
            cfg.environment.os = Os::Android;
            cfg.viewport = Size {
                width: px(width),
                height: px(660.),
            };
            cfg.support_dir = Some(dir.join("runtime"));
            cfg.data_dir = Some(dir.join("state"));
            cfg.host
                .send(
                    "giligili.environment",
                    json!({
                        "tv": tv,
                        "smallest_width_dp": width as u16,
                        "secure_storage": false,
                        "offline_replay": true,
                        "files": storage.files(),
                        "cache": storage.cache()
                    }),
                )
                .map_err(|_| "launch")?;
            cfg.host
                .handle("giligili.codecs", |call| call.resolve(json!(["video/avc"])));
            let mut ui = Headless::start(cfg).map_err(|e| e.to_string())?;
            ui.first_render()?;
            ui.wait_for_within("id:comment-0", Duration::from_secs(5))?;
            Ok((private, ui))
        };

        {
            let (_tablet_dir, mut tablet) = start(false, 820.)?;
            assert!(tablet.screen().id("id:pull-refresh-indicator").is_ok());
            assert!(tablet.shows("refreshing:false"));
            tablet.drag(
                "id:comment-0",
                point(px(0.), px(160.)),
                nsh_testing::DragOptions::default(),
            )?;
            tablet.send_host_event("giligili.cancelRequest", json!(true))?;
            assert!(tablet.shows("refreshing:true"));
            assert!(tablet.shows("平板初始评论"));
            tablet.send_host_event("giligili.finishRefreshOk", json!(true))?;
            assert!(tablet.shows("refreshing:false"));
            assert!(tablet.shows("平板刷新评论"));
        }

        let (_tv_dir, mut tv) = start(true, 1280.)?;
        assert!(tv.screen().id("id:pull-refresh-indicator").is_err());
        tv.drag(
            "id:comment-0",
            point(px(0.), px(160.)),
            nsh_testing::DragOptions::default(),
        )?;
        assert!(tv.shows("refreshing:false"));
        Ok(())
    }
}
