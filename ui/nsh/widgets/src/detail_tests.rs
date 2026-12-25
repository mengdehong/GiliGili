use crate::detail::*;
use nsh_core::{
    ApproxTextEngine, Core, EventKind, EventPayload, MountBatch, MountItem, element::Root,
    prelude::*,
};

#[component]
fn DetailFixture() -> impl IntoElement {
    let expanded = signal(false);
    let selected = signal(0usize);
    let result = signal(String::new());
    view()
        .child(title_row("作品", expanded, move || {
            expanded.update(|v| *v = !*v)
        }))
        .child(statistics(
            [Some("42".into()), None, None],
            Some("禁止转载".into()),
        ))
        .child(when(expanded, || {
            season_info(&["评分 9.8".into(), "第 2 集".into()], 1.)
        }))
        .child(action_bar(
            None,
            vec![
                reaction(Action::Like, || false, || "赞".to_owned(), false)
                    .on_press(move || result.set("liked".into()))
                    .on_long_press(move || result.set("triple".into())),
            ],
            vec![],
            false,
            1.,
        ))
        .children(
            ["分 P", "合集", "分集"]
                .into_iter()
                .enumerate()
                .map(|(index, title)| {
                    episode_button(
                        view(),
                        move || title.to_owned(),
                        move || selected.get() == index,
                    )
                    .on_press(move || selected.set(index))
                    .child(
                        Episode {
                            title: title.into(),
                            badge: (index == 2).then(|| "VIP".into()),
                            ..Default::default()
                        }
                        .render(1.),
                    )
                }),
        )
        .child(
            ChoicePanel {
                title: "走哪边？".into(),
                retry: Some(7),
                error: Some("请求失败".into()),
                choices: vec![(7, "左".into()), (12, "右".into())],
            }
            .controls(
                computed(crate::tokens::ControlStyle::default),
                signal(Some(3)),
                move |i| result.set(i.to_string()),
            ),
        )
        .child(staff_strip(
            [("制作人".into(), true), ("无主页".into(), false)],
            1.,
            move |i| result.set(format!("staff-{i}")),
        ))
        .child(tags(
            vec!["音乐".into(), "演出".into()],
            Vec::new(),
            1.,
            move |i| result.set(format!("tag-{i}")),
        ))
        .child(text(move || result.get()))
        .child(text(move || format!("episode-{}", selected.get())))
}
fn mount() -> Result<(Core<ApproxTextEngine>, MountBatch), &'static str> {
    let mut core = Core::new(
        ApproxTextEngine,
        Size {
            width: px(400.),
            height: px(1500.),
        },
    );
    core.mount_root(&Root::of::<DetailFixture>());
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
fn expanding_header_reveals_season_metadata() -> Result<(), &'static str> {
    let (mut core, batch) = mount()?;
    assert!(shows(&batch, "禁止转载") && shows(&batch, "42") && !shows(&batch, "评分 9.8"));
    let update = press(&mut core, &batch, "作品")?;
    assert!(shows(&update, "评分 9.8") && shows(&update, "第 2 集"));
    assert_eq!(intro_preview(" a\n\n b "), "a b");
    Ok(())
}

#[test]
fn reactions_distinguish_click_hold_and_coin_quota() -> Result<(), &'static str> {
    let (mut core, batch) = mount()?;
    assert!(shows(&press(&mut core, &batch, "点赞")?, "liked"));
    let id = batch
        .items
        .iter()
        .find_map(|item| match item {
            MountItem::ViewProps { id, props }
                if props.accessibility.label.as_deref() == Some("点赞") =>
            {
                Some(*id)
            }
            _ => None,
        })
        .ok_or("like")?;
    core.component_event(id, EventKind::LongPress, &EventPayload::None);
    assert!(shows(&core.commit().ok_or("hold")?, "triple"));
    assert_eq!(
        CoinChoice::Limit { remaining: 1 }.subtitle(2),
        "还可补投 1 枚"
    );
    assert_ne!(
        CoinChoice::Available.subtitle(1),
        CoinChoice::Available.subtitle(2)
    );
    Ok(())
}

#[test]
fn episode_sources_and_sparse_choice_indices_keep_identity() -> Result<(), &'static str> {
    let (mut core, batch) = mount()?;
    assert!(shows(&batch, "VIP") && shows(&batch, "剩余 3 秒"));
    for (label, out) in [
        ("合集", "episode-1"),
        ("分集", "episode-2"),
        ("分 P", "episode-0"),
        ("重试", "7"),
        ("右", "12"),
        ("左", "7"),
    ] {
        assert!(shows(&press(&mut core, &batch, label)?, out));
    }
    Ok(())
}

#[test]
fn sidebar_only_collapses_on_reselect_when_allowed() {
    assert_eq!(select_tab(Some(2), 2, true), None);
    assert_eq!(select_tab(Some(2), 1, true), Some(1));
    assert_eq!(select_tab(Some(2), 2, false), Some(2));
}

#[test]
fn holds_leave_a_cancel_interval_before_triple() {
    use std::time::Duration;
    for (millis, action) in [
        (299, Release::Like),
        (300, Release::Cancel),
        (1099, Release::Cancel),
        (1100, Release::Triple),
    ] {
        assert_eq!(release_for(Duration::from_millis(millis)), action);
    }
}

#[test]
fn tags_and_credits_only_dispatch_available_targets() -> Result<(), &'static str> {
    let (mut core, batch) = mount()?;
    assert!(shows(&press(&mut core, &batch, "制作人")?, "staff-0"));
    assert!(shows(&press(&mut core, &batch, "# 演出")?, "tag-1"));
    assert!(press(&mut core, &batch, "无主页").is_err());
    Ok(())
}
