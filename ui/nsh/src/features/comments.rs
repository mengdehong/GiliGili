//! One paged conversation for videos and articles. The caller owns keyboard
//! focus in the page, and the reply panel owns focus within a thread.

mod large_screen;
mod phone;
mod replies;
mod toolbar;
pub(super) use large_screen::Interaction;
pub(super) use toolbar::Tool;

use super::rich::Links;
use app_core::{
    accounts::Identity,
    comments::{Comment, Sort},
    history::SentComments,
    links::CommentAnchor,
};
use mobile_client::{
    replies::{Cursor, Topic},
    rich as prose,
};
use std::{collections::HashSet, num::NonZeroU64, sync::Arc};

use super::*;

fn badges(row: &Comment) -> String {
    let mut parts = Vec::new();
    if let Some(level) = row.author.level {
        parts.push(format!("Lv{level}"))
    }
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
        let (prefix, message) = message
            .strip_prefix("回复 @")
            .or_else(|| message.strip_prefix("回复@"))
            .and_then(|rest| rest.split_once(['：', ':']))
            .filter(|(name, _)| !name.is_empty() && name.chars().count() <= 32)
            .map_or_else(
                || (format!("{author}："), message),
                |(name, body)| (format!("{author} 回复 @{name}："), body.trim_start()),
            );
        let mut body = prose::Prose::preview(message, emotes);
        for run in &mut body.runs {
            if let prose::Run::Emote { large, .. } = run {
                *large = false;
            }
        }
        text("")
            .text_size(px(font))
            .child(
                text(prefix)
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(0x90b8d5)),
            )
            .child(
                self.prose(&body, font)
                    .line_height(px(font * 1.42))
                    .text_color(rgb(0xd2d6dc)),
            )
    }
}

use ui_nsh_widgets::comments::{Action as CardAction, Card, Status, status as comment_status};

#[derive(Clone, Copy)]
pub(super) struct Discussion {
    shell: Shell,
    topic: Option<Topic>,
    display: Stored<mobile_client::replies::Display>,
    paused: Signal<bool>,
    pub sort: Signal<Sort>,
    rows: Signal<Vec<Arc<Comment>>>,
    links: Links,
    pub anchor: Stored<Option<CommentAnchor>>,
    located: Signal<Option<bool>>,
    error: Stored<String>,
    next: Stored<Option<Cursor>>,
    sent: Signal<SentComments>,
    mine: Signal<bool>,
    unavailable: Signal<bool>,
    pending_append: Stored<bool>,
    request: Task,
    loading: Signal<bool>,
    pub failed: Signal<bool>,
    replying: Signal<Option<Arc<Comment>>>,
    thread: Signal<Option<replies::Panel>>,
    epoch: Stored<u64>,
    bound: Signal<Option<Topic>>,
    total: Signal<Option<u64>>,
    phone: phone::Controls,
}

impl Discussion {
    pub(super) fn new(shell: Shell, topic: Option<Topic>, links: Links) -> Self {
        let this = Self {
            shell,
            display: stored(mobile_client::replies::Display {
                prefs: shell
                    .preferences
                    .with_untracked(|prefs| prefs.comments.clone()),
                description: None,
            }),
            paused: signal(false),
            topic,
            links,
            anchor: stored(None),
            located: signal(None),
            error: stored(String::new()),
            sort: signal(Sort::Hot),
            rows: signal_with(Vec::new(), SignalEquals::Never),
            next: stored(None),
            sent: signal_with(SentComments::default(), SignalEquals::Never),
            mine: signal(false),
            unavailable: signal(false),
            pending_append: stored(false),
            request: Task::new(),
            loading: signal(false),
            failed: signal(false),
            replying: signal(None),
            thread: signal_with(None, SignalEquals::Never),
            epoch: stored(shell.identity_epoch.get_untracked()),
            bound: signal_with(None, SignalEquals::Never),
            total: signal(None),
            phone: phone::Controls::new(),
        };
        if topic.is_some_and(Topic::is_video) {
            effect(move || {
                let epoch = shell.identity_epoch.get();
                if this.epoch.replace(epoch) != epoch {
                    let active = this.loading.get_untracked()
                        || this.failed.get_untracked()
                        || this.bound.get_untracked().is_some();
                    this.close_replies();
                    this.phone.clear();
                    this.bound.set(None);
                    this.sent.set(SentComments::default());
                    this.mine.set(false);
                    this.total.set(None);
                    if active {
                        this.load(false);
                    }
                }
            });
        }
        this
    }

