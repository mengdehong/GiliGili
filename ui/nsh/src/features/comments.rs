//! One paged conversation for videos and articles. The caller owns keyboard
//! focus in the page, and the reply panel owns focus within a thread.

mod large_screen;
mod phone;
mod replies;
mod toolbar;
pub(super) use large_screen::Interaction;
pub(super) use toolbar::Tool;

use super::rich::{CommentAction, Links};
use crate::kit::paging::{EpochGate, TailState};
use crate::{picker::Choice, theme::icons};
use app_core::{
    accounts::Identity,
    comments::{Comment, Sort, Vote},
    history::SentComments,
    links::CommentAnchor,
};
use nsh_client::{
    replies::{Cursor, Topic},
    rich as prose,
};
use std::{
    collections::HashSet,
    num::{NonZeroU32, NonZeroU64},
    rc::Rc,
    sync::Arc,
};

use super::*;

fn badges(row: &Comment) -> String {
    let mut parts = Vec::new();
    if row.author.vip {
        parts.push("大会员".to_owned())
    }
    if let Some(ip) = row.ip_location.as_deref().filter(|s| !s.trim().is_empty()) {
        parts.push(ip.to_owned())
    }
    parts.join(" · ")
}

fn comment_label(row: &Comment) -> &str {
    if row.folded {
        "评论已折叠"
    } else {
        &row.message
    }
}

impl Links {
    fn reply_preview(
        self,
        author: &str,
        message: &str,
        emotes: &std::collections::BTreeMap<String, app_core::comments::Emote>,
        font: f32,
    ) -> Text {
        self.reply_preview_row(author, false, message, emotes, font)
    }

    fn reply_preview_row(
        self,
        author: &str,
        owner: bool,
        message: &str,
        emotes: &std::collections::BTreeMap<String, app_core::comments::Emote>,
        font: f32,
    ) -> Text {
        let (target, message) = message
            .strip_prefix("回复 @")
            .or_else(|| message.strip_prefix("回复@"))
            .and_then(|rest| rest.split_once(['：', ':']))
            .filter(|(name, _)| !name.is_empty() && name.chars().count() <= 32)
            .map_or_else(
                || (None, message),
                |(name, body)| (Some(name), body.trim_start()),
            );
        let mut body = prose::Prose::preview(message, emotes);
        for run in &mut body.runs {
            if let prose::Run::Emote { large, .. } = run {
                *large = false;
            }
        }
        let mut line = text("").text_size(px(font)).child(
            text(author.to_owned())
                .font_weight(FontWeight::MEDIUM)
                .text_color(tokens::MUTED),
        );
        if owner {
            line = line.child(
                text(" UP ")
                    .text_size(px((font - 1.5).max(10.)))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(ACCENT),
            );
        }
        let colon = match target {
            Some(name) => format!(" 回复 @{name}："),
            None => "：".to_owned(),
        };
        line.child(text(colon).text_color(tokens::MUTED)).child(
            self.prose(&body, font)
                .line_height(px(font * 1.42))
                .text_color(tokens::INK),
        )
    }
}

use ui_nsh_widgets::comments::{Action as CardAction, Card, Status, status as comment_status};

#[derive(Clone, Copy, PartialEq, Eq)]
enum LoadMode {
    Reset,
    Refresh,
    Append,
}

#[derive(Clone)]
enum DiscussionLoad {
    Idle,
    LoadingInitial,
    Refreshing {
        previous: Option<TailState<Cursor>>,
    },
    RefreshFailed {
        message: String,
        previous: Option<TailState<Cursor>>,
    },
    FailedInitial(String),
    Ready(TailState<Cursor>),
}

impl DiscussionLoad {
    fn is_loading(&self) -> bool {
        match self {
            Self::LoadingInitial | Self::Refreshing { .. } => true,
            Self::Ready(tail) => tail.is_loading(),
            Self::Idle | Self::FailedInitial(_) | Self::RefreshFailed { .. } => false,
        }
    }

    fn is_refreshing(&self) -> bool {
        matches!(self, Self::Refreshing { .. })
    }

    fn is_paused(&self) -> bool {
        match self {
            Self::Ready(tail) => tail.is_paused(),
            Self::Idle
            | Self::LoadingInitial
            | Self::Refreshing { .. }
            | Self::RefreshFailed { .. }
            | Self::FailedInitial(_) => false,
        }
    }

    fn error(&self) -> Option<&str> {
        match self {
            Self::FailedInitial(message) | Self::RefreshFailed { message, .. } => {
                Some(message.as_str())
            }
            Self::Ready(tail) => tail.error(),
            Self::Idle | Self::LoadingInitial | Self::Refreshing { .. } => None,
        }
    }

    fn is_failed(&self) -> bool {
        self.error().is_some()
    }

