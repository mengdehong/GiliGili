use crate::{
    local::WindowBounds,
    viewport::{Display, Pixels},
};
use anyhow::{Context, Result};
use objc2::MainThreadMarker;
use objc2_app_kit::{NSApplication, NSScreen};
use objc2_core_graphics::{
    CGDisplayBounds, CGDisplayCopyDisplayMode, CGDisplayIsActive, CGDisplayMode, CGMainDisplayID,
};
use objc2_foundation::{NSNumber, ns_string};

pub fn run() -> Result<()> {
    let mtm = MainThreadMarker::new().context("display probe requires main thread")?;
    let _app = NSApplication::sharedApplication(mtm);
    let mut displays: Vec<_> = NSScreen::screens(mtm)
        .iter()
        .filter_map(|screen| display(&screen))
        .collect();
    displays.sort_by_key(|screen| (!screen.main, screen.id));
    for (index, screen) in displays.iter_mut().enumerate() {
        screen.index = index;
    }
    serde_json::to_writer(std::io::stdout(), &displays)?;
    Ok(())
}

fn display(screen: &NSScreen) -> Option<Display> {
    let number = screen.deviceDescription().objectForKey(ns_string!("NSScreenNumber"))?;
    let id = number.downcast_ref::<NSNumber>()?.unsignedIntValue();
    if !CGDisplayIsActive(id) {
        return None;
    }
    let mode = CGDisplayCopyDisplayMode(id)?;
    let frame = CGDisplayBounds(id);
    let bounds = WindowBounds {
        x_pt: frame.origin.x,
        y_pt: frame.origin.y,
        width_pt: frame.size.width,
        height_pt: frame.size.height,
    };
    let local = screen.frame();
    let visible = screen.visibleFrame();
    let work = WindowBounds {
        x_pt: bounds.x_pt + visible.origin.x - local.origin.x,
        y_pt: bounds.y_pt + local.origin.y + local.size.height - visible.origin.y - visible.size.height,
        width_pt: visible.size.width,
        height_pt: visible.size.height,
    };
    let inset = screen.safeAreaInsets();
    let safe = WindowBounds {
        x_pt: bounds.x_pt + inset.left,
        y_pt: bounds.y_pt + inset.top,
        width_pt: bounds.width_pt - inset.left - inset.right,
        height_pt: bounds.height_pt - inset.top - inset.bottom,
    };
    let rate = CGDisplayMode::refresh_rate(Some(&mode));
    let max = screen.maximumFramesPerSecond();
    Some(Display {
        id,
        index: 0,
        name: screen.localizedName().to_string(),
        main: id == CGMainDisplayID(),
        physical_px: None,
        backing_px: Pixels {
            width: CGDisplayMode::pixel_width(Some(&mode)).try_into().ok()?,
            height: CGDisplayMode::pixel_height(Some(&mode)).try_into().ok()?,
        },
        bounds_pt: bounds,
        work_area_pt: work,
        fullscreen_safe_area_pt: (safe != bounds).then_some(safe),
        scale: screen.backingScaleFactor(),
        refresh_hz: (rate > 0.0).then_some(rate),
        max_refresh_hz: (max > 0).then_some(max as f64),
    })
}
