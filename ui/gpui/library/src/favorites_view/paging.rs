use super::*;
use app_core::favorites::FavoriteEntry;

#[derive(Default)]
pub(super) enum Append {
    Ready(NonZeroU64),
    Loading {
        page: NonZeroU64,
        _task: Task<()>,
    },
    Failed {
        page: NonZeroU64,
        error: RequestError,
    },
    #[default]
    Finished,
}

impl Append {
    fn after(page: NonZeroU64, more: bool, reverse: bool) -> Self {
        let next = if reverse {
            NonZeroU64::new(page.get() - 1)
        } else {
            page.checked_add(1).filter(|_| more)
        };
        next.map_or(Self::Finished, Self::Ready)
    }
}

#[derive(Default)]
pub(super) struct Resources {
    pub(super) items: Vec<FavoriteResource>,
    pub(super) positions: HashMap<ResourceId, usize>,
    pub(super) next: Append,
    overlap_until: Option<NonZeroU64>,
}

impl Resources {
    fn extend(&mut self, items: Vec<FavoriteResource>) {
        for item in items {
            if let Some(id) = item.id {
                let std::collections::hash_map::Entry::Vacant(position) = self.positions.entry(id)
                else {
                    continue;
                };
                position.insert(self.items.len());
            }
            self.items.push(item);
        }
    }

    fn rebuild_positions(&mut self) {
        self.positions.clear();
        for (index, item) in self.items.iter().enumerate() {
            if let Some(id) = item.id {
                self.positions.insert(id, index);
            }
        }
    }

    pub(super) fn remove(
        &mut self,
        ids: &[ResourceId],
        reverse: bool,
    ) -> Vec<(usize, FavoriteResource)> {
        if ids.is_empty() {
            return Vec::new();
        }
        let targets: std::collections::HashSet<ResourceId> = ids.iter().copied().collect();
        let mut removed = Vec::new();
        let mut kept = Vec::with_capacity(self.items.len());
        for (index, item) in self.items.drain(..).enumerate() {
            if item.id.is_some_and(|id| targets.contains(&id)) {
                removed.push((index, item));
            } else {
                kept.push(item);
            }
        }
        self.items = kept;
        if removed.is_empty() {
            return removed;
        }
        self.rebuild_positions();
        if !reverse {
            let compensated =
                NonZeroU64::new((self.items.len() as u64) / PAGE_SIZE + 1).unwrap_or(NonZeroU64::MIN);
            let rewind = match self.next {
                Append::Ready(page) | Append::Failed { page, .. } if compensated < page => {
                    Some((page, compensated))
                }
                Append::Loading { page, .. } => Some((page, compensated.min(page))),
                _ => None,
            };
            if let Some((previous, target)) = rewind {
                self.overlap_until =
                    Some(self.overlap_until.map_or(previous, |existing| existing.max(previous)));
                self.next = Append::Ready(target);
            }
        }
        removed
    }

    pub(super) fn restore(&mut self, index: usize, item: FavoriteResource) -> bool {
        if let Some(id) = item.id
            && self.positions.contains_key(&id)
        {
            return false;
        }
        let at = index.min(self.items.len());
        self.items.insert(at, item);
        self.rebuild_positions();
        true
    }
}

pub(super) enum Page {
    Guest,
    Resources(Resources),
    Entries { items: Vec<FavoriteEntry>, next: Append },
}

impl Page {
    pub(super) fn category(
        api: &Application,
        account: &VideoAccount<'_>,
        category: FavoriteCategory,
        page: NonZeroU64,
    ) -> Result<Self, RequestError> {
        let result = api.favorite_categories().favorite_entries(
            category,
            page.get(),
            account.mid,
            account.cookie,
            account.csrf,
        )?;
        let next = Append::after(page, result.has_more && !result.items.is_empty(), false);
        Ok(Self::Entries { items: result.items, next })
    }

    pub(super) fn next(&self) -> &Append {
        match self {
            Self::Resources(resources) => &resources.next,
            Self::Entries { next, .. } => next,
            Self::Guest => &Append::Finished,
        }
    }

    fn set_next(&mut self, state: Append) {
        match self {
            Self::Resources(resources) => resources.next = state,
            Self::Entries { next, .. } => *next = state,
            Self::Guest => {}
        }
    }

