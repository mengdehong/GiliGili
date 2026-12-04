use std::time::Duration;

use app_core::{links::VideoId, original_image_url};
use gpui_kit::{
    ClipboardItem, Context, Div, FontWeight, MouseButton, ObjectFit, Pixels, Point, Stateful, Task,
    Window,
    base::{SelectableText, TextSelection},
    component::{Disableable, WindowExt, button::Button},
    div,
    prelude::*,
    px, rgb, rgba,
};

use crate::{
    MainView,
    ui::{self, Palette},
};

use super::{CloseGallery, Content, Gallery, Photo, Save};

const HOLD: Duration = Duration::from_millis(500);
const HOLD_SLOP: f64 = 6.;

#[derive(Clone, PartialEq)]
pub(crate) struct VideoCover {
    id: VideoId,
    title: String,
    photo: Photo,
}

impl VideoCover {
    pub(crate) fn new(id: &VideoId, title: &str, cover: Option<&str>) -> Option<Self> {
        let url = original_image_url(cover?)?;
        Some(Self {
            id: id.clone(),
            title: title.to_owned(),
            photo: Photo {
                still: url.to_string(),
                motion: None,
            },
        })
    }

    pub(crate) fn bind(card: Stateful<Div>, cover: Option<Self>) -> Stateful<Div> {
        let Some(cover) = cover else { return card };
        card.on_mouse_down(MouseButton::Left, move |event, window, cx| {
            window.dispatch_action(
                Box::new(CoverActivation::Hold(cover.clone(), event.position)),
                cx,
            );
        })
    }
}

#[derive(gpui_kit::Action, Clone, PartialEq)]
#[action(no_json)]
pub(crate) enum CoverActivation {
    Open(VideoCover),
    Hold(VideoCover, Point<Pixels>),
}

pub(crate) struct CoverPress {
    origin: Point<Pixels>,
    _task: Task<()>,
}

impl MainView {
    pub(crate) fn activate_cover(
        &mut self,
        activation: &CoverActivation,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match activation {
            CoverActivation::Open(cover) => {
                self.cover_press.take();
                self.open_video_cover(cover.clone(), window, cx);
            }
            CoverActivation::Hold(cover, position) => {
                let cover = cover.clone();
                let origin = *position;
                let task = cx.spawn_in(window, async move |view, cx| {
                    cx.background_executor().timer(HOLD).await;
                    let _ = view.update_in(cx, |view, window, cx| {
                        view.cover_press.take();
                        if window.is_window_active()
                            && (window.mouse_position() - origin).magnitude() <= HOLD_SLOP
                        {
                            view.open_video_cover(cover, window, cx);
                        }
                    });
                });
                self.cover_press = Some(CoverPress {
                    origin,
                    _task: task,
                });
            }
        }
    }

    pub(crate) fn move_cover_press(&mut self, event: &gpui_kit::MouseMoveEvent) {
        if self.cover_press.as_ref().is_some_and(|press| {
            event.pressed_button != Some(MouseButton::Left)
                || (event.position - press.origin).magnitude() > HOLD_SLOP
        }) {
            self.cover_press.take();
        }
    }

    fn open_video_cover(&mut self, cover: VideoCover, window: &mut Window, cx: &mut Context<Self>) {
        self.close_gallery(Some(window), cx);
        TextSelection::clear(window, cx);
        let content = Content::Cover(Panel {
            cover,
            later: Later::Ready,
        });
        self.gallery =
            Some(cx.new(|cx| Gallery::with_content(content, self.settings.live_photo, window, cx)));
        cx.notify();
    }
}

enum Later {
    Ready,
    Adding,
    Added,
    Failed(String),
}

pub(super) struct Panel {
    cover: VideoCover,
    later: Later,
}

impl Panel {
    pub(super) fn photo(&self) -> &Photo {
        &self.cover.photo
    }
}

