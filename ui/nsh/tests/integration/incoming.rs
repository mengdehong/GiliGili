use std::{collections::BTreeSet, time::Duration};

use crate::common::*;
use nsh_core::prelude::{Size, point, px};
use nsh_testing::{DragOptions, Headless};
use serde_json::json;

#[test]
fn manifest_and_nsh_claim_the_same_explicit_web_hosts() {
    let manifest = include_str!("../../../../apps/android/app/src/main/AndroidManifest.xml");
    let hosts: BTreeSet<_> = manifest
        .split("android:host=\"")
        .skip(1)
        .filter_map(|attribute| attribute.split_once('"').map(|(value, _)| value))
        .collect();
    let links = ui_nsh::incoming_links();
    let claimed: BTreeSet<_> = links.web().iter().map(|link| link.host()).collect();
    assert_eq!(hosts, claimed);
    assert_eq!(claimed.len(), mobile_client::incoming::web_hosts().count());
    assert!(!manifest.contains("autoVerify=\"true\""));
    assert!(!manifest.contains("android:host=\"*"));
    assert!(links.schemes().is_empty());
    assert!(links.check("https://example.org/").is_err());
    assert!(links.check("file:///tmp/file").is_err());
}

#[test]
fn phone_offers_only_the_latest_link_and_can_decline_without_playing() -> Result<(), String> {
    let (_root, mut ui) = guest_with_device(false, false, false, false, Some(390))?;
    ui.set_environment("Android 13", |env| env.os_version = (33, 0))?;
    ui.send_url_scheme("https://b23.tv/abc?tracking=discard");
    expect(&mut ui, "id:incoming-cancel")?;
    let glass = panel_alpha(&ui)?;
    assert!(glass < 128);
    assert!(ui.screen().id("id:incoming-listen").is_err());
    ui.press("id:incoming-collapse")?;
    expect(&mut ui, "id:incoming-capsule")?;
    assert!(ui.screen().id("id:incoming-accept").is_err());
    ui.press("id:incoming-capsule")?;
    expect(&mut ui, "id:incoming-cancel")?;
    ui.drag(
        "id:incoming-card",
        point(px(0.), px(-18.)),
        DragOptions::default(),
    )?;
    expect(&mut ui, "id:incoming-card")?;
    ui.drag(
        "id:incoming-card",
        point(px(0.), px(-48.)),
        DragOptions::default(),
    )?;
    expect(&mut ui, "id:incoming-capsule")?;
    ui.press("id:incoming-capsule")?;
    expect(&mut ui, "id:incoming-accept")?;
    ui.press("id:incoming-accept")?;
    ui.send_url_scheme("https://www.bilibili.com/video/BV1B7411m7LV?t=73&tag=discard");
    expect(&mut ui, "id:incoming-listen")?;
    assert!(
        ui.screen()
            .texts()
            .iter()
            .any(|text| text.contains("73 秒"))
    );
    assert!(
        !ui.screen()
            .texts()
            .iter()
            .any(|text| text.contains("discard"))
    );
    assert_eq!(media_id(ui.screen()), None);
    ui.back()?;
    ui.wait_until("closed", Duration::from_secs(3), |s| {
        s.id("id:incoming-card").is_err()
    })?;
    assert_eq!(media_id(ui.screen()), None);
    ui.set_environment("Android 12 with reduced motion", |env| {
        env.os_version = (31, 0);
        env.reduce_motion = true;
    })?;
    paste_preserves_search_and_respects_safe_insets(&mut ui, glass)
}

fn panel_alpha(ui: &Headless) -> Result<u8, String> {
    let style = ui
        .screen()
        .view_style("id:incoming-card")?
        .ok_or("missing card")?;
    assert_eq!(style.effective_opacity, 1.);
    Ok(style.background_color.unwrap_or_default().to_be_bytes()[3])
}

fn paste_preserves_search_and_respects_safe_insets(
    ui: &mut Headless,
    glass: u8,
) -> Result<(), String> {
    ui.set_viewport(Size {
        width: px(320.),
        height: px(640.),
    })?;
    ui.set_environment("phone", |env| env.safe_area.top = px(48.))?;
    expect(ui, "id:search-open")?;
    ui.press("id:search-open")?;
    expect(ui, "id:search-paste")?;
    ui.set_clipboard(Some("【分享】 https://b23.tv/abc?tag=discard".into()));
    ui.press("id:search-paste")?;
    expect(ui, "id:incoming-card")?;
    assert!(panel_alpha(ui)? > glass);
    let rect = ui
        .screen()
        .layout("id:incoming-card")?
        .ok_or("missing link card")?
        .bounds;
    assert!(rect.origin.y.0 >= 48. && rect.size.width.0 <= 296.);
    ui.set_viewport(Size {
        width: px(640.),
        height: px(320.),
    })?;
    let button = ui
        .screen()
        .layout("id:incoming-accept")?
        .ok_or("missing confirmation button")?
        .bounds;
    assert!(button.origin.y.0 + button.size.height.0 <= 320.);
    ui.press("id:incoming-close")?;
    ui.wait_until("closed", Duration::from_secs(3), |s| {
        s.id("id:incoming-card").is_err()
    })?;
    assert_eq!(ui.screen().input_text("id:search-input")?, Some(""));
    assert!(ui.screen().id("id:search-paste").is_ok());
    Ok(())
}

#[test]
fn foreground_links_are_opt_in_and_never_replace_an_explicit_share() -> Result<(), String> {
    let (_root, mut ui) = guest_with_device(false, false, false, true, Some(800))?;
    ui.set_viewport(Size {
        width: px(1024.),
        height: px(960.),
    })?;
    expect(&mut ui, "id:rail-settings")?;
    let event = "giligili.clipboardSuggestion";
    let short = json!("https://b23.tv/abc?tag=discard");
    ui.send_host_event(event, short.clone())?;
    assert!(ui.screen().id("id:incoming-capsule").is_err());
    ui.press("id:rail-settings")?;
    ui.wait_for("id:settings-cat-4")?;
    ui.press("id:settings-cat-4")?;
    ui.wait_for("id:settings-clipboard-links")?;
    ui.press("id:settings-clipboard-links")?;
    wait_checked(
        &mut ui,
        "id:settings-clipboard-links",
        nsh_core::Checked::True,
    )?;
    assert!(
        mobile_client::load_preferences()
            .map_err(|_| "read preferences")?
            .clipboard_links
    );
    ui.send_host_event(event, json!("ordinary text"))?;
    assert!(ui.screen().id("id:incoming-capsule").is_err());
    ui.send_host_event(event, short.clone())?;
    expect(&mut ui, "id:incoming-capsule")?;
    assert!(ui.screen().id("id:incoming-card").is_err());
    ui.send_url_scheme("https://www.bilibili.com/video/BV1B7411m7LV");
    expect(&mut ui, "id:incoming-listen")?;
    ui.send_host_event(event, short)?;
    ui.settle();
    assert!(ui.screen().id("id:incoming-listen").is_ok());
    ui.press("id:incoming-close")?;
    assert_eq!(media_id(ui.screen()), None);
    Ok(())
}
