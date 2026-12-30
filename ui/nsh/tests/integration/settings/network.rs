use crate::common::*;
use app_core::network::ProxyMode;

#[test]
fn tablet_connection_settings_validate_manual_input_and_clear_only_after_confirmation()
-> Result<(), String> {
    let (_root, mut ui) = guest_with_device(false, false, true, true, Some(800))?;
    ui.wait_for("id:rail-settings")?;
    ui.press("id:rail-settings")?;
    ui.wait_for("id:settings-cat-4")?;
    ui.press("id:settings-cat-4")?;
    ui.wait_for("id:settings-proxy")?;
    ui.press("id:settings-proxy")?;
    ui.press("id:setting-choice-2")?;
    let input = "id:settings-proxy-input";
    ui.wait_for(input)?;
    ui.type_text(input, "bad/host")?;
    ui.submit(input)?;
    ui.wait_for("text:请输入有效的 HTTP 或 SOCKS5 代理地址和端口。")?;
    assert_eq!(
        mobile_client::load_preferences()
            .map_err(|_| "load")?
            .network
            .proxy,
        ProxyMode::System
    );
    ui.clear(input)?;
    ui.type_text(input, "127.0.0.1:7890")?;
    ui.submit(input)?;
    ui.wait_for("id:settings-proxy >> text:手动代理")?;
    assert!(matches!(
        mobile_client::load_preferences()
            .map_err(|_| "manual")?
            .network
            .proxy,
        ProxyMode::Manual(_)
    ));
    assert!(!ui.shows("127.0.0.1:7890"));
    ui.press("id:settings-proxy")?;
    ui.press("id:setting-choice-1")?;
    ui.wait_for("id:settings-proxy >> text:直连")?;
    ui.wait_for("id:settings-offline-media >> text:0 B")?;
    ui.wait_for("id:settings-cache")?;
    ui.press("id:settings-cache")?;
    ui.wait_for("id:settings-cache-usage")?;
    ui.press("id:settings-clear-cache-action")?;
    ui.wait_for("id:settings-confirm-cache")?;
    key(&mut ui, "ok")?;
    assert!(ui.screen().id("id:settings-confirm-cache").is_err());
    ui.press("id:settings-clear-cache")?;
    key(&mut ui, "right")?;
    key(&mut ui, "ok")?;
    ui.wait_for("text:已清理")?;
    ui.wait_for("id:settings-cache-usage >> text:0 B / 0 B")?;
    let saved = mobile_client::load_preferences().map_err(|_| "settings after cache clear")?;
    assert_eq!(saved.network.proxy, ProxyMode::Direct);
    key(&mut ui, "back")?;
    ui.press("id:settings-records")?;
    ui.press("id:settings-clear-search")?;
    ui.wait_for("id:settings-confirm-search")?;
    key(&mut ui, "ok")?;
    assert!(ui.screen().id("id:settings-confirm-search").is_err());
    ui.press("id:settings-clear-search")?;
    key(&mut ui, "right")?;
    key(&mut ui, "ok")?;
    ui.wait_for("text:已清空搜索记录")?;
    ui.press("id:settings-local-history")?;
    ui.wait_for("id:history-find")?;
    assert!(ui.screen().id("id:settings").is_err());
    ui.press("id:rail-settings")?;
    ui.wait_for("id:settings-cat-4")?;
    ui.press("id:settings-cat-4")?;
    ui.press("id:settings-offline-media")?;
    ui.wait_for("id:downloads-actions")?;
    assert!(ui.screen().id("id:settings").is_err());
    Ok(())
}
