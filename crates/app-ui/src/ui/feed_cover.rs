use std::{
    collections::{HashMap, HashSet, VecDeque},
    mem,
    num::NonZeroU16,
    sync::Arc,
    time::{Duration, Instant},
};

use super::{fit_cover, render_cover};
use app_core::CoverSize;
use gpui_kit::{
    App, Div, EntityId, Global, ObjectFit, RenderImage, RenderOnce, Task, Window, WindowId, canvas,
    component::ActiveTheme, div, prelude::*,
};
use smallvec::smallvec;

const CACHE_BYTES: usize = 16 * 1024 * 1024;
const RETAINED_HOME_COVERS: usize = 16;
const MAX_LOADS: usize = 16;
const MAX_FAILURES: usize = 64;
const RETRY_DELAY: Duration = Duration::from_secs(30);

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum CoverTier {
    Return,
    Standard,
    High,
}

impl CoverTier {
    fn for_scale_factor(scale: f32) -> Self {
        if scale > 1. {
            Self::High
        } else {
            Self::Standard
        }
    }

    fn size(self) -> CoverSize {
        let (width, height) = match self {
            Self::Return => (192, 108),
            Self::Standard => (480, 270),
            Self::High => (672, 378),
        };
        CoverSize {
            width: NonZeroU16::new(width).unwrap(),
            height: NonZeroU16::new(height).unwrap(),
        }
    }
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct CoverKey {
    url: Arc<str>,
    tier: CoverTier,
}

struct DecodedCover {
    image: Arc<RenderImage>,
    bytes: usize,
    used: Instant,
}

struct LoadingCover {
    _task: Task<()>,
    views: HashSet<EntityId>,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum FeedCoverFrame {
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
}

impl CoverWindow {
    fn begin_frame(&mut self, frame: FeedCoverFrame) {
        if frame != FeedCoverFrame::AdjacentPlayback || self.frame == FeedCoverFrame::Other {
            self.active.clear();
        }
        self.frame = frame;
    }

