//! One paged conversation for videos and articles. The caller owns keyboard
//! focus in the page, and the reply panel owns focus within a thread.
use std::collections::HashSet;

mod phone;
mod replies;

use super::rich::Links;
use app_core::comments::{Comment, Sort};
use app_core::links::CommentAnchor;
use mobile_client::{replies::Topic, rich as prose};
use std::sync::Arc;

use super::*;

#[derive(Clone, Copy)]
pub(super) struct Discussion {
    shell: Shell,
    topic: Option<Topic>,
    pub sort: Signal<Sort>,
    rows: Signal<Vec<Arc<Comment>>>,
    links: Links,
    pub anchor: Stored<Option<CommentAnchor>>,
    located: Signal<Option<bool>>,
    error: Stored<String>,
    next: Stored<Option<String>>,
    pending_append: Stored<bool>,
    request: Task,
    loading: Signal<bool>,
    pub failed: Signal<bool>,
    replying: Signal<Option<Arc<Comment>>>,
    thread: Stored<Option<replies::Panel>>,
    epoch: Stored<u64>,
    bound: Stored<Option<Topic>>,
    total: Signal<Option<u64>>,
    phone: phone::Controls,
}

impl Discussion {
    pub(super) fn new(shell: Shell, topic: Option<Topic>, links: Links) -> Self {
        let this = Self {
            shell,
            topic,
            links,
            anchor: stored(None),
            located: signal(None),
            error: stored(String::new()),
            sort: signal(Sort::Hot),
            rows: signal_with(Vec::new(), SignalEquals::Never),
            next: stored(None),
            pending_append: stored(false),
            request: Task::new(),
            loading: signal(false),
            failed: signal(false),
            replying: signal(None),
            thread: stored(None),
            epoch: stored(shell.identity_epoch.get_untracked()),
            bound: stored(None),
            total: signal(None),
            phone: phone::Controls::new(),
        };
        if topic.is_some_and(Topic::phone_interactions) {
            effect(move || {
                let epoch = shell.identity_epoch.get();
                if this.epoch.replace(epoch) != epoch {
                    let active = this.loading.get_untracked()
                        || this.failed.get_untracked()
                        || this.bound.get().is_some();
                    this.close_replies();
                    this.phone.clear();
                    this.bound.replace(None);
                    if active {
                        this.load(false);
                    }
                }
            });
        }
        this
    }

    pub(super) fn current_anchor(self) -> Option<CommentAnchor> {
        self.thread
            .get()
            .map(|thread| thread.anchor())
            .or_else(|| self.anchor.get())
    }

    pub(super) fn len(self) -> usize {
        self.rows.with_untracked(Vec::len)
    }

    pub(super) fn show(self) {
        if self.len() == 0 && !self.loading.get_untracked() {
            self.load(false);
        }
    }

    pub(super) fn retry(self) {
        let append = self.pending_append.get();
        self.failed.set(false);
        self.load(append);
    }

