use url::Url;
use wry::{WebView, WebViewBuilder};

#[derive(Clone, PartialEq)]
pub struct WebAddress(Url);

impl WebAddress {
    pub fn parse(value: &str) -> Option<Self> {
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
    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }
}

pub(super) fn build(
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

#[cfg(any(target_os = "linux", target_os = "macos"))]
pub use window::{open_window, run_window, window_entry};

#[cfg(any(target_os = "linux", target_os = "macos"))]
mod window {
    use std::{env, io, process::Stdio};

    use async_process::Command;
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
        #[cfg(target_os = "macos")]
        ParentClosed,
    }

    pub fn window_entry() -> Option<Option<WebAddress>> {
        let mut args = env::args_os().skip(1);
        (args.next()? == WINDOW_ARG).then(|| {
            let value = args.next()?;
            if args.next().is_some() {
                return None;
            }
            WebAddress::parse(value.to_str()?)
        })
    }

    pub async fn open_window(address: WebAddress) -> io::Result<()> {
        #[cfg(target_os = "linux")]
        let mut command = Command::from(linux_command());
        #[cfg(target_os = "macos")]
        let mut command = Command::new(env::current_exe()?);
        #[cfg(target_os = "linux")]
        command.stdin(Stdio::null());
        #[cfg(target_os = "macos")]
        command.stdin(Stdio::piped());
        let mut child = command
            .arg(WINDOW_ARG)
            .arg(address.as_str())
            .kill_on_drop(true)
            .spawn()?;
        #[cfg(target_os = "macos")]
        let _parent_pipe = child.stdin.take();
        if child.status().await?.success() {
            Ok(())
        } else {
            Err(io::Error::other("系统网页视图启动失败"))
        }
    }

    #[cfg(target_os = "linux")]
    fn linux_command() -> std::process::Command {
        use std::os::unix::process::CommandExt;

        use rustix::process::{Signal, getpid, getppid, set_parent_process_death_signal};

        let mut command = std::process::Command::new("/proc/self/exe");
        command.arg0(crate::APP_ID);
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
        command
    }

    pub fn run_window(address: WebAddress) -> Result<(), Box<dyn std::error::Error>> {
        let mut event_loop = EventLoopBuilder::<PageEvent>::with_user_event().build();
        #[cfg(target_os = "macos")]
        {
            use tao::platform::macos::{ActivationPolicy, EventLoopExtMacOS};

            event_loop.set_activation_policy(ActivationPolicy::Accessory);
        }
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
            .with_url(address.as_str())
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
        #[cfg(target_os = "macos")]
        {
            use std::io::Read;

            let parent = event_loop.create_proxy();
            std::thread::Builder::new().spawn(move || {
                let _ = io::stdin().read(&mut [0]);
                let _ = parent.send_event(PageEvent::ParentClosed);
            })?;
        }
        event_loop.run_return(|event, _, control_flow| {
            *control_flow = ControlFlow::Wait;
            match event {
                Event::WindowEvent {
                    event: WindowEvent::CloseRequested | WindowEvent::Destroyed,
                    ..
                } => *control_flow = ControlFlow::Exit,
                Event::UserEvent(PageEvent::Open(address)) => {
                    let _ = webview.load_url(address.as_str());
                }
                Event::UserEvent(PageEvent::Title(value)) => {
                    window.set_title(&format!("{value} · {APP_NAME}"));
                }
                #[cfg(target_os = "macos")]
                Event::UserEvent(PageEvent::ParentClosed) => *control_flow = ControlFlow::Exit,
                _ => {}
            }
        });
        Ok(())
    }
}
