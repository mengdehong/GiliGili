use nsh_testing::Screen;

pub fn selected(screen: &Screen, id: &str) -> bool {
    screen.accessibility_state(id).is_ok_and(|a| a.selected)
}

pub fn position(screen: &Screen, id: &str) -> Option<(f32, f32)> {
    let item = screen.layout(id).ok()??;
    let at = item.bounds.origin;
    (!item.hidden && !item.clipped).then_some((at.x.0, at.y.0))
}
