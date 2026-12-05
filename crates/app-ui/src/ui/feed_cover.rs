use std::{
    collections::{HashMap, HashSet, VecDeque},
    mem,
    num::NonZeroU16,
    sync::Arc,
    time::{Duration, Instant},
};

use app_core::CoverSize;
use gpui_kit::{
    App, Div, EntityId, Global, ObjectFit, RenderImage, RenderOnce, Task, Window, WindowId, canvas,
    component::ActiveTheme, div, prelude::*,
};
use image::{DynamicImage, imageops::FilterType};

use super::render_cover;

const CACHE_BYTES: usize = 16 * 1024 * 1024;
const MAX_LOADS: usize = 16;
const MAX_FAILURES: usize = 64;
const RETRY_DELAY: Duration = Duration::from_secs(30);

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum CoverTier {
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

#[derive(Default)]
struct FeedCovers {
    loading: HashMap<CoverKey, LoadingCover>,
    decoded: HashMap<CoverKey, DecodedCover>,
    failed: VecDeque<(CoverKey, Instant)>,
    waiting_for_capacity: HashSet<EntityId>,
    active: HashMap<WindowId, HashSet<CoverKey>>,
    bytes: usize,
}

impl Global for FeedCovers {}

impl FeedCovers {
    fn cached(&mut self, url: &Arc<str>, now: Instant) -> Option<(CoverKey, Arc<RenderImage>)> {
        [CoverTier::High, CoverTier::Standard]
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

    fn image(key: CoverKey, window: &Window, cx: &mut App) -> Option<Arc<RenderImage>> {
        if !cx.has_global::<Self>() {
            cx.set_global(Self::default());
            cx.on_window_closed(|cx, window| {
                cx.global_mut::<Self>().active.remove(&window);
                Self::trim(cx);
            })
            .detach();
        }

        let now = Instant::now();
        let covers = cx.global_mut::<Self>();
        let cached = covers.cached(&key.url, now);
        let active = covers
            .active
            .entry(window.window_handle().window_id())
            .or_default();
        let fallback = if let Some((displayed, image)) = cached {
            let sufficient = displayed.tier >= key.tier;
            active.insert(displayed);
            if sufficient {
                return Some(image);
            }
            Some(image)
        } else {
            None
        };
        active.insert(key.clone());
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
            loading.views.insert(view);
            return fallback;
        }
        if covers.loading.len() >= MAX_LOADS {
            covers.waiting_for_capacity.insert(view);
            return fallback;
        }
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
            .filter(|(key, _)| !self.active.values().any(|active| active.contains(key)))
            .min_by_key(|(_, cover)| cover.used)?;
        let cover = self.decoded.remove(&key.clone())?;
        self.bytes -= cover.bytes;
        Some(cover.image)
    }
}

pub(crate) fn begin_feed_cover_frame(window: &Window, cx: &mut App) {
    if cx.has_global::<FeedCovers>() {
        let covers = cx.global_mut::<FeedCovers>();
        if let Some(active) = covers.active.get_mut(&window.window_handle().window_id()) {
            active.clear();
            if covers.bytes > CACHE_BYTES {
                cx.defer(FeedCovers::trim);
            }
        }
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

#[derive(IntoElement)]
struct FeedCover(Option<Arc<str>>);

impl RenderOnce for FeedCover {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let radius = super::COVER_RADIUS;
        div()
            .size_full()
            .rounded(radius)
            .bg(cx.theme().skeleton)
            .children(self.0.map(|url| {
                canvas(
                    move |bounds, window, cx| {
                        if bounds.is_empty() {
                            return None;
                        }
                        let tier = CoverTier::for_scale_factor(window.scale_factor());
                        FeedCovers::image(CoverKey { url, tier }, window, cx)
                    },
                    move |bounds, image, window, _| {
                        if let Some(image) = image
                            && bounds.intersects(&window.content_mask().bounds)
                        {
                            let image_bounds = ObjectFit::Cover.get_bounds(bounds, image.size(0));
                            let _ = window.paint_image(
                                bounds,
                                image_bounds,
                                radius.into(),
                                image,
                                0,
                                false,
                            );
                        }
                    },
                )
                .size_full()
            }))
    }
}

fn fit_cover(picture: DynamicImage, size: CoverSize) -> DynamicImage {
    let (width, height) = (picture.width(), picture.height());
    let target_width = u32::from(size.width.get());
    let target_height = u32::from(size.height.get());
    if width <= target_width && height <= target_height {
        return picture;
    }
    let scale = (f64::from(target_width) / f64::from(width))
        .max(f64::from(target_height) / f64::from(height))
        .min(1.);
    let crop_width = ((f64::from(target_width) / scale).round() as u32).min(width);
    let crop_height = ((f64::from(target_height) / scale).round() as u32).min(height);
    let crop = picture.crop_imm(
        (width - crop_width) / 2,
        (height - crop_height) / 2,
        crop_width,
        crop_height,
    );
    if scale < 1. {
        crop.resize_exact(target_width, target_height, FilterType::Triangle)
    } else {
        crop
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn feed_cover_profiles_use_display_scale() {
        for (scale, expected) in [(1., (480, 270)), (1.25, (672, 378)), (2., (672, 378))] {
            let size = CoverTier::for_scale_factor(scale).size();
            assert_eq!((size.width.get(), size.height.get()), expected);
        }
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