    fn previous_tail(&self) -> Option<TailState<Cursor>> {
        let normalize = |tail: &TailState<Cursor>| match tail {
            TailState::Exhausted => TailState::Exhausted,
            TailState::Paused(cursor) => TailState::Paused(cursor.clone()),
            TailState::Ready(cursor)
            | TailState::LoadingMore(cursor)
            | TailState::LoadMoreFailed { cursor, .. } => TailState::Ready(cursor.clone()),
        };
        match self {
            Self::Ready(tail) => Some(normalize(tail)),
            Self::Refreshing { previous } | Self::RefreshFailed { previous, .. } => {
                previous.as_ref().map(normalize)
            }
            Self::Idle | Self::LoadingInitial | Self::FailedInitial(_) => None,
        }
    }
}

enum ShareTarget {
    Video {
        page: app_core::links::VideoLink,
        part: Option<Signal<NonZeroU32>>,
    },
    Article(nsh_client::article::Source),
}

struct Sharing {
    target: ShareTarget,
    focus: Box<dyn Fn(usize)>,
    message: Signal<Option<&'static str>>,
    feedback: Task,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct SavedScroll {
    id: Option<NonZeroU64>,
    index: usize,
    offset: f32,
}

#[derive(Clone, Copy)]
pub(super) struct Discussion {
    sharing: Option<Stored<Sharing>>,
    shell: Shell,
    topic: Option<Topic>,
    display: Stored<nsh_client::replies::Display>,
    pub sort: Signal<Sort>,
    rows: Signal<Vec<Arc<Comment>>>,
    links: Links,
    pub anchor: Stored<Option<CommentAnchor>>,
    located: Signal<Option<bool>>,
    load: Signal<DiscussionLoad>,
    sent: Signal<SentComments>,
    mine: Signal<bool>,
    unavailable: Signal<bool>,
    request: Task,
    replying: Signal<Option<Arc<Comment>>>,
    expanded: Signal<HashSet<NonZeroU64>>,
    thread: Signal<Option<replies::Panel>>,
    epoch: EpochGate,
    bound: Signal<Option<Topic>>,
    pub(super) total: Signal<Option<u64>>,
    phone: phone::Controls,
    scroll_position: Stored<Option<SavedScroll>>,
    measure_scroll: Task,
}

impl Discussion {
    pub(super) fn new(shell: Shell, topic: Option<Topic>, links: Links) -> Self {
        let this = Self {
            shell,
            sharing: None,
            display: stored(nsh_client::replies::Display {
                prefs: shell
                    .preferences
                    .with_untracked(|prefs| prefs.comments.clone()),
                description: None,
            }),
            topic,
            links,
            anchor: stored(None),
            located: signal(None),
            sort: signal(Sort::Hot),
            rows: signal_with(Vec::new(), SignalEquals::Never),
            load: signal_with(DiscussionLoad::Idle, SignalEquals::Never),
            sent: signal_with(SentComments::default(), SignalEquals::Never),
            mine: signal(false),
            unavailable: signal(false),
            request: Task::new(),
            replying: signal(None),
            expanded: signal_with(HashSet::new(), SignalEquals::Never),
            thread: signal_with(None, SignalEquals::Never),
            epoch: EpochGate::new(shell.identity_epoch.get_untracked()),
            bound: signal_with(None, SignalEquals::Never),
            total: signal(None),
            phone: phone::Controls::new(),
            scroll_position: stored(None),
            measure_scroll: Task::new(),
        };
        if topic.is_some_and(Topic::is_video) {
            effect(move || {
                let epoch = shell.identity_epoch.get();
                if this.epoch.observe(epoch) {
                    let active = this
                        .load
                        .with_untracked(|s| s.is_loading() || s.is_failed())
                        || this.bound.get_untracked().is_some();
                    this.close_replies();
                    this.reset_scroll();
                    this.phone.clear();
                    this.expanded.set(HashSet::new());
                    this.bound.set(None);
                    this.sent.set(SentComments::default());
                    this.mine.set(false);
                    this.total.set(None);
                    if active {
                        this.load(LoadMode::Reset);
                    }
                }
            });
        }
        this
    }

    pub(super) fn has_failed_untracked(self) -> bool {
        self.load.with_untracked(DiscussionLoad::is_failed)
    }

    pub(super) fn with_video(self, video: &app_core::VideoDetail) -> Self {
        self.total
            .set(video.stats.as_ref().and_then(|stats| stats.replies));
        let text = video.description.as_str();
        self.display.with(|d| d.description = Some(Arc::from(text)));
        self
    }

