use super::{Grid, Metrics, WindowClass};

pub(super) const fn metrics(window: WindowClass) -> Metrics {
    Metrics {
        rail_width: ui_model::design::RAIL_WIDTH,
        bar_height: 52.,
        grid_margin: 16.,
        grid_spacing: 14.,
        compact_card_width: 158.,
        sheet_row_height: if matches!(window, WindowClass::Expanded) {
            48.
        } else {
            50.
        },
        sheet_height_ratio: 0.68,
        drawer_width: Some(340.),
    }
}

pub(super) fn grid(portrait: bool) -> Grid {
    if portrait {
        Grid {
            card_width: 150.,
            min_columns: 3,
            max_columns: 6,
        }
    } else {
        Grid {
            card_width: 246.,
            min_columns: 2,
            max_columns: 5,
        }
    }
}