    pub(super) fn with_video(self, video: &app_core::VideoDetail) -> Self {
        self.total
            .set(video.stats.as_ref().and_then(|stats| stats.replies));
        let text = video.description.as_str();
        self.display.with(|d| d.description = Some(Arc::from(text)));
        self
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
        card.badges = [
            (row.author.id.is_some() && row.author.id == self.topic.and_then(Topic::owner))
                .then_some("UP"),
            pinned.then_some(if child {
                "指定回复"
            } else {
                "指定评论"
            }),
            row.pin.is_some().then_some("置顶"),
            row.author_liked.then_some("UP 主觉得很赞"),
            row.commercial.then_some("推广"),
        ]
        .into_iter()
        .flatten()
        .map(str::to_owned)
        .collect();
        if let Some(level) = row.author.level {
            card.badges.push(format!("Lv{level}"));
        }
        if row.author.vip {
            card.badges.push("大会员".to_owned());
        }
        if !row.folded && !row.pictures.is_empty() {
            card.media = Some(self.links.gallery_grid(&prose::pictures(row), 76.));
        }
        card
    }

    fn comment_body(self, row: &Comment, font: f32) -> Text {
        if row.folded {
            return label(comment_label(row).to_owned(), font, MUTED);
        }
        self.links.prose(
            &prose::Prose::comment(
                row,
                self.topic.is_some_and(Topic::supports_timestamps),
                self.links.follow,
            ),
            font,
        )
    }
    fn list_status(self, focused: impl Fn(usize) -> bool + Copy + 'static) -> impl IntoElement {
        dynamic(move || {
            let state = if self.loading.get() {
                Status::Loading
            } else if self.failed.get() {
                let message = self.error.get();
                Status::Error(if message.is_empty() {
                    "评论暂时不可用".to_owned()
                } else {
                    message
                })
            } else if !self.paused.get() && self.rows.with(Vec::is_empty) {
                Status::Empty
            } else {
                return None;
            };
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
        if !self.paused.get_untracked() {
            self.load(true)
        }
    }

    fn continuation(self, focused: impl Fn(usize) -> bool + Copy + 'static) -> impl IntoElement {
        when(self.paused, move || {
            Notice::Empty.action(
                self.shell.ui_ctx,
                "本页没有符合条件的评论",
                "继续加载",
                move || focused(self.rows.with_untracked(Vec::len)),
                move || self.load(true),
            )
        })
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
        self.rows.with_untracked(Vec::len) + usize::from(self.paused.get_untracked())
    }

    pub(super) fn show(self) {
        if self.len() == 0 && !self.loading.get_untracked() && !self.paused.get_untracked() {
            self.load(false);
        }
    }

    pub(super) fn retry(self) {
        let append = self.pending_append.get();
        self.failed.set(false);
        self.load(append);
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

    fn my_reply(self, id: NonZeroU64) -> Option<NonZeroU64> {
        if self.mine.get_untracked() {
            self.sent.with_untracked(|sent| sent.reply_in(id))
        } else {
            None
        }
    }

    fn load(self, append: bool) {
        if append
            && (self.loading.get_untracked()
                || self.failed.get_untracked()
                || self.next.get().is_none())
        {
            return;
        }
        let Some(topic) = self.topic else { return };
        if self.epoch.get() != self.shell.identity_epoch.get_untracked() {
            self.rows.set(vec![]);
            self.failed.set(true);
            return;
        }
        self.paused.set(false);
        self.failed.set(false);
        self.loading.set(true);
        self.pending_append.replace(append);
        if !append {
            if self.in_replies() {
                self.close_replies();
            }
            self.located.set(None);
            self.unavailable.set(false);
            self.next.replace(None);
            self.rows.set(vec![]);
        }
        let reader = self.bound.get_untracked().and_then(Topic::expected);
        let epoch = self.epoch.get();
        let cursor = self.next.get().unwrap_or_else(|| {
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
        });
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
                self.loading.set(false);
                if epoch != self.shell.identity_epoch.get_untracked() {
                    self.rows.set(vec![]);
                    self.failed.set(true);
                    return;
                }
                match result {
                    Ok((bound, page)) => {
                        self.bound.set(Some(bound));
                        Self::observe(self.sent, bound, page.sent, page.items.iter());
                        if page.unavailable {
                            self.unavailable.set(true);
                        }
                        if !append && page.total.is_some() {
                            self.total.set(page.total);
                        }
                        if page.located.is_some() {
                            self.located.set(page.located);
                        }
                        let before = self.len();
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
                        let count = self.len();
                        self.next.replace(page.next.filter(|_| count < 1000));
                        self.paused
                            .set(count == before && self.next.get().is_some());
                        log::info!("comments loaded items={count}");
                    }
                    Err(error) => {
                        log::warn!("comments: {}", error.diagnostic());
                        self.error.replace(describe(&error));
                        self.failed.set(true);
                    }
                }
            },
        );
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
        if index == self.rows.with_untracked(Vec::len) && self.paused.get_untracked() {
            self.load(true);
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
        dynamic(move || {
            let topic = self.bound.get_untracked().or(self.topic)?;
            self.replying.get().map(|root| {
                untracked(|| {
                    let target = if self.mine.get_untracked() {
                        self.sent.with_untracked(|sent| sent.reply_in(root.id))
                    } else {
                        self.anchor
                            .get()
                            .filter(|a| a.root == Some(root.id) && a.id != root.id)
                            .map(|a| a.id)
                    };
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
        })
    }
}
