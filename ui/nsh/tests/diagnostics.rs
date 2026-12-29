mod common;
use common::*;
use nsh_core::prelude::{Size, px};

#[test]
fn system_shows_one_list_and_diagnostics_copy_environment_only() -> Result<(), String> {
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
        assert!(ui.screen().id("id:settings-cdn-start").is_err());
        for id in [
            "id:settings-proxy",
            "id:settings-cache",
            "id:settings-backup",
            "id:settings-shortcuts",
            "id:settings-diagnostics",
            "id:settings-reset",
        ] {
            ui.wait_for(id)?;
        }
    }
    ui.press("id:settings-search")?;
    ui.type_text("id:settings-query", "CDN 测速")?;
    ui.press("id:find-settings-cdn-start")?;
    ui.wait_for("id:diagnostic-settings")?;
    ui.wait_for("id:settings-cdn-start")?;
    ui.wait_for("id:settings-copy-info-icon")?;
    assert!(
        ui.screen()
            .id("id:settings-copy-info >> text:复制")
            .is_err()
    );
    ui.press("id:settings-copy-info")?;
    ui.wait_for("id:settings-copy-info >> text:已复制")?;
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
