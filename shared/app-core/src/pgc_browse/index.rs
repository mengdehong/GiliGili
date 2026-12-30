use super::{CardPage, IndexFilters, NonZeroU32, PgcCard, RequestError};
use std::collections::{HashSet, VecDeque};
#[cfg(not(target_arch = "wasm32"))]
use std::{
    sync::{Mutex, PoisonError},
    thread,
};

const REQUESTS_PER_BATCH: usize = 4;
const MAX_PENDING: usize = 64;

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct IndexPosition {
    next: usize,
    pending: VecDeque<(usize, NonZeroU32)>,
}

impl IndexFilters {
    pub fn has_multiple(&self) -> bool {
        self.groups().iter().any(|g| g.selections().len() > 1)
    }

    fn combination(&self, mut n: usize) -> Self {
        let mut query = self.clone();
        for (i, group) in self.groups().iter().enumerate() {
            let options = group.selections();
            if options.len() > 1 {
                query.select(i, options[n % options.len()]);
                n /= options.len();
            }
        }
        query
    }

    pub fn load_batch(
        &self,
        position: Option<&IndexPosition>,
        fetch: impl Fn(&Self, NonZeroU32) -> Result<CardPage, RequestError> + Sync,
    ) -> Result<(Vec<PgcCard>, Option<IndexPosition>), RequestError> {
        let count = self
            .groups()
            .iter()
            .try_fold(1usize, |n, g| n.checked_mul(g.selections().len()))
            .ok_or_else(|| RequestError::Unavailable("筛选组合过多，请减少选项。".into()))?;
        let mut cursor = position.cloned().unwrap_or_default();
        if cursor.next > count
            || cursor.pending.len() > MAX_PENDING
            || cursor.pending.iter().any(|&(i, _)| i >= cursor.next)
        {
            return Err(RequestError::InvalidResponse("索引分页位置无效。".into()));
        }
        let mut requests = Vec::new();
        while requests.len() < REQUESTS_PER_BATCH {
            if cursor.next < count && cursor.pending.len() + requests.len() < MAX_PENDING {
                requests.push((cursor.next, NonZeroU32::MIN));
                cursor.next += 1;
            } else if let Some(next) = cursor.pending.pop_front() {
                requests.push(next);
            } else {
                break;
            }
        }
        let fetched = if requests.len() <= 1 {
            requests
                .iter()
                .map(|&(i, page)| fetch(&self.combination(i), page))
                .collect::<Result<Vec<_>, _>>()?
        } else {
            let parent = crate::network::ReadContext::current();
            let scope = parent.child_scope();
            let context = scope.context(parent.priority);
            #[cfg(not(target_arch = "wasm32"))]
            let fetched = {
                let queries: Vec<_> =
                    requests.iter().map(|&(i, page)| (self.combination(i), page)).collect();
                let first_error = Mutex::new(None);
                let run = |slot: usize, query: &Self, page: NonZeroU32| {
                    let result = context.run(|| fetch(query, page));
                    if result.is_err() {
                        let mut failed = first_error.lock().unwrap_or_else(PoisonError::into_inner);
                        if failed.is_none() {
                            *failed = Some(slot);
                            scope.cancel();
                        }
                    }
                    result
                };
                let results: Vec<_> = thread::scope(|threads| {
                    let mut handles = Vec::with_capacity(queries.len().saturating_sub(1));
                    for (offset, (query, page)) in queries[1..].iter().enumerate() {
                        let run = &run;
                        handles.push(threads.spawn(move || run(offset + 1, query, *page)));
                    }
                    let mut results = Vec::with_capacity(queries.len());
                    if let Some((query, page)) = queries.first() {
                        results.push(run(0, query, *page));
                    }
                    for handle in handles {
                        results.push(handle.join().unwrap_or_else(|_| {
                            Err(RequestError::Retryable("索引请求执行失败，请重试。".into()))
                        }));
                    }
                    results
                });
                if let Some(index) = first_error.into_inner().unwrap_or_else(PoisonError::into_inner) {
                    return Err(match results.into_iter().nth(index) {
                        Some(Err(error)) => error,
                        _ => RequestError::Retryable("索引请求执行失败，请重试。".into()),
                    });
                }
                results.into_iter().collect::<Result<Vec<_>, _>>()?
            };
            #[cfg(target_arch = "wasm32")]
            let fetched = {
                let mut results = Vec::with_capacity(requests.len());
                for &(i, page) in &requests {
                    let query = self.combination(i);
                    match context.run(|| fetch(&query, page)) {
                        Ok(result) => results.push(result),
                        Err(error) => {
                            scope.cancel();
                            return Err(error);
                        }
                    }
                }
                results
            };
            fetched
        };
        let mut pages = Vec::with_capacity(fetched.len());
        for ((i, page), result) in requests.into_iter().zip(fetched) {
            if result.has_next {
                let next = page
                    .checked_add(1)
                    .ok_or_else(|| RequestError::InvalidResponse("索引分页位置超出范围。".into()))?;
                cursor.pending.push_back((i, next));
            }
            pages.push(result.cards.into_iter());
        }
        let mut cards = Vec::new();
        let mut seen = HashSet::new();
        while pages.iter().any(|page| page.len() > 0) {
            for card in pages.iter_mut().filter_map(Iterator::next) {
                if card.season_id.is_none_or(|id| seen.insert(id)) {
                    cards.push(card);
                }
            }
        }
        let more = cursor.next < count || !cursor.pending.is_empty();
        Ok((cards, more.then_some(cursor)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        pgc::SeasonLink,
        pgc_browse::{IndexField, IndexGroup, IndexOption},
    };
    use std::num::NonZeroU64;

    fn group(field: IndexField, names: &[&str]) -> IndexGroup {
        IndexGroup::new(
            "组".into(),
            field,
            names
                .iter()
                .map(|name| IndexOption {
                    name: name.to_string(),
                    keyword: name.to_string(),
                    sort: None,
                })
                .collect(),
        )
        .unwrap()
    }

    fn card(n: u64) -> PgcCard {
        let id = NonZeroU64::new(n).unwrap();
        PgcCard {
            season_id: Some(id),
            target: SeasonLink::Season(id),
            title: n.to_string(),
            details: Vec::new(),
            cover: None,
            badge: None,
        }
    }

    #[test]
    fn multi_choice_tracks_option_identity_and_keeps_sort_exclusive() {
        let mut query = IndexFilters(vec![
            group(IndexField::Order, &["综合", "评分", "更新"]),
            group(IndexField::Style, &["全部", "剧情", "喜剧", "动作"]),
        ]);
        assert!(query.toggle(0, 1) && query.toggle(0, 2));
        assert_eq!(query.groups()[0].selections(), &[2]);
        assert!(query.toggle(1, 3) && query.toggle(1, 1));
        assert!(!query.toggle(1, 9));
        let mut fresh = IndexFilters(vec![
            group(IndexField::Style, &["全部", "动作", "剧情", "喜剧"]),
            group(IndexField::Order, &["综合", "更新", "评分"]),
        ]);
        fresh.retain_selections(&query);
        assert_eq!(fresh.groups()[0].selections(), &[1, 2]);
        assert!(fresh.same_query(&query));
        assert!(query.toggle(1, 3));
        assert!(!fresh.same_query(&query));
        assert!(query.toggle(1, 1));
        assert_eq!(query.groups()[1].selections(), &[0]);
        assert!(fresh.toggle(0, 0));
        assert!(fresh.same_query(&query));
        assert!(!fresh.reset());
    }

    #[test]
    fn combined_query_uses_only_provider_options_and_resumes_unfinished_pages() {
        let mut query = IndexFilters(vec![
            group(IndexField::Region, &["全部", "1,6,7", "2"]),
            group(IndexField::ReleaseDate, &["全部", "2026", "2025", "2024", "更早"]),
        ]);
        assert!(!query.select_years(0, 1, 2));
        assert!(!query.select_years(1, 0, 3));
        assert!(!query.select_years(1, 2, 8));
        assert!(query.select_years(1, 3, 1));
        assert!(query.toggle(0, 1) && query.toggle(0, 2));
        let requests = Mutex::new(Vec::new());
        let load = |filters: &IndexFilters, page: NonZeroU32| {
            assert!(!filters.has_multiple());
            let region = filters.groups()[0].selected();
            let year = filters.groups()[1].selected();
            let mut log = requests.lock().unwrap();
            log.push((region, year, page.get()));
            let id = (region as u64) * 100 + (year as u64) * 10 + u64::from(page.get());
            Ok(CardPage {
                cards: vec![card(999), card(id)],
                has_next: region == 1 && page.get() == 1,
            })
        };
        let (cards, next) = query.load_batch(None, load).unwrap();
        assert_eq!(cards.len(), 5);
        assert_eq!(
            cards
                .iter()
                .filter_map(|item| item.season_id.map(NonZeroU64::get))
                .collect::<Vec<_>>(),
            [999, 111, 211, 121, 221]
        );
        let position = next.unwrap();
        assert!(
            query
                .load_batch(Some(&position), |_, _| Err(RequestError::Unavailable("失败".into())))
                .is_err()
        );
        let (_, next) = query.load_batch(Some(&position), load).unwrap();
        let (_, next) = query.load_batch(next.as_ref(), load).unwrap();
        assert!(next.is_none());
        let mut recorded = requests.into_inner().unwrap();
        recorded.sort_unstable();
        let mut expected = vec![
            (1, 1, 1),
            (2, 1, 1),
            (1, 2, 1),
            (2, 2, 1),
            (1, 3, 1),
            (2, 3, 1),
            (1, 1, 2),
            (1, 2, 2),
            (1, 3, 2),
        ];
        expected.sort_unstable();
        assert_eq!(recorded, expected);
        assert!(query.reset() && query.is_default());
    }

    #[test]
    fn load_batch_fetches_combinations_in_parallel_and_cancels_siblings_on_error() {
        use std::sync::{
            Barrier,
            atomic::{AtomicBool, Ordering},
        };

        let mut query = IndexFilters(vec![
            group(IndexField::Region, &["全部", "日漫", "国创"]),
            group(IndexField::Style, &["全部", "剧情", "喜剧"]),
        ]);
        assert!(query.toggle(0, 1) && query.toggle(0, 2));
        assert!(query.toggle(1, 1) && query.toggle(1, 2));

        let barrier = Barrier::new(4);
        let (cards, next) = query
            .load_batch(None, |filters, page| {
                barrier.wait();
                let region = filters.groups()[0].selected() as u64;
                let style = filters.groups()[1].selected() as u64;
                let id = region * 100 + style * 10 + u64::from(page.get());
                Ok(CardPage { cards: vec![card(id)], has_next: false })
            })
            .unwrap();
        assert!(next.is_none());
        assert_eq!(
            cards
                .iter()
                .filter_map(|item| item.season_id.map(NonZeroU64::get))
                .collect::<Vec<_>>(),
            [111, 211, 121, 221]
        );

        let parent_scope = crate::network::ReadScope::default();
        let parent_ctx = parent_scope.context(crate::network::Priority::Interactive);
        let sibling_saw_cancel = AtomicBool::new(false);
        let result = parent_ctx.run(|| {
            query.load_batch(None, |filters, _| {
                if filters.groups()[0].selected() == 1 && filters.groups()[1].selected() == 1 {
                    return Err(RequestError::PermissionDenied);
                }
                let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
                while std::time::Instant::now() < deadline {
                    if crate::network::ReadContext::current().cancelled() {
                        sibling_saw_cancel.store(true, Ordering::SeqCst);
                        return Err(RequestError::Unavailable("请求已取消。".into()));
                    }
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
                Ok(CardPage { cards: Vec::new(), has_next: false })
            })
        });
        assert!(matches!(result, Err(RequestError::PermissionDenied)));
        assert!(sibling_saw_cancel.load(Ordering::SeqCst));
        assert!(!parent_ctx.cancelled());
    }
}