impl Gallery {
    fn add_cover_to_watch_later(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Content::Cover(panel) = &mut self.content else {
            return;
        };
        if matches!(panel.later, Later::Adding | Later::Added) {
            return;
        }
        let api = crate::application(cx);
        let client = match api.space_client() {
            Ok(client) => client,
            Err(error) => {
                panel.later = Later::Failed(error.to_string());
                cx.notify();
                return;
            }
        };
        let id = panel.cover.id.clone();
        panel.later = Later::Adding;
        cx.notify();
        cx.spawn_in(window, async move |view, cx| {
            let submitted = id.clone();
            let result = cx
                .background_executor()
                .spawn(async move { client.add_watch_later(&id) })
                .await;
            let _ = view.update_in(cx, |view, window, cx| {
                if let Content::Cover(panel) = &mut view.content
                    && panel.cover.id == submitted
                    && matches!(panel.later, Later::Adding)
                {
                    panel.later = match result {
                        Ok(()) => {
                            window.push_notification("已加入稍后再看", cx);
                            Later::Added
                        }
                        Err(error) => Later::Failed(error.to_string()),
                    };
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(super) fn cover_panel(&self, panel: &Panel, window: &Window, cx: &Context<Self>) -> Div {
        let viewport = window.viewport_size();
        let width = (viewport.width - px(32.)).clamp(px(1.), px(720.));
        let height = (width * 9. / 16.).min(viewport.height * 0.62);
        let palette = Palette::DARK;
        let title = panel.cover.title.clone();
        let link = panel.photo().still.clone();
        let open = match panel.later {
            Later::Adding => "正在添加…",
            _ => "加入稍后再看",
        };
        div()
            .absolute()
            .inset_0()
            .occlude()
            .track_focus(&self.focus)
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x101218d8))
            .child(
                div()
                    .id("video-cover")
                    .flex()
                    .flex_col()
                    .w(width)
                    .max_h(viewport.height - px(32.))
                    .overflow_y_scroll()
                    .rounded_lg()
                    .border_1()
                    .border_color(rgb(palette.border))
                    .bg(rgb(palette.surface))
                    .text_color(rgb(palette.ink))
                    .child(
                        div()
                            .h(height)
                            .flex_none()
                            .child(ui::original_image(&link, ObjectFit::Contain)),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_3()
                            .p_4()
                            .child(
                                div()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(SelectableText::new("video-cover-title", title.clone())),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        Button::new("copy-cover-title").label("复制标题").on_click(
                                            move |_, _, cx| {
                                                cx.write_to_clipboard(ClipboardItem::new_string(
                                                    title.clone(),
                                                ))
                                            },
                                        ),
                                    )
                                    .child(
                                        Button::new("copy-cover-link")
                                            .label("复制封面链接")
                                            .on_click(move |_, _, cx| {
                                                cx.write_to_clipboard(ClipboardItem::new_string(
                                                    link.clone(),
                                                ))
                                            }),
                                    )
                                    .child(
                                        Button::new("save-cover")
                                            .label("保存封面")
                                            .disabled(self.saving.pending())
                                            .on_click(cx.listener(|gallery, _, _, cx| {
                                                gallery.save(
                                                    Save::Image(gallery.photo().still.clone()),
                                                    cx,
                                                );
                                            })),
                                    )
                                    .child(
                                        Button::new("cover-watch-later")
                                            .label(open)
                                            .disabled(matches!(
                                                panel.later,
                                                Later::Adding | Later::Added
                                            ))
                                            .on_click(cx.listener(|gallery, _, window, cx| {
                                                gallery.add_cover_to_watch_later(window, cx)
                                            })),
                                    )
                                    .child(Button::new("close-cover").label("关闭").on_click(
                                        |_, window, cx| {
                                            window.dispatch_action(Box::new(CloseGallery), cx)
                                        },
                                    )),
                            )
                            .children(
                                self.saving
                                    .message()
                                    .map(|message| ui::notice(palette, message, None)),
                            )
                            .when_some(
                                match &panel.later {
                                    Later::Failed(error) => Some(error),
                                    _ => None,
                                },
                                |body, error| {
                                    body.child(ui::notice(palette, "无法加入稍后再看", Some(error)))
                                },
                            ),
                    ),
            )
    }
}
