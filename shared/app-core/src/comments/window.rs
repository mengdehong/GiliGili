use std::{
    collections::{HashSet, VecDeque},
    mem,
    num::{NonZeroU32, NonZeroU64},
};

use super::{Comment, Replies};

pub const REPLY_PAGE_SIZE: u32 = 20;
pub(super) const WINDOW_PAGES: usize = 12;

struct ReplyPage {
    number: NonZeroU32,
    len: usize,
}

pub struct ReplyWindow {
    pub replies: Replies,
    earlier: VecDeque<ReplyPage>,
    last: ReplyPage,
    ids: HashSet<NonZeroU64>,
}

impl ReplyWindow {
    pub fn new(page: NonZeroU32, mut replies: Replies) -> Self {
        let mut ids = HashSet::new();
        Self::prepare(page, &mut replies, &mut ids);
        let last = ReplyPage { number: page, len: replies.items.len() };
        Self { replies, earlier: VecDeque::new(), last, ids }
    }

    fn prepare(page: NonZeroU32, replies: &mut Replies, ids: &mut HashSet<NonZeroU64>) {
        replies.next = replies.next.filter(|next| *next > page);
        replies
            .items
            .retain(|row| row.id != replies.root.id && ids.insert(row.id));
        replies.items.sort_unstable_by_key(|row| (row.posted_at, row.id));
    }

    fn first(&self) -> NonZeroU32 {
        self.earlier.front().unwrap_or(&self.last).number
    }

    pub fn previous(&self) -> Option<NonZeroU32> {
        NonZeroU32::new(self.first().get() - 1)
    }

    pub fn start(&self) -> usize {
        (self.first().get() as usize - 1).saturating_mul(REPLY_PAGE_SIZE as usize)
    }

    pub fn page_at(index: usize) -> Option<NonZeroU32> {
        NonZeroU32::new(u32::try_from(index / REPLY_PAGE_SIZE as usize).ok()?.checked_add(1)?)
    }

    pub fn contains(&self, id: NonZeroU64) -> bool {
        self.ids.contains(&id)
    }

    pub fn insert_posted(&mut self, row: Comment) {
        if self.ids.insert(row.id) {
            self.replies.items.push(row);
            self.last.len += 1;
        }
    }

    pub fn remove(&mut self, id: NonZeroU64) {
        if let Some(mut index) = self.replies.items.iter().position(|row| row.id == id) {
            self.replies.items.remove(index);
            self.ids.remove(&id);
            for page in self.earlier.iter_mut().chain([&mut self.last]) {
                if index < page.len {
                    page.len -= 1;
                    break;
                }
                index -= page.len;
            }
        }
    }

    pub fn limit_to_first_window(&mut self) {
        if self.earlier.len() >= WINDOW_PAGES {
            self.trim_back();
            self.replies.items.shrink_to_fit();
            self.ids.shrink_to_fit();
            self.earlier.shrink_to_fit();
        }
    }

    fn trim_back(&mut self) {
        let mut end = self.replies.items.len();
        while self.earlier.len() >= WINDOW_PAGES
            && let Some(page) = self.earlier.pop_back()
        {
            self.replies.next = Some(self.last.number);
            end -= self.last.len;
            self.last = page;
        }
        for row in self.replies.items.drain(end..) {
            self.ids.remove(&row.id);
        }
    }

