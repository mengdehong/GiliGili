pub(crate) mod detail;
pub(crate) mod feed;
mod phone;
mod tablet;
mod tv;

use crate::policy::{Experience, UiContext, WindowClass};
use ui_model::navigation::NavigationLayout;

pub(crate) struct Metrics {
    pub rail_width: f32,
    pub bar_height: f32,
    pub grid_margin: f32,
    pub grid_spacing: f32,
    pub compact_card_width: f32,
    pub sheet_row_height: f32,
    pub sheet_height_ratio: f32,
    pub drawer_width: Option<f32>,
}

pub(crate) struct Grid {
    pub card_width: f32,
    pub min_columns: usize,
    pub max_columns: usize,
}

impl UiContext {
    pub(crate) const fn metrics(self) -> Metrics {
        match self.experience {
            Experience::Phone => phone::metrics(self.window),
            Experience::Tablet => tablet::metrics(self.window),
            Experience::Tv => tv::METRICS,
        }
    }

    pub(crate) fn grid(self, portrait: bool, usable: f32) -> Grid {
        match self.experience {
            Experience::Phone => phone::grid(self.window, portrait, usable),
            Experience::Tablet => tablet::grid(portrait),
            Experience::Tv => tv::grid(portrait),
        }
    }

    pub fn uses_side_rail(&self, pref: NavigationLayout, primary_count: usize) -> bool {
        match self.experience {
            Experience::Tv => true,
            Experience::Phone => self.window == WindowClass::ShortWide,
            Experience::Tablet => tablet::uses_side_rail(*self, pref, primary_count),
        }
    }
}
