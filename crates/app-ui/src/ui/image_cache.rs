use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
    time::{Duration, Instant},
};

use gpui_kit::{App, AppContext, Asset, Entity, EntityId, Global, RenderImage, Window, WindowId};

use super::{CoverImage, CoverSource, CoverVariant};
use crate::{
    comments::pictures::{ThumbnailAsset, ThumbnailSource},
    navigation::{Destination, Page, Route, VisitKey},
};

const INACTIVE_BYTES: usize = 10 * 1024 * 1024;
const MAX_PENDING: usize = 16;
const MAX_FAILURES: usize = 64;
const RETRY_DELAY: Duration = Duration::from_secs(30);

#[derive(Clone, PartialEq, Eq, Hash)]
pub(crate) enum ImageKey {
    Cover(CoverSource),
    Thumbnail(ThumbnailSource),
}

pub(crate) trait PageImage: Asset {
    fn key(source: &Self::Source) -> ImageKey;
    fn image(output: &Self::Output) -> Option<&Arc<RenderImage>>;
}

impl ImageKey {
    fn dispose(self, cx: &mut App, window: Option<&mut Window>) {
        fn dispose<A: PageImage>(source: &A::Source, cx: &mut App, window: Option<&mut Window>) {
            let output = cx.peek_asset::<A>(source);
            cx.remove_asset::<A>(source);
            if let Some(image) = output.as_ref().and_then(A::image) {
                cx.drop_image(image.clone(), window);
            }
        }
        match self {
            Self::Cover(source) => dispose::<CoverImage>(&source, cx, window),
            Self::Thumbnail(source) => dispose::<ThumbnailAsset>(&source, cx, window),
        }
    }
}

#[derive(Default)]
struct WindowClaims {
    visit: Option<u64>,
    images: HashSet<ImageKey>,
    waiting: HashSet<EntityId>,
}

#[derive(Clone, Copy)]
pub(crate) enum ImageClaimScope {
    Visit,
    Frame,
}

impl ImageClaimScope {
    pub(crate) fn for_route(route: &Route) -> Self {
        match route {
            Route::Dynamics { .. }
            | Route::List(
                Page::Section(Destination::Live | Destination::Anime | Destination::Film),
                _,
            ) => Self::Frame,
            _ => Self::Visit,
        }
    }
}

enum ClaimChange {
    None,
    NewVisit,
    PreviousFrame(HashSet<ImageKey>),
}

impl WindowClaims {
    fn begin_frame(&mut self, visit: u64, scope: ImageClaimScope) -> ClaimChange {
        if self.visit != Some(visit) {
            self.visit = Some(visit);
            self.images.clear();
            self.waiting.clear();
            ClaimChange::NewVisit
        } else if matches!(scope, ImageClaimScope::Frame) && !self.images.is_empty() {
            ClaimChange::PreviousFrame(std::mem::take(&mut self.images))
        } else {
            ClaimChange::None
        }
    }
}

enum Status {
    Pending,
    Ready(usize),
    Failed,
}

struct Entry {
    status: Status,
    used: Instant,
    scene_read: Entity<()>,
    last_visit: Option<VisitKey>,
}

#[derive(Default)]
pub(crate) struct ImageCache {
    windows: HashMap<WindowId, WindowClaims>,
    entries: HashMap<ImageKey, Entry>,
    pending: usize,
    collect_scheduled: bool,
}

impl Global for ImageCache {}

impl ImageCache {
    pub(super) fn decoded_bytes(cx: &App) -> u64 {
        cx.try_global::<Self>().map_or(0, |cache| {
            cache
                .entries
                .values()
                .filter_map(|entry| match entry.status {
                    Status::Ready(bytes) => Some(bytes as u64),
                    Status::Pending | Status::Failed => None,
                })
                .sum()
        })
    }

    fn ensure(cx: &mut App) {
        if !cx.has_global::<Self>() {
            cx.set_global(Self::default());
            cx.on_window_closed(|cx, window| {
                cx.global_mut::<Self>().windows.remove(&window);
                Self::trim(cx, None, true);
            })
            .detach();
        }
    }

