use std::{
    cmp::Reverse,
    collections::{HashMap, HashSet},
    num::NonZeroU32,
};

use app_core::comments::{Comment, Replies, Sort};
use gpui_kit::Context;

use super::{CommentsView, Id, Panel, append_unique};
use crate::ui::Load;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ThreadMode {
    List,
    Tree,
    Context(Id),
}

pub(super) struct Thread {
    pub root: Id,
    pub data: Load<Replies>,
    pub sort: Sort,
    pub mode: ThreadMode,
    pub open_branches: HashSet<Id>,
    locate: Option<Id>,
}

pub(super) struct Row<'a> {
    pub comment: &'a Comment,
    pub depth: usize,
    pub branch: bool,
}

impl Thread {
    pub fn new(root: Id, locate: Option<Id>) -> Self {
        Self {
            root,
            data: Load::Loading,
            sort: Sort::New,
            mode: ThreadMode::List,
            open_branches: HashSet::new(),
            locate,
        }
    }

    pub fn rows(&self, fold_depth: usize, visible: impl Fn(&Comment) -> bool) -> Vec<Row<'_>> {
        let Load::Ready(replies) = &self.data else {
            return Vec::new();
        };
        let context = matches!(self.mode, ThreadMode::Context(_));
        let mut items: Vec<_> = replies
            .items
            .iter()
            .filter(|row| context || visible(row))
            .collect();
        items.sort_by_key(|item| {
            let heat = if self.sort == Sort::Hot {
                item.likes
            } else {
                0
            };
            Reverse((heat, item.posted_at, item.id))
        });
        match self.mode {
            ThreadMode::List => items
                .into_iter()
                .map(|comment| Row {
                    comment,
                    depth: 0,
                    branch: false,
                })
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
                        rows.push(Row {
                            comment,
                            depth: 1,
                            branch: false,
                        });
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
                    rows.push(Row {
                        comment,
                        depth,
                        branch,
                    });
                }
                if let Some(kids) = kids {
                    let show_kids =
                        visible && (!branch || self.open_branches.contains(&comment.id));
                    stack.extend(kids.iter().rev().map(|&kid| (kid, depth + 1, show_kids)));
                }
            }
        }
        rows
    }
}

impl CommentsView {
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
        self.notice = None;
        let api = self.api.clone();
        let cookie = self.cookie();
        self.request = Some(cx.spawn(async move |view, cx| {
            loop {
                let api = api.clone();
                let cookie = cookie.clone();
                let result = cx
                    .background_executor()
                    .spawn(async move { api.comments().replies(subject, root, page, cookie.as_ref()) })
                    .await;
                let next = view
                    .update(cx, |view, cx| {
                        let Panel::Thread(thread) = &mut view.panel else {
                            return None;
                        };
                        let next = match result {
                            Ok(mut replies) => {
                                replies.next = replies.next.filter(|next| *next > page);
                                if let Load::Ready(current) = &mut thread.data {
                                    append_unique(&mut current.items, replies.items);
                                    current.next = replies.next;
                                } else {
                                    thread.data = Load::Ready(replies);
                                }
                                let Load::Ready(data) = &thread.data else {
                                    unreachable!()
                                };
                                let found = thread.locate.filter(|id| {
                                    data.root.id == *id
                                        || data.items.iter().any(|row| row.id == *id)
                                });
                                if found.is_some() {
                                    thread.locate = None;
                                } else if data.next.is_none() && thread.locate.take().is_some() {
                                    view.notice = Some("这条回复已不可见。".into());
                                }
                                let scan = thread.locate.is_some()
                                    || thread.sort == Sort::Hot
                                    || thread.mode != ThreadMode::List;
                                let next = data.next.filter(|_| scan);
                                if let Some(id) = found {
                                    view.select(id);
                                }
                                next
                            }
                            Err(error) => {
                                if matches!(thread.data, Load::Ready(_)) {
                                    view.notice = Some(error.to_string());
                                } else {
                                    thread.data = Load::Failed(error);
                                }
                                None
                            }
                        };
                        if next.is_none() {
                            view.request.take();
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
