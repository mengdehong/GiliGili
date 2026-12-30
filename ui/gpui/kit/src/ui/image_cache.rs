use app_core::network::{Priority, ReadContext, ReadScope};
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
    time::Duration,
};

use ui_core::time::FrameInstant as Instant;

use gpui::BorrowAppContext;
use gpui_kit::{
    Bounds, Pixels, App, AppContext, Asset, Entity, EntityId, Global, RenderImage, Window, WindowId,
};

use super::image_policy::{
    Budget, ImageRetry, Motion, Uploads, Visibility, MAX_FAILURES, MAX_LOADS, MAX_LOADS_WHILE_WARMING,
};
use ui_core::services::CachePolicy;
use super::{CoverImage, CoverSource, CoverVariant, LocalImage, LocalImageSource, LocalStamp};
use crate::gallery::pictures::{ThumbnailAsset, ThumbnailSource};
use ui_core::navigation::VisitKey;

#[derive(Clone, PartialEq, Eq, Hash)]
pub(crate) enum ImageKey {
    Cover(CoverSource),
    Thumbnail(ThumbnailSource),
    Local(LocalImageSource),
}

pub(crate) trait PageImage: Asset {
    fn key(source: &Self::Source) -> ImageKey;
    fn image(output: &Self::Output) -> Option<&Arc<RenderImage>>;
}

impl ImageKey {
    fn pixels(&self, cx: &App) -> Option<Arc<RenderImage>> {
        match self {
            Self::Cover(source) => cx.peek_asset::<CoverImage>(source).flatten(),
            Self::Thumbnail(source) => cx
                .peek_asset::<ThumbnailAsset>(source)
                .flatten()
                .map(|p| p.image.clone()),
            Self::Local(source) => cx.peek_asset::<LocalImage>(source).and_then(|picture| picture.image),
        }
    }

    fn warm(&self, cx: &mut App) {
        match self {
            Self::Cover(source) => ImageCache::warm::<CoverImage>(source, cx),
            Self::Thumbnail(source) => ImageCache::warm::<ThumbnailAsset>(source, cx),
            Self::Local(source) => ImageCache::warm::<LocalImage>(source, cx),
        }
    }

    fn dispose(self, cx: &mut App, window: Option<&mut Window>) {
        let image = self.pixels(cx);
        match self {
            Self::Cover(source) => cx.remove_asset::<CoverImage>(&source),
            Self::Thumbnail(source) => cx.remove_asset::<ThumbnailAsset>(&source),
            Self::Local(source) => cx.remove_asset::<LocalImage>(&source),
        }
        if let Some(image) = image {
            cx.drop_image(image, window);
        }
    }
}

#[derive(Default)]
struct WindowClaims {
    visit: Option<u64>,
    frame_time: Option<Instant>,
    viewport_bytes: usize,
    resize_frame: Option<Instant>,
    nearby: Vec<(f32, ImageKey, usize)>,
    motion: Motion,
    uploads: Uploads,
    fast: bool,
    images: HashSet<ImageKey>,
    reads: HashMap<ImageKey, Entity<()>>,
    waiting: HashSet<EntityId>,
}

#[derive(Clone, Copy)]
pub enum ImageClaimScope {
    Visit,
    Frame,
}

enum ClaimChange {
    None,
    NewVisit(HashSet<ImageKey>),
    PreviousFrame(HashSet<ImageKey>),
}

impl WindowClaims {
    fn begin_frame(&mut self, visit: u64, _scope: ImageClaimScope) -> ClaimChange {
        if self.visit != Some(visit) {
            self.visit = Some(visit);
            self.nearby.clear();
            self.waiting.clear();
            ClaimChange::NewVisit(std::mem::take(&mut self.images))
        } else {
            let previous = std::mem::take(&mut self.images);
            if previous.is_empty() {
                ClaimChange::None
            } else {
                ClaimChange::PreviousFrame(previous)
            }
        }
    }

