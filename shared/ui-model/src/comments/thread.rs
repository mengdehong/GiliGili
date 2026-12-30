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

#[cfg(test)]
mod tests {
    use super::*;
    use app_core::comments::{Author, Vote};
    use proptest::prelude::*;
    use std::collections::BTreeMap;

    fn make_comment(id: u64, parent: Option<u64>, posted_at: u64, likes: u64) -> Comment {
        Comment {
            id: Id::new(id).unwrap(),
            root: Some(Id::MIN),
            parent: parent.and_then(Id::new),
            author: Author::default(),
            message: String::new(),
            posted_at,
            ip_location: None,
            likes,
            vote: Vote::None,
            reply_count: 0,
            previews: Vec::new(),
            pictures: Vec::new(),
            emotes: BTreeMap::new(),
            mentions: BTreeMap::new(),
            links: BTreeMap::new(),
            folded: false,
            pin: None,
            author_liked: false,
            author_replied: false,
            commercial: false,
        }
    }

    fn arb_graph() -> impl Strategy<Value = (Replies, Vec<bool>)> {
        (0usize..=24).prop_flat_map(|n| {
            let parent_upper = (n as u64) + 5;
            prop::collection::vec(
                (
                    prop::option::of(1u64..=parent_upper),
                    0u64..=10_000,
                    0u64..=500,
                    any::<bool>(),
                ),
                n,
            )
            .prop_map(|specs| {
                let mut items = Vec::with_capacity(specs.len());
                let mut visible = Vec::with_capacity(specs.len());
                for (i, (parent, posted_at, likes, vis)) in specs.into_iter().enumerate() {
                    items.push(make_comment((i + 2) as u64, parent, posted_at, likes));
                    visible.push(vis);
                }
                let replies = Replies {
                    root: make_comment(1, None, 0, 0),
                    items,
                    next: None,
                };
                (replies, visible)
            })
        })
    }

    fn arb_sort() -> impl Strategy<Value = Sort> {
        prop_oneof![Just(Sort::Hot), Just(Sort::New)]
    }

    #[test]
    fn explicit_cycles_self_loops_and_orphans_terminate_and_preserve_all_visible_ids() {
        let items = vec![
            make_comment(2, Some(2), 10, 5),
            make_comment(3, Some(4), 20, 4),
            make_comment(4, Some(3), 30, 3),
            make_comment(5, Some(7), 40, 2),
            make_comment(6, Some(5), 50, 1),
            make_comment(7, Some(6), 60, 0),
            make_comment(8, Some(999), 70, 9),
        ];
        let replies = Replies {
            root: make_comment(1, None, 0, 0),
            items,
            next: None,
        };
        let open = HashSet::new();
        for mode in [
            ThreadMode::List,
            ThreadMode::Tree,
            ThreadMode::Context(Id::new(5).unwrap()),
        ] {
            let rows = reply_rows(&replies, Sort::Hot, mode, 10, &open, |_| true);
            let mut seen = HashSet::new();
            for r in &rows {
                assert!(r.index < replies.items.len());
                assert_eq!(r.id, replies.items[r.index].id);
                assert!(seen.insert(r.id));
            }
            if mode == ThreadMode::Tree {
                assert_eq!(seen.len(), replies.items.len());
            }
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            cases: 96,
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn reply_rows_is_cycle_safe_valid_and_unique_across_modes(
            (replies, visible) in arb_graph(),
            sort in arb_sort(),
            mode_tag in 0u8..3,
            ctx_id in 1u64..=30,
            fold_depth in 0usize..=6,
            open_ids in prop::collection::hash_set(2u64..=28, 0..=6),
        ) {
            let mode = match mode_tag {
                0 => ThreadMode::List,
                1 => ThreadMode::Tree,
                _ => ThreadMode::Context(Id::new(ctx_id).unwrap()),
            };
            let open_branches: HashSet<Id> =
                open_ids.into_iter().filter_map(Id::new).collect();
            let visible_set: HashSet<Id> = replies
                .items
                .iter()
                .zip(&visible)
                .filter_map(|(item, &vis)| vis.then_some(item.id))
                .collect();

            let rows = reply_rows(&replies, sort, mode, fold_depth, &open_branches, |item| {
                visible_set.contains(&item.id)
            });

            let mut seen = HashSet::new();
            for row in &rows {
                prop_assert!(row.index < replies.items.len());
                prop_assert_eq!(row.id, replies.items[row.index].id);
                prop_assert!(visible_set.contains(&row.id));
                prop_assert!(seen.insert(row.id));
                if matches!(mode, ThreadMode::Context(_)) {
                    prop_assert_eq!(row.depth, 1);
                    prop_assert!(!row.branch);
                }
            }
            if mode == ThreadMode::List {
                prop_assert_eq!(seen, visible_set);
            }
        }

        #[test]
        fn reply_rows_tree_enforces_fold_depth_and_unfolded_completeness(
            (replies, visible) in arb_graph(),
            sort in arb_sort(),
            fold_depth in 1usize..=6,
        ) {
            let visible_set: HashSet<Id> = replies
                .items
                .iter()
                .zip(&visible)
                .filter_map(|(item, &vis)| vis.then_some(item.id))
                .collect();
            let empty_open = HashSet::new();

            let folded = reply_rows(
                &replies,
                sort,
                ThreadMode::Tree,
                fold_depth,
                &empty_open,
                |item| visible_set.contains(&item.id),
            );
            for row in &folded {
                prop_assert!(row.depth >= 1 && row.depth <= fold_depth);
                if row.branch {
                    prop_assert_eq!(row.depth, fold_depth);
                }
            }

            let unfolded = reply_rows(
                &replies,
                sort,
                ThreadMode::Tree,
                replies.items.len() + 2,
                &empty_open,
                |item| visible_set.contains(&item.id),
            );
            let emitted: HashSet<Id> = unfolded.iter().map(|r| r.id).collect();
            prop_assert_eq!(emitted, visible_set);
        }
    }
}
