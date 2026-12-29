use crate::{
    browse, search, space,
    test_support::{find as control, has_text as contains, node},
    tokens::ControlStyle,
};
use nsh_core::{
    ApproxTextEngine, Core, EventKind, EventPayload, MountBatch, element::Root, prelude::*,
};

#[component]
fn Browser() -> impl IntoElement {
    let ctx = computed(ControlStyle::default);
    let result = signal(String::new());
    let emit = move |s: &str| result.set(s.to_owned());
    let tab = |label: &'static str, selected| {
        browse::tab(ctx, label, label, selected, || false, move || emit(label))
    };
    view()
        .size_full()
        .child(tab("游戏", true))
        .child(browse::week_step(
            ctx,
            true,
            false,
            || false,
            move || emit("next"),
        ))
        .child(browse::Filter::new("版本", true, false).view(
            ctx,
            || false,
            move || emit("version"),
        ))
        .child(
            search::input(ctx, "搜索", 64)
                .test_id("query")
                .on_change(move |s: &str| result.set(s.to_owned())),
        )
        .child(search::words(
            search::Group::Hot,
            &["a".into(), "b".into(), "c".into()],
            true,
            move |i, s| {
                search::word(
                    ctx,
                    search::Group::Hot,
                    i,
                    s.clone(),
                    || false,
                    move || result.set(s.clone()),
                )
                .into_view(ctx, 290., None)
            },
        ))
        .child(tab("视频", false))
        .child(browse::Filter::new("全部时长", false, false).view(
            ctx,
            || false,
            move || emit("duration"),
        ))
        .child(
            space::Identity {
                name: "名字".into(),
                avatar: None,
                level: Some(space::Level {
                    label: "LV6 硬核会员",
                    svg: include_str!("../../../../assets/icons/custom/level-6-senior.svg"),
                    width: 34,
                }),
            }
            .view(view().child(text("UID 99"))),
        )
        .child(tab("投稿", false))
        .child(space::whisper_button(
            ctx,
            || false,
            move || emit("whisper"),
        ))
        .child(text(move || result.get()))
}

fn mount() -> Result<(Core<ApproxTextEngine>, MountBatch), &'static str> {
    let mut core = Core::new(
        ApproxTextEngine,
        Size {
            width: px(800.),
            height: px(980.),
        },
    );
    core.mount_root(&Root::of::<Browser>());
    let batch = core.commit().ok_or("no frame")?;
    Ok((core, batch))
}
fn activate(label: &str, expected: &str) -> Result<(), &'static str> {
    let (mut core, batch) = mount()?;
    core.component_event(
        control(&batch, label)?.0,
        EventKind::Press,
        &EventPayload::None,
    );
    assert!(contains(&core.commit().ok_or("no response")?, expected));
    Ok(())
}
#[test]
fn area_selection_week_boundaries_and_index_filters() -> Result<(), &'static str> {
    let (_, batch) = mount()?;
    assert!(control(&batch, "游戏")?.1.accessibility.state.selected);
    assert!(control(&batch, "下一期")?.1.accessibility.state.disabled);
    assert!(control(&batch, "版本")?.1.accessibility.state.selected);
    assert_eq!(browse::adjacent_week(0, 3, true), None);
    assert_eq!(browse::adjacent_week(1, 3, true), Some(0));
    assert_eq!(browse::adjacent_week(2, 3, false), None);
    activate("版本", "version")
}
#[test]
fn search_words_keep_rank_in_the_second_column_and_filters_are_actionable()
-> Result<(), &'static str> {
    let (_, batch) = mount()?;
    assert!(contains(&batch, "3"));
    assert_eq!(
        control(&batch, "视频")?.1.accessibility.role,
        AccessibilityRole::Tab
    );
    activate("c", "c")?;
    activate("全部时长", "duration")
}
#[test]
fn creator_identity_tabs_and_actions() -> Result<(), &'static str> {
    let (_, batch) = mount()?;
    assert!(node(&batch, "LV6 硬核会员").is_some());
    for label in ["名字", "UID 99"] {
        assert!(contains(&batch, label), "{label}");
    }
    activate("投稿", "投稿")?;
    activate("私信", "whisper")
}

