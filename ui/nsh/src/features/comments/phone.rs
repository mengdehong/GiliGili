mod composer;
#[cfg(test)]
pub(super) mod tests;
pub(super) use composer::Controls;

use super::replies::{Action, Panel};
use super::*;
use app_core::comments::Vote;
use mobile_client::replies::Edit;
use std::time::{SystemTime, UNIX_EPOCH};

fn relative(posted: u64, now: u64) -> String {
    if posted == 0 {
        return String::new();
    }
    match now.saturating_sub(posted) {
        0..60 => "刚刚".into(),
        n @ 60..3600 => format!("{}分钟前", n / 60),
        n @ 3600..86400 => format!("{}小时前", n / 3600),
        n @ 86400..604800 => format!("{}天前", n / 86400),
        _ => prose::posted(posted),
    }
}

impl Discussion {
    pub(in crate::features) fn phone_replies(
        self,
        list: ElementRef,
        login: impl Fn() + Copy + 'static,
    ) -> impl IntoElement {
        self.layer(list, true, login)
    }

    pub(in crate::features) fn phone_view(
        self,
        panel: ElementRef,
        focused: impl Fn(usize) -> bool + Copy + 'static,
        press: impl Fn(usize) + Copy + 'static,
        login: impl Fn() + Copy + 'static,
    ) -> View {
        self.phone_view_with(panel, focused, press, login, move |list| {
            self.wrap_pull_refresh(list)
        })
    }

    pub(in crate::features) fn phone_view_with(
        self,
        panel: ElementRef,
        focused: impl Fn(usize) -> bool + Copy + 'static,
        press: impl Fn(usize) + Copy + 'static,
        login: impl Fn() + Copy + 'static,
        wrap: impl FnOnce(List) -> View,
    ) -> View {
        self.with_content(panel, focused, press, login, (0, |_| view()), wrap)
    }

