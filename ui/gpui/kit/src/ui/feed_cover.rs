use std::{
    collections::{HashMap, HashSet},
    mem,
    num::NonZeroU16,
    sync::{
        Arc,
        atomic::{AtomicU8, Ordering},
    },
};

use ui_core::time::FrameInstant as Instant;

use super::{
    image_cache::ImageCache,
    raster::{self, Fit},
};
use app_core::{
    CoverSize,
    network::{Priority, ReadScope},
};
use gpui::{AppContext, BorrowAppContext, Entity};
use gpui_kit::{App, Bounds, Div, EntityId, Global, ObjectFit, Pixels, RenderImage, Task, Window, WindowId};
use super::image_policy::{
    ImageRetry, Motion, Uploads, Visibility, FAST_UPLOADS, MAX_FAILURES, MAX_LOADS,
    MAX_LOADS_WHILE_WARMING,
};

const RETAINED_HOME_COVERS: usize = 16;
const MAX_DECODED: usize = 256;

const RETURN_SIZE: CoverSize = CoverSize {
    width: NonZeroU16::new(192).unwrap(),
    height: NonZeroU16::new(108).unwrap(),
};

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum CoverResolution {
    Return,
    Display(CoverSize),
}

impl CoverResolution {
    fn size(self) -> CoverSize {
        match self {
            Self::Return => RETURN_SIZE,
            Self::Display(size) => size,
        }
    }

    fn bytes(self) -> usize {
        self.size().rgba_bytes()
    }

    fn satisfies(self, requested: Self) -> bool {
        let size = self.size();
        let target = requested.size();
        size.satisfies(target)
            || (self.compatible(requested)
                && size.width >= target.width
                && size.height >= target.height
                && size.rgba_bytes() <= target.rgba_bytes().saturating_mul(2))
    }

    fn compatible(self, other: Self) -> bool {
        let a = self.size();
        let b = other.size();
        let (w, h) = (u32::from(a.width.get()), u32::from(a.height.get()));
        let (x, y) = (u32::from(b.width.get()), u32::from(b.height.get()));
        (w * y).abs_diff(h * x) <= w.max(h).max(x).max(y)
    }
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct CoverKey {
    url: Arc<str>,
    resolution: CoverResolution,
}

impl CoverKey {
    fn compatible(&self, other: &Self) -> bool {
        self.url == other.url && self.resolution.compatible(other.resolution)
    }
}

struct CoverRequest {
    priority: f32,
    motion: Motion,
    view: Option<EntityId>,
    key: CoverKey,
}

#[derive(Clone, Copy)]
enum CoverUse {
    Visible,
    Warm,
}

struct DecodedCover {
    image: Arc<RenderImage>,
    bytes: usize,
    used: Instant,
}

struct LoadingCover {
    _task: Task<()>,
    views: HashSet<EntityId>,
    state: Arc<CoverLoad>,
}

impl LoadingCover {
    fn observe(&mut self, view: EntityId) {
        if self.views.is_empty() {
            self.state.scope.promote(Priority::Cover);
        }
        self.views.insert(view);
    }
}

impl Drop for LoadingCover {
    fn drop(&mut self) {
        self.state.cancel_and_release_slot();
    }
}

#[repr(u8)]
enum LoadState {
    Queued,
    Running,
    Cancelled,
}

struct CoverLoad {
    state: AtomicU8,
    scope: ReadScope,
}

impl Default for CoverLoad {
    fn default() -> Self {
        Self {
            state: AtomicU8::new(LoadState::Queued as u8),
            scope: ReadScope::default(),
        }
    }
}

impl CoverLoad {
    fn start(&self) -> bool {
        self.state
            .compare_exchange(
                LoadState::Queued as u8,
                LoadState::Running as u8,
                Ordering::AcqRel,
                Ordering::Acquire,
            )
            .is_ok()
    }

    fn cancel_and_release_slot(&self) -> bool {
        self.scope.cancel();
        self.state.swap(LoadState::Cancelled as u8, Ordering::AcqRel) == LoadState::Queued as u8
    }

    fn cancelled(&self) -> bool {
        self.state.load(Ordering::Acquire) == LoadState::Cancelled as u8
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum FeedCoverFrame {
    Home,
    Search,
    AdjacentPlayback,
    #[default]
    Other,
}

#[derive(Default)]
struct CoverWindow {
    frame: FeedCoverFrame,
    home: HashSet<CoverKey>,
    active: HashSet<CoverKey>,
    reads: HashMap<CoverKey, Entity<()>>,
    retained: HashSet<CoverKey>,
    warm: HashSet<CoverKey>,
    requests: Vec<CoverRequest>,
    frame_time: Option<Instant>,
}

impl CoverWindow {
    fn begin_frame(&mut self, frame: FeedCoverFrame) -> HashSet<CoverKey> {
        let previous = mem::take(&mut self.active);
        if frame != FeedCoverFrame::AdjacentPlayback {
            self.retained.clear();
        } else if matches!(self.frame, FeedCoverFrame::Home | FeedCoverFrame::Search) {
            self.retained.clone_from(&previous);
        }
        self.warm.clear();
        self.requests.clear();
        self.frame = frame;
        previous
    }

    fn observe(&mut self, key: &CoverKey, cx: &mut App) {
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
            if self.active.contains(key) {
                return true;
            }
            if cx.is_read_without_view(marker.entity_id()) {
                self.active.insert(key.clone());
                return true;
            }
            false
        });
    }

    fn holds(&self, key: &CoverKey) -> bool {
        self.active.contains(key) || self.retained.contains(key)
    }

    fn holds_compatible(&self, key: &CoverKey) -> bool {
        self.holds(key)
            || self
                .active
                .iter()
                .chain(&self.retained)
                .any(|held| held.compatible(key))
    }

    fn use_cover(&mut self, key: CoverKey, usage: CoverUse) {
        if self.frame == FeedCoverFrame::Home {
            self.home.insert(key.clone());
        }
        match usage {
            CoverUse::Visible => self.active.insert(key),
            CoverUse::Warm => self.warm.insert(key),
        };
    }
}

struct WarmBudget {
    limit: usize,
    reserved: HashSet<CoverKey>,
    bytes: usize,
}

impl WarmBudget {
    fn reserve(&mut self, key: &CoverKey, bytes: usize) -> bool {
        if self.reserved.contains(key) {
            return true;
        }
        let total = self.bytes.saturating_add(bytes);
        if total > self.limit {
            return false;
        }
        self.reserved.insert(key.clone());
        self.bytes = total;
        true
    }
}

#[derive(Default)]
struct ReleasedCovers {
    previews: Vec<(Arc<str>, Arc<RenderImage>)>,
    shared: Vec<Arc<RenderImage>>,
    unshared: Vec<Arc<RenderImage>>,
    waiters: HashSet<EntityId>,
}

#[derive(Default)]
struct FeedCovers {
    #[cfg(feature = "memory-soak")]
    painted: Option<HashSet<Arc<str>>>,
    loading: HashMap<CoverKey, LoadingCover>,
    decoded: HashMap<CoverKey, DecodedCover>,
    failed: HashMap<CoverKey, ImageRetry>,
    recommendations: HashSet<CoverKey>,
    previews: Option<Task<()>>,
    waiting_for_capacity: HashSet<EntityId>,
    windows: HashMap<WindowId, CoverWindow>,
    bytes: usize,
}

impl Global for FeedCovers {}

#[derive(Clone)]
pub(super) struct LoadedCover {
    key: CoverKey,
    image: Arc<RenderImage>,
}

impl LoadedCover {
    pub(super) fn paint(
        self,
        bounds: Bounds<Pixels>,
        radius: Pixels,
        window: &mut Window,
        cx: &mut App,
    ) {
        if !bounds.intersects(&window.content_mask().bounds) {
            return;
        }
        let id = window.window_handle().window_id();
        let Some(image) = ImageCache::for_paint(self.image, window, cx, |uploads, cx| {
            FeedCovers::resident_fallback(&self.key, id, uploads, cx)
        }) else {
            return;
        };
        let image_bounds = ObjectFit::Cover.get_bounds(bounds, image.size(0));
        let _painted = window.paint_image(bounds, image_bounds, radius.into(), image, 0, false);
        #[cfg(feature = "memory-soak")]
        if _painted.is_ok()
            && let Some(painted) = cx.global_mut::<FeedCovers>().painted.as_mut()
        {
            painted.insert(self.key.url);
        }
    }
}

#[cfg(feature = "memory-soak")]
pub fn take_painted_covers(cx: &mut App) -> HashSet<Arc<str>> {
    FeedCovers::ensure(cx);
    let covers = cx.global_mut::<FeedCovers>();
    let painted = covers.painted.get_or_insert_default();
    if covers
        .windows
        .values()
        .any(|window| window.active.iter().any(|key| !painted.contains(&key.url)))
    {
        return HashSet::new();
    }
    mem::take(painted)
}

impl FeedCovers {
    fn resident_fallback(
        requested: &CoverKey,
        id: WindowId,
        uploads: &Uploads,
        cx: &mut App,
    ) -> Option<Arc<RenderImage>> {
        cx.update_global::<Self, _>(|covers, cx| {
            let current = covers.windows.get_mut(&id)?;
            let (key, image) = current.reads.keys().find_map(|key| {
                if !key.compatible(requested) {
                    return None;
                }
                let image = &covers.decoded.get(key)?.image;
                uploads.reuse(image.id, cx).then(|| (key.clone(), image.clone()))
            })?;
            current.observe(&key, cx);
            current.use_cover(key, CoverUse::Visible);
            Some(image)
        })
    }

