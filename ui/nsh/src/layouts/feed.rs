use crate::{
    kit::media::TileMetrics,
    policy::{UiContext, UiFamily, WindowClass},
};
use ui_model::{
    grid::{CardDensity, GridKind},
    navigation::NavigationLayout,
};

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
        Self::for_pane(
            0.,
            ctx,
            if portrait {
                GridKind::Posters
            } else {
                GridKind::Home
            },
            layout,
            primary_count,
            density,
            None,
        )
    }

    pub(crate) fn for_pane(
        inset: f32,
        ctx: UiContext,
        kind: GridKind,
        layout: NavigationLayout,
        primary_count: usize,
        density: CardDensity,
        previous: Option<u16>,
    ) -> Self {
        let portrait = kind == GridKind::Posters;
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
        let mut columns = match density {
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
            let minimum = kind.minimum_width(density.widths().0) * scale;
            let room = ctx.content_height() - ctx.top_bar_height();
            let ratio = f32::from(CardDensity::Standard.widths().0) / f32::from(density.widths().0);
            let tile =
                ui_model::design::browse_tile_width(room, minimum, ratio, portrait, |width| {
                    let m = TileMetrics::new(ctx, width + 2. * TileMetrics::INSET, portrait);
                    let line =
                        m.title * ui_model::design::TITLE_LINE / ui_model::design::CARD_TITLE;
                    m.estimated + m.row_gap() - if portrait { 0. } else { 0.5 * line }
                });
            let stage = if ctx.is_tablet() {
                let (stage, preferred) = ui_model::design::browse_grid_fit(
                    usable, tile, minimum, ratio, spacing, portrait, true,
                );
                columns = usize::from(ui_model::design::browse_columns(
                    stage, preferred, spacing, previous, scale,
                ));
                stage
            } else {
                usable
            };
            let inner = stage.min(columns as f32 * (tile + spacing) - spacing);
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
    fn live_cards_use_the_desktop_room_minimum() {
        for (width, expected) in [(1280., 4), (1120., 3), (390., 1)] {
            let ctx = UiContext::from_metrics(
                DeviceKind::Handheld,
                InputMode::Touch,
                Size {
                    width: px(width),
                    height: px(800.),
                },
                Inset::ZERO,
                Some(800.),
            );
            let grid = Geometry::for_pane(
                0.,
                ctx,
                GridKind::Live,
                NavigationLayout::Sidebar,
                7,
                CardDensity::Standard,
                None,
            );
            assert_eq!(grid.columns, expected);
            assert!(grid.width >= GridKind::Live.minimum_width(CardDensity::Standard.widths().0));
        }
    }

    #[test]
    fn live_grid_holds_three_columns_when_the_pane_narrows_from_four() {
        let ctx = UiContext::from_metrics(
            DeviceKind::Handheld,
            InputMode::Touch,
            Size {
                width: px(960.),
                height: px(540.),
            },
            Inset::ZERO,
            Some(800.),
        );
        let layout = |previous| {
            Geometry::for_pane(
                0.,
                ctx,
                GridKind::Live,
                NavigationLayout::Sidebar,
                7,
                CardDensity::Standard,
                Some(previous),
            )
        };
        assert_eq!(layout(4).columns, 3);
        assert_eq!(layout(3).columns, 3);
        assert_eq!(layout(2).columns, 2);
    }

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
