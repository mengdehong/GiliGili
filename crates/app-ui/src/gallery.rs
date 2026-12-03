mod cover;
mod export;
mod lightbox;
mod video_card;

use app_core::{SITE, comments::Picture, image_url};
use gpui_kit::{
    ClipboardItem, Context, CursorStyle, Div, Entity, FocusHandle, MouseButton, ObjectFit, Pixels,
    Point, Task, Window, canvas,
    component::{
        Disableable,
        button::Button,
        menu::{ContextMenuExt, PopupMenuItem},
    },
    div,
    prelude::*,
    px, relative, rgb,
};
use media_core::source::{Media, MediaCandidate};
use url::Url;

use crate::{
    detail::VideoFrame,
    preferences::{LivePhotoPreview, media::MediaPrefs},
    ui::{self, Palette},
};
use media_core::{
    playback::{Command, Mode, Phase, Player, Status, SuperResolution},
    source::Source,
};

use self::export::{Save, SaveStatus};
use cover::VideoCover;
pub(crate) use lightbox::{Lightbox, OpenLightbox, bind_keys as bind_lightbox_keys};
pub(crate) use cover::{CoverActivation, CoverPress};
pub(crate) use video_card::{VideoCardAction, VideoCardMenu, VideoCreator};

#[derive(Clone, PartialEq)]
pub(crate) struct Photo {
    pub still: String,
    pub motion: Option<Url>,
}

impl From<&Picture> for Photo {
    fn from(picture: &Picture) -> Self {
        Self {
            still: picture.url.clone(),
            motion: picture.motion.clone(),
        }
    }
}

#[derive(gpui_kit::Action, Clone, PartialEq)]
#[action(no_json)]
pub(crate) struct OpenGallery {
    pub photos: Vec<Photo>,
    pub index: usize,
}

impl OpenGallery {
    pub(crate) fn open(self, window: &mut Window, cx: &mut gpui_kit::App) {
        window.dispatch_action(Box::new(self), cx);
    }
}

gpui_kit::actions!(gallery, [CloseGallery]);

struct Motion {
    player: Box<dyn Player>,
    frame: Entity<VideoFrame>,
    status: Status,
    _updates: Task<()>,
}

#[derive(Default)]
struct Zoom {
    scale: f32,
    offset: Point<Pixels>,
    drag: Option<Point<Pixels>>,
}

impl Zoom {
    fn scale(&self) -> f32 {
        1. + self.scale
    }

    fn change(&mut self, amount: f32) {
        self.scale = (self.scale + amount).clamp(0., 5.);
        if self.scale == 0. {
            self.offset = Point::default();
            self.drag = None;
        }
    }
}

pub(crate) struct Gallery {
    content: Content,
    preferred: LivePhotoPreview,
    motion: Option<Result<Motion, String>>,
    zoom: Zoom,
    saving: SaveStatus,
    focus: FocusHandle,
    previous_focus: Option<FocusHandle>,
}

enum Content {
    Photos { photos: Vec<Photo>, index: usize },
    Cover(cover::Panel),
}

impl Gallery {
    pub(crate) fn new(
        open: OpenGallery,
        preferred: LivePhotoPreview,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut gallery = Self::with_content(
            Content::Photos {
                photos: open.photos,
                index: open.index,
            },
            preferred,
            window,
            cx,
        );
        gallery.preview(window, cx);
        gallery
    }

    fn with_content(
        content: Content,
        preferred: LivePhotoPreview,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        let previous_focus = window.focused(cx);
        focus.focus(window, cx);
        Self {
            content,
            preferred,
            motion: None,
            zoom: Zoom::default(),
            saving: SaveStatus::default(),
            focus,
            previous_focus,
        }
    }

    fn photo(&self) -> &Photo {
        match &self.content {
            Content::Photos { photos, index } => &photos[*index],
            Content::Cover(panel) => panel.photo(),
        }
    }

    pub(crate) fn close(&mut self, window: Option<&mut Window>, cx: &mut Context<Self>) {
        self.stop_motion(cx);
        if let (Some(window), Some(focus)) = (window, self.previous_focus.take()) {
            focus.focus(window, cx);
        }
    }