    fn cached(&self, key: &CoverKey) -> Option<CoverKey> {
        if self.decoded.contains_key(key) {
            return Some(key.clone());
        }
        self.decoded
            .keys()
            .filter(|cached| cached.compatible(key))
            .max_by_key(|cached| {
                let sufficient = cached.resolution.satisfies(key.resolution);
                let bytes = cached.resolution.bytes();
                (sufficient, if sufficient { usize::MAX - bytes } else { bytes })
            })
            .cloned()
    }

    fn loading_key(&self, key: &CoverKey) -> Option<CoverKey> {
        self.loading.keys().find(|pending| pending.compatible(key)).cloned()
    }

    fn retry_allowed(&self, key: &CoverKey, now: Instant) -> bool {
        self.failed.get(key).is_none_or(|retry| now >= retry.at)
    }

    fn ensure(cx: &mut App) {
        if !cx.has_global::<Self>() {
            cx.set_global(Self::default());
            cx.on_window_closed(|cx, window| {
                cx.global_mut::<Self>().windows.remove(&window);
                Self::trim(cx);
            })
            .detach();
        }
    }

    fn image(
        key: CoverKey,
        visibility: Visibility,
        window: &Window,
        cx: &mut App,
    ) -> Option<LoadedCover> {
        Self::ensure(cx);
        if visibility == Visibility::Distant {
            return None;
        }
        let window_id = window.window_handle().window_id();
        if cx
            .global::<Self>()
            .windows
            .get(&window_id)
            .and_then(|state| state.frame_time)
            != Some(window.frame_time())
        {
            begin_feed_cover_frame(window, FeedCoverFrame::Other, cx);
        }
        let motion = ImageCache::motion(window, cx);
        let view = window.current_view();
        if let Visibility::Nearby(distance) = visibility {
            cx.global_mut::<Self>()
                .windows
                .entry(window_id)
                .or_default()
                .requests
                .push(CoverRequest { key, priority: distance, motion, view: None });
            return None;
        }

        cx.update_global::<Self, _>(|covers, cx| {
            let cached = covers.cached(&key);
            let now = Instant::now();
            let current = covers.windows.entry(window_id).or_default();
            let mut fallback = None;
            if let Some(displayed) = cached
                && let Some(cover) = covers.decoded.get_mut(&displayed)
            {
                cover.used = now;
                let image = LoadedCover { key: key.clone(), image: cover.image.clone() };
                let sufficient = displayed.resolution.satisfies(key.resolution);
                current.observe(&displayed, cx);
                current.use_cover(displayed, CoverUse::Visible);
                if sufficient {
                    return Some(image);
                }
                fallback = Some(image);
            }

            let pending = covers.loading_key(&key);
            let current = covers.windows.entry(window_id).or_default();
            if let Some(pending) = pending
                && let Some(loading) = covers.loading.get_mut(&pending)
            {
                loading.observe(view);
                current.observe(&pending, cx);
                current.use_cover(pending, CoverUse::Visible);
            } else if !motion.fast() {
                current.observe(&key, cx);
                let rank = current.requests.len() as f32;
                current.requests.push(CoverRequest {
                    key,
                    view: Some(view),
                    motion,
                    priority: if motion.speed > 0. { -rank } else { rank },
                });
            }
            fallback
        })
    }

    fn start_loading(
        key: CoverKey,
        view: Option<EntityId>,
        approaching: bool,
        now: Instant,
        cx: &mut App,
    ) {
        let priority = if view.is_some() || approaching {
            gpui::Priority::Medium
        } else {
            gpui::Priority::Low
        };
        let app = ui_core::services::application(cx);
        let source = key.clone();
        let state = Arc::new(CoverLoad::default());
        let context = state.scope.context(if view.is_some() {
            Priority::Cover
        } else {
            Priority::Background
        });
        let loading_state = state.clone();
        let load = cx.background_executor().spawn_with_priority(
            priority,
            ui_core::network::load_image(context, move || {
                if !loading_state.start() {
                    return None;
                }
                let size = source.resolution.size();
                let catalog = app.catalog();
                let decode = |bytes: Arc<[u8]>| {
                    if loading_state.cancelled() {
                        return None;
                    }
                    raster::decode(&bytes, |_| (size, Fit::Center)).map(|decoded| decoded.image)
                };
                super::static_cover(
                    &source.url,
                    || catalog.sized_cover(&source.url, size),
                    decode,
                    || {
                        if loading_state.cancelled() {
                            return None;
                        }
                        decode(catalog.original_cover(&source.url).ok()?)
                    },
                )
            }),
        );
        let task = cx.spawn({
            let key = key.clone();
            async move |cx| {
                let image = load.await;
                cx.update(|cx| Self::loaded(key, now, image, cx));
            }
        });
        cx.global_mut::<Self>().loading.insert(
            key,
            LoadingCover {
                _task: task,
                views: view.into_iter().collect(),
                state,
            },
        );
    }

    fn reserved_bytes(&self, key: &CoverKey) -> usize {
        self.decoded
            .get(key)
            .map_or_else(|| key.resolution.bytes(), |cover| cover.bytes)
    }

    fn warm_budget(&self, limit: usize) -> WarmBudget {
        let reserved = self
            .windows
            .values()
            .flat_map(|window| window.active.iter().chain(&window.retained).chain(&window.warm))
            .chain(self.loading.keys())
            .cloned()
            .collect::<HashSet<_>>();
        let bytes = reserved
            .iter()
            .fold(0usize, |total, key| total.saturating_add(self.reserved_bytes(key)));
        WarmBudget { reserved, bytes, limit }
    }

    fn finish_frame(window_id: WindowId, cx: &mut App) {
        let limit = ImageCache::budget(cx).feed;
        let covers = cx.global_mut::<Self>();
        let Some(window) = covers.windows.get_mut(&window_id) else {
            return;
        };
        let mut requests = mem::take(&mut window.requests);
        requests.sort_by(|a, b| {
            b.view
                .is_some()
                .cmp(&a.view.is_some())
                .then_with(|| a.priority.total_cmp(&b.priority))
        });
        let now = Instant::now();
        let mut budget = None;
        let mut fast_starts = 0;
        for CoverRequest { key, view, motion, .. } in requests {
            let covers = cx.global_mut::<Self>();
            let usage = if view.is_some() {
                CoverUse::Visible
            } else {
                if limit == 0 || !covers.waiting_for_capacity.is_empty() {
                    continue;
                }
                CoverUse::Warm
            };
            let cached = if view.is_none() {
                covers
                    .cached(&key)
                    .filter(|cached| cached.resolution.satisfies(key.resolution))
            } else {
                None
            };
            let existing = cached.or_else(|| covers.loading_key(&key));
            let start = existing.is_none();
            let key = existing.unwrap_or(key);
            if start {
                if !covers.retry_allowed(&key, now) {
                    continue;
                }
                if let Some(view) = view {
                    if covers.loading.len() >= MAX_LOADS {
                        covers.waiting_for_capacity.insert(view);
                        continue;
                    }
                } else if covers.loading.len() >= motion.prefetch_slots()
                    || (motion.fast() && fast_starts >= FAST_UPLOADS)
                {
                    continue;
                }
            }
            if view.is_none()
                && !budget
                    .get_or_insert_with(|| covers.warm_budget(limit))
                    .reserve(&key, covers.reserved_bytes(&key))
            {
                continue;
            }
            if let Some(cover) = covers.decoded.get_mut(&key) {
                cover.used = now;
            }
            if let Some(view) = view
                && let Some(loading) = covers.loading.get_mut(&key)
            {
                loading.observe(view);
            }
            covers
                .windows
                .entry(window_id)
                .or_default()
                .use_cover(key.clone(), usage);
            if start {
                fast_starts += usize::from(motion.fast());
                Self::start_loading(key, view, motion.speed != 0., now, cx);
            }
        }
        Self::trim(cx);
    }

