use nsh_core::{platform::Os, prelude::*};
use nsh_engine::EngineConfig;
use nsh_testing::{Headless, windowed_root};
use ui_nsh::{
    kit::{InputContext, ScrollableTabs, TabItem, navigation::*, search::*},
    policy::{DeviceKind, reactive_context},
    tokens::icons,
};

#[component]
fn NavigationFixture() -> impl IntoElement {
    fixture_for_device(DeviceKind::AndroidTv)
}

#[component]
fn TabletNavigation() -> impl IntoElement {
    fixture_for_device(DeviceKind::Handheld)
}

fn fixture_for_device(device: DeviceKind) -> impl IntoElement {
    let keys = signal(true);
    let ctx = reactive_context(device, keys, Some(800.));
    let input = InputContext {
        ui_ctx: ctx,
        keys,
        fullscreen_input: false,
    };
    let current = signal(0usize);
    let open = signal(false);
    let term = signal(String::new());
    let items = [
        "one", "two", "three", "four", "five", "six", "seven", "eight", "nine",
    ]
    .into_iter()
    .enumerate()
    .map(|(value, id)| RailItem {
        profile: (value == 8).then(|| {
            computed(move || {
                (current.get() == 8).then(|| RailProfile {
                    name: "测试用户".into(),
                    avatar: Some("https://i0.hdslb.com/bfs/face/test.jpg".into()),
                })
            })
        }),
        unread: (value == 0).then(|| computed(move || if current.get() == 0 { 37 } else { 0 })),
        reselect: None,
        value,
        id,
        label: id,
        glyph: icons::HOME,
    })
    .collect();
    let rail = destinations(
        input,
        RailPlacement::Sidebar { main: 6 },
        items,
        move |i| i == current.get(),
        |_| false,
        move |i| current.set(i),
    );
    let center = ScrollableTabs::new().view(
        ctx,
        || {
            ["首页", "推荐", "精选", "每周必看", "入站必刷"]
                .into_iter()
                .enumerate()
                .map(|(i, label)| TabItem::new(label).with_test_id(format!("tab-{i}")))
                .collect()
        },
        move || current.get().min(4),
        || None,
        move |i| current.set(i),
    );
    let bar = toolbar(
        ctx,
        actions().child(
            history_button(
                ctx,
                false,
                move || current.get() > 0,
                || false,
                move || current.set(0),
            )
            .test_id("prev"),
        ),
        center,
        actions().child(search_trigger(ctx, || false, move || open.set(true))),
    )
    .test_id("bar");
    view()
        .size_full()
        .child(workspace(bar, rail, view().flex_1().test_id("page")))
        .child(when(open, move || {
            search_surface(
                ctx,
                || Some(8),
                false,
                move || open.set(false),
                view()
                    .test_id("panel")
                    .child(
                        view().flex_row().child(
                            search_field(ctx, "关键词", 24, || true)
                                .test_id("field")
                                .value(term)
                                .on_change(move |s: &str| term.set(s.into())),
                        ),
                    )
                    .child(text(move || term.get())),
            )
        }))
}

