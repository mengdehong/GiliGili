use crate::{
    kit::media::TileMetrics,
    policy::{UiContext, UiFamily, WindowClass},
};
use ui_model::{grid::CardDensity, navigation::NavigationLayout};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Geometry {
    pub(crate) compact: bool,
    pub(crate) bottom: bool,
    pub(crate) portrait: bool,
    pub(crate) columns: usize,
    pub(crate) spacing: f32,
    pub(crate) margin: f32,
    pub(crate) metrics: TileMetrics,
    pub(crate) estimated: f32,
    pub(crate) width: f32,
}

impl Geometry {
    pub(crate) fn from_policy(
        ctx: UiContext,
        portrait: bool,
        layout: NavigationLayout,
        primary_count: usize,
        density: CardDensity,
    ) -> Self {
        let bottom = primary_count > 0 && ctx.uses_bottom_nav(layout, primary_count);
        let compact = ctx.window == WindowClass::Compact;
        let rail = if bottom || primary_count == 0 {
            0.
        } else {
            ctx.rail_width()
        };
        let margin = ctx.grid_margin();
        let spacing = ctx.grid_spacing();
        let usable = (ctx.content_width() - rail - 2. * margin).max(1.);
        let standard = ctx.grid_columns(usable, portrait, CardDensity::Standard);
        let columns = match density {
            CardDensity::Standard => standard,
            CardDensity::Compact => {
                let raw = ctx.grid_columns(usable, portrait, CardDensity::Compact);
                let floor = ctx.metrics().compact_card_width;
                let max_fit = ((usable + spacing) / (floor + spacing)).floor() as usize;
                raw.max(standard + 1).min(max_fit).max(standard)
            }
            CardDensity::Spacious => ctx
                .grid_columns(usable, portrait, CardDensity::Spacious)
                .min(standard.saturating_sub(1))
                .max(1),
        };
        let (margin, spacing) = if ctx.family() == UiFamily::LargeScreen {
            let scale = if ctx.is_tv() { 1.2 } else { 1. };
            let tile = f32::from(density.widths().0) * scale;
            let inner = if portrait {
                usable
            } else {
                let density = f32::from(density.width_percent()) / 100.;
                let room = ctx.viewport.height.0
                    - ctx.top_bar_height()
                    - ctx.overscan_padding().vertical();
                let target = room * density.sqrt() / 3.5;
                let mut low = tile;
                let mut high = (target * 16. / 9.).max(low);
                for _ in 0..12 {
                    let mid = (low + high) * 0.5;
                    let metrics = TileMetrics::new(ctx, mid + 2. * TileMetrics::INSET, false);
                    let stride = metrics.estimated + metrics.row_gap()
                        - metrics.title * ui_model::design::TITLE_LINE
                            / ui_model::design::CARD_TITLE
                            * 0.5;
                    if stride < target {
                        low = mid;
                    } else {
                        high = mid;
                    }
                }
                usable.min(columns as f32 * (low.round() + spacing) - spacing)
            };
            (
                margin + (usable - inner) * 0.5 - TileMetrics::INSET,
                spacing - 2. * TileMetrics::INSET,
            )
        } else {
            (margin, spacing)
        };
        let usable = (ctx.content_width() - rail - 2. * margin).max(1.);
        let card_width = (usable + spacing) / columns as f32 - spacing;
        let metrics = TileMetrics::new(ctx, card_width, portrait);
        Self {
            compact,
            bottom,
            portrait,
            columns,
            spacing,
            margin,
            metrics,
            estimated: metrics.estimated,
            width: card_width,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::policy::{DeviceKind, InputMode, Inset};
    use nsh_core::prelude::{Size, px};

    #[test]
    fn standard_tablet_keeps_the_desktop_video_frame() {
        let ctx = UiContext::from_metrics(
            DeviceKind::Handheld,
            InputMode::Touch,
            Size {
                width: px(1280.),
                height: px(800.),
            },
            Inset::ZERO,
            Some(800.),
        );
        let grid = Geometry::from_policy(
            ctx,
            false,
            NavigationLayout::Sidebar,
            7,
            CardDensity::Standard,
        );
        assert_eq!(grid.columns, 4);
        assert_eq!(grid.margin + ctx.rail_width(), 175.);
        assert_eq!(grid.spacing, 6.);
        assert_eq!(grid.width, 242.);
        assert_eq!(grid.metrics.row_gap(), 14.);
        assert!((grid.estimated - 218.5).abs() < 0.01);
    }
}