    pub(super) fn with_sharing(
        mut self,
        video: &app_core::VideoDetail,
        part: Signal<NonZeroU32>,
        focus: impl Fn(usize) + 'static,
    ) -> Self {
        if self.shell.caps.clipboard && self.shell.policy_untracked().is_tablet() {
            self.sharing = Some(stored(Sharing {
                target: ShareTarget::Video {
                    page: video.share_link(None, None),
                    part: (video.parts.len() > 1).then_some(part),
                },
                focus: Box::new(focus),
                message: signal(None),
                feedback: Task::new(),
            }));
        }
        self
    }

    pub(super) fn with_article_sharing(
        mut self,
        source: nsh_client::article::Source,
        focus: impl Fn(usize) + 'static,
    ) -> Self {
        if self.shell.caps.clipboard {
            self.sharing = Some(stored(Sharing {
                target: ShareTarget::Article(source),
                focus: Box::new(focus),
                message: signal(None),
                feedback: Task::new(),
            }));
        }
        self
    }

    fn copy_actions(self, row: &Comment, root: Option<NonZeroU64>) -> Vec<CommentAction> {
        let Some(sharing) = self.sharing else {
            return Vec::new();
        };
        sharing.with(|sharing| {
            let message = sharing.message;
            let feedback = sharing.feedback;
            let copy = move |text, success| {
                let result = kit::status::copy_text(text, success);
                feedback.start(async move {
                    message.set(Some(result.await));
                    timer(std::time::Duration::from_secs(2)).await;
                    message.set(None);
                });
            };
            let mut actions: Vec<CommentAction> = Vec::new();
            if !row.folded && !row.message.trim().is_empty() {
                let text = row.message.clone();
                actions.push((
                    Choice::new("复制整条评论", "", false).icon(icons::COPY),
                    Rc::new(move || copy(text.clone(), "评论已复制")),
                ));
            }
            let base = match &sharing.target {
                ShareTarget::Video { page, part } => {
                    let mut page = page.clone();
                    page.part = part.map(|part| part.get_untracked());
                    page.to_url()
                }
                ShareTarget::Article(source) => source.url(),
            };
            let anchor = CommentAnchor {
                id: row.id,
                root: root.or(row.root),
            };
            let address = anchor.url(&base).to_string();
            actions.push((
                Choice::new("复制评论链接", "", false).icon(icons::LINK),
                Rc::new(move || copy(address.clone(), "链接已复制")),
            ));
            actions
        })
    }

    pub(super) fn management_actions(
        self,
        row: &Comment,
        root: Option<NonZeroU64>,
        login: impl Fn() + Copy + 'static,
    ) -> Vec<CommentAction> {
        let mut actions: Vec<CommentAction> = Vec::new();
        let writable = self.topic.is_some_and(Topic::phone_interactions);
        let current_uid = self
            .bound
            .get_untracked()
            .and_then(Topic::expected)
            .and_then(|identity| match identity {
                Identity::Saved(uid) => Some(uid),
                Identity::Guest => None,
            });
        let owner = self.topic.and_then(Topic::owner);
        let is_owner = current_uid.is_some() && current_uid == owner;
        let is_author = current_uid.is_some() && current_uid == row.author.id;
        let is_top_level = root.is_none() || root == Some(row.id);
        let id = row.id;

        if writable && is_top_level && is_owner {
            let pinned = row.pin == Some(app_core::comments::Pin::Owner);
            let (label, icon) = if pinned {
                ("取消置顶", icons::MOVE_DOWN)
            } else {
                ("置顶评论", icons::MOVE_UP)
            };
            actions.push((
                Choice::new(label, "", false).icon(icon),
                Rc::new(move || {
                    self.write(
                        nsh_client::replies::Edit::Pin {
                            id,
                            pinned: !pinned,
                        },
                        None,
                        login,
                    )
                }),
            ));
        }

        if writable && is_author {
            let anchor = CommentAnchor {
                id,
                root: root.or(row.root),
            };
            actions.push((
                Choice::new("检查可见性", "", false).icon(icons::EYE),
                Rc::new(move || self.check_visibility_manual(anchor)),
            ));
        }

        if writable && (is_author || is_owner) {
            let delete_root = root.filter(|&r| r != id);
            let message = row.message.clone();
            actions.push((
                Choice::new("删除评论", "", false).icon(icons::ERASE),
                Rc::new(move || self.open_delete_modal(id, delete_root, &message, login)),
            ));
        }

        if writable && !is_author {
            let author_name = row.author.name.clone();
            actions.push((
                Choice::new("举报评论", "", false).icon(icons::FLAG),
                Rc::new(move || self.open_report_modal(id, author_name.clone(), login)),
            ));
        }

        if !self.shell.tv
            && let Some(uid) = row.author.id
            && !is_author
        {
            let author_name = row.author.name.clone();
            actions.push((
                Choice::new("屏蔽该作者", "", false).icon(icons::BLOCK),
                Rc::new(move || self.block_author(uid, author_name.clone())),
            ));
        }

        actions
    }

