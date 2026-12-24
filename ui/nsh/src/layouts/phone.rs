use super::{Grid, Metrics, WindowClass};

pub(super) const fn metrics(window: WindowClass) -> Metrics {
    let landscape = matches!(window, WindowClass::ShortWide);
    Metrics {
        rail_width: 52.,
        bar_height: if landscape { 44. } else { 48. },
        grid_margin: 10.,
        grid_spacing: 10.,
        compact_card_width: 122.,
        sheet_row_height: if landscape { 44. } else { 50. },
        sheet_height_ratio: 0.72,
        drawer_width: if landscape { Some(320.) } else { None },
    }
}

pub(super) fn grid(window: WindowClass, portrait: bool, usable: f32) -> Grid {
    let landscape = window == WindowClass::ShortWide;
    if portrait {
        Grid {
            card_width: 118.,
            min_columns: if landscape { 4 } else { 2 },
            max_columns: if landscape { 6 } else { 4 },
        }
    } else if landscape {
        Grid {
            card_width: 210.,
            min_columns: 3,
            max_columns: 4,
        }
    } else {
        Grid {
            card_width: 175.,
            min_columns: if usable < 320. { 1 } else { 2 },
            max_columns: 3,
        }
    }
}
