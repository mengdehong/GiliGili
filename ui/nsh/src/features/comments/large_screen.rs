use super::*;
use app_core::comments::Vote;
use mobile_client::replies::Edit;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::features) enum Interaction {
    Like,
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
                index,
                pinned,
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
            .child(self.status())
            .child(
                attach(self.discussion_list(panel, render))
                    .flex_1()
                    .content_padding(px(tokens::space::SM))
                    .row_gap(px(tokens::space::XS))
                    .estimated_item_size(px(116.)),
            )
            .child(self.continuation(focused))
            .child(self.reply_editor(panel))
            .child(self.list_status(focused))
    }

    fn card(
        self,
        row: Arc<Comment>,
        index: usize,
        pinned: bool,
        focused: impl Fn(usize) -> bool + Copy + 'static,
        press: impl Fn(usize) + Copy + 'static,
        action_focus: impl Fn(usize, Interaction) -> bool + Copy + 'static,
        login: Option<impl Fn() + Copy + 'static>,
    ) -> View {
        let ctx = self.shell.ui_ctx;
        let scale = tokens::TypeScale::for_distance(ctx.get_untracked().distance);
        let body = self
            .comment_body(&row, scale.body)
            .max_w(move || px(ui_model::design::COMMENT_BODY_WIDTH * ctx.get().rail_scale()))
            .line_height(px(scale.body * 1.45))
            .number_of_lines(self.lines());
        let mut card = self.item(&row, index, false, pinned, body);
        card.meta = prose::posted(row.posted_at);
        if let Some(ip) = &row.ip_location {
            card.meta.push_str(&format!(" · {ip}"));
        }
        let title = if self.my_reply(row.id).is_some() {
            Some("定位我的回复".to_owned())
        } else if pinned && self.anchor.get().is_some_and(|a| a.id != row.id) {
            Some("定位指定回复".to_owned())
        } else if row.reply_count > 0 {
            Some(format!("{} 条回复", number(row.reply_count)))
        } else if self.folded(&row) {
            Some("查看全文".to_owned())
        } else {
            None
        };
        if login.is_some() {
            card = card
                .action(CardAction::Like, number(row.likes), row.vote == Vote::Like)
                .action(CardAction::Reply, "回复", false);
        } else {
            card.meta.push_str(&format!(" · {} 赞", number(row.likes)));
        }
        if let Some(title) = title {
            card = card.action(CardAction::Thread, title, false);
        }
        let interaction = |kind| match kind {
            CardAction::Like => Some(Interaction::Like),
            CardAction::Reply => Some(Interaction::Reply),
            _ => None,
        };
        card.render(
            ctx,
            move || !self.in_replies() && focused(index),
            move |kind| interaction(kind).is_some_and(|kind| action_focus(index, kind)),
            move |kind| {
                self.shell.note_touch_input();
                if let Some((kind, login)) = interaction(kind).zip(login) {
                    self.interact(index, kind, login)
                } else {
                    press(index)
                }
            },
        )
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
            Interaction::Like => self.write(
                Edit::Vote {
                    id: row.id,
                    previous: row.vote,
                    button: Vote::Like,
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
                index,
                pinned,
                focused,
                press,
                action_focus,
                writable.then_some(login),
            )
        })
    }
}