#[test]
fn search_input_keeps_the_exact_term() -> Result<(), &'static str> {
    let (mut core, batch) = mount()?;
    let id = node(&batch, "query").ok_or("no query field")?;
    core.component_event(
        id,
        EventKind::ChangeText,
        &EventPayload::Text {
            text: "C++".into(),
            count: 1,
        },
    );
    assert!(contains(&core.commit().ok_or("no query")?, "C++"));
    Ok(())
}

#[test]
fn category_order_includes_video_without_reassigning_the_article_id() {
    use search::ResultTab;
    let tabs = ResultTab::items(["综合", "番剧", "影视", "直播", "用户", "专栏"]);
    assert_eq!(
        tabs.map(|t| t.label(|s| s)),
        ["综合", "视频", "番剧", "影视", "直播", "用户", "专栏"]
    );
    assert_eq!(ResultTab::<&str>::id(6), "category-5");
    assert_eq!(ResultTab::selected("综合", "综合", false), tabs[0]);
    assert_eq!(ResultTab::selected("综合", "综合", true), tabs[1]);
    assert_eq!(ResultTab::selected("专栏", "综合", true), tabs[6]);
}

#[test]
fn subarea_names_do_not_replace_their_parent_scoped_ids() {
    let choices = browse::subareas([(9, "音乐"), (12, "音乐")]).collect::<Vec<_>>();
    assert_eq!(
        choices,
        [(None, "全部"), (Some(9), "音乐"), (Some(12), "音乐")]
    );
}

#[test]
fn profile_distinguishes_missing_counts_from_zero() {
    let stats = space::Stats {
        fans: Some(0),
        following: None,
        likes: Some(15),
    };
    assert_eq!(
        stats.summary("签名", |n| n.to_string()),
        "0 粉丝   ·   15 获赞   ·   签名"
    );
}

#[component]
fn GridLoading() -> impl IntoElement {
    let index = std::cell::Cell::new(0);
    let grid = browse::Grid {
        columns: 2,
        estimated_height: 160.,
        margin: 10.,
        gap: 10.,
        row_gap: 14.,
    };
    let count = signal(0);
    let loading = grid.skeleton(430., || {
        let i = index.get();
        index.set(i + 1);
        view()
            .flex_1()
            .h(px(grid.estimated_height))
            .test_id(&format!("tile-{i}"))
    });
    view().size_full().child(
        browse::grid(
            element_ref(),
            move || grid,
            move || count.get(),
            |i| i,
            move |at| {
                view()
                    .w_full()
                    .h(px(grid.estimated_height))
                    .bind_test_id(move || format!("card-{}", at.index()))
            },
        )
        .content_padding_y(px(12.))
        .header(
            view()
                .h(px(32.))
                .test_id("header")
                .on_press(move || count.set(6)),
        )
        .empty(loading),
    )
}

#[test]
fn loading_cards_follow_grid_insets_gaps_and_partial_visible_rows() -> Result<(), &'static str> {
    let mut core = Core::new(ApproxTextEngine, Size::new(px(360.), px(430.)));
    core.mount_root(&Root::of::<GridLoading>());
    let batch = core.commit().ok_or("no frame")?;
    let tile = |id| core.measure(node(&batch, id)?);
    let first = tile("tile-0").ok_or("missing first tile")?;
    let second = tile("tile-1").ok_or("missing second tile")?;
    let last = tile("tile-4").ok_or("missing final row")?;
    assert_eq!(first.frame.size, Size::new(px(165.), px(160.)));
    assert_eq!(first.page, point(px(10.), px(58.)));
    assert_eq!(second.page, point(px(185.), px(58.)));
    assert_eq!(last.page.y, px(406.));
    assert!(tile("tile-6").is_none());
    let loaded = crate::test_support::press(&mut core, &batch, "header")?;
    for (id, placeholder) in [("card-0", first), ("card-1", second), ("card-4", last)] {
        let card = core
            .measure(node(&loaded, id).ok_or("missing card")?)
            .ok_or("unplaced card")?;
        assert_eq!(card.page, placeholder.page);
        assert_eq!(card.frame.size, placeholder.frame.size);
    }
    Ok(())
}
