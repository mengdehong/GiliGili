use std::sync::{Arc, Mutex};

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

#[derive(PartialEq)]
pub(super) struct Frame {
    pub(super) layout: Layout,
    pub(super) titles: Captions,
}

#[derive(Clone)]
pub(super) struct Model(Arc<Mutex<Arc<Frame>>>);

const UPDATE: &str = "giligili.media-update";

impl Model {
    pub(super) fn new(frame: Arc<Frame>) -> Self {
        Self(Arc::new(Mutex::new(frame)))
    }

    fn read(&self) -> Arc<Frame> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub(super) fn update(&self, next: &Arc<Frame>, app: &nsh_platform_gpui::AppView) -> bool {
        let mut frame = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if *frame == *next {
            return true;
        }
        *frame = next.clone();
        drop(frame);
        if app.send_host_event(UPDATE, JsonValue::Null).is_err() {
            eprintln!("NSH 媒体列表更新失败，重新挂载区域");
            return false;
        }
        true
    }
}

#[component]
pub(super) fn Media() -> impl IntoElement {
    crate::ui::browse::nsh_host::provide_desktop_theme();
    let Some(model) = engine_context::<Model>() else {
        return view();
    };
    if let Some(pool) = engine_context::<super::Pool>() {
        return super::virtual_list::layout(pool);
    }
    let frame = signal(model.read());
    on_host_event(UPDATE, move |_| frame.set(model.read()));
    view().w_full().flex_none().child(dynamic(move || layout(&frame.get())))
}

fn layout(frame: &Frame) -> View {
    let Frame { layout, titles } = frame;
    let root = view().w_full().flex_none();
    match layout {
        Layout::Viewport => root,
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
                            (first..(first + width).min(*count)).map(|index| card(index, fixed, titles)),
                        );
                    if let Some(height) = height {
                        grid.h(px(height))
                    } else {
                        grid
                    }
                }))
        }
        Layout::Rail { left, width, height, gap, count } => {
            let row = ui_nsh_widgets::MediaRail::strip(
                *gap,
                (0..*count).map(|index| card(index, *height, titles).w(px(*width))),
            )
            .w_full()
            .pl(px(*left));
            if let Some(height) = height {
                row.h(px(*height))
            } else {
                row
            }
        }
    }
}
