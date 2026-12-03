mod camera;

use std::{
    io::{Cursor, Write},
    sync::Arc,
};

use app_core::comments::Picture;
use gpui_kit::{
    App, Bounds, ClipboardItem, Context, CursorStyle, Div, FocusHandle, Image, ImageFormat,
    KeyDownEvent, MouseButton, ObjectFit, Pixels, Point, RenderImage, Size, Task, Window,
    WindowBounds, WindowDecorations, WindowKind, WindowOptions,
    component::{
        Disableable, Sizable,
        button::{Button, ButtonVariants},
    },
    div, img, point,
    prelude::*,
    px, rgb, rgba, size,
};
use smallvec::SmallVec;

use crate::ui::{self, Palette};

use super::{
    CloseGallery,
    export::{SaveStatus, filename, temporary_file},
};

use camera::{Camera, fit, tall};

const KEY_CONTEXT: &str = "CommentLightbox";

gpui_kit::actions!(
    comment_lightbox,
    [ClosePhoto, CopyPhoto, SavePhoto, PreviousPhoto, NextPhoto]
);

pub(crate) fn bind_keys(cx: &mut App) {
    use gpui_kit::{KeyBinding, NoAction};

    let context = Some(KEY_CONTEXT);
    cx.bind_keys([
        KeyBinding::new("escape", ClosePhoto, context),
        KeyBinding::new("left", PreviousPhoto, context),
        KeyBinding::new("right", NextPhoto, context),
        KeyBinding::new("cmd-c", CopyPhoto, context),
        KeyBinding::new("ctrl-c", CopyPhoto, context),
        KeyBinding::new("cmd-s", SavePhoto, context),
        KeyBinding::new("ctrl-s", SavePhoto, context),
        KeyBinding::new("tab", NoAction, context),
        KeyBinding::new("shift-tab", NoAction, context),
    ]);
}

#[derive(gpui_kit::Action, Clone, PartialEq)]
#[action(no_json)]
pub(crate) struct OpenLightbox {
    pub pictures: Arc<[Picture]>,
    pub index: usize,
}

#[derive(Clone)]
struct Photo {
    original: Arc<Image>,
    pixels: Arc<RenderImage>,
}

enum Load {
    Loading { _task: Task<()> },
    Ready(Photo),
    Failed(String),
}

fn native_size(image: &RenderImage) -> Size<Pixels> {
    image
        .size(0)
        .map(|dimension| px(u32::from(dimension) as f32))
}

pub(crate) struct Lightbox {
    pictures: Arc<[Picture]>,
    index: usize,
    load: Load,
    rotated: Option<Arc<RenderImage>>,
    rotation: Option<Task<()>>,
    camera: Camera,
    focus: FocusHandle,
    previous_focus: Option<FocusHandle>,
    native: bool,
    saving: SaveStatus,
    copying: Option<Task<()>>,
    notice: Option<String>,
}

impl Lightbox {
    pub(crate) fn new(open: OpenLightbox, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let previous_focus = window.focused(cx);
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let load = Self::load(&open.pictures[open.index], window, cx);
        Self {
            pictures: open.pictures,
            index: open.index,
            load,
            rotated: None,
            rotation: None,
            camera: Camera::default(),
            focus,
            previous_focus,
            native: false,
            saving: SaveStatus::Ready,
            copying: None,
            notice: None,
        }
    }

    fn load(picture: &Picture, window: &Window, cx: &mut Context<Self>) -> Load {
        let url = picture.url.clone();
        let app = crate::application(cx);
        let svg = cx.svg_renderer();
        let fetch = cx.background_executor().spawn(async move {
            let bytes = app
                .catalog()
                .original_cover(&url)
                .map_err(|error| error.to_string())?;
            let format = image::guess_format(&bytes)
                .ok()
                .and_then(|format| ImageFormat::from_mime_type(format.to_mime_type()))
                .ok_or("图片格式不受支持。")?;
            let original = Arc::new(Image::from_bytes(format, bytes));
            let pixels = original
                .to_image_data(svg)
                .map_err(|error| error.to_string())?;
            Ok::<_, String>(Photo { original, pixels })
        });
        let task = cx.spawn_in(window, async move |view, cx| {
            let result = fetch.await;
            let _ = view.update_in(cx, |view, _, cx| {
                view.load = match result {
                    Ok(photo) => Load::Ready(photo),
                    Err(error) => Load::Failed(error),
                };
                cx.notify();
            });
        });
        Load::Loading { _task: task }
    }

