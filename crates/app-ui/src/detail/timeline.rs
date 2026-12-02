use std::{io::Cursor, num::NonZeroU64, sync::Arc};

use gpui_kit::{
    Bounds, Context, Corners, DispatchPhase, Div, HitboxBehavior, IntoElement, MouseExitEvent,
    MouseMoveEvent, PathBuilder, Pixels, RenderImage, Window,
    base::slider::{Slider, SliderIndicator, SliderThumb, SliderTrack},
    canvas,
    component::{
        button::Button,
        menu::{DropdownMenu, PopupMenuItem},
    },
    div, fill, point,
    prelude::*,
    px, relative, rgb, size,
};
use image::{ImageReader, Limits, imageops::FilterType};
use smallvec::smallvec;
use url::Url;

use app_core::{
    Application,
    links::Bvid,
    segments::Behavior,
    timeline::{Chapter, SpriteFrame, SpriteGrid, Storyboard},
};

use media_core::playback::Status;

use super::{DetailView, Playback, timestamp};

#[derive(Default)]
pub(super) struct Timeline {
    video: Option<(Bvid, NonZeroU64)>,
    heat: Option<Arc<[f32]>>,
    chapters: Arc<[Chapter]>,
    preview: Option<Preview>,
    hover: Option<Hover>,
    requests: Vec<gpui_kit::Task<()>>,
}

enum Metadata {
    Heat(Vec<f32>),
    Chapters(Vec<Chapter>),
    Storyboard(Storyboard),
}

#[derive(Clone, Copy, PartialEq)]
struct Hover {
    fraction: f32,
    width: Pixels,
}

struct Preview {
    storyboard: Storyboard,
    sheet: Option<Sheet>,
    request: Option<gpui_kit::Task<()>>,
}

struct Sheet {
    url: Url,
    image: Option<Arc<RenderImage>>,
}

impl DetailView {
    pub(super) fn load_cached_timeline(&mut self, cx: &mut Context<Self>) {
        self.clear_timeline(cx);
        if let Some(cached) = &self.cached {
            let key = cached.playlist.current();
            self.timeline.video = Some((key.bvid.clone(), key.cid));
            self.timeline.chapters = cached
                .info
                .chapters
                .iter()
                .map(|chapter| Chapter {
                    start: chapter.start,
                    end: chapter.end,
                    title: chapter.title.clone(),
                })
                .collect();
        }
    }

    pub(super) fn load_timeline(
        &mut self,
        bvid: Bvid,
        cid: NonZeroU64,
        aid: Option<NonZeroU64>,
        cx: &mut Context<Self>,
    ) {
        self.clear_timeline(cx);
        self.timeline.video = Some((bvid, cid));
        if let Some(aid) = aid {
            self.request_timeline(cx, move |api, bvid, cid| {
                api.timeline()
                    .video_heat(bvid, cid, aid)
                    .map(Metadata::Heat)
            });
        }
        self.request_timeline(cx, |api, bvid, cid| {
            api.timeline()
                .video_chapters(bvid, cid)
                .ok()
                .map(Metadata::Chapters)
        });
        self.request_timeline(cx, |api, bvid, cid| {
            api.timeline()
                .video_storyboard(bvid, cid)
                .map(Metadata::Storyboard)
        });
    }

    pub(super) fn clear_timeline(&mut self, cx: &mut Context<Self>) {
        if let Some(preview) = self.timeline.preview.take()
            && let Some(image) = preview.sheet.and_then(|sheet| sheet.image)
        {
            cx.defer(move |cx| cx.drop_image(image, None));
        }
        self.timeline = Timeline::default();
    }

    fn request_timeline(
        &mut self,
        cx: &mut Context<Self>,
        fetch: impl FnOnce(&Application, &Bvid, NonZeroU64) -> Option<Metadata> + Send + 'static,
    ) {
        let Some(video) = self.timeline.video.clone() else {
            return;
        };
        let api = self.api.clone();
        self.timeline.requests.push(cx.spawn(async move |view, cx| {
            let (bvid, cid) = video.clone();
            let data = cx
                .background_executor()
                .spawn(async move { fetch(&api, &bvid, cid) })
                .await;
            let Some(data) = data else { return };
            let _ = view.update(cx, |view, cx| {
                if view.timeline.video.as_ref() != Some(&video) {
                    return;
                }
                match data {
                    Metadata::Heat(points) => view.timeline.heat = Some(points.into()),
                    Metadata::Chapters(chapters) => view.timeline.chapters = chapters.into(),
                    Metadata::Storyboard(storyboard) => {
                        view.timeline.preview = Some(Preview {
                            storyboard,
                            sheet: None,
                            request: None,
                        });
                        view.load_hovered_sheet(cx);
                    }
                }
                cx.notify();
            });
        }));
    }