    pub(in crate::features) fn with_content(
        self,
        panel: ElementRef,
        focused: impl Fn(usize) -> bool + Copy + 'static,
        press: impl Fn(usize) + Copy + 'static,
        login: impl Fn() + Copy + 'static,
        (count, prefix): (usize, impl Fn(usize) -> View + Copy + 'static),
        wrap: impl FnOnce(List) -> View,
    ) -> View {
        self.phone.panel.replace(panel);
        view()
            .flex_1()
            .min_h_0()
            .child(self.status())
            .child(wrap(
                self.prefixed_list(panel, count, prefix, move |row, index, pinned| {
                    self.flat_row(
                        &row,
                        None,
                        pinned,
                        move || {
                            !self.in_replies()
                                && !self.links.visible()
                                && kit::focus::shows_focus(self.shell.policy(), focused(index))
                        },
                        move || press(index),
                        login,
                    )
                    .test_id(&format!("comment-{index}"))
                })
                .element_ref(&panel)
                .min_h_0()
                .overflow_hidden()
                .flex_1()
                .estimated_item_size(px(154.)),
            ))
            .child(self.continuation(focused))
            .child(self.list_status(focused))
            .child(when(
                move || self.inline(panel).is_none(),
                move || self.composer(None, login),
            ))
            .child(self.reply_editor(panel))
            .child(self.modal_layer(login))
    }

    pub(in crate::features) fn more_at(self, index: usize, press: impl Fn() + 'static) -> bool {
        if self.sharing.is_none() && !self.topic.is_some_and(Topic::phone_interactions) {
            return false;
        }
        let Some(row) = self.rows.with_untracked(|rows| rows.get(index).cloned()) else {
            return false;
        };
        self.comment_menu(&row, None, press, || {});
        true
    }

    pub(in crate::features::comments) fn comment_menu(
        self,
        row: &Comment,
        root: Option<NonZeroU64>,
        press: impl Fn() + 'static,
        login: impl Fn() + Copy + 'static,
    ) {
        let photos = if row.folded {
            vec![]
        } else {
            prose::pictures(row)
        };
        let open: CommentAction = (
            if root.is_none() && self.has_thread(row) {
                Choice::new("查看回复", "", false).icon(icons::COMMENT)
            } else {
                Choice::new("查看全文", "", false).icon(icons::KEYWORD)
            },
            Rc::new(press),
        );
        let prose = if row.folded {
            prose::Prose::default()
        } else {
            prose::Prose::comment(
                row,
                self.topic.is_some_and(Topic::supports_timestamps),
                self.links.follow,
            )
        };
        let mut extra = self.copy_actions(row, root);
        extra.extend(self.management_actions(row, root, login));
        self.links.content_menu(
            &prose.choices,
            row.author.id.map(|uid| (uid, row.author.name.as_str())),
            &photos,
            Some(open),
            extra,
        );
    }

    pub(super) fn flat_row(
        self,
        row: &Comment,
        panel: Option<Panel>,
        pinned: bool,
        focused: impl Fn() -> bool + Copy + 'static,
        press: impl Fn() + Copy + 'static,
        login: impl Fn() + Copy + 'static,
    ) -> View {
        let id = row.id;
        let root = panel.map(|p| p.root_id);
        let child = root.is_some_and(|root| root != id);
        let writable = panel.is_none_or(Panel::writable);
        let ctx = self.shell.ui_ctx;
        let desktop = ctx.get_untracked().is_tablet();
        let scale = tokens::TypeScale::for_distance(ctx.get_untracked().distance);
        let body = if desktop { 14. } else { scale.body.max(15.) };
        let vote = row.vote;
        let posted = if desktop {
            prose::posted(row.posted_at)
        } else {
            relative(
                row.posted_at,
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_secs(),
            )
        };
        let posted = match row
            .ip_location
            .as_deref()
            .map(str::trim)
            .filter(|ip| !ip.is_empty())
        {
            Some(ip) if posted.is_empty() => ip.to_owned(),
            Some(ip) => format!("{posted} · {ip}"),
            None => posted,
        };
        let lines = if root == Some(id) { 0 } else { self.lines() };
        let folded = row.folded;
        let expanded = signal(self.is_expanded(id));
        let (comment_text, has_large_emote) =
            self.comment_body(row, body, folded && expanded.get_untracked());
        let line_height = ui_nsh_widgets::rich_text::line_height_for(body, has_large_emote);
        let text = if folded {
            let row_for_fold = row.clone();
            let toggle = move || {
                let next = self.toggle_expanded(id);
                expanded.set(next);
            };
            view().min_w_0().child(dynamic(move || {
                let is_open = expanded.get();
                let (rendered, large) = self.comment_body(&row_for_fold, body, is_open);
                let lh = ui_nsh_widgets::rich_text::line_height_for(body, large);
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
        let mut card = self.item(row, id, child, pinned, text);
        card.meta = posted;
        card.quote = panel.and_then(|p| p.quote(row));
        if writable {
            card = Self::actions(card, row, root.is_none());
            card.replying = Some(computed(move || self.phone.replying_to(root.is_some(), id)));
        } else {
            card.meta.push_str(&format!(" · {} 赞", number(row.likes)));
        }
        card.render(
            ctx,
            focused,
            move |kind| {
                panel.is_some_and(|p| {
                    p.action_focused(
                        id,
                        match kind {
                            CardAction::Like => Action::Like,
                            CardAction::Dislike => Action::Dislike,
                            CardAction::Reply => Action::Reply,
                            _ => return false,
                        },
                    )
                })
            },
            move |kind| match kind {
                CardAction::Like | CardAction::Dislike => self.write(
                    Edit::Vote {
                        id,
                        previous: vote,
                        button: if kind == CardAction::Like {
                            Vote::Like
                        } else {
                            Vote::Dislike
                        },
                    },
                    None,
                    login,
                ),
                CardAction::Reply | CardAction::More => {
                    self.shell.note_touch_input();
                    let activate = |row: &Comment| {
                        if kind == CardAction::Reply {
                            self.reply(root, row, login);
                        } else {
                            self.comment_menu(row, root, press, login);
                        }
                    };
                    if let Some(panel) = panel {
                        if let Some(row) = panel.menu_row(id) {
                            activate(&row);
                        }
                    } else if let Some((index, row)) = self.rows.with_untracked(|rows| {
                        rows.iter()
                            .enumerate()
                            .find(|(_, row)| row.id == id)
                            .map(|(i, row)| (i, row.clone()))
                    }) {
                        if let Some(sharing) = self.sharing {
                            sharing.with(|s| (s.focus)(index));
                        }
                        activate(&row);
                    }
                }
                _ => press(),
            },
        )
        .child(if desktop {
            view()
                .absolute()
                .bottom_0()
                .left(px(if child { 50. } else { 58. }))
                .right(px(14.))
                .h(move || px(1. / pixel_ratio().max(1.)))
                .bg(tokens::hairline)
                .pointer_events(PointerEvents::None)
        } else {
            crate::kit::controls::divider()
                .absolute()
                .bottom_0()
                .h(move || px(1. / pixel_ratio().max(1.)))
                .pointer_events(PointerEvents::None)
        })
    }
}