    fn stop_motion(&mut self, cx: &mut Context<Self>) {
        if let Some(Ok(motion)) = self.motion.take()
            && let Some(image) = motion.frame.read(cx).image.clone()
        {
            cx.defer(move |cx| cx.drop_image(image, None));
        }
    }

    fn turn(&mut self, amount: isize, window: &Window, cx: &mut Context<Self>) {
        if let Content::Photos { photos, index } = &mut self.content
            && let Some(next) = index.checked_add_signed(amount)
            && next < photos.len()
        {
            *index = next;
            self.zoom = Zoom::default();
            self.preview(window, cx);
            cx.notify();
        }
    }

    fn preview(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.stop_motion(cx);
        if self.preferred == LivePhotoPreview::Video {
            self.start_motion(window, cx);
        }
    }

    fn start_motion(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some(url) = self.photo().motion.clone() else {
            return;
        };
        let source = Source::Online(Media {
            candidates: vec![MediaCandidate {
                url: url.into(),
                audio: None,
            }],
            referer: SITE.into(),
        });
        let mut output = MediaPrefs::default().output(false, SuperResolution::Off);
        output.volume.level = 0;
        let options = media_core::playback::Options {
            start: Default::default(),
            mode: Mode::Video,
            video: Default::default(),
            output,
            #[cfg(target_os = "linux")]
            target: window.video_target(),
        };
        let backend = crate::playback_backend(cx);
        self.motion = Some(
            backend
                .start(
                    source,
                    "Live Photo".into(),
                    options,
                    crate::application(cx).catalog().user_agent(),
                )
                .map(|(player, mut updates)| Motion {
                    player,
                    frame: cx.new(|_| VideoFrame::contained()),
                    status: Default::default(),
                    _updates: cx.spawn_in(window, async move |entity, cx| {
                        while let Some(update) = updates.next().await {
                            if entity
                                .update_in(cx, |gallery, window, cx| {
                                    let Some(Ok(motion)) = &mut gallery.motion else {
                                        return;
                                    };
                                    if let Some(image) =
                                        update.frame.map(crate::playback::render_frame)
                                    {
                                        motion.frame.update(cx, |frame, cx| {
                                            frame.replace(Some(image), window, cx);
                                        });
                                    }
                                    if let Some(status) = update.status {
                                        motion.status = status;
                                        cx.notify();
                                    }
                                })
                                .is_err()
                            {
                                break;
                            }
                        }
                    }),
                })
                .map_err(|error| error.to_string()),
        );
    }

    fn change_zoom(&mut self, amount: f32, cx: &mut Context<Self>) {
        if self.motion.is_none() {
            self.zoom.change(amount);
            cx.notify();
        }
    }