    fn observe(&mut self, key: &ImageKey, cx: &mut App) {
        if let Some(marker) = self.reads.get(key) {
            marker.read(cx);
        } else {
            let marker = cx.new(|_| ());
            marker.read(cx);
            self.reads.insert(key.clone(), marker);
        }
    }

    fn retain_cached_views(&mut self, cx: &App) {
        self.reads.retain(|key, marker| {
            if self.images.contains(key) {
                return true;
            }
            if cx.is_read_without_view(marker.entity_id()) {
                self.images.insert(key.clone());
                return true;
            }
            false
        });
    }
}

enum Status {
    Pending { scope: ReadScope, priority: Priority },
    Ready(usize),
    Failed(ImageRetry),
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
    variants: HashMap<Arc<str>, Vec<CoverVariant>>,
    pending: usize,
    collect_scheduled: bool,
    local_checks: HashMap<LocalImageSource, (EntityId, Option<LocalStamp>)>,
    checking_local: bool,
    gpu_pressure: bool,
    #[cfg(target_os = "macos")]
    last_sample: Option<Instant>,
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
                    Status::Pending { .. } | Status::Failed(_) => None,
                })
                .sum()
        })
    }

    fn ensure(cx: &mut App) {
        if !cx.has_global::<Self>() {
            cx.set_global(Self::default());
            cx.observe_global::<ui_core::services::ReclaimCaches>(Self::reclaim)
                .detach();
            cx.on_window_closed(|cx, window| {
                cx.global_mut::<Self>().windows.remove(&window);
                Self::trim(cx, None, true);
            })
            .detach();
        }
    }

    fn reclaim(cx: &mut App) {
        for claims in cx.global_mut::<Self>().windows.values_mut() {
            claims.nearby.clear();
        }
        Self::trim_to(cx, None, true, 0);
        super::feed_cover::reclaim(cx);
        super::link_preview::clear(cx);
        Self::schedule_collect(cx);
    }

    pub(super) fn motion(window: &Window, cx: &App) -> Motion {
        cx.try_global::<Self>()
            .and_then(|cache| cache.windows.get(&window.window_handle().window_id()))
            .map_or_default(|claims| claims.motion)
    }

    pub(super) fn set_motion(motion: Motion, window: &Window, cx: &mut App) -> Motion {
        let claims = cx
            .global_mut::<Self>()
            .windows
            .entry(window.window_handle().window_id())
            .or_default();
        claims.fast |= motion.fast();
        std::mem::replace(&mut claims.motion, motion)
    }

    pub(crate) fn paint(
        bounds: Bounds<Pixels>,
        image_bounds: Bounds<Pixels>,
        radius: Pixels,
        image: Arc<RenderImage>,
        window: &mut Window,
        cx: &mut App,
    ) {
        if bounds.intersects(&window.content_mask().bounds)
            && let Some(image) = Self::for_paint(image, window, cx, |_, _| None)
        {
            let _ = window.paint_image(bounds, image_bounds, radius.into(), image, 0, false);
        }
    }

    pub(super) fn for_paint(
        image: Arc<RenderImage>,
        window: &Window,
        cx: &mut App,
        fallback: impl FnOnce(&Uploads, &mut App) -> Option<Arc<RenderImage>>,
    ) -> Option<Arc<RenderImage>> {
        Self::ensure(cx);
        cx.update_global::<Self, _>(|cache, cx| {
            let claims = cache.windows.entry(window.window_handle().window_id()).or_default();
            let frame = window.frame_time();
            let busy = claims.fast || frame.elapsed() >= Duration::from_millis(6);
            let id = image.id;
            let resizing = claims.resize_frame == Some(frame);
            let selected = claims.uploads.select(image, frame, busy, resizing, fallback, cx);
            if selected.as_ref().is_none_or(|image| image.id != id)
                && claims.uploads.redraws.insert(window.current_view())
            {
                window.request_animation_frame();
            }
            selected
        })
    }

    pub(super) fn pressured(cx: &App) -> bool {
        CachePolicy::constrained(cx) || cx.try_global::<Self>().is_some_and(|cache| cache.gpu_pressure)
    }

    #[cfg(target_os = "macos")]
    fn sample_gpu(now: Instant, cx: &mut App) {
        let cache = cx.global_mut::<Self>();
        if cache
            .last_sample
            .is_some_and(|last| now.saturating_duration_since(last) < Duration::from_millis(500))
        {
            return;
        }
        cache.last_sample = Some(now);
        let was_elevated = cache.gpu_pressure;
        cache.gpu_pressure = platform::memory_pressure::gpu_elevated(was_elevated);
        if cache.gpu_pressure && !was_elevated {
            cx.defer(Self::reclaim);
        }
    }

    pub(super) fn budget(cx: &App) -> Budget {
        let bytes = cx.try_global::<Self>().map_or(0, |cache| {
            cache
                .windows
                .values()
                .fold(0usize, |sum, window| sum.saturating_add(window.viewport_bytes))
        });
        Budget::new(bytes, Self::pressured(cx))
    }

    pub(crate) fn visible<A: PageImage>(
        source: &A::Source,
        bounds: Bounds<Pixels>,
        window: &Window,
        cx: &mut App,
    ) -> bool {
        match Visibility::for_window(bounds, window, cx) {
            Visibility::Visible => return true,
            Visibility::Nearby(distance) => {
                let size =
                    super::cover_size(bounds.size.width, bounds.size.height, window.scale_factor());
                Self::nearby(A::key(source), distance, size.rgba_bytes(), window, cx);
            }
            Visibility::Distant => {}
        }
        false
    }

    pub(super) fn nearby(key: ImageKey, distance: f32, bytes: usize, window: &Window, cx: &mut App) {
        if Self::pressured(cx) || Self::motion(window, cx).fast() {
            return;
        }
        Self::ensure(cx);
        let id = window.window_handle().window_id();
        let nearby = &mut cx.global_mut::<Self>().windows.entry(id).or_default().nearby;
        nearby.push((distance, key, bytes));
        if nearby.len() == 1 {
            window.defer(cx, move |_, cx| Self::preload(id, cx));
        }
    }

    fn preload(id: WindowId, cx: &mut App) {
        let Some(claims) = cx.global_mut::<Self>().windows.get_mut(&id) else {
            return;
        };
        let mut queue = std::mem::take(&mut claims.nearby);
        queue.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut remaining = Self::budget(cx).inactive;
        let mut seen = HashSet::new();
        for (_, key, bytes) in queue {
            let cache = cx.global::<Self>();
            if cache.pending >= MAX_LOADS_WHILE_WARMING {
                break;
            }
            if bytes > remaining || !seen.insert(key.clone()) {
                continue;
            }
            remaining -= bytes;
            if !cache.entries.contains_key(&key) {
                key.warm(cx);
            }
        }
    }

    pub fn use_image<A: PageImage>(
        source: &A::Source,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<A::Output> {
        Self::ensure(cx);
        let id = window.window_handle().window_id();
        let needs_frame = cx
            .global::<Self>()
            .windows
            .get(&id)
            .and_then(|claims| claims.frame_time)
            != Some(window.frame_time());
        if needs_frame {
            let visit = cx
                .global::<Self>()
                .windows
                .get(&id)
                .and_then(|claims| claims.visit)
                .unwrap_or(0);
            begin_image_cache_frame(window, visit, ImageClaimScope::Frame, cx);
        }
        let key = A::key(source);
        if !Self::ensure_started::<A>(source, &key, Priority::Cover, cx) {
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
        let cache = cx.global::<Self>();
        if !Self::pressured(cx)
            && cache.pending < MAX_LOADS_WHILE_WARMING
            && cache.windows.values().all(|window| window.waiting.is_empty())
        {
            Self::ensure_started::<A>(source, &A::key(source), Priority::Background, cx);
        }
    }

    pub(super) fn cover(
        requested: &CoverSource,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Arc<RenderImage>> {
        Self::ensure(cx);
        let cache = cx.global::<Self>();
        let variants = cache
            .variants
            .get(&requested.url)
            .map(Vec::as_slice)
            .unwrap_or_default();
        let mut load = requested.clone();
        let mut preview = None;
        let mut best_width = 0;
        for &variant in variants {
            if variant == requested.variant {
                continue;
            }
            let Some((size, target)) = (match (variant, requested.variant) {
                (CoverVariant::Contained(size), CoverVariant::Contained(target))
                | (CoverVariant::TopCropped(size), CoverVariant::TopCropped(target)) => {
                    Some((size, target))
                }
                _ => None,
            }) else {
                continue;
            };
            let source = CoverSource { url: requested.url.clone(), variant };
            let key = ImageKey::Cover(source.clone());
            match cache.entries.get(&key).map(|entry| &entry.status) {
                Some(Status::Ready(_)) if size.satisfies(target) => {
                    return Self::use_image::<CoverImage>(&source, window, cx).flatten();
                }
                Some(Status::Ready(_)) if size.width.get() > best_width => {
                    preview = Some(source);
                    best_width = size.width.get();
                }
                Some(Status::Pending { .. }) if !variants.contains(&requested.variant) => {
                    load = source;
                }
                _ => {}
            }
        }
        if let Some(Some(image)) = Self::use_image::<CoverImage>(&load, window, cx) {
            return Some(image);
        }
        let source = preview?;
        let image = cx.peek_asset::<CoverImage>(&source).flatten()?;
        Self::claim(&ImageKey::Cover(source), window.window_handle().window_id(), cx);
        Some(image)
    }

    pub(crate) fn read_context(key: &ImageKey, cx: &App) -> ReadContext {
        match cx
            .try_global::<Self>()
            .and_then(|cache| cache.entries.get(key))
            .map(|entry| &entry.status)
        {
            Some(Status::Pending { scope, priority }) => scope.context(*priority),
            _ => ReadContext::current(),
        }
    }

    fn ensure_started<A: PageImage>(
        source: &A::Source,
        key: &ImageKey,
        priority: Priority,
        cx: &mut App,
    ) -> bool {
        let now = Instant::now();
        let cache = cx.global::<Self>();
        let previous = match cache.entries.get(key).map(|entry| &entry.status) {
            Some(Status::Failed(retry)) if now >= retry.at => Some(*retry),
            Some(_) => return true,
            None => None,
        };
        if cache.pending >= MAX_LOADS {
            return false;
        }
        if previous.is_some() {
            Self::dispose(vec![key.clone()], cx, None);
        }
        let scene_read = cx.new(|_| ());
        let load_id = scene_read.entity_id();
        let cache = cx.global_mut::<Self>();
        cache.entries.insert(
            key.clone(),
            Entry {
                status: Status::Pending { scope: ReadScope::default(), priority },
                used: now,
                scene_read,
                last_visit: None,
            },
        );
        if let ImageKey::Cover(source) = key
            && matches!(source.variant, CoverVariant::Contained(_) | CoverVariant::TopCropped(_))
        {
            cache
                .variants
                .entry(source.url.clone())
                .or_default()
                .push(source.variant);
        }
        cache.pending += 1;
        let key = key.clone();
        cx.load_asset_with_completion::<A>(source, move |output, cx| {
            let bytes = A::image(output).map(|image| {
                (0..image.frame_count())
                    .filter_map(|index| image.as_bytes(index))
                    .map(<[u8]>::len)
                    .sum()
            });
            Self::loaded(&key, load_id, bytes, previous, cx);
        });
        true
    }

    fn claim(key: &ImageKey, id: WindowId, cx: &mut App) {
        cx.update_global::<Self, _>(|cache, cx| {
            let Some(entry) = cache.entries.get_mut(key) else {
                return;
            };
            if let Status::Pending { scope, priority } = &mut entry.status
                && *priority == Priority::Background
            {
                *priority = Priority::Cover;
                scope.promote(Priority::Cover);
            }
            if !matches!(entry.status, Status::Failed(_)) {
                entry.used = Instant::now();
            }
            let scene_read = entry.scene_read.clone();
            let claims = cache.windows.entry(id).or_default();
            entry.last_visit = claims.visit.map(|visit| VisitKey { window: id, id: visit });
            if !claims.images.contains(key) {
                claims.images.insert(key.clone());
            }
            claims.observe(key, cx);
            scene_read.read(cx);
        });
    }

    fn loaded(
        key: &ImageKey,
        load_id: EntityId,
        bytes: Option<usize>,
        previous: Option<ImageRetry>,
        cx: &mut App,
    ) {
        let cache = cx.global_mut::<Self>();
        let Some(entry) = cache.entries.get_mut(key) else {
            return;
        };
        if entry.scene_read.entity_id() != load_id || !matches!(entry.status, Status::Pending { .. }) {
            return;
        }
        cache.pending -= 1;
        let claimed = cache.windows.values().any(|claims| claims.images.contains(key));
        entry.status = match bytes {
            Some(bytes) => Status::Ready(bytes),
            None => {
                entry.used = Instant::now();
                Status::Failed(ImageRetry::failed(entry.used, previous))
            }
        };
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
        let budget = Self::budget(cx).inactive;
        Self::trim_to(cx, window, cancel_inactive, budget);
    }

    fn trim_to(
        cx: &mut App,
        window: Option<&mut Window>,
        cancel_inactive: bool,
        inactive_budget: usize,
    ) {
        let cache = cx.global::<Self>();
        let active = |key: &ImageKey, entry: &Entry| {
            cache.windows.values().any(|claims| claims.images.contains(key))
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
                Status::Pending { .. } if cancel_inactive && !active(key, entry) => {
                    evicted.push(key.clone());
                }
                Status::Failed(_) if !active(key, entry) => failures.push((entry.used, key.clone())),
                _ => {}
            }
        }
        evicted.extend(evict_lru(unused, inactive_budget));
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
            if let ImageKey::Local(source) = &key {
                cache.local_checks.remove(source);
            }
            if let Some(entry) = cache.entries.remove(&key) {
                match entry.status {
                    Status::Pending { .. } => {
                        cache.pending -= 1;
                        freed_slot = true;
                    }
                    Status::Ready(bytes) => freed_pixels |= bytes != 0,
                    Status::Failed(_) => {}
                }
                if let ImageKey::Cover(source) = &key
                    && let Some(variants) = cache.variants.get_mut(&source.url)
                {
                    variants.retain(|variant| *variant != source.variant);
                    if variants.is_empty() {
                        cache.variants.remove(&source.url);
                    }
                }
            }
            for claims in cache.windows.values_mut() {
                claims.images.remove(&key);
                claims.reads.remove(&key);
            }
            key.dispose(cx, window.as_deref_mut());
        }
        if freed_slot {
            Self::wake_waiting(cx);
        }
        freed_pixels
    }

    pub(super) fn check_local(source: &LocalImageSource, stamp: Option<LocalStamp>, cx: &mut App) {
        let cache = cx.global_mut::<Self>();
        let Some(entry) = cache.entries.get(&ImageKey::Local(source.clone())) else {
            return;
        };
        cache
            .local_checks
            .insert(source.clone(), (entry.scene_read.entity_id(), stamp));
        Self::schedule_local_checks(cx);
    }

    fn schedule_local_checks(cx: &mut App) {
        let cache = cx.global_mut::<Self>();
        if cache.checking_local || cache.local_checks.is_empty() {
            return;
        }
        cache.checking_local = true;
        cx.spawn(async move |cx| {
            cx.background_executor().timer(Duration::from_secs(1)).await;
            let checks = cx.update(|cx| std::mem::take(&mut cx.global_mut::<Self>().local_checks));
            let changed = cx
                .background_executor()
                .spawn(async move {
                    checks
                        .into_iter()
                        .filter_map(|(source, (id, stamp))| {
                            let current =
                                std::fs::metadata(&source.path).ok().and_then(LocalStamp::from_metadata);
                            (current != stamp).then_some((ImageKey::Local(source), id))
                        })
                        .collect::<Vec<_>>()
                })
                .await;
            cx.update(|cx| {
                let cache = cx.global_mut::<Self>();
                cache.checking_local = false;
                let keys: Vec<_> = changed
                    .into_iter()
                    .filter_map(|(key, id)| {
                        let entry = cache.entries.get(&key)?;
                        (entry.scene_read.entity_id() == id).then_some(key)
                    })
                    .collect();
                if !keys.is_empty() {
                    Self::dispose(keys, cx, None);
                    cx.refresh_windows();
                }
                Self::schedule_local_checks(cx);
            });
        })
        .detach();
    }

    pub(super) fn schedule_collect(cx: &mut App) {
        Self::ensure(cx);
        if !std::mem::replace(&mut cx.global_mut::<Self>().collect_scheduled, true) {
            cx.spawn(async move |cx| {
                cx.background_executor()
                    .spawn_with_priority(gpui::Priority::Low, async { memory_allocator::collect() })
                    .await;
                cx.update(|cx| cx.global_mut::<Self>().collect_scheduled = false);
            })
            .detach();
        }
    }

    pub(super) fn clear(window: &mut Window, cx: &mut App) {
        if cx.has_global::<Self>() {
            for window in cx.global_mut::<Self>().windows.values_mut() {
                window.nearby.clear();
            }
            let keys = cx.global::<Self>().entries.keys().cloned().collect();
            if Self::dispose(keys, cx, Some(window)) {
                Self::schedule_collect(cx);
            }
        }
    }
}

