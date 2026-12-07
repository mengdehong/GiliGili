use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
    time::{Duration, Instant},
};

use gpui_kit::{App, AppContext, Asset, Entity, EntityId, Global, RenderImage, Window, WindowId};

use super::{CoverImage, CoverSource, CoverVariant};
use crate::{
    comments::pictures::{ThumbnailAsset, ThumbnailSource},
    navigation::VisitKey,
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

impl WindowClaims {
    fn enter(&mut self, visit: u64) -> bool {
        if self.visit == Some(visit) {
            return false;
        }
        self.visit = Some(visit);
        self.images.clear();
        self.waiting.clear();
        true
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
        Self::dispose(evicted, cx, window);
    }

    fn dispose(keys: Vec<ImageKey>, cx: &mut App, mut window: Option<&mut Window>) {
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
        if freed_pixels && !std::mem::replace(&mut cx.global_mut::<Self>().collect_scheduled, true)
        {
            cx.defer(|cx| {
                cx.global_mut::<Self>().collect_scheduled = false;
                memory_allocator::collect();
            });
        }
    }

    pub(super) fn clear(window: &mut Window, cx: &mut App) {
        if cx.has_global::<Self>() {
            let keys = cx.global::<Self>().entries.keys().cloned().collect();
            Self::dispose(keys, cx, Some(window));
        }
    }
}

pub(crate) fn begin_image_cache_frame(window: &Window, visit: u64, cx: &mut App) {
    ImageCache::ensure(cx);
    let id = window.window_handle().window_id();
    if cx
        .global::<ImageCache>()
        .windows
        .get(&id)
        .is_some_and(|claims| claims.visit == Some(visit))
    {
        return;
    }
    let cache = cx.global_mut::<ImageCache>();
    if cache.windows.entry(id).or_default().enter(visit) {
        window.defer(cx, |window, cx| ImageCache::trim(cx, Some(window), true));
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
    ImageCache::dispose(keys, cx, None);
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
        first.enter(2);
        second.enter(2);
        first.images.insert(key.clone());
        second.images.insert(key.clone());
        assert!(!first.enter(2));
        assert!(first.images.contains(&key));
        assert!(first.enter(3));
        assert!(!first.images.contains(&key));
        assert!(second.images.contains(&key));
    }
}
