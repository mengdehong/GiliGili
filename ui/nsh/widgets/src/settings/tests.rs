use super::*;

#[test]
fn movement_restores_visible_identity_and_leaves_first_row() {
    let rows = [2, 5, 8, 11, 12, 14];
    assert_eq!(neighbor(&rows, 5, "pageDown"), Some(14));
    assert_eq!(neighbor(&rows, 14, "down"), Some(14));
    assert_eq!(neighbor(&rows, 2, "up"), None);
    assert_eq!(neighbor(&rows, 4, "down"), None);
}

#[test]
fn order_never_moves_past_visible_entries() {
    assert_eq!(destination(0, -1, 3), None);
    assert_eq!(destination(1, 1, 3), Some(2));
    assert_eq!(destination(2, 1, 3), None);
    assert_eq!(destination(3, -1, 3), None);
}

#[test]
fn slider_snaps_and_clamps_at_both_limits() {
    assert_eq!(slider_index(-1., 6), 0);
    assert_eq!(slider_index(0.51, 6), 3);
    assert_eq!(slider_index(1.5, 6), 5);
    assert_eq!(slider_index(0.5, 0), 0);
}

#[test]
fn color_field_requires_complete_channels() {
    assert_eq!(parse_color(" #A1b203 "), Some([161, 178, 3]));
    for bad in ["ff", "#12345g", "ffffffff", "＋bcd"] {
        assert_eq!(parse_color(bad), None);
    }
}