    fn load_hovered_sheet(&mut self, cx: &mut Context<Self>) {
        let Playback::Active { status, .. } = &self.playback else {
            return;
        };
        let Some(hover) = self.timeline.hover else {
            return;
        };
        let Some(preview) = &mut self.timeline.preview else {
            return;
        };
        let Some(frame) = preview
            .storyboard
            .frame_at(f64::from(hover.fraction) * status.duration)
        else {
            return;
        };
        if preview.request.is_some()
            || preview
                .sheet
                .as_ref()
                .is_some_and(|sheet| &sheet.url == frame.sheet)
        {
            return;
        }
        let url = frame.sheet.clone();
        let grid = preview.storyboard.grid();
        let api = self.api.clone();
        let video = self.timeline.video.clone();
        preview.request = Some(cx.spawn(async move |view, cx| {
            let image = cx
                .background_executor()
                .spawn({
                    let url = url.clone();
                    async move { decode_sheet(api.timeline().sprite_image(&url).ok()?, grid) }
                })
                .await;
            let _ = view.update(cx, |view, cx| {
                if view.timeline.video != video {
                    return;
                }
                let Some(preview) = &mut view.timeline.preview else {
                    return;
                };
                preview.request.take();
                if let Some(image) = preview
                    .sheet
                    .replace(Sheet { url, image })
                    .and_then(|sheet| sheet.image)
                {
                    cx.drop_image(image, None);
                }
                view.load_hovered_sheet(cx);
                cx.notify();
            });
        }));
    }

