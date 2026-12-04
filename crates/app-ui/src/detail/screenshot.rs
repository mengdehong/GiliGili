use crate::shortcuts::Shortcut;
use gpui_kit::component::button::Button;

use std::{fs, path::PathBuf, sync::Arc, time::Duration};

use gpui_kit::{
    BackgroundExecutor, Context, Div, KeyDownEvent, ObjectFit, Task, Window, component::WindowExt,
    div, img, prelude::*, px, rgb, rgba,
};
use media_core::playback::{BgraImage, Player};

use crate::{playback::RenderedFrame, ui};

use super::DetailView;

#[derive(Default)]
pub(super) enum Screenshot {
    #[default]
    Idle,
    Preview(RenderedFrame),
    Saving {
        _task: Task<()>,
    },
    Notice {
        text: String,
        _timer: Task<()>,
    },
}

impl DetailView {
    pub(super) fn screenshot_button(&self, cx: &Context<Self>) -> Button {
        ui::button("screenshot", "截图", false).on_click(cx.listener(|view, _, window, cx| {
            view.close_control_panel();
            view.take_screenshot(window, cx);
            view.show_controls(window, cx);
            cx.notify();
        }))
    }

    pub(super) fn take_screenshot(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(
            self.screenshot,
            Screenshot::Preview(_) | Screenshot::Saving { .. }
        ) {
            return;
        }
        if let Some(frame) = self.frame.read(cx).current.clone() {
            self.screenshot = Screenshot::Preview(frame);
            window.focus(&self.focus, cx);
            cx.notify();
        } else {
            self.screenshot_notice("截图失败，当前画面尚未就绪。".into(), cx);
        }
    }

    pub(super) fn screenshot_key(
        &mut self,
        shortcut: Shortcut,
        event: &KeyDownEvent,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !matches!(self.screenshot, Screenshot::Preview(_))
            || !matches!(shortcut, Shortcut::Screenshot | Shortcut::SkipOrCompose)
        {
            return false;
        }
        if !event.is_held {
            self.save_screenshot(window, cx);
        }
        true
    }

    fn save_screenshot(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Screenshot::Preview(frame) = &self.screenshot else {
            return;
        };
        let player = match &self.playback {
            super::Playback::Active { player, .. } => Some(player.as_ref()),
            _ => None,
        };
        let saving = save_png(frame.clone(), player, cx.background_executor());
        self.clear_screenshot(cx);
        self.screenshot = Screenshot::Saving {
            _task: cx.spawn_in(window, async move |view, cx| {
                let result = saving.await;
                let _ = view.update_in(cx, |view, window, cx| match result {
                    Ok(path) => {
                        view.screenshot = Screenshot::Idle;
                        window.push_notification(format!("截图已保存到 {}", path.display()), cx);
                        cx.notify();
                    }
                    Err(error) => view.screenshot_notice(format!("保存截图失败。{error}"), cx),
                });
            }),
        };
        cx.notify();
    }

    pub(super) fn clear_screenshot(&mut self, cx: &mut Context<Self>) {
        if let Screenshot::Preview(frame) = std::mem::take(&mut self.screenshot)
            && !self
                .frame
                .read(cx)
                .current
                .as_ref()
                .is_some_and(|current| Arc::ptr_eq(&current.image, &frame.image))
        {
            cx.defer(move |cx| cx.drop_image(frame.image, None));
        }
    }

    fn screenshot_notice(&mut self, text: String, cx: &mut Context<Self>) {
        self.screenshot = Screenshot::Notice {
            text,
            _timer: cx.spawn(async move |view, cx| {
                cx.background_executor().timer(Duration::from_secs(6)).await;
                let _ = view.update(cx, |view, cx| {
                    view.screenshot = Screenshot::Idle;
                    cx.notify();
                });
            }),
        };
        cx.notify();
    }

    pub(super) fn screenshot_overlay(&self, cx: &Context<Self>) -> Option<Div> {
        Some(match &self.screenshot {
            Screenshot::Idle => return None,
            Screenshot::Saving { .. } => screenshot_status("正在保存截图…".into()),
            Screenshot::Notice { text, .. } => screenshot_status(text.clone()),
            Screenshot::Preview(frame) => div()
                .absolute()
                .inset_0()
                .flex()
                .justify_end()
                .items_start()
                .p_3()
                .bg(rgba(0x090c1390))
                .occlude()
                .child(
                    div()
                        .w_full()
                        .max_w(px(336.))
                        .rounded_md()
                        .p_2()
                        .bg(rgb(self.palette.surface))
                        .child(
                            div()
                                .id("screenshot-preview")
                                .relative()
                                .w_full()
                                .h(px(180.))
                                .overflow_hidden()
                                .bg(rgb(ui::theme::player::CANVAS))
                                .cursor_pointer()
                                .child(
                                    img(frame.image.clone())
                                        .absolute()
                                        .inset_0()
                                        .size_full()
                                        .object_fit(ObjectFit::Contain),
                                )
                                .on_click(cx.listener(|view, _, window, cx| {
                                    view.save_screenshot(window, cx)
                                })),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .pt_2()
                                .gap_2()
                                .child(div().text_sm().child("点击图片或按 S / Enter 保存"))
                                .child(ui::button("close-screenshot", "关闭", false).on_click(
                                    cx.listener(|view, _, _, cx| {
                                        view.clear_screenshot(cx);
                                        cx.notify();
                                    }),
                                )),
                        ),
                ),
        })
    }
}

fn screenshot_status(text: String) -> Div {
    div()
        .absolute()
        .top_3()
        .right_3()
        .left_3()
        .flex()
        .justify_end()
        .child(
            div()
                .rounded_md()
                .bg(rgba(ui::theme::player::OVERLAY))
                .px_3()
                .py_2()
                .text_sm()
                .text_color(rgb(ui::theme::player::INK))
                .child(text),
        )
}

pub(crate) fn save_png(
    frame: RenderedFrame,
    player: Option<&dyn Player>,
    executor: &BackgroundExecutor,
) -> Task<Result<PathBuf, String>> {
    let image = frame.capture(player);
    executor.spawn(async move { write_png(image.await?) })
}

fn write_png(image: BgraImage) -> Result<PathBuf, String> {
    let directory = dirs::picture_dir()
        .or_else(|| dirs::home_dir().map(|home| home.join("Pictures")))
        .ok_or("找不到图片目录。")?
        .join("GiliGili");
    fs::create_dir_all(&directory).map_err(|error| error.to_string())?;
    let path = directory.join(format!(
        "截图-{}.png",
        chrono::Local::now().format("%Y%m%d-%H%M%S-%9f")
    ));
    let mut file = tempfile::NamedTempFile::new_in(directory).map_err(|error| error.to_string())?;
    image
        .into_rgba()
        .write_to(file.as_file_mut(), image::ImageFormat::Png)
        .map_err(|error| error.to_string())?;
    file.persist_noclobber(&path)
        .map_err(|error| error.to_string())?;
    Ok(path)
}