#[test]
fn full_width_toolbar_and_grouped_destinations_survive_resize() -> Result<(), String> {
    let mut cfg = EngineConfig::new(windowed_root::<NavigationFixture>());
    cfg.environment.os = Os::Android;
    cfg.viewport = Size {
        width: px(960.),
        height: px(540.),
    };
    let mut ui = Headless::start(cfg).map_err(|e| e.to_string())?;
    ui.first_render()?;
    let top = ui.screen().layout("id:bar")?.unwrap().bounds;
    let rail = ui.screen().layout("id:side-rail")?.unwrap().bounds;
    assert!(top.size.width.0 > 900. && rail.origin.y.0 >= top.origin.y.0 + top.size.height.0 - 1.);
    for id in ["id:one", "id:nine"] {
        let row = ui.screen().layout(id)?.unwrap();
        assert!(
            (row.bounds.origin.x.0 - rail.origin.x.0
                + (row.bounds.size.width.0 - rail.size.width.0) / 2.)
                .abs()
                <= 1.,
            "{id} is off center"
        );
        assert!(!row.hidden && !row.clipped, "{id}");
    }
    assert!(ui.screen().accessibility_state("id:prev")?.disabled);
    assert!(ui.screen().id("id:rail-unread").is_ok());
    ui.press("id:five")?;
    assert!(ui.screen().id("id:rail-unread").is_err());
    assert!(ui.screen().accessibility_state("id:five")?.selected);
    assert!(!ui.screen().accessibility_state("id:prev")?.disabled);
    ui.set_viewport(Size {
        width: px(390.),
        height: px(560.),
    })?;
    ui.wait_until("last tab visible", std::time::Duration::from_secs(2), |s| {
        s.layout("id:tab-4")
            .ok()
            .flatten()
            .is_some_and(|r| !r.hidden && !r.clipped)
    })?;
    ui.press("id:prev")?;
    assert!(ui.screen().accessibility_state("id:one")?.selected);
    ui.press("id:search-open")?;
    ui.type_text("id:field", "test")?;
    assert!(ui.shows("test"));
    ui.set_viewport(Size {
        width: px(1280.),
        height: px(720.),
    })?;
    let panel = ui.screen().layout("id:panel")?.unwrap().bounds;
    assert!(panel.origin.x.0 > 640. && panel.size.width.0 <= 560.);
    assert!(ui.shows("test"));
    Ok(())
}

#[component]
fn PhoneFixture() -> impl IntoElement {
    let keys = signal(false);
    let ctx = reactive_context(DeviceKind::Handheld, keys, Some(320.));
    let input = InputContext {
        ui_ctx: ctx,
        keys,
        fullscreen_input: false,
    };
    let current = signal(1usize);
    let dest = signal(0usize);
    let tab_bar = actions()
        .h(px(48.))
        .children(
            ["直播", "推荐", "热门", "番剧", "影视"]
                .into_iter()
                .enumerate()
                .map(|(i, label)| {
                    ui_nsh::kit::tabs::fixed_tab(
                        input,
                        label,
                        move || current.get() == i,
                        || false,
                        move || current.set(i),
                    )
                    .test_id(&format!("tab-{i}"))
                }),
        )
        .child(search_trigger(ctx, || false, || {}));
    let items = ["home", "social", "me"]
        .into_iter()
        .enumerate()
        .map(|(value, id)| RailItem {
            profile: None,
            unread: None,
            reselect: None,
            value,
            id,
            label: id,
            glyph: icons::HOME,
        })
        .collect();
    view()
        .size_full()
        .child(tab_bar)
        .child(view().flex_1())
        .child(destinations(
            input,
            RailPlacement::Bottom,
            items,
            move |i| dest.get() == i,
            |_| false,
            move |i| dest.set(i),
        ))
}

#[test]
fn fixed_phone_tabs_and_thumb_targets_fit_at_320dp() -> Result<(), String> {
    let mut cfg = EngineConfig::new(windowed_root::<PhoneFixture>());
    cfg.environment.os = Os::Android;
    cfg.viewport = Size {
        width: px(320.),
        height: px(640.),
    };
    let mut ui = Headless::start(cfg).map_err(|e| e.to_string())?;
    ui.first_render()?;
    for id in ["id:tab-0", "id:tab-4", "id:me", "id:home", "id:search-open"] {
        let row = ui.screen().layout(id)?.unwrap();
        assert!(!row.hidden && !row.clipped, "{id}");
    }
    assert_eq!(
        ui.screen()
            .layout("id:search-open")?
            .unwrap()
            .bounds
            .size
            .width
            .0,
        48.
    );
    ui.press("id:tab-4")?;
    ui.press("id:me")?;
    assert!(ui.screen().accessibility_state("id:tab-4")?.selected);
    assert!(ui.screen().accessibility_state("id:me")?.selected);
    Ok(())
}

