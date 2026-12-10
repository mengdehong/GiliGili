use gpui_kit::{App, Context, Result, Task, Window, component::TitleBar, prelude::*};

use crate::MainView;

#[cfg(target_os = "macos")]
pub(crate) mod app_menu;
pub(crate) mod shell;

pub(crate) type Desktop = platform::desktop::Desktop<MainView>;

pub(crate) fn is_wayland(cx: &App) -> bool {
    cfg!(target_os = "linux") && cx.compositor_name() == "Wayland"
}

impl platform::desktop::DesktopView for MainView {
    type TrayAction = shell::ShellAction;

    fn tray_content(
        main_frontmost: bool,
        cx: &App,
    ) -> platform::desktop::TrayContent<Self::TrayAction> {
        shell::tray_content(main_frontmost, cx)
    }

    #[cfg(windows)]
    fn tray_menu_is_dark(cx: &App) -> bool {
        use gpui_kit::component::ThemeMode;

        let theme = cx.global::<crate::CurrentSettings>().0.theme;
        theme.effective_mode(cx.window_appearance()) == ThemeMode::Dark
    }

    fn on_tray_action(action: Self::TrayAction, cx: &mut App) {
        shell::dispatch(action, cx);
    }

    fn attach_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        Self::attach_window(self, window, cx);
    }

    fn prepare_window_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        Self::prepare_window_close(self, window, cx);
    }

    fn window_hidden(&mut self, window: &Window, cx: &mut Context<Self>) {
        crate::playback::SuspendedPlayback::release_for_window(
            window.window_handle().window_id(),
            cx,
        );
    }

    fn open_target(
        &mut self,
        target: platform::desktop::links::Target,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use platform::desktop::links::Target;

        match target {
            Target::Link(target) => {
                self.open_link_target(&target, window, cx);
            }
            #[cfg(any(target_os = "linux", windows))]
            Target::LocalVideo(path) => self.open_local_video(path, window, cx),
        }
    }
}

#[cfg(any(target_os = "linux", windows))]
pub(crate) enum VideoAssociation {
    Loading,
    Ready(bool, Option<String>),
    Changing(bool),
    Unavailable(String),
}

#[cfg(any(target_os = "linux", windows))]
impl gpui_kit::Global for VideoAssociation {}

#[cfg(any(target_os = "linux", windows))]
impl VideoAssociation {
    pub(crate) fn ensure_loaded(cx: &mut App) {
        if cx.try_global::<Self>().is_none() {
            Self::load(cx);
        }
    }

    fn load(cx: &mut App) {
        cx.set_global(Self::Loading);
        Self::refresh(None, cx);
    }

    pub(crate) fn toggle(cx: &mut App) {
        match cx.global::<Self>() {
            Self::Ready(enabled, _) => {
                let enabled = *enabled;
                *cx.global_mut::<Self>() = Self::Changing(enabled);
                Self::refresh(Some(!enabled), cx);
            }
            Self::Unavailable(_) => Self::load(cx),
            Self::Loading | Self::Changing(_) => {}
        }
    }

    fn refresh(set: Option<bool>, cx: &mut App) {
        use platform::desktop::video;

        cx.spawn(async move |cx| {
            let status = cx
                .background_executor()
                .spawn(async move {
                    let updated = set.and_then(|enable| video::set_enabled(enable).err());
                    match video::enabled() {
                        Ok(enabled) => Self::Ready(
                            enabled,
                            updated.map(|error| format!("无法更新系统打开方式：{error}")),
                        ),
                        Err(error) => Self::Unavailable(format!("无法读取系统打开方式：{error}")),
                    }
                })
                .await;
            cx.update(|cx| *cx.global_mut::<Self>() = status);
        })
        .detach();
    }
}

pub(crate) fn open_browser(cx: &mut App) -> Task<Result<()>> {
    open_browser_with_link(None, cx)
}

pub(crate) fn open_browser_with_link(
    target: Option<app_core::links::LinkTarget>,
    cx: &mut App,
) -> Task<Result<()>> {
    let startup = MainView::prepare(cx);
    Desktop::open_browser(cx, move |window, cx| {
        cx.new(|cx| {
            let view = MainView::new(startup, None, false, window, cx);
            if let Some(target) = target {
                cx.defer_in(window, move |view, window, cx| {
                    view.open_link_target(&target, window, cx);
                });
            }
            view
        })
    })
}

pub(crate) fn titlebar(window: &Window, cx: &App) -> Option<TitleBar> {
    if window.is_fullscreen() || !Desktop::draws_custom_titlebar(window, cx) {
        return None;
    }
    Some(TitleBar::new().on_close_window(|_, window, cx| Desktop::close_window(window, cx)))
}

pub(crate) fn can_register_associations() -> bool {
    #[cfg(windows)]
    return matches!(platform::package::is_packaged(), Ok(false));
    #[cfg(not(windows))]
    true
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(crate) fn register_link_protocol(window: &Window, cx: &App) {
    use gpui_kit::component::WindowExt;

    #[cfg(target_os = "macos")]
    let registration = cx.register_url_scheme(platform::desktop::links::SCHEME);
    window
        .spawn(cx, async |cx| {
            #[cfg(target_os = "linux")]
            let result = cx
                .background_executor()
                .spawn(async { platform::desktop::links::register_protocol() })
                .await
                .map_err(|error| error.to_string());
            #[cfg(target_os = "macos")]
            let result = registration.await.map_err(|error| error.to_string());
            let message = match result {
                Ok(()) => "GiliGili 已设为 B 站深度链接的默认应用。".to_owned(),
                Err(error) => format!("无法注册 B 站深度链接：{error}"),
            };
            let _ = cx.update(|window, cx| window.push_notification(message, cx));
        })
        .detach();
}