pub fn begin_image_cache_frame(window: &Window, visit: u64, scope: ImageClaimScope, cx: &mut App) {
    ImageCache::ensure(cx);
    #[cfg(target_os = "macos")]
    ImageCache::sample_gpu(window.frame_time(), cx);
    let id = window.window_handle().window_id();
    let claims = cx.global_mut::<ImageCache>().windows.entry(id).or_default();
    claims.frame_time = Some(window.frame_time());
    claims.fast = false;
    let bytes = Budget::viewport_bytes(window);
    let shrinking = bytes < claims.viewport_bytes;
    claims.resize_frame = (bytes != claims.viewport_bytes).then(|| window.frame_time());
    claims.viewport_bytes = bytes;
    let (previous, changed) = match claims.begin_frame(visit, scope) {
        ClaimChange::None if !shrinking => return,
        ClaimChange::None => (HashSet::new(), false),
        ClaimChange::NewVisit(previous) => (previous, true),
        ClaimChange::PreviousFrame(previous) => (previous, false),
    };
    window.defer(cx, move |window, cx| {
        let Some((released, fast)) = cx.update_global::<ImageCache, _>(|cache, cx| {
            let claims = cache.windows.get_mut(&id)?;
            claims.retain_cached_views(cx);
            let mut released = Vec::new();
            for key in previous {
                if !claims.images.contains(&key) {
                    released.push(key);
                }
            }
            Some((released, claims.fast))
        }) else {
            return;
        };
        let trim = shrinking || changed || !released.is_empty();
        for key in released {
            if let Some(image) = key.pixels(cx) {
                let _ = window.drop_image(image);
            }
        }
        if trim {
            ImageCache::trim(cx, Some(window), changed || fast);
        }
    });
}