    #[cfg(test)]
    fn cancel_inactive_loads(&mut self) -> bool {
        self.cancel_inactive_loads_into(&mut HashSet::new())
    }

    fn cancel_inactive_loads_into(&mut self, waiters: &mut HashSet<EntityId>) -> bool {
        let count = self.loading.len();
        self.loading.retain(|key, loading| {
            if self.recommendations.contains(key)
                || self
                    .windows
                    .values()
                    .any(|window| window.holds_compatible(key) || window.warm.contains(key))
            {
                return true;
            }
            for window in self.windows.values_mut() {
                window.home.remove(key);
            }
            if loading.state.cancel_and_release_slot() {
                waiters.extend(loading.views.iter().copied());
                false
            } else {
                true
            }
        });
        self.loading.len() != count
    }

    fn loaded(key: CoverKey, used: Instant, image: Option<Arc<RenderImage>>, cx: &mut App) {
        let covers = cx.global_mut::<Self>();
        covers.recommendations.remove(&key);
        let Some(loading) = covers.loading.remove(&key) else {
            return;
        };
        let image = image.and_then(|image| {
            let bytes = image.as_bytes(0)?.len();
            Some((image, bytes))
        });
        match (loading.state.cancelled(), image) {
            (true, _) => covers.forget_cover(&key),
            (false, Some((image, bytes))) => {
                covers.failed.remove(&key);
                covers.bytes += bytes;
                for window in covers.windows.values_mut() {
                    if window.holds_compatible(&key) {
                        window.active.insert(key.clone());
                    }
                }
                covers.decoded.insert(key, DecodedCover { image, bytes, used });
            }
            (false, None) => {
                covers.forget_cover(&key);
                let previous = covers.failed.remove(&key);
                if covers.failed.len() == MAX_FAILURES
                    && let Some((first, _)) = covers.failed.iter().min_by_key(|(_, retry)| retry.at)
                {
                    covers.failed.remove(&first.clone());
                }
                covers.failed.insert(key, ImageRetry::failed(Instant::now(), previous));
            }
        }
        let mut waiters = mem::take(&mut covers.waiting_for_capacity);
        waiters.extend(loading.views.iter().copied());
        Self::trim(cx);
        for view in waiters {
            cx.notify(view);
        }
    }

    fn trim(cx: &mut App) {
        let limit = ImageCache::budget(cx).feed;
        let covers = cx.global_mut::<Self>();
        let mut waiters = HashSet::new();
        if covers.cancel_inactive_loads_into(&mut waiters) {
            waiters.extend(mem::take(&mut covers.waiting_for_capacity));
        }
        let mut dropped = Vec::new();
        while let Some(image) = covers.evict(limit) {
            dropped.push(image);
        }
        for image in dropped {
            cx.drop_image(image, None);
        }
        for view in waiters {
            cx.notify(view);
        }
    }

    fn evict(&mut self, limit: usize) -> Option<Arc<RenderImage>> {
        if self.bytes <= limit && self.decoded.len() <= MAX_DECODED {
            return None;
        }
        let (key, _) = self
            .decoded
            .iter()
            .filter(|(key, _)| !self.windows.values().any(|window| window.holds(key)))
            .min_by_key(|(key, cover)| {
                let warm = self.windows.values().any(|window| window.warm.contains(key));
                (warm, cover.used)
            })?;
        let key = key.clone();
        self.forget_cover(&key);
        self.remove_decoded(&key)
    }

    fn release_home(&mut self, id: WindowId) -> ReleasedCovers {
        let mut released = ReleasedCovers::default();
        let Some(used) = self.windows.get_mut(&id) else {
            return released;
        };
        let keys = mem::take(&mut used.home);
        let mut recent = keys
            .iter()
            .filter_map(|key| {
                if key.resolution == CoverResolution::Return
                    || !key.resolution.compatible(CoverResolution::Return)
                {
                    return None;
                }
                self.decoded.get(key).map(|cover| (used.holds(key), cover.used, key))
            })
            .collect::<Vec<_>>();
        recent.sort_unstable_by_key(|(visible, used, _)| std::cmp::Reverse((*visible, *used)));
        let mut urls = HashSet::new();
        let recent = recent
            .into_iter()
            .filter(|(_, _, key)| urls.insert(key.url.clone()))
            .take(RETAINED_HOME_COVERS)
            .map(|(_, _, key)| (*key).clone())
            .collect::<HashSet<_>>();
        used.active.retain(|key| !keys.contains(key));
        used.retained.retain(|key| !keys.contains(key));
        used.warm.retain(|key| !keys.contains(key));
        used.requests.clear();
        let loading_count = self.loading.len();
        for key in keys {
            if key.resolution == CoverResolution::Return {
                continue;
            }
            if self.windows.values().any(|window| {
                window.holds_compatible(&key) || window.warm.contains(&key) || window.home.contains(&key)
            }) {
                released
                    .shared
                    .extend(self.decoded.get(&key).map(|cover| cover.image.clone()));
            } else {
                if self
                    .loading
                    .get(&key)
                    .is_some_and(|loading| loading.state.cancel_and_release_slot())
                {
                    if let Some(loading) = self.loading.remove(&key) {
                        released.waiters.extend(loading.views.iter().copied());
                    }
                    self.recommendations.remove(&key);
                }
                if let Some(image) = self.remove_decoded(&key) {
                    if recent.contains(&key) {
                        released.previews.push((key.url, image.clone()));
                    }
                    released.unshared.push(image);
                }
            }
        }
        if loading_count != self.loading.len() {
            released.waiters.extend(mem::take(&mut self.waiting_for_capacity));
        }
        released
    }

    fn store_previews(&mut self, previews: Vec<(CoverKey, DecodedCover)>) -> Vec<Arc<RenderImage>> {
        let mut dropped = Vec::new();
        for (key, cover) in previews {
            if let std::collections::hash_map::Entry::Vacant(slot) = self.decoded.entry(key) {
                self.bytes += cover.bytes;
                slot.insert(cover);
            }
        }
        let mut small = self
            .decoded
            .iter()
            .filter(|&(key, _)| {
                key.resolution == CoverResolution::Return
                    && !self
                        .windows
                        .values()
                        .any(|used| used.holds(key) || used.warm.contains(key))
            })
            .map(|(key, cover)| (cover.used, key.clone()))
            .collect::<Vec<_>>();
        small.sort_unstable_by_key(|(used, _)| std::cmp::Reverse(*used));
        for (_, key) in small.into_iter().skip(RETAINED_HOME_COVERS) {
            self.forget_cover(&key);
            dropped.extend(self.remove_decoded(&key));
        }
        dropped
    }

    fn small_cover((url, image): (Arc<str>, Arc<RenderImage>)) -> Option<(CoverKey, DecodedCover)> {
        let key = CoverKey { url, resolution: CoverResolution::Return };
        let size = image.size(0);
        let width: u32 = size.width.into();
        let height: u32 = size.height.into();
        let output = RETURN_SIZE;
        let (max_width, max_height) = (u32::from(output.width.get()), u32::from(output.height.get()));
        let pixels = image.as_bytes(0)?;
        if width == 0
            || height == 0
            || (width <= max_width && height <= max_height)
            || pixels.len() != (width as usize * height as usize * 4)
        {
            return None;
        }
        let ratio =
            (f64::from(max_width) / f64::from(width)).min(f64::from(max_height) / f64::from(height));
        let w = ((f64::from(width) * ratio).round() as u32).max(1);
        let h = ((f64::from(height) * ratio).round() as u32).max(1);
        let bgra = raster::reduce_bgra(pixels, width, height, w, h)?;
        let bytes = bgra.len();
        let image = raster::render_bgra(bgra);
        Some((key, DecodedCover { image, bytes, used: Instant::now() }))
    }

    fn forget_cover(&mut self, key: &CoverKey) {
        for window in self.windows.values_mut() {
            window.home.remove(key);
            window.active.remove(key);
            window.reads.remove(key);
            window.retained.remove(key);
            window.warm.remove(key);
        }
    }

