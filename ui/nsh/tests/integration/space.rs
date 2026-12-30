use crate::common::*;
use nsh_core::prelude::{Size, px};

#[test]
fn phone_settings_exposes_space_entries_without_side_rail() -> Result<(), String> {
    let (_private, mut ui) = guest_with_device(false, false, false, true, Some(360))?;
    ui.set_viewport(Size {
        width: px(360.),
        height: px(800.),
    })?;
    expect(&mut ui, "id:nav-mine")?;
    ui.press("id:nav-mine")?;
    ui.wait_for("id:mine-settings")?;
    ui.press("id:mine-settings")?;
    ui.wait_for("id:settings-account")?;
    ui.press("id:settings-account")?;
    ui.wait_for("id:settings-space-profile")?;
    assert!(ui.screen().id("id:rail-settings").is_err());
    for id in [
        "id:settings-space-profile",
        "id:settings-space-privacy",
        "id:settings-space-security",
    ] {
        let cell = ui.screen().layout(id)?.ok_or(id)?;
        assert!(!cell.clipped && !cell.hidden, "{id}");
    }
    assert!(ui.shows("个人空间"));
    ui.press("id:settings-space-privacy")?;
    ui.wait_for("id:account-back")?;
    ui.press("id:account-back")?;
    ui.wait_for("id:settings-space-privacy")?;

    ui.set_viewport(Size {
        width: px(760.),
        height: px(360.),
    })?;
    assert!(ui.screen().id("id:rail-settings").is_err());
    for id in [
        "id:settings-space-profile",
        "id:settings-space-privacy",
        "id:settings-space-security",
    ] {
        let cell = ui.screen().layout(id)?.ok_or(id)?;
        assert!(
            !cell.hidden
                && cell.bounds.origin.x.0 >= 0.
                && cell.bounds.origin.x.0 + cell.bounds.size.width.0 <= 760.5,
            "{id}"
        );
    }

    ui.press("id:settings-search")?;
    ui.type_text("id:settings-query", "空间隐私")?;
    ui.wait_for("id:find-settings-space-privacy")?;
    Ok(())
}

#[test]
fn phone_public_creator_space_supports_follow_actions_and_dm_across_orientations()
-> Result<(), String> {
    let (_private, mut ui) = guest_with_device(false, false, false, true, Some(360))?;
    ui.set_viewport(Size {
        width: px(360.),
        height: px(800.),
    })?;
    ui.wait_for("id:search-open")?;
    ui.press("id:search-open")?;
    ui.wait_for("id:search-input")?;
    ui.type_text("id:search-input", "uid:2")?;
    ui.submit("id:search-input")?;
    ui.wait_for("id:creator-section")?;
    ui.wait_for("id:creator-primary-tabs")?;
    ui.wait_for("id:creator-banner-meta")?;
    ui.wait_for("id:creator-whisper")?;
    ui.wait_for("id:follow-2")?;
    ui.wait_for("id:creator-actions")?;

    for (w, h) in [(360., 800.), (320., 600.), (760., 360.)] {
        ui.set_viewport(Size {
            width: px(w),
            height: px(h),
        })?;
        for id in [
            "id:creator-whisper",
            "id:follow-2",
            "id:creator-actions",
            "id:creator-primary-tabs",
            "id:creator-banner-meta",
        ] {
            let cell = ui.screen().layout(id)?.ok_or(id)?;
            assert!(!cell.clipped && !cell.hidden, "{id} at {w}x{h}");
            assert!(
                cell.bounds.origin.x.0 + cell.bounds.size.width.0 <= w + 0.5,
                "{id} overflow at {w}x{h}"
            );
        }
        let banner = ui
            .screen()
            .layout("id:creator-banner")?
            .ok_or("creator-banner")?;
        let actions = ui
            .screen()
            .layout("id:creator-banner-actions")?
            .ok_or("creator-banner-actions")?;
        let follow = ui.screen().layout("id:follow-2")?.ok_or("follow-2")?;
        assert!(
            actions.bounds.origin.y.0 >= banner.bounds.origin.y.0 - 1.
                && actions.bounds.origin.y.0 + actions.bounds.size.height.0
                    <= banner.bounds.origin.y.0 + banner.bounds.size.height.0 + 1.,
            "banner actions should stay inside banner at {w}x{h}"
        );
        if w < 650. && h > 460. {
            assert!(
                follow.bounds.origin.y.0
                    >= banner.bounds.origin.y.0 + banner.bounds.size.height.0 - 1.,
                "follow should sit in attached footer below banner at {w}x{h}"
            );
        } else {
            assert!(
                follow.bounds.origin.y.0 >= banner.bounds.origin.y.0 - 1.
                    && follow.bounds.origin.y.0 + follow.bounds.size.height.0
                        <= banner.bounds.origin.y.0 + banner.bounds.size.height.0 + 1.,
                "follow should stay inside banner at {w}x{h}"
            );
        }
        if h <= 460. {
            assert!(ui.screen().id("id:creator-summary").is_err());
        }
        if let Ok(Some(subfilters)) = ui.screen().layout("id:creator-subfilters") {
            let primary = ui
                .screen()
                .layout("id:creator-primary-tabs")?
                .ok_or("creator-primary-tabs")?;
            let inline = subfilters.bounds.origin.y.0 >= primary.bounds.origin.y.0 - 1.
                && subfilters.bounds.origin.y.0 + subfilters.bounds.size.height.0
                    <= primary.bounds.origin.y.0 + primary.bounds.size.height.0 + 1.;
            let wrapped = subfilters.bounds.origin.y.0
                >= primary.bounds.origin.y.0 + primary.bounds.size.height.0 - 1.;
            assert!(
                inline || wrapped,
                "subfilters should sit inline or below primary tabs at {w}x{h}"
            );
        }
    }

    ui.set_viewport(Size {
        width: px(360.),
        height: px(800.),
    })?;
    let follow_id = ui.screen().id("id:follow-2")?;
    ui.wait_for("text:粉丝勋章")?;
    ui.press("text:粉丝勋章")?;
    ui.wait_for("id:library-sign-in")?;
    assert_eq!(ui.screen().id("id:follow-2")?, follow_id);
    assert!(ui.shows("登录后查看粉丝勋章"));
    assert!(ui.shows("登录主账号"));
    assert!(!ui.shows("暂时无法查看此内容"));
    ui.wait_for("id:search-open")?;
    ui.press("id:creator-banner-meta")?;
    ui.press("id:creator-actions")?;
    ui.wait_for("text:空间操作")?;
    assert!(ui.shows("分享主页"));
    assert!(!ui.shows("复制 UID"));
    assert!(ui.shows("发私信"));
    assert!(!ui.shows("空间栏目"));
    ui.press("text:发私信")?;
    ui.wait_for("id:notifications")?;
    ui.wait_for("id:notifications-login")?;
    assert!(ui.screen().id("id:notifications-inbox").is_err());

    ui.set_environment("show dm ime", |env| env.keyboard_height = px(260.))?;
    ui.set_viewport(Size {
        width: px(760.),
        height: px(360.),
    })?;
    assert!(ui.screen().id("id:notifications").is_ok());
    assert!(ui.screen().id("id:notifications-inbox").is_err());
    ui.set_environment("hide dm ime", |env| env.keyboard_height = px(0.))?;

    ui.press("id:notifications-login")?;
    ui.wait_for("id:account-back")?;
    ui.press("id:account-back")?;
    ui.wait_for("id:notifications-login")?;
    ui.press("id:notifications-back")?;
    ui.wait_for("id:creator-section")?;

    ui.press("id:follow-2")?;
    ui.wait_for("id:account-back")?;
    ui.press("id:account-back")?;
    ui.wait_for("id:creator-section")?;

    ui.press("id:browse-back")?;
    ui.wait_for("id:home-tab-0")?;
    Ok(())
}

