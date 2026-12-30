use crate::common::*;
use mobile_client::{backup, preferences::Preferences};
use nsh_core::{ImageData, picker::PickedFile};

fn file(text: String) -> PickedFile {
    PickedFile::new(
        "settings.json",
        "application/json",
        ImageData::new(text.into_bytes()),
    )
}

#[test]
fn tablet_backup_validates_files_confirms_changes_and_forgets_credentials() -> Result<(), String> {
    let (_root, mut ui) = guest_with_device(false, false, false, true, Some(800))?;
    ui.answer_picks_myself();
    ui.wait_for("id:rail-settings")?;
    ui.press("id:rail-settings")?;
    ui.wait_for("id:settings-cat-4")?;
    ui.press("id:settings-cat-4")?;
    ui.press("id:settings-backup")?;
    ui.wait_for("id:backup-settings")?;
    ui.press("id:settings-import")?;
    ui.answer_pick(Vec::new())?;
    ui.press("id:settings-import")?;
    ui.answer_pick(vec![file("{}".into())])?;
    ui.wait_for("text:请选择兼容的 GiliGili 移动端设置备份。")?;
    let next = Preferences {
        skip_seconds: 15,
        ..Default::default()
    };
    let text = backup::export(&next).map_err(|_| "backup")?;
    for accept in [false, true] {
        ui.press("id:settings-import")?;
        ui.answer_pick(vec![file(text.clone())])?;
        ui.wait_for("id:settings-confirm-restore")?;
        if accept {
            key(&mut ui, "right")?;
        }
        key(&mut ui, "ok")?;
        if accept {
            ui.wait_for("text:已恢复")?;
        }
        let saved = mobile_client::load_preferences().map_err(|_| "load")?;
        assert_eq!(saved.skip_seconds, if accept { 15 } else { 10 });
    }
    assert!(ui.screen().id("id:settings-webdav-address").is_err());
    key(&mut ui, "back")?;
    ui.press("id:settings-reset")?;
    ui.wait_for("id:settings-confirm-reset")?;
    key(&mut ui, "left")?;
    wait_selected(&mut ui, "id:settings-reset-backup")?;
    key(&mut ui, "ok")?;
    ui.wait_for("id:backup-settings")?;
    ui.wait_for("id:settings-export")?;
    key(&mut ui, "back")?;
    ui.press("id:settings-reset")?;
    ui.wait_for("id:settings-confirm-reset")?;
    key(&mut ui, "ok")?;
    assert!(ui.screen().id("id:settings-confirm-reset").is_err());
    assert_eq!(
        mobile_client::load_preferences()
            .map_err(|_| "cancel reset")?
            .skip_seconds,
        15
    );
    ui.press("id:settings-reset")?;
    ui.wait_for("id:settings-confirm-reset")?;
    key(&mut ui, "right")?;
    key(&mut ui, "ok")?;
    ui.wait_for("text:已重置")?;
    assert_eq!(
        mobile_client::load_preferences()
            .map_err(|_| "reset")?
            .skip_seconds,
        10
    );
    ui.press("id:settings-webdav")?;
    ui.press("id:settings-webdav-address")?;
    let id = "id:settings-webdav-address-input";
    ui.type_text(id, "https://user:pw@example.org")?;
    ui.submit(id)?;
    ui.wait_for("text:请在独立的用户名和密码栏中填写凭据。")?;
    ui.clear(id)?;
    ui.type_text(id, "https://example.org")?;
    ui.submit(id)?;
    ui.wait_for("id:settings-webdav-address >> text:已填写")?;
    ui.press("id:settings-webdav-password")?;
    let id = "id:settings-webdav-password-input";
    ui.type_text(id, "temporary")?;
    ui.submit(id)?;
    ui.wait_for("id:settings-webdav-password >> text:已填写")?;
    assert!(!ui.shows("temporary"));
    ui.press("id:settings-webdav-upload")?;
    ui.wait_for("id:settings-confirm-upload")?;
    key(&mut ui, "back")?;
    key(&mut ui, "back")?;
    ui.press("id:settings-webdav")?;
    ui.wait_for("id:settings-webdav-address >> text:未配置")?;
    ui.wait_for("id:settings-webdav-password >> text:可选")?;
    Ok(())
}