    pub(crate) fn close(&mut self, window: Option<&mut Window>, cx: &mut Context<Self>) {
        self.release_images(cx);
        if let (Some(window), Some(previous)) = (window, self.previous_focus.take()) {
            previous.focus(window, cx);
        }
    }

    fn release_images(&mut self, cx: &mut Context<Self>) {
        let original = self.photo().map(|photo| photo.pixels.clone());
        for image in original.into_iter().chain(self.rotated.take()) {
            cx.defer(move |cx| cx.drop_image(image, None));
        }
    }

    fn dismiss(&self, window: &mut Window, cx: &mut App) {
        if self.native {
            window.remove_window();
        } else {
            window.dispatch_action(Box::new(CloseGallery), cx);
        }
    }

    fn photo(&self) -> Option<&Photo> {
        match &self.load {
            Load::Ready(photo) => Some(photo),
            _ => None,
        }
    }

    fn image(&self) -> Option<&Arc<RenderImage>> {
        self.rotated
            .as_ref()
            .or_else(|| self.photo().map(|photo| &photo.pixels))
    }

    fn turn(&mut self, amount: isize, window: &Window, cx: &mut Context<Self>) {
        if let Some(index) = self
            .index
            .checked_add_signed(amount)
            .filter(|&index| index < self.pictures.len())
        {
            self.release_images(cx);
            self.index = index;
            self.rotation = None;
            self.camera = Camera::default();
            self.notice = None;
            self.load = Self::load(&self.pictures[index], window, cx);
            cx.notify();
        }
    }

    fn zoom(
        &mut self,
        factor: f32,
        anchor: Option<Point<Pixels>>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(image) = self.image() {
            let native = native_size(image);
            let viewport = window.viewport_size();
            let scale = self.camera.scale.unwrap_or_else(|| fit(native, viewport));
            let anchor = anchor.unwrap_or(point(viewport.width / 2., viewport.height / 2.));
            self.camera
                .zoom(native, viewport, anchor, (scale * factor).clamp(0.1, 8.));
            cx.notify();
        }
    }

