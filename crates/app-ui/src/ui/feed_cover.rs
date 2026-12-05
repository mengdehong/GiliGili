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

#[derive(Clone, PartialEq, Eq, Hash)]
struct CoverKey {
    url: Arc<str>,
    size: CoverSize,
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
        covers
            .active
            .entry(window.window_handle().window_id())
            .or_default()
            .insert(key.clone());
        if let Some(cover) = covers.decoded.get_mut(&key) {
            cover.used = now;
            return Some(cover.image.clone());
        }
        while covers
            .failed
            .front()
            .is_some_and(|(_, retry)| *retry <= now)
        {
            covers.failed.pop_front();
        }
        if covers.failed.iter().any(|(failed, _)| *failed == key) {
            return None;
        }

        let view = window.current_view();
        if let Some(loading) = covers.loading.get_mut(&key) {
            loading.views.insert(view);
            return None;
        }
        if covers.loading.len() >= MAX_LOADS {
            covers.waiting_for_capacity.insert(view);
            return None;
        }
        let app = crate::application(cx);
        let source = key.clone();
        let load = cx.background_spawn(async move {
            let bytes = app
                .catalog()
                .sized_cover(&source.url, source.size)
                .map_err(|error| eprintln!("请求首页封面失败：{error}"))
                .ok()?;
            let picture = image::load_from_memory(&bytes)
                .map_err(|error| eprintln!("解码首页封面失败：{error}"))
                .ok()?;
            Some(render_cover(fit_cover(picture, source.size)))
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
        None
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
                        let scale = window.scale_factor();
                        let width = f32::from(bounds.size.width) * scale;
                        let height = f32::from(bounds.size.height) * scale;
                        let size = cover_size(width, height)?;
                        FeedCovers::image(CoverKey { url, size }, window, cx)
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

fn cover_size(width: f32, height: f32) -> Option<CoverSize> {
    if width <= 0. || height <= 0. {
        return None;
    }
    const WIDTH_STEP: u16 = 32;
    const HEIGHT_STEP: u16 = 18;
    let steps = (width / f32::from(WIDTH_STEP))
        .max(height / f32::from(HEIGHT_STEP))
        .ceil() as u16;
    let steps = steps.min(u16::MAX / WIDTH_STEP);
    Some(CoverSize {
        width: NonZeroU16::new(steps * WIDTH_STEP)?,
        height: NonZeroU16::new(steps * HEIGHT_STEP)?,
    })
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