    pub(super) fn block_author(self, uid: NonZeroU64, name: String) {
        let client = self.shell.client.get();
        let epoch = self.epoch.current();
        let saved_name = name.clone();
        Owner::detached().run(|| {
            spawn(async move {
                let result = client
                    .write(move |app| nsh_client::creator::hide(app, uid, &saved_name))
                    .await;
                if self.shell.identity_epoch.get_untracked() != epoch {
                    return;
                }
                match result {
                    Ok(()) => {
                        self.rows
                            .update(|rows| rows.retain(|row| row.author.id != Some(uid)));
                        let close_root = self.replying.with_untracked(|root| {
                            root.as_ref().is_some_and(|row| row.author.id == Some(uid))
                        });
                        if close_root {
                            self.close_replies();
                        } else if let Some(panel) = self.thread.get_untracked() {
                            panel.remove_author(uid);
                        }
                        self.phone
                            .message
                            .set(format!("已屏蔽 {name}，其评论将不再显示"));
                    }
                    Err(error) => {
                        log::warn!("block comment author: {}", error.diagnostic());
                        self.phone.message.set(describe(&error));
                    }
                }
            });
        });
    }

    pub(super) fn has_modal(self) -> bool {
        self.phone.modal.with(Option::is_some)
    }

    fn item(
        self,
        row: &Comment,
        key: impl ToString,
        child: bool,
        pinned: bool,
        body: impl IntoElement,
    ) -> Card {
        let mut card = Card::new(key, &row.author.name, body);
        card.accessible_label = Some(format!("{}，{}", row.author.name, comment_label(row)));
        card.reply = child;
        card.avatar = row
            .author
            .avatar
            .as_deref()
            .and_then(|url| prose::thumbnail(url, 96));
        let owner = self.topic.and_then(Topic::owner);
        card.author_liked = row.author_liked;
        card.level = row.author.level.and_then(crate::kit::user_level);
        if !self.shell.tv {
            card.medal = row
                .author
                .medal
                .as_ref()
                .map(|medal| (medal.name.clone(), medal.level));
        }
        card.badges = [
            (row.author.id.is_some() && row.author.id == owner).then_some("UP"),
            pinned.then_some(if child {
                "指定回复"
            } else {
                "指定评论"
            }),
            row.pin.is_some().then_some("置顶"),
            row.commercial.then_some("推广"),
        ]
        .into_iter()
        .flatten()
        .map(str::to_owned)
        .collect();
        if row.author.vip {
            card.badges.push("大会员".to_owned());
        }
        if !self.shell.tv && !row.folded && !row.pictures.is_empty() {
            card.media = Some(self.links.gallery_grid(&prose::pictures(row), 84.));
        }
        if !child && !self.shell.tv && !row.folded {
            let count = if row.reply_count > 0 {
                number(row.reply_count)
            } else {
                String::new()
            };
            let author_replied = ui_model::comments::has_owner_reply(row, owner);
            if row.reply_count > 0 || author_replied {
                card.thread_label = Some(ui_model::comments::reply_thread_label(
                    &count,
                    author_replied,
                    false,
                ));
            }
            if !row.previews.is_empty() {
                let preview_font = if self.shell.policy_untracked().is_tablet() {
                    12.5
                } else {
                    13.
                };
                card.previews = Some(view().w_full().gap(px(4.)).children(
                    row.previews.iter().take(2).map(|preview| {
                        let is_owner = owner.is_some() && preview.author_id == owner;
                        self.links
                            .reply_preview_row(
                                &preview.author,
                                is_owner,
                                &preview.message,
                                &preview.emotes,
                                preview_font,
                            )
                            .number_of_lines(2)
                    }),
                ));
            }
        }
        card
    }

    fn has_thread(self, row: &Comment) -> bool {
        row.reply_count > 0 || self.reply_target(row.id).is_some()
    }

    fn actions(self, card: Card, row: &Comment, top_level: bool) -> Card {
        let count = |value| {
            if value > 0 {
                number(value)
            } else {
                String::new()
            }
        };
        let mut card = card
            .action(CardAction::Like, count(row.likes), row.vote == Vote::Like)
            .action(CardAction::Dislike, "", row.vote == Vote::Dislike)
            .action(CardAction::Reply, "", false);
        if top_level && self.has_thread(row) {
            card = card.action(CardAction::Thread, count(row.reply_count), false);
        }
        card.action(CardAction::More, "", false)
    }

    fn comment_body(self, row: &Comment, font: f32, show_folded: bool) -> (Text, bool) {
        if row.folded && !show_folded {
            return (label(comment_label(row).to_owned(), font, MUTED), false);
        }
        let body = prose::Prose::comment(
            row,
            self.topic.is_some_and(Topic::supports_timestamps),
            self.links.follow,
        );
        let has_large_emote = body.has_large_emote();
        (self.links.prose(&body, font), has_large_emote)
    }