    fn extend(&mut self, batch: Self) {
        match (self, batch) {
            (Self::Resources(resources), Self::Resources(batch)) => {
                let before = resources.items.len();
                let filtered = batch.items.is_empty();
                resources.extend(batch.items);
                let overlapping = match (&batch.next, resources.overlap_until) {
                    (Append::Ready(after), Some(until)) if *after <= until => {
                        if *after == until {
                            resources.overlap_until = None;
                        }
                        true
                    }
                    _ => {
                        resources.overlap_until = None;
                        false
                    }
                };
                resources.next = if !filtered && !overlapping && before == resources.items.len() {
                    Append::Finished
                } else {
                    batch.next
                };
            }
            (Self::Entries { items, next }, Self::Entries { items: more, next: after }) => {
                if items.len() >= more.len()
                    && items[items.len() - more.len()..]
                        .iter()
                        .zip(&more)
                        .all(|(a, b)| a.link.is_some() && a.title == b.title && a.link == b.link)
                {
                    *next = Append::Finished;
                } else {
                    items.extend(more);
                    *next = after;
                }
            }
            _ => unreachable!(),
        }
    }
}

impl Source {
    pub(super) fn resources(
        &self,
        api: &Application,
        page: Option<NonZeroU64>,
        reverse: bool,
        cookie: Option<&HeaderValue>,
    ) -> Result<(Resources, Option<Folder>), RequestError> {
        self.resource_batch(page, reverse, |page| self.fetch(api, page, cookie))
    }

    fn resource_batch(
        &self,
        page: Option<NonZeroU64>,
        reverse: bool,
        fetch: impl Fn(u64) -> Result<FavoritePage, RequestError>,
    ) -> Result<(Resources, Option<Folder>), RequestError> {
        let (number, data) = match page {
            None if reverse => FavoritePage::fetch_end(self.has_filtered_count(), fetch)?,
            _ => {
                let number = page.unwrap_or(NonZeroU64::MIN).get();
                (number, fetch(number)?)
            }
        };
        let number =
            NonZeroU64::new(number).ok_or_else(|| RequestError::Retryable("无效的收藏页码".into()))?;
        let mut data = if page.is_some() {
            data.page(number.get())
        } else {
            data
        };
        let next = if data.complete() || data.items.is_empty() {
            Append::Finished
        } else {
            Append::after(number, data.has_more, reverse)
        };
        self.filter_season(&mut data.items);
        if reverse {
            data.items.reverse();
        }
        let mut resources = Resources { next, ..Default::default() };
        resources.extend(data.items);
        Ok((resources, data.info))
    }
}

