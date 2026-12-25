use nsh_core::{JsonValue, prelude::*};

use super::{Layout, Captions};

pub(super) const CARD: &str = "giligili.media-card";

fn card(index: usize, height: Option<f32>, titles: &Captions) -> View {
    let control = native(CARD).prop("index", JsonValue::from(index)).w_full().flex_none();
    ui_nsh_widgets::video_tile()
        .min_w_0()
        .min_h(auto())
        .flex_none()
        .child(match height {
            Some(height) => control.h(px(height)),
            None => control.min_h(px(1.)).flex_grow(1.),
        })
        .children(titles.get(&index).map(|title| title.content(index)))
}

#[component]
pub(super) fn Media() -> impl IntoElement {
    let Some(layout) = engine_context::<Layout>() else {
        return view();
    };
    let titles = engine_context::<Captions>().unwrap_or_default();
    let root = view().w_full().flex_none();
    match &*layout {
        Layout::Grid {
            columns,
            gap,
            heights,
            row_gap,
            count,
            measure_width,
        } => {
            let columns = *columns;
            let width = usize::from(columns);
            root.gap(px(*row_gap))
                .children((0..*count).step_by(width).enumerate().map(|(row, first)| {
                    let height = heights.get(row).copied();
                    let fixed = height.filter(|_| measure_width.is_none());
                    let grid = view()
                        .w_full()
                        .flex_none()
                        .grid()
                        .grid_cols(columns)
                        .gap(px(*gap))
                        .children(
                            (first..(first + width).min(*count))
                                .map(|index| card(index, fixed, &titles)),
                        );
                    if let Some(height) = height {
                        grid.h(px(height))
                    } else {
                        grid
                    }
                }))
        }
        Layout::Rail { left, width, height, gap, count } => {
            let row = root
                .flex_row()
                .pl(px(*left))
                .gap(px(*gap))
                .children((0..*count).map(|index| card(index, *height, &titles).w(px(*width))));
            if let Some(height) = height {
                row.h(px(*height))
            } else {
                row
            }
        }
    }
}
