use crate::{
    policy::{UiContext, WindowClass},
    tokens::TypeScale,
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
    pub(crate) title: f32,
    pub(crate) metadata: f32,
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
        let standard = {
            let cols = ctx.grid_columns(usable, portrait, CardDensity::Standard);
            if ctx.is_tv() && !portrait && usable >= 700. {
                cols.max(3)
            } else {
                cols
            }
        };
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
        let card_width = (usable + spacing) / columns as f32 - spacing;
        let scale = TypeScale::for_distance(ctx.distance);
        let title = scale.card_title;
        let metadata = scale.meta;
        let estimated = (card_width - 10.).max(1.) * if portrait { 4. / 3. } else { 9. / 16. }
            + title * 2.85
            + metadata * 2.
            + 18.;
        Self {
            compact,
            bottom,
            portrait,
            columns,
            spacing,
            margin,
            title,
            metadata,
            estimated,
            width: card_width,
        }
    }
}