    pub(super) fn toggle_sort(self, panel: ElementRef) {
        self.sort.update(|sort| {
            *sort = match sort {
                Sort::Hot => Sort::New,
                Sort::New => Sort::Hot,
            }
        });
        panel.scroll_to_offset(px(0.), false);
        self.load(false);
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
        self.failed.set(false);
        self.loading.set(true);
        self.pending_append.replace(append);
        if !append {
            self.located.set(None);
            self.next.replace(None);
            self.rows.set(vec![]);
        }
        let reader = self.bound.get().and_then(Topic::expected);
        let epoch = self.epoch.get();
        let offset = self.next.get();
        let previous = offset.clone();
        let sort = self.sort.get_untracked();
        let anchor = self.anchor.get();
        self.shell.load(
            self.request,
            Priority::Interactive,
            move |app| {
                let bound = topic.bind(app, reader)?;
                bound
                    .anchored(app, sort, offset.as_deref(), anchor)
                    .map(|page| (page, bound))
            },
            move |result| {
                self.loading.set(false);
                if epoch != self.shell.identity_epoch.get_untracked() {
                    self.rows.set(vec![]);
                    self.failed.set(true);
                    return;
                }
                match result {
                    Ok(((page, located), bound)) => {
                        self.bound.replace(Some(bound));
                        if !append && page.total.is_some() {
                            self.total.set(page.total);
                        }
                        if located.is_some() {
                            self.located.set(located);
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
                        self.next.replace(page.next.filter(|s| {
                            count < 1000
                                && count > before
                                && !s.is_empty()
                                && s.len() <= 8192
                                && Some(s) != previous.as_ref()
                        }));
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

    pub(super) fn open(self, index: usize) {
        if let Some(comment) = self.rows.with_untracked(|rows| rows.get(index).cloned()) {
            self.phone.back(false);
            self.replying.set(Some(comment));
        }
    }

    pub(super) fn key(self, key: &str) -> bool {
        if key == "back" && self.phone.back(self.replying.get_untracked().is_some()) {
            return true;
        }
        if let Some(panel) = self.thread.get() {
            panel.key(step_key(key, false), move || self.close_replies());
            return true;
        }
        false
    }

    pub(super) fn close_replies(self) {
        if let Some(panel) = self.thread.replace(None) {
            panel.cancel();
        }
        self.phone.sheet.clear();
        self.replying.set(None);
    }

    pub(super) fn in_replies(self) -> bool {
        self.replying.with(Option::is_some)
    }

    pub(super) fn replies(self) -> impl IntoElement {
        self.layer(false, || {})
    }

    fn layer(self, phone: bool, login: impl Fn() + Copy + 'static) -> impl IntoElement {
        dynamic(move || {
            let topic = self.bound.get().or(self.topic)?;
            self.replying.get().map(|root| {
                untracked(|| {
                    let target = self
                        .anchor
                        .get()
                        .filter(|a| a.root == Some(root.id) && a.id != root.id)
                        .map(|a| a.id);
                    let panel = replies::Panel::new(self.shell, topic, root, self.links, target);
                    self.thread.replace(Some(panel));
                    cleanup(move || {
                        self.thread.replace(None);
                    });
                    view()
                        .absolute()
                        .inset_0()
                        .test_id("comment-replies")
                        .child(if phone {
                            panel.phone_view(self, login)
                        } else {
                            panel.view(move || self.close_replies())
                        })
                })
            })
        })
    }

    pub(super) fn view(
        self,
        attach: impl FnOnce(List) -> List,
        focused: impl Fn(usize) -> bool + Copy + 'static,
        press: impl Fn(usize) + Copy + 'static,
    ) -> View {
        view()
            .flex_1()
            .child(when(
                move || self.located.get() == Some(false),
                || {
                    view().p(px(10.)).child(
                        text("无法定位指定评论，以下为其他评论")
                            .text_size(px(15.))
                            .text_color(rgb(MUTED)),
                    )
                },
            ))
            .child(
                attach(list(
                    move || self.rows.with(Vec::len),
                    move |at| {
                        view().w_full().child(dynamic(move || {
                            let index = at.index();
                            let row = self.rows.with(|rows| rows.get(index).cloned())?;
                            let pinned = index == 0 && self.located.get() == Some(true);
                            Some(untracked(|| self.card(row, index, pinned, focused, press)))
                        }))
                    },
                ))
                .flex_1()
                .content_padding(px(10.))
                .row_gap(px(8.))
                .estimated_item_size(px(116.))
                .on_load_more(move || self.load(true)),
            )
            .child(when(self.loading, || {
                view().p(px(14.)).child(label("正在加载评论…", 14., MUTED))
            }))
            .child(when(self.failed, move || {
                notice(
                    if self.error.get().is_empty() {
                        "评论暂时不可用".into()
                    } else {
                        self.error.get()
                    },
                    Some(("重试", move || self.retry())),
                )
            }))
            .child(when(
                move || !self.loading.get() && !self.failed.get() && self.rows.with(Vec::is_empty),
                || view().p(px(16.)).child(label("暂无评论", 15., MUTED)),
            ))
    }

    fn card(
        self,
        row: Arc<Comment>,
        index: usize,
        pinned: bool,
        focused: impl Fn(usize) -> bool + Copy + 'static,
        press: impl Fn(usize) + Copy + 'static,
    ) -> View {
        let tv = self.shell.tv;
        let mut meta = vec![];
        if pinned {
            meta.push("指定评论");
        }
        if row.pin.is_some() {
            meta.push("置顶");
        }
        if row.author_liked {
            meta.push("UP 主觉得很赞");
        }
        if row.commercial {
            meta.push("推广");
        }
        let posted = prose::posted(row.posted_at);
        if !posted.is_empty() {
            meta.push(&posted);
        }
        let photos = if row.folded {
            vec![]
        } else {
            prose::pictures(&row)
        };
        let replies = if pinned && self.anchor.get().is_some_and(|a| a.id != row.id) {
            Some("定位指定回复  ›".to_owned())
        } else if row.reply_count > 0 {
            Some(format!("{} 条回复  ›", number(row.reply_count)))
        } else if row.folded
            || row.message.chars().nth(80).is_some()
            || row.message.lines().count() > 7
        {
            Some("查看全文  ›".to_owned())
        } else {
            None
        };
        let ctx = self.shell.ui_ctx;
        let is_focused = move || kit::focus::shows_focus(ctx.get(), focused(index));
        view()
            .w_full()
            .rounded(px(tokens::radius::MD))
            .border(move || px(kit::focus::focus_border_width(ctx.get())))
            .p(px(tokens::space::SM + 2.))
            .gap(px(tokens::space::SM - 1.))
            .bg(move || {
                if is_focused() {
                    rgb(tokens::FOCUS_FILL)
                } else {
                    rgb(tokens::SURFACE)
                }
            })
            .border_color(move || {
                if is_focused() {
                    rgb(tokens::FOCUS_RING)
                } else {
                    transparent()
                }
            })
            .hover(|s| s.bg(rgb(tokens::HOVER)))
            .on_press(move || {
                self.shell.note_touch_input();
                press(index);
            })
            .test_id(&format!("comment-{index}"))
            .role(AccessibilityRole::Button)
            .accessibility_state(move || selection(is_focused()))
            .label(format!(
                "{}，{}，{} 条回复",
                row.author.name,
                if row.folded {
                    "已折叠"
                } else {
                    &row.message
                },
                row.reply_count
            ))
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(9.))
                    .child(rich::avatar(
                        row.author.avatar.as_deref(),
                        if tv { 42. } else { 35. },
                    ))
                    .child(
                        view()
                            .flex_1()
                            .gap(px(4.))
                            .child(label(
                                row.author.name.clone(),
                                if tv { 17. } else { 14. },
                                ACCENT,
                            ))
                            .child((!meta.is_empty()).then(|| {
                                label(meta.join("  ·  "), if tv { 14. } else { 12. }, MUTED)
                            })),
                    )
                    .child(label(
                        format!("{} 赞", number(row.likes)),
                        if tv { 15. } else { 13. },
                        MUTED,
                    )),
            )
            .child(
                text(if row.folded {
                    "评论已折叠".to_owned()
                } else {
                    row.message.clone()
                })
                .text_size(px(if tv { 18. } else { 15. }))
                .line_height(px(if tv { 26. } else { 22. }))
                .text_color(rgb(PRIMARY))
                .number_of_lines(7),
            )
            .child(
                (!photos.is_empty())
                    .then(|| self.links.gallery_grid(&photos, if tv { 87. } else { 72. })),
            )
            .children(replies.map(|title| label(title, if tv { 16. } else { 14. }, ACCENT)))
    }
}