    pub(super) fn is_expanded(self, id: NonZeroU64) -> bool {
        self.expanded.with_untracked(|set| set.contains(&id))
    }

    pub(super) fn toggle_expanded(self, id: NonZeroU64) -> bool {
        let mut next = false;
        self.expanded.update(|set| {
            if !set.remove(&id) {
                set.insert(id);
                next = true;
            }
        });
        next
    }
    fn list_status(self, focused: impl Fn(usize) -> bool + Copy + 'static) -> impl IntoElement {
        dynamic(move || {
            let state = self.load.with(|load| match load {
                DiscussionLoad::LoadingInitial
                | DiscussionLoad::Ready(TailState::LoadingMore(_)) => Some(Status::Loading),
                DiscussionLoad::Refreshing { .. } => None,
                DiscussionLoad::FailedInitial(message)
                | DiscussionLoad::RefreshFailed { message, .. }
                | DiscussionLoad::Ready(TailState::LoadMoreFailed { message, .. }) => {
                    Some(Status::Error(if message.is_empty() {
                        "评论暂时不可用".to_owned()
                    } else {
                        message.clone()
                    }))
                }
                DiscussionLoad::Ready(TailState::Paused(_)) => None,
                DiscussionLoad::Idle
                | DiscussionLoad::Ready(TailState::Exhausted | TailState::Ready(_)) => {
                    self.rows.with(Vec::is_empty).then_some(Status::Empty)
                }
            })?;
            Some(comment_status(
                self.shell.ui_ctx,
                state,
                move || focused(0),
                move || self.retry(),
            ))
        })
    }

    fn lines(self) -> u32 {
        self.display.with(|d| u32::from(d.prefs.fold_lines))
    }

    fn folded(self, row: &Comment) -> bool {
        let lines = self.lines() as usize;
        row.folded
            || (lines > 0
                && (row.message.chars().nth(lines * 12).is_some()
                    || row.message.lines().count() > lines))
    }

    fn more(self) {
        if !self.load.with_untracked(DiscussionLoad::is_paused) {
            self.load(LoadMode::Append);
        }
    }

    fn continuation(self, focused: impl Fn(usize) -> bool + Copy + 'static) -> impl IntoElement {
        when(
            move || self.load.with(DiscussionLoad::is_paused),
            move || {
                Notice::Empty.action(
                    self.shell.ui_ctx,
                    "本页没有符合条件的评论",
                    "继续加载",
                    move || focused(self.rows.with_untracked(Vec::len)),
                    move || {
                        self.load(LoadMode::Append);
                    },
                )
            },
        )
    }

    pub(super) fn is_refreshing(self) -> bool {
        self.load.with(DiscussionLoad::is_refreshing)
    }

    pub(super) fn is_refreshing_untracked(self) -> bool {
        self.load.with_untracked(DiscussionLoad::is_refreshing)
    }

    pub(super) fn pull_refresh(self) -> bool {
        if self.phone.busy.get_untracked() {
            return false;
        }
        if self.is_refreshing_untracked() {
            return true;
        }
        self.load(LoadMode::Refresh)
    }

    pub(super) fn reset_scroll(self) {
        self.measure_scroll.cancel();
        self.scroll_position.replace(None);
    }

    fn resolve_saved_scroll(self) -> Option<(usize, f32)> {
        let saved = self.scroll_position.get()?;
        let index = self.rows.with_untracked(|rows| {
            if rows.is_empty() {
                return None;
            }
            saved
                .id
                .and_then(|id| rows.iter().position(|row| row.id == id))
                .or_else(|| Some(saved.index.min(rows.len() - 1)))
        })?;
        let offset = saved.offset.max(0.);
        (index > 0 || offset > 0.5).then_some((index, offset))
    }

    pub(in crate::features) fn remember_scroll(self, panel: ElementRef, list: List) -> List {
        let restore = self.resolve_saved_scroll();
        let restoring = stored(restore.is_some());
        let restore_task = Task::new();
        let applied = stored(false);
        let list = match restore {
            Some((index, _)) if index > 0 => list.initial_scroll_index(index),
            Some((_, offset)) if offset > 0.5 => list.content_offset(point(px(0.), px(offset))),
            _ => list,
        };
        let list = list.on_layout(move |_: &Bounds<Points>| {
            if applied.replace(true) || !restoring.get() {
                return;
            }
            if let Some((index, offset)) = restore
                && offset > 0.5
            {
                panel.scroll_to_index(index as u32, Percentage(0.), px(-offset), false);
            }
            restore_task.start(async move {
                let _ = panel.measure_scroll_position().await;
                restoring.replace(false);
            });
        });
        let record = move || {
            if restoring.get() || self.in_replies() {
                return;
            }
            self.measure_scroll.start(async move {
                let Some(pos) = panel.measure_scroll_position().await else {
                    return;
                };
                if self.in_replies() {
                    return;
                }
                let index = pos.index as usize;
                let offset = pos.offset.0.max(0.);
                let id = self
                    .rows
                    .with_untracked(|rows| rows.get(index).map(|row| row.id));
                if index == 0 && offset <= 0.5 {
                    self.scroll_position.replace(None);
                } else {
                    self.scroll_position
                        .replace(Some(SavedScroll { id, index, offset }));
                }
            });
        };
        list.on_scroll_drag_start(move |_: &Point<Points>| {
            restoring.replace(false);
            restore_task.cancel();
        })
        .on_scroll(move |_: &ScrollEvent| record())
        .on_scroll_end(move |_: &Point<Points>| record())
    }

