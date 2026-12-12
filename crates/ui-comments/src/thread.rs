use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    num::NonZeroU32,
    rc::Rc,
};

use app_core::comments::{Comment, Replies, Sort};
use gpui_kit::{Context, ListAlignment, ListOffset, ListState, Pixels, px};

use super::{CommentsView, Id, Panel, ReturnToComments, append_unique};
use ui_core::snapshot::Load;

const AUTO_REPLY_PAGES: u8 = 2;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ThreadMode {
    List,
    Tree,
    Context(Id),
}

pub(super) enum ThreadTarget {
    Link(Id),
    Posted(Box<Comment>),
}

enum Selection {
    Found(Id),
    Missing,
    None,
}

pub(super) struct Thread {
    pub root: Id,
    pub(super) return_to: Option<ReturnToComments>,
    pub data: Load<Replies>,
    pub sort: Sort,
    pub mode: ThreadMode,
    pub open_branches: HashSet<Id>,
    pub(super) paginated: bool,
    pub(super) page_error: Option<String>,
    target: Option<ThreadTarget>,
    auto_pages_left: u8,
    pub(super) list: ListState,
    list_order: RefCell<Vec<Id>>,
    list_rem_size: Cell<Option<Pixels>>,
    pub(super) reveal: Cell<Option<Id>>,
    pub(super) open_reveal: Option<Rc<super::scroll::OpenReveal>>,
}

pub(super) struct Row<'a> {
    pub comment: &'a Comment,
    pub depth: usize,
    pub branch: bool,
}

impl Thread {
    pub fn new(root: Id, target: Option<ThreadTarget>) -> Self {
        Self {
            root,
            return_to: None,
            data: Load::Loading,
            sort: Sort::New,
            mode: ThreadMode::List,
            open_branches: HashSet::new(),
            paginated: false,
            page_error: None,
            target,
            auto_pages_left: AUTO_REPLY_PAGES,
            list: ListState::new(0, ListAlignment::Top, px(320.)),
            list_order: RefCell::new(Vec::new()),
            list_rem_size: Cell::new(None),
            reveal: Cell::new(None),
            open_reveal: None,
        }
    }

    pub(super) fn automatic_page(&self) -> Option<NonZeroU32> {
        if self.auto_pages_left == 0
            || self.page_error.is_some()
            || self.sort != Sort::New
            || self.mode != ThreadMode::List
            || self.target.is_some()
        {
            return None;
        }
        match &self.data {
            Load::Ready(replies) => replies.next,
            _ => None,
        }
    }

    fn begin_automatic_page(&mut self, expected: NonZeroU32) -> bool {
        if self.automatic_page() != Some(expected) {
            return false;
        }
        self.auto_pages_left -= 1;
        true
    }

    fn receive_page(
        &mut self,
        page: NonZeroU32,
        mut replies: Replies,
    ) -> (Option<NonZeroU32>, Selection) {
        replies.next = replies.next.filter(|next| *next > page);
        self.paginated |= replies.next.is_some();
        if let Load::Ready(current) = &mut self.data {
            append_unique(&mut current.items, replies.items);
            current.next = replies.next;
        } else {
            self.data = Load::Ready(replies);
        }
        let Load::Ready(data) = &mut self.data else {
            unreachable!()
        };
        let selection = match self.target.take() {
            Some(ThreadTarget::Posted(row)) => {
                let id = row.id;
                if !data.items.iter().any(|reply| reply.id == id) {
                    data.items.push(*row);
                }
                Selection::Found(id)
            }
            Some(ThreadTarget::Link(id))
                if data.root.id == id || data.items.iter().any(|row| row.id == id) =>
            {
                Selection::Found(id)
            }
            Some(ThreadTarget::Link(id)) if data.next.is_some() => {
                self.target = Some(ThreadTarget::Link(id));
                Selection::None
            }
            Some(ThreadTarget::Link(_)) => Selection::Missing,
            None => Selection::None,
        };
        let scan = self.target.is_some() || self.sort == Sort::Hot || self.mode != ThreadMode::List;
        Sort::New.sort_replies(&mut data.items);
        (data.next.filter(|_| scan), selection)
    }

