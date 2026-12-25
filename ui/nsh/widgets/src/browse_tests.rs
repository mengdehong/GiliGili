use crate::{browse, search, space, tokens::ControlStyle};
use nsh_core::{
    ApproxTextEngine, Core, EventKind, EventPayload, MountBatch, MountItem, ViewProps,
    element::Root, prelude::*,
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
        .child(
            search::Section {
                group: search::Group::Suggestions,
                terms: vec!["Rust".into()],
                status: None,
            }
            .view(ctx, false, None, move |pick| {
                if let search::Pick::Search(s) = pick {
                    result.set(format!("open {s}"))
                }
            }),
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
                level: Some(5),
                vip: true,
                verified: Some("认证".into()),
            }
            .view(1., view().child(text("UID 99")), None::<View>),
        )
        .child(tab("投稿", false))
        .child(space::Action::Follow.view(ctx, false, || false, move || emit("follow")))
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
fn control<'a>(batch: &'a MountBatch, name: &str) -> Result<(u32, &'a ViewProps), &'static str> {
    batch
        .items
        .iter()
        .find_map(|item| match item {
            MountItem::ViewProps { id, props }
                if props.accessibility.label.as_deref() == Some(name) =>
            {
                Some((*id, props.as_ref()))
            }
            _ => None,
        })
        .ok_or("missing control")
}
fn contains(batch: &MountBatch, label: &str) -> bool {
    batch
        .items
        .iter()
        .any(|item| matches!(item,MountItem::Text{text,..} if text.text==label))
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
    for label in ["名字", "LV5", "大会员", "认证", "UID 99"] {
        assert!(contains(&batch, label), "{label}");
    }
    activate("投稿", "投稿")?;
    activate("关注", "follow")
}

#[test]
fn search_input_and_suggestions_keep_the_exact_term() -> Result<(), &'static str> {
    let (mut core, batch) = mount()?;
    let id = batch
        .items
        .iter()
        .find_map(|item| match item {
            MountItem::ViewProps { id, props } if props.test_id.as_deref() == Some("query") => {
                Some(*id)
            }
            _ => None,
        })
        .ok_or("no query field")?;
    core.component_event(
        id,
        EventKind::ChangeText,
        &EventPayload::Text {
            text: "C++".into(),
            count: 1,
        },
    );
    assert!(contains(&core.commit().ok_or("no query")?, "C++"));
    activate("Rust", "open Rust")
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

#[test]
fn live_metadata_separates_only_present_fields() -> Result<(), &'static str> {
    #[component]
    fn Rooms() -> impl IntoElement {
        view()
            .size_full()
            .children([Some("燕云十六声"), None].map(|area| {
                browse::LiveCard {
                    title: "直播间".into(),
                    streamer: Some("哦呼w".into()),
                    area: area.map(str::to_owned),
                    status: Some(true),
                    audience: None,
                    scale: 1.,
                    height: 100.,
                    title_size: 14.,
                    title_line: 20.,
                    artwork_opacity: 1.,
                    text_opacity: 1.,
                }
                .view(view())
            }))
    }
    let mut core = Core::new(
        ApproxTextEngine,
        Size {
            width: px(360.),
            height: px(480.),
        },
    );
    core.mount_root(&Root::of::<Rooms>());
    let batch = core.commit().ok_or("no frame")?;
    assert!(contains(&batch, "哦呼w · 燕云十六声"));
    assert!(contains(&batch, "哦呼w"));
    assert!(contains(&batch, "直播中"));
    Ok(())
}
