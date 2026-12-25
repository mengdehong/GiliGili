use super::*;

#[test]
fn movement_restores_visible_identity_and_leaves_first_row() {
    let rows = [2, 5, 8, 11, 12, 14];
    assert_eq!(neighbor(&rows, 5, "pageDown"), Some(14));
    assert_eq!(neighbor(&rows, 14, "down"), Some(14));
    assert_eq!(neighbor(&rows, 2, "up"), None);
    assert_eq!(neighbor(&rows, 4, "down"), None);
}

#[test]
fn order_never_moves_past_visible_entries() {
    assert_eq!(destination(0, -1, 3), None);
    assert_eq!(destination(1, 1, 3), Some(2));
    assert_eq!(destination(2, 1, 3), None);
    assert_eq!(destination(3, -1, 3), None);
}

#[test]
fn slider_snaps_and_clamps_at_both_limits() {
    assert_eq!(slider_index(-1., 6), 0);
    assert_eq!(slider_index(0.51, 6), 3);
    assert_eq!(slider_index(1.5, 6), 5);
    assert_eq!(slider_index(0.5, 0), 0);
}

#[test]
fn color_field_requires_complete_channels() {
    assert_eq!(parse_color(" #A1b203 "), Some([161, 178, 3]));
    for bad in ["ff", "#12345g", "ffffffff", "＋bcd"] {
        assert_eq!(parse_color(bad), None);
    }
}

use crate::tokens::{ControlStyle, UiPalette};
use nsh_core::{
    ApproxTextEngine, Core, EventKind, EventPayload, MountBatch, MountItem, ViewProps,
    element::Root,
};

#[component]
fn SettingsFixture() -> impl IntoElement {
    let ctx = computed(ControlStyle::default);
    let event = signal(String::new());
    let draft = signal(String::new());
    let edited = signal(false);
    tokens::provide_palette(computed(move || UiPalette {
        surface: if edited.get() {
            rgb(0x456789)
        } else {
            rgb(0x112233).opacity(0.6)
        },
        ..Default::default()
    }));
    let rows = vec![
        Row::new("默认开启弹幕", Control::Toggle(false)),
        Row::new(
            "主题",
            Control::Choice {
                labels: vec!["浅色".into(), "深色".into()],
                selected: Some(0),
            },
        ),
        Row::new(
            "清理缓存",
            Control::Danger {
                action: "清理",
                message: "保留离线下载",
            },
        ),
        Row::new(
            "快捷键",
            Control::Binding {
                keys: vec![vec!["Space".into()]],
                modified: true,
                editable: true,
            },
        ),
        Row::new(
            "画质",
            Control::Picker {
                action: None,
                labels: vec!["自动".into(), "高清".into()],
                selected: Some(0),
                value: "自动".into(),
            },
        ),
        Row::new(
            "预设主题",
            Control::Swatches {
                labels: ["默认深色", "纯黑（OLED）", "松林"]
                    .map(String::from)
                    .to_vec(),
                colors: vec![(0, 1, 2); 3],
                expanded: false,
                changed: false,
                selected: Some(0),
            },
        ),
    ];
    view()
        .size_full()
        .child(panel(
            ctx,
            Some("播放"),
            rows,
            Some("说明"),
            move |row, value| {
                edited.set(true);
                event.set(format!("{row}/{value}"));
            },
        ))
        .child(
            view().flex_row().child(
                field(
                    ctx,
                    "rule",
                    "关键词或正则",
                    32,
                    element_ref(),
                    draft,
                    || false,
                    || true,
                )
                .label("规则")
                .on_submit(move |s: &str| event.set(format!("提交 {s}"))),
            ),
        )
        .child(text(move || draft.get()))
        .child(text(move || event.get()))
        .child(order_entry(
            ctx,
            view(),
            OrderEntry {
                name: "推荐",
                id: "home".into(),
                detail: "启动页",
                visible: true,
                startup: true,
                index: 0,
                len: 2,
                remote: false,
            },
            || true,
            || false,
            move |d| event.set(format!("移动 {d}")),
        ))
}

type Result<T = ()> = std::result::Result<T, &'static str>;
fn mount() -> Result<(Core<ApproxTextEngine>, MountBatch)> {
    let mut core = Core::new(
        ApproxTextEngine,
        Size {
            width: px(760.),
            height: px(800.),
        },
    );
    core.mount_root(&Root::of::<SettingsFixture>());
    let first = core.commit().ok_or("mount")?;
    Ok((core, first))
}

fn node<'a>(batch: &'a MountBatch, name: &str) -> Result<(u32, &'a ViewProps)> {
    batch
        .items
        .iter()
        .find_map(|item| match item {
            MountItem::ViewProps { id, props }
                if props.accessibility.label.as_deref() == Some(name)
                    || props.test_id.as_deref() == Some(name) =>
            {
                Some((*id, props.as_ref()))
            }
            _ => None,
        })
        .ok_or("missing control")
}
fn shows(batch: &MountBatch, s: &str) -> bool {
    batch
        .items
        .iter()
        .any(|item| matches!(item,MountItem::Text{text,..} if text.text==s))
}
fn press(core: &mut Core<ApproxTextEngine>, batch: &MountBatch, name: &str) -> Result<MountBatch> {
    core.component_event(node(batch, name)?.0, EventKind::Press, &EventPayload::None);
    core.commit().ok_or("press")
}

