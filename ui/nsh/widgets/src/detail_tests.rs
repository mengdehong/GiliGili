use crate::{
    detail::*,
    test_support::{has_text as shows, node, press},
};
use nsh_core::{
    ApproxTextEngine, Core, EventKind, EventPayload, MountBatch, element::Root, prelude::*,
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
                reaction(
                    TripleMotion::default(),
                    computed(crate::tokens::ControlStyle::default),
                    Action::Like,
                    || false,
                    || false,
                    || "赞".to_owned(),
                    false,
                )
                .on_press(move || result.set("liked".into()))
                .on_long_press(move || result.set("triple".into())),
            ],
            vec![],
            false,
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
                            duration: (index == 2).then(|| "01:30".into()),
                            ..Default::default()
                        }
                        .render(),
                    )
                }),
        )
        .child(staff_strip(
            [("制作人".into(), true), ("无主页".into(), false)],
            1.,
            move |i| result.set(format!("staff-{i}")),
        ))
        .child(tags(vec!["音乐".into(), "演出".into()], 1., move |i| {
            result.set(format!("tag-{i}"))
        }))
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
#[test]
fn expanding_header_reveals_season_metadata() -> Result<(), &'static str> {
    let (mut core, batch) = mount()?;
    assert!(shows(&batch, "禁止转载") && shows(&batch, "42") && !shows(&batch, "评分 9.8"));
    let update = press(&mut core, &batch, "作品")?;
    assert!(shows(&update, "评分 9.8") && shows(&update, "第 2 集"));
    assert_eq!(intro_preview(" a\n\n b "), "a b");

    assert!(shows(&press(&mut core, &batch, "点赞")?, "liked"));
    let id = node(&batch, "点赞").ok_or("like")?;
    core.component_event(id, EventKind::LongPress, &EventPayload::None);
    assert!(shows(&core.commit().ok_or("hold")?, "triple"));

    assert!(shows(&batch, "01:30"));
    for (label, out) in [
        ("合集", "episode-1"),
        ("分集", "episode-2"),
        ("分 P", "episode-0"),
    ] {
        assert!(shows(&press(&mut core, &batch, label)?, out));
    }

    assert!(shows(&press(&mut core, &batch, "制作人")?, "staff-0"));
    assert!(shows(&press(&mut core, &batch, "# 演出")?, "tag-1"));
    assert!(press(&mut core, &batch, "无主页").is_err());
    Ok(())
}

#[component]
fn SelectionAndOnlineFixture() -> impl IntoElement {
    let online = signal(None::<String>);
    let searched = signal(String::new());
    view()
        .child(statistics_with_online(
            [Some("100".into()), None, None],
            Some(online),
            None,
        ))
        .child(
            view()
                .role(AccessibilityRole::Button)
                .label("set-online")
                .on_press(move || online.set(Some("1.2万+".into()))),
        )
        .child(
            view()
                .role(AccessibilityRole::Button)
                .label("clear-online")
                .on_press(move || online.set(None)),
        )
        .child(selectable_description(
            text("这是一段关于 Rust 异步编程的视频简介"),
            true,
            move |term| searched.set(format!("search:{term}")),
        ))
        .child(text(move || searched.get()))
}

#[test]
fn selectable_description_searches_selected_text_and_online_viewers_toggle_cleanly()
-> Result<(), &'static str> {
    use nsh_core::PayloadValue;

    let mut core = Core::new(
        ApproxTextEngine,
        Size {
            width: px(400.),
            height: px(900.),
        },
    );
    core.mount_root(&Root::of::<SelectionAndOnlineFixture>());
    let batch = core.commit().ok_or("render")?;
    assert!(!shows(&batch, "1.2万+ 人正在看"));
    assert!(!shows(&batch, "搜索选中文字"));

    let with_online = press(&mut core, &batch, "set-online")?;
    assert!(shows(&with_online, "1.2万+ 人正在看"));

    let cleared = press(&mut core, &batch, "clear-online")?;
    assert!(!shows(&cleared, "1.2万+ 人正在看"));

    let selectable_id =
        node(&batch, "detail-description-selectable").ok_or("selectable container")?;
    core.component_event(
        selectable_id,
        EventKind::SelectionChange,
        &EventPayload::Map(vec![(
            "text",
            PayloadValue::Str("  Rust 异步编程  ".into()),
        )]),
    );
    let selected = core.commit().ok_or("selection update")?;
    assert!(shows(&selected, "搜索选中文字"));

    let after_search = press(&mut core, &selected, "搜索选中文字")?;
    assert!(shows(&after_search, "search:Rust 异步编程"));
    assert!(!shows(&after_search, "搜索选中文字"));
    Ok(())
}

#[component]
fn CoverFixture() -> impl IntoElement {
    let url = signal("https://i0.hdslb.com/first.jpg");
    view()
        .size_full()
        .child(crate::VideoCard::cover_image(
            move || Some(url.get().to_owned()),
            true,
            || view().test_id("cover-placeholder"),
        ))
        .child(
            view()
                .test_id("next-cover")
                .on_press(move || url.set("https://i0.hdslb.com/next.jpg")),
        )
}

#[test]
fn recycled_cover_shows_a_placeholder_until_each_image_loads() -> Result<(), &'static str> {
    use nsh_core::MountItem;
    let mut core = Core::new(ApproxTextEngine, Size::new(px(160.), px(90.)));
    core.mount_root(&Root::of::<CoverFixture>());
    let batch = core.commit().ok_or("cover")?;
    let load =
        |update: &MountBatch, core: &mut Core<ApproxTextEngine>| -> Result<(), &'static str> {
            let placeholder = node(update, "cover-placeholder").ok_or("loading placeholder")?;
            let image = update
                .items
                .iter()
                .find_map(|item| match item {
                    MountItem::Image {
                        id,
                        source: Some(_),
                        ..
                    } => Some(*id),
                    _ => None,
                })
                .ok_or("cover source")?;
            core.component_event(
                image,
                EventKind::Load,
                &EventPayload::Image(Size::default()),
            );
            let loaded = core.commit().ok_or("image loaded")?;
            assert!(
                loaded
                    .items
                    .iter()
                    .any(|item| matches!(item, MountItem::Delete { id } if *id == placeholder))
            );
            Ok(())
        };
    load(&batch, &mut core)?;
    let next = press(&mut core, &batch, "next-cover")?;
    load(&next, &mut core)
}
