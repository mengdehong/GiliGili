pub const MARK: &str = include_str!("../../../../assets/brand/mark.svg");
pub const EDGE: &str = include_str!("../../../../assets/brand/edge.svg");
pub const INK: u32 = 0x262a30;
pub const BLUE: u32 = 0x358fe8;
pub const SKY: u32 = 0x5ab8ff;
pub const PLATE: u32 = 0xf5f6f8;
pub const BADGE_SIZE: f32 = 28.;
pub const MARK_SIZE: f32 = 22.;
pub const DURATION_MS: u64 = 280;
pub const PHASES: [f32; 7] = [0., 0.12, 0.32, 0.52, 0.68, 0.84, 1.];

pub fn path_data(layer: &str) -> Option<&str> {
    let (_, path) = layer.split_once(" d=\"")?;
    let (data, _) = path.split_once('"')?;
    (!data.is_empty()).then_some(data)
}

pub fn edge_offset(phase: f32, side: f32) -> f32 {
    let t = phase.clamp(0., 1.) - 1.;
    9.5 / 128. * side * t * t * (2.25 * t + 1.25)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edge_starts_under_the_mark_and_settles_at_the_launcher_position() {
        assert_eq!(edge_offset(0., 128.), -9.5);
        assert_eq!(edge_offset(1., 128.), 0.);
        assert!(PHASES.windows(2).all(|p| p[0] < p[1]));
        for phase in PHASES {
            assert!((-9.5..1.).contains(&edge_offset(phase, 128.)));
        }
    }

    #[test]
    fn launcher_artwork_matches_the_in_app_layers() -> Result<(), &'static str> {
        let desktop = include_str!("../../../../assets/brand/logo.svg");
        let mobile = include_str!("../../../../assets/brand/mobile/drawable/mark.xml");
        let plate = include_str!("../../../../assets/brand/mobile/drawable/icon.xml");
        for (layer, color) in [(MARK, INK), (EDGE, BLUE)] {
            let path = path_data(layer).ok_or("missing path")?;
            let fill = format!("#{color:06X}");
            assert!(desktop.contains(path) && desktop.contains(&fill));
            assert!(mobile.contains(path) && mobile.contains(&fill));
        }
        let fill = format!("#{PLATE:06X}");
        assert!(desktop.contains(&fill) && plate.contains(&fill));
        Ok(())
    }
}