#[test]
fn tablet_rail_ends_above_the_system_bar_and_pins_utility_buttons() -> Result<(), String> {
    let mut cfg = EngineConfig::new(windowed_root::<TabletNavigation>());
    cfg.environment.os = Os::Android;
    cfg.environment.safe_area.bottom = px(56.);
    cfg.environment.safe_area.left = px(36.);
    cfg.viewport = Size {
        width: px(1280.),
        height: px(800.),
    };
    let mut ui = Headless::start(cfg).map_err(|e| e.to_string())?;
    ui.first_render()?;
    let prev = ui.screen().layout("id:prev")?.unwrap().bounds;
    let search = ui.screen().layout("id:search-open")?.unwrap().bounds;
    assert_eq!(prev.size, search.size);
    assert_eq!(prev.center().y, search.center().y);
    assert!(prev.origin.x.0 >= 36. && prev.size.width.0 >= 40.);
    assert!(ui.shows("9+"));
    assert_eq!(
        ui.screen().accessibility(Some("id:one"))?.unwrap().name,
        "one · 37 条未读"
    );
    for height in [800., 390., 680.] {
        ui.set_viewport(Size {
            width: px(1280.),
            height: px(height),
        })?;
        let bottom = |id: &str| -> Result<f32, String> {
            let row = ui.screen().layout(id)?.ok_or("missing row")?;
            assert!(!row.hidden && !row.clipped, "{id}");
            Ok(row.bounds.origin.y.0 + row.bounds.size.height.0)
        };
        let end = bottom("id:side-rail")?;
        assert_eq!(end, height - 56.);
        let gap = end - bottom("id:nine")?;
        assert!((4.0..=16.1).contains(&gap), "{gap}");
        if height >= 680. {
            assert_eq!(gap, 16.);
        }
        bottom("id:seven")?;
    }
    let name = |ui: &Headless| -> Result<String, String> {
        Ok(ui
            .screen()
            .accessibility(Some("id:nine"))?
            .ok_or("account")?
            .name)
    };
    let images = |ui: &Headless| {
        ui.screen()
            .layout_nodes()
            .into_iter()
            .filter(|node| node.kind == nsh_core::ViewKind::Image)
            .count()
    };
    let initial = images(&ui);
    assert_eq!(name(&ui)?, "nine");
    ui.press("id:nine")?;
    assert_eq!(images(&ui), initial + 1);
    assert_eq!(name(&ui)?, "nine · 测试用户");
    ui.press("id:one")?;
    assert_eq!(images(&ui), initial);
    assert_eq!(name(&ui)?, "nine");
    Ok(())
}

const LONG_TERM: &str =
    "超宽搜索关键词的显示可以省略但必须在窄栏中完整保留最后几个字用于无障碍按钮名称和提交内容";

#[component]
fn SearchWords() -> impl IntoElement {
    use ui_nsh_widgets::search::{Group, word, words};

    let keys = signal(false);
    let ctx = reactive_context(DeviceKind::Handheld, keys, Some(800.));
    let submitted = signal(String::new());
    let sidebar = signal(56.);
    on_host_event("giligili.key", move |_| keys.set(true));
    let render = |group, id: &'static str, terms: &[String]| {
        words(group, terms, false, |i, term| {
            let label = term.clone();
            let press = move || {
                keys.set(false);
                submitted.set(format!("提交 {term}"));
            };
            let mut item = word(ctx, group, i, label, move || i == 2 && keys.get(), press);
            item.button = item.button.test_id(&format!("{id}-button-{i}"));
            let remove = (group == Group::History).then(|| {
                view()
                    .size(px(28.))
                    .test_id("remove")
                    .on_press(move || submitted.set("移除".into()))
            });
            item.into_view(ctx, 290., remove)
                .test_id(&format!("{id}-{i}"))
        })
        .test_id(id)
    };
    view()
        .flex_row()
        .child(
            view()
                .w(move || px(sidebar.get()))
                .h(px(44.))
                .test_id("rail")
                .on_press(move || sidebar.set(128.)),
        )
        .child(view().flex_grow(2.).basis(px(0.)).min_w_0())
        .child(
            view()
                .flex_1()
                .min_w_0()
                .p(px(10.))
                .child(render(
                    Group::Discovery,
                    "discover",
                    &["短词".into(), "另一个".into(), LONG_TERM.into()],
                ))
                .child(render(Group::History, "recent", &[LONG_TERM.into()]))
                .child(render(Group::Hot, "hot", &[LONG_TERM.into()]))
                .child(text(move || submitted.get()).number_of_lines(1)),
        )
}