impl FavoritesView {
    pub(super) fn load_folder_head(
        &mut self,
        id: NonZeroU64,
        identity: Arc<VideoIdentity>,
        mode: LoadMode,
        background: bool,
        cx: &mut Context<Self>,
    ) {
        let api = ui_core::services::application(cx);
        let revision = self.revision;
        self.content_revision = api.favorites_revision();
        let reader = identity.clone();
        let task = cx.spawn(async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn_read(Priority::page(background), async move {
                    api.favorite_folder_head(&reader.account(), id, mode)
                })
                .await;
            let _ = view.update(cx, |view, cx| {
                if revision != AccountChanges::revision(cx, Purpose::Main) {
                    view.refresh_account(cx);
                    return;
                }
                view.data.cancel_refresh();
                if background
                    && (view.batch_selection.is_some()
                        || view.panel.is_some()
                        || view.work.is_some()
                        || view.scroll.offset().y != gpui_kit::Pixels::ZERO)
                {
                    cx.notify();
                    return;
                }
                match result {
                    Ok((page, stale)) => {
                        if let Some(directory) = &mut view.directory {
                            directory.loaded = Some(std::time::Instant::now());
                            if let Some((folder, offset)) = directory.restore_offset.take()
                                && folder == id
                            {
                                view.scroll
                                    .set_offset(gpui_kit::point(gpui_kit::px(0.), gpui_kit::px(offset)));
                            }
                        }
                        let next = Append::after(
                            NonZeroU64::MIN,
                            !page.complete && page.has_more && !page.items.is_empty(),
                            false,
                        );
                        let mut resources = Resources { next, ..Default::default() };
                        resources.extend(page.items);
                        view.details = CollectionDetails { info: page.info, ..Default::default() };
                        view.data = super::PageState::ready(Page::Resources(resources));
                        if stale {
                            view.load_folder_head(id, identity, LoadMode::Refresh, true, cx);
                        }
                    }
                    Err(
                        RequestError::Network(_)
                        | RequestError::Retryable(_)
                        | RequestError::Cooldown { .. },
                    ) if background => {
                        cx.emit(FavoritesEvent::RefreshFailed("刷新失败，已保留上次的收藏"));
                    }
                    Err(error) => view.data = super::PageState::Failed(error),
                }
                cx.notify();
            });
        });
        if background && let super::PageState::Ready { refresh, .. } = &mut self.data {
            *refresh = Some(task);
        } else {
            self.data = super::PageState::Loading { _task: task };
        }
        cx.notify();
    }

    pub(super) fn append(&mut self, number: NonZeroU64, cx: &mut Context<Self>) {
        if self.panel.is_some() || self.busy() || self.refresh_account(cx) {
            return;
        }
        let source = self.source();
        let category = self.tab.category(self.follow, self.notes);
        let reverse = self.reversed();
        let Some(data) = self.data.page() else { return };
        if !matches!(data.next(), Append::Ready(page) | Append::Failed { page, .. } if *page == number) {
            return;
        }
        let api = ui_core::services::application(cx);
        self.data.cancel_refresh();
        let uid = self.uid;
        let revision = self.revision;
        let task = cx.spawn(async move |view, cx| {
            let request = cx
                .background_executor()
                .spawn(async move {
                    let identity = VideoIdentity::selected(&api)?;
                    let account = identity.as_ref().map(VideoIdentity::account);
                    if account.as_ref().map(|account| account.mid) != uid {
                        return Err(RequestError::Unavailable("主账号已切换".into()));
                    }
                    if let (Some(category), Some(account)) = (category, account.as_ref()) {
                        return Page::category(&api, account, category, number);
                    }
                    let source =
                        source.ok_or_else(|| RequestError::Unavailable("收藏夹不可用".into()))?;
                    let (batch, _) = source.resources(
                        &api,
                        Some(number),
                        reverse,
                        account.map(|account| account.cookie),
                    )?;
                    Ok(Page::Resources(batch))
                })
                .await;
            let _ = view.update(cx, |view, cx| {
                if revision != AccountChanges::revision(cx, Purpose::Main) {
                    view.refresh_account(cx);
                    return;
                }
                if let Some(data) = view.data.page_mut() {
                    match request {
                        Ok(batch) => data.extend(batch),
                        Err(error) => data.set_next(Append::Failed { page: number, error }),
                    }
                    cx.notify();
                }
            });
        });
        if let Some(data) = self.data.page_mut() {
            data.set_next(Append::Loading { page: number, _task: task });
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn response(first: u64, last: u64, more: bool) -> FavoritePage {
        FavoritePage {
            complete: false,
            total: Some(43),
            info: None,
            has_more: more,
            items: (first..=last)
                .map(|number| FavoriteResource {
                    id: Some(ResourceId::video(NonZeroU64::new(number).unwrap())),
                    title: format!("Rust {number}"),
                    owner_id: None,
                    subtitle: String::new(),
                    cover: None,
                    target: None,
                    duration: None,
                    added_at: None,
                    views: None,
                })
                .collect(),
        }
    }

    #[test]
    fn stale_folders_reopen_with_their_own_items_and_cursor_only_for_the_original_account() {
        let store = ui_core::snapshot::fixtures::Snapshots::stale();
        let uid = NonZeroU64::MIN;
        let id = NonZeroU64::new(2).unwrap();
        let snapshot = snapshots::favorite_page(uid, id);
        snapshot.write(&store, &response(1, 20, true));
        let (cached, fetch) = LoadMode::Open.plan(|| snapshot.read(&store));
        let page = cached.unwrap();
        assert!(fetch && page.has_more);
        assert_eq!(page.items[19].id, Some(ResourceId::video(NonZeroU64::new(20).unwrap())));
        assert!(snapshots::favorite_page(id, id).read(&store).into_value().is_none());
        assert!(snapshots::favorite_page(uid, uid).read(&store).into_value().is_none());
        snapshot.remove(&store);
        assert!(snapshot.read(&store).into_value().is_none());
    }

    #[test]
    fn folder_appends_all_43_in_both_orders_and_stops() {
        let source = Source::Favorites(
            FavoriteScope::Folder(NonZeroU64::MIN),
            String::new(),
            FavoriteOrder::Added,
        );
        for reverse in [false, true] {
            let get = |number| {
                let (items, _) = source
                    .resource_batch(number, reverse, |number| {
                        Ok(match number {
                            1 => response(1, 20, true),
                            2 => response(21, 40, true),
                            3 => response(41, 43, false),
                            _ => panic!("unexpected page {number}"),
                        })
                    })
                    .unwrap();
                Page::Resources(items)
            };
            let mut page = get(None);
            for expected in [2, if reverse { 1 } else { 3 }] {
                let Append::Ready(next) = *page.next() else {
                    panic!()
                };
                assert_eq!(next.get(), expected);
                page.extend(get(Some(next)));
            }
            assert!(matches!(page.next(), Append::Finished));
            let Page::Resources(data) = page else { panic!() };
            let mut ids = data
                .items
                .iter()
                .map(|item| item.id.unwrap().id.get())
                .collect::<Vec<_>>();
            if reverse {
                ids.reverse();
            }
            assert_eq!(ids, (1..=43).collect::<Vec<_>>());
        }
    }

    #[test]
    fn complete_seasons_filter_once_and_keep_reverse_order() {
        let source = Source::SubscribedSeason(NonZeroU64::MIN, "rust 4".into());
        let (batch, _) = source
            .resource_batch(None, true, |number| {
                assert_eq!(number, 1);
                Ok(FavoritePage { complete: true, ..response(1, 43, true) })
            })
            .unwrap();
        assert!(matches!(batch.next, Append::Finished));
        assert_eq!(
            batch
                .items
                .iter()
                .map(|item| item.id.unwrap().id.get())
                .collect::<Vec<_>>(),
            [43, 42, 41, 40, 4]
        );
    }

    #[test]
    fn overlapping_pages_keep_positions_and_a_repeated_page_stops() {
        let source = Source::SubscribedSeason(NonZeroU64::MIN, String::new());
        let get = |first, last| {
            Page::Resources(
                source
                    .resource_batch(None, false, |_| Ok(response(first, last, true)))
                    .unwrap()
                    .0,
            )
        };
        let mut page = get(1, 20);
        page.extend(get(19, 38));
        assert!(matches!(page.next(), Append::Ready(_)));
        page.extend(get(19, 38));
        assert!(matches!(page.next(), Append::Finished));
        let Page::Resources(data) = page else { panic!() };
        assert_eq!(data.items.len(), 38);
        assert_eq!(data.positions[&ResourceId::video(NonZeroU64::new(20).unwrap())], 19);
        assert_eq!(data.items[20].id.unwrap().id.get(), 21);
    }

    fn server_page(items: &[u64], number: u64) -> FavoritePage {
        let start = ((number - 1) * PAGE_SIZE) as usize;
        let end = (start + PAGE_SIZE as usize).min(items.len());
        let slice = if start < items.len() {
            &items[start..end]
        } else {
            &[]
        };
        FavoritePage {
            complete: false,
            total: Some(items.len() as u64),
            info: None,
            has_more: end < items.len(),
            items: slice
                .iter()
                .map(|&id| FavoriteResource {
                    id: Some(ResourceId::video(NonZeroU64::new(id).unwrap())),
                    title: format!("Rust {id}"),
                    owner_id: None,
                    subtitle: String::new(),
                    cover: None,
                    target: None,
                    duration: None,
                    added_at: None,
                    views: None,
                })
                .collect(),
        }
    }

    #[test]
    fn in_place_removal_rewinds_forward_pagination_and_keeps_boundary_items() {
        let source = Source::Favorites(
            FavoriteScope::Folder(NonZeroU64::MIN),
            String::new(),
            FavoriteOrder::Added,
        );
        let mut server: Vec<u64> = (1..=45).collect();
        let fetch = |server: &[u64], number: Option<NonZeroU64>| {
            Page::Resources(
                source
                    .resource_batch(number, false, |pn| Ok(server_page(server, pn)))
                    .unwrap()
                    .0,
            )
        };
        let mut page = fetch(&server, None);
        let Append::Ready(next) = *page.next() else {
            panic!()
        };
        assert_eq!(next.get(), 2);
        page.extend(fetch(&server, Some(next)));
        assert!(matches!(page.next(), Append::Ready(n) if n.get() == 3));

        let removed_ids = [15, 22, 39].map(|id| ResourceId::video(NonZeroU64::new(id).unwrap()));
        server.retain(|id| ![15, 22, 39].contains(id));
        let Page::Resources(resources) = &mut page else {
            panic!()
        };
        let removed = resources.remove(&removed_ids, false);
        assert_eq!(removed.len(), 3);
        assert_eq!(resources.items.len(), 37);
        assert!(matches!(resources.next, Append::Ready(n) if n.get() == 2));
        assert_eq!(resources.positions[&ResourceId::video(NonZeroU64::new(40).unwrap())], 36);

        while let Append::Ready(number) = *page.next() {
            page.extend(fetch(&server, Some(number)));
        }
        assert!(matches!(page.next(), Append::Finished));
        let Page::Resources(data) = page else { panic!() };
        let ids: Vec<u64> = data.items.iter().map(|item| item.id.unwrap().id.get()).collect();
        assert_eq!(ids, server);
    }

    #[test]
    fn in_place_removal_then_restore_advances_past_overlapping_page() {
        let source = Source::Favorites(
            FavoriteScope::Folder(NonZeroU64::MIN),
            String::new(),
            FavoriteOrder::Added,
        );
        let server: Vec<u64> = (1..=25).collect();
        let fetch = |number: Option<NonZeroU64>| {
            Page::Resources(
                source
                    .resource_batch(number, false, |pn| Ok(server_page(&server, pn)))
                    .unwrap()
                    .0,
            )
        };
        let mut page = fetch(None);
        let id = ResourceId::video(NonZeroU64::new(5).unwrap());
        let Page::Resources(resources) = &mut page else {
            panic!()
        };
        let removed = resources.remove(&[id], false);
        assert_eq!(removed.len(), 1);
        assert!(matches!(resources.next, Append::Ready(n) if n.get() == 1));
        let (index, item) = removed.into_iter().next().unwrap();
        assert!(resources.restore(index, item));
        assert_eq!(resources.items.len(), 20);
        assert_eq!(resources.positions[&id], 4);

        let Append::Ready(first_retry) = *page.next() else {
            panic!()
        };
        assert_eq!(first_retry.get(), 1);
        page.extend(fetch(Some(first_retry)));
        let Append::Ready(second) = *page.next() else {
            panic!()
        };
        assert_eq!(second.get(), 2);
        page.extend(fetch(Some(second)));
        assert!(matches!(page.next(), Append::Finished));
        let Page::Resources(data) = page else { panic!() };
        assert_eq!(data.items.len(), 25);
    }

    #[test]
    fn in_place_removal_in_reverse_order_keeps_next_page_and_positions() {
        let source = Source::Favorites(
            FavoriteScope::Folder(NonZeroU64::MIN),
            String::new(),
            FavoriteOrder::Added,
        );
        let server: Vec<u64> = (1..=45).collect();
        let mut page = Page::Resources(
            source
                .resource_batch(None, true, |pn| Ok(server_page(&server, pn)))
                .unwrap()
                .0,
        );
        let Page::Resources(resources) = &mut page else {
            panic!()
        };
        assert!(matches!(resources.next, Append::Ready(n) if n.get() == 2));
        let removed = resources.remove(&[ResourceId::video(NonZeroU64::new(43).unwrap())], true);
        assert_eq!(removed.len(), 1);
        assert!(matches!(resources.next, Append::Ready(n) if n.get() == 2));
        assert_eq!(resources.positions[&ResourceId::video(NonZeroU64::new(41).unwrap())], 3);
    }
}
