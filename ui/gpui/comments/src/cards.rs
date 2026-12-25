use app_core::comments::{Comment, Sort, Vote};
use async_channel::Sender;
use gpui_kit::{AnyElement, Context, Window};
use nsh_core::prelude::*;
use ui_kit::ui;
use ui_nsh_widgets::{
    comments::{self, Card, Action, Tool},
    rich_text::{self, Run},
    tokens::{ControlStyle, ACCENT, MUTED},
};
use super::{
    CommentsView,
    format::{self, InlineAction},
    inline::Message,
    surface::region,
};

#[derive(PartialEq)]
pub(super) struct Item {
    row: Comment,
    runs: Vec<Run<InlineAction>>,
    links: Vec<(String, InlineAction)>,
    lines: u32,
    expanded: bool,
    focused: bool,
    selected: bool,
    branch: Option<bool>,
    busy: bool,
    votes_disabled: bool,
    badges: Vec<String>,
    meta: String,
    scale: f32,
    rem_size: gpui_kit::Pixels,
    preview: bool,
}

enum Event {
    Action(Action),
    Link(InlineAction),
    Picture(usize),
    Expand,
}

fn render(item: &Item, tx: Sender<Event>, ctx: Memo<ControlStyle>) -> View {
    let row = &item.row;
    let font = ctx.get().typography.body;
    let expanded = signal(item.expanded);
    let folded = row.folded && !item.expanded;
    let link = tx.clone();
    let toggle = tx.clone();
    let body = if folded {
        text("平台已折叠这条评论").text_color(MUTED).text_size(px(font))
    } else {
        rich_text::paragraph(item.runs.clone(), font, true, move |action| {
            let _ = link.try_send(Event::Link(action));
        })
    };
    let body = rich_text::expandable(
        body,
        row.id.to_string(),
        item.lines,
        font * 1.5,
        expanded,
        row.folded,
        move || {
            let _ = toggle.try_send(Event::Expand);
        },
    )
    .max_w(px(720. * item.scale));
    let mut card = Card::new(row.id, row.author.name.clone(), body);
    card.reply = row.root.is_some();
    card.interactive = false;
    card.menu_inset = 30. * item.scale;
    card.avatar = row.author.avatar.clone();
    card.selected = item.selected;
    card.scale = item.scale;
    card.badges = item.badges.clone();
    card.meta = item.meta.clone();
    card.disabled = item.busy;
    card.votes_disabled = item.votes_disabled;
    if !folded {
        card.attachments = item
            .links
            .iter()
            .map(|(name, action)| {
                (
                    name.clone(),
                    match action {
                        InlineAction::Open(url) => url.host_str().unwrap_or_default().to_owned(),
                        _ => String::new(),
                    },
                )
            })
            .collect();
        if !row.pictures.is_empty() {
            let gallery = tx.clone();
            card.media = Some(comments::pictures(
                row.pictures.iter().map(|picture| {
                    let (width, height, _) = ui_nsh_widgets::gallery::thumbnail_layout(
                        row.pictures.len() == 1,
                        Some((picture.width, picture.height)),
                    );
                    (picture.url.clone(), (width * item.scale, height * item.scale))
                }),
                move |index| {
                    let _ = gallery.try_send(Event::Picture(index));
                },
            ));
        }
    }
    card = card
        .action(Action::Like, ui::grouped_count(row.likes), row.vote == Vote::Like)
        .action(Action::Dislike, "", row.vote == Vote::Dislike)
        .action(Action::Reply, "回复", false);
    if let Some(open) = item.branch {
        card = card.action(
            Action::Branch,
            if open {
                "折叠子线程"
            } else {
                "展开子线程"
            },
            open,
        );
    }
    if item.preview && !folded && !row.previews.is_empty() {
        let previews = row
            .previews
            .iter()
            .take(2)
            .map(|reply| {
                let message = Message::new(&reply.message, &reply.emotes, item.rem_size);
                text("")
                    .text_size(px(13. * item.scale))
                    .child(text(format!("{}：", reply.author)).text_color(ACCENT))
                    .child(rich_text::paragraph(message.runs, 13. * item.scale, false, |_| {}))
            })
            .collect();
        card = card.replies(format!("共 {} 条回复", ui::grouped_count(row.reply_count)), previews);
    }
    let focused = item.focused;
    card.render(
        ctx,
        move || focused,
        |_| false,
        move |action| {
            let _ = tx.try_send(Event::Action(action));
        },
    )
}

