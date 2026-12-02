use gpui_kit::{App, Window};
use serde::{Deserialize, Serialize};
use url::Url;
use wry::{WebView, WebViewBuilder};

#[derive(Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum BrowserMode {
    #[default]
    Embedded,
    External,
}

#[derive(gpui_kit::Action, Clone, PartialEq)]
#[action(no_json)]
pub(crate) struct OpenWebPage(pub(crate) WebAddress);

#[derive(Clone, PartialEq)]
pub(crate) struct WebAddress(Url);

impl WebAddress {
    pub(crate) fn parse(value: &str) -> Option<Self> {
        let url = Url::parse(value).ok()?;
        if matches!(url.scheme(), "http" | "https")
            && url.has_host()
            && url.username().is_empty()
            && url.password().is_none()
        {
            Some(Self(url))
        } else {
            None
        }
    }
}

pub(crate) fn open(value: &str, window: &mut Window, cx: &mut App) {
    if let Some(address) = WebAddress::parse(value) {
        window.dispatch_action(Box::new(OpenWebPage(address)), cx);
    }
}

impl BrowserMode {
    #[cfg(target_os = "linux")]
    pub(crate) const OPTIONS: [(Self, &'static str); 2] = [
        (Self::Embedded, "内嵌网页视图"),
        (Self::External, "系统浏览器"),
    ];

    pub(crate) fn open(self, address: &WebAddress, window: &Window, cx: &App) {
        #[cfg(target_os = "linux")]
        if self == Self::Embedded {
            linux::open(address, window, cx);
            return;
        }
        #[cfg(not(target_os = "linux"))]
        let _ = (self, window);
        cx.open_url(address.0.as_str());
    }
}

pub(crate) fn build(
    window: &tao::window::Window,
    builder: WebViewBuilder<'_>,
) -> wry::Result<WebView> {
    #[cfg(target_os = "linux")]
    {
        use tao::platform::unix::WindowExtUnix;
        use wry::WebViewBuilderExtUnix;

        let container = window
            .default_vbox()
            .ok_or_else(|| std::io::Error::other("找不到网页窗口容器"))?;
        builder.build_gtk(container)
    }
    #[cfg(not(target_os = "linux"))]
    builder.build(window)
}

#[cfg(target_os = "linux")]
pub(crate) use linux::{run_window, window_entry};

#[cfg(target_os = "linux")]
mod linux {
    use std::{env, io, process::Stdio};

    use async_process::Command;
    use gpui_kit::{App, Window, component::WindowExt};
    use tao::{
        dpi::LogicalSize,
        event::{Event, WindowEvent},
        event_loop::{ControlFlow, EventLoopBuilder},
        platform::run_return::EventLoopExtRunReturn,
        window::WindowBuilder,
    };
    use wry::{NewWindowResponse, PermissionResponse, WebViewBuilder};

    use super::WebAddress;
    use crate::APP_NAME;

    const WINDOW_ARG: &str = "--web-page-window";

    enum PageEvent {
        Open(WebAddress),
        Title(String),
    }

    pub(crate) fn window_entry() -> Option<Option<WebAddress>> {
        let mut args = env::args_os().skip(1);
        (args.next()? == WINDOW_ARG).then(|| {
            let value = args.next()?;
            if args.next().is_some() {
                return None;
            }
            WebAddress::parse(value.to_str()?)
        })
    }

    pub(super) fn open(address: &WebAddress, window: &Window, cx: &App) {
        let address = address.clone();
        window
            .spawn(cx, async move |cx| {
                if let Err(error) = open_window(address).await {
                    let message = format!("无法打开内嵌网页：{error}");
                    let _ = cx.update(|window, cx| window.push_notification(message, cx));
                }
            })
            .detach();
    }

    async fn open_window(address: WebAddress) -> io::Result<()> {
        use std::os::unix::process::CommandExt;

        use rustix::process::{Signal, getpid, getppid, set_parent_process_death_signal};

        let mut command = std::process::Command::new(env::current_exe()?);
        command
            .arg(WINDOW_ARG)
            .arg(address.0.as_str())
            .stdin(Stdio::null());
        let parent = getpid();
        unsafe {
            command.pre_exec(move || {
                set_parent_process_death_signal(Some(Signal::TERM))?;
                if getppid() != Some(parent) {
                    return Err(io::ErrorKind::BrokenPipe.into());
                }
                Ok(())
            });
        }
        let status = Command::from(command).kill_on_drop(true).status().await?;
        if status.success() {
            Ok(())
        } else {
            Err(io::Error::other("系统网页视图启动失败"))
        }
    }

    pub(crate) fn run_window(address: WebAddress) -> Result<(), Box<dyn std::error::Error>> {
        let mut event_loop = EventLoopBuilder::<PageEvent>::with_user_event().build();
        let window = WindowBuilder::new()
            .with_title(format!(
                "{APP_NAME} · {}",
                address.0.host_str().unwrap_or_default()
            ))
            .with_inner_size(LogicalSize::new(1024, 760))
            .build(&event_loop)?;
        let new_page = event_loop.create_proxy();
        let title = new_page.clone();
        let builder = WebViewBuilder::new()
            .with_url(address.0.as_str())
            .with_incognito(true)
            .with_devtools(false)
            .with_navigation_handler(|address| WebAddress::parse(&address).is_some())
            .with_permission_handler(|_| PermissionResponse::Deny)
            .with_new_window_req_handler(move |address, _| {
                if let Some(address) = WebAddress::parse(&address) {
                    let _ = new_page.send_event(PageEvent::Open(address));
                }
                NewWindowResponse::Deny
            })
            .with_document_title_changed_handler(move |value| {
                let _ = title.send_event(PageEvent::Title(value));
            });
        let webview = super::build(&window, builder)?;
        event_loop.run_return(|event, _, control_flow| {
            *control_flow = ControlFlow::Wait;
            match event {
                Event::WindowEvent {
                    event: WindowEvent::CloseRequested | WindowEvent::Destroyed,
                    ..
                } => *control_flow = ControlFlow::Exit,
                Event::UserEvent(PageEvent::Open(address)) => {
                    let _ = webview.load_url(address.0.as_str());
                }
                Event::UserEvent(PageEvent::Title(value)) => {
                    window.set_title(&format!("{value} · {APP_NAME}"));
                }
                _ => {}
            }
        });
        Ok(())
    }
}
