use super::*;
use app_core::accounts::{Account, LoginMethod};
use serde_json::json;

pub(super) fn directory(shell: Shell) -> AccountPage {
    let page = account_page(
        shell,
        None,
        None,
        Entry::Directory,
        None,
        stored(Rc::new(|| {})),
    );
    let first = NonZeroU64::MIN;
    let second = NonZeroU64::new(2).unwrap();
    page.snapshot.replace(Some(AccountSnapshot {
        accounts: [("主账号", first), ("另一个账号", second)]
            .map(|(name, mid)| Account {
                mid,
                name: name.into(),
                method: LoginMethod::App,
            })
            .to_vec(),
        selected: Purpose::ALL.map(|purpose| (purpose, Identity::Saved(first))),
    }));
    page.reading.set(false);
    page
}

pub(super) fn start<C: Component>(
    dir: &mobile_client::IsolatedProcessGuard,
) -> Result<nsh_testing::Headless, String>
where
    C::Props: Default,
{
    let root = nsh_testing::windowed_root::<C>().capabilities_json(
        r#"{"clipboard":true,"host":["giligili.environment","giligili.getEnvironment","giligili.codecs","giligili.scanQr","test.avatar"]}"#,
    );
    let mut cfg = nsh_engine::EngineConfig::new(root);
    cfg.clipboard = Some(std::sync::Arc::new(
        nsh_core::clipboard::MemoryClipboard::new(None),
    ));
    cfg.environment.os = nsh_core::platform::Os::Android;
    cfg.viewport = Size {
        width: px(320.),
        height: px(600.),
    };
    cfg.support_dir = Some(dir.runtime());
    cfg.data_dir = Some(dir.state());
    cfg.host.send(
        "giligili.environment",
        json!({
            "tv": false, "smallest_width_dp": 320, "secure_storage": false, "clipboard": true, "qr_scan": true,
            "offline_replay":true, "files": dir.files(), "cache": dir.cache()
        }),
    )?;
    cfg.host
        .handle("giligili.codecs", |call| call.resolve(json!(["video/avc"])));
    cfg.host.handle("giligili.scanQr", |call| {
        call.resolve(json!({"paste": true}))
    });
    let mut ui = nsh_testing::Headless::start(cfg).map_err(|e| e.to_string())?;
    ui.first_render()?;
    Ok(ui)
}

#[component]
fn PhoneDirectory() -> impl IntoElement {
    crate::with_shell(|shell| {
        let page = directory(shell);
        page.snapshot.with(|s| {
            let saved = s.as_mut().unwrap();
            saved.accounts[0].name = "非常长的用户名".repeat(10);
            saved.selected[Purpose::History.index()].1 = Identity::Saved(saved.accounts[1].mid);
        });
        page.rebuild();
        on_host_event("test.avatar", move |value| {
            let mid = NonZeroU64::new(value.as_u64().unwrap()).unwrap();
            page.profiles.update(|profiles| {
                profiles.insert(
                    mid,
                    ProfileState {
                        avatar: Some(format!("asset:/avatar-{mid}.png")),
                        health: LoginHealth::Valid,
                    },
                );
            });
        });
        page_view(page, Entry::Directory)
    })
}

