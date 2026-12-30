pub use crate::shared::{
    accept_incoming, card_widths, expect, install_native_bootstrap, key, media_controls, media_id,
    navigation, open_cdn, open_setting, wait_checked, wait_selected,
};
use nsh_testing::Headless;

pub fn guest() -> Result<(mobile_client::IsolatedProcessGuard, Headless), &'static str> {
    guest_with_device(true, false, false, false, None)
}

pub fn guest_with_device(
    tv: bool,
    pip: bool,
    offline: bool,
    secure_storage: bool,
    smallest_width_dp: Option<u16>,
) -> Result<(mobile_client::IsolatedProcessGuard, Headless), &'static str> {
    crate::shared::guest_with_mode(tv, pip, offline, secure_storage, smallest_width_dp, true)
}

pub fn guest_in(
    dir: &std::path::Path,
    tv: bool,
    pip: bool,
    offline: bool,
    secure_storage: bool,
    smallest_width_dp: Option<u16>,
) -> Result<Headless, &'static str> {
    crate::shared::guest_in_with_mode(
        dir,
        tv,
        pip,
        offline,
        secure_storage,
        smallest_width_dp,
        true,
    )
}

pub fn check_toolbar(
    ui: &Headless,
    ids: impl IntoIterator<Item = &'static str>,
) -> Result<(), String> {
    let mut right = 0.;
    let mut center = None;
    for id in ids {
        let cell = ui.screen().layout(id)?.ok_or(id)?;
        assert!(!cell.hidden && !cell.clipped, "{id}");
        let bounds = cell.bounds;
        assert!(
            bounds.origin.x.0 >= right - 1.
                && bounds.size.width.0 >= 40.
                && bounds.size.height.0 >= 40.,
            "{id} {bounds:?}"
        );
        right = bounds.origin.x.0 + bounds.size.width.0;
        let y = bounds.origin.y.0 + bounds.size.height.0 / 2.;
        assert!(
            (y - *center.get_or_insert(y)).abs() <= 1.,
            "{id} {bounds:?}"
        );
    }
    Ok(())
}