    pub(super) fn layout_rows(&self, rows: &[Row<'_>], keyboard_reveal: Option<Id>, rem_size: Pixels) {
        if self
            .list_rem_size
            .replace(Some(rem_size))
            .is_some_and(|previous| previous != rem_size)
        {
            self.list.remeasure();
        }
        let mut order = self.list_order.borrow_mut();
        let unchanged = order
            .iter()
            .zip(rows)
            .take_while(|(id, row)| **id == row.comment.id)
            .count();
        if unchanged != order.len() || unchanged != rows.len() {
            self.list.splice(unchanged..order.len(), rows.len() - unchanged);
            order.truncate(unchanged);
            order.extend(rows[unchanged..].iter().map(|row| row.comment.id));
        }
        let selected = self.reveal.take();
        if let Some(id) = selected.or(keyboard_reveal)
            && let Some(item_ix) = order.iter().position(|row| *row == id)
        {
            if selected.is_none() && self.list.bounds_for_item(item_ix).is_some() {
                self.list.scroll_to_reveal_item(item_ix);
            } else {
                self.list.scroll_to(ListOffset { item_ix, offset_in_item: px(0.) });
            }
        }
    }

    pub fn rows(&self, fold_depth: usize, visible: impl Fn(&Comment) -> bool) -> Vec<Row<'_>> {
        let Load::Ready(replies) = &self.data else {
            return Vec::new();
        };
        let context = matches!(self.mode, ThreadMode::Context(_));
        let mut items: Vec<_> = replies.items.iter().filter(|row| context || visible(row)).collect();
        if self.sort == Sort::Hot {
            items.sort_by_key(|item| self.sort.reply_order(item));
        }
        match self.mode {
            ThreadMode::List => items
                .into_iter()
                .map(|comment| Row { comment, depth: 0, branch: false })
                .collect(),
            ThreadMode::Tree => self.tree_rows(items, fold_depth),
            ThreadMode::Context(id) => {
                let by_id: HashMap<_, _> = items.into_iter().map(|item| (item.id, item)).collect();
                let mut rows = Vec::new();
                let mut current = Some(id);
                let mut seen = HashSet::new();
                while let Some(id) = current.filter(|id| seen.insert(*id))
                    && let Some(&comment) = by_id.get(&id)
                {
                    if visible(comment) {
                        rows.push(Row { comment, depth: 1, branch: false });
                    }
                    current = comment.parent;
                }
                rows.reverse();
                rows
            }
        }
    }

    fn tree_rows<'a>(&self, ordered: Vec<&'a Comment>, fold_depth: usize) -> Vec<Row<'a>> {
        let ids: HashSet<_> = ordered.iter().map(|row| row.id).collect();
        let mut children: HashMap<Id, Vec<&Comment>> = HashMap::new();
        for &row in &ordered {
            let parent = row
                .parent
                .filter(|parent| *parent != row.id && ids.contains(parent))
                .unwrap_or(self.root);
            children.entry(parent).or_default().push(row);
        }

        let mut rows = Vec::new();
        let mut seen = HashSet::new();
        let roots = children.get(&self.root).into_iter().flatten().copied();
        for root in roots.chain(ordered.iter().copied()) {
            let mut stack = vec![(root, 1, true)];
            while let Some((comment, depth, visible)) = stack.pop() {
                if !seen.insert(comment.id) {
                    continue;
                }
                let kids = children
                    .get(&comment.id)
                    .filter(|items| items.iter().any(|child| !seen.contains(&child.id)));
                let branch = kids.is_some() && fold_depth != 0 && depth == fold_depth;
                if visible {
                    rows.push(Row { comment, depth, branch });
                }
                if let Some(kids) = kids {
                    let show_kids = visible && (!branch || self.open_branches.contains(&comment.id));
                    stack.extend(kids.iter().rev().map(|&kid| (kid, depth + 1, show_kids)));
                }
            }
        }
        rows
    }
}

