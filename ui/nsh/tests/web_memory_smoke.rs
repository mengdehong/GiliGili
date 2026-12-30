use std::time::Duration;

use nsh_client::{Client, preferences::Preferences};
use nsh_core::{platform::Os, prelude::*};
use nsh_engine::EngineConfig;
use nsh_testing::{Headless, windowed_root};
use serde_json::{Value, json};
use ui_nsh::{App, WebFormFactor, host, set_bootstrap, web_demo_platform};

fn start_web_demo(form_factor: WebFormFactor, width: f32, height: f32) -> Result<Headless, String> {
    nsh_client::reset_transient_state_for_test();
    set_bootstrap(|_req| {
        Box::pin(async {
            let app = mobile_client::in_memory_replay_application();
            Ok(Client::in_memory(app, Preferences::default()))
        })
    });
    let capabilities = json!({
        "clipboard": true,
        "picker": true,
        "openUrl": { "schemes": ["https"] },
        "host": host::WEB_HOST_CHANNELS,
    });
    let root = windowed_root::<App>()
        .app_id("io.github.giligili.web.demo.test")
        .capabilities_json(&capabilities.to_string());
    let mut cfg = EngineConfig::new(root);
    cfg.environment.os = Os::Web;
    cfg.viewport = Size {
        width: px(width),
        height: px(height),
    };
    let platform = web_demo_platform(form_factor);
    let env_reply = platform.clone();
    cfg.host
        .send(host::ENVIRONMENT, platform)
        .map_err(|_| "send environment".to_owned())?;
    cfg.host.handle(host::GET_ENVIRONMENT, move |call| {
        call.resolve(env_reply.clone());
    });
    cfg.host
        .handle(host::CODECS, |call| call.resolve(json!(["video/avc"])));
    for name in [
        host::HOME_VISIBLE,
        host::CLIPBOARD_LINKS,
        host::CAN_BACK,
        host::FULLSCREEN,
        host::FINISH,
        host::SECURE,
    ] {
        cfg.host.handle(name, |call| call.resolve(Value::Null));
    }
    cfg.host
        .handle(host::ROTATE, |call| call.resolve(Value::Bool(false)));
    let mut ui = Headless::start(cfg).map_err(|e| e.to_string())?;
    ui.first_render()?;
    Ok(ui)
}

#[test]
fn pure_memory_web_demo_boots_phone_and_tablet_and_hides_native_only_controls() -> Result<(), String>
{
    let mut phone = start_web_demo(WebFormFactor::Phone, 390., 844.)?;
    phone.wait_for_within("id:video-card-0", Duration::from_secs(5))?;
    assert!(phone.screen().id("id:nav-downloads").is_err());
    phone.press("id:video-card-0")?;
    phone.wait_for_within("id:detail-action-bar", Duration::from_secs(5))?;
    assert!(phone.screen().id("id:detail-like").is_ok());
    assert!(phone.screen().id("id:download-open").is_err());

    let mut tablet = start_web_demo(WebFormFactor::Tablet, 1180., 820.)?;
    tablet.wait_for_within("id:rail-home", Duration::from_secs(5))?;
    tablet.wait_for_within("id:video-card-0", Duration::from_secs(5))?;
    assert!(tablet.screen().id("id:rail-downloads").is_err());
    tablet.press("id:video-card-0")?;
    tablet.wait_for_within("id:detail-action-bar", Duration::from_secs(5))?;
    assert!(tablet.screen().id("id:detail-like").is_ok());
    assert!(tablet.screen().id("id:download-open").is_err());
    tablet.back()?;
    tablet.wait_for_within("id:rail-settings", Duration::from_secs(3))?;

    tablet.press("id:rail-settings")?;
    tablet.wait_for_within("id:settings", Duration::from_secs(3))?;
    if tablet.screen().id("id:settings-viewing").is_ok() {
        tablet.press("id:settings-viewing")?;
    }
    tablet.wait_for_within("id:settings-cat-4", Duration::from_secs(3))?;
    tablet.press("id:settings-cat-4")?;
    tablet.wait_for_within("id:settings-diagnostics", Duration::from_secs(3))?;

    for hidden_system in [
        "id:settings-proxy",
        "id:settings-wifi-only-download",
        "id:settings-offline-media",
        "id:settings-backup",
        "id:settings-app-update",
        "id:settings-update-channel",
        "id:settings-auto-check-updates",
        "id:settings-clear-all-data",
    ] {
        assert!(
            tablet.screen().id(hidden_system).is_err(),
            "expected {hidden_system} to be hidden on web_demo"
        );
    }

    tablet.press("id:settings-diagnostics")?;
    tablet.wait_for_within("id:settings-copy-info", Duration::from_secs(3))?;
    for hidden_diag in ["id:settings-error-log", "id:settings-clear-error-log"] {
        assert!(
            tablet.screen().id(hidden_diag).is_err(),
            "expected {hidden_diag} to be hidden on web_demo"
        );
    }

    tablet.send_host_event(host::FORM_FACTOR, json!("phone"))?;
    tablet.wait_until("switched to phone layout", Duration::from_secs(3), |s| {
        s.id("id:rail-settings").is_err() && s.id("id:video-card-0").is_ok()
    })?;
    Ok(())
}
