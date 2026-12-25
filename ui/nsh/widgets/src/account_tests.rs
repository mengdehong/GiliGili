use crate::{login::*, shortcuts::*, tokens::ControlStyle};
use nsh_core::{
    ApproxTextEngine, Core, EventKind, EventPayload, MountBatch, MountItem, element::Root,
    prelude::*,
};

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
        ("scan", "已扫码，请在手机确认登录。"),
        ("expire", "二维码已过期，请重新生成。"),
        ("刷新二维码", "正在生成登录二维码…"),
        ("fail", "请求失败"),
    ] {
        assert!(shows(&press(&mut core, &batch, event)?, message));
    }
    Ok(())
}
