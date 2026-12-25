mod common;
use common::*;
use nsh_core::prelude::{Size, px};

#[test]
fn system_tabs_remember_their_selection_and_diagnostics_copy_environment_only() -> Result<(), String>
{
    let (root, mut ui) = guest_with_device(false, false, false, true, Some(800))?;
    ui.wait_for("id:rail-settings")?;
    ui.press("id:rail-settings")?;
    ui.wait_for("id:settings-cat-4")?;
    ui.press("id:settings-cat-4")?;
    for width in [320., 390., 840.] {
        ui.set_viewport(Size {
            width: px(width),
            height: px(700.),
        })?;
        for id in [
            "id:settings-general",
            "id:settings-keys",
            "id:settings-data",
        ] {
            let layout = ui.screen().layout(id)?.ok_or(id)?;
            assert!(!layout.hidden && !layout.clipped, "{id}");
        }
    }
    ui.press("id:settings-data")?;
    ui.press("id:settings-cat-1")?;
    ui.press("id:settings-cat-4")?;
    ui.wait_for("id:settings-network")?;
    ui.press("id:settings-general")?;
    ui.press("id:settings-diagnostics")?;
    ui.wait_for("id:diagnostic-settings")?;
    ui.press("id:settings-copy-info")?;
    ui.wait_until(
        "diagnostic clipboard",
        std::time::Duration::from_secs(3),
        |screen| {
            screen
                .clipboard()
                .is_some_and(|text| text.contains("GiliGili"))
        },
    )?;
    let text = ui.screen().clipboard().ok_or("no clipboard data")?;
    assert!(text.contains("GiliGili") && text.contains("840 × 700"));
    assert!(text.contains("候选视频编码"));
    assert_eq!(text.lines().count(), 7);
    for private in [
        root.path().to_str().unwrap(),
        "https://",
        "cookie",
        "uid",
        "proxy",
    ] {
        assert!(!text.to_ascii_lowercase().contains(private));
    }
    key(&mut ui, "back")?;
    ui.wait_for("id:settings-diagnostics")?;
    Ok(())
}