    fn use_cover(&mut self, key: CoverKey) {
        if self.frame == FeedCoverFrame::Home {
            self.home.insert(key.clone());
        }
        self.active.insert(key);
    }
}

#[derive(Default)]
struct ReleasedCovers {
    shared: Vec<Arc<RenderImage>>,
    unshared: Vec<Arc<RenderImage>>,
    waiters: HashSet<EntityId>,
}

#[derive(Default)]
struct FeedCovers {
    loading: HashMap<CoverKey, LoadingCover>,
    decoded: HashMap<CoverKey, DecodedCover>,
    failed: VecDeque<(CoverKey, Instant)>,
    waiting_for_capacity: HashSet<EntityId>,
    windows: HashMap<WindowId, CoverWindow>,
    bytes: usize,
}

impl Global for FeedCovers {}

impl FeedCovers {
    fn cached(&mut self, url: &Arc<str>, now: Instant) -> Option<(CoverKey, Arc<RenderImage>)> {
        [CoverTier::High, CoverTier::Standard, CoverTier::Return]
            .into_iter()
            .find_map(|tier| {
                let key = CoverKey {
                    url: url.clone(),
                    tier,
                };
                let cover = self.decoded.get_mut(&key)?;
                cover.used = now;
                Some((key, cover.image.clone()))
            })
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

    fn image(key: CoverKey, window: &Window, cx: &mut App) -> Option<Arc<RenderImage>> {
        Self::ensure(cx);
        let window_id = window.window_handle().window_id();
        let now = Instant::now();
        let covers = cx.global_mut::<Self>();
        let cached = covers.cached(&key.url, now);
        let used = covers.windows.entry(window_id).or_default();
        let fallback = if let Some((displayed, image)) = cached {
            let sufficient = displayed.tier >= key.tier;
            used.use_cover(displayed);
            if sufficient {
                return Some(image);
            }
            Some(image)
        } else {
            None
        };
        while covers
            .failed
            .front()
            .is_some_and(|(_, retry)| *retry <= now)
        {
            covers.failed.pop_front();
        }
        if covers.failed.iter().any(|(failed, _)| *failed == key) {
            return fallback;
        }

        let view = window.current_view();
        if let Some(loading) = covers.loading.get_mut(&key) {
            used.use_cover(key);
            loading.views.insert(view);
            return fallback;
        }
        if covers.loading.len() >= MAX_LOADS {
            covers.waiting_for_capacity.insert(view);
            return fallback;
        }
        used.use_cover(key.clone());
        let app = crate::application(cx);
        let source = key.clone();
        let load = cx.background_spawn(async move {
            let size = source.tier.size();
            let bytes = app
                .catalog()
                .sized_cover(&source.url, size)
                .map_err(|error| eprintln!("请求首页封面失败：{error}"))
                .ok()?;
            let picture = image::load_from_memory(&bytes)
                .map_err(|error| eprintln!("解码首页封面失败：{error}"))
                .ok()?;
            Some(render_cover(fit_cover(picture, size)))
        });
        let task = cx.spawn({
            let key = key.clone();
            async move |cx| {
                let image = load.await;
                let _ = cx.update(|cx| Self::loaded(key, now, image, cx));
            }
        });
        cx.global_mut::<Self>().loading.insert(
            key,
            LoadingCover {
                _task: task,
                views: HashSet::from([view]),
            },
        );
        fallback
    }

    fn loaded(key: CoverKey, used: Instant, image: Option<Arc<RenderImage>>, cx: &mut App) {
        let covers = cx.global_mut::<Self>();
        let Some(loading) = covers.loading.remove(&key) else {
            return;
        };
        if let Some(image) = image {
            let bytes = image.as_bytes(0).unwrap().len();
            covers.bytes += bytes;
            covers
                .decoded
                .insert(key, DecodedCover { image, bytes, used });
        } else {
            covers.forget_home_cover(&key);
            if covers.failed.len() == MAX_FAILURES {
                covers.failed.pop_front();
            }
            covers.failed.push_back((key, Instant::now() + RETRY_DELAY));
        }
        let mut waiters = mem::take(&mut covers.waiting_for_capacity);
        waiters.extend(loading.views);
        Self::trim(cx);
        for view in waiters {
            cx.notify(view);
        }
    }

    fn trim(cx: &mut App) {
        let covers = cx.global_mut::<Self>();
        let mut dropped = Vec::new();
        while let Some(image) = covers.evict() {
            dropped.push(image);
        }
        for image in dropped {
            cx.drop_image(image, None);
        }
    }

    fn evict(&mut self) -> Option<Arc<RenderImage>> {
        if self.bytes <= CACHE_BYTES {
            return None;
        }
        let (key, _) = self
            .decoded
            .iter()
            .filter(|(key, _)| {
                !self
                    .windows
                    .values()
                    .any(|window| window.active.contains(key))
            })
            .min_by_key(|(_, cover)| cover.used)?;
        let key = key.clone();
        self.forget_home_cover(&key);
        self.remove_decoded(&key)
    }

    fn release_home(&mut self, id: WindowId) -> ReleasedCovers {
        let mut released = ReleasedCovers::default();
        let Some(used) = self.windows.get_mut(&id) else {
            return released;
        };
        let keys = mem::take(&mut used.home);
        used.active.retain(|key| !keys.contains(key));
        let mut recent = keys
            .iter()
            .filter_map(|key| {
                if key.tier == CoverTier::Return {
                    return None;
                }
                self.decoded.get(key).map(|cover| (cover.used, key))
            })
            .collect::<Vec<_>>();
        recent.sort_unstable_by_key(|(used, _)| std::cmp::Reverse(*used));
        let recent = recent
            .into_iter()
            .take(RETAINED_HOME_COVERS)
            .map(|(_, key)| (*key).clone())
            .collect::<HashSet<_>>();
        let loading_count = self.loading.len();
        for key in keys {
            if key.tier == CoverTier::Return {
                continue;
            }
            if self
                .windows
                .values()
                .any(|window| window.active.contains(&key) || window.home.contains(&key))
            {
                released
                    .shared
                    .extend(self.decoded.get(&key).map(|cover| cover.image.clone()));
            } else {
                self.loading.remove(&key);
                if let Some(image) = self.remove_decoded(&key) {
                    if recent.contains(&key) {
                        self.retain_small_cover(key.url, &image);
                    }
                    released.unshared.push(image);
                }
            }
        }
        if loading_count != self.loading.len() {
            released.waiters = mem::take(&mut self.waiting_for_capacity);
        }
        let mut small = self
            .decoded
            .iter()
            .filter_map(|(key, cover)| {
                (key.tier == CoverTier::Return
                    && !self.windows.values().any(|used| used.active.contains(key)))
                .then(|| (cover.used, key.clone()))
            })
            .collect::<Vec<_>>();
        small.sort_unstable_by_key(|(used, _)| std::cmp::Reverse(*used));
        for (_, key) in small.into_iter().skip(RETAINED_HOME_COVERS) {
            self.forget_home_cover(&key);
            released.unshared.extend(self.remove_decoded(&key));
        }
        released
    }

    fn retain_small_cover(&mut self, url: Arc<str>, image: &RenderImage) {
        let key = CoverKey {
            url,
            tier: CoverTier::Return,
        };
        if self.decoded.contains_key(&key) {
            return;
        }
        let size = image.size(0);
        let width: u32 = size.width.into();
        let height: u32 = size.height.into();
        let output = CoverTier::Return.size();
        let (max_width, max_height) = (
            u32::from(output.width.get()),
            u32::from(output.height.get()),
        );
        let Some(pixels) = image.as_bytes(0) else {
            return;
        };
        if width == 0
            || height == 0
            || (width <= max_width && height <= max_height)
            || pixels.len() != (width as usize * height as usize * 4)
        {
            return;
        }
        let ratio = (f64::from(max_width) / f64::from(width))
            .min(f64::from(max_height) / f64::from(height));
        let w = ((f64::from(width) * ratio).round() as u32).max(1);
        let h = ((f64::from(height) * ratio).round() as u32).max(1);
        let bgra = image::RgbaImage::from_fn(w, h, |x, y| {
            let index = ((y * height / h * width + x * width / w) * 4) as usize;
            image::Rgba([
                pixels[index],
                pixels[index + 1],
                pixels[index + 2],
                pixels[index + 3],
            ])
        });
        let bytes = bgra.len();
        let image = Arc::new(RenderImage::new(smallvec![image::Frame::new(bgra)]));
        self.bytes += bytes;
        self.decoded.insert(
            key,
            DecodedCover {
                image,
                bytes,
                used: Instant::now(),
            },
        );
    }

    fn forget_home_cover(&mut self, key: &CoverKey) {
        for window in self.windows.values_mut() {
            window.home.remove(key);
        }
    }

    fn remove_decoded(&mut self, key: &CoverKey) -> Option<Arc<RenderImage>> {
        let cover = self.decoded.remove(key)?;
        self.bytes -= cover.bytes;
        Some(cover.image)
    }
}

pub(crate) fn begin_feed_cover_frame(window: &Window, frame: FeedCoverFrame, cx: &mut App) {
    FeedCovers::ensure(cx);
    let covers = cx.global_mut::<FeedCovers>();
    let used = covers
        .windows
        .entry(window.window_handle().window_id())
        .or_default();
    used.begin_frame(frame);
    if covers.bytes > CACHE_BYTES {
        cx.defer(FeedCovers::trim);
    }
}

pub(crate) fn release_home_covers(window: &mut Window, cx: &mut App) {
    if !cx.has_global::<FeedCovers>() {
        return;
    }
    let released = cx
        .global_mut::<FeedCovers>()
        .release_home(window.window_handle().window_id());
    for image in released.shared {
        let _ = window.drop_image(image);
    }
    for image in released.unshared {
        cx.drop_image(image, Some(window));
    }
    for view in released.waiters {
        cx.notify(view);
    }
}

pub(super) fn clear(window: &mut Window, cx: &mut App) {
    if cx.has_global::<FeedCovers>() {
        let covers = mem::take(cx.global_mut::<FeedCovers>());
        for cover in covers.decoded.into_values() {
            cx.drop_image(cover.image, Some(window));
        }
    }
}

pub(crate) fn feed_cover(url: Option<&str>) -> Div {
    div().size_full().child(FeedCover(url.map(Arc::from)))
}

pub(crate) fn load_feed_cover(
    url: &str,
    window: &Window,
    cx: &mut App,
) -> Option<Arc<RenderImage>> {
    let tier = CoverTier::for_scale_factor(window.scale_factor());
    FeedCovers::image(
        CoverKey {
            url: Arc::from(url),
            tier,
        },
        window,
        cx,
    )
}

pub(crate) fn present_feed_cover(image: Option<Arc<RenderImage>>, opacity: f32, cx: &App) -> Div {
    let cover = cover_placeholder(cx);
    if let Some(image) = image.filter(|_| opacity > 0.) {
        cover.child(
            div()
                .size_full()
                .opacity(opacity)
                .child(canvas(move |_, _, _| image, paint_cover).size_full()),
        )
    } else {
        cover
    }
}

fn cover_placeholder(cx: &App) -> Div {
    div()
        .size_full()
        .rounded(super::COVER_RADIUS)
        .bg(cx.theme().skeleton)
}

fn paint_cover(
    bounds: gpui_kit::Bounds<gpui_kit::Pixels>,
    image: Arc<RenderImage>,
    window: &mut Window,
    _: &mut App,
) {
    if bounds.intersects(&window.content_mask().bounds) {
        let image_bounds = ObjectFit::Cover.get_bounds(bounds, image.size(0));
        let _ = window.paint_image(
            bounds,
            image_bounds,
            super::COVER_RADIUS.into(),
            image,
            0,
            false,
        );
    }
}

#[derive(IntoElement)]
struct FeedCover(Option<Arc<str>>);

impl RenderOnce for FeedCover {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        cover_placeholder(cx).children(self.0.map(|url| {
            canvas(
                move |bounds, window, cx| {
                    if bounds.is_empty() {
                        return None;
                    }
                    let tier = CoverTier::for_scale_factor(window.scale_factor());
                    FeedCovers::image(CoverKey { url, tier }, window, cx)
                },
                |bounds, image, window, cx| {
                    if let Some(image) = image {
                        paint_cover(bounds, image, window, cx);
                    }
                },
            )
            .size_full()
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::DynamicImage;

    #[test]
    fn feed_cover_profiles_use_display_scale() {
        for (scale, expected) in [(1., (480, 270)), (1.25, (672, 378)), (2., (672, 378))] {
            let size = CoverTier::for_scale_factor(scale).size();
            assert_eq!((size.width.get(), size.height.get()), expected);
        }
    }

    #[test]
    fn adjacent_playback_keeps_the_browse_frame_covers_active() {
        for frame in [FeedCoverFrame::Home, FeedCoverFrame::Search] {
            let mut window = CoverWindow::default();
            window.begin_frame(frame);
            let cover = CoverKey {
                url: Arc::from("browse"),
                tier: CoverTier::High,
            };
            window.use_cover(cover.clone());

            window.begin_frame(FeedCoverFrame::AdjacentPlayback);
            window.begin_frame(FeedCoverFrame::AdjacentPlayback);
            assert!(window.active.contains(&cover));

            window.begin_frame(FeedCoverFrame::Other);
            assert!(!window.active.contains(&cover));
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
            tier: CoverTier::Standard,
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
                active: HashSet::new(),
            },
        );
        covers
            .windows
            .entry(search)
            .or_default()
            .active
            .insert(visible.clone());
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
            tier: CoverTier::High,
        };
        let full = render_cover(DynamicImage::new_rgba8(672, 378));
        let bytes = full.as_bytes(0).unwrap().len();
        covers.bytes = bytes;
        covers.decoded.insert(
            key.clone(),
            DecodedCover {
                image: full,
                bytes,
                used: Instant::now(),
            },
        );
        covers
            .windows
            .entry(window)
            .or_default()
            .home
            .insert(key.clone());
        let released = covers.release_home(window);
        assert_eq!(released.unshared.len(), 1);
        assert!(!covers.decoded.contains_key(&key));
        assert_eq!(covers.bytes, 192 * 108 * 4);
        assert!(matches!(
            covers.cached(&key.url, Instant::now()),
            Some((
                CoverKey {
                    tier: CoverTier::Return,
                    ..
                },
                _
            ))
        ));
    }

    #[test]
    fn releasing_home_covers_cancels_unshared_in_flight_decodes() {
        let mut covers = FeedCovers::default();
        let home = WindowId::from(1);
        let other = WindowId::from(2);
        let owned = CoverKey {
            url: Arc::from("owned"),
            tier: CoverTier::High,
        };
        let shared = CoverKey {
            url: Arc::from("shared"),
            tier: CoverTier::High,
        };
        for key in [owned.clone(), shared.clone()] {
            covers.loading.insert(
                key.clone(),
                LoadingCover {
                    _task: Task::ready(()),
                    views: HashSet::new(),
                },
            );
            covers.windows.entry(home).or_default().home.insert(key);
        }
        covers
            .windows
            .entry(other)
            .or_default()
            .active
            .insert(shared.clone());

        covers.release_home(home);

        assert!(!covers.loading.contains_key(&owned));
        assert!(covers.loading.contains_key(&shared));
    }

    #[test]
    fn cached_feed_cover_uses_the_sharpest_available_image() {
        let mut covers = FeedCovers::default();
        let url = Arc::<str>::from("https://i0.hdslb.com/cover.jpg");
        let now = Instant::now();
        for tier in [CoverTier::Standard, CoverTier::High] {
            let image = render_cover(DynamicImage::new_rgba8(1, 1));
            covers.decoded.insert(
                CoverKey {
                    url: url.clone(),
                    tier,
                },
                DecodedCover {
                    image: image.clone(),
                    bytes: 4,
                    used: now,
                },
            );
            let (_, displayed) = covers.cached(&url, now).unwrap();
            assert!(Arc::ptr_eq(&displayed, &image));
        }
    }
}
