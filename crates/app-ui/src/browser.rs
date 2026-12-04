use gpui_kit::App;
use url::Url;

pub(crate) fn open(value: &str, cx: &App) {
    let Ok(address) = Url::parse(value) else {
        return;
    };
    if matches!(address.scheme(), "http" | "https")
        && address.has_host()
        && address.username().is_empty()
        && address.password().is_none()
    {
        cx.open_url(address.as_str());
    }
}