    fn remove_decoded(&mut self, key: &CoverKey) -> Option<Arc<RenderImage>> {
        let cover = self.decoded.remove(key)?;
        self.bytes -= cover.bytes;
        Some(cover.image)
    }
}

pub(super) fn decoded(url: &str, cx: &App) -> Option<Arc<RenderImage>> {
    let covers = cx.try_global::<FeedCovers>()?;
    let key = covers.cached(&CoverKey {
        url: url.into(),
        resolution: CoverResolution::Display(CoverSize::VIDEO),
    })?;
    Some(covers.decoded.get(&key)?.image.clone())
}

pub fn begin_feed_cover_frame(window: &Window, frame: FeedCoverFrame, cx: &mut App) {
    FeedCovers::ensure(cx);
    let pressured = ImageCache::pressured(cx);
    let covers = cx.global_mut::<FeedCovers>();
    let window_id = window.window_handle().window_id();
    let current = covers.windows.entry(window_id).or_default();
    current.frame_time = Some(window.frame_time());
    let previous = current.begin_frame(frame);
    if pressured {
        current.retained.clear();
    }
    window.defer(cx, move |window, cx| {
        cx.update_global::<FeedCovers, _>(|covers, cx| {
            if let Some(current) = covers.windows.get_mut(&window_id) {
                current.retain_cached_views(cx);
                for key in previous.difference(&current.active) {
                    if let Some(cover) = covers.decoded.get(key) {
                        let _ = window.drop_image(cover.image.clone());
                    }
                }
            }
        });
        FeedCovers::finish_frame(window_id, cx);
    });
}

pub fn release_home_covers(window: &mut Window, cx: &mut App) {
    if !cx.has_global::<FeedCovers>() {
        return;
    }
    let released = cx
        .global_mut::<FeedCovers>()
        .release_home(window.window_handle().window_id());
    if !released.previews.is_empty() && !ImageCache::pressured(cx) {
        let previews = cx
            .background_executor()
            .spawn_with_priority(gpui::Priority::Low, async move {
                released
                    .previews
                    .into_iter()
                    .filter_map(FeedCovers::small_cover)
                    .collect()
            });
        let task = cx.spawn(async move |cx| {
            let previews = previews.await;
            cx.update(|cx| {
                if !ImageCache::pressured(cx) {
                    let dropped = cx.global_mut::<FeedCovers>().store_previews(previews);
                    for image in dropped {
                        cx.drop_image(image, None);
                    }
                    FeedCovers::trim(cx);
                }
            });
        });
        cx.global_mut::<FeedCovers>().previews = Some(task);
    }
    for image in released.shared {
        let _ = window.drop_image(image);
    }
    if !released.unshared.is_empty() {
        for image in released.unshared {
            cx.drop_image(image, Some(window));
        }
        ImageCache::schedule_collect(cx);
    }
    for view in released.waiters {
        cx.notify(view);
    }
}

pub(super) fn reclaim(cx: &mut App) {
    if !cx.has_global::<FeedCovers>() {
        return;
    }
    let covers = cx.global_mut::<FeedCovers>();
    covers.previews = None;
    covers.recommendations.clear();
    for window in covers.windows.values_mut() {
        window.requests.retain(|request| request.view.is_some());
        window.warm.clear();
        window.retained.clear();
    }
    FeedCovers::trim(cx);
}

pub(super) fn decoded_bytes(cx: &App) -> u64 {
    cx.try_global::<FeedCovers>().map_or(0, |covers| covers.bytes as u64)
}

pub(super) fn clear(window: &mut Window, cx: &mut App) {
    if cx.has_global::<FeedCovers>() {
        let covers = mem::take(cx.global_mut::<FeedCovers>());
        if !covers.decoded.is_empty() {
            for cover in covers.decoded.into_values() {
                cx.drop_image(cover.image, Some(window));
            }
            ImageCache::schedule_collect(cx);
        }
    }
}

pub fn feed_cover(url: Option<&str>) -> Div {
    super::display_cover(url, ObjectFit::Cover, super::COVER_RADIUS)
}

pub(super) fn warm_recommendation(url: &str, cx: &mut App) {
    FeedCovers::ensure(cx);
    let limit = ImageCache::budget(cx).feed;
    let covers = cx.global_mut::<FeedCovers>();
    let key = CoverKey {
        url: url.into(),
        resolution: CoverResolution::Display(CoverSize::VIDEO),
    };
    let now = Instant::now();
    if limit != 0
        && covers.waiting_for_capacity.is_empty()
        && covers.loading.len() < MAX_LOADS_WHILE_WARMING
        && covers.loading_key(&key).is_none()
        && !covers
            .cached(&key)
            .is_some_and(|cached| cached.resolution.satisfies(key.resolution))
        && covers.retry_allowed(&key, now)
        && covers.warm_budget(limit).reserve(&key, key.resolution.bytes())
    {
        covers.recommendations.insert(key.clone());
        FeedCovers::start_loading(key, None, false, now, cx);
    }
}

pub(super) fn load(
    url: Arc<str>,
    size: CoverSize,
    visibility: Visibility,
    window: &Window,
    cx: &mut App,
) -> Option<LoadedCover> {
    FeedCovers::image(
        CoverKey { url, resolution: CoverResolution::Display(size) },
        visibility,
        window,
        cx,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    const CACHE_BYTES: usize = 16 * 1024 * 1024;
    use image::DynamicImage;
    use super::super::render_cover;

    fn display(width: f32, height: f32, scale: f32) -> CoverResolution {
        CoverResolution::Display(super::super::cover_size(
            gpui_kit::px(width),
            gpui_kit::px(height),
            scale,
        ))
    }

    #[test]
    fn successful_cover_retry_clears_the_failure_without_blocking_other_sizes() {
        let app = gpui_kit::TestAppContext::build(gpui_kit::TestDispatcher::new(0), None);
        app.update(|cx| {
            FeedCovers::ensure(cx);
            let key = CoverKey {
                url: "cover".into(),
                resolution: display(320., 180., 1.),
            };
            let complete = |image, cx: &mut App| {
                cx.global_mut::<FeedCovers>().loading.insert(
                    key.clone(),
                    LoadingCover {
                        _task: Task::ready(()),
                        views: HashSet::new(),
                        state: Arc::default(),
                    },
                );
                FeedCovers::loaded(key.clone(), Instant::now(), image, cx);
            };
            let now = Instant::now();
            complete(None, cx);
            let covers = cx.global::<FeedCovers>();
            assert!(!covers.retry_allowed(&key, now));
            assert!(covers.retry_allowed(&key, covers.failed[&key].at));
            let other = CoverKey { resolution: display(640., 360., 1.), ..key.clone() };
            assert!(covers.retry_allowed(&other, now));
            complete(Some(render_cover(DynamicImage::new_rgba8(320, 180))), cx);
            assert!(cx.global::<FeedCovers>().retry_allowed(&key, now));
        });
    }

    #[test]
    fn feed_cover_requests_match_the_painted_physical_size() {
        for (scale, expected) in [(1., (236, 133)), (1.25, (295, 166)), (2., (472, 266))] {
            let size = display(236., 132.75, scale).size();
            assert_eq!((size.width.get(), size.height.get()), expected);
        }
        assert!(display(236., 133., 1.).satisfies(display(235., 132., 1.)));
        assert!(!display(236., 133., 2.).satisfies(display(236., 133., 1.)));
    }

    #[test]
    fn different_pages_reuse_compatible_decodes_and_never_preview_another_crop() {
        let mut covers = FeedCovers::default();
        let key = |w, h| CoverKey {
            url: "shared".into(),
            resolution: display(w, h, 1.),
        };
        let home = key(480., 270.);
        let search = key(420., 237.);
        let poster = key(300., 400.);
        let image = render_cover(DynamicImage::new_rgba8(480, 270));
        let id = WindowId::from(1);
        let window = covers.windows.entry(id).or_default();
        window.begin_frame(FeedCoverFrame::Home);
        window.use_cover(home.clone(), CoverUse::Visible);
        covers.bytes = home.resolution.bytes();
        covers.decoded.insert(
            home.clone(),
            DecodedCover {
                image: image.clone(),
                bytes: covers.bytes,
                used: Instant::now(),
            },
        );
        window.begin_frame(FeedCoverFrame::Search);
        let hit = covers.cached(&search).unwrap();
        assert!(hit.resolution.satisfies(search.resolution));
        assert!(Arc::ptr_eq(&covers.decoded[&hit].image, &image));
        assert!(covers.cached(&poster).is_none());
        assert!(!hit.resolution.satisfies(display(960., 540., 1.)));
        covers.loading.insert(
            home,
            LoadingCover {
                _task: Task::ready(()),
                views: HashSet::new(),
                state: Arc::default(),
            },
        );
        assert!(covers.loading_key(&search).is_some());
        assert!(covers.loading_key(&poster).is_none());
    }

    #[test]
    fn thousands_of_cancelled_and_evicted_keys_leave_only_a_bounded_home_cache() {
        let mut covers = FeedCovers::default();
        let window = WindowId::from(1);
        let resolution = display(240., 135., 1.);
        let image = render_cover(DynamicImage::new_rgba8(1, 1));
        let budget = resolution.bytes() * 16;
        for i in 0..4096 {
            let key = CoverKey { url: format!("cover-{i}").into(), resolution };
            let current = covers.windows.entry(window).or_default();
            current.begin_frame(FeedCoverFrame::Home);
            current.use_cover(key.clone(), CoverUse::Visible);
            if i % 2 == 0 {
                covers.loading.insert(
                    key,
                    LoadingCover {
                        _task: Task::ready(()),
                        views: HashSet::new(),
                        state: Arc::default(),
                    },
                );
            } else {
                covers.bytes += resolution.bytes();
                covers.decoded.insert(
                    key,
                    DecodedCover {
                        image: image.clone(),
                        bytes: resolution.bytes(),
                        used: Instant::now(),
                    },
                );
            }
            covers.cancel_inactive_loads();
            while covers.evict(budget).is_some() {}
            assert!(covers.bytes <= budget);
            assert!(covers.windows[&window].home.len() <= 17);
        }
        assert!(covers.loading.is_empty());
        assert_eq!(covers.decoded.len(), 16);
        assert!(covers.evict(0).is_some());
        while covers.evict(0).is_some() {}
        assert_eq!(covers.windows[&window].home.len(), 1);
        assert_eq!(covers.bytes, resolution.bytes());
    }

    #[test]
    fn measured_list_images_enter_the_prefetch_band_before_their_row_is_visible() {
        use gpui_kit::{
            Context, ListAlignment, ListState, TestAppContext, TestDispatcher, div, list, prelude::*, px,
        };
        use std::{cell::RefCell, rc::Rc};
        use super::super::ListImages;

        struct Timeline {
            list: ListState,
            images: ListImages,
            queued: Rc<RefCell<Vec<Arc<str>>>>,
        }
        impl Render for Timeline {
            fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                begin_feed_cover_frame(window, FeedCoverFrame::Other, cx);
                let images = self.images.clone();
                let rows = list(self.list.clone(), move |i, _, _| {
                    if i == 0 {
                        return div().h(px(241.)).into_any_element();
                    }
                    images.clear();
                    div()
                        .flex()
                        .flex_col()
                        .pt(px(60.))
                        .h(px(300.))
                        .child(
                            div()
                                .size(px(50.))
                                .child(images.cover("first", gpui_kit::ObjectFit::Cover)),
                        )
                        .child(
                            div()
                                .size(px(50.))
                                .child(images.cover("second", gpui_kit::ObjectFit::Cover)),
                        )
                        .into_any_element()
                });
                let state = self.list.clone();
                let images = self.images.clone();
                let queued = self.queued.clone();
                div().size(px(200.)).child(rows.size_full()).on_children_prepainted(
                    move |_, window, cx| {
                        let row = state.bounds_for_item(1).unwrap();
                        images.prefetch(row, state.viewport_bounds(), window, cx);
                        let window = window.window_handle().window_id();
                        let covers = cx.global_mut::<FeedCovers>();
                        *queued.borrow_mut() = covers
                            .windows
                            .get_mut(&window)
                            .unwrap()
                            .requests
                            .drain(..)
                            .map(|request| request.key.url)
                            .collect();
                    },
                )
            }
        }
        let mut app = TestAppContext::build(TestDispatcher::new(0), None);
        app.update(gpui_kit::init);
        let state = ListState::new(2, ListAlignment::Top, px(101.));
        let queued = Rc::new(RefCell::new(Vec::new()));
        let (view, cx) = app.add_window_view(|_, _| Timeline {
            list: state.clone(),
            images: ListImages::default(),
            queued: queued.clone(),
        });
        cx.run_until_parked();
        assert!(queued.borrow().is_empty());
        for (dy, expected) in [(1., 1), (30., 1), (20., 2), (-51., 0)] {
            state.scroll_by(px(dy));
            cx.update(|_, cx| cx.notify(view.entity_id()));
            cx.run_until_parked();
            let queued = queued.borrow();
            assert_eq!(queued.len(), expected);
            if expected == 1 {
                assert!(state.bounds_for_item(1).unwrap().top() >= state.viewport_bounds().bottom());
                assert_eq!(&*queued[0], "first");
            }
        }
    }

    #[test]
    fn retained_views_keep_pending_covers_until_they_leave_the_window() {
        use gpui_kit::{
            Context, Entity, StyleRefinement, TestAppContext, TestDispatcher, component::Root, div,
            prelude::*, px,
        };

        struct Cell;
        impl Render for Cell {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div().w(px(100.)).h(px(50.)).child(feed_cover(Some("cached")))
            }
        }
        struct View(Option<Entity<Cell>>);
        impl Render for View {
            fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                begin_feed_cover_frame(window, FeedCoverFrame::Other, cx);
                div().size_full().children(
                    self.0
                        .clone()
                        .map(|cell| cell.cached(StyleRefinement::default().size_full())),
                )
            }
        }
        let mut app = TestAppContext::build(TestDispatcher::new(0), None);
        app.update(gpui_kit::init);
        let mut entity = None;
        let state = Arc::new(CoverLoad::default());
        let prefetch = state.scope.context(Priority::Background);
        let (_, cx) = app.add_window_view(|window, cx| {
            FeedCovers::ensure(cx);
            let key = CoverKey {
                url: "cached".into(),
                resolution: display(100., 50., window.scale_factor()),
            };
            cx.global_mut::<FeedCovers>().loading.insert(
                key,
                LoadingCover {
                    _task: Task::ready(()),
                    views: HashSet::new(),
                    state: state.clone(),
                },
            );
            let cell = cx.new(|_| Cell);
            let view = cx.new(|_| View(Some(cell)));
            entity = Some(view.clone());
            Root::new(view, window, cx)
        });
        let view = entity.unwrap();
        cx.run_until_parked();
        assert_eq!(prefetch.effective_priority(), Priority::Cover);
        assert!(!state.cancelled());
        cx.update(|_, cx| cx.notify(view.entity_id()));
        cx.run_until_parked();
        assert!(!state.cancelled());
        cx.update(|_, cx| {
            view.update(cx, |view, cx| {
                view.0 = None;
                cx.notify();
            })
        });
        cx.run_until_parked();
        assert!(state.cancelled());
    }

    #[test]
    fn adjacent_playback_retains_pixels_without_pinning_their_textures() {
        for frame in [FeedCoverFrame::Home, FeedCoverFrame::Search] {
            let mut window = CoverWindow::default();
            window.begin_frame(frame);
            let cover = CoverKey {
                url: Arc::from("browse"),
                resolution: display(336., 189., 2.),
            };
            window.use_cover(cover.clone(), CoverUse::Visible);

            let previous = window.begin_frame(FeedCoverFrame::AdjacentPlayback);
            assert!(previous.difference(&window.active).eq([&cover]));
            assert!(window.begin_frame(FeedCoverFrame::AdjacentPlayback).is_empty());
            assert!(window.holds(&cover));
            assert!(!window.active.contains(&cover));
            window.begin_frame(FeedCoverFrame::Other);
            assert!(!window.holds(&cover));
            assert_eq!(window.home.contains(&cover), frame == FeedCoverFrame::Home);
        }
    }

    #[test]
    fn releasing_home_covers_preserves_images_in_use_in_another_window() {
        let mut covers = FeedCovers::default();
        let home = WindowId::from(1);
        let search = WindowId::from(2);
        let other_home = WindowId::from(3);
        let key = |url| CoverKey {
            url: Arc::from(url),
            resolution: display(480., 270., 1.),
        };
        let own = key("own");
        let visible = key("visible");
        let retained = key("retained");
        for key in [&own, &visible, &retained] {
            covers.decoded.insert(
                key.clone(),
                DecodedCover {
                    image: render_cover(DynamicImage::new_rgba8(1, 1)),
                    bytes: 4,
                    used: Instant::now(),
                },
            );
            covers.bytes += 4;
        }
        covers.windows.insert(
            home,
            CoverWindow {
                frame: FeedCoverFrame::Other,
                home: HashSet::from([own.clone(), visible.clone(), retained.clone()]),
                ..CoverWindow::default()
            },
        );
        covers.windows.entry(search).or_default().active.insert(visible.clone());
        covers
            .windows
            .entry(other_home)
            .or_default()
            .home
            .insert(retained.clone());

        let released = covers.release_home(home);

        assert_eq!(released.unshared.len(), 1);
        assert_eq!(released.shared.len(), 2);
        assert_eq!(covers.bytes, 8);
        assert!(!covers.decoded.contains_key(&own));
        assert!(covers.decoded.contains_key(&visible));
        assert!(covers.decoded.contains_key(&retained));
        assert!(covers.release_home(home).shared.is_empty());
    }

    #[test]
    fn a_released_full_size_cover_leaves_only_a_small_return_image() {
        let mut covers = FeedCovers::default();
        let window = WindowId::from(1);
        let key = CoverKey {
            url: Arc::from("owned"),
            resolution: display(336., 189., 2.),
        };
        let full = render_cover(DynamicImage::new_rgba8(672, 378));
        let bytes = full.as_bytes(0).unwrap().len();
        covers.bytes = bytes;
        covers
            .decoded
            .insert(key.clone(), DecodedCover { image: full, bytes, used: Instant::now() });
        covers.windows.entry(window).or_default().home.insert(key.clone());
        let released = covers.release_home(window);
        assert_eq!(released.unshared.len(), 1);
        assert!(!covers.decoded.contains_key(&key));
        let previews = released
            .previews
            .into_iter()
            .filter_map(FeedCovers::small_cover)
            .collect();
        covers.store_previews(previews);
        assert_eq!(covers.bytes, 192 * 108 * 4);
        assert!(matches!(
            covers.cached(&key),
            Some(CoverKey { resolution: CoverResolution::Return, .. })
        ));
    }

    #[test]
    fn releasing_home_covers_cancels_unshared_in_flight_decodes() {
        let mut covers = FeedCovers::default();
        let home = WindowId::from(1);
        let other = WindowId::from(2);
        let owned = CoverKey {
            url: Arc::from("owned"),
            resolution: display(336., 189., 2.),
        };
        let shared = CoverKey {
            url: Arc::from("shared"),
            resolution: display(336., 189., 2.),
        };
        let running = CoverKey {
            url: Arc::from("running"),
            resolution: display(336., 189., 2.),
        };
        for key in [owned.clone(), shared.clone(), running.clone()] {
            covers.loading.insert(
                key.clone(),
                LoadingCover {
                    _task: Task::ready(()),
                    views: HashSet::new(),
                    state: Arc::default(),
                },
            );
            covers.windows.entry(home).or_default().home.insert(key);
        }
        covers.windows.entry(other).or_default().active.insert(shared.clone());
        assert!(covers.loading.get(&running).unwrap().state.start());

        covers.release_home(home);

        assert!(!covers.loading.contains_key(&owned));
        assert!(covers.loading.contains_key(&shared));
        assert!(covers.loading.get(&running).unwrap().state.cancelled());
    }

    #[test]
    fn cancelling_a_queued_cover_prevents_the_request_from_starting() {
        let queued = CoverLoad::default();
        assert!(queued.cancel_and_release_slot());
        assert!(!queued.start());
        assert!(queued.cancelled());

        let running = CoverLoad::default();
        assert!(running.start());
        assert!(!running.cancel_and_release_slot());
        assert!(!running.cancel_and_release_slot());
        assert!(running.cancelled());
    }

    #[test]
    fn scrolling_frees_old_load_slots_and_keeps_visible_and_nearby_shared_loads() {
        let mut covers = FeedCovers::default();
        let window = WindowId::from(1);
        let other = WindowId::from(2);
        let keys = (0..MAX_LOADS)
            .map(|i| CoverKey {
                url: Arc::from(format!("cover-{i}")),
                resolution: display(336., 189., 2.),
            })
            .collect::<Vec<_>>();
        let cancelled = keys
            .iter()
            .map(|key| {
                let state = Arc::default();
                covers.loading.insert(
                    key.clone(),
                    LoadingCover {
                        _task: Task::ready(()),
                        views: HashSet::new(),
                        state: Arc::clone(&state),
                    },
                );
                state
            })
            .collect::<Vec<_>>();
        let first = covers.windows.entry(window).or_default();
        first.begin_frame(FeedCoverFrame::Home);
        for key in &keys {
            first.use_cover(key.clone(), CoverUse::Visible);
        }
        first.begin_frame(FeedCoverFrame::Home);
        first.use_cover(keys[0].clone(), CoverUse::Warm);
        covers
            .windows
            .entry(other)
            .or_default()
            .use_cover(keys[1].clone(), CoverUse::Visible);

        assert!(covers.loading.get(&keys[2]).unwrap().state.start());
        assert!(covers.cancel_inactive_loads());
        assert_eq!(covers.loading.len(), 3);
        assert_eq!(covers.windows[&window].home.len(), 2);
        assert!(!cancelled[0].cancelled());
        assert!(!cancelled[1].cancelled());
        assert!(cancelled[2..].iter().all(|cancelled| cancelled.cancelled()));
        assert!(!covers.cancel_inactive_loads());

        covers
            .windows
            .get_mut(&window)
            .unwrap()
            .begin_frame(FeedCoverFrame::Home);
        assert!(covers.cancel_inactive_loads());
        assert!(cancelled[0].cancelled());
        assert!(!covers.windows[&window].home.contains(&keys[0]));
        assert!(covers.loading.contains_key(&keys[1]));
    }

    #[test]
    fn reflow_keeps_visible_covers_painted_while_uploading_new_sizes() {
        use gpui_kit::{Context, TestAppContext, TestDispatcher, div, prelude::*, px, size};
        use super::super::{ImageClaimScope, begin_image_cache_frame};

        struct Grid;
        impl Render for Grid {
            fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                begin_image_cache_frame(window, 1, ImageClaimScope::Visit, cx);
                begin_feed_cover_frame(window, FeedCoverFrame::Home, cx);
                ImageCache::set_motion(Motion { horizontal: false, speed: 12. }, window, cx);
                let (columns, width) = if window.viewport_size().width < px(500.) {
                    (3, 128.)
                } else {
                    (4, 96.)
                };
                div().flex().flex_wrap().w(px(384.)).children((0..3 * columns).map(|i| {
                    div()
                        .w(px(width))
                        .h(px(width * 9. / 16.))
                        .child(feed_cover(Some(&i.to_string())))
                }))
            }
        }

        let mut app = TestAppContext::build(TestDispatcher::new(0), None);
        app.update(gpui_kit::init);
        let (_, cx) = app.add_window_view(|window, cx| {
            FeedCovers::ensure(cx);
            let covers = cx.global_mut::<FeedCovers>();
            for width in [128., 96.] {
                let resolution = display(width, width * 9. / 16., window.scale_factor());
                let size = resolution.size();
                for i in 0..12 {
                    let key = CoverKey { url: i.to_string().into(), resolution };
                    let image = render_cover(DynamicImage::new_rgba8(
                        size.width.get().into(),
                        size.height.get().into(),
                    ));
                    let bytes = resolution.bytes();
                    covers.bytes += bytes;
                    covers
                        .decoded
                        .insert(key, DecodedCover { image, bytes, used: Instant::now() });
                }
            }
            Grid
        });
        cx.simulate_resize(size(px(400.), px(400.)));
        cx.run_until_parked();
        let painted = |cx: &mut gpui_kit::VisualTestContext, redraw: bool| {
            cx.update(|window, cx| {
                if redraw {
                    window.refresh();
                    window.draw(cx).clear(cx);
                }
                let sprites = &window.rendered_scene().polychrome_sprites;
                let exact = sprites
                    .iter()
                    .filter(|s| s.tile.bounds.size.width.0 as f32 == s.bounds.size.width.0);
                (sprites.len(), exact.count())
            })
        };
        let frames = 9usize.div_ceil(FAST_UPLOADS);
        for _ in 0..frames {
            painted(cx, true);
        }
        assert_eq!(painted(cx, false), (9, 9));
        for (width, count, new) in [(600., 12usize, 3), (400., 9, 0)] {
            cx.simulate_resize(size(px(width), px(400.)));
            assert_eq!(painted(cx, false), (count, new));
            for frame in 1..=frames {
                assert_eq!(painted(cx, true), (count, count.min(new + frame * FAST_UPLOADS)));
            }
        }
    }

    #[test]
    fn cached_feed_cover_prefers_an_exact_fit_to_a_larger_fallback() {
        let mut covers = FeedCovers::default();
        let url = Arc::<str>::from("https://i0.hdslb.com/cover.jpg");
        let now = Instant::now();
        let request = CoverKey {
            url: url.clone(),
            resolution: display(236., 133., 1.),
        };
        for resolution in [CoverResolution::Return, display(236., 133., 2.), request.resolution] {
            let key = CoverKey { url: url.clone(), resolution };
            covers.decoded.insert(
                key.clone(),
                DecodedCover {
                    image: render_cover(DynamicImage::new_rgba8(1, 1)),
                    bytes: 4,
                    used: now,
                },
            );
            assert!(covers.cached(&request).is_some_and(|selected| selected == key));
        }
    }

    #[test]
    fn visible_covers_survive_pressure_without_refetching_overscan() {
        let mut covers = FeedCovers::default();
        let id = WindowId::from(1);
        let resolution = display(1200., 675., 2.);
        let now = Instant::now();
        let keys = ["first", "second", "nearby"].map(|url| CoverKey { url: Arc::from(url), resolution });
        let [first, second, nearby] = keys;
        let window = covers.windows.entry(id).or_default();
        window.begin_frame(FeedCoverFrame::Home);
        window.use_cover(first.clone(), CoverUse::Visible);
        window.use_cover(second.clone(), CoverUse::Visible);
        window.use_cover(nearby.clone(), CoverUse::Warm);
        for key in [first, second, nearby.clone()] {
            let bytes = resolution.bytes();
            covers.decoded.insert(
                key,
                DecodedCover {
                    image: render_cover(DynamicImage::new_rgba8(1, 1)),
                    bytes,
                    used: now,
                },
            );
            covers.bytes += bytes;
        }

        assert!(covers.evict(CACHE_BYTES).is_some());
        assert!(covers.evict(CACHE_BYTES).is_none());
        assert!(covers.bytes > CACHE_BYTES);
        assert!(!covers.decoded.contains_key(&nearby));
        assert!(!covers.warm_budget(CACHE_BYTES).reserve(&nearby, resolution.bytes()));
    }

    #[test]
    fn warm_admission_counts_pending_loads_but_not_cold_entries() {
        let mut covers = FeedCovers::default();
        let id = WindowId::from(1);
        let resolution = display(960., 540., 2.);
        let now = Instant::now();
        let [visible, pending, nearby, cold] = ["visible", "pending", "nearby", "cold"]
            .map(|url| CoverKey { url: Arc::from(url), resolution });
        covers
            .windows
            .entry(id)
            .or_default()
            .use_cover(visible, CoverUse::Visible);
        covers.decoded.insert(
            cold,
            DecodedCover {
                image: render_cover(DynamicImage::new_rgba8(1, 1)),
                bytes: CACHE_BYTES,
                used: now,
            },
        );
        covers.bytes = CACHE_BYTES;

        assert!(covers.warm_budget(CACHE_BYTES).reserve(&nearby, resolution.bytes()));
        covers.loading.insert(
            pending,
            LoadingCover {
                _task: Task::ready(()),
                views: HashSet::new(),
                state: Arc::default(),
            },
        );
        assert!(!covers.warm_budget(CACHE_BYTES).reserve(&nearby, resolution.bytes()));
    }

    #[test]
    fn cached_row_hosts_repaint_when_delayed_avatars_finish_loading() {
        use gpui_kit::{
            AnyElement, AvailableSpace, Bounds, Context, Element, ElementId, Entity, GlobalElementId,
            InspectorElementId, LayoutId, Pixels, Style, StyleRefinement, TestAppContext,
            TestDispatcher, component::Root, div, point, prelude::*, px, relative, size,
        };
        use std::{cell::RefCell, rc::Rc};

        struct RowHost {
            url: String,
            diameter: Pixels,
        }
        impl Render for RowHost {
            fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div().size(self.diameter).child(super::super::comment_avatar(
                    Some(&self.url),
                    self.diameter,
                    window,
                ))
            }
        }

        struct FeedElement {
            hosts: Vec<Entity<RowHost>>,
            row_height: Pixels,
        }
        impl Element for FeedElement {
            type RequestLayoutState = ();
            type PrepaintState = Vec<AnyElement>;
            fn id(&self) -> Option<ElementId> {
                Some("cached-avatar-feed".into())
            }
            fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
                None
            }
            fn request_layout(
                &mut self,
                _: Option<&GlobalElementId>,
                _: Option<&InspectorElementId>,
                window: &mut Window,
                cx: &mut App,
            ) -> (LayoutId, ()) {
                let mut style = Style::default();
                style.size.width = relative(1.).into();
                style.size.height = px(self.hosts.len() as f32 * f32::from(self.row_height)).into();
                (window.request_layout(style, None, cx), ())
            }
            fn prepaint(
                &mut self,
                _: Option<&GlobalElementId>,
                _: Option<&InspectorElementId>,
                bounds: Bounds<Pixels>,
                _: &mut (),
                window: &mut Window,
                cx: &mut App,
            ) -> Vec<AnyElement> {
                let mut out = Vec::new();
                for (ix, host) in self.hosts.iter().enumerate() {
                    let y = bounds.top() + px(ix as f32 * f32::from(self.row_height));
                    let mut el = host
                        .clone()
                        .cached(StyleRefinement::default().w(bounds.size.width).h(self.row_height))
                        .into_any_element();
                    window.with_id(("row", ix), |window| {
                        el.prepaint_as_root(
                            point(bounds.left(), y),
                            size(
                                AvailableSpace::Definite(bounds.size.width),
                                AvailableSpace::Definite(self.row_height),
                            ),
                            window,
                            cx,
                        );
                    });
                    out.push(el);
                }
                out
            }
            fn paint(
                &mut self,
                _: Option<&GlobalElementId>,
                _: Option<&InspectorElementId>,
                _: Bounds<Pixels>,
                _: &mut (),
                rows: &mut Vec<AnyElement>,
                window: &mut Window,
                cx: &mut App,
            ) {
                for (ix, row) in rows.iter_mut().enumerate() {
                    window.with_id(("row", ix), |window| {
                        row.paint(window, cx);
                    });
                }
            }
        }

        struct Page {
            show_header: bool,
            hosts: Vec<Entity<RowHost>>,
        }
        impl Render for Page {
            fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                begin_feed_cover_frame(window, FeedCoverFrame::Other, cx);
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .child(div().h(px(28.)).when(self.show_header, |d| {
                        let url = "https://i0.hdslb.com/bfs/archive/4.jpg".to_owned();
                        d.child(div().size(px(28.)).child(super::super::avatar(Some(&url))))
                    }))
                    .child(FeedElement { hosts: self.hosts.clone(), row_height: px(40.) })
            }
        }

        let mut app = TestAppContext::build(TestDispatcher::new(0), None);
        app.update(gpui_kit::init);
        let state_4 = Arc::new(CoverLoad::default());
        let state_1 = Arc::new(CoverLoad::default());
        let keys_ref: Rc<RefCell<Option<(CoverKey, CoverKey)>>> = Rc::default();
        let page_ref: Rc<RefCell<Option<Entity<Page>>>> = Rc::default();
        let (_, cx) = app.add_window_view({
            let keys_ref = keys_ref.clone();
            let page_ref = page_ref.clone();
            let state_1 = state_1.clone();
            let state_4 = state_4.clone();
            move |window, cx| {
                let scale = window.scale_factor();
                let key_1 = CoverKey {
                    url: "https://i0.hdslb.com/bfs/archive/1.jpg".into(),
                    resolution: display(32., 32., scale),
                };
                let key_4 = CoverKey {
                    url: "https://i0.hdslb.com/bfs/archive/4.jpg".into(),
                    resolution: display(32., 32., scale),
                };
                *keys_ref.borrow_mut() = Some((key_1.clone(), key_4.clone()));
                FeedCovers::ensure(cx);
                cx.global_mut::<FeedCovers>().loading.insert(
                    key_1,
                    LoadingCover {
                        _task: Task::ready(()),
                        views: HashSet::new(),
                        state: state_1,
                    },
                );
                cx.global_mut::<FeedCovers>().loading.insert(
                    key_4,
                    LoadingCover {
                        _task: Task::ready(()),
                        views: HashSet::new(),
                        state: state_4,
                    },
                );
                let h1 = cx.new(|_| RowHost {
                    url: "https://i0.hdslb.com/bfs/archive/1.jpg".into(),
                    diameter: px(32.),
                });
                let h4 = cx.new(|_| RowHost {
                    url: "https://i0.hdslb.com/bfs/archive/4.jpg".into(),
                    diameter: px(32.),
                });
                let page = cx.new(|_| Page { show_header: true, hosts: vec![h1, h4] });
                *page_ref.borrow_mut() = Some(page.clone());
                Root::new(page, window, cx)
            }
        });

        let (key_1_32, key_4_32) = keys_ref.borrow().clone().unwrap();
        let page = page_ref.borrow().clone().unwrap();
        cx.run_until_parked();

        assert_eq!(cx.update(|window, _| window.rendered_scene().polychrome_sprites.len()), 0);
        assert!(!state_1.cancelled());
        assert!(!state_4.cancelled());

        cx.update(|_, cx| {
            page.update(cx, |p, cx| {
                p.show_header = false;
                cx.notify();
            });
        });
        cx.run_until_parked();
        assert!(!state_1.cancelled());
        assert!(!state_4.cancelled());

        let img1 = render_cover(DynamicImage::new_rgba8(64, 64));
        let img4 = render_cover(DynamicImage::new_rgba8(64, 64));
        cx.update(|_, cx| {
            FeedCovers::loaded(key_1_32.clone(), Instant::now(), Some(img1), cx);
            FeedCovers::loaded(key_4_32.clone(), Instant::now(), Some(img4), cx);
        });
        cx.run_until_parked();
        assert_eq!(cx.update(|window, _| window.rendered_scene().polychrome_sprites.len()), 2);
    }

    #[test]
    fn same_frame_compatible_resolution_load_survives_for_cached_row_host() {
        use gpui_kit::{
            Context, Entity, StyleRefinement, TestAppContext, TestDispatcher, component::Root, div,
            prelude::*, px,
        };

        struct RowHost;
        impl Render for RowHost {
            fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                let url = "https://i0.hdslb.com/bfs/archive/4.jpg".to_owned();
                div()
                    .size(px(32.))
                    .child(super::super::comment_avatar(Some(&url), px(32.), window))
            }
        }

        struct Page {
            show_header: bool,
            row: Entity<RowHost>,
            intercept: Option<(CoverKey, Arc<CoverLoad>, EntityId)>,
        }
        impl Render for Page {
            fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                begin_feed_cover_frame(window, FeedCoverFrame::Other, cx);
                let intercept = self.intercept.take();
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .child(div().h(px(28.)).when(self.show_header, |d| {
                        let url = "https://i0.hdslb.com/bfs/archive/4.jpg".to_owned();
                        d.child(div().size(px(28.)).child(super::super::avatar(Some(&url))))
                    }))
                    .child(self.row.clone().cached(StyleRefinement::default().size(px(32.))))
                    .when_some(intercept, |d, (key_28, state_28, row_id)| {
                        let page_id = cx.entity_id();
                        d.child(gpui_kit::canvas(
                            move |_, window, cx| {
                                let wid = window.window_handle().window_id();
                                let covers = cx.global_mut::<FeedCovers>();
                                let current = covers.windows.entry(wid).or_default();
                                let reqs = mem::take(&mut current.requests);
                                assert_eq!(reqs.len(), 2);
                                current.use_cover(key_28.clone(), CoverUse::Visible);
                                let mut views = HashSet::new();
                                views.insert(page_id);
                                views.insert(row_id);
                                covers.loading.insert(
                                    key_28,
                                    LoadingCover { _task: Task::ready(()), views, state: state_28 },
                                );
                            },
                            |_, _, _, _| {},
                        ))
                    })
            }
        }

        let mut app = TestAppContext::build(TestDispatcher::new(0), None);
        app.update(gpui_kit::init);
        let state_28 = Arc::new(CoverLoad::default());
        let page_ref = std::rc::Rc::new(std::cell::RefCell::new(None));
        let key_28_ref = std::rc::Rc::new(std::cell::RefCell::new(None));
        let (_, cx) = app.add_window_view({
            let page_ref = page_ref.clone();
            let key_28_ref = key_28_ref.clone();
            let state_28 = state_28.clone();
            move |window, cx| {
                let scale = window.scale_factor();
                let key_28 = CoverKey {
                    url: "https://i0.hdslb.com/bfs/archive/4.jpg".into(),
                    resolution: display(28., 28., scale),
                };
                *key_28_ref.borrow_mut() = Some(key_28.clone());
                FeedCovers::ensure(cx);
                let row = cx.new(|_| RowHost);
                let row_id = row.entity_id();
                let page = cx.new(|_| Page {
                    show_header: true,
                    row,
                    intercept: Some((key_28, state_28, row_id)),
                });
                *page_ref.borrow_mut() = Some(page.clone());
                Root::new(page, window, cx)
            }
        });
        let key_28 = key_28_ref.borrow().clone().unwrap();
        let page = page_ref.borrow().clone().unwrap();
        cx.run_until_parked();
        assert!(!state_28.cancelled());

        cx.update(|_, cx| {
            page.update(cx, |p, cx| {
                p.show_header = false;
                cx.notify();
            });
        });
        cx.run_until_parked();
        assert!(!state_28.cancelled());
        assert!(cx.update(|_, cx| cx.global::<FeedCovers>().loading.contains_key(&key_28)));

        let image = render_cover(DynamicImage::new_rgba8(64, 64));
        cx.update(|_, cx| {
            let mut key_32 = key_28.clone();
            key_32.resolution = display(32., 32., 2.);
            let covers = cx.global_mut::<FeedCovers>();
            covers.loading.insert(
                key_32,
                LoadingCover {
                    _task: Task::ready(()),
                    views: HashSet::new(),
                    state: Arc::default(),
                },
            );
            FeedCovers::loaded(key_28.clone(), Instant::now(), Some(image), cx);
        });
        cx.run_until_parked();
        assert_eq!(cx.update(|window, _| window.rendered_scene().polychrome_sprites.len()), 1);
    }

    #[test]
    fn cancelling_queued_loads_wakes_their_waiting_views() {
        use gpui_kit::{TestAppContext, TestDispatcher};

        let app = TestAppContext::build(TestDispatcher::new(0), None);
        let view_id = app.update(|cx| cx.new(|_| ()).entity_id());
        let mut covers = FeedCovers::default();
        let key = CoverKey {
            url: Arc::from("queued-cover"),
            resolution: display(64., 64., 1.),
        };
        covers.loading.insert(
            key.clone(),
            LoadingCover {
                _task: Task::ready(()),
                views: HashSet::from([view_id]),
                state: Arc::default(),
            },
        );
        let mut waiters = HashSet::new();
        assert!(covers.cancel_inactive_loads_into(&mut waiters));
        assert!(waiters.contains(&view_id));
        assert!(!covers.loading.contains_key(&key));

        let home = WindowId::from(1);
        covers.loading.insert(
            key.clone(),
            LoadingCover {
                _task: Task::ready(()),
                views: HashSet::from([view_id]),
                state: Arc::default(),
            },
        );
        covers.windows.entry(home).or_default().home.insert(key.clone());
        let released = covers.release_home(home);
        assert!(released.waiters.contains(&view_id));
        assert!(!covers.loading.contains_key(&key));
    }

    #[test]
    fn cached_row_hosts_finish_painting_across_upload_budget_frames() {
        use gpui_kit::{
            Context, Entity, StyleRefinement, TestAppContext, TestDispatcher, component::Root, div,
            prelude::*, px,
        };

        struct RowHost {
            url: String,
        }
        impl Render for RowHost {
            fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div()
                    .size(px(32.))
                    .child(super::super::comment_avatar(Some(&self.url), px(32.), window))
            }
        }
        struct Page(Vec<Entity<RowHost>>);
        impl Render for Page {
            fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                begin_feed_cover_frame(window, FeedCoverFrame::Other, cx);
                div().size_full().flex().flex_col().children(
                    self.0
                        .iter()
                        .map(|h| h.clone().cached(StyleRefinement::default().size(px(32.)))),
                )
            }
        }

        let mut app = TestAppContext::build(TestDispatcher::new(0), None);
        app.update(gpui_kit::init);
        let (_, cx) = app.add_window_view(|window, cx| {
            let scale = window.scale_factor();
            FeedCovers::ensure(cx);
            let mut hosts = Vec::new();
            for i in 1..=12 {
                let url = format!("https://i0.hdslb.com/bfs/archive/{i}.jpg");
                let key = CoverKey {
                    url: url.as_str().into(),
                    resolution: display(32., 32., scale),
                };
                let image = render_cover(DynamicImage::new_rgba8(64, 64));
                let bytes = image.as_bytes(0).unwrap().len();
                let covers = cx.global_mut::<FeedCovers>();
                covers.bytes += bytes;
                covers
                    .decoded
                    .insert(key, DecodedCover { image, bytes, used: Instant::now() });
                hosts.push(cx.new(|_| RowHost { url }));
            }
            let page = cx.new(|_| Page(hosts));
            Root::new(page, window, cx)
        });
        cx.run_until_parked();
        assert!(cx.update(|window, _| window.rendered_scene().polychrome_sprites.len()) < 12);

        cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
        assert_eq!(cx.update(|window, _| window.rendered_scene().polychrome_sprites.len()), 12);
    }
}
