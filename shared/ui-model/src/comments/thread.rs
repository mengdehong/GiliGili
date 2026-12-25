use app_core::comments::{Comment, Replies, Sort};
use std::{
    collections::{HashMap, HashSet},
    num::NonZeroU64 as Id,
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ThreadMode {
    List,
    Tree,
    Context(Id),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ReplyRow {
    pub id: Id,
    pub index: usize,
    pub depth: usize,
    pub branch: bool,
}

pub fn reply_rows(
    replies: &Replies,
    sort: Sort,
    mode: ThreadMode,
    fold_depth: usize,
    open_branches: &HashSet<Id>,
    visible: impl Fn(&Comment) -> bool,
) -> Vec<ReplyRow> {
    let items = &replies.items;
    let row = |index: usize, depth, branch| ReplyRow { id: items[index].id, index, depth, branch };
    if let ThreadMode::Context(id) = mode {
        let by_id: HashMap<_, _> = items.iter().enumerate().map(|(i, item)| (item.id, i)).collect();
        let mut rows = Vec::new();
        let mut current = Some(id);
        let mut seen = HashSet::new();
        while let Some(id) = current.filter(|id| seen.insert(*id))
            && let Some(&index) = by_id.get(&id)
        {
            if visible(&items[index]) {
                rows.push(row(index, 1, false));
            }
            current = items[index].parent;
        }
        rows.reverse();
        return rows;
    }

    let mut ordered: Vec<_> = items
        .iter()
        .enumerate()
        .filter(|(_, item)| visible(item))
        .map(|(index, _)| row(index, 0, false))
        .collect();
    if sort == Sort::Hot {
        ordered.sort_by_key(|row| sort.reply_order(&items[row.index]));
    }
    if mode == ThreadMode::List {
        return ordered;
    }

    let root = replies.root.id;
    let ids: HashSet<_> = ordered.iter().map(|row| row.id).collect();
    let mut children: HashMap<Id, Vec<ReplyRow>> = HashMap::new();
    for &row in &ordered {
        let parent = items[row.index]
            .parent
            .filter(|parent| *parent != row.id && ids.contains(parent))
            .unwrap_or(root);
        children.entry(parent).or_default().push(row);
    }
    let mut rows = Vec::new();
    let mut seen = HashSet::new();
    let mut stack = Vec::new();
    let roots = children.get(&root).into_iter().flatten().copied();
    for start in roots.chain(ordered) {
        if seen.contains(&start.id) {
            continue;
        }
        stack.push((start, 1, true));
        while let Some((mut row, depth, show)) = stack.pop() {
            if !seen.insert(row.id) {
                continue;
            }
            let kids = children
                .get(&row.id)
                .filter(|items| items.iter().any(|child| !seen.contains(&child.id)));
            row.depth = depth;
            row.branch = kids.is_some() && depth == fold_depth;
            if show {
                rows.push(row);
            }
            if let Some(kids) = kids {
                let show_kids = show && (!row.branch || open_branches.contains(&row.id));
                stack.extend(kids.iter().rev().map(|&kid| (kid, depth + 1, show_kids)));
            }
        }
    }
    rows
}
