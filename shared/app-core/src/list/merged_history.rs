use std::{
    cmp::Reverse,
    collections::{BTreeMap, VecDeque},
    num::{NonZeroU32, NonZeroU64},
};

use super::{Bvid, Cursor, HistoryKey, LinkTarget, ListItem, ListKey, ListPage};
use crate::pgc::SeasonLink;

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Media {
    Video(Bvid, NonZeroU32),
    Episode(NonZeroU64),
}

impl Media {
    fn from_item(item: &ListItem) -> Option<Self> {
        match item.target.as_ref()? {
            LinkTarget::Video(link) => Some(Self::Video(
                link.id.bvid()?.into_owned(),
                link.part.unwrap_or(NonZeroU32::MIN),
            )),
            LinkTarget::Page(url) => match SeasonLink::from_url(url)? {
                SeasonLink::Episode(id) => Some(Self::Episode(id)),
                _ => None,
            },
            _ => None,
        }
    }
}

#[derive(Clone, Default)]
struct Stream {
    items: VecDeque<ListItem>,
    next: Option<Cursor>,
}

#[derive(Clone, Default)]
pub struct HistoryKeys {
    pub local: Vec<HistoryKey>,
    pub cloud: Vec<HistoryKey>,
}

#[derive(Clone, Default)]
pub struct MergedHistory {
    local: Stream,
    cloud: Stream,
    media: BTreeMap<Media, usize>,
    keys: BTreeMap<HistoryKey, usize>,
    records: Vec<(HistoryKeys, bool)>,
}

impl MergedHistory {
    pub fn start(local: ListPage, cloud: ListPage) -> (Self, ListPage) {
        let mut merged = Self::default();
        merged.buffer(local, true);
        let categories = cloud.categories.clone();
        merged.buffer(cloud, false);
        let mut page = merged.drain();
        page.categories = categories;
        (merged, page)
    }

    pub fn append(&mut self, cursor: &Cursor, page: ListPage) -> ListPage {
        self.buffer(page, matches!(cursor, Cursor::Local(_)));
        self.drain()
    }

    pub fn deletion_keys(&self, selected: &[HistoryKey]) -> Option<HistoryKeys> {
        let mut keys = HistoryKeys::default();
        for key in selected {
            let (copies, _) = self.records.get(*self.keys.get(key)?)?;
            keys.local.extend_from_slice(&copies.local);
            keys.cloud.extend_from_slice(&copies.cloud);
        }
        Some(keys)
    }

    fn buffer(&mut self, mut page: ListPage, local: bool) {
        page.items.sort_by_key(|item| Reverse(item.viewed_at));
        let stream = if local { &mut self.local } else { &mut self.cloud };
        stream.next = page.next.filter(|cursor| matches!(cursor, Cursor::Local(_)) == local);
        for item in page.items {
            if let Some(ListKey::History(key)) = &item.key {
                if self.keys.contains_key(key) {
                    continue;
                }
                let next = self.records.len();
                let index = Media::from_item(&item)
                    .map_or(next, |media| *self.media.entry(media).or_insert(next));
                if index == next {
                    self.records.push(Default::default());
                }
                let (copies, shown) = &mut self.records[index];
                if local {
                    copies.local.push(key.clone());
                } else {
                    copies.cloud.push(key.clone());
                }
                self.keys.insert(key.clone(), index);
                if *shown {
                    continue;
                }
            }
            stream.items.push_back(item);
        }
    }

    fn drain(&mut self) -> ListPage {
        let mut items = Vec::new();
        let next = loop {
            let stream = match (self.local.items.front(), self.cloud.items.front()) {
                (None, _) if self.local.next.is_some() => break self.local.next.take(),
                (_, None) if self.cloud.next.is_some() => break self.cloud.next.take(),
                (None, None) => break None,
                (Some(a), Some(b)) if a.viewed_at >= b.viewed_at => &mut self.local,
                (_, Some(_)) => &mut self.cloud,
                (Some(_), None) => &mut self.local,
            };
            let Some(item) = stream.items.pop_front() else {
                break None;
            };
            if let Some(ListKey::History(key)) = &item.key {
                let (_, shown) = &mut self.records[self.keys[key]];
                if std::mem::replace(shown, true) {
                    continue;
                }
            }
            items.push(item);
        };
        ListPage { items, next, categories: None }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::DateTime;

    fn item(kid: u64, target: &str, time: i64) -> ListItem {
        ListItem {
            key: Some(ListKey::History(HistoryKey {
                business: "archive".into(),
                kid: NonZeroU64::new(kid).unwrap(),
            })),
            target: LinkTarget::parse(target),
            title: kid.to_string(),
            viewed_at: DateTime::from_timestamp(time, 0),
            subtitle: String::new(),
            owner_id: None,
            cover: None,
            progress: None,
            duration: None,
            is_live: None,
            queueable: false,
        }
    }

    fn page(items: Vec<ListItem>, next: Option<Cursor>) -> ListPage {
        ListPage { items, next, categories: None }
    }

    #[test]
    fn merges_two_cursors_without_appending_older_rows_too_early() {
        let local = Cursor::Local(NonZeroU64::MIN);
        let cloud = Cursor::Page(NonZeroU32::new(2).unwrap());
        let (mut merge, first) = MergedHistory::start(
            page(vec![item(1, "av1", 100), item(2, "av2", 90)], Some(local.clone())),
            page(vec![item(3, "av3", 80), item(4, "av4", 50)], Some(cloud.clone())),
        );
        assert!(first.next == Some(local.clone()));
        let second = merge.append(&local, page(vec![item(5, "av5", 70), item(6, "av6", 10)], None));
        assert!(second.next == Some(cloud.clone()));
        let third = merge.append(&cloud, page(vec![item(7, "av7", 30)], None));
        assert!(third.next.is_none());
        let titles: Vec<_> = [first, second, third]
            .into_iter()
            .flat_map(|page| page.items)
            .map(|item| item.title)
            .collect();
        assert_eq!(titles, ["1", "2", "3", "5", "4", "7", "6"]);
    }

    #[test]
    fn keeps_latest_part_and_episode_with_both_deletion_keys() {
        let bv = Bvid::from_aid(NonZeroU64::MIN).unwrap();
        let (merged, result) = MergedHistory::start(
            page(
                vec![
                    item(1, &format!("https://www.bilibili.com/video/{bv}?p=1&t=70"), 90),
                    item(2, &format!("https://www.bilibili.com/video/{bv}?p=2"), 75),
                    item(3, "https://www.bilibili.com/bangumi/play/ep42?start_progress=100", 30),
                ],
                None,
            ),
            page(
                vec![
                    item(4, "av1", 95),
                    item(5, "https://www.bilibili.com/bangumi/play/ep42", 20),
                    item(6, "https://www.bilibili.com/bangumi/play/ep43", 10),
                ],
                None,
            ),
        );
        assert_eq!(
            result.items.iter().map(|item| item.title.as_str()).collect::<Vec<_>>(),
            ["4", "2", "3", "6"]
        );
        let keys: Vec<_> = [0, 2]
            .map(|i| match result.items[i].key.clone().unwrap() {
                ListKey::History(key) => key,
                _ => unreachable!(),
            })
            .into();
        let split = merged.deletion_keys(&keys).unwrap();
        assert_eq!(split.local.iter().map(|k| k.kid.get()).collect::<Vec<_>>(), [1, 3]);
        assert_eq!(split.cloud.iter().map(|k| k.kid.get()).collect::<Vec<_>>(), [4, 5]);
    }
}