pub fn release_visit_images(visit: VisitKey, cx: &mut App) {
    let Some(cache) = cx.try_global::<ImageCache>() else {
        return;
    };
    let keys = cache
        .entries
        .iter()
        .filter(|&(key, entry)| {
            entry.last_visit == Some(visit)
                && !cache.windows.values().any(|claims| claims.images.contains(key))
                && !cx.is_read_without_view(entry.scene_read.entity_id())
        })
        .map(|(key, _)| key.clone())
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
    fn resizing_and_scrolling_release_emotes_top_cropped_and_sized_images_each_frame() {
        let mut window = WindowClaims::default();
        window.begin_frame(1, ImageClaimScope::Visit);
        let emote = ImageKey::Cover(CoverVariant::Emote.source("emote"));
        let top = ImageKey::Cover(CoverVariant::TopCropped(app_core::CoverSize::VIDEO).source("tall"));
        for width in 1..20 {
            let size = super::super::cover_size(gpui_kit::px(width as f32), gpui_kit::px(80.), 2.);
            let art = ImageKey::Cover(CoverVariant::Contained(size).source("art"));
            window.images.extend([emote.clone(), top.clone(), art.clone()]);
            let ClaimChange::PreviousFrame(old) = window.begin_frame(1, ImageClaimScope::Visit) else {
                panic!("expected previous frame claims");
            };
            assert_eq!(old.len(), 3);
            assert!(old.contains(&emote));
            assert!(old.contains(&top));
            assert!(old.contains(&art));
            assert!(window.images.is_empty());
        }
    }

    #[test]
    fn evicts_oldest_inactive_images_until_the_shared_budget_fits() {
        let old = Instant::now();
        let newer = old + Duration::from_secs(1);
        let newest = newer + Duration::from_secs(1);
        let entries = vec![(newest, 7, "thumbnail"), (old, 4, "cover"), (newer, 6, "avatar")];
        assert_eq!(evict_lru(entries, 10).collect::<Vec<_>>(), ["cover", "avatar"]);
    }

    #[test]
    fn claims_are_scoped_per_window_and_released_between_frames_and_visits() {
        let key = ImageKey::Cover(CoverVariant::Emote.source("shared"));
        let mut first = WindowClaims::default();
        let mut second = WindowClaims::default();
        first.begin_frame(2, ImageClaimScope::Visit);
        second.begin_frame(2, ImageClaimScope::Visit);
        first.images.insert(key.clone());
        second.images.insert(key.clone());
        let ClaimChange::PreviousFrame(released) = first.begin_frame(2, ImageClaimScope::Visit) else {
            panic!("expected emote claim to be released between frames");
        };
        assert!(released.contains(&key));
        assert!(!first.images.contains(&key));
        assert!(second.images.contains(&key));
        first.images.insert(key.clone());
        assert!(matches!(
            first.begin_frame(3, ImageClaimScope::Visit),
            ClaimChange::NewVisit(_)
        ));
        assert!(!first.images.contains(&key));
        assert!(second.images.contains(&key));
    }

    #[test]
    fn scrolling_browse_routes_reclaim_old_covers_and_can_revisit_them() {
        let scope = ImageClaimScope::Frame;
        let mut claims = WindowClaims::default();
        let keys: Vec<_> = (0..4096)
            .map(|i| {
                ImageKey::Cover(
                    CoverVariant::Contained(app_core::CoverSize::VIDEO).source(&format!("cover-{i}")),
                )
            })
            .collect();
        for start in (0..=keys.len() - 16).step_by(8).chain([0]) {
            claims.begin_frame(1, scope);
            claims.images.extend(keys[start..start + 16].iter().cloned());
            assert_eq!(claims.images.len(), 16);
            assert!(claims.images.contains(&keys[start]));
        }
        assert!(!claims.images.contains(keys.last().unwrap()));
    }

    #[test]
    fn frame_claims_release_images_that_scroll_out_of_the_viewport() {
        let first = ImageKey::Cover(CoverVariant::Contained(app_core::CoverSize::VIDEO).source("first"));
        let second =
            ImageKey::Cover(CoverVariant::Contained(app_core::CoverSize::VIDEO).source("second"));
        let mut claims = WindowClaims::default();
        claims.begin_frame(3, ImageClaimScope::Frame);
        claims.images.extend([first.clone(), second.clone()]);

        let ClaimChange::PreviousFrame(previous) = claims.begin_frame(3, ImageClaimScope::Frame) else {
            panic!("expected claims from the preceding frame");
        };
        claims.images.insert(second.clone());
        assert!(previous.difference(&claims.images).eq([&first]));
        assert!(claims.images.contains(&second));
    }

    #[test]
    fn cached_views_keep_bound_sized_image_claims_and_textures_across_parent_redraws() {
        use gpui_kit::{
            Context, Entity, StyleRefinement, TestAppContext, TestDispatcher, canvas, component::Root,
            div, prelude::*, px,
        };
        use image::DynamicImage;

        let source = CoverVariant::Contained(app_core::CoverSize::VIDEO).source("inline-art");
        let key = ImageKey::Cover(source.clone());

        struct Row {
            key: ImageKey,
            image: Arc<RenderImage>,
        }
        impl Render for Row {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                let key = self.key.clone();
                let image = self.image.clone();
                canvas(
                    move |_, window, cx| {
                        ImageCache::claim(&key, window.window_handle().window_id(), cx);
                    },
                    move |bounds, _, window, cx| {
                        ImageCache::paint(bounds, bounds, px(0.), image, window, cx);
                    },
                )
                .size(px(48.))
            }
        }

        struct Page {
            row: Option<Entity<Row>>,
            tick: usize,
        }
        impl Render for Page {
            fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                begin_image_cache_frame(window, 1, ImageClaimScope::Visit, cx);
                div().size_full().child(self.tick.to_string()).children(
                    self.row
                        .clone()
                        .map(|row| row.cached(StyleRefinement::default().size(px(48.)))),
                )
            }
        }

        let mut app = TestAppContext::build(TestDispatcher::new(0), None);
        app.update(gpui_kit::init);
        let image = super::super::render_cover(DynamicImage::new_rgba8(8, 8));
        let page_ref = std::rc::Rc::new(std::cell::RefCell::new(None));
        let (_, cx) = app.add_window_view({
            let page_ref = page_ref.clone();
            let key = key.clone();
            let image = image.clone();
            move |window, cx| {
                ImageCache::ensure(cx);
                let scene_read = cx.new(|_| ());
                cx.global_mut::<ImageCache>().entries.insert(
                    key.clone(),
                    Entry {
                        status: Status::Ready(256),
                        used: Instant::now(),
                        scene_read,
                        last_visit: None,
                    },
                );
                let row = cx.new(|_| Row { key, image });
                let page = cx.new(|_| Page { row: Some(row), tick: 0 });
                *page_ref.borrow_mut() = Some(page.clone());
                Root::new(page, window, cx)
            }
        });
        cx.run_until_parked();

        let is_claimed = |cx: &mut gpui_kit::VisualTestContext| {
            cx.update(|window, cx| {
                let wid = window.window_handle().window_id();
                cx.global::<ImageCache>()
                    .windows
                    .get(&wid)
                    .is_some_and(|claims| claims.images.contains(&key))
            })
        };
        assert!(is_claimed(cx));

        let page = page_ref.borrow().clone().unwrap();
        cx.update(|_, cx| {
            page.update(cx, |view, cx| {
                view.tick += 1;
                cx.notify();
            });
        });
        cx.run_until_parked();
        assert!(
            is_claimed(cx),
            "cached RowHost lost its ImageCache claim across an unrelated parent redraw"
        );

        cx.update(|_, cx| {
            page.update(cx, |view, cx| {
                view.row = None;
                cx.notify();
            });
        });
        cx.run_until_parked();
        assert!(!is_claimed(cx));
    }
}
