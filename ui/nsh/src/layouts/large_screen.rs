use super::{Grid, Metrics, UiContext, WindowClass};
use ui_model::{design, grid::CardDensity};

pub(super) const fn metrics(ctx: UiContext) -> Metrics {
    let tv = ctx.is_tv();
    let narrow = matches!(ctx.window, WindowClass::Compact);
    Metrics {
        rail_width: if tv { 68. } else { design::RAIL_WIDTH },
        bar_height: if tv { 52. } else { 42. },
        grid_margin: if narrow {
            design::ITEM_GAP
        } else {
            design::PAGE_INSET
        },
        grid_spacing: if tv { 20. } else { design::GUTTER },
        compact_card_width: if tv { 174. } else { 158. },
        sheet_row_height: if tv { 60. } else { 48. },
        sheet_height_ratio: if tv { 1. } else { 0.68 },
        drawer_width: Some(if tv { 380. } else { 340. }),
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
