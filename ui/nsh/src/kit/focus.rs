pub use ui_nsh_widgets::focus::*;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::policy::{DeviceKind, InputMode, Inset, UiContext};
    use crate::tokens;
    use nsh_core::prelude::*;

    #[test]
    fn shows_focus_never_renders_in_touch_mode() {
        let touch = UiContext::from_metrics(
            DeviceKind::Handheld,
            InputMode::Touch,
            Size {
                width: px(412.),
                height: px(915.),
            },
            Inset::ZERO,
            Some(412.),
        );
        assert!(!shows_focus(touch, true));
        assert!(!shows_focus(touch, false));
        assert_eq!(focus_border_width(touch), tokens::focus::POINTER_BORDER);

        let kb = UiContext::from_metrics(
            DeviceKind::Handheld,
            InputMode::PointerKeyboard,
            Size {
                width: px(1280.),
                height: px(800.),
            },
            Inset::ZERO,
            Some(800.),
        );
        assert!(shows_focus(kb, true));
        assert!(!shows_focus(kb, false));
        assert_eq!(focus_border_width(kb), tokens::focus::POINTER_BORDER);

        let tv = UiContext::from_metrics(
            DeviceKind::AppleTv,
            InputMode::SiriRemote,
            Size {
                width: px(1038.),
                height: px(584.),
            },
            Inset::ZERO,
            Some(584.),
        );
        assert!(shows_focus(tv, true));
        assert_eq!(focus_border_width(tv), tokens::focus::TV_BORDER);
    }
}