    pub(super) fn timeline(&self, status: &Status, window: &Window, cx: &Context<Self>) -> Div {
        let duration = status.duration;
        use crate::ui::theme::player as color;
        let disabled = duration <= 0. || !status.seekable;
        let percent = self.slider.read(cx).percentage().end.clamp(0., 1.);
        let focused = self.progress_focus.is_focused(window);
        let slider = Slider::new(&self.slider)
            .accessibility_label("播放进度")
            .track_focus(&self.progress_focus.clone().tab_stop(!disabled || focused))
            .disabled(disabled)
            .h(px(24.))
            .w_full()
            .child(
                SliderTrack::new(&self.slider)
                    .disabled(disabled)
                    .h_full()
                    .w_full()
                    .flex()
                    .items_center()
                    .child(
                        SliderIndicator::new(&self.slider)
                            .relative()
                            .w_full()
                            .h(px(4.))
                            .rounded(px(2.))
                            .bg(rgb(color::TRACK))
                            .child(
                                div()
                                    .w(relative(percent))
                                    .h_full()
                                    .rounded(px(2.))
                                    .bg(rgb(color::INK)),
                            )
                            .when(!disabled, |track| {
                                track.child(
                                    SliderThumb::new(&self.slider)
                                        .absolute()
                                        .left(relative(percent))
                                        .top(px(-3.))
                                        .ml(px(-5.))
                                        .size(px(10.))
                                        .rounded_full()
                                        .bg(rgb(color::INK))
                                        .when(focused, |thumb| {
                                            thumb.child(
                                                div()
                                                    .absolute()
                                                    .inset(px(-3.))
                                                    .rounded_full()
                                                    .border_1()
                                                    .border_color(rgb(color::INK)),
                                            )
                                        }),
                                )
                            }),
                    ),
            );
        let view = cx.weak_entity();
        let cursor = canvas(
            |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
            move |bounds, hitbox, window, _| {
                let moving = view.clone();
                window.on_mouse_event(move |_: &MouseExitEvent, phase, _, cx| {
                    if phase == DispatchPhase::Capture {
                        let _ = view.update(cx, |view, cx| {
                            if view.timeline.hover.take().is_some() {
                                cx.notify();
                            }
                        });
                    }
                });
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                    if phase != DispatchPhase::Capture {
                        return;
                    }
                    let width = bounds.size.width;
                    let hover = (width > px(0.) && hitbox.is_hovered(window)).then(|| Hover {
                        fraction: ((event.position.x - bounds.left()) / width).clamp(0., 1.),
                        width,
                    });
                    let _ = moving.update(cx, |view, cx| {
                        if view.timeline.hover != hover {
                            view.timeline.hover = hover;
                            view.load_hovered_sheet(cx);
                            cx.notify();
                        }
                    });
                });
            },
        )
        .absolute()
        .size_full();

        let heat = self.timeline.heat.clone();
        let chapters = self.timeline.chapters.clone();
        let segments = self.segment_markers(duration).collect::<Vec<_>>();
        let accent = rgb(crate::ui::ACCENT);
        let skip = rgb(crate::ui::Palette::DARK.success.ink);
        let mute = rgb(crate::ui::Palette::DARK.info.ink);
        let marker = rgb(color::INK);
        div()
            .relative()
            .w_full()
            .flex()
            .flex_col()
            .child(cursor)
            .when(
                heat.is_some() || !chapters.is_empty() || !segments.is_empty(),
                move |bar| {
                    bar.child(
                        canvas(
                            |_, _, _| {},
                            move |bounds, (), window, _| {
                                if let Some(heat) = heat {
                                    let mut path = PathBuilder::fill();
                                    path.move_to(bounds.bottom_left());
                                    for (index, value) in heat.iter().enumerate() {
                                        let fraction = index as f32 / (heat.len() - 1) as f32;
                                        path.line_to(point(
                                            bounds.left() + bounds.size.width * fraction,
                                            bounds.bottom() - bounds.size.height * *value,
                                        ));
                                    }
                                    path.line_to(bounds.bottom_right());
                                    path.close();
                                    if let Ok(path) = path.build() {
                                        window.paint_path(path, accent.opacity(0.36));
                                    }
                                }
                                for (behavior, _) in &segments {
                                    let [start, end] = behavior.times(duration);
                                    let x = bounds.left()
                                        + bounds.size.width * (start / duration) as f32;
                                    let width = (bounds.size.width
                                        * ((end - start) / duration) as f32)
                                        .max(px(2.));
                                    let (y, color) = match behavior {
                                        Behavior::Skip(_) => (bounds.bottom() - px(3.), skip),
                                        Behavior::Mute(_) => (bounds.bottom() - px(3.), mute),
                                        Behavior::Full => (bounds.top(), accent.opacity(0.6)),
                                        Behavior::Poi(_) => (bounds.bottom() - px(6.), accent),
                                    };
                                    let height = if matches!(behavior, Behavior::Poi(_)) {
                                        px(6.)
                                    } else {
                                        px(2.)
                                    };
                                    let left = x.min(bounds.right() - px(2.)).max(bounds.left());
                                    window.paint_quad(fill(
                                        Bounds::new(
                                            point(left, y),
                                            size(width.min(bounds.right() - left), height),
                                        ),
                                        color,
                                    ));
                                }
                                for chapter in
                                    chapters.iter().filter(|chapter| chapter.start < duration)
                                {
                                    let x = bounds.left()
                                        + bounds.size.width * (chapter.start / duration) as f32;
                                    window.paint_quad(fill(
                                        Bounds::new(
                                            point(x, bounds.bottom() - px(5.)),
                                            size(px(2.), px(5.)),
                                        ),
                                        marker,
                                    ));
                                }
                            },
                        )
                        .absolute()
                        .top_0()
                        .w_full()
                        .h(px(10.)),
                    )
                },
            )
            .child(slider)
            .children(self.timeline_preview(duration))
    }

    pub(super) fn chapter_button(
        &self,
        status: &Status,
        cx: &Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let duration = status.duration;
        let chapters = self.timeline.chapters.clone();
        if !chapters.iter().any(|chapter| chapter.start < duration) {
            return None;
        }
        let view = cx.weak_entity();
        let video = self.timeline.video.clone();
        Some(
            Button::new("video-chapters")
                .outline()
                .label("视频分段")
                .dropdown_menu(move |mut menu, _, _| {
                    for chapter in chapters.iter().filter(|chapter| chapter.start < duration) {
                        let start = chapter.start;
                        let view = view.clone();
                        let video = video.clone();
                        menu = menu.item(
                            PopupMenuItem::new(format!("{} · {}", timestamp(start), chapter.title))
                                .on_click(move |_, window, cx| {
                                    let _ = view.update(cx, |view, cx| {
                                        if view.timeline.video == video {
                                            view.seek_to(start);
                                            window.focus(&view.focus, cx);
                                            cx.notify();
                                        }
                                    });
                                }),
                        );
                    }
                    menu.max_h(px(300.)).scrollable(true)
                }),
        )
    }

    fn timeline_preview(&self, duration: f64) -> Option<Div> {
        let hover = self.timeline.hover?;
        let position = f64::from(hover.fraction) * duration;
        let mut caption = timestamp(position);
        if let Some(chapter) = self
            .timeline
            .chapters
            .iter()
            .rev()
            .find(|chapter| chapter.start <= position && position < chapter.end)
        {
            caption.push_str(" · ");
            caption.push_str(&chapter.title);
        }
        if let Some((_, label)) =
            self.segment_markers(duration)
                .find(|(behavior, _)| match behavior {
                    Behavior::Skip(interval) | Behavior::Mute(interval) => {
                        interval.contains(position)
                    }
                    Behavior::Poi(point) => (position - point).abs() < duration * 0.005,
                    Behavior::Full => false,
                })
        {
            caption.push_str(" · ");
            caption.push_str(label);
        }
        let width = px(160.).min(hover.width);
        let left = (hover.width * hover.fraction - width * 0.5).clamp(px(0.), hover.width - width);
        let picture = self.timeline.preview.as_ref().and_then(|preview| {
            let frame = preview.storyboard.frame_at(position)?;
            let sheet = preview
                .sheet
                .as_ref()
                .filter(|sheet| &sheet.url == frame.sheet)?;
            Some(sprite(
                frame,
                preview.storyboard.grid(),
                sheet.image.clone()?,
            ))
        });
        Some(
            div()
                .absolute()
                .bottom_full()
                .left(left)
                .mb_1()
                .w(width)
                .overflow_hidden()
                .rounded_md()
                .border_1()
                .border_color(rgb(self.palette.border))
                .bg(rgb(self.palette.surface))
                .shadow_md()
                .children(picture)
                .child(
                    div()
                        .px_2()
                        .py_1()
                        .text_xs()
                        .text_color(rgb(self.palette.ink))
                        .truncate()
                        .child(caption),
                ),
        )
    }
}