    fn rotate(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.rotation.is_some() {
            return;
        }
        let Some(image) = self.image().cloned() else {
            return;
        };
        let rotate = cx.background_executor().spawn(async move {
            let mut frames = SmallVec::<[image::Frame; 1]>::new();
            for index in 0..image.frame_count() {
                let extent = image.size(index);
                let pixels = image::RgbaImage::from_raw(
                    extent.width.into(),
                    extent.height.into(),
                    image.as_bytes(index)?.to_vec(),
                )?;
                frames.push(image::Frame::from_parts(
                    image::imageops::rotate90(&pixels),
                    0,
                    0,
                    image.delay(index),
                ));
            }
            Some(Arc::new(RenderImage::new(frames)))
        });
        self.rotation = Some(cx.spawn_in(window, async move |view, cx| {
            let result = rotate.await;
            let _ = view.update_in(cx, |view, _, cx| {
                view.rotation = None;
                if let Some(image) = result {
                    if let Some(previous) = view.rotated.replace(image) {
                        cx.defer(move |cx| cx.drop_image(previous, None));
                    }
                    view.camera = Camera::default();
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn copy(&mut self, cx: &mut Context<Self>) {
        if self.copying.is_some() {
            return;
        }
        let Some(photo) = self.photo().cloned() else {
            return;
        };
        if photo.original.format() == ImageFormat::Png {
            cx.write_to_clipboard(ClipboardItem::new_image(&photo.original));
            self.notice = Some("已复制图片。".into());
            cx.notify();
            return;
        }
        let copy = cx.background_executor().spawn(async move {
            let extent = photo.pixels.size(0);
            let mut pixels = photo.pixels.as_bytes(0)?.to_vec();
            for pixel in pixels.chunks_exact_mut(4) {
                pixel.swap(0, 2);
            }
            let image =
                image::RgbaImage::from_raw(extent.width.into(), extent.height.into(), pixels)?;
            let mut png = Cursor::new(Vec::new());
            image.write_to(&mut png, image::ImageFormat::Png).ok()?;
            Some(Image::from_bytes(ImageFormat::Png, png.into_inner()))
        });
        self.copying = Some(cx.spawn(async move |view, cx| {
            let image = copy.await;
            let _ = view.update(cx, |view, cx| {
                if let Some(image) = &image {
                    cx.write_to_clipboard(ClipboardItem::new_image(image));
                }
                view.copying = None;
                view.notice = Some(
                    if image.is_some() {
                        "已复制图片。"
                    } else {
                        "复制图片失败。"
                    }
                    .into(),
                );
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        if self.saving.pending() {
            return;
        }
        let Some(original) = self.photo().map(|photo| photo.original.clone()) else {
            return;
        };
        let directory = dirs::picture_dir()
            .or_else(dirs::download_dir)
            .unwrap_or_else(std::env::temp_dir);
        let extension = original.format().extension();
        let name = filename(&self.pictures[self.index].url, "bilibili-image");
        let stem = name
            .rsplit_once('.')
            .map_or(name.as_str(), |(stem, _)| stem);
        let prompt = cx.prompt_for_new_path(&directory, Some(&format!("{stem}.{extension}")));
        self.saving = SaveStatus::Pending;
        self.notice = None;
        cx.notify();
        cx.spawn(async move |view, cx| {
            let status = match prompt.await {
                Ok(Ok(Some(path))) => {
                    cx.background_executor()
                        .spawn(async move {
                            let result = (|| -> Result<(), String> {
                                let mut temp = temporary_file(&path)?;
                                temp.write_all(original.bytes())
                                    .map_err(|error| error.to_string())?;
                                temp.persist(path).map_err(|error| error.to_string())?;
                                Ok(())
                            })();
                            SaveStatus::Finished(match result {
                                Ok(()) => "已保存原图。".into(),
                                Err(error) => format!("保存失败。{error}"),
                            })
                        })
                        .await
                }
                Ok(Err(error)) => SaveStatus::Finished(format!("无法打开保存对话框。{error}")),
                _ => SaveStatus::Ready,
            };
            let _ = view.update(cx, |view, cx| {
                view.saving = status;
                cx.notify();
            });
        })
        .detach();
    }

    fn pop_out(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(photo) = self.photo().cloned() else {
            return;
        };
        let pictures = self.pictures.clone();
        let index = self.index;
        let rotated = self.rotated.clone();
        let display = window.display(cx).map(|display| display.id());
        let bounds = Bounds::centered(display, size(px(660.), px(520.)), cx);
        let options = WindowOptions {
            kind: WindowKind::Floating,
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(360.), px(280.))),
            window_decorations: Some(WindowDecorations::Client),
            titlebar: None,
            app_owns_titlebar_drag: true,
            is_minimizable: false,
            ..Default::default()
        };
        match cx.open_window(options, |window, cx| {
            cx.new(|cx| {
                let focus = cx.focus_handle();
                focus.focus(window, cx);
                Self {
                    pictures,
                    index,
                    load: Load::Ready(photo),
                    rotated,
                    rotation: None,
                    camera: Camera::default(),
                    focus,
                    previous_focus: None,
                    native: true,
                    saving: SaveStatus::Ready,
                    copying: None,
                    notice: None,
                }
            })
        }) {
            Ok(_) => self.dismiss(window, cx),
            Err(error) => {
                self.notice = Some(format!("无法打开独立窗口。{error}"));
                cx.notify();
            }
        }
    }

    fn key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let modifiers = event.keystroke.modifiers;
        if !modifiers.alt && !modifiers.platform && !modifiers.control {
            match event.keystroke.key.as_str() {
                "-" => self.zoom(0.8, None, window, cx),
                "=" | "+" => self.zoom(1.25, None, window, cx),
                "r" => self.rotate(window, cx),
                "0" => {
                    self.camera = Camera::default();
                    cx.notify();
                }
                _ => {}
            }
        }
        cx.stop_propagation();
    }

    fn toolbar(&self, scale: f32, cx: &Context<Self>) -> Div {
        let ready = self.photo().is_some();
        div()
            .absolute()
            .bottom_4()
            .left_0()
            .w_full()
            .flex()
            .justify_center()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .px_2()
                    .py_1()
                    .rounded_full()
                    .bg(rgba(0x21252cf5))
                    .border_1()
                    .border_color(rgba(0xffffff22))
                    .shadow_lg()
                    .child(
                        control("photo-smaller", "−", "缩小 (-)")
                            .disabled(!ready)
                            .on_click(
                                cx.listener(|view, _, window, cx| view.zoom(0.8, None, window, cx)),
                            ),
                    )
                    .child(
                        control("photo-fit", format!("{:.0}%", scale * 100.), "适应窗口 (0)")
                            .disabled(!ready)
                            .font_features(ui::tabular_numbers())
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.camera = Camera::default();
                                cx.notify();
                            })),
                    )
                    .child(
                        control("photo-larger", "+", "放大 (+)")
                            .disabled(!ready)
                            .on_click(
                                cx.listener(|view, _, window, cx| {
                                    view.zoom(1.25, None, window, cx)
                                }),
                            ),
                    )
                    .child(
                        control("photo-rotate", "↻", "顺时针旋转 (R)")
                            .disabled(!ready || self.rotation.is_some())
                            .on_click(cx.listener(|view, _, window, cx| view.rotate(window, cx))),
                    )
                    .child(div().w(px(1.)).h_4().mx_1().bg(rgba(0xffffff25)))
                    .child(
                        control("photo-copy", "复制", "复制图片 (⌘/Ctrl+C)")
                            .disabled(!ready || self.copying.is_some())
                            .on_click(cx.listener(|view, _, _, cx| view.copy(cx))),
                    )
                    .child(
                        control("photo-save", "保存", "保存原图 (⌘/Ctrl+S)")
                            .disabled(!ready || self.saving.pending())
                            .on_click(cx.listener(|view, _, _, cx| view.save(cx))),
                    )
                    .when(!self.native, |bar| {
                        bar.child(
                            control("photo-pop", "独立窗口", "独立窗口打开")
                                .disabled(!ready)
                                .on_click(
                                    cx.listener(|view, _, window, cx| view.pop_out(window, cx)),
                                ),
                        )
                    })
                    .when(self.pictures.len() > 1, |bar| {
                        bar.child(
                            div()
                                .px_2()
                                .text_xs()
                                .text_color(rgb(Palette::DARK.muted))
                                .font_features(ui::tabular_numbers())
                                .child(format!("{} / {}", self.index + 1, self.pictures.len())),
                        )
                    }),
            )
    }
}

fn control(
    id: &'static str,
    label: impl Into<gpui_kit::SharedString>,
    tooltip: &'static str,
) -> Button {
    Button::new(id)
        .ghost()
        .small()
        .label(label)
        .tooltip(tooltip)
        .accessibility_label(tooltip)
        .text_color(rgb(Palette::DARK.ink))
}

impl Render for Lightbox {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let viewport = window.viewport_size();
        let image = self.image().cloned();
        let extent = image.as_deref().map(native_size);
        let frame = extent.map(|native| self.camera.frame(native, viewport));
        let scale = extent.map_or(1., |native| {
            self.camera.scale.unwrap_or_else(|| fit(native, viewport))
        });
        let metadata = self.photo().map(|photo| {
            let size = photo.pixels.size(0);
            format!(
                "{} × {} · {}",
                u32::from(size.width),
                u32::from(size.height),
                photo.original.format().extension().to_ascii_uppercase()
            )
        });
        let can_pan = extent.is_some_and(|native| {
            scale > fit(native, viewport)
                || (tall(native) && native.height * scale > viewport.height - px(128.))
        });
        let notice = self.notice.as_deref().or_else(|| self.saving.message());
        div()
            .id("comment-lightbox")
            .absolute()
            .inset_0()
            .occlude()
            .overflow_hidden()
            .bg(rgba(if self.native { 0x0a0c10ff } else { 0x0a0c10d9 }))
            .text_color(rgb(Palette::DARK.ink))
            .track_focus(&self.focus)
            .key_context(KEY_CONTEXT)
            .on_action(cx.listener(|view, _: &ClosePhoto, window, cx| view.dismiss(window, cx)))
            .on_action(cx.listener(|view, _: &CopyPhoto, _, cx| view.copy(cx)))
            .on_action(cx.listener(|view, _: &SavePhoto, _, cx| view.save(cx)))
            .on_action(cx.listener(|view, _: &PreviousPhoto, window, cx| view.turn(-1, window, cx)))
            .on_action(cx.listener(|view, _: &NextPhoto, window, cx| view.turn(1, window, cx)))
            .on_key_down(cx.listener(Self::key_down))
            .on_pinch(
                cx.listener(|view, event: &gpui_kit::PinchEvent, window, cx| {
                    if event.delta.is_finite() && event.delta != 0. {
                        view.zoom(1. + event.delta, Some(event.position), window, cx);
                    }
                    cx.stop_propagation();
                }),
            )
            .child(
                div()
                    .id("lightbox-canvas")
                    .absolute()
                    .inset_0()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |view, event: &gpui_kit::MouseDownEvent, _, cx| {
                            if can_pan && frame.is_some_and(|frame| frame.contains(&event.position))
                            {
                                view.camera.drag = Some(event.position);
                                cx.notify();
                            }
                        }),
                    )
                    .on_mouse_move(cx.listener(
                        move |view, event: &gpui_kit::MouseMoveEvent, _, cx| {
                            if let (Some(previous), Some(native)) = (view.camera.drag, extent) {
                                if event.pressed_button != Some(MouseButton::Left) {
                                    view.camera.drag = None;
                                } else {
                                    view.camera.pan(native, viewport, event.position - previous);
                                    view.camera.drag = Some(event.position);
                                }
                                cx.notify();
                            }
                        },
                    ))
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|view, _, _, cx| {
                            view.camera.drag = None;
                            cx.notify();
                        }),
                    )
                    .on_mouse_up_out(
                        MouseButton::Left,
                        cx.listener(|view, _, _, cx| {
                            view.camera.drag = None;
                            cx.notify();
                        }),
                    )
                    .on_click(cx.listener(move |view, event, window, cx| {
                        let gpui_kit::ClickEvent::Mouse(event) = event else {
                            return;
                        };
                        if frame.is_some_and(|bounds| bounds.contains(&event.down.position)) {
                            if event.up.click_count == 2
                                && let Some(native) = extent
                            {
                                if view.camera.scale.is_some() {
                                    view.camera = Camera::default();
                                } else {
                                    view.camera.zoom(native, viewport, event.up.position, 1.);
                                }
                                cx.notify();
                            }
                        } else if !view.native
                            && (event.up.position - event.down.position).magnitude() < 5.
                        {
                            view.dismiss(window, cx);
                        }
                    }))
                    .on_scroll(cx.listener(
                        move |view, event: &gpui_kit::ScrollEvent, window, cx| {
                            let delta = event.delta.pixel_delta(px(24.));
                            if let (Some(native), Some(frame)) = (extent, frame)
                                && tall(native)
                                && frame.size.height > viewport.height - px(128.)
                                && !event.modifiers.control
                                && !event.modifiers.platform
                            {
                                view.camera.pan(native, viewport, delta);
                                cx.notify();
                            } else if delta.y != px(0.) {
                                view.zoom(
                                    (f32::from(delta.y) * 0.004).clamp(-0.5, 0.5).exp(),
                                    Some(event.position),
                                    window,
                                    cx,
                                );
                            }
                            cx.stop_propagation();
                        },
                    ))
                    .children(image.zip(frame).map(|(image, frame)| {
                        div()
                            .absolute()
                            .left(frame.origin.x)
                            .top(frame.origin.y)
                            .w(frame.size.width)
                            .h(frame.size.height)
                            .cursor(if self.camera.drag.is_some() {
                                CursorStyle::ClosedHand
                            } else if can_pan {
                                CursorStyle::OpenHand
                            } else {
                                CursorStyle::ZoomIn
                            })
                            .child(
                                img(image)
                                    .id(("lightbox-picture", self.index))
                                    .size_full()
                                    .object_fit(ObjectFit::Fill),
                            )
                    }))
                    .children(match &self.load {
                        Load::Loading { .. } => Some(
                            div()
                                .absolute()
                                .inset_0()
                                .flex()
                                .items_center()
                                .justify_center()
                                .child("正在加载原图…"),
                        ),
                        Load::Failed(error) => Some(
                            div()
                                .absolute()
                                .inset_0()
                                .flex()
                                .flex_col()
                                .gap_2()
                                .items_center()
                                .justify_center()
                                .child(format!("无法加载原图。{error}"))
                                .child(control("photo-retry", "重试", "重新加载原图").on_click(
                                    cx.listener(|view, _, window, cx| {
                                        view.load =
                                            Self::load(&view.pictures[view.index], window, cx);
                                        cx.notify();
                                    }),
                                )),
                        ),
                        Load::Ready(_) => None,
                    }),
            )
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .w_full()
                    .h(px(44.))
                    .px_3()
                    .flex()
                    .items_center()
                    .justify_end()
                    .when(self.native, |bar| {
                        bar.child(
                            div()
                                .flex_1()
                                .h_full()
                                .on_mouse_down(MouseButton::Left, |_, window, _| {
                                    window.start_window_move()
                                }),
                        )
                    })
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .children(metadata.map(|text| {
                                div()
                                    .text_xs()
                                    .text_color(rgb(Palette::DARK.muted))
                                    .font_features(ui::tabular_numbers())
                                    .child(text)
                            }))
                            .child(control("photo-close", "×", "关闭 (Esc)").on_click(
                                cx.listener(|view, _, window, cx| view.dismiss(window, cx)),
                            )),
                    ),
            )
            .when(self.pictures.len() > 1, |root| {
                root.child(
                    div()
                        .absolute()
                        .left_2()
                        .top(gpui_kit::relative(0.5))
                        .rounded_full()
                        .bg(rgba(0x21252cdd))
                        .child(
                            control("photo-prev", "‹", "上一张 (←)")
                                .disabled(self.index == 0)
                                .on_click(
                                    cx.listener(|view, _, window, cx| view.turn(-1, window, cx)),
                                ),
                        ),
                )
                .child(
                    div()
                        .absolute()
                        .right_2()
                        .top(gpui_kit::relative(0.5))
                        .rounded_full()
                        .bg(rgba(0x21252cdd))
                        .child(
                            control("photo-next", "›", "下一张 (→)")
                                .disabled(self.index + 1 >= self.pictures.len())
                                .on_click(
                                    cx.listener(|view, _, window, cx| view.turn(1, window, cx)),
                                ),
                        ),
                )
            })
            .children(notice.map(|notice| {
                div()
                    .absolute()
                    .left_0()
                    .bottom_16()
                    .w_full()
                    .flex()
                    .justify_center()
                    .child(
                        div()
                            .rounded_full()
                            .bg(rgba(0x21252cf5))
                            .px_3()
                            .py_1()
                            .text_sm()
                            .child(notice.to_owned()),
                    )
            }))
            .child(self.toolbar(scale, cx))
    }
}