#[test]
fn changes_are_routed_by_row_and_value_and_repaint_the_card() -> Result {
    let (mut core, first) = mount()?;
    let card = first
        .items
        .iter()
        .find_map(|item| match item {
            MountItem::ViewStyle { id, style }
                if style.background_color == rgb(0x112233).opacity(0.6).to_packed() =>
            {
                Some(*id)
            }
            _ => None,
        })
        .ok_or("card")?;
    let next = press(&mut core, &first, "默认开启弹幕")?;
    assert!(shows(&next, "0/1"));
    assert!(next.items.iter().any(|item|matches!(item,MountItem::ViewStyle{id,style} if *id==card && style.background_color==rgb(0x456789).to_packed())));
    assert!(node(&first, "浅色")?.1.accessibility.state.selected);
    assert!(shows(&press(&mut core, &first, "深色")?, "1/1"));
    assert!(shows(&press(&mut core, &first, "恢复默认")?, "3/1"));
    Ok(())
}

#[test]
fn destructive_action_requires_confirmation_and_can_be_cancelled() -> Result {
    let (mut core, first) = mount()?;
    let prompt = press(&mut core, &first, "清理")?;
    assert!(shows(&prompt, "保留离线下载") && !shows(&prompt, "2/0"));
    let cancelled = press(&mut core, &prompt, "取消")?;
    assert!(shows(&cancelled, "清理") && !shows(&cancelled, "2/0"));
    let prompt = press(&mut core, &cancelled, "清理")?;
    assert!(shows(&press(&mut core, &prompt, "确认")?, "2/0"));
    Ok(())
}

#[test]
fn rule_input_retains_the_draft_until_submission() -> Result {
    let (mut core, first) = mount()?;
    let id = node(&first, "rule")?.0;
    let input = EventPayload::Text {
        text: "^剧透.*".into(),
        count: 1,
    };
    core.component_event(id, EventKind::ChangeText, &input);
    let next = core.commit().ok_or("change")?;
    assert!(shows(&next, "^剧透.*"));
    core.component_event(id, EventKind::SubmitEditing, &input);
    assert!(shows(&core.commit().ok_or("submit")?, "提交 ^剧透.*"));
    Ok(())
}

#[test]
fn order_row_only_offers_moves_inside_the_list() -> Result {
    let (mut core, first) = mount()?;
    assert!(node(&first, "home-up").is_err());
    assert!(shows(&press(&mut core, &first, "home-down")?, "移动 1"));
    Ok(())
}

#[component]
fn FilterFixture() -> impl IntoElement {
    let ctx = computed(ControlStyle::default);
    let result = signal(String::new());
    let input = Editor {
        title: "标题正则",
        help: "",
        placeholder: "标题",
        enabled: true,
        kind: FieldKind::Regex,
        error: Some("正则表达式无效".into()),
    };
    let keywords = Editor {
        title: "关键词",
        help: "",
        placeholder: "添加",
        enabled: true,
        kind: FieldKind::Keywords(vec!["月亮".into(), "太阳".into()]),
        error: None,
    };
    let send = move |event| {
        result.set(match event {
            Edit::Submit(s) => format!("提交{s}"),
            Edit::Remove(s) => format!("移除{s}"),
        })
    };
    view()
        .size_full()
        .child(input.view(ctx, "[".into(), |_| {}, send))
        .child(keywords.view(ctx, String::new(), |_| {}, send))
        .child(text(move || result.get()))
}

#[test]
fn invalid_pattern_can_be_edited_and_keyword_removal_uses_identity() -> Result {
    let mut core = Core::new(
        ApproxTextEngine,
        Size {
            width: px(640.),
            height: px(420.),
        },
    );
    core.mount_root(&Root::of::<FilterFixture>());
    let first = core.commit().ok_or("mount")?;
    assert!(shows(&first, "正则表达式无效"));
    let id = first
        .items
        .iter()
        .find_map(|item| match item {
            MountItem::ViewProps { id, props } if props.test_id.as_deref() == Some("标题正则") => {
                Some(*id)
            }
            _ => None,
        })
        .ok_or("field")?;
    let edit = EventPayload::Text {
        text: "^剧透".into(),
        count: 1,
    };
    core.component_event(id, EventKind::ChangeText, &edit);
    core.component_event(id, EventKind::Blur, &EventPayload::None);
    assert!(shows(&core.commit().ok_or("blur")?, "提交^剧透"));
    assert!(shows(
        &press(&mut core, &first, "移除关键词 太阳")?,
        "移除太阳"
    ));
    Ok(())
}

#[test]
fn presets_and_color_editor_share_one_row_and_dispatch_separate_actions() -> Result {
    let (mut core, batch) = mount()?;
    let frame = |name| {
        let target = node(&batch, name)?.0;
        batch
            .items
            .iter()
            .find_map(|item| match item {
                MountItem::Frame { id, frame } if *id == target => Some(*frame),
                _ => None,
            })
            .ok_or("missing frame")
    };
    let first = frame("默认深色")?;
    let second = frame("纯黑（OLED）")?;
    let third = frame("松林")?;
    let edit = frame("微调配色")?;
    for next in [second, third, edit] {
        assert_eq!(next.origin.y, first.origin.y);
    }
    assert!(
        first.origin.x < second.origin.x
            && second.origin.x < third.origin.x
            && third.origin.x < edit.origin.x
    );
    assert!(shows(&press(&mut core, &batch, "松林")?, "5/2"));
    assert!(shows(&press(&mut core, &batch, "微调配色")?, "5/3"));
    Ok(())
}