    fn toolbar(&self, count: usize, index: usize, cx: &Context<Self>) -> Div {
        let photo = self.photo();
        let still = self.motion.is_none();
        let navigable = count > 1;
        let (play, phase) = match &self.motion {
            Some(Ok(motion)) => match &motion.status.phase {
                Phase::Loading | Phase::Buffering => (None, Some("正在加载视频…".into())),
                Phase::Playing => (Some("暂停"), None),
                Phase::Paused => (Some("继续播放"), None),
                Phase::Ended => (Some("重播"), None),
                Phase::Failed(error) => (None, Some(format!("视频预览失败。{error}"))),
            },
            Some(Err(error)) => (None, Some(format!("视频预览失败。{error}"))),
            None => (None, None),
        };
        div()
            .flex_none()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .px_3()
            .py_2()
            .bg(rgb(Palette::DARK.surface))
            .child(
                Button::new("gallery-prev")
                    .label("上一张")
                    .disabled(index == 0)
                    .on_click(cx.listener(|gallery, _, window, cx| gallery.turn(-1, window, cx))),
            )
            .child(
                div()
                    .px_1()
                    .text_sm()
                    .child(format!("{} / {}", index + 1, count)),
            )
            .child(
                Button::new("gallery-next")
                    .label("下一张")
                    .disabled(!navigable || index + 1 == count)
                    .on_click(cx.listener(|gallery, _, window, cx| gallery.turn(1, window, cx))),
            )
            .when(still, |bar| {
                bar.child(
                    Button::new("gallery-zoom-out")
                        .label("缩小")
                        .disabled(self.zoom.scale == 0.)
                        .on_click(cx.listener(|gallery, _, _, cx| gallery.change_zoom(-0.25, cx))),
                )
                .child(
                    Button::new("gallery-zoom-reset")
                        .label(format!("{:.0}%", self.zoom.scale() * 100.))
                        .on_click(cx.listener(|gallery, _, _, cx| {
                            gallery.zoom = Zoom::default();
                            cx.notify();
                        })),
                )
                .child(
                    Button::new("gallery-zoom-in")
                        .label("放大")
                        .on_click(cx.listener(|gallery, _, _, cx| gallery.change_zoom(0.25, cx))),
                )
            })
            .when(photo.motion.is_some(), |bar| {
                bar.child(
                    Button::new("gallery-switch")
                        .label(if still {
                            "播放 Live Photo"
                        } else {
                            "查看静态图片"
                        })
                        .on_click(cx.listener(|gallery, _, window, cx| {
                            if gallery.motion.is_some() {
                                gallery.stop_motion(cx);
                            } else {
                                gallery.start_motion(window, cx);
                            }
                            cx.notify();
                        })),
                )
            })
            .children(play.map(|label| {
                Button::new("gallery-play")
                    .label(label)
                    .on_click(cx.listener(|gallery, _, _, _| {
                        if let Some(Ok(motion)) = &gallery.motion {
                            motion.player.send(if motion.status.phase == Phase::Ended {
                                Command::Replay { revision: 0 }
                            } else {
                                Command::TogglePause
                            });
                        }
                    }))
            }))
            .child(div().flex_1())
            .when(navigable, |bar| {
                bar.child(
                    Button::new("gallery-save-all")
                        .label("保存全部图片")
                        .disabled(self.saving.pending())
                        .on_click(cx.listener(|gallery, _, _, cx| {
                            if let Content::Photos { photos, .. } = &gallery.content {
                                let images =
                                    photos.iter().map(|photo| photo.still.clone()).collect();
                                gallery.save(Save::All(images), cx);
                            }
                        })),
                )
            })
            .child(
                Button::new("gallery-close")
                    .label("关闭预览")
                    .on_click(|_, window, cx| window.dispatch_action(Box::new(CloseGallery), cx)),
            )
            .children(phase.map(|notice| div().w_full().text_sm().child(notice)))
            .children(
                self.saving
                    .message()
                    .map(|notice| div().w_full().text_sm().child(notice.to_owned())),
            )
    }