#[test]
fn tablet_and_tv_space_and_dm_keep_expected_boundaries() -> Result<(), String> {
    {
        let (_private, mut tablet) = guest_with_device(false, false, false, true, Some(800))?;
        tablet.set_viewport(Size {
            width: px(1280.),
            height: px(800.),
        })?;
        tablet.wait_for("id:search-open")?;
        tablet.press("id:search-open")?;
        tablet.wait_for("id:search-input")?;
        tablet.type_text("id:search-input", "uid:2")?;
        tablet.submit("id:search-input")?;
        tablet.wait_for("id:creator-whisper")?;
        let tablet_banner = tablet
            .screen()
            .layout("id:creator-banner")?
            .ok_or("tablet-banner")?;
        let tablet_actions = tablet
            .screen()
            .layout("id:creator-banner-actions")?
            .ok_or("tablet-actions")?;
        assert!(
            tablet_actions.bounds.origin.y.0 >= tablet_banner.bounds.origin.y.0 - 1.
                && tablet_actions.bounds.origin.y.0 + tablet_actions.bounds.size.height.0
                    <= tablet_banner.bounds.origin.y.0 + tablet_banner.bounds.size.height.0 + 1.,
            "tablet wide banner keeps actions inside scrim"
        );
        tablet.set_viewport(Size {
            width: px(390.),
            height: px(780.),
        })?;
        tablet.wait_for("id:creator-whisper")?;
        let split_banner = tablet
            .screen()
            .layout("id:creator-banner")?
            .ok_or("split-banner")?;
        let split_actions = tablet
            .screen()
            .layout("id:creator-banner-actions")?
            .ok_or("split-actions")?;
        let split_follow = tablet.screen().layout("id:follow-2")?.ok_or("follow-2")?;
        assert!(
            split_actions.bounds.origin.y.0 >= split_banner.bounds.origin.y.0 - 1.
                && split_actions.bounds.origin.y.0 + split_actions.bounds.size.height.0
                    <= split_banner.bounds.origin.y.0 + split_banner.bounds.size.height.0 + 1.,
            "tablet narrow split docks secondary actions inside banner top-right"
        );
        assert!(
            split_follow.bounds.origin.y.0
                >= split_banner.bounds.origin.y.0 + split_banner.bounds.size.height.0 - 1.,
            "tablet narrow split keeps compact follow in attached footer below banner"
        );
        tablet.press("id:creator-whisper")?;
        tablet.wait_for("id:notifications-login")?;
        tablet.press("id:notifications-back")?;
        tablet.wait_for("id:creator-section")?;
    }

    let (_private, mut tv) = guest_with_device(true, false, false, true, Some(960))?;
    tv.wait_for("id:rail-settings")?;
    tv.press("id:rail-settings")?;
    tv.wait_for("id:settings-account")?;
    tv.press("id:settings-account")?;
    assert!(tv.screen().id("id:settings-space-profile").is_err());
    assert!(tv.screen().id("id:settings-space-privacy").is_err());
    assert!(tv.screen().id("id:settings-space-security").is_err());
    Ok(())
}
