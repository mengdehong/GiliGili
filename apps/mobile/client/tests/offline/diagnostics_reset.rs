use mobile_client::maintenance;

#[test]
fn error_log_and_reset_lifecycle_round_trip() -> Result<(), Box<dyn std::error::Error>> {
    let root = crate::common::isolated_guard()?;
    mobile_client::set_roots(root.path().join("files"), root.path().join("cache"))?;
    maintenance::clear_error_log()?;
    assert_eq!(maintenance::error_log_size()?, 0);
    assert!(maintenance::read_error_log()?.is_empty());

    maintenance::record_log(
        log::Level::Info,
        "mobile_client::test",
        "info message should not be stored",
    );
    assert_eq!(maintenance::error_log_size()?, 0);

    maintenance::record_log(
        log::Level::Warn,
        "mobile_client::test",
        "request failed https://api.bilibili.com/x/web?SESSDATA=supersecret",
    );
    let size = maintenance::error_log_size()?;
    assert!(size > 0);
    let text = maintenance::read_error_log()?;
    assert!(text.contains("[WARN] mobile_client::test"));
    assert!(text.contains("https://api.bilibili.com/x/web?<redacted>"));
    assert!(!text.contains("supersecret"));

    maintenance::clear_error_log()?;
    assert_eq!(maintenance::error_log_size()?, 0);
    assert!(maintenance::read_error_log()?.is_empty());

    maintenance::record_error("test", "before reset");
    assert!(maintenance::error_log_size()? > 0);

    maintenance::schedule_reset()?;
    assert!(maintenance::run_pending_reset()?);
    assert!(!maintenance::run_pending_reset()?);
    assert_eq!(maintenance::error_log_size()?, 0);
    assert!(maintenance::read_error_log()?.is_empty());
    Ok(())
}