impl CommentsView {
    pub(super) fn card_surface(
        &self,
        row: &Comment,
        branch: bool,
        window: &Window,
        cx: &Context<Self>,
    ) -> (AnyElement, Vec<(String, InlineAction)>) {
        let id = row.id;
        let expanded = self.expanded.contains(&id);
        let folded = row.folded && !expanded;
        let body = format::comment_body(
            &row.message,
            &row.emotes,
            &row.mentions,
            &row.links,
            self.seek_timestamp.is_some(),
        );
        let message = Message::from_fragments(body.fragments, window.rem_size());
        let mut seen = std::collections::HashSet::new();
        let actions = if folded {
            Vec::new()
        } else {
            message
                .actions()
                .filter(|(_, a)| seen.insert(*a))
                .map(|(s, a)| (s.to_owned(), a.clone()))
                .chain(body.additional_links.clone())
                .collect()
        };
        let mut badges = vec![];
        if row.author.id.is_some() && row.author.id == self.content().and_then(|c| c.owner) {
            badges.push("UP".into());
        }
        if self.prefs.show_level
            && let Some(level) = row.author.level
        {
            badges.push(format!("LV{level}"));
        }
        if self.prefs.show_vip && row.author.vip {
            badges.push("大会员".into());
        }
        if self.prefs.show_author_liked && row.author_liked {
            badges.push("UP 主点赞".into());
        }
        if row.pin.is_some() {
            badges.push("置顶".into());
        }
        if row.commercial {
            badges.push("推广".into());
        }
        let mut meta = format::timestamp_label(row.posted_at);
        if self.prefs.show_ip_location
            && let Some(ip) = &row.ip_location
        {
            meta.push_str(&format!(" · {ip}"));
        }
        let item = Item {
            row: row.clone(),
            runs: message.runs,
            links: body.additional_links,
            lines: u32::from(self.prefs.fold_lines),
            expanded,
            focused: self.keyboard_row_focused(id, window),
            selected: self.selected == Some(id),
            branch: self
                .inline_thread()
                .filter(|_| branch)
                .map(|t| t.open_branches.contains(&id)),
            busy: self.work.is_some(),
            votes_disabled: self.request.is_some() || self.thread_request.is_some(),
            badges,
            meta,
            scale: ui::scale(window),
            rem_size: window.rem_size(),
            preview: self.can_open_replies(row) && self.inline_thread().is_none_or(|t| t.root != id),
        };
        let owner = cx.weak_entity();
        let subject = self.subject();
        let links = item.links.clone();
        let row = row.clone();
        let surface = region(
            ("comment", id.get()),
            self.palette,
            item,
            render,
            move |event, target, window, cx| {
                let _ = owner.update(cx, |view, cx| {
                    if view.subject() != subject {
                        return;
                    }
                    let open = |action: &InlineAction, window: &mut Window, cx: &mut Context<Self>| {
                        super::inline::activate(
                            action,
                            view.seek_timestamp.as_ref(),
                            Some(target),
                            window,
                            cx,
                        )
                    };
                    match event {
                        Event::Action(Action::Author) => {
                            if let Some(uid) = row.author.id {
                                open(&InlineAction::Mention(uid), window, cx)
                            }
                        }
                        Event::Action(Action::Like | Action::Dislike)
                            if view.work.is_none()
                                && view.request.is_none()
                                && view.thread_request.is_none() =>
                        {
                            let next = if matches!(event, Event::Action(Action::Like)) {
                                Vote::Like
                            } else {
                                Vote::Dislike
                            };
                            view.vote(id, row.vote, next, window, cx);
                        }
                        Event::Action(Action::Reply) if view.work.is_none() => {
                            view.reply_to(&row, window, cx)
                        }
                        Event::Action(Action::Branch) => view.toggle_reply_branch(id, cx),
                        Event::Action(Action::Thread) => view.open_thread_from_list(id, window, cx),
                        Event::Action(Action::Attachment(i)) => {
                            if let Some((_, action)) = links.get(i) {
                                open(action, window, cx)
                            }
                        }
                        Event::Action(_) => {}
                        Event::Link(action) => open(&action, window, cx),
                        Event::Picture(index) => {
                            super::pictures::open(row.pictures.clone().into(), index, window, cx)
                        }
                        Event::Expand => {
                            if !view.expanded.remove(&id) {
                                view.expanded.insert(id);
                            }
                            cx.notify();
                        }
                    }
                });
            },
        );
        (surface, actions)
    }

    pub(super) fn toolbar(&self, in_sidebar: bool, cx: &Context<Self>) -> AnyElement {
        let owner = cx.weak_entity();
        let selected = if self.sent.active() {
            Tool::Mine
        } else if self.sort == Sort::New {
            Tool::Latest
        } else {
            Tool::Hot
        };
        let busy = self.work.is_some();
        let count = self
            .total_count()
            .filter(|_| in_sidebar)
            .map(ui::grouped_count)
            .unwrap_or_default();
        region(
            "comment-controls",
            self.palette,
            (selected, self.sent.available(), busy, count),
            |(selected, mine, busy, count), send, style| {
                let (selected, mine, busy) = (*selected, *mine, *busy);
                let send = stored(send);
                comments::toolbar(
                    style,
                    move || selected,
                    move || mine,
                    count.clone(),
                    || None,
                    move || busy,
                    move |tool| {
                        let _ = send.with(|tx| tx.try_send(tool));
                    },
                )
            },
            move |tool, _, window, cx| {
                let _ = owner.update(cx, |view, cx| {
                    if view.work.is_none() {
                        match tool {
                            Tool::Mine => view.select_sent(window, cx),
                            Tool::Hot => view.sort_page(Sort::Hot, cx),
                            Tool::Latest => view.sort_page(Sort::New, cx),
                            Tool::Refresh => view.refresh(cx),
                        }
                    }
                });
            },
        )
    }
}
