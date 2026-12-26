use super::{Grid, Metrics, WindowClass};
use ui_model::{design, grid::CardDensity};

pub(super) const fn metrics(window: WindowClass) -> Metrics {
    let narrow = matches!(window, WindowClass::Compact);
    Metrics {
        rail_width: design::RAIL_WIDTH,
        bar_height: 42.,
        grid_margin: if narrow {
            design::ITEM_GAP
        } else {
            design::PAGE_INSET
        },
        grid_spacing: design::GUTTER,
        compact_card_width: 158.,
        sheet_row_height: 48.,
        sheet_height_ratio: 0.68,
        drawer_width: Some(340.),
    }
}

pub(super) fn grid(portrait: bool) -> Grid {
    let base = f32::from(CardDensity::Standard.widths().0);
    Grid {
        card_width: if portrait {
            (base * 0.75).max(170.)
        } else {
            base
        },
        min_columns: 1,
        max_columns: if portrait { 7 } else { 5 },
    }
}
