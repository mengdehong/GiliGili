use gpui_kit::{App, Window};
pub(crate) use platform::webview::WebAddress;
use serde::{Deserialize, Serialize};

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

pub(crate) fn open(value: &str, window: &mut Window, cx: &mut App) {
    if let Some(address) = WebAddress::parse(value) {
        window.dispatch_action(Box::new(OpenWebPage(address)), cx);
    }
}

impl BrowserMode {
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    pub(crate) const OPTIONS: [(Self, &'static str); 2] = [
        (Self::Embedded, "内嵌网页视图"),
        (Self::External, "系统浏览器"),
    ];

    pub(crate) fn open(self, address: &WebAddress, window: &Window, cx: &App) {
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        if self == Self::Embedded {
            use gpui_kit::component::WindowExt;

            let address = address.clone();
            window
                .spawn(cx, async move |cx| {
                    if let Err(error) = platform::webview::open_window(address).await {
                        let message = format!("无法打开内嵌网页：{error}");
                        let _ = cx.update(|window, cx| window.push_notification(message, cx));
                    }
                })
                .detach();
            return;
        }
        #[cfg(not(any(target_os = "linux", target_os = "macos")))]
        let _ = (self, window);
        cx.open_url(address.as_str());
    }
}
