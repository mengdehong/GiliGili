use std::{
    collections::VecDeque,
    path::Path,
    sync::{Arc, Mutex},
    time::Duration,
};

use nsh_core::{
    platform::Os,
    prelude::{Size, px},
};
use nsh_engine::EngineConfig;
use nsh_testing::{Headless, windowed_root};
use serde_json::{Value, json};

enum VoiceReply {
    Resolve(Value),
    Reject(&'static str),
}

fn selected(ui: &Headless, id: &str) -> bool {
    ui.screen()
        .accessibility_state(id)
        .is_ok_and(|state| state.selected)
}

fn key(ui: &mut Headless, key: &'static str) -> Result<(), String> {
    ui.send_host_event("giligili.key", json!(key))?;
    if matches!(key, "right" | "ok") {
        ui.send_host_event("giligili.keyUp", json!(key))?;
    }
    Ok(())
}

fn start_host(
    storage_root: &Path,
    instance_dir: &Path,
    os: Os,
    viewport: (f32, f32),
    launch_extra: Value,
    replies: Arc<Mutex<VecDeque<VoiceReply>>>,
    prompts: Arc<Mutex<Vec<String>>>,
) -> Result<Headless, String> {
    crate::common::install_native_bootstrap();
    let root = windowed_root::<ui_nsh::App>()
        .app_id("io.github.giligili.test")
        .links(ui_nsh::incoming_links())
        .capabilities_json(r#"{"clipboard":false,"host":["giligili.environment","giligili.getEnvironment","giligili.key","giligili.keyUp","giligili.shortcut","giligili.codecs","giligili.fullscreen","giligili.rotate","giligili.canRotate","giligili.finish","giligili.canBack","giligili.pip","giligili.pipMode","giligili.voiceSearch"],"network":{"hosts":[]}}"#);
    let mut cfg = EngineConfig::new(root);
    cfg.environment.os = os;
    cfg.viewport = Size {
        width: px(viewport.0),
        height: px(viewport.1),
    };
    cfg.support_dir = Some(instance_dir.join("runtime"));
    cfg.data_dir = Some(instance_dir.join("state"));
    let mut launch = json!({
        "can_rotate": false,
        "online_audio": false,
        "background_audio": false,
        "pip": false,
        "secure_storage": false,
        "system_menu": false,
        "offline": false,
        "incoming": false,
        "clipboard": false,
        "offline_replay": true,
        "files": storage_root.join("files"),
        "cache": storage_root.join("cache")
    });
    if let (Some(base), Some(extra)) = (launch.as_object_mut(), launch_extra.as_object()) {
        for (k, v) in extra {
            base.insert(k.clone(), v.clone());
        }
    }
    cfg.host
        .send("giligili.environment", launch)
        .map_err(|e| e.to_string())?;
    cfg.host
        .handle("giligili.codecs", |call| call.resolve(json!(["video/avc"])));
    for name in ["giligili.canBack", "giligili.fullscreen", "giligili.finish"] {
        cfg.host.handle(name, |call| call.resolve(Value::Null));
    }
    cfg.host.handle("giligili.voiceSearch", move |call| {
        if let Some(prompt) = call.data().get("prompt").and_then(Value::as_str) {
            prompts
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push(prompt.to_owned());
        }
        match replies
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .pop_front()
        {
            Some(VoiceReply::Resolve(value)) => call.resolve(value),
            Some(VoiceReply::Reject(reason)) => call.reject(reason),
            None => call.resolve(Value::Null),
        }
    });
    let mut ui = Headless::start(cfg).map_err(|e| e.to_string())?;
    ui.first_render().map_err(|e| e.to_string())?;
    Ok(ui)
}

#[test]
fn voice_search_tv_flow_and_platform_gating() -> Result<(), String> {
    let private = mobile_client::IsolatedProcessGuard::new().map_err(|e| e.to_string())?;
    let storage_root = private.path().join("shared");

    let replies = Arc::new(Mutex::new(VecDeque::from([
        VoiceReply::Resolve(Value::Null),
        VoiceReply::Reject("no_match"),
        VoiceReply::Reject("audio"),
        VoiceReply::Resolve(json!("  local-voice-query  ")),
        VoiceReply::Resolve(json!("voice-key-query")),
    ])));
    let prompts = Arc::new(Mutex::new(Vec::new()));
    let mut ui = start_host(
        &storage_root,
        &private.path().join("android-tv-enabled"),
        Os::Android,
        (960., 540.),
        json!({
            "tv": true,
            "device_kind": "android_tv",
            "smallest_width_dp": 540,
            "voice_search": true,
            "fullscreen_input": false
        }),
        replies,
        prompts.clone(),
    )?;

    ui.wait_for("id:side-rail")?;
    key(&mut ui, "search")?;
    ui.wait_for("id:search-box")?;
    ui.wait_for("id:search-voice")?;
    assert!(!selected(&ui, "id:search-voice"));

    key(&mut ui, "right")?;
    ui.wait_until("voice focused", Duration::from_secs(2), |s| {
        s.accessibility_state("id:search-voice")
            .is_ok_and(|a| a.selected)
    })?;

    key(&mut ui, "ok")?;
    ui.wait_until("cancel keeps focus on voice", Duration::from_secs(2), |s| {
        s.id("id:search-box").is_ok()
            && s.accessibility_state("id:search-voice")
                .is_ok_and(|a| a.selected)
    })?;
    assert!(!ui.shows("未识别到语音内容，请重试"));

    key(&mut ui, "ok")?;
    ui.wait_for("text:未识别到语音内容，请重试")?;
    assert!(selected(&ui, "id:search-voice"));

    key(&mut ui, "ok")?;
    ui.wait_for("text:未检测到麦克风输入，请检查遥控器")?;
    assert!(selected(&ui, "id:search-voice"));

    key(&mut ui, "back")?;
    ui.wait_until("search closed", Duration::from_secs(2), |s| {
        s.id("id:search-box").is_err()
    })?;

    ui.press("id:rail-account")?;
    ui.press("id:mine-history")?;
    ui.wait_for("id:library-section-0")?;
    ui.wait_for("id:grid-empty")?;
    key(&mut ui, "search")?;
    ui.wait_for("id:search-input")?;
    ui.wait_for("id:search-voice")?;

    key(&mut ui, "right")?;
    assert!(selected(&ui, "id:search-voice"));
    key(&mut ui, "ok")?;
    ui.wait_for("text:没有符合条件的条目")?;
    assert!(ui.screen().id("id:search-box").is_err());

    key(&mut ui, "back")?;
    ui.wait_for("text:还没有观看记录")?;

    key(&mut ui, "search")?;
    ui.wait_for("id:search-input")?;
    key(&mut ui, "voiceSearch")?;
    ui.wait_for("text:没有符合条件的条目")?;
    assert!(ui.screen().id("id:search-box").is_err());

    let seen = prompts.lock().unwrap_or_else(|e| e.into_inner()).clone();
    assert_eq!(
        seen,
        vec![
            "请说出要搜索的内容",
            "请说出要搜索的内容",
            "请说出要搜索的内容",
            "请说出要查找的内容",
            "请说出要查找的内容",
        ]
    );
    drop(ui);

    let hidden_cases = [
        (
            "android-tv-unavailable",
            Os::Android,
            (960., 540.),
            json!({
                "tv": true,
                "device_kind": "android_tv",
                "smallest_width_dp": 540,
                "voice_search": false,
                "fullscreen_input": false
            }),
            true,
        ),
        (
            "apple-tv",
            Os::Ios,
            (1038., 584.),
            json!({
                "tv": true,
                "device_kind": "apple_tv",
                "smallest_width_dp": 584,
                "voice_search": false,
                "fullscreen_input": true
            }),
            true,
        ),
        (
            "tablet",
            Os::Android,
            (1280., 800.),
            json!({
                "tv": false,
                "device_kind": "handheld",
                "smallest_width_dp": 800,
                "voice_search": true,
                "fullscreen_input": false
            }),
            false,
        ),
        (
            "phone",
            Os::Android,
            (390., 844.),
            json!({
                "tv": false,
                "device_kind": "handheld",
                "smallest_width_dp": 390,
                "voice_search": true,
                "fullscreen_input": false
            }),
            false,
        ),
    ];

    for (name, os, viewport, extra, is_tv) in hidden_cases {
        let mut ui = start_host(
            &storage_root,
            &private.path().join(name),
            os,
            viewport,
            extra,
            Arc::new(Mutex::new(VecDeque::new())),
            Arc::new(Mutex::new(Vec::new())),
        )?;
        ui.wait_for("id:search-open")?;
        ui.press("id:search-open")?;
        ui.wait_for("id:search-input")?;
        assert!(
            ui.screen().id("id:search-voice").is_err(),
            "{name}: voice button should be hidden"
        );
        if is_tv {
            key(&mut ui, "right")?;
            ui.wait_until(
                "submit focused without voice",
                Duration::from_secs(2),
                |s| {
                    s.accessibility_state("id:search-submit")
                        .is_ok_and(|a| a.selected)
                },
            )?;
        }
    }
    Ok(())
}
