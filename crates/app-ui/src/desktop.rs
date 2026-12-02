use gpui_kit::{App, Context, Result, Window, component::TitleBar, prelude::*};

use crate::{APP_NAME, MainView};

pub(crate) type Desktop = platform::desktop::Desktop<MainView>;

impl platform::desktop::DesktopView for MainView {
    fn attach_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        Self::attach_window(self, window, cx);
    }

    fn prepare_window_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        Self::prepare_window_close(self, window, cx);
    }

    #[cfg(any(target_os = "linux", windows))]
    fn open_link_target(
        &mut self,
        target: &app_core::links::LinkTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        Self::open_link_target(self, target, window, cx);
    }
}

pub(crate) fn open_browser(cx: &mut App) -> Result<()> {
    Desktop::open_browser(cx, |window, cx| {
        cx.new(|cx| MainView::new(None, false, window, cx))
    })
}

pub(crate) fn titlebar(window: &Window, cx: &App) -> Option<TitleBar> {
    if window.is_fullscreen() || !Desktop::draws_custom_titlebar(window, cx) {
        return None;
    }
    Some(
        TitleBar::new()
            .on_close_window(|_, window, cx| {
                if Desktop::should_close(window, cx) {
                    window.remove_window();
                }
            })
            .when(cfg!(target_os = "macos"), |bar| {
                bar.bg(gpui_kit::transparent_black()).border_0()
            })
            .when(Desktop::prefers_system_titlebar(cx), |bar| {
                bar.child(APP_NAME)
            }),
    )
}

#[cfg(any(target_os = "linux", windows))]
pub(crate) fn register_link_protocol(window: &Window, cx: &App) {
    use gpui_kit::component::WindowExt;

    window
        .spawn(cx, async |cx| {
            let message = match cx
                .background_executor()
                .spawn(async { platform::desktop::links::register_protocol() })
                .await
            {
                Ok(()) => "GiliGili 已设为 B 站深度链接的默认应用。".to_owned(),
                Err(error) => format!("无法注册 B 站深度链接：{error}"),
            };
            let _ = cx.update(|window, cx| window.push_notification(message, cx));
        })
        .detach();
}
