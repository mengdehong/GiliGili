use gpui_kit::{AsyncWindowContext, Context, WeakEntity, Window};

mod preview;
mod suspended;
pub(crate) use preview::start_muted_preview;
pub(crate) use suspended::{ResumeScope, SuspendedPlayback};

pub(crate) fn update_in_owner_window<T: 'static, R>(
    view: &WeakEntity<T>,
    cx: &mut AsyncWindowContext,
    update: impl FnOnce(&mut T, &mut Window, &mut Context<T>) -> R,
) -> gpui_kit::Result<R> {
    cx.update(|window, cx| view.update(cx, |view, cx| update(view, window, cx)))?
}
