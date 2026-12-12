use std::{
    collections::{HashSet, VecDeque},
    num::{NonZeroU32, NonZeroU64},
};

use super::{Comment, Replies};

pub const REPLY_PAGE_SIZE: u32 = 20;
const WINDOW_PAGES: usize = 12;

pub struct ReplyWindow {
    pub replies: Replies,
    first: NonZeroU32,
    lengths: VecDeque<usize>,
    ids: HashSet<NonZeroU64>,
}

impl ReplyWindow {
    pub fn new(page: NonZeroU32, mut replies: Replies) -> Self {
        let mut ids = HashSet::new();
        Self::prepare(page, &mut replies, &mut ids);
        let lengths = VecDeque::from([replies.items.len()]);
        Self { replies, first: page, lengths, ids }
    }

    fn prepare(page: NonZeroU32, replies: &mut Replies, ids: &mut HashSet<NonZeroU64>) {
        replies.next = replies.next.filter(|next| *next > page);
        replies
            .items
            .retain(|row| row.id != replies.root.id && ids.insert(row.id));
        replies.items.sort_unstable_by_key(|row| (row.posted_at, row.id));
    }

    pub fn previous(&self) -> Option<NonZeroU32> {
        NonZeroU32::new(self.first.get() - 1)
    }

    pub fn start(&self) -> usize {
        (self.first.get() as usize - 1).saturating_mul(REPLY_PAGE_SIZE as usize)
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
            *self.lengths.back_mut().unwrap() += 1;
        }
    }

    pub fn remove(&mut self, id: NonZeroU64) {
        if let Some(mut index) = self.replies.items.iter().position(|row| row.id == id) {
            self.replies.items.remove(index);
            self.ids.remove(&id);
            for length in &mut self.lengths {
                if index < *length {
                    *length -= 1;
                    break;
                }
                index -= *length;
            }
        }
    }

    pub fn limit_to_first_window(&mut self) {
        if self.lengths.len() > WINDOW_PAGES {
            self.lengths.truncate(WINDOW_PAGES);
            self.replies.next = self.first.checked_add(WINDOW_PAGES as u32);
            self.replies.items.truncate(self.lengths.iter().sum());
            self.replies.items.shrink_to_fit();
            self.ids = self.replies.items.iter().map(|row| row.id).collect();
            self.lengths.shrink_to_fit();
        }
    }

    pub fn extend(&mut self, page: NonZeroU32, mut incoming: Replies, retain_all: bool) {
        let prepend = self.previous() == Some(page);
        Self::prepare(page, &mut incoming, &mut self.ids);
        if prepend {
            self.first = page;
            self.lengths.push_front(incoming.items.len());
            self.replies.items.splice(..0, incoming.items);
        } else {
            self.lengths.push_back(incoming.items.len());
            self.replies.items.extend(incoming.items);
            self.replies.next = incoming.next;
        }
        if retain_all {
            return;
        }
        while self.lengths.len() > WINDOW_PAGES {
            let range = if prepend {
                let count = self.lengths.pop_back().unwrap();
                self.replies.next = self.first.checked_add(self.lengths.len() as u32);
                let end = self.replies.items.len();
                end - count..end
            } else {
                let count = self.lengths.pop_front().unwrap();
                self.first = self.first.checked_add(1).unwrap();
                0..count
            };
            for row in self.replies.items.drain(range) {
                self.ids.remove(&row.id);
            }
        }
    }
}