    pub fn extend(&mut self, page: NonZeroU32, mut incoming: Replies, retain_all: bool) {
        let prepend = self.previous() == Some(page);
        if !prepend && page <= self.last.number {
            return;
        }
        Self::prepare(page, &mut incoming, &mut self.ids);
        let page = ReplyPage { number: page, len: incoming.items.len() };
        if prepend {
            self.earlier.push_front(page);
            self.replies.items.splice(..0, incoming.items);
        } else {
            self.earlier.push_back(mem::replace(&mut self.last, page));
            self.replies.items.extend(incoming.items);
            self.replies.next = incoming.next;
        }
        if retain_all || self.earlier.len() < WINDOW_PAGES {
            return;
        }
        if prepend {
            self.trim_back();
        } else {
            let excess = self.earlier.len() + 1 - WINDOW_PAGES;
            let count = self.earlier.drain(..excess).map(|page| page.len).sum::<usize>();
            for row in self.replies.items.drain(..count) {
                self.ids.remove(&row.id);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::comments::{Author, Vote};
    use proptest::prelude::*;
    use std::collections::BTreeMap;

    fn make_comment(id: u64, posted_at: u64) -> Comment {
        Comment {
            id: NonZeroU64::new(id).unwrap(),
            root: None,
            parent: None,
            author: Author::default(),
            message: String::new(),
            posted_at,
            ip_location: None,
            likes: 0,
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

    fn make_replies(items: &[(u64, u64)], next: Option<u32>) -> Replies {
        Replies {
            root: make_comment(1, 0),
            items: items.iter().map(|&(id, ts)| make_comment(id, ts)).collect(),
            next: next.and_then(NonZeroU32::new),
        }
    }

    #[derive(Clone, Debug)]
    enum WindowOp {
        ExtendNext {
            delta: u32,
            items: Vec<(u64, u64)>,
            next_delta: Option<u32>,
            retain_all: bool,
        },
        ExtendPrev {
            items: Vec<(u64, u64)>,
            retain_all: bool,
        },
        ExtendStale {
            offset: u32,
            items: Vec<(u64, u64)>,
            retain_all: bool,
        },
        InsertPosted {
            id: u64,
            ts: u64,
        },
        Remove(u64),
        LimitToFirstWindow,
    }

    fn items_strategy() -> impl Strategy<Value = Vec<(u64, u64)>> {
        prop::collection::vec((1u64..=60, 0u64..=100), 0..=6)
    }

    fn op_strategy() -> impl Strategy<Value = WindowOp> {
        prop_oneof![
            (1u32..=3, items_strategy(), prop::option::of(0u32..=3), any::<bool>()).prop_map(
                |(delta, items, next_delta, retain_all)| WindowOp::ExtendNext {
                    delta,
                    items,
                    next_delta,
                    retain_all,
                }
            ),
            (items_strategy(), any::<bool>())
                .prop_map(|(items, retain_all)| WindowOp::ExtendPrev { items, retain_all }),
            (0u32..=20, items_strategy(), any::<bool>()).prop_map(|(offset, items, retain_all)| {
                WindowOp::ExtendStale { offset, items, retain_all }
            }),
            (2u64..=80, 0u64..=100).prop_map(|(id, ts)| WindowOp::InsertPosted { id, ts }),
            (1u64..=80).prop_map(WindowOp::Remove),
            Just(WindowOp::LimitToFirstWindow),
        ]
    }

    fn assert_invariants(window: &ReplyWindow) -> Result<(), TestCaseError> {
        prop_assert_eq!(window.ids.len(), window.replies.items.len());
        let item_ids: HashSet<_> = window.replies.items.iter().map(|c| c.id).collect();
        prop_assert_eq!(&window.ids, &item_ids);
        let page_total: usize = window.earlier.iter().map(|p| p.len).sum::<usize>() + window.last.len;
        prop_assert_eq!(page_total, window.replies.items.len());
        prop_assert!(!window.ids.contains(&window.replies.root.id));
        prop_assert_eq!(window.previous().is_none(), window.start() == 0);
        prop_assert!(window.replies.next.is_none_or(|n| n > window.last.number));
        let page_numbers: Vec<_> =
            window.earlier.iter().chain([&window.last]).map(|p| p.number).collect();
        for pair in page_numbers.windows(2) {
            prop_assert!(pair[0] < pair[1]);
        }
        Ok(())
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            cases: 128,
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn reply_window_preserves_white_box_invariants_across_operations(
            init_page in 1u32..=25,
            init_items in items_strategy(),
            init_next in prop::option::of(1u32..=30),
            ops in prop::collection::vec(op_strategy(), 1..=40),
        ) {
            let mut window = ReplyWindow::new(
                NonZeroU32::new(init_page).unwrap(),
                make_replies(&init_items, init_next),
            );
            assert_invariants(&window)?;

            for op in ops {
                match op {
                    WindowOp::ExtendNext { delta, items, next_delta, retain_all } => {
                        let Some(page) = window.last.number.checked_add(delta) else {
                            continue;
                        };
                        let next = next_delta.and_then(|d| page.get().checked_add(d));
                        window.extend(page, make_replies(&items, next), retain_all);
                        if !retain_all {
                            prop_assert!(window.earlier.len() < WINDOW_PAGES);
                        }
                    }
                    WindowOp::ExtendPrev { items, retain_all } => {
                        if let Some(page) = window.previous() {
                            window.extend(page, make_replies(&items, None), retain_all);
                            if !retain_all {
                                prop_assert!(window.earlier.len() < WINDOW_PAGES);
                            }
                        }
                    }
                    WindowOp::ExtendStale { offset, items, retain_all } => {
                        let candidate = window.last.number.get().saturating_sub(offset).max(1);
                        let Some(page) = NonZeroU32::new(candidate) else {
                            continue;
                        };
                        if window.previous() == Some(page) || page > window.last.number {
                            continue;
                        }
                        let before_ids: Vec<_> =
                            window.replies.items.iter().map(|c| c.id).collect();
                        let before_pages: Vec<_> = window
                            .earlier
                            .iter()
                            .chain([&window.last])
                            .map(|p| (p.number, p.len))
                            .collect();
                        let before_next = window.replies.next;
                        window.extend(page, make_replies(&items, Some(page.get() + 1)), retain_all);
                        let after_ids: Vec<_> =
                            window.replies.items.iter().map(|c| c.id).collect();
                        let after_pages: Vec<_> = window
                            .earlier
                            .iter()
                            .chain([&window.last])
                            .map(|p| (p.number, p.len))
                            .collect();
                        prop_assert_eq!(after_ids, before_ids);
                        prop_assert_eq!(after_pages, before_pages);
                        prop_assert_eq!(window.replies.next, before_next);
                    }
                    WindowOp::InsertPosted { id, ts } => {
                        let nz = NonZeroU64::new(id).unwrap();
                        let existed = window.contains(nz);
                        let before_len = window.replies.items.len();
                        window.insert_posted(make_comment(id, ts));
                        prop_assert!(window.contains(nz));
                        prop_assert_eq!(
                            window.replies.items.len(),
                            before_len + usize::from(!existed)
                        );
                    }
                    WindowOp::Remove(id) => {
                        let nz = NonZeroU64::new(id).unwrap();
                        let existed = window.contains(nz);
                        let before_len = window.replies.items.len();
                        window.remove(nz);
                        prop_assert!(!window.contains(nz));
                        prop_assert_eq!(
                            window.replies.items.len(),
                            before_len - usize::from(existed)
                        );
                    }
                    WindowOp::LimitToFirstWindow => {
                        window.limit_to_first_window();
                        prop_assert!(window.earlier.len() < WINDOW_PAGES);
                    }
                }
                assert_invariants(&window)?;
            }
        }

        #[test]
        fn page_at_is_monotonic_for_reasonable_indices(a in 0usize..=10_000, b in 0usize..=10_000) {
            let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
            let pa = ReplyWindow::page_at(lo).unwrap();
            let pb = ReplyWindow::page_at(hi).unwrap();
            prop_assert!(pa <= pb);
            prop_assert_eq!(pa.get(), (lo / REPLY_PAGE_SIZE as usize) as u32 + 1);
        }
    }
}