    pub(super) fn wrap_pull_refresh(self, list: List) -> View {
        self.wrap_pull(list, || None, || {})
    }

    pub(super) fn wrap_pull(
        self,
        list: List,
        pull_hint: impl Fn() -> Option<&'static str> + Copy + 'static,
        on_pull: impl Fn() + 'static,
    ) -> View {
        let can_pull = !self.shell.tv && self.topic.is_some();
        let pull = animated_value(0.0);
        let dismiss = signal(false);
        let dismiss_task = Task::new();
        let refreshing = move || self.is_refreshing() || dismiss.get();
        view()
            .relative()
            .flex_1()
            .min_h_0()
            .child(list.when(can_pull, |list| {
                list.refreshing(refreshing)
                    .pull_value(&pull)
                    .refresh_indicator(Some(px(ui_nsh_widgets::status::pull_refresh_height())))
                    .on_refresh(move || {
                        if untracked(pull_hint).is_some() {
                            on_pull();
                        }
                        if self.pull_refresh() {
                            return;
                        }
                        dismiss.set(true);
                        dismiss_task.start(async move {
                            next_frame().await;
                            dismiss.set(false);
                        });
                    })
            }))
            .child(can_pull.then(|| {
                when(
                    move || pull_hint().is_some() && !self.is_refreshing(),
                    move || {
                        let h = ui_nsh_widgets::status::pull_refresh_height();
                        view()
                            .absolute()
                            .top_0()
                            .w_full()
                            .h(px(h))
                            .items_center()
                            .justify_center()
                            .pointer_events(PointerEvents::None)
                            .accessibility_elements_hidden(true)
                            .bind_translate_y(&pull.interpolate(&[0., h], &[-h, 0.]))
                            .bind_opacity(&pull.interpolate(&[0., h], &[0., 1.]))
                            .child(label(move || pull_hint().unwrap_or_default(), 13., MUTED))
                    },
                )
                .otherwise(move || ui_nsh_widgets::status::pull_refresh_indicator(pull, refreshing))
            }))
    }

    pub(super) fn row_anchor(self, index: usize) -> Option<CommentAnchor> {
        self.rows.with_untracked(|rows| {
            rows.get(index).map(|row| CommentAnchor {
                id: row.id,
                root: None,
            })
        })
    }

    pub(super) fn current_anchor(self) -> Option<CommentAnchor> {
        self.thread
            .get_untracked()
            .map(|thread| thread.anchor())
            .or_else(|| self.anchor.get())
    }

    pub(super) fn len(self) -> usize {
        self.rows.with_untracked(Vec::len)
            + usize::from(self.load.with_untracked(DiscussionLoad::is_paused))
    }

    pub(super) fn show(self) {
        if self.len() == 0
            && !self
                .load
                .with_untracked(|s| s.is_loading() || s.is_paused())
        {
            self.load(LoadMode::Reset);
        }
    }

    pub(super) fn retry(self) {
        let mode = self.load.with_untracked(|load| match load {
            DiscussionLoad::Ready(TailState::LoadMoreFailed { .. }) => LoadMode::Append,
            DiscussionLoad::RefreshFailed { .. } => LoadMode::Refresh,
            DiscussionLoad::Idle
            | DiscussionLoad::LoadingInitial
            | DiscussionLoad::Refreshing { .. }
            | DiscussionLoad::FailedInitial(_)
            | DiscussionLoad::Ready(
                TailState::Exhausted
                | TailState::Ready(_)
                | TailState::Paused(_)
                | TailState::LoadingMore(_),
            ) => LoadMode::Reset,
        });
        if mode == LoadMode::Append {
            self.load.update(|load| {
                if let DiscussionLoad::Ready(tail) = load
                    && let Some(cursor) = tail.cursor().cloned()
                {
                    *tail = TailState::Ready(cursor);
                }
            });
        }
        self.load(mode);
    }

