use crate::{
    login::*,
    shortcuts::*,
    test_support::{has_text as shows, press},
    tokens::ControlStyle,
};
use nsh_core::{ApproxTextEngine, Core, element::Root, prelude::*};

#[test]
fn qr_runs_preserve_quiet_zone_and_scale() -> Result<(), &'static str> {
    let mut pixels = vec![255; 58 * 58 * 4];
    for y in 8..10 {
        for x in 8..14 {
            let i = (y * 58 + x) * 4;
            pixels[i..i + 3].fill(0);
        }
    }
    let matrix = Matrix::from_rgba(58, 58, &pixels).ok_or("matrix")?;
    assert_eq!(matrix.modules(), 29);
    assert_eq!(matrix.size(204.), 203.);
    assert!(matrix.markup().contains("M4 4h3v1H4Z"));
    assert!(Matrix::from_rgba(58, 58, &pixels[1..]).is_none());
    Ok(())
}

#[test]
fn shortcuts_group_alternatives_without_splitting_chords() {
    let mut group = Group::new("播放");
    group.add("跳过", vec![vec!["Shift".into(), "→".into()]]);
    group.add("跳过", vec![vec!["S".into()]]);
    assert_eq!(group.rows.len(), 1);
    assert_eq!(group.rows[0].1, [vec!["Shift", "→"], vec!["S"]]);
}

#[component]
fn Challenge() -> impl IntoElement {
    let state = signal(Qr::Loading);
    let style = computed(ControlStyle::default);
    view()
        .child(qr_panel(
            style,
            move || state.get(),
            || 200.,
            || false,
            move || state.set(Qr::Loading),
        ))
        .child(
            view()
                .label("scan")
                .on_press(move || state.set(Qr::Scanned)),
        )
        .child(
            view()
                .label("expire")
                .on_press(move || state.set(Qr::Expired)),
        )
        .child(
            view()
                .label("fail")
                .on_press(move || state.set(Qr::Error("请求失败".into()))),
        )
}

#[test]
fn qr_confirmation_expiry_error_and_refresh_are_visible() -> Result<(), &'static str> {
    let mut core = Core::new(
        ApproxTextEngine,
        Size {
            width: px(360.),
            height: px(500.),
        },
    );
    core.mount_root(&Root::of::<Challenge>());
    let batch = core.commit().ok_or("render")?;
    assert!(shows(&batch, "正在生成登录二维码…"));
    for (event, message) in [
        ("scan", "等待确认登录"),
        ("expire", "二维码已过期，请重新生成。"),
        ("刷新二维码", "正在生成登录二维码…"),
        ("fail", "请求失败"),
    ] {
        assert!(shows(&press(&mut core, &batch, event)?, message));
    }
    Ok(())
}

#[test]
fn family_rows_omit_role_slots_and_switch_guest_and_members() {
    use crate::account::{Command, Manager, Profile, Role};
    use std::num::NonZeroU64;

    let alice = NonZeroU64::new(101).unwrap();
    let bob = NonZeroU64::new(202).unwrap();
    let manager = Manager {
        profiles: vec![
            Profile::new(alice, "Alice".into()),
            Profile::new(bob, "Bob".into()),
        ],
        roles: vec![
            Role {
                key: 0u8,
                label: "主账号",
                selected: Some(alice),
            },
            Role {
                key: 1u8,
                label: "观看记录",
                selected: Some(alice),
            },
        ],
    };
    let rows = manager.family_rows(None, true);
    assert!(!rows.iter().any(|r| matches!(r.command, Command::Scope(_))));
    assert!(matches!(rows[0].command, Command::Login));
    assert!(matches!(rows[1].command, Command::Select(None)));
    assert!(
        rows.iter()
            .any(|r| r.command == Command::Select(Some(alice)))
    );
    assert!(rows.iter().any(|r| r.command == Command::Select(Some(bob))));
    assert!(rows.iter().any(|r| r.command == Command::Remove(alice)));
}

#[component]
fn SmsForm() -> impl IntoElement {
    let progress = signal(Progress::Ready);
    let form = Fields::new(crate::login::Method::Sms);
    view()
        .child(
            Manual {
                ctx: computed(ControlStyle::default),
                form,
                phone_confirm: computed(|| None),
                progress: computed(move || progress.get()),
                message: signal(String::new()),
                keys: signal(false),
                event: move |event| {
                    if let FieldEvent::Activate(Item::Send) = event {
                        progress.set(Progress::Sending);
                    }
                },
            }
            .fields(),
        )
        .child(text(move || {
            format!(
                "account={} secret={}",
                form.account.get(),
                form.secret.get()
            )
        }))
}

#[test]
fn sending_sms_keeps_the_phone_and_code_fields_editable() -> Result<(), &'static str> {
    use crate::test_support::find;
    use nsh_core::{EventKind, EventPayload, MountBatch, MountItem};

    let mut core = Core::new(
        ApproxTextEngine,
        Size {
            width: px(320.),
            height: px(600.),
        },
    );
    core.mount_root(&Root::of::<SmsForm>());
    let initial = core.commit().ok_or("render")?;
    let account = find(&initial, "login-account")?.0;
    let secret = find(&initial, "login-secret")?.0;
    let send = find(&initial, "login-send")?.0;
    let submit = find(&initial, "login-submit")?.0;

    let editable = |batch: &MountBatch, target: u32| {
        batch.items.iter().rev().find_map(|item| match item {
            MountItem::Input { id, config } if *id == target => Some(config.editable),
            _ => None,
        })
    };
    let disabled = |batch: &MountBatch, target: u32| {
        batch.items.iter().rev().find_map(|item| match item {
            MountItem::ViewProps { id, props } if *id == target => {
                Some(props.accessibility.state.disabled)
            }
            _ => None,
        })
    };
    assert_eq!(editable(&initial, account), Some(true));
    assert_eq!(editable(&initial, secret), Some(true));

    core.component_event(
        account,
        EventKind::ChangeText,
        &EventPayload::Text {
            text: "13800000000".into(),
            count: 1,
        },
    );
    let typed = core.commit().ok_or("account typed")?;
    assert!(shows(&typed, "account=13800000000 secret="));

    let sending = press(&mut core, &initial, "login-send")?;
    assert_eq!(disabled(&sending, send), Some(true));
    assert_eq!(disabled(&sending, submit), Some(true));
    assert_ne!(editable(&sending, account), Some(false));
    assert_ne!(editable(&sending, secret), Some(false));

    core.component_event(
        account,
        EventKind::ChangeText,
        &EventPayload::Text {
            text: "1380000000".into(),
            count: 2,
        },
    );
    let edited = core.commit().ok_or("account edited")?;
    assert!(shows(&edited, "account=1380000000 secret="));

    core.component_event(
        secret,
        EventKind::ChangeText,
        &EventPayload::Text {
            text: "123".into(),
            count: 1,
        },
    );
    let coded = core.commit().ok_or("secret typed")?;
    assert!(shows(&coded, "account=1380000000 secret=123"));
    Ok(())
}
