use gpui_kit::App;
use url::Url;

pub fn open(value: &str, cx: &App) {
    let Ok(address) = Url::parse(value) else {
        return;
    };
    if can_open(&address) {
        cx.open_url(address.as_str());
    }
}

pub use ui_model::content_links::can_open;