#[test]
fn tablet_search_chips_fit_their_column_without_shortening_the_query() -> Result<(), String> {
    let root = windowed_root::<SearchWords>().capabilities_json(r#"{"host":["giligili.key"]}"#);
    let mut cfg = EngineConfig::new(root);
    cfg.environment.os = Os::Android;
    let mut ui = Headless::start(cfg).map_err(|e| e.to_string())?;
    ui.first_render()?;
    ui.send_host_event("giligili.key", serde_json::json!("down"))?;
    for width in [800., 680., 390., 1280., 800.] {
        ui.set_viewport(Size {
            width: px(width),
            height: px(800.),
        })?;
        let bounds = |id: &str| ui.screen().layout(id).unwrap().unwrap().bounds;
        for (id, i) in [("discover", 2), ("recent", 0), ("hot", 0)] {
            let panel = bounds(&format!("id:{id}"));
            let item = bounds(&format!("id:{id}-{i}"));
            let button = bounds(&format!("id:{id}-button-{i}"));
            assert!(
                item.right() <= panel.right() && button.right() <= item.right(),
                "{width} {id}: {item:?} {panel:?}"
            );
            if id != "hot" {
                assert!(item.size.width.0 <= 290.);
            }
        }
        assert!(bounds("id:remove").right() <= bounds("id:recent").right());
        if width >= 680. {
            assert_eq!(
                bounds("id:discover-0").origin.y,
                bounds("id:discover-1").origin.y
            );
        }
        assert!(
            ui.screen()
                .accessibility_state("id:discover-button-2")?
                .selected
        );
        ui.press("id:rail")?;
    }
    let id = "id:discover-button-2";
    assert_eq!(
        ui.screen().accessibility(Some(id))?.unwrap().name,
        LONG_TERM
    );
    ui.press(id)?;
    assert!(ui.shows(&format!("提交 {LONG_TERM}")));
    assert!(!ui.screen().accessibility_state(id)?.selected);
    ui.press("id:remove")?;
    assert!(ui.shows("移除"));
    Ok(())
}

#[component]
fn PhoneSettingsHeaderFixture() -> impl IntoElement {
    let keys = signal(false);
    let ctx = reactive_context(DeviceKind::Handheld, keys, Some(412.));
    view().size_full().child(toolbar(
        ctx,
        toolbar_button(ctx, icons::BACK, "返回", || false, || false, || {}).test_id("back"),
        text("设置").test_id("title"),
        actions()
            .child(text("已保存"))
            .child(search_trigger(ctx, || false, || {})),
    ))
}

#[test]
fn phone_landscape_toolbar_keeps_title_next_to_back_button() -> Result<(), String> {
    let mut cfg = EngineConfig::new(windowed_root::<PhoneSettingsHeaderFixture>());
    cfg.environment.os = Os::Android;
    cfg.environment.safe_area.left = px(36.);
    cfg.environment.safe_area.top = px(24.);
    cfg.environment.safe_area.right = px(16.);
    cfg.viewport = Size {
        width: px(915.),
        height: px(412.),
    };
    let mut ui = Headless::start(cfg).map_err(|e| e.to_string())?;
    ui.first_render()?;
    let back = ui.screen().layout("id:back")?.ok_or("back")?.bounds;
    let title = ui.screen().layout("id:title")?.ok_or("title")?.bounds;
    let search = ui.screen().layout("id:search-open")?.unwrap().bounds;
    assert!(search.origin.y.0 >= 24. && search.right().0 <= 915. - 16.);
    assert!(back.origin.x.0 >= 36.);
    assert_eq!(search.center().y, back.center().y);
    let gap = title.origin.x.0 - back.right().0;
    assert!((0. ..=12.).contains(&gap), "unexpected header gap: {gap}");
    Ok(())
}