#[test]
fn phone_directory_binds_avatars_by_uid_and_keeps_scope_after_dismissal() -> Result<(), String> {
    let dir = crate::fixture_root();
    let mut ui = start::<PhoneDirectory>(&dir)?;
    ui.wait_for("id:account-select-1")?;
    let has_image = |ui: &nsh_testing::Headless, mid: u64| {
        let id = ui.screen().id(&format!("id:account-avatar-{mid}")).unwrap();
        ui.screen()
            .layout_nodes()
            .iter()
            .any(|node| node.parent == id && node.kind == nsh_core::ViewKind::Image)
    };
    assert!(!has_image(&ui, 1) && !has_image(&ui, 2));
    ui.send_host_event("test.avatar", json!(2))?;
    assert!(!has_image(&ui, 1) && has_image(&ui, 2));
    ui.send_host_event("test.avatar", json!(1))?;
    assert!(has_image(&ui, 1) && has_image(&ui, 2));
    for id in [
        "account-add",
        "account-authorize",
        "account-scope-0",
        "account-scope-1",
        "account-scope-2",
        "account-scope-3",
        "account-scope-4",
        "account-select-1",
        "account-select-2",
    ] {
        let layout = ui.screen().layout(&format!("id:{id}"))?.ok_or(id)?;
        assert!(
            !layout.hidden
                && !layout.clipped
                && layout.bounds.size.height >= px(tokens::MIN_TOUCH_TARGET),
            "{id}: {layout:?}"
        );
        assert!(layout.bounds.origin.x >= px(0.) && layout.bounds.right() <= px(320.));
    }
    assert!(!ui.screen().selected("id:account-select-1")?);
    assert!(!ui.shows("UID 2") && !ui.shows("检查登录状态") && !ui.shows("移除账号"));
    assert!(ui.shows("添加账号") && ui.shows("扫码授权"));
    let first = ui.screen().layout("id:account-select-1")?.unwrap().bounds;
    let second = ui.screen().layout("id:account-select-2")?.unwrap().bounds;
    assert_eq!(first.origin.x, second.origin.x);
    assert!(first.bottom() <= second.origin.y);
    assert!(!ui.screen().enabled("id:account-remove-1")?);
    ui.press("id:account-scope-1")?;
    assert!(ui.screen().selected("id:account-select-1")?);
    ui.press("id:account-scope-2")?;
    assert!(ui.screen().selected("id:account-select-2")?);
    assert!(!ui.screen().selected("id:account-select-1")?);
    let drag = |ui: &mut nsh_testing::Headless, id, dx, dy| {
        ui.drag(
            id,
            point(px(dx), px(dy)),
            nsh_testing::DragOptions::default(),
        )?;
        ui.wait(Duration::from_millis(200))
    };
    let first = "id:account-select-1";
    let second = "id:account-select-2";
    drag(&mut ui, "id:account-scopes", 85., 2.)?;
    assert!(ui.screen().selected("id:account-scope-1")?);
    assert!(ui.screen().selected(first)?);
    drag(&mut ui, "id:account-scopes", -85., 2.)?;
    assert!(ui.screen().selected("id:account-scope-2")?);
    drag(&mut ui, first, -4., -55.)?;
    assert!(!ui.screen().enabled("id:account-remove-1")?);
    drag(&mut ui, first, -80., 3.)?;
    assert!(ui.screen().enabled("id:account-remove-1")?);
    assert!(ui.screen().selected(second)?);
    drag(&mut ui, second, -72., 0.)?;
    assert!(!ui.screen().enabled("id:account-remove-1")?);
    assert!(ui.screen().enabled("id:account-remove-2")?);
    drag(&mut ui, second, 65., 0.)?;
    assert!(!ui.screen().enabled("id:account-remove-2")?);
    drag(&mut ui, second, -72., 0.)?;
    ui.press(first)?;
    assert!(!ui.screen().enabled("id:account-remove-2")?);
    assert!(ui.screen().selected(second)?);
    ui.wait(Duration::from_millis(200))?;
    drag(&mut ui, second, -72., 0.)?;
    ui.back()?;
    assert!(!ui.screen().enabled("id:account-remove-2")?);
    ui.wait(Duration::from_millis(200))?;
    drag(&mut ui, second, -72., 0.)?;
    ui.press("id:account-remove-2")?;
    ui.wait_for("id:account-remove-dialog")?;
    let bounds = ui
        .screen()
        .layout("id:account-remove-dialog")?
        .unwrap()
        .bounds;
    assert!((bounds.center().y.0 - 300.).abs() <= 1.);
    let logout = "id:account-cloud-logout";
    assert_eq!(
        ui.screen().accessibility_state(logout)?.checked,
        Some(nsh_core::Checked::False)
    );
    ui.press(logout)?;
    assert_eq!(
        ui.screen().accessibility_state(logout)?.checked,
        Some(nsh_core::Checked::True)
    );
    ui.back()?;
    ui.wait_for_gone("id:account-remove-dialog", Duration::from_secs(2))?;
    assert!(!ui.screen().enabled("id:account-remove-2")?);
    drag(&mut ui, second, -72., 0.)?;
    ui.press("id:account-remove-2")?;
    assert_eq!(
        ui.screen().accessibility_state(logout)?.checked,
        Some(nsh_core::Checked::False)
    );
    ui.press("text:取消")?;
    ui.wait_for_gone("id:account-remove-dialog", Duration::from_secs(2))?;
    ui.set_viewport(Size {
        width: px(640.),
        height: px(320.),
    })?;
    assert!(ui.screen().selected("id:account-select-2")?);
    ui.press("id:account-authorize")?;
    ui.wait_for("text:请先复制登录二维码或链接")?;
    ui.back()?;
    ui.wait_for_gone("id:authorize-dialog", Duration::from_secs(2))?;
    assert!(ui.screen().selected("id:account-select-2")?);
    Ok(())
}

#[test]
fn profile_verification_distinguishes_expiry_from_a_failed_request() {
    let mut profile = ProfileState::default();
    profile.refreshed(Ok(Some("https://i0.hdslb.com/bfs/face/test.jpg".into())));
    let avatar = profile.avatar.clone();
    assert!(profile.health == LoginHealth::Valid && avatar.is_some());
    profile.refreshed(Err(RequestError::Retryable(String::new())));
    assert!(profile.health == LoginHealth::Unknown);
    assert_eq!(profile.avatar, avatar);
    profile.refreshed(Err(RequestError::SignIn(String::new())));
    assert!(profile.health == LoginHealth::SignIn);
    profile.refreshed(Ok(None));
    assert!(profile.health == LoginHealth::Valid && profile.avatar.is_none());
}
