use crate::login::Method;
use crate::{account::*, login::*, shortcuts::*, tokens::ControlStyle};
use nsh_core::{
    ApproxTextEngine, Core, EventKind, EventPayload, MountBatch, MountItem, element::Root,
    prelude::*,
};
use std::num::NonZeroU64;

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
fn Example() -> impl IntoElement {
    let style = computed(ControlStyle::default);
    let mode = signal(Method::Qr);
    let result = signal(String::new());
    let dispatch = move |action: Action<u8>| result.set(format!("{action:?}"));
    let uid = NonZeroU64::MIN;
    let accounts = Manager {
        profiles: vec![Profile::new(uid, "长昵称".repeat(30))],
        roles: vec![
            Role {
                key: 0,
                primary: true,
                label: "主账号",
                description: "",
                selected: Some(uid),
            },
            Role {
                key: 1,
                primary: false,
                label: "播放",
                description: "",
                selected: None,
            },
        ],
        ..Default::default()
    };
    view()
        .child(tabs(
            style,
            &[Method::Qr, Method::Cookie],
            mode,
            || true,
            |_| false,
            move |m| mode.set(m),
        ))
        .child(when(
            move || mode.get() == Method::Cookie,
            move || cookie_form(style, || false, move |_| result.set("sent".into())),
        ))
        .child(accounts.switcher(style, dispatch))
        .child(accounts.manager(style, dispatch))
        .child(prompt(style, Prompt::Guest, move |yes| {
            result.set(format!("confirm {yes}"))
        }))
        .child(text(move || result.get()))
}

fn mount() -> Result<(Core<ApproxTextEngine>, MountBatch), &'static str> {
    let mut core = Core::new(
        ApproxTextEngine,
        Size {
            width: px(400.),
            height: px(1500.),
        },
    );
    core.mount_root(&Root::of::<Example>());
    let batch = core.commit().ok_or("render")?;
    Ok((core, batch))
}
fn press(
    core: &mut Core<ApproxTextEngine>,
    batch: &MountBatch,
    label: &str,
) -> Result<MountBatch, &'static str> {
    let id = batch
        .items
        .iter()
        .find_map(|i| match i {
            MountItem::ViewProps { id, props }
                if props.accessibility.label.as_deref() == Some(label) =>
            {
                Some(*id)
            }
            _ => None,
        })
        .ok_or("button")?;
    core.component_event(id, EventKind::Press, &EventPayload::None);
    core.commit().ok_or("update")
}
fn shows(batch: &MountBatch, label: &str) -> bool {
    batch
        .items
        .iter()
        .any(|i| matches!(i, MountItem::Text{text,..} if text.text==label))
}
#[test]
fn switching_to_cookie_rejects_empty_submission() -> Result<(), &'static str> {
    let (mut core, batch) = mount()?;
    let next = press(&mut core, &batch, "Cookie")?;
    let invalid = press(&mut core, &next, "验证并登录")?;
    assert!(shows(&invalid, "请先粘贴 Cookie"));
    Ok(())
}
#[test]
fn split_switcher_and_role_picker_dispatch_distinct_actions() -> Result<(), &'static str> {
    let (mut core, batch) = mount()?;
    assert!(shows(&batch, "当前分流状态"));
    let choice = press(&mut core, &batch, "游客模式")?;
    assert!(shows(&choice, "Switch(None)"));
    let roles = press(&mut core, &batch, "分场景指定账号")?;
    let options = press(&mut core, &roles, "播放")?;
    let choice = press(&mut core, &options, &"长昵称".repeat(30))?;
    assert!(shows(&choice, "Assign(1, Some(1))"));
    Ok(())
}
#[test]
fn guest_prompt_requires_explicit_choice() -> Result<(), &'static str> {
    let (mut core, batch) = mount()?;
    assert!(shows(&press(&mut core, &batch, "取消")?, "confirm false"));
    assert!(shows(
        &press(&mut core, &batch, "切换到游客模式")?,
        "confirm true"
    ));
    Ok(())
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
            None::<fn()>,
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
        ("scan", "已扫码，请在手机确认登录。"),
        ("expire", "二维码已过期，请重新生成。"),
        ("刷新二维码", "正在生成登录二维码…"),
        ("fail", "请求失败"),
    ] {
        assert!(shows(&press(&mut core, &batch, event)?, message));
    }
    Ok(())
}

#[component]
fn Settings() -> impl IntoElement {
    let result = signal(String::new());
    view()
        .child(privacy(
            computed(ControlStyle::default),
            vec![(7, "公开关注", false)],
            true,
            false,
            move |key, value| result.set(format!("{key} {value}")),
            move || result.set("save".into()),
        ))
        .child(text(move || result.get()))
}

#[test]
fn privacy_toggles_are_separate_from_save() -> Result<(), &'static str> {
    let mut core = Core::new(
        ApproxTextEngine,
        Size {
            width: px(420.),
            height: px(500.),
        },
    );
    core.mount_root(&Root::of::<Settings>());
    let batch = core.commit().ok_or("render")?;
    assert!(shows(&press(&mut core, &batch, "公开关注")?, "7 true"));
    assert!(shows(&press(&mut core, &batch, "保存空间隐私")?, "save"));
    Ok(())
}