    pub(crate) fn use_image<A: PageImage>(
        source: &A::Source,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<A::Output> {
        Self::ensure(cx);
        let key = A::key(source);
        let id = window.window_handle().window_id();
        if !Self::ensure_started::<A>(source, &key, cx) {
            cx.global_mut::<Self>()
                .windows
                .entry(id)
                .or_default()
                .waiting
                .insert(window.current_view());
            return None;
        }
        Self::claim(&key, id, cx);
        window.use_asset::<A>(source, cx)
    }

    pub(super) fn warm<A: PageImage>(source: &A::Source, cx: &mut App) {
        Self::ensure(cx);
        Self::ensure_started::<A>(source, &A::key(source), cx);
    }

    pub(super) fn related_preview(
        requested: &CoverSource,
        window: &Window,
        cx: &mut App,
    ) -> Option<Arc<RenderImage>> {
        let source = cx
            .global::<Self>()
            .entries
            .iter()
            .filter_map(|(key, entry)| {
                let ImageKey::Cover(source) = key else {
                    return None;
                };
                if source.url != requested.url || source.variant == requested.variant {
                    return None;
                }
                let CoverVariant::RelatedTile(size) = source.variant else {
                    return None;
                };
                matches!(entry.status, Status::Ready(_)).then_some((size.width, source))
            })
            .max_by_key(|(width, _)| *width)?
            .1
            .clone();
        let image = cx.peek_asset::<CoverImage>(&source).flatten()?;
        Self::claim(
            &ImageKey::Cover(source),
            window.window_handle().window_id(),
            cx,
        );
        Some(image)
    }

    fn ensure_started<A: PageImage>(source: &A::Source, key: &ImageKey, cx: &mut App) -> bool {
        let now = Instant::now();
        let cache = cx.global::<Self>();
        let expired = match cache.entries.get(key) {
            Some(entry)
                if matches!(entry.status, Status::Failed)
                    && now.duration_since(entry.used) >= RETRY_DELAY =>
            {
                true
            }
            Some(_) => return true,
            None => false,
        };
        if cache.pending >= MAX_PENDING {
            return false;
        }
        if expired {
            Self::dispose(vec![key.clone()], cx, None);
        }
        let scene_read = cx.new(|_| ());
        let cache = cx.global_mut::<Self>();
        cache.entries.insert(
            key.clone(),
            Entry {
                status: Status::Pending,
                used: now,
                scene_read,
                last_visit: None,
            },
        );
        cache.pending += 1;
        let key = key.clone();
        cx.load_asset_with_completion::<A>(source, move |output, cx| {
            let bytes = A::image(output).map(|image| {
                (0..image.frame_count())
                    .filter_map(|index| image.as_bytes(index))
                    .map(<[u8]>::len)
                    .sum()
            });
            Self::loaded(&key, bytes, cx);
        });
        true
    }

    fn claim(key: &ImageKey, id: WindowId, cx: &mut App) {
        let cache = cx.global_mut::<Self>();
        let entry = cache.entries.get_mut(key).unwrap();
        if !matches!(entry.status, Status::Failed) {
            entry.used = Instant::now();
        }
        let scene_read = entry.scene_read.clone();
        let claims = cache.windows.entry(id).or_default();
        entry.last_visit = claims.visit.map(|visit| VisitKey {
            window: id,
            id: visit,
        });
        if !claims.images.contains(key) {
            claims.images.insert(key.clone());
        }
        scene_read.read(cx);
    }

    fn loaded(key: &ImageKey, bytes: Option<usize>, cx: &mut App) {
        let cache = cx.global_mut::<Self>();
        cache.pending -= 1;
        let claimed = cache
            .windows
            .values()
            .any(|claims| claims.images.contains(key));
        let entry = cache.entries.get_mut(key).unwrap();
        entry.status = bytes.map_or(Status::Failed, Status::Ready);
        if bytes.is_none() {
            entry.used = Instant::now();
        }
        Self::wake_waiting(cx);
        if !claimed || bytes.is_none() {
            cx.defer(|cx| Self::trim(cx, None, false));
        }
    }

    fn wake_waiting(cx: &mut App) {
        let cache = cx.global_mut::<Self>();
        let waiting: HashSet<_> = cache
            .windows
            .values_mut()
            .flat_map(|claims| claims.waiting.drain())
            .collect();
        for view in waiting {
            cx.notify(view);
        }
    }

    fn trim(cx: &mut App, window: Option<&mut Window>, cancel_inactive: bool) {
        let cache = cx.global::<Self>();
        let active = |key: &ImageKey, entry: &Entry| {
            cache
                .windows
                .values()
                .any(|claims| claims.images.contains(key))
                || cx.is_read_without_view(entry.scene_read.entity_id())
        };
        let mut evicted = Vec::new();
        let mut unused = Vec::new();
        let mut failures = Vec::new();
        for (key, entry) in &cache.entries {
            match entry.status {
                Status::Ready(bytes) if !active(key, entry) => {
                    unused.push((entry.used, bytes, key.clone()));
                }
                Status::Pending if cancel_inactive && !active(key, entry) => {
                    evicted.push(key.clone());
                }
                Status::Failed if !active(key, entry) => failures.push((entry.used, key.clone())),
                _ => {}
            }
        }
        evicted.extend(evict_lru(unused, INACTIVE_BYTES));
        failures.sort_unstable_by_key(|(used, _)| *used);
        let retain_from = failures.len().saturating_sub(MAX_FAILURES);
        evicted.extend(failures.into_iter().take(retain_from).map(|(_, key)| key));
        let freed_pixels = Self::dispose(evicted, cx, window);
        if freed_pixels && cancel_inactive {
            Self::schedule_collect(cx);
        }
    }

    fn dispose(keys: Vec<ImageKey>, cx: &mut App, mut window: Option<&mut Window>) -> bool {
        let mut freed_slot = false;
        let mut freed_pixels = false;
        for key in keys {
            let cache = cx.global_mut::<Self>();
            if let Some(entry) = cache.entries.remove(&key) {
                match entry.status {
                    Status::Pending => {
                        cache.pending -= 1;
                        freed_slot = true;
                    }
                    Status::Ready(bytes) => freed_pixels |= bytes != 0,
                    Status::Failed => {}
                }
            }
            for claims in cache.windows.values_mut() {
                claims.images.remove(&key);
            }
            key.dispose(cx, window.as_deref_mut());
        }
        if freed_slot {
            Self::wake_waiting(cx);
        }
        freed_pixels
    }

    pub(super) fn schedule_collect(cx: &mut App) {
        Self::ensure(cx);
        if !std::mem::replace(&mut cx.global_mut::<Self>().collect_scheduled, true) {
            cx.defer(|cx| {
                cx.global_mut::<Self>().collect_scheduled = false;
                memory_allocator::collect();
            });
        }
    }

    pub(super) fn clear(window: &mut Window, cx: &mut App) {
        if cx.has_global::<Self>() {
            let keys = cx.global::<Self>().entries.keys().cloned().collect();
            if Self::dispose(keys, cx, Some(window)) {
                Self::schedule_collect(cx);
            }
        }
    }
}

pub(crate) fn begin_image_cache_frame(
    window: &Window,
    visit: u64,
    scope: ImageClaimScope,
    cx: &mut App,
) {
    ImageCache::ensure(cx);
    let id = window.window_handle().window_id();
    let change = cx
        .global_mut::<ImageCache>()
        .windows
        .entry(id)
        .or_default()
        .begin_frame(visit, scope);
    match change {
        ClaimChange::None => {}
        ClaimChange::NewVisit => {
            window.defer(cx, |window, cx| ImageCache::trim(cx, Some(window), true));
        }
        ClaimChange::PreviousFrame(previous) => {
            window.defer(cx, move |window, cx| {
                if !previous.is_subset(&cx.global::<ImageCache>().windows[&id].images) {
                    ImageCache::trim(cx, Some(window), false);
                }
            });
        }
    }
}

pub(crate) fn release_visit_images(visit: VisitKey, cx: &mut App) {
    let Some(cache) = cx.try_global::<ImageCache>() else {
        return;
    };
    let keys = cache
        .entries
        .iter()
        .filter_map(|(key, entry)| {
            (entry.last_visit == Some(visit)
                && !cache
                    .windows
                    .values()
                    .any(|claims| claims.images.contains(key))
                && !cx.is_read_without_view(entry.scene_read.entity_id()))
            .then(|| key.clone())
        })
        .collect();
    if ImageCache::dispose(keys, cx, None) {
        ImageCache::schedule_collect(cx);
    }
}

fn evict_lru<K>(mut entries: Vec<(Instant, usize, K)>, budget: usize) -> impl Iterator<Item = K> {
    let mut bytes = entries.iter().map(|(_, bytes, _)| bytes).sum::<usize>();
    if bytes > budget {
        entries.sort_unstable_by_key(|(used, _, _)| *used);
    }
    entries
        .into_iter()
        .take_while(move |(_, size, _)| {
            let over_budget = bytes > budget;
            bytes -= size;
            over_budget
        })
        .map(|(_, _, key)| key)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evicts_oldest_inactive_images_until_the_shared_budget_fits() {
        let old = Instant::now();
        let newer = old + Duration::from_secs(1);
        let newest = newer + Duration::from_secs(1);
        let entries = vec![
            (newest, 7, "thumbnail"),
            (old, 4, "cover"),
            (newer, 6, "avatar"),
        ];
        assert_eq!(
            evict_lru(entries, 10).collect::<Vec<_>>(),
            ["cover", "avatar"]
        );
    }

    #[test]
    fn claims_persist_across_frames_but_not_visits_or_windows() {
        let key = ImageKey::Cover(CoverVariant::Thumbnail.source("shared"));
        let mut first = WindowClaims::default();
        let mut second = WindowClaims::default();
        first.begin_frame(2, ImageClaimScope::Visit);
        second.begin_frame(2, ImageClaimScope::Visit);
        first.images.insert(key.clone());
        second.images.insert(key.clone());
        assert!(matches!(
            first.begin_frame(2, ImageClaimScope::Visit),
            ClaimChange::None
        ));
        assert!(first.images.contains(&key));
        assert!(matches!(
            first.begin_frame(3, ImageClaimScope::Visit),
            ClaimChange::NewVisit
        ));
        assert!(!first.images.contains(&key));
        assert!(second.images.contains(&key));
    }

    #[test]
    fn scrolling_browse_routes_reclaim_old_covers_and_can_revisit_them() {
        use crate::{PageContent, PageState, navigation::HomeTab};
        use gpui_kit::ScrollHandle;

        for page in [
            Page::Section(Destination::Live),
            Page::Section(Destination::Anime),
            Page::Section(Destination::Film),
        ] {
            let route = PageState::list(page, ScrollHandle::new(), PageContent::Plain);
            let scope = ImageClaimScope::for_route(&route);
            let mut claims = WindowClaims::default();
            let keys: Vec<_> = (0..4096)
                .map(|i| ImageKey::Cover(CoverVariant::Thumbnail.source(&format!("cover-{i}"))))
                .collect();
            for start in (0..=keys.len() - 16).step_by(8).chain([0]) {
                claims.begin_frame(1, scope);
                claims
                    .images
                    .extend(keys[start..start + 16].iter().cloned());
                assert_eq!(claims.images.len(), 16);
                assert!(claims.images.contains(&keys[start]));
            }
            assert!(!claims.images.contains(keys.last().unwrap()));
        }
        let home = PageState::list(
            Page::Home(HomeTab::Recommend),
            ScrollHandle::new(),
            PageContent::Plain,
        );
        assert!(matches!(
            ImageClaimScope::for_route(&home),
            ImageClaimScope::Visit
        ));
    }

    #[test]
    fn frame_claims_release_images_that_scroll_out_of_the_viewport() {
        let first = ImageKey::Cover(CoverVariant::Thumbnail.source("first"));
        let second = ImageKey::Cover(CoverVariant::Thumbnail.source("second"));
        let mut claims = WindowClaims::default();
        claims.begin_frame(3, ImageClaimScope::Frame);
        claims.images.extend([first.clone(), second.clone()]);

        let ClaimChange::PreviousFrame(previous) = claims.begin_frame(3, ImageClaimScope::Frame)
        else {
            panic!("expected claims from the preceding frame");
        };
        claims.images.insert(second.clone());
        assert!(previous.difference(&claims.images).eq([&first]));
        assert!(claims.images.contains(&second));
    }
}
