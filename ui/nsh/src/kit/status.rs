use nsh_core::prelude::*;
pub use ui_nsh_widgets::status::Notice;

pub(crate) fn copy_text(
    value: String,
    success: &'static str,
) -> impl Future<Output = &'static str> {
    let answer = set_clipboard_text(value);
    async move {
        match answer.await {
            ClipboardWrite::Written => success,
            ClipboardWrite::Requested => "已请求复制",
            ClipboardWrite::Failed => "复制失败",
        }
    }
}

pub(crate) fn pending_choices(
    input: impl Into<super::InputContext>,
    title: &'static str,
    loading: &'static str,
    error: impl Fn() -> Option<String> + 'static,
    back: impl Fn() + Copy + 'static,
    action: (&'static str, impl Fn() + Copy + 'static),
) -> View {
    use super::picker::{choice_header, choice_panel};
    let input = input.into();
    let ctx = input.ui_ctx;
    let (caption, press) = action;
    let dismiss = move || {
        input.note_touch();
        back();
    };
    let body = dynamic(move || match error() {
        Some(message) => Notice::Error.action(
            ctx,
            message,
            caption,
            move || input.keys.get(),
            move || {
                input.note_touch();
                press();
            },
        ),
        None => Notice::Loading.panel(ctx, loading, None),
    });
    choice_panel(
        ctx,
        "pending-choices",
        || 4,
        choice_header(ctx, title, dismiss),
        body,
        dismiss,
    )
}
