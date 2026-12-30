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
