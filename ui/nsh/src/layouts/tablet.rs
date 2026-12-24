use super::{Grid, Metrics, NavigationLayout, UiContext, WindowClass};

pub(super) const fn metrics(window: WindowClass) -> Metrics {
    Metrics {
        rail_width: 56.,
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

pub(super) fn uses_side_rail(ctx: UiContext, pref: NavigationLayout, primary_count: usize) -> bool {
    let vertical_room = ctx.content_height() >= 68. + 40. * primary_count as f32;
    if ctx.window == WindowClass::Expanded {
        pref != NavigationLayout::Bottom && vertical_room
    } else {
        pref == NavigationLayout::Sidebar && ctx.safe_width() >= 680. && vertical_room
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
