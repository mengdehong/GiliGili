mod common;
use app_core::network::ProxyMode;
use common::*;
use mobile_client::preferences::Preferences;
use nsh_core::Checked;
use std::time::Duration;

#[test]
fn tablet_connection_settings_validate_manual_input_and_clear_only_after_confirmation()
-> Result<(), String> {
    let (_root, mut ui) = guest_with_device(false, false, true, true, Some(800))?;
    ui.wait_for("id:rail-settings")?;
    ui.press("id:rail-settings")?;
    ui.wait_for("id:settings-cat-4")?;
    ui.press("id:settings-cat-4")?;
    ui.press("id:settings-data")?;
    ui.press("id:settings-network")?;
    ui.wait_for("id:network-settings")?;
    ui.press("id:settings-proxy")?;
    ui.press("id:setting-choice-2")?;
    let input = "id:settings-proxy-input";
    ui.wait_for(input)?;
    ui.type_text(input, "bad/host")?;
    ui.submit(input)?;
    ui.wait_for("text:请输入有效的 HTTP 或 SOCKS5 代理地址和端口。")?;
    assert_eq!(
        Preferences::load().map_err(|_| "load")?.network.proxy,
        ProxyMode::System
    );
    ui.clear(input)?;
    ui.type_text(input, "127.0.0.1:7890")?;
    ui.submit(input)?;
    ui.wait_for("id:settings-proxy >> text:手动代理")?;
    assert!(matches!(
        Preferences::load().map_err(|_| "manual")?.network.proxy,
        ProxyMode::Manual(_)
    ));
    assert!(!ui.shows("127.0.0.1:7890"));
    ui.press("id:settings-proxy")?;
    ui.press("id:setting-choice-1")?;
    ui.wait_for("id:settings-proxy >> text:直连")?;
    ui.press("id:settings-http2")?;
    ui.wait_until("HTTP/2 is disabled", Duration::from_secs(4), |s| {
        s.accessibility_state("id:settings-http2")
            .is_ok_and(|a| a.checked == Some(Checked::False))
    })?;
    key(&mut ui, "back")?;
    ui.press("id:settings-cache")?;
    ui.wait_for("id:settings-offline-media >> text:0 B · 管理")?;
    ui.press("id:settings-cache-limit")?;
    ui.press("id:setting-choice-0")?;
    ui.wait_for("id:settings-cache-limit >> text:已停用")?;
    ui.press("id:settings-clear-cache")?;
    ui.wait_for("id:settings-confirm-cache")?;
    key(&mut ui, "ok")?;
    assert!(ui.screen().id("id:settings-confirm-cache").is_err());
    ui.press("id:settings-clear-cache")?;
    key(&mut ui, "right")?;
    key(&mut ui, "ok")?;
    ui.wait_for("text:已清理")?;
    let saved = Preferences::load().map_err(|_| "settings after cache clear")?;
    assert_eq!(saved.network.proxy, ProxyMode::Direct);
    assert_eq!(saved.network.cache_max_bytes, 0);
    assert!(!saved.network.http2);
    ui.press("id:settings-clear-search")?;
    ui.wait_for("id:settings-confirm-search")?;
    key(&mut ui, "ok")?;
    assert!(ui.screen().id("id:settings-confirm-search").is_err());
    ui.press("id:settings-clear-search")?;
    key(&mut ui, "right")?;
    key(&mut ui, "ok")?;
    ui.wait_for("text:已清空搜索记录")?;
    ui.press("id:settings-local-history")?;
    ui.wait_for("id:library-section-0")?;
    assert!(ui.screen().id("id:settings").is_err());
    ui.press("id:rail-settings")?;
    ui.wait_for("id:settings-cat-4")?;
    ui.press("id:settings-cat-4")?;
    ui.press("id:settings-data")?;
    ui.press("id:settings-cache")?;
    ui.press("id:settings-offline-media")?;
    ui.wait_for("id:downloads-actions")?;
    assert!(ui.screen().id("id:settings").is_err());
    Ok(())
}
