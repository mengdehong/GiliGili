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
        self.with_content(panel, focused, press, login, (0, |_| view()), |list| list)
    }

    pub(in crate::features) fn with_content(
        self,
        panel: ElementRef,
        focused: impl Fn(usize) -> bool + Copy + 'static,
        press: impl Fn(usize) + Copy + 'static,
        login: impl Fn() + Copy + 'static,
        (count, prefix): (usize, impl Fn(usize) -> View + Copy + 'static),
        attach: impl FnOnce(List) -> List,
    ) -> View {
        self.phone.panel.replace(panel);
        view()
            .flex_1()
            .min_h_0()
            .child(self.status())
            .child(
                attach(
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
                    }),
                )
                .element_ref(&panel)
                .min_h_0()
                .overflow_hidden()
                .flex_1()
                .estimated_item_size(px(154.)),
            )
            .child(self.continuation(focused))
            .child(self.list_status(focused))
            .child(when(
                move || self.inline(panel).is_none(),
                move || self.composer(None, login),
            ))
            .child(self.reply_editor(panel))
    }

    pub(in crate::features) fn more_at(self, index: usize, press: impl Fn() + 'static) -> bool {
        if self.sharing.is_none() {
            return false;
        }
        let Some(row) = self.rows.with_untracked(|rows| rows.get(index).cloned()) else {
            return false;
        };
        self.comment_menu(&row, None, press);
        true
    }

    fn comment_menu(self, row: &Comment, root: Option<NonZeroU64>, press: impl Fn() + 'static) {
        let photos = if row.folded {
            vec![]
        } else {
            prose::pictures(row)
        };
        let open: CommentAction = (
            if root.is_none()
                && (row.reply_count > 0
                    || self.my_reply(row.id).is_some()
                    || self
                        .anchor
                        .get()
                        .is_some_and(|a| a.root == Some(row.id) && a.id != row.id))
            {
                "查看回复"
            } else {
                "查看全文"
            },
            Rc::new(press),
        );
        self.links.content_menu(
            &[],
            row.author.id.map(|uid| (uid, row.author.name.as_str())),
            &photos,
            Some(open),
            self.copy_actions(row, root),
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
        let scale = tokens::TypeScale::for_distance(ctx.get_untracked().distance);
        let body = scale.body.max(15.);
        let vote = row.vote;
        let author = row.author.name.clone();
        let posted = relative(
            row.posted_at,
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs(),
        );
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
        let line_height = body * 1.45;
        let expanded = signal(false);
        let text = ui_nsh_widgets::rich_text::expandable(
            self.comment_body(row, body),
            id.to_string(),
            lines,
            line_height,
            expanded,
            folded,
            move || {
                if folded {
                    press()
                } else {
                    expanded.update(|v| *v = !*v)
                }
            },
        );
        let mut card = self.item(row, id, child, pinned, text);
        card.meta = posted;
        card.quote = panel.and_then(|p| p.quote(row));
        let my_reply = root.is_none() && self.my_reply(id).is_some();
        let preview = root.is_none()
            && (my_reply
                || row.reply_count > 0
                || (pinned && self.anchor.get().is_some_and(|a| a.id != id)));
        if preview {
            let title = if my_reply {
                "定位我的回复".into()
            } else if row.reply_count == 0 {
                "定位指定回复".into()
            } else if row.previews.is_empty() {
                format!("查看 {} 条回复", number(row.reply_count))
            } else {
                format!("共 {} 条回复", number(row.reply_count))
            };
            card = card.replies(
                title,
                row.previews
                    .iter()
                    .take(2)
                    .map(|r| {
                        self.links
                            .reply_preview(&r.author, &r.message, &r.emotes, 13.)
                            .line_height(px(18.5))
                    })
                    .collect(),
            );
        }
        if writable {
            card = card
                .action(
                    CardAction::Like,
                    if row.likes > 0 {
                        number(row.likes)
                    } else {
                        String::new()
                    },
                    vote == Vote::Like,
                )
                .action(CardAction::Dislike, "", vote == Vote::Dislike)
                .action(CardAction::Reply, "", false)
                .action(CardAction::More, "", false);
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
                CardAction::Reply => self.reply(root, id, author.clone(), login),
                CardAction::More => {
                    self.shell.note_touch_input();
                    if let Some(panel) = panel {
                        if let Some(row) = panel.menu_row(id) {
                            self.comment_menu(&row, root, press);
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
                        self.comment_menu(&row, root, press);
                    }
                }
                _ => press(),
            },
        )
        .border_b_1()
        .border_color(tokens::hairline)
    }
}