fn sprite(
    frame: SpriteFrame<'_>,
    grid: SpriteGrid,
    image: Arc<RenderImage>,
) -> impl IntoElement + use<> {
    let (column, row) = (frame.column, frame.row);
    canvas(
        |_, _, _| {},
        move |bounds, (), window, _| {
            let width = bounds.size.width;
            let height = bounds.size.height;
            let sheet = Bounds::new(
                point(
                    bounds.left() - width * column as f32,
                    bounds.top() - height * row as f32,
                ),
                size(width * grid.columns as f32, height * grid.rows as f32),
            );
            let _ = window.paint_image(bounds, sheet, Corners::default(), image, 0, false);
        },
    )
    .w_full()
    .h(px((160. * grid.height as f32 / grid.width as f32).min(100.)))
}

fn decode_sheet(bytes: Vec<u8>, grid: SpriteGrid) -> Option<Arc<RenderImage>> {
    let width = grid.columns * grid.width;
    let height = grid.rows * grid.height;
    let mut reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(width);
    limits.max_image_height = Some(height);
    limits.max_alloc = Some(192 * 1024 * 1024);
    reader.limits(limits);
    let image = reader.decode().ok()?;
    if image.width() != width || image.height() != height {
        return None;
    }

    let scale = 1_f32
        .min(160. / grid.width as f32)
        .min(100. / grid.height as f32);
    let width = ((grid.width as f32 * scale).round() as u32).max(1) * grid.columns;
    let height = ((grid.height as f32 * scale).round() as u32).max(1) * grid.rows;
    let mut picture = image
        .resize_exact(width, height, FilterType::Triangle)
        .into_rgba8();
    for pixel in picture.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    Some(Arc::new(RenderImage::new(smallvec![image::Frame::new(
        picture
    )])))
}
