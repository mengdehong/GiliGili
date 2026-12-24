use gpui_kit::App;

pub fn is_wayland(cx: &App) -> bool {
    cfg!(target_os = "linux") && cx.compositor_name() == "Wayland"
}
