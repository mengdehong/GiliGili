use super::*;

pub(super) fn post(
    id: &str,
    post: &PostPreview,
    ctx: Memo<UiContext>,
    width: f32,
    _grid: bool,
    activate: impl Fn(Action) + Copy + 'static,
) -> View {
    let scale = TypeScale::for_distance(ctx.get_untracked().distance);
    model(post).render(
        id,
        d::Layout {
            width,
            mode: d::Mode::Standard,
            horizontal: true,
            font: scale.body,
            detail: false,
            selectable: false,
        },
        activate,
    )
}