impl CommentsView {
    pub(super) fn prefetch_replies(
        &mut self,
        root: Id,
        page: NonZeroU32,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.thread_request.is_some()
            || self.work.is_some()
            || self.sync_reader(cx)
            || self.subject().is_none()
        {
            return false;
        }
        if let Panel::Thread(thread) = &mut self.panel
            && thread.root == root
            && thread.begin_automatic_page(page)
        {
            self.load_thread(cx);
            return true;
        }
        false
    }

    pub(super) fn sort_thread(&mut self, sort: Sort, cx: &mut Context<Self>) {
        if let Panel::Thread(thread) = &mut self.panel
            && thread.sort != sort
        {
            thread.sort = sort;
            if sort == Sort::Hot {
                self.load_thread(cx);
            }
            cx.notify();
        }
    }

    pub(super) fn thread_mode(&mut self, mode: ThreadMode, cx: &mut Context<Self>) {
        if let Panel::Thread(thread) = &mut self.panel {
            thread.mode = mode;
            if let ThreadMode::Context(id) = mode {
                self.select(id);
            }
            if mode != ThreadMode::List {
                self.load_thread(cx);
            }
            cx.notify();
        }
    }

    pub(super) fn load_thread(&mut self, cx: &mut Context<Self>) {
        let Some(subject) = self.subject() else {
            return;
        };
        let Panel::Thread(thread) = &mut self.panel else {
            return;
        };
        let mut page = match &thread.data {
            Load::Ready(replies) => match replies.next {
                Some(page) => page,
                None => return,
            },
            Load::Loading | Load::Failed(_) => {
                thread.data = Load::Loading;
                NonZeroU32::MIN
            }
        };
        let root = thread.root;
        thread.page_error = None;
        self.notice = None;
        let api = self.api.clone();
        let cookie = self.cookie();
        self.thread_request = Some(cx.spawn(async move |view, cx| {
            loop {
                let api = api.clone();
                let cookie = cookie.clone();
                let result = cx
                    .background_executor()
                    .spawn(async move { api.comments().replies(subject, root, page, cookie.as_ref()) })
                    .await;
                let next = view
                    .update(cx, |view, cx| {
                        let uid = view.uid();
                        let Panel::Thread(thread) = &mut view.panel else {
                            return None;
                        };
                        let next = match result {
                            Ok(replies) => {
                                view.sent.index.observe(uid, &replies.root);
                                for row in &replies.items {
                                    view.sent.index.observe(uid, row);
                                }
                                let (next, selection) = thread.receive_page(page, replies);
                                match selection {
                                    Selection::Found(id) => view.select(id),
                                    Selection::Missing => {
                                        view.notice = Some("这条回复已不可见。".into());
                                    }
                                    Selection::None => {}
                                }
                                next
                            }
                            Err(error) => {
                                if matches!(thread.data, Load::Ready(_)) {
                                    thread.page_error = Some(error.to_string());
                                } else {
                                    thread.data = Load::Failed(error);
                                }
                                None
                            }
                        };
                        if next.is_none() {
                            view.thread_request.take();
                        }
                        cx.notify();
                        next
                    })
                    .ok()
                    .flatten();
                let Some(next) = next else { break };
                page = next;
            }
        }));
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(id: Id, root: Option<Id>) -> Comment {
        Comment {
            id,
            root,
            parent: root,
            author: Default::default(),
            message: "回复".into(),
            posted_at: 0,
            likes: 0,
            vote: Default::default(),
            reply_count: 0,
            pictures: Vec::new(),
            emotes: Default::default(),
            mentions: Default::default(),
            links: Default::default(),
            folded: false,
            pin: None,
            author_liked: false,
            commercial: false,
        }
    }

    #[test]
    fn sent_reply_target_pages_until_the_reply_is_selected() {
        let root = row(Id::MIN, None);
        let reply = row(Id::new(3).unwrap(), Some(root.id));
        let mut sent = crate::sent::Sent::default();
        sent.index
            .record(app_core::links::CommentAnchor { id: reply.id, root: reply.root });
        assert!(sent.reply_target(root.id).is_none());
        sent.filter = crate::sent::Filter::Ready(vec![root.clone()]);
        let mut thread = Thread::new(root.id, sent.reply_target(root.id));
        let first = NonZeroU32::MIN;
        let second = NonZeroU32::new(2).unwrap();
        let (request, selection) = thread.receive_page(
            first,
            Replies {
                root: root.clone(),
                items: vec![row(Id::new(2).unwrap(), Some(root.id))],
                next: Some(second),
            },
        );
        assert!(matches!(selection, Selection::None));
        assert_eq!(request, Some(second));
        let (request, selection) = thread.receive_page(
            second,
            Replies {
                root,
                items: vec![reply.clone()],
                next: NonZeroU32::new(3),
            },
        );
        assert!(matches!(selection, Selection::Found(id) if id == reply.id));
        assert!(request.is_none());
    }

    #[test]
    fn only_signed_in_readers_discover_their_own_replies() {
        let mut sent = app_core::history::SentComments::default();
        let root = Id::new(1).unwrap();
        let mut reply = row(Id::new(2).unwrap(), Some(root));
        sent.observe(None, &reply);
        reply.author.id = Id::new(3);
        sent.observe(Id::new(4), &reply);
        assert!(sent.is_empty());
        sent.observe(Id::new(3), &reply);
        assert_eq!(sent.roots(), [root]);
        sent.remove(root);
        assert!(sent.is_empty());
    }

    #[test]
    fn automatic_pagination_checks_the_current_cursor_and_stops_after_two_pages() {
        let root = row(Id::MIN, None);
        let mut thread = Thread::new(root.id, None);
        let second = NonZeroU32::MIN.checked_add(1).unwrap();
        let third = second.checked_add(1).unwrap();
        let fourth = third.checked_add(1).unwrap();
        for (page, next) in [(NonZeroU32::MIN, second), (second, third), (third, fourth)] {
            thread.receive_page(
                page,
                Replies {
                    root: root.clone(),
                    items: Vec::new(),
                    next: Some(next),
                },
            );
            assert!(!thread.begin_automatic_page(page));
            assert_eq!(thread.begin_automatic_page(next), next != fourth);
        }
    }

    #[test]
    fn automatic_pagination_leaves_a_failed_page_available_for_manual_retry() {
        let root = row(Id::MIN, None);
        let mut thread = Thread::new(root.id, None);
        let second = NonZeroU32::MIN.checked_add(1).unwrap();
        thread.receive_page(NonZeroU32::MIN, Replies { root, items: Vec::new(), next: Some(second) });
        assert!(thread.begin_automatic_page(second));
        thread.page_error = Some("加载失败".into());
        assert!(!thread.begin_automatic_page(second));
        assert!(matches!(&thread.data, Load::Ready(replies) if replies.next == Some(second)));
    }

    #[test]
    fn posted_reply_stays_selected_when_the_server_page_is_stale() {
        let root = row(Id::MIN, None);
        let posted = row(Id::new(2).unwrap(), Some(root.id));
        let mut thread = Thread::new(root.id, Some(ThreadTarget::Posted(Box::new(posted.clone()))));

        let (_, selection) = thread.receive_page(
            NonZeroU32::MIN,
            Replies {
                root: root.clone(),
                items: Vec::new(),
                next: NonZeroU32::new(2),
            },
        );
        assert!(matches!(selection, Selection::Found(id) if id == posted.id));
        assert_eq!(thread.rows(0, |_| true)[0].comment, &posted);

        thread.receive_page(
            NonZeroU32::new(2).unwrap(),
            Replies { root, items: vec![posted], next: None },
        );
        assert_eq!(thread.rows(0, |_| true).len(), 1);
    }
}
