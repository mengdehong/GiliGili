use crate::common::*;
use mobile_client::maintenance;
use std::time::Duration;

#[test]
fn diagnostics_shows_redacted_error_log_copies_and_clears() -> Result<(), String> {
    let (_root, mut ui) = guest_with_device(false, false, false, true, Some(800))?;
    ui.wait_for("id:rail-settings")?;

    maintenance::clear_error_log().map_err(|_| "initial clear")?;
    maintenance::record_log(
        log::Level::Warn,
        "ui_nsh::diagnostics_test",
        "proxy http://alice:secretpw@127.0.0.1:7890/api?SESSDATA=topsecretcookie failed",
    );
    let expected_size = maintenance::error_log_size().map_err(|_| "size")?;
    assert!(expected_size > 0);

    ui.press("id:rail-settings")?;
    ui.wait_for("id:settings-cat-4")?;
    ui.press("id:settings-cat-4")?;
    ui.press("id:settings-diagnostics")?;
    ui.wait_for("id:diagnostic-settings")?;
    ui.wait_for("id:settings-error-log")?;
    ui.wait_for("id:settings-clear-error-log")?;

    ui.press("id:settings-error-log")?;
    ui.wait_for("id:settings-error-log-sheet")?;
    ui.wait_for("id:settings-error-log-content")?;

    ui.press("id:settings-copy-error-log")?;
    ui.wait_for("id:settings-copy-error-log >> text:已复制")?;
    ui.wait_until("error log clipboard", Duration::from_secs(3), |screen| {
        screen
            .clipboard()
            .is_some_and(|text| text.contains("ui_nsh::diagnostics_test"))
    })?;
    let copied = ui.screen().clipboard().ok_or("missing clipboard")?;
    assert!(copied.contains("http://<redacted>@127.0.0.1:7890/api?<redacted>"));
    for secret in ["alice", "secretpw", "topsecretcookie"] {
        assert!(!copied.contains(secret), "leaked {secret}");
    }
    ui.wait_for("text:已请求复制运行日志")?;

    ui.press("id:settings-sheet-clear-error-log")?;
    ui.wait_for("id:settings-error-log-empty")?;
    ui.wait_for("text:已清理运行日志")?;
    ui.wait_for("text:日志占用：0 B · 已清理运行日志")?;
    assert_eq!(
        maintenance::error_log_size().map_err(|_| "size after clear")?,
        0
    );

    key(&mut ui, "back")?;
    ui.wait_for("id:settings-error-log >> text:0 B")?;

    maintenance::record_error("ui_nsh::diagnostics_test", "second error");
    assert!(maintenance::error_log_size().map_err(|_| "second size")? > 0);
    ui.press("id:settings-clear-error-log")?;
    ui.wait_until("log cleared from row", Duration::from_secs(3), |_| {
        maintenance::error_log_size().is_ok_and(|bytes| bytes == 0)
    })?;
    ui.wait_for("id:settings-error-log >> text:0 B")?;
    Ok(())
}
