use super::{Grid, Metrics};

pub(super) const METRICS: Metrics = Metrics {
    rail_width: 68.,
    bar_height: 60.,
    grid_margin: 24.,
    grid_spacing: 20.,
    compact_card_width: 174.,
    sheet_row_height: 60.,
    sheet_height_ratio: 1.,
    drawer_width: Some(380.),
};

pub(super) fn grid(portrait: bool) -> Grid {
    if portrait {
        Grid {
            card_width: 155.,
            min_columns: 3,
            max_columns: 7,
        }
    } else {
        Grid {
            card_width: 260.,
            min_columns: 2,
            max_columns: 5,
        }
    }
}