    fn image(&self, cx: &Context<Self>) -> Div {
        let mut area = div()
            .flex_1()
            .min_h_0()
            .relative()
            .overflow_hidden()
            .bg(rgb(crate::ui::theme::player::CANVAS));
        if let Some(Ok(motion)) = &self.motion {
            let view = cx.weak_entity();
            area = area
                .child(div().absolute().inset_0().child(motion.frame.clone()))
                .child(
                    canvas(
                        move |bounds, window, cx| {
                            if let Some(view) = view.upgrade()
                                && let Some(Ok(motion)) = &view.read(cx).motion
                            {
                                motion.player.resize(
                                    bounds.size.width.into(),
                                    bounds.size.height.into(),
                                    window.scale_factor(),
                                );
                            }
                        },
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .inset_0(),
                );
            if motion.frame.read(cx).image.is_some() {
                return area;
            }
        }
        let scale = relative(self.zoom.scale());
        area.child(
            div()
                .absolute()
                .left(self.zoom.offset.x)
                .top(self.zoom.offset.y)
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .child(
                    div().flex_none().w(scale).h(scale).child(
                        ui::original_image(&self.photo().still, ObjectFit::Contain)
                            .bg(rgb(crate::ui::theme::player::CANVAS)),
                    ),
                ),
        )
    }
}

impl Render for Gallery {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (count, index) = match &self.content {
            Content::Photos { photos, index } => (photos.len(), *index),
            Content::Cover(panel) => return self.cover_panel(panel, window, cx),
        };
        let view = cx.weak_entity();
        let photo = self.photo().clone();
        let busy = self.saving.pending();
        let area = self
            .image(cx)
            .id("gallery-image")
            .when(self.motion.is_none(), |area| {
                area.when(self.zoom.scale > 0., |area| {
                    area.cursor(if self.zoom.drag.is_some() {
                        CursorStyle::ClosedHand
                    } else {
                        CursorStyle::OpenHand
                    })
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|gallery, event: &gpui_kit::MouseDownEvent, _, cx| {
                            gallery.zoom.drag = Some(event.position);
                            cx.notify();
                        }),
                    )
                    .on_mouse_move(cx.listener(
                        |gallery, event: &gpui_kit::MouseMoveEvent, _, cx| {
                            if let Some(start) = gallery.zoom.drag {
                                gallery.zoom.drag = Some(event.position);
                                gallery.zoom.offset += event.position - start;
                                cx.notify();
                            }
                        },
                    ))
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|gallery, _, _, cx| {
                            gallery.zoom.drag = None;
                            cx.notify();
                        }),
                    )
                    .on_mouse_up_out(
                        MouseButton::Left,
                        cx.listener(|gallery, _, _, cx| {
                            gallery.zoom.drag = None;
                            cx.notify();
                        }),
                    )
                })
                .on_scroll(cx.listener(
                    |gallery, event: &gpui_kit::ScrollEvent, _, cx| {
                        let delta = f32::from(event.delta.pixel_delta(px(22.)).y);
                        gallery.change_zoom((delta / 100.).clamp(-0.5, 0.5), cx);
                        cx.stop_propagation();
                    },
                ))
            })
            .context_menu(move |menu, _, _| {
                let still = photo.still.clone();
                let save = view.clone();
                let link = photo.still.clone();
                let mut menu = menu
                    .item(PopupMenuItem::new("保存当前图片").disabled(busy).on_click(
                        move |_, _, cx| {
                            let _ = save.update(cx, |gallery, cx| {
                                gallery.save(Save::Image(still.clone()), cx)
                            });
                        },
                    ))
                    .item(
                        PopupMenuItem::new("复制图片链接").on_click(move |_, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(link.clone()));
                        }),
                    )
                    .item(PopupMenuItem::new("在浏览器打开图片").on_click({
                        let still = photo.still.clone();
                        move |_, _, cx| {
                            if let Some(url) = image_url(&still) {
                                cx.open_url(url.as_str());
                            }
                        }
                    }));
                if let Some(video) = photo.motion.clone() {
                    let save = view.clone();
                    menu = menu.item(
                        PopupMenuItem::new("保存 Live Photo 视频")
                            .disabled(busy)
                            .on_click(move |_, _, cx| {
                                let _ = save.update(cx, |gallery, cx| {
                                    gallery.save(Save::Video(video.clone()), cx)
                                });
                            }),
                    );
                }
                menu
            });
        div()
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .flex_col()
            .bg(rgb(crate::ui::theme::player::CANVAS))
            .text_color(rgb(Palette::DARK.ink))
            .track_focus(&self.focus)
            .on_key_down(
                cx.listener(|gallery, event: &gpui_kit::KeyDownEvent, window, cx| {
                    if event.keystroke.modifiers.modified() {
                        return;
                    }
                    match event.keystroke.key.as_str() {
                        "left" => gallery.turn(-1, window, cx),
                        "right" => gallery.turn(1, window, cx),
                        "=" | "+" => gallery.change_zoom(0.25, cx),
                        "-" => gallery.change_zoom(-0.25, cx),
                        "0" => {
                            gallery.zoom = Zoom::default();
                            cx.notify();
                        }
                        _ => return,
                    }
                    cx.stop_propagation();
                }),
            )
            .child(self.toolbar(count, index, cx))
            .child(div().flex_1().min_h_0().flex().flex_col().child(area))
    }
}