    pub(super) fn toggle_sort(self, panel: ElementRef) {
        let sort = match self.sort.get_untracked() {
            Sort::Hot => Sort::New,
            Sort::New => Sort::Hot,
        };
        self.activate(Tool::Sort(sort), panel);
    }

    fn observe<'a>(
        index: Signal<SentComments>,
        topic: Topic,
        anchors: Vec<CommentAnchor>,
        rows: impl Iterator<Item = &'a Comment>,
    ) {
        if let Some(Identity::Saved(uid)) = topic.expected()
            && topic.is_video()
        {
            index.update(|sent| {
                for anchor in anchors.into_iter().rev() {
                    sent.record(anchor);
                }
                for row in rows {
                    sent.observe(Some(uid), row);
                }
            });
        }
    }

    fn reply_target(self, id: NonZeroU64) -> Option<NonZeroU64> {
        if self.mine.get_untracked() {
            self.sent.with_untracked(|sent| sent.reply_in(id))
        } else {
            self.anchor
                .get()
                .filter(|a| a.root == Some(id) && a.id != id)
                .map(|a| a.id)
        }
    }

    fn load(self, mode: LoadMode) -> bool {
        let Some(topic) = self.topic else {
            return false;
        };
        if !self
            .epoch
            .matches(self.shell.identity_epoch.get_untracked())
        {
            self.rows.set(vec![]);
            self.load.set(DiscussionLoad::FailedInitial(String::new()));
            return false;
        }
        let append = mode == LoadMode::Append;
        let refresh = mode == LoadMode::Refresh;
        let cursor = if append {
            let mut next = None;
            self.load.update(|load| {
                if let DiscussionLoad::Ready(tail) = load
                    && !tail.is_failed()
                {
                    next = tail.begin_append();
                }
            });
            let Some(cursor) = next else {
                return false;
            };
            cursor
        } else {
            if self.in_replies() {
                self.close_replies();
            }
            self.reset_scroll();
            if refresh {
                let previous = self.load.with_untracked(DiscussionLoad::previous_tail);
                self.load.set(DiscussionLoad::Refreshing { previous });
            } else {
                self.located.set(None);
                self.unavailable.set(false);
                self.expanded.set(HashSet::new());
                self.rows.set(vec![]);
                self.load.set(DiscussionLoad::LoadingInitial);
            }
            if self.mine.get_untracked() {
                Cursor::Mine {
                    roots: self.sent.with_untracked(|sent| sent.roots().into()),
                    at: 0,
                }
            } else {
                Cursor::Feed {
                    sort: self.sort.get_untracked(),
                    offset: None,
                }
            }
        };
        let reader = self.bound.get_untracked().and_then(Topic::expected);
        let epoch = self.epoch.current();
        let anchor = self.anchor.get();
        let display = self.display.get();
        self.shell.load(
            self.request,
            Priority::Interactive,
            move |app| {
                let bound = topic.bind(app, reader)?;
                display
                    .discussion(app, bound, cursor, anchor)
                    .map(|page| (bound, page))
            },
            move |result| {
                self.finish_load(mode, epoch, result);
            },
        );
        true
    }

    fn finish_load(
        self,
        mode: LoadMode,
        epoch: u64,
        result: Result<(Topic, nsh_client::replies::DiscussionPage), RequestError>,
    ) {
        if epoch != self.shell.identity_epoch.get_untracked() {
            self.rows.set(vec![]);
            self.load.set(DiscussionLoad::FailedInitial(String::new()));
            return;
        }
        let append = mode == LoadMode::Append;
        let refresh = mode == LoadMode::Refresh;
        match result {
            Ok((bound, page)) => {
                self.bound.set(Some(bound));
                Self::observe(self.sent, bound, page.sent, page.items.iter());
                if refresh {
                    self.unavailable.set(page.unavailable);
                    self.located.set(page.located);
                } else {
                    if page.unavailable {
                        self.unavailable.set(true);
                    }
                    if page.located.is_some() {
                        self.located.set(page.located);
                    }
                }
                if !append && page.total.is_some() {
                    self.total.set(page.total);
                }
                let before = if refresh {
                    0
                } else {
                    self.rows.with_untracked(Vec::len)
                };
                if refresh {
                    let mut seen = HashSet::new();
                    let fresh: Vec<Arc<Comment>> = page
                        .items
                        .into_iter()
                        .filter(|row| seen.insert(row.id))
                        .take(1000)
                        .map(Arc::new)
                        .collect();
                    self.expanded
                        .update(|set| set.retain(|id| seen.contains(id)));
                    self.rows.set(fresh);
                } else {
                    self.rows.update(|rows| {
                        let mut seen: HashSet<_> = rows.iter().map(|row| row.id).collect();
                        rows.extend(
                            page.items
                                .into_iter()
                                .filter(|row| seen.insert(row.id))
                                .take(1000 - rows.len())
                                .map(Arc::new),
                        );
                    });
                }
                let count = self.rows.with_untracked(Vec::len);
                let next = page.next.filter(|_| count < 1000);
                let paused = count == before && next.is_some();
                let mut tail = TailState::Exhausted;
                tail.finish_append(next, paused);
                self.load.set(DiscussionLoad::Ready(tail));
                log::info!("comments loaded items={count}");
            }
            Err(error) => {
                log::warn!("comments: {}", error.diagnostic());
                let message = describe(&error);
                if append {
                    self.load.update(|load| match load {
                        DiscussionLoad::Ready(tail) => tail.fail_append(message),
                        DiscussionLoad::Idle
                        | DiscussionLoad::LoadingInitial
                        | DiscussionLoad::Refreshing { .. }
                        | DiscussionLoad::RefreshFailed { .. }
                        | DiscussionLoad::FailedInitial(_) => {
                            *load = DiscussionLoad::FailedInitial(message);
                        }
                    });
                } else if refresh && !self.rows.with_untracked(Vec::is_empty) {
                    let previous = self.load.with_untracked(DiscussionLoad::previous_tail);
                    self.load
                        .set(DiscussionLoad::RefreshFailed { message, previous });
                } else {
                    self.load.set(DiscussionLoad::FailedInitial(message));
                }
            }
        }
    }

