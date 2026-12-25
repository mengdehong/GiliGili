use app_core::links::LinkTarget;
use gpui_kit::App;
use ui_core::browser;
use url::Url;

pub fn external(url: &Url) -> bool {
    browser::can_open(url) && LinkTarget::from_web(url.as_str()).is_none()
}

pub(super) fn clear(_: &mut App) {}
