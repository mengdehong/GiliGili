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
    pub(crate) fn fit_width(&mut self, ctx: UiContext, width: f32, minimum: f32) {
        let gap = ctx.grid_spacing();
        self.columns = usize::from(ui_model::design::grid_columns(width, minimum, gap));
        self.margin = (ctx.content_width() - ctx.rail_width() - width) * 0.5 - TileMetrics::INSET;
        self.width = (width + gap) / self.columns as f32 - self.spacing;
        self.metrics = TileMetrics::new(ctx, self.width, self.portrait);
        self.estimated = self.metrics.estimated;
    }

    #[cfg(test)]
    pub(crate) fn from_policy(
        ctx: UiContext,
        portrait: bool,
        layout: NavigationLayout,
        primary_count: usize,
        density: CardDensity,
    ) -> Self {
        Self::for_pane(0., ctx, portrait, layout, primary_count, density)
    }

    pub(crate) fn for_pane(
        inset: f32,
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
        let usable = (ctx.content_width() - rail - inset - 2. * margin).max(1.);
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
            let minimum = if portrait {
                (tile * 0.75).max(170. * scale)
            } else {
                tile
            };
            let room = ctx.content_height() - ctx.top_bar_height();
            let density =
                f32::from(CardDensity::Standard.widths().0) / f32::from(density.widths().0);
            let tile =
                ui_model::design::browse_tile_width(room, minimum, density, portrait, |width| {
                    let m = TileMetrics::new(ctx, width + 2. * TileMetrics::INSET, portrait);
                    let line =
                        m.title * ui_model::design::TITLE_LINE / ui_model::design::CARD_TITLE;
                    m.estimated + m.row_gap() - if portrait { 0. } else { 0.5 * line }
                });
            let inner = usable.min(columns as f32 * (tile + spacing) - spacing);
            (
                margin + (usable - inner) * 0.5 - TileMetrics::INSET,
                spacing - 2. * TileMetrics::INSET,
            )
        } else {
            (margin, spacing)
        };
        let usable = (ctx.content_width() - rail - inset - 2. * margin).max(1.);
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
