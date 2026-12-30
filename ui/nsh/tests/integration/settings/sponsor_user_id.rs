use crate::common::*;

#[test]
fn sponsor_private_user_id_supports_generate_copy_edit_and_regenerate() -> Result<(), String> {
    let (_root, mut ui) = guest_with_device(false, false, false, true, Some(800))?;
    ui.wait_for("id:rail-settings")?;
    ui.press("id:rail-settings")?;
    ui.wait_for("id:settings-search")?;
    ui.press("id:settings-search")?;
    ui.type_text("id:settings-query", "SponsorBlock")?;
    ui.wait_for("id:find-settings-sponsor")?;
    ui.press("id:find-settings-sponsor")?;
    ui.press("id:settings-sponsor")?;
    ui.wait_for("id:sponsor-settings")?;

    let initial = mobile_client::load_preferences().map_err(|_| "load")?;
    assert!(!initial.sponsor.enabled());
    assert!(initial.sponsor.user_id().is_empty());

    ui.wait_for("id:settings-sponsor-user-id >> text:未生成")?;
    ui.wait_for("id:settings-sponsor-copy-user-id >> text:未生成")?;
    ui.wait_for("id:settings-sponsor-regenerate-user-id >> text:立即生成")?;

    ui.press("id:settings-sponsor-copy-user-id")?;
    ui.wait_for("text:尚未生成私人用户 ID")?;

    ui.press("id:settings-sponsor-regenerate-user-id")?;
    ui.wait_for("text:已生成私人用户 ID")?;
    let first = mobile_client::load_preferences().map_err(|_| "load")?;
    assert!(!first.sponsor.enabled());
    let first_id = first.sponsor.user_id().to_owned();
    assert!(app_core::segments::valid_user_id(&first_id));
    let masked = first.sponsor.masked_user_id();
    assert!(masked.contains('…'));
    ui.wait_for(&format!("id:settings-sponsor-user-id >> text:{masked}"))?;
    ui.wait_for("id:settings-sponsor-copy-user-id-icon")?;
    assert!(
        ui.screen()
            .id("id:settings-sponsor-copy-user-id >> text:复制")
            .is_err()
    );
    ui.wait_for("id:settings-sponsor-regenerate-user-id >> text:重新生成")?;

    ui.press("id:settings-sponsor-copy-user-id")?;
    ui.wait_for("id:settings-sponsor-copy-user-id >> text:已复制")?;
    ui.wait_until("clipboard copy", std::time::Duration::from_secs(4), |s| {
        s.id("text:私人用户 ID 已复制").is_ok() || s.id("text:已请求复制私人用户 ID").is_ok()
    })?;

    ui.press("id:settings-sponsor-regenerate-user-id")?;
    ui.wait_for("text:已重新生成私人用户 ID")?;
    let second = mobile_client::load_preferences().map_err(|_| "load")?;
    let second_id = second.sponsor.user_id().to_owned();
    assert!(app_core::segments::valid_user_id(&second_id));
    assert_ne!(second_id, first_id);

    ui.press("id:settings-sponsor-user-id")?;
    let input = "id:settings-sponsor-user-id-input";
    ui.wait_for(input)?;
    ui.clear(input)?;
    ui.type_text(input, "too-short")?;
    ui.submit(input)?;
    ui.wait_for("text:私人用户 ID 至少需要 30 个字符，且不能包含空白。")?;

    let manual = "manual-sponsorblock-private-user-id-012345";
    ui.clear(input)?;
    ui.type_text(input, manual)?;
    ui.submit(input)?;
    ui.wait_for("text:已保存")?;
    let edited = mobile_client::load_preferences().map_err(|_| "load")?;
    assert_eq!(edited.sponsor.user_id(), manual);

    ui.press("id:settings-sponsor-user-id")?;
    ui.wait_for(input)?;
    ui.clear(input)?;
    ui.submit(input)?;
    ui.wait_for("text:已保存")?;
    ui.wait_for("id:settings-sponsor-user-id >> text:未生成")?;
    let cleared = mobile_client::load_preferences().map_err(|_| "load")?;
    assert!(cleared.sponsor.user_id().is_empty());
    Ok(())
}
