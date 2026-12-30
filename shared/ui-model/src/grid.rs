//! Card width presets. The host supplies available space, gaps, input
//! constraints and device scale. Custom desktop widths remain in Settings.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CardDensity {
    Compact,
    #[default]
    Standard,
    Spacious,
}

impl CardDensity {
    pub const ALL: [Self; 3] = [Self::Compact, Self::Standard, Self::Spacious];
    pub const WIDTH_RANGE: std::ops::RangeInclusive<u16> = 160..=520;

    pub fn label(self) -> &'static str {
        match self {
            Self::Compact => "紧凑",
            Self::Standard => "标准",
            Self::Spacious => "宽松",
        }
    }

    pub fn width_percent(self) -> u16 {
        match self {
            Self::Compact => 80,
            Self::Standard => 100,
            Self::Spacious => 120,
        }
    }

    pub fn widths(self) -> (u16, u16) {
        let percent = self.width_percent();
        let scaled = |base: u16| (base * percent + 50) / 100;
        (scaled(232), scaled(260))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CardList {
    Browse,
    Search,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CardWidths {
    browse: Option<u16>,
    search: Option<u16>,
}

impl CardWidths {
    pub fn get(self, list: CardList) -> Option<u16> {
        match list {
            CardList::Browse => self.browse,
            CardList::Search => self.search,
        }
    }

    pub fn set(&mut self, list: CardList, value: &str) -> Result<(), &'static str> {
        let value = value.trim();
        let width = if value.is_empty() {
            None
        } else {
            let parsed = value
                .parse::<u16>()
                .ok()
                .filter(|w| CardDensity::WIDTH_RANGE.contains(w));
            Some(parsed.ok_or("请输入 160 到 520 之间的整数。")?)
        };
        match list {
            CardList::Browse => self.browse = width,
            CardList::Search => self.search = width,
        }
        Ok(())
    }

    pub fn custom(self) -> bool {
        self.browse.is_some() || self.search.is_some()
    }

    pub fn normalize(&mut self) {
        self.browse = self.browse.filter(|w| CardDensity::WIDTH_RANGE.contains(w));
        self.search = self.search.filter(|w| CardDensity::WIDTH_RANGE.contains(w));
    }

    pub fn resolve(self, density: CardDensity, list: CardList) -> u16 {
        self.get(list).unwrap_or_else(|| {
            let (browse, search) = density.widths();
            match list {
                CardList::Browse => browse,
                CardList::Search => search,
            }
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GridWidth {
    adaptive: bool,
    fill: bool,
    custom: std::num::NonZeroU16,
}

impl Default for GridWidth {
    fn default() -> Self {
        Self {
            adaptive: true,
            fill: false,
            custom: std::num::NonZeroU16::new(1100).unwrap_or(std::num::NonZeroU16::MIN),
        }
    }
}

impl GridWidth {
    pub fn resolve(self, kind: GridKind, maximum: f32) -> Option<f32> {
        if kind != GridKind::Shared && self.adaptive {
            None
        } else if self.fill {
            Some(maximum)
        } else {
            Some(f32::from(self.custom.get()))
        }
    }

    pub fn resized(mut self, kind: GridKind, value: Option<(f32, bool)>) -> Self {
        match value {
            Some((width, fill)) => {
                self.adaptive = false;
                self.fill = fill;
                if !fill && let Some(width) = std::num::NonZeroU16::new(width.round() as u16) {
                    self.custom = width;
                }
            }
            None if kind == GridKind::Shared => {
                self.fill = !self.fill;
                self.adaptive = false;
            }
            None => self.adaptive = !self.adaptive,
        }
        self
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct GridWidths {
    pub shared: GridWidth,
    pub posters: GridWidth,
    pub dynamics: GridWidth,
}

impl GridWidths {
    pub fn get(self, kind: GridKind) -> GridWidth {
        if kind == GridKind::Posters {
            self.posters
        } else {
            self.shared
        }
    }

    pub fn set(&mut self, kind: GridKind, width: GridWidth) {
        if kind == GridKind::Posters {
            self.posters = width;
        } else {
            self.shared = width;
        }
    }

    pub fn dynamics(self) -> GridWidth {
        self.dynamics
    }

    pub fn set_dynamics(&mut self, width: GridWidth) {
        self.dynamics = width;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GridKind {
    Home,
    Live,
    Posters,
    Shared,
}

impl GridKind {
    pub fn minimum_width(self, base: u16) -> f32 {
        let base = f32::from(base);
        match self {
            Self::Posters => (base * 0.75).max(170.),
            Self::Live => base * 1.2,
            Self::Home | Self::Shared => base,
        }
    }
}

pub struct DynamicsGrid {
    pub inner: f32,
    pub gap: f32,
    pub columns: u16,
}

impl DynamicsGrid {
    pub const PADDING: f32 = 17.;

    pub fn default_width(viewport: f32, scale: f32) -> f32 {
        if viewport >= 1280. * scale {
            let card = (viewport * 0.28).clamp(644. * scale, 940. * scale);
            2. * card + (2. * Self::PADDING + crate::design::GUTTER) * scale
        } else {
            644. * scale
        }
    }

    pub fn fit(viewport: f32, width: f32, scale: f32) -> Self {
        let inner = (width - 2. * Self::PADDING * scale).max(1.);
        let gap = crate::design::GUTTER * scale;
        let minimum = (viewport * 0.22).clamp(552. * scale, 720. * scale);
        let columns = ((inner + gap) / (minimum + gap)).floor() as u16;
        Self { inner, gap, columns: columns.max(1) }
    }
}

#[cfg(test)]
mod tests {
    use super::{CardDensity, CardList, CardWidths, DynamicsGrid, GridKind, GridWidths};

    #[test]
    fn reading_columns_follow_the_scaled_desktop_breakpoint() {
        for scale in [1., 1.15, 1.5] {
            for (width, columns) in [(390., 1), (1279., 1), (1280., 2), (1920., 2)] {
                let viewport = width * scale;
                let content = DynamicsGrid::default_width(viewport, scale).min(viewport);
                let grid = DynamicsGrid::fit(viewport, content, scale);
                assert_eq!(grid.columns, columns);
                assert!(grid.inner < viewport);
            }
        }
    }

    #[test]
    fn card_widths_and_grid_widths_preserve_independent_overrides() -> Result<(), serde_json::Error> {
        let mut cards: CardWidths =
            serde_json::from_value(serde_json::json!({ "browse": 159, "search": 480 }))?;
        cards.normalize();
        assert_eq!(cards.resolve(CardDensity::Compact, CardList::Browse), 186);
        assert_eq!(cards.resolve(CardDensity::Compact, CardList::Search), 480);
        assert!(cards.set(CardList::Browse, "521").is_err());
        assert!(cards.set(CardList::Browse, "240").is_ok());
        assert_eq!(cards.resolve(CardDensity::Spacious, CardList::Browse), 240);

        let mut grids = GridWidths::default();
        assert_eq!(grids.get(GridKind::Home).resolve(GridKind::Home, 1400.), None);
        grids.set(
            GridKind::Home,
            grids.get(GridKind::Home).resized(GridKind::Home, Some((960., false))),
        );
        grids.set(
            GridKind::Posters,
            grids
                .get(GridKind::Posters)
                .resized(GridKind::Posters, Some((720., false))),
        );
        let restored: GridWidths = serde_json::from_value(serde_json::to_value(grids)?)?;
        assert_eq!(restored.get(GridKind::Home).resolve(GridKind::Home, 1400.), Some(960.));
        assert_eq!(restored.get(GridKind::Posters).resolve(GridKind::Posters, 1400.), Some(720.));
        Ok(())
    }

    #[test]
    fn card_widths_custom_tracks_browse_and_search_independently() -> Result<(), serde_json::Error> {
        let mut cards = CardWidths::default();
        assert!(!cards.custom());

        assert!(cards.set(CardList::Browse, "240").is_ok());
        assert!(cards.custom());

        assert!(cards.set(CardList::Search, "300").is_ok());
        assert!(cards.custom());

        assert!(cards.set(CardList::Browse, "").is_ok());
        assert!(cards.custom());

        assert!(cards.set(CardList::Search, "").is_ok());
        assert!(!cards.custom());

        let mut invalid: CardWidths =
            serde_json::from_value(serde_json::json!({ "browse": 100, "search": 600 }))?;
        assert!(invalid.custom());
        invalid.normalize();
        assert!(!invalid.custom());
        Ok(())
    }

    #[test]
    fn grid_width_reset_toggles_fill_for_shared_and_adaptive_for_others() {
        let base = super::GridWidth::default();
        assert_eq!(base.resolve(GridKind::Shared, 2000.), Some(1100.));
        let shared_fill = base.resized(GridKind::Shared, None);
        assert_eq!(shared_fill.resolve(GridKind::Shared, 2000.), Some(2000.));
        assert_eq!(shared_fill.resolve(GridKind::Home, 2000.), Some(2000.));
        let shared_custom = shared_fill.resized(GridKind::Shared, None);
        assert_eq!(shared_custom.resolve(GridKind::Shared, 2000.), Some(1100.));
        assert_eq!(shared_custom.resolve(GridKind::Home, 2000.), Some(1100.));

        for kind in [GridKind::Home, GridKind::Live, GridKind::Posters] {
            assert_eq!(base.resolve(kind, 2000.), None);
            let manual = base.resized(kind, None);
            assert_eq!(manual.resolve(kind, 2000.), Some(1100.));
            let adaptive = manual.resized(kind, None);
            assert_eq!(adaptive.resolve(kind, 2000.), None);
        }
    }

    #[test]
    fn grid_widths_dynamics_persists_independently_of_shared_and_posters()
    -> Result<(), serde_json::Error> {
        let mut grids = GridWidths::default();
        let custom = grids.dynamics().resized(GridKind::Shared, Some((920., false)));
        grids.set_dynamics(custom);
        assert_eq!(grids.dynamics(), custom);
        assert_eq!(grids.dynamics().resolve(GridKind::Shared, 1800.), Some(920.));
        assert_eq!(grids.get(GridKind::Shared), super::GridWidth::default());
        assert_eq!(grids.get(GridKind::Posters), super::GridWidth::default());

        let restored: GridWidths = serde_json::from_value(serde_json::to_value(grids)?)?;
        assert_eq!(restored.dynamics(), custom);
        Ok(())
    }

    #[test]
    fn dynamics_grid_matches_scaled_defaults_and_column_packing_boundaries() {
        let scale = 1.5f32;
        let pad = 2. * DynamicsGrid::PADDING * scale;
        let gap = crate::design::GUTTER * scale;

        let narrow_vp = 1279. * scale;
        assert!((DynamicsGrid::default_width(narrow_vp, scale) - 644. * scale).abs() <= 1e-4);

        for (logical_vp, expected_card) in [
            (1280., 644. * scale),
            (2800., 2800. * scale * 0.28),
            (4000., 940. * scale),
        ] {
            let vp = logical_vp * scale;
            let dw = DynamicsGrid::default_width(vp, scale);
            let expected_dw = 2. * expected_card + pad + gap;
            assert!((dw - expected_dw).abs() <= 1e-3);
            let grid = DynamicsGrid::fit(vp, dw, scale);
            assert!((grid.gap - gap).abs() <= 1e-4);
            assert!((grid.inner - (2. * expected_card + gap)).abs() <= 1e-3);
        }

        let vp = 1500. * scale;
        let minimum = 552. * scale;
        let w_two = pad + 2. * minimum + gap + 0.5;
        let w_one = pad + 2. * minimum + gap - 0.5;
        let g_two = DynamicsGrid::fit(vp, w_two, scale);
        let g_one = DynamicsGrid::fit(vp, w_one, scale);
        assert_eq!(g_two.columns, 2);
        assert_eq!(g_one.columns, 1);
        assert!((g_two.inner - (w_two - pad)).abs() <= 1e-3);
    }

    mod property_tests {
        use super::super::{CardDensity, CardList, CardWidths, DynamicsGrid, GridKind, GridWidth};
        use proptest::prelude::*;

        fn arb_density() -> impl Strategy<Value = CardDensity> {
            prop_oneof![
                Just(CardDensity::Compact),
                Just(CardDensity::Standard),
                Just(CardDensity::Spacious),
            ]
        }

        fn arb_list() -> impl Strategy<Value = CardList> {
            prop_oneof![Just(CardList::Browse), Just(CardList::Search)]
        }

        fn arb_kind() -> impl Strategy<Value = GridKind> {
            prop_oneof![
                Just(GridKind::Home),
                Just(GridKind::Live),
                Just(GridKind::Posters),
                Just(GridKind::Shared),
            ]
        }

        fn arb_adversarial_f32() -> impl Strategy<Value = f32> {
            prop_oneof![
                Just(f32::NAN),
                Just(f32::INFINITY),
                Just(f32::NEG_INFINITY),
                Just(-10.0),
                Just(0.0),
                Just(0.4),
                Just(1e9),
                1.0f32..=10_000.0,
            ]
        }

        proptest! {
            #![proptest_config(ProptestConfig {
                cases: 96,
                failure_persistence: None,
                ..ProptestConfig::default()
            })]

            #[test]
            fn grid_kind_minimum_width_matches_layout_ratios(base in 160u16..=520) {
                let b = f32::from(base);
                prop_assert_eq!(GridKind::Home.minimum_width(base), b);
                prop_assert_eq!(GridKind::Shared.minimum_width(base), b);
                prop_assert!((GridKind::Live.minimum_width(base) - b * 1.2).abs() <= 1e-4);
                prop_assert!(
                    (GridKind::Posters.minimum_width(base) - (b * 0.75).max(170.0)).abs() <= 1e-4
                );
                prop_assert!(GridKind::Live.minimum_width(base) > b);
                if base <= 226 {
                    prop_assert_eq!(GridKind::Posters.minimum_width(base), 170.0);
                } else {
                    prop_assert!(GridKind::Posters.minimum_width(base) < b);
                }
            }

            #[test]
            fn dynamics_grid_enforces_bounds_monotonicity_homogeneity_and_packing(
                scale in 0.5f32..=4.0,
                vp_a in 1.0f32..=6000.0,
                vp_b in 1.0f32..=6000.0,
                w_a in 0.0f32..=8000.0,
                w_b in 0.0f32..=8000.0,
            ) {
                let (vp1, vp2) = if vp_a <= vp_b { (vp_a, vp_b) } else { (vp_b, vp_a) };
                let (w1, w2) = if w_a <= w_b { (w_a, w_b) } else { (w_b, w_a) };

                let dw1 = DynamicsGrid::default_width(vp1, scale);
                let dw2 = DynamicsGrid::default_width(vp2, scale);
                prop_assert!(dw1.is_finite() && dw1 > 0.0);
                prop_assert!(dw2.is_finite() && dw2 > 0.0);
                prop_assert!(dw1 <= dw2 + 1e-3);

                let scaled_dw = DynamicsGrid::default_width(vp1 * scale, scale);
                let unit_dw = DynamicsGrid::default_width(vp1, 1.0);
                prop_assert!((scaled_dw - unit_dw * scale).abs() <= 1e-1);

                let g1 = DynamicsGrid::fit(vp1, w1, scale);
                let g2 = DynamicsGrid::fit(vp1, w2, scale);
                for (w, g) in [(w1, &g1), (w2, &g2)] {
                    prop_assert!(g.inner.is_finite() && g.inner >= 1.0);
                    prop_assert!(g.gap.is_finite() && g.gap >= 0.0);
                    prop_assert!(g.columns >= 1);
                    prop_assert!((g.gap - crate::design::GUTTER * scale).abs() <= 1e-3);
                    let expected_inner = (w - 2.0 * DynamicsGrid::PADDING * scale).max(1.0);
                    prop_assert!((g.inner - expected_inner).abs() <= 1e-2);
                }
                prop_assert!(g1.columns <= g2.columns);

                let minimum = (vp1 * 0.22).clamp(552.0 * scale, 720.0 * scale);
                if g2.columns > 1 {
                    let needed = f32::from(g2.columns) * minimum
                        + f32::from(g2.columns - 1) * g2.gap;
                    prop_assert!(needed <= g2.inner + 1e-2);
                }
                if g2.inner >= minimum {
                    let next_needed = f32::from(g2.columns + 1) * minimum
                        + f32::from(g2.columns) * g2.gap;
                    prop_assert!(next_needed >= g2.inner - 1e-2);
                }
            }

            #[test]
            fn card_widths_normalize_is_idempotent_and_set_preserves_state_on_error(
                browse in prop::option::of(any::<u16>()),
                search in prop::option::of(any::<u16>()),
                density in arb_density(),
                list in arb_list(),
                input in prop_oneof![
                    Just("".into()),
                    Just("  ".into()),
                    Just("159".into()),
                    Just("160".into()),
                    Just("520".into()),
                    Just("521".into()),
                    "\\PC{0,8}",
                ],
            ) {
                let mut cards: CardWidths = serde_json::from_value(serde_json::json!({
                    "browse": browse,
                    "search": search,
                }))
                .unwrap();
                cards.normalize();
                let once = cards;
                cards.normalize();
                prop_assert_eq!(cards, once);
                prop_assert!(CardDensity::WIDTH_RANGE.contains(&cards.resolve(density, list)));
                prop_assert_eq!(
                    cards.custom(),
                    cards.get(CardList::Browse).is_some() || cards.get(CardList::Search).is_some()
                );

                let before = cards;
                if cards.set(list, &input).is_err() {
                    prop_assert_eq!(cards, before);
                } else {
                    prop_assert!(CardDensity::WIDTH_RANGE.contains(&cards.resolve(density, list)));
                }
            }

            #[test]
            fn grid_width_resized_never_yields_non_finite_or_non_positive_resolution(
                kind in arb_kind(),
                width in arb_adversarial_f32(),
                fill in any::<bool>(),
                reset_after in any::<bool>(),
                max in 1.0f32..=10_000.0,
            ) {
                let mut gw = GridWidth::default().resized(kind, Some((width, fill)));
                if reset_after {
                    gw = gw.resized(kind, None);
                }
                if let Some(resolved) = gw.resolve(kind, max) {
                    prop_assert!(resolved.is_finite() && resolved > 0.0);
                }
            }
        }
    }
}