    fn status(self) -> impl IntoElement {
        dynamic(move || {
            let message = if self.located.get() == Some(false) {
                "无法定位指定评论，以下为其他评论"
            } else if self.unavailable.get() {
                "部分已发送的评论已不可见"
            } else {
                return None;
            };
            Some(label(message, if self.shell.tv { 17. } else { 13. }, MUTED).mx(px(14.)))
        })
    }

    pub(super) fn open(self, index: usize) {
        if index == self.rows.with_untracked(Vec::len)
            && self.load.with_untracked(DiscussionLoad::is_paused)
        {
            self.load(LoadMode::Append);
            return;
        }
        if self.shell.tv {
            return;
        }
        if let Some(comment) = self.rows.with_untracked(|rows| rows.get(index).cloned()) {
            self.phone.back(false);
            if self.in_replies() {
                self.close_replies();
            }
            self.replying.set(Some(comment));
        }
    }

    pub(super) fn key(self, key: &str) -> bool {
        if self.phone.modal.with_untracked(Option::is_some) {
            if matches!(key, "back" | "escape") {
                self.phone.close_modal();
            }
            return true;
        }
        if key == "back" && self.phone.back(self.replying.get_untracked().is_some()) {
            return true;
        }
        if let Some(panel) = self.thread.get_untracked() {
            panel.key(step_key(key, false));
            return true;
        }
        false
    }

    pub(super) fn close_replies(self) {
        if let Some(panel) = self.thread.get_untracked() {
            panel.cancel();
            self.thread.set(None);
            panel.restore();
        }
        self.phone.sheet.clear();
        self.replying.set(None);
    }

    pub(super) fn in_replies(self) -> bool {
        self.replying.with(Option::is_some)
    }

    pub(super) fn reading(self) -> bool {
        self.thread.get().is_some_and(|panel| panel.reading())
    }

    pub(super) fn replies(self, list: ElementRef) -> impl IntoElement {
        self.layer(list, false, || {})
    }

    fn layer(
        self,
        list: ElementRef,
        writable: bool,
        login: impl Fn() + Copy + 'static,
    ) -> impl IntoElement {
        let replies = dynamic(move || {
            let topic = self.bound.get_untracked().or(self.topic)?;
            self.replying.get().map(|root| {
                untracked(|| {
                    let target = self.reply_target(root.id);
                    let panel = replies::Panel::new(
                        self,
                        topic,
                        list,
                        root,
                        target,
                        writable.then(|| std::rc::Rc::new(login) as _),
                    );
                    self.thread.set(Some(panel));
                    cleanup(move || {
                        if self
                            .thread
                            .get_untracked()
                            .is_some_and(|p| p.list == panel.list)
                        {
                            self.thread.set(None);
                        }
                    });
                    panel.load();
                    panel.reader()
                })
            })
        });
        let Some(sharing) = self.sharing else {
            return replies.into_element();
        };
        let message = sharing.with(|s| s.message);
        view()
            .absolute()
            .inset_0()
            .pointer_events(PointerEvents::BoxNone)
            .child(replies)
            .child(dynamic(move || {
                let text = message.get()?;
                Some(
                    view()
                        .absolute()
                        .inset_0()
                        .pointer_events(PointerEvents::None)
                        .items_center()
                        .justify_end()
                        .pb(move || px(self.shell.policy().sheet_row_height() + tokens::space::LG))
                        .child(ui_nsh_widgets::status::toast(self.shell.ui_ctx, text)),
                )
            }))
            .into_element()
    }
}
