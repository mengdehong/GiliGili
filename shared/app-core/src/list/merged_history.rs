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

    mod property_tests {
        use super::*;
        use proptest::prelude::*;
        use std::collections::BTreeSet;

        #[derive(Clone, Debug)]
        enum TargetSpec {
            Av { aid: u64, part: u32, as_bv: bool },
            Episode(u64),
            Article(u64),
            None,
        }

        impl TargetSpec {
            fn to_target(&self) -> Option<LinkTarget> {
                match *self {
                    Self::Av { aid, part, as_bv } => {
                        let aid = NonZeroU64::new(aid).unwrap();
                        if as_bv {
                            let bv = Bvid::from_aid(aid).unwrap();
                            LinkTarget::parse(&format!("https://www.bilibili.com/video/{bv}?p={part}"))
                        } else if part == 1 {
                            LinkTarget::parse(&format!("av{aid}"))
                        } else {
                            LinkTarget::parse(&format!(
                                "https://www.bilibili.com/video/av{aid}?p={part}"
                            ))
                        }
                    }
                    Self::Episode(id) => {
                        LinkTarget::parse(&format!("https://www.bilibili.com/bangumi/play/ep{id}"))
                    }
                    Self::Article(id) => {
                        LinkTarget::parse(&format!("https://www.bilibili.com/read/cv{id}"))
                    }
                    Self::None => None,
                }
            }
        }

        #[derive(Clone, Debug)]
        struct RawEntry {
            kid: u64,
            business: &'static str,
            target: TargetSpec,
            delta: i64,
        }

        fn entry_strategy() -> impl Strategy<Value = RawEntry> {
            let target = prop_oneof![
                (1u64..=5, 1u32..=2, any::<bool>())
                    .prop_map(|(aid, part, as_bv)| { TargetSpec::Av { aid, part, as_bv } }),
                (1u64..=4).prop_map(TargetSpec::Episode),
                (1u64..=3).prop_map(TargetSpec::Article),
                Just(TargetSpec::None),
            ];
            let business = prop_oneof![Just("archive"), Just("pgc"), Just("article")];
            (1u64..=24, business, target, 0i64..=20)
                .prop_map(|(kid, business, target, delta)| RawEntry { kid, business, target, delta })
        }

        fn build_stream_pages(raw_pages: &[Vec<RawEntry>], local: bool) -> Vec<ListPage> {
            let mut time = 10_000i64;
            let mut pages = Vec::with_capacity(raw_pages.len());
            for (idx, entries) in raw_pages.iter().enumerate() {
                let mut items = Vec::with_capacity(entries.len());
                for entry in entries {
                    time -= entry.delta;
                    let key = HistoryKey {
                        business: entry.business.into(),
                        kid: NonZeroU64::new(entry.kid).unwrap(),
                    };
                    items.push(ListItem {
                        key: Some(ListKey::History(key)),
                        target: entry.target.to_target(),
                        title: format!("{}-{}", entry.business, entry.kid),
                        viewed_at: DateTime::from_timestamp(time, 0),
                        is_live: None,
                        subtitle: String::new(),
                        owner_id: None,
                        cover: None,
                        progress: None,
                        duration: None,
                        queueable: false,
                    });
                }
                let next = (idx + 1 < raw_pages.len()).then(|| {
                    if local {
                        Cursor::Local(NonZeroU64::new((idx + 1) as u64).unwrap())
                    } else {
                        Cursor::Page(NonZeroU32::new((idx + 2) as u32).unwrap())
                    }
                });
                pages.push(ListPage { items, next, categories: None });
            }
            pages
        }

        proptest! {
            #![proptest_config(ProptestConfig {
                cases: 128,
                failure_persistence: None,
                ..ProptestConfig::default()
            })]

            #[test]
            fn merged_history_maintains_global_order_dedup_and_deletion_keys(
                local_raw in prop::collection::vec(prop::collection::vec(entry_strategy(), 0..=6), 1..=4),
                cloud_raw in prop::collection::vec(prop::collection::vec(entry_strategy(), 0..=6), 1..=4),
            ) {
                let local_pages = build_stream_pages(&local_raw, true);
                let cloud_pages = build_stream_pages(&cloud_raw, false);
                let total_pages = local_pages.len() + cloud_pages.len();

                let mut expected_local: BTreeMap<Media, BTreeSet<HistoryKey>> = BTreeMap::new();
                let mut expected_cloud: BTreeMap<Media, BTreeSet<HistoryKey>> = BTreeMap::new();
                let mut all_seen_keys = BTreeSet::new();
                let mut record_page = |is_local: bool, page: &ListPage| {
                    let mut sorted = page.items.clone();
                    sorted.sort_by_key(|item| Reverse(item.viewed_at));
                    for item in sorted {
                        let Some(ListKey::History(key)) = item.key.clone() else { continue };
                        if !all_seen_keys.insert(key.clone()) {
                            continue;
                        }
                        if let Some(media) = Media::from_item(&item) {
                            if is_local {
                                expected_local.entry(media).or_default().insert(key);
                            } else {
                                expected_cloud.entry(media).or_default().insert(key);
                            }
                        }
                    }
                };

                let mut local_iter = local_pages.into_iter();
                let mut cloud_iter = cloud_pages.into_iter();
                let first_local = local_iter.next().unwrap();
                let first_cloud = cloud_iter.next().unwrap();
                record_page(true, &first_local);
                record_page(false, &first_cloud);

                let (mut merged, mut current) = MergedHistory::start(first_local, first_cloud);
                let mut emitted = current.items;
                let mut steps = 2usize;

                while let Some(cursor) = current.next {
                    let (is_local, next_page) = match &cursor {
                        Cursor::Local(_) => (true, local_iter.next().unwrap()),
                        Cursor::Page(_) | Cursor::History(_) => (false, cloud_iter.next().unwrap()),
                    };
                    record_page(is_local, &next_page);
                    current = merged.append(&cursor, next_page);
                    emitted.extend(current.items);
                    steps += 1;
                    prop_assert!(steps <= total_pages);
                }
                prop_assert!(local_iter.next().is_none());
                prop_assert!(cloud_iter.next().is_none());

                for pair in emitted.windows(2) {
                    prop_assert!(pair[0].viewed_at >= pair[1].viewed_at);
                }

                let mut seen_keys = BTreeSet::new();
                let mut seen_media = BTreeSet::new();
                for item in &emitted {
                    if let Some(ListKey::History(key)) = &item.key {
                        prop_assert!(seen_keys.insert(key.clone()));
                    }
                    if let Some(media) = Media::from_item(item) {
                        prop_assert!(seen_media.insert(media));
                    }
                }

                let expected_media: BTreeSet<_> = expected_local
                    .keys()
                    .chain(expected_cloud.keys())
                    .cloned()
                    .collect();
                prop_assert!(seen_media == expected_media);

                for item in &emitted {
                    let Some(ListKey::History(key)) = &item.key else { continue };
                    let split = merged.deletion_keys(std::slice::from_ref(key)).unwrap();
                    let actual_local: BTreeSet<_> = split.local.into_iter().collect();
                    let actual_cloud: BTreeSet<_> = split.cloud.into_iter().collect();
                    if let Some(media) = Media::from_item(item) {
                        let want_local = expected_local.get(&media).cloned().unwrap_or_default();
                        let want_cloud = expected_cloud.get(&media).cloned().unwrap_or_default();
                        prop_assert_eq!(actual_local, want_local);
                        prop_assert_eq!(actual_cloud, want_cloud);
                    } else {
                        prop_assert_eq!(actual_local.len() + actual_cloud.len(), 1);
                        prop_assert!(actual_local.contains(key) || actual_cloud.contains(key));
                    }
                }

                let missing = HistoryKey {
                    business: "missing".into(),
                    kid: NonZeroU64::new(999_999).unwrap(),
                };
                prop_assert!(merged.deletion_keys(&[missing]).is_none());
            }
        }
    }
}
