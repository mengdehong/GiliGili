use super::*;
use nsh_client::live::{Browse as LiveSection, LiveArea, LiveSubarea};
use nsh_core::platform::Os;
use nsh_engine::EngineConfig;
use nsh_testing::{Headless, windowed_root};
use serde_json::json;
use std::num::{NonZeroU32, NonZeroU64};

fn live_page(rooms: std::ops::RangeInclusive<u64>, next: Option<u32>) -> catalog::Page {
    let items = rooms
        .map(|id| Card {
            target: Target::Live(NonZeroU64::new(id).unwrap()),
            title: format!("关注直播间 {id}"),
            owner: format!("主播 {id}"),
            cover: None,
            views: Some(id * 100),
            duration: None,
            progress: None,
            document: None,
            post: None,
            published: None,
            owner_id: None,
            danmaku: None,
            viewed_at: None,
            history_key: None,
            badge: Some("直播中".into()),
        })
        .collect();
    catalog::Page {
        items,
        next: next.and_then(NonZeroU32::new).map(Cursor::Page),
    }
}

fn live_areas_fixture() -> Vec<LiveArea> {
    vec![
        LiveArea {
            id: NonZeroU32::new(2).unwrap(),
            name: "网游".into(),
            children: vec![
                LiveSubarea {
                    id: NonZeroU32::new(86).unwrap(),
                    name: "英雄联盟".into(),
                },
                LiveSubarea {
                    id: NonZeroU32::new(92).unwrap(),
                    name: "无畏契约".into(),
                },
            ],
        },
        LiveArea {
            id: NonZeroU32::new(3).unwrap(),
            name: "手游".into(),
            children: vec![],
        },
    ]
}

fn index_fixture() -> app_core::pgc_browse::IndexFilters {
    use app_core::pgc_browse::{IndexField, IndexFilters, IndexGroup, IndexOption};
    let group = |name: &str, field, options: &[&str]| {
        IndexGroup::new(
            name.into(),
            field,
            options
                .iter()
                .map(|name| IndexOption {
                    name: name.to_string(),
                    keyword: name.to_string(),
                    sort: None,
                })
                .collect(),
        )
        .unwrap()
    };
    IndexFilters(vec![
        group(
            "排序",
            IndexField::Order,
            &["综合排序", "最多追番", "最多播放", "最近更新", "最高评分"],
        ),
        group(
            "风格",
            IndexField::Style,
            &[
                "全部风格",
                "原创",
                "漫画改",
                "小说改",
                "游戏改",
                "特摄",
                "布袋戏",
                "动态漫",
                "热血",
                "穿越",
            ],
        ),
        group(
            "年份",
            IndexField::Year,
            &[
                "全部年份",
                "2026",
                "2025",
                "2024",
                "2023",
                "2022",
                "2021",
                "2020",
                "2019",
                "2018",
                "90年代",
            ],
        ),
    ])
}

fn gallery(ids: std::ops::RangeInclusive<u64>) -> nsh_client::live::Page {
    nsh_client::live::Page {
        rooms: ids
            .map(|id| nsh_client::live::LiveRoomCard {
                room: NonZeroU64::new(id).unwrap(),
                title: format!("直播间 {id}"),
                streamer_id: None,
                streamer: Some(format!("关注主播 {id}")),
                area: Some("游戏".into()),
                cover: None,
                first_frame: None,
                live: id != 9,
                online: None,
            })
            .collect(),
        next: None,
    }
}

#[derive(Clone, Default)]
struct ReleaseGate(std::sync::Arc<std::sync::Mutex<(bool, Option<std::task::Waker>)>>);

impl ReleaseGate {
    fn release(&self) {
        let mut state = self.0.lock().unwrap_or_else(|e| e.into_inner());
        state.0 = true;
        if let Some(waker) = state.1.take() {
            waker.wake();
        }
    }
}

impl std::future::Future for ReleaseGate {
    type Output = ();

    fn poll(
        self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<()> {
        let mut state = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if state.0 {
            std::task::Poll::Ready(())
        } else {
            state.1 = Some(cx.waker().clone());
            std::task::Poll::Pending
        }
    }
}

#[component]
fn LiveHarness() -> impl IntoElement {
    crate::with_shell(|shell| {
        let stale_gate = stored(None::<ReleaseGate>);
        let stale_released = signal(false);
        let mut b = browser(shell);
        b.live_preview.resolve = |_, room, _, _| {
            let transport = nsh_client::live::Transport::Hls;
            Ok(Some(nsh_client::live::Source {
                urls: vec![format!("https://example.com/{room}.m3u8")],
                referer: String::new(),
                mime: transport.mime(),
                transport,
                quality: 80,
            }))
        };
        b.confirm.listen(b);
        let initial = if shell.family == UiFamily::Phone {
            b.live_following.apply(gallery(1..=9), true);
            Tab::Live.root()
        } else {
            Browse::Live(LiveSection::Following, "关注".into())
        };
        b.route.set(initial.clone());
        b.display(live_page(101..=112, None).into(), Load::Open);
        b.load.set(FeedLoad::Idle);
        crate::host::on_event(crate::host::KEY, move |event| {
            if b.detail.is_open_untracked() || b.sheet.get_untracked().is_some() {
                if event.as_str() == Some("back") && b.detail.is_open_untracked() {
                    b.detail.pop();
                }
                return;
            }
            if let Some(key) = event.as_str() {
                b.key(key);
            }
        });
        on_host_event("test.live", move |event| match event.as_str() {
            Some("dynamic_strip") => {
                use nsh_client::social::{Filter, FollowedAuthor, FollowingStrip};
                b.reset_grid();
                b.route.set(if shell.tv {
                    social::tv_start()
                } else {
                    social::start(true, Filter::All)
                });
                b.load.set(FeedLoad::Idle);
                b.following.apply(
                    b,
                    FollowingStrip {
                        authors: vec![FollowedAuthor {
                            id: NonZeroU64::MIN,
                            name: "开播作者".into(),
                            avatar: None,
                            has_update: true,
                            room: NonZeroU64::new(42),
                        }],
                        has_more: false,
                    },
                );
                b.focus.set(Focus::Author(0));
            }
            Some("recommendations") => {
                let page = catalog::Page {
                    items: (1..=3)
                        .flat_map(|id| tests::sample_page(id).items)
                        .collect(),
                    next: None,
                };
                let dismissed = page.items[2].target.key();
                b.navigate(Browse::Home(Home::Recommended), Some(page));
                b.dismiss_recommendation(dismissed, None);
            }
            Some("uncached") => {
                let mut page = live_page(101..=112, None);
                page.items[0].cover =
                    Some("https://i0.hdslb.com/bfs/archive/pager-grid.jpg".into());
                b.display(page.into(), Load::Open);
                let mut following = gallery(1..=9);
                following.rooms[0].cover =
                    Some("https://i0.hdslb.com/bfs/archive/pager-rail.jpg".into());
                b.live_following.apply(following, true);
            }
            Some("gallery_more") => b.live_following.apply(gallery(8..=12), false),
            Some("gallery_empty") => b.live_following.apply(gallery(9..=9), true),
            Some("next_room") => b.change_room(NonZeroU64::new(2).unwrap(), true),
            Some("append_page_2") => {
                b.display(live_page(113..=118, None).into(), Load::More);
                b.load.set(FeedLoad::Idle);
            }
            Some("empty") => {
                b.reset_grid();
                b.route.set(initial.clone());
                b.display(
                    catalog::Page {
                        items: vec![],
                        next: None,
                    }
                    .into(),
                    Load::Open,
                );
                b.load.set(FeedLoad::Idle);
            }
            Some("error_initial") => {
                b.reset_grid();
                b.route.set(initial.clone());
                b.load.set(FeedLoad::Failed {
                    mode: Load::Refresh,
                    message: "网络连接失败".into(),
                    needs_sign_in: false,
                });
            }
            Some("error_refresh") => {
                b.route.set(initial.clone());
                b.display(live_page(201..=204, None).into(), Load::Open);
                b.load.set(FeedLoad::Failed {
                    mode: Load::Refresh,
                    message: "网络连接失败".into(),
                    needs_sign_in: false,
                });
            }
            Some("error_more") => {
                b.load.set(FeedLoad::Failed {
                    mode: Load::More,
                    message: "加载下一页失败".into(),
                    needs_sign_in: false,
                });
            }
            Some("stale_switch") => {
                let gate = ReleaseGate::default();
                stale_gate.replace(Some(gate.clone()));
                stale_released.set(false);
                b.route.set(Browse::Live(
                    LiveSection::Area {
                        parent: NonZeroU32::MIN,
                        child: None,
                    },
                    "网游".into(),
                ));
                b.request.start(async move {
                    gate.await;
                    b.display(live_page(901..=903, None).into(), Load::Open);
                });
                b.go(Browse::Live(LiveSection::Hot, "热门".into()));
                b.request.cancel();
                b.display(live_page(301..=302, None).into(), Load::Open);
                b.load.set(FeedLoad::Idle);
            }
            Some("areas") => {
                let areas = live_areas_fixture();
                let first = areas[0].id;
                let name = areas[0].name.clone();
                b.sections.set_test_areas(areas);
                b.route.set(Browse::Live(
                    LiveSection::Area {
                        parent: first,
                        child: None,
                    },
                    name,
                ));
                b.display(live_page(401..=406, None).into(), Load::Open);
                b.load.set(FeedLoad::Idle);
            }
            Some("modular_setup") => {
                b.live_home.areas.set(Rc::new(live_areas_fixture()));
                let layout = nsh_client::live::discovery::Layout::default();
                let mut prefs = b.shell.preferences.get_untracked();
                prefs.live_home = layout.clone();
                b.shell.preferences.set(prefs);
                b.live_following.apply(gallery(1..=1), true);
                let mut snapshot = discovery::Snapshot::new(&layout, false);
                let make_rooms = |ids: std::ops::RangeInclusive<u64>| {
                    ids.map(|id| nsh_client::live::LiveRoomCard {
                        room: NonZeroU64::new(id).unwrap(),
                        title: format!("直播间 {id}"),
                        streamer_id: None,
                        streamer: Some(format!("主播 {id}")),
                        area: None,
                        cover: None,
                        first_frame: None,
                        live: true,
                        online: Some(id * 10),
                    })
                };
                snapshot.set(
                    nsh_client::live::discovery::Source::Popular,
                    make_rooms(501..=504),
                    &[],
                    false,
                );
                snapshot.set(
                    nsh_client::live::discovery::Source::Area(layout.pins[0]),
                    make_rooms(511..=514),
                    &[],
                    false,
                );
                snapshot.set(
                    nsh_client::live::discovery::Source::Area(layout.pins[1]),
                    make_rooms(521..=522),
                    &[],
                    false,
                );
                snapshot.set(
                    nsh_client::live::discovery::Source::Platform,
                    make_rooms(531..=536),
                    &[],
                    false,
                );
                b.rows.replace(Rows {
                    discovery: Some(snapshot),
                    ..Default::default()
                });
                b.route.set(Tab::Live.root());
                b.list.scroll_to_offset(px(0.), false);
                b.scrolled(0.);
                b.live_home.apply(b);
                b.load.set(FeedLoad::Idle);
            }
            Some("modular_reload") => {
                b.live_home.load(b, Load::Refresh, false);
            }
            _ => {}
        });
        on_host_event("test.live_release_stale", move |_| {
            if let Some(gate) = stale_gate.with(|g| g.clone()) {
                gate.release();
            }
            spawn(async move {
                stale_released.set(true);
            });
        });
        view()
            .size_full()
            .bg(tokens::BG)
            .child(dynamic(move || {
                stale_released
                    .get()
                    .then(|| view().size(px(1.)).test_id("stale-released"))
            }))
            .child(dynamic(move || {
                b.revision.get();
                let window = b.rows.with(|r| {
                    r.discovery
                        .as_ref()
                        .map(|s| format!("{}..{}", s.window().start, s.window().end))
                        .unwrap_or_default()
                });
                view()
                    .absolute()
                    .top(px(0.))
                    .left(px(0.))
                    .pointer_events(PointerEvents::None)
                    .test_id("live-demand")
                    .child(text(format!("window:{window}")))
            }))
            .child(match shell.family {
                UiFamily::Phone => b.phone_workspace(),
                UiFamily::LargeScreen => b.large_workspace(),
            })
            .child(dynamic(move || {
                b.sheet.get().map(|sheet| match sheet {
                    Sheet::Section(i) => b.sections.options(b, i).into_element(),
                    Sheet::Card(i) => actions::page(b, i).into_element(),
                    Sheet::Index(index::Page::Series(category)) => view()
                        .absolute()
                        .inset_0()
                        .bg(tokens::BG)
                        .child(index::form(b, signal(category), index_fixture()))
                        .into_element(),
                    Sheet::Index(index::Page::Live) => view()
                        .absolute()
                        .inset_0()
                        .bg(tokens::BG)
                        .child(areas::directory(
                            b,
                            signal(Some(Ok(Rc::new(live_areas_fixture())))),
                            || {},
                        ))
                        .into_element(),
                    _ => view().into_element(),
                })
            }))
            .child(dynamic(move || match b.detail.route.get() {
                detail::DetailRoute::Open {
                    target: Target::Live(room),
                    ..
                } => Some(
                    view()
                        .test_id("mock-live-room")
                        .absolute()
                        .inset_0()
                        .bg(tokens::BG)
                        .child(text(format!("live-room-{room}"))),
                ),
                _ => None,
            }))
    })
}

fn start_harness(
    tv: bool,
    width: f32,
    height: f32,
    sw: u16,
) -> Result<(mobile_client::IsolatedProcessGuard, Headless), String> {
    start_observed(tv, width, height, sw, |_, _| {})
}

fn start_observed(
    tv: bool,
    width: f32,
    height: f32,
    sw: u16,
    observe: impl FnMut(&str, &nsh_core::MountBatch) + Send + 'static,
) -> Result<(mobile_client::IsolatedProcessGuard, Headless), String> {
    let private = crate::fixture_root();
    let root = windowed_root::<LiveHarness>()
        .app_id("io.github.giligili.live.test")
        .capabilities_json(
            r#"{"host":["giligili.environment","giligili.getEnvironment","giligili.key","giligili.keyUp","giligili.codecs","test.live","test.live_release_stale"],"network":{"hosts":["i0.hdslb.com"]}}"#,
        );
    let mut cfg = EngineConfig::new(root);
    cfg.environment.os = Os::Android;
    cfg.viewport = Size {
        width: px(width),
        height: px(height),
    };
    cfg.support_dir = Some(private.runtime());
    cfg.data_dir = Some(private.state());
    let launch = json!({
        "tv": tv,
        "smallest_width_dp": sw,
        "secure_storage": true,
        "offline_replay": true,
        "files": private.files(),
        "cache": private.cache()
    });
    cfg.host
        .send("giligili.environment", launch)
        .map_err(|e| e.to_string())?;
    cfg.host
        .handle("giligili.codecs", |call| call.resolve(json!(["video/avc"])));
    let mut ui = Headless::start(cfg).map_err(|e| e.to_string())?;
    ui.observe(observe);
    ui.first_render()?;
    Ok((private, ui))
}

#[test]
fn dynamic_strip_opens_live_rooms_on_phone_tablet_and_tv() -> Result<(), String> {
    for (tv, width, height, sw) in [
        (false, 390., 844., 390),
        (false, 1180., 820., 820),
        (true, 960., 540., 540),
    ] {
        let (_private, mut ui) = start_harness(tv, width, height, sw)?;
        ui.send_host_event("test.live", json!("dynamic_strip"))?;
        ui.wait_for("id:following-1")?;
        assert!(ui.shows("直播中"));
        if tv {
            ui.send_host_event("giligili.key", json!("right"))?;
            ui.send_host_event("giligili.key", json!("ok"))?;
        } else {
            ui.press("id:following-1")?;
        }
        ui.wait_for("text:live-room-42")?;
        ui.send_host_event("giligili.key", json!("back"))?;
        ui.wait_for("id:following-1")?;
        if tv {
            assert!(ui.screen().accessibility_state("id:following-1")?.selected);
        }
    }
    Ok(())
}

#[test]
fn phone_live_preview_plays_only_while_held() -> Result<(), String> {
    use std::time::Duration;
    let (_private, mut ui) = start_harness(false, 390., 844., 412)?;
    let preview = "id:live-preview";
    let mut last = 0;
    for (card, room) in [("id:video-card-0", 101), ("id:live-following-1", 2)] {
        ui.wait_for(card)?;
        let cover = format!("id:live-cover-{room}");
        let opacity = |ui: &Headless| -> Result<f32, String> {
            Ok(ui
                .screen()
                .view_style(&cover)?
                .ok_or("missing cover")?
                .opacity)
        };
        let before = ui.screen().layout(card)?.ok_or("missing card")?.bounds;
        ui.drag_and_hold(
            card,
            point(px(0.), px(0.)),
            nsh_testing::DragOptions::default().hold(Duration::from_millis(420)),
        )?;
        ui.wait_until("live preview source", Duration::from_secs(5), |s| {
            s.native_component(preview)
                .ok()
                .flatten()
                .is_some_and(|v| v.props.get("source").is_some_and(Value::is_object))
        })?;
        let player = ui
            .screen()
            .native_component(preview)?
            .ok_or("missing preview")?;
        let source = &player.props["source"];
        let id = source["id"].as_i64().ok_or("missing session")?;
        assert!(id > last);
        assert_eq!(
            source["video"][0],
            format!("https://example.com/{room}.m3u8")
        );
        assert_eq!(source["live"], true);
        assert_eq!(source["playing"], true);
        assert_eq!(source["muted"], true);
        assert_eq!(source["systemMedia"], false);
        assert_eq!(player.props["volume"], 0.);
        assert_eq!(ui.screen().count(preview)?, 1);
        assert_eq!(opacity(&ui)?, 1.);
        ui.native_event(preview, "status", json!({"id":last, "firstFrame":true}))?;
        assert_eq!(opacity(&ui)?, 1.);
        ui.native_event(preview, "status", json!({"id":id, "firstFrame":true}))?;
        assert_eq!(opacity(&ui)?, 0.);
        assert_eq!(
            ui.screen().layout(card)?.ok_or("missing card")?.bounds,
            before
        );
        ui.drop_held()?;
        assert_eq!(ui.screen().count(preview)?, 0);
        assert_eq!(opacity(&ui)?, 1.);
        assert_eq!(ui.screen().count("id:mock-live-room")?, 0);
        last = id;
    }
    ui.press("id:video-card-0")?;
    ui.wait_for("text:live-room-101")
}

#[test]
fn phone_live_preview_cancels_on_scroll_or_background() -> Result<(), String> {
    use std::time::Duration;
    let (_private, mut ui) = start_harness(false, 390., 844., 412)?;
    let hold = nsh_testing::DragOptions::default().hold(Duration::from_millis(420));
    ui.wait_for("id:video-card-0")?;
    ui.drag_and_hold("id:video-card-0", point(px(0.), px(0.)), hold)?;
    ui.wait_for("id:live-preview")?;
    ui.set_environment("background", |e| e.lifecycle = Lifecycle::Background)?;
    assert_eq!(ui.screen().count("id:live-preview")?, 0);
    ui.set_environment("return", |e| e.lifecycle = Lifecycle::Active)?;
    ui.drop_held()?;
    ui.drag_and_hold("id:video-card-0", point(px(0.), px(-70.)), hold)?;
    assert_eq!(ui.screen().count("id:live-preview")?, 0);
    ui.drop_held()?;
    assert_eq!(ui.screen().count("id:mock-live-room")?, 0);
    Ok(())
}

#[test]
fn following_live_rows_paginate_deduplicate_and_stop_at_tail() {
    let mut rows = Rows::default();
    rows.append(live_page(101..=109, Some(2)));
    assert_eq!(rows.items.len(), 9);
    assert_eq!(
        rows.tail.cursor(),
        Some(&Cursor::Page(NonZeroU32::new(2).unwrap()))
    );
    rows.append(live_page(108..=114, None));
    assert_eq!(rows.items.len(), 14);
    assert!(!rows.tail.has_more());
    assert_eq!(rows.items[0].target.key(), "live/101");
    assert_eq!(rows.items[13].target.key(), "live/114");
}

#[test]
fn phone_live_grid_covers_pagination_rotation_room_return_errors_and_cancellation()
-> Result<(), String> {
    let (_private, mut ui) = start_harness(false, 390., 844., 412)?;
    ui.wait_for("id:live-following-0")?;
    assert!(
        ui.screen()
            .accessibility_state("id:home-tab-live")?
            .selected
    );
    ui.wait_for("id:video-card-0")?;
    assert!(ui.shows("关注直播间 101") && ui.shows("关注主播 1"));

    ui.send_host_event("test.live", json!("append_page_2"))?;
    ui.scroll("id:videos", px(1600.))?;
    ui.wait_for("text:关注直播间 118")?;

    ui.scroll("id:videos", px(-1600.))?;
    ui.wait_for("id:video-card-3")?;
    ui.press("id:video-card-3")?;
    ui.wait_for("text:live-room-104")?;
    ui.send_host_event("giligili.key", json!("back"))?;
    assert!(ui.screen().id("id:mock-live-room").is_err());
    ui.wait_for("id:video-card-3")?;

    let portrait_x = ui
        .screen()
        .layout("id:video-card-2")?
        .ok_or("portrait card 2")?
        .bounds
        .origin
        .x
        .0;
    ui.set_viewport(Size {
        width: px(844.),
        height: px(390.),
    })?;
    ui.wait_for("id:side-rail")?;
    assert!(
        ui.screen()
            .accessibility_state("id:home-tab-live")?
            .selected
    );
    assert!(ui.shows("关注直播间 101"));
    let landscape_x = ui
        .screen()
        .layout("id:video-card-2")?
        .ok_or("landscape card 2")?
        .bounds
        .origin
        .x
        .0;
    assert!(landscape_x > portrait_x);

    ui.send_host_event("test.live", json!("empty"))?;
    ui.wait_for("id:grid-empty")?;
    assert!(ui.shows("暂无热门直播"));
    assert!(
        ui.shows("关注主播 1"),
        "{:?} {:?} {:?}",
        ui.screen().texts(),
        ui.screen().layout("id:live-following-list"),
        ui.screen().layout("id:live-following-0")
    );

    ui.send_host_event("test.live", json!("error_initial"))?;
    ui.wait_for("id:grid-empty")?;
    assert!(ui.shows("网络连接失败") && ui.shows("重试"));

    ui.send_host_event("test.live", json!("error_refresh"))?;
    ui.wait_for("id:refresh-failed")?;
    assert!(ui.shows("更新失败，已保留原内容"));
    assert!(ui.shows("关注直播间 201"));

    ui.send_host_event("test.live", json!("error_more"))?;
    ui.scroll("id:videos", px(600.))?;
    ui.wait_for("text:加载下一页失败 · 重试")?;

    ui.send_host_event("test.live", json!("stale_switch"))?;
    ui.wait_for("text:关注直播间 301")?;
    ui.send_host_event("test.live_release_stale", json!(null))?;
    ui.wait_for("id:stale-released")?;
    assert!(ui.shows("关注直播间 301"));
    assert!(!ui.shows("关注直播间 901"));
    assert!(
        ui.screen()
            .accessibility_state("id:home-tab-live")?
            .selected
    );
    Ok(())
}

#[test]
fn tv_following_live_restores_focus_by_content_and_navigates_areas() -> Result<(), String> {
    let (_private, mut ui) = start_harness(true, 960., 540., 540)?;
    ui.wait_for("id:video-card-0")?;
    assert!(ui.screen().id("id:channel-option-2").is_err());
    ui.send_host_event("giligili.key", json!("right"))?;
    assert!(ui.screen().accessibility_state("id:video-card-1")?.selected);
    ui.send_host_event("giligili.key", json!("ok"))?;
    ui.send_host_event("giligili.keyUp", json!("ok"))?;
    ui.wait_for("text:live-room-102")?;
    ui.send_host_event("giligili.key", json!("back"))?;
    assert!(ui.screen().id("id:mock-live-room").is_err());
    assert!(ui.screen().accessibility_state("id:video-card-1")?.selected);

    ui.send_host_event("test.live", json!("areas"))?;
    ui.wait_for("id:live-area-0")?;
    ui.wait_for("id:live-subarea")?;
    ui.send_host_event("giligili.key", json!("up"))?;
    assert!(ui.screen().accessibility_state("id:live-area-0")?.selected);
    ui.send_host_event("giligili.key", json!("right"))?;
    ui.send_host_event("giligili.key", json!("right"))?;
    assert!(ui.screen().accessibility_state("id:live-subarea")?.selected);
    ui.send_host_event("giligili.key", json!("ok"))?;
    ui.wait_for("id:section-options")?;
    assert!(ui.shows("英雄联盟") && ui.shows("无畏契约"));
    ui.send_host_event("giligili.key", json!("back"))?;
    assert!(ui.screen().id("id:section-options").is_err());
    assert!(ui.screen().accessibility_state("id:live-subarea")?.selected);

    ui.send_host_event("test.live", json!("empty"))?;
    ui.wait_for("id:grid-empty")?;
    assert!(ui.shows("关注的主播暂未开播") && ui.shows("重新加载"));
    Ok(())
}

#[test]
fn phone_live_swipes_between_following_and_history_without_stacking_pages() -> Result<(), String> {
    let (_private, mut ui) = start_harness(false, 390., 844., 412)?;
    ui.wait_for("id:live-following-all")?;
    ui.press("id:live-following-all")?;
    ui.wait_for("id:chart-title")?;
    assert!(ui.screen().selected("label:关注直播")?);
    for (dx, tab) in [(-120., "观看历史"), (-120., "观看历史"), (120., "关注直播")] {
        ui.drag(
            "id:videos",
            point(px(dx), px(3.)),
            nsh_testing::DragOptions::default(),
        )?;
        assert!(ui.screen().selected(&format!("label:{tab}"))?, "{tab}");
    }
    ui.press("id:chart-back")?;
    ui.wait_for("id:live-following-all")?;
    Ok(())
}

#[test]
fn phone_live_gallery_scrolls_independently_and_opens_followed_rooms() -> Result<(), String> {
    let (_private, mut ui) = start_harness(false, 390., 844., 412)?;
    ui.wait_for("id:live-following-1")?;
    let card = ui.screen().layout("id:video-card-0")?.unwrap().bounds;
    let gallery = ui.screen().layout("id:live-following")?.unwrap().bounds;
    let history = ui.screen().layout("id:live-history")?.unwrap().bounds;
    let directory = ui
        .screen()
        .layout("id:live-directory-open")?
        .unwrap()
        .bounds;
    assert!(directory.origin.x < history.origin.x);
    assert!(history.origin.y + history.size.height <= gallery.origin.y);
    assert!(gallery.origin.y.0 + gallery.size.height.0 <= card.origin.y.0);
    ui.press("id:live-following-1")?;
    ui.wait_for("text:live-room-2")?;
    ui.send_host_event("test.live", json!("next_room"))?;
    ui.wait_for("text:live-room-3")?;
    ui.send_host_event("giligili.key", json!("back"))?;
    let before = ui
        .screen()
        .layout("id:live-following-1")?
        .unwrap()
        .bounds
        .origin
        .x;
    ui.drag(
        "id:live-following-1",
        point(px(-130.), px(4.)),
        nsh_testing::DragOptions::default(),
    )?;
    assert!(
        ui.screen()
            .accessibility_state("id:home-tab-live")?
            .selected
    );
    assert!(
        ui.screen()
            .layout("id:live-following-1")?
            .unwrap()
            .bounds
            .origin
            .x
            < before
    );
    ui.send_host_event("test.live", json!("gallery_more"))?;
    ui.scroll("id:live-following-list", px(1400.))?;
    ui.wait_for("text:关注主播 12")?;
    assert!(!ui.shows("关注主播 9"));
    assert!(ui.shows("关注直播间 101"));
    ui.press("id:live-following-all")?;
    ui.wait_for("id:chart-title")?;
    assert!(ui.shows("关注直播"));
    assert!(ui.screen().id("id:home-tab-live").is_err());
    ui.press("id:chart-back")?;
    ui.wait_for("id:live-following-1")?;
    ui.send_host_event("test.live", json!("gallery_empty"))?;
    ui.wait_for("id:video-card-0")?;
    assert!(ui.screen().id("id:live-following").is_err());
    assert!(!ui.shows("关注的主播暂未开播"));
    assert_eq!(
        ui.screen().layout("id:live-history")?.unwrap().bounds,
        history
    );
    assert!(
        ui.screen()
            .layout("id:video-card-0")?
            .unwrap()
            .bounds
            .origin
            .y
            < card.origin.y
    );
    ui.press("id:live-history")?;
    ui.wait_for("id:chart-title")?;
    assert!(ui.screen().selected("label:观看历史")?);
    Ok(())
}

#[test]
fn phone_live_directory_search_and_browse_reach_the_same_area() -> Result<(), String> {
    let (_private, mut ui) = start_harness(false, 320., 660., 412)?;
    ui.wait_for("id:home-tab-live")?;
    ui.long_press("id:home-tab-live")?;
    ui.wait_for("id:area-query")?;
    assert!(ui.shows("网游") && ui.shows("手游"));
    ui.type_text("id:area-query", "不存在")?;
    ui.wait_for("text:未找到匹配的分区")?;
    ui.press("id:area-clear")?;
    ui.type_text("id:area-query", "英雄")?;
    ui.wait_for("id:area-result-0-1")?;
    assert!(ui.shows("英雄联盟"));
    ui.press("id:area-result-0-1")?;
    ui.long_press("id:home-tab-live")?;
    assert!(ui.screen().accessibility_state("id:live-area-0")?.selected);
    ui.press("id:live-area-0")?;
    ui.wait_for("id:live-subarea-1")?;
    assert!(ui.shows("全部网游") && ui.shows("无畏契约"));
    assert!(
        ui.screen()
            .accessibility_state("id:live-subarea-1")?
            .selected
    );
    ui.press("id:live-subarea-0")?;
    ui.long_press("id:home-tab-live")?;
    ui.press("id:live-area-0")?;
    assert!(
        ui.screen()
            .accessibility_state("id:live-subarea-0")?
            .selected
    );
    ui.back()?;
    ui.press("id:live-area-1")?;
    ui.long_press("id:home-tab-live")?;
    assert!(ui.screen().accessibility_state("id:live-area-1")?.selected);
    ui.press("id:areas-hot")?;
    ui.wait_for("id:video-card-0")?;
    Ok(())
}

#[test]
fn phone_index_keeps_choices_visible_when_collapsed_and_resets_only_filters() -> Result<(), String>
{
    let (_private, mut ui) = start_harness(false, 320., 660., 320)?;
    ui.wait_for("id:home-tab-5")?;
    ui.long_press("id:home-tab-5")?;
    ui.wait_for("id:index-apply")?;
    let y0 = ui
        .screen()
        .layout("id:index-option-0-0")?
        .unwrap()
        .bounds
        .origin
        .y
        .0;
    let y1 = ui
        .screen()
        .layout("id:index-option-0-1")?
        .unwrap()
        .bounds
        .origin
        .y
        .0;
    let y2 = ui
        .screen()
        .layout("id:index-option-0-2")?
        .unwrap()
        .bounds
        .origin
        .y
        .0;
    let y3 = ui
        .screen()
        .layout("id:index-option-0-3")?
        .unwrap()
        .bounds
        .origin
        .y
        .0;
    assert!((y0 - y1).abs() < 1. && (y0 - y2).abs() < 1. && y3 > y0 + 20.);
    assert!(ui.screen().id("id:index-option-1-9").is_err());
    ui.press("id:index-option-0-1")?;
    ui.press("id:index-option-1-1")?;
    ui.press("id:index-expand-1")?;
    ui.press("id:index-option-1-9")?;
    ui.press("id:index-expand-1")?;
    assert!(
        ui.screen()
            .accessibility_state("id:index-option-1-1")?
            .selected
    );
    assert!(
        ui.screen()
            .accessibility_state("id:index-option-1-9")?
            .selected
    );
    ui.set_viewport(Size {
        width: px(740.),
        height: px(320.),
    })?;
    assert!(!ui.screen().layout("id:index-apply")?.unwrap().clipped);
    ui.press("id:index-reset")?;
    assert!(
        ui.screen()
            .accessibility_state("id:index-option-0-1")?
            .selected
    );
    assert!(
        ui.screen()
            .accessibility_state("id:index-option-1-0")?
            .selected
    );
    ui.press("id:index-apply")?;
    ui.wait_for("id:chart-title")?;
    assert!(ui.shows("番剧索引"));
    assert!(ui.screen().id("id:channel-bar").is_err());
    assert!(ui.screen().id("id:home-tab-5").is_err());
    ui.press("id:chart-back")?;
    ui.wait_for("id:home-tab-live")?;
    Ok(())
}

#[test]
fn phone_index_combines_options_and_restores_year_endpoints_on_reopen() -> Result<(), String> {
    let (_private, mut ui) = start_harness(false, 390., 870., 390)?;
    ui.wait_for("id:home-tab-5")?;
    ui.long_press("id:home-tab-5")?;
    ui.wait_for("id:index-apply")?;
    assert!(ui.screen().id("id:index-reset").is_err());
    ui.press("id:index-option-1-2")?;
    ui.press("id:index-option-1-3")?;
    ui.press("id:index-option-1-3")?;
    assert!(
        !ui.screen()
            .accessibility_state("id:index-option-1-3")?
            .selected
    );
    ui.press("id:index-option-1-4")?;
    ui.press("id:index-year-range")?;
    ui.press("id:index-option-2-6")?;
    ui.press("id:index-option-2-3")?;
    ui.wait_for("text:2021–2024")?;
    ui.press("id:index-apply")?;
    ui.wait_for("id:index-filter")?;
    assert!(ui.screen().id("id:channel-bar").is_err());
    assert!(!ui.shows("漫画改、游戏改 · 2021–2024"));
    ui.press("id:index-filter")?;
    ui.wait_for("text:2021–2024")?;
    for choice in ["1-2", "1-4", "2-3", "2-4", "2-5", "2-6"] {
        assert!(
            ui.screen()
                .accessibility_state(&format!("id:index-option-{choice}"))?
                .selected
        );
    }
    ui.press("id:index-option-1-0")?;
    ui.press("id:index-option-2-2")?;
    assert!(
        !ui.screen()
            .accessibility_state("id:index-option-2-6")?
            .selected
    );
    assert!(
        ui.screen()
            .accessibility_state("id:index-option-1-0")?
            .selected
    );

    ui.back()?;
    ui.wait_for("id:chart-back")?;
    ui.press("id:chart-back")?;
    ui.set_viewport(Size {
        width: px(320.),
        height: px(660.),
    })?;
    ui.wait_for("id:home-tab-6")?;
    ui.long_press("id:home-tab-6")?;
    ui.wait_for("id:index-apply")?;
    ui.press("text:电影")?;
    ui.press("id:index-option-1-2")?;
    ui.press("id:index-apply")?;
    ui.wait_for("id:index-filter")?;
    assert!(ui.shows("影视索引 · 电影"));
    assert!(ui.screen().id("id:channel-bar").is_err());
    assert!(ui.screen().id("id:channel-option-1").is_err());
    assert!(!ui.shows("漫画改"));
    ui.press("id:index-filter")?;
    ui.wait_for("id:index-option-1-2")?;
    assert!(
        ui.screen()
            .accessibility_state("id:index-option-1-2")?
            .selected
    );
    Ok(())
}

#[test]
fn phone_home_keeps_recommendation_actions_through_the_drag() -> Result<(), String> {
    let (_root, mut ui) = start_harness(false, 390., 844., 412)?;
    ui.send_host_event("test.live", json!("recommendations"))?;
    let buttons = [
        "id:watch-later-toggle-0",
        "id:watch-later-toggle-1",
        "id:feed-undo-2",
    ];
    ui.wait_for(buttons[1])?;
    ui.press("id:home-tab-live")?;
    ui.wait_for("text:关注直播间 101")?;
    assert_eq!(ui.screen().count(buttons[0])?, 0);
    ui.drag_and_hold(
        "id:videos",
        point(px(-280.), px(1.)),
        nsh_testing::DragOptions::default(),
    )?;
    ui.wait_for("id:home-preview")?;
    assert_eq!(ui.screen().count("id:watch-later-toggle-2")?, 0);
    let bounds =
        |ui: &Headless| buttons.map(|id| ui.screen().layout(id).unwrap().expect(id).bounds);
    let preview = bounds(&ui);
    ui.drop_held()?;
    assert!(ui.screen().accessibility_state("id:home-tab-0")?.selected);
    assert_eq!(preview, bounds(&ui));
    Ok(())
}

#[test]
fn phone_home_keeps_pending_covers_visible_when_the_drag_settles() -> Result<(), String> {
    use std::sync::{Arc, Mutex};
    let (_root, mut ui) = start_harness(false, 390., 844., 412)?;
    ui.wait_for("id:video-card-0")?;
    ui.send_host_event("test.live", json!("uncached"))?;
    for reduced in [false, true] {
        ui.set_environment("motion", |env| env.reduce_motion = reduced)?;
        ui.press("id:home-tab-0")?;
        let images = Arc::new(Mutex::new(Vec::new()));
        let drops = Arc::new(Mutex::new(std::collections::HashMap::new()));
        let removed = drops.clone();
        let log = images.clone();
        let mut batch_index = 0;
        ui.observe(move |_, batch| {
            batch_index += 1;
            for item in &batch.items {
                match item {
                    nsh_core::MountItem::Delete { id } => {
                        removed.lock().unwrap().insert(*id, batch_index);
                    }
                    nsh_core::MountItem::Image {
                        id,
                        source: Some(src),
                        options,
                        ..
                    } if src.uri.contains("pager-") => {
                        log.lock().unwrap().push((
                            src.uri.to_string(),
                            *id,
                            options.fade_ms,
                            batch_index,
                        ));
                    }
                    _ => {}
                }
            }
        });
        ui.drag_and_hold(
            "id:videos",
            point(px(130.), px(1.)),
            nsh_testing::DragOptions::default(),
        )?;
        ui.wait_for("id:home-preview")?;
        let controls = |ui: &Headless| {
            ["id:card-more-0", "id:live-history", "id:live-following-all"]
                .map(|id| ui.screen().layout(id).unwrap().expect(id).bounds)
        };
        let preview_controls = controls(&ui);
        let preview = images.lock().unwrap().clone();
        ui.drop_held()?;
        assert!(
            ui.screen()
                .accessibility_state("id:home-tab-live")?
                .selected
        );
        assert_eq!(ui.screen().count("id:home-preview")?, 0);
        assert_eq!(preview_controls, controls(&ui));
        let log = images.lock().unwrap();
        for name in ["pager-grid", "pager-rail"] {
            let before = preview
                .iter()
                .find(|(src, ..)| src.contains(name))
                .ok_or("preview image")?;
            let after = log
                .iter()
                .rev()
                .find(|(src, ..)| src.contains(name))
                .ok_or("active image")?;
            assert_eq!(before.0, after.0);
            if before.1 != after.1 {
                assert!(drops.lock().unwrap()[&before.1] > after.3);
            }
            assert_eq!(before.2, after.2);
            assert_eq!(before.2.is_some_and(|ms| ms > 0.), !reduced);
        }
    }
    ui.fail_images("*pager-*")?;
    assert!(ui.shows("查看详情") && ui.shows("关注直播间 101"));
    Ok(())
}

#[test]
fn phone_home_drag_shows_only_the_neighbor_until_release() -> Result<(), String> {
    use nsh_testing::DragOptions;
    let preview = "id:home-preview";
    let graph = std::sync::Arc::new(std::sync::Mutex::new(
        nsh_core::animation::Animator::default(),
    ));
    let observer = graph.clone();
    let (_root, mut ui) = start_observed(false, 390., 844., 412, move |_, batch| {
        if let Ok(mut animator) = observer.lock() {
            for item in &batch.items {
                animator.apply(item);
            }
        }
    })?;
    ui.wait_for("text:关注直播间 101")?;
    ui.press("id:home-tab-0")?;
    let drag = |ui: &mut nsh_testing::Headless, x| {
        ui.drag_and_hold("id:videos", point(px(x), px(2.)), DragOptions::default())
    };
    assert_eq!(ui.screen().count(preview)?, 0);
    drag(&mut ui, -26.)?;
    assert_eq!(ui.screen().count(preview)?, 1);
    assert!(ui.screen().id("id:popular-entry-1").is_ok());
    let adjacent = ui.screen().id(preview)?;
    let active = ui.screen().id("id:home-page")?;
    let pager = ui
        .screen()
        .layout_nodes()
        .into_iter()
        .find(|n| n.id == adjacent)
        .ok_or("missing preview")?
        .parent;
    let tab_live = ui.screen().id("id:home-tab-live")?;
    let nodes = ui.screen().layout_nodes();
    let tab_bar = nodes
        .iter()
        .find(|n| n.id == tab_live)
        .ok_or("missing tab")?
        .parent;
    let slot_width = nodes
        .iter()
        .find(|n| n.id == tab_bar)
        .ok_or("tab bar bounds")?
        .bounds
        .size
        .width
        .0
        / 5.;
    let indicator_wrap = nodes
        .iter()
        .find(|n| n.parent == tab_bar && n.id != tab_live)
        .ok_or("missing indicator wrapper")?
        .id;
    let indicator = nodes
        .iter()
        .find(|n| n.parent == indicator_wrap)
        .ok_or("missing indicator")?
        .id;
    let mut animator = graph.lock().map_err(|_| "animation graph")?.clone();
    animator.pan_began(pager);
    for dx in [-65., -185., -310.] {
        animator.pan_moved(pager, point(px(dx), px(0.)));
        let mut positions = [None; 3];
        animator.write(
            |id| [active, adjacent, indicator].iter().position(|&v| v == id),
            |i, values, _| positions[i] = values.transform[0],
        );
        assert_eq!(positions[0], Some(dx));
        assert_eq!(positions[1], Some(390. + dx));
        let expected_indicator = slot_width * (1. + (-dx / 390.));
        let actual_indicator = positions[2].ok_or("missing indicator transform")?;
        assert!(
            (actual_indicator - expected_indicator).abs() < 0.05,
            "indicator {actual_indicator} != expected {expected_indicator} at dx={dx}"
        );
    }
    assert!(ui.screen().accessibility_state("id:home-tab-0")?.selected);
    ui.drop_held()?;
    assert!(ui.screen().accessibility_state("id:home-tab-1")?.selected);
    assert_eq!(ui.screen().count(preview)?, 0);

    for (from, to, dx) in [
        ("1", "5", -170.),
        ("5", "6", -170.),
        ("6", "5", 170.),
        ("5", "1", 170.),
        ("1", "0", 24.),
        ("0", "live", 170.),
    ] {
        drag(&mut ui, dx)?;
        assert!(
            ui.screen()
                .accessibility_state(&format!("id:home-tab-{from}"))?
                .selected
        );
        assert_eq!(ui.screen().count(preview)?, 1);
        if to == "live" {
            assert!(ui.shows("关注直播间 101"));
        }
        ui.drop_held()?;
        assert!(
            ui.screen()
                .accessibility_state(&format!("id:home-tab-{to}"))?
                .selected
        );
        assert_eq!(ui.screen().count(preview)?, 0);
    }
    drag(&mut ui, 160.)?;
    assert_eq!(ui.screen().count(preview)?, 0);
    ui.drop_held()?;
    assert!(
        ui.screen()
            .accessibility_state("id:home-tab-live")?
            .selected
    );
    drag(&mut ui, -170.)?;
    ui.set_viewport(Size {
        width: px(844.),
        height: px(390.),
    })?;
    ui.drop_held()?;
    assert_eq!(ui.screen().count(preview)?, 0);
    assert!(
        ui.screen()
            .accessibility_state("id:home-tab-live")?
            .selected
    );
    ui.drag(
        "id:videos",
        point(px(-3.), px(-95.)),
        DragOptions::default(),
    )?;
    assert_eq!(ui.screen().count(preview)?, 0);
    assert!(
        ui.screen()
            .accessibility_state("id:home-tab-live")?
            .selected
    );
    drag(&mut ui, -36.)?;
    ui.drop_held()?;
    assert!(ui.screen().accessibility_state("id:home-tab-0")?.selected);
    assert_eq!(ui.screen().count(preview)?, 0);
    Ok(())
}

#[test]
fn phone_home_tab_tap_moves_indicator_in_sync_with_page() -> Result<(), String> {
    use std::sync::{Arc, Mutex};
    let graph = Arc::new(Mutex::new(nsh_core::animation::Animator::default()));
    let capture = Arc::new(Mutex::new(None::<nsh_core::animation::Animator>));
    let capture_on_preview = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let observer = graph.clone();
    let mid_flight = capture.clone();
    let armed = capture_on_preview.clone();
    let (_root, mut ui) = start_observed(false, 390., 844., 412, move |_, batch| {
        if let Ok(mut animator) = observer.lock() {
            for item in &batch.items {
                animator.apply(item);
            }
            if animator.animating()
                && armed.swap(false, std::sync::atomic::Ordering::SeqCst)
                && let Ok(mut slot) = mid_flight.lock()
            {
                *slot = Some(animator.clone());
            }
        }
    })?;
    ui.wait_for("text:关注直播间 101")?;
    ui.press("id:home-tab-1")?;
    ui.wait_for("id:popular-entry-0")?;
    let active = ui.screen().id("id:home-page")?;
    let tab_live = ui.screen().id("id:home-tab-live")?;
    let nodes = ui.screen().layout_nodes();
    let tab_bar = nodes
        .iter()
        .find(|n| n.id == tab_live)
        .ok_or("missing tab")?
        .parent;
    let slot_width = nodes
        .iter()
        .find(|n| n.id == tab_bar)
        .ok_or("tab bar bounds")?
        .bounds
        .size
        .width
        .0
        / 5.;
    let indicator_wrap = nodes
        .iter()
        .find(|n| n.parent == tab_bar && n.id != tab_live)
        .ok_or("missing indicator wrapper")?
        .id;
    let indicator = nodes
        .iter()
        .find(|n| n.parent == indicator_wrap)
        .ok_or("missing indicator")?
        .id;

    capture_on_preview.store(true, std::sync::atomic::Ordering::SeqCst);
    ui.press("id:home-tab-live")?;
    assert!(
        ui.screen()
            .accessibility_state("id:home-tab-live")?
            .selected
    );

    let mut inflight = capture
        .lock()
        .map_err(|_| "capture lock")?
        .take()
        .ok_or("did not capture tap transition")?;
    assert!(inflight.animating());
    inflight.tick(0.0);
    inflight.tick(0.05);
    let mut mid = [None; 2];
    inflight.write(
        |id| [active, indicator].iter().position(|&v| v == id),
        |i, values, _| mid[i] = values.transform[0],
    );
    let page_x = mid[0].ok_or("missing mid page transform")?;
    let indicator_x = mid[1].ok_or("missing mid indicator transform")?;
    let progress = (page_x / 390.).clamp(0., 1.);
    assert!(
        progress > 0.5 && progress < 1.,
        "expected fast mid-flight progress, got {progress}"
    );
    let expected = slot_width * (2. - 2. * progress);
    assert!(
        (indicator_x - expected).abs() < 0.05,
        "mid-flight indicator {indicator_x} != expected {expected}"
    );

    inflight.tick(0.14);
    assert!(!inflight.animating());
    let mut end = [None; 2];
    inflight.write(
        |id| [active, indicator].iter().position(|&v| v == id),
        |i, values, _| end[i] = values.transform[0],
    );
    assert!((end[0].ok_or("end page")? - 390.).abs() < 0.05);
    assert!(end[1].ok_or("end indicator")?.abs() < 0.05);

    let mut settled = graph.lock().map_err(|_| "graph lock")?.clone();
    for t in [0.0, 0.05, 0.2] {
        settled.tick(t);
        let mut final_indicator = None;
        settled.write(
            |id| (id == indicator).then_some(0),
            |_, values, _| final_indicator = values.transform[0],
        );
        let pos = final_indicator.ok_or("final indicator")?;
        assert!(
            pos.abs() < 0.05,
            "indicator should already be settled at t={t}, got {pos}"
        );
    }
    Ok(())
}

#[test]
fn phone_live_layout_only_opens_from_directory_and_edits_are_staged() -> Result<(), String> {
    let (_private, mut ui) = start_harness(false, 390., 844., 412)?;
    ui.wait_for("id:live-directory-open")?;
    assert!(!ui.shows("首页布局"));
    ui.press("id:live-directory-open")?;
    ui.wait_for("id:live-layout")?;
    ui.press("id:live-layout")?;
    ui.wait_for("id:live-layout-editor")?;
    ui.drag(
        "id:live-drag-1",
        point(px(0.), px(-56.)),
        nsh_testing::DragOptions::default(),
    )?;
    assert!(
        ui.screen()
            .match_texts("id:live-layout-row-0")?
            .iter()
            .any(|s| s.contains("英雄联盟"))
    );
    ui.press("id:live-edit-pins")?;
    ui.wait_for("id:live-pins-editor")?;
    ui.type_text("id:live-pins-query", "无畏")?;
    ui.press("id:live-add-2-92")?;
    ui.press("id:live-edit-done")?;
    ui.wait_for("id:live-layout-editor")?;
    assert!(ui.shows("无畏契约"));
    ui.press("id:live-layout-row-0")?;
    ui.wait_for("text:仅快捷入口")?;
    ui.back()?;
    ui.wait_for("id:live-layout-editor")?;
    ui.press("id:index-back")?;
    ui.wait_for("id:live-directory")?;
    ui.press("id:live-layout")?;
    ui.wait_for("id:live-layout-editor")?;
    assert!(!ui.shows("无畏契约"));
    Ok(())
}

#[test]
fn phone_live_more_hides_room_without_claiming_preview_gesture() -> Result<(), String> {
    let (_private, mut ui) = start_harness(false, 390., 844., 412)?;
    ui.wait_for("id:card-more-0")?;
    ui.press("id:card-more-0")?;
    ui.wait_for("text:本次浏览隐藏此房间")?;
    ui.press("text:本次浏览隐藏此房间")?;
    ui.wait_for("text:关注直播间 102")?;
    assert!(!ui.shows("关注直播间 101"));
    Ok(())
}

#[test]
fn phone_live_reload_at_top_demands_all_visible_blocks_without_scrolling() -> Result<(), String> {
    let (_private, mut ui) = start_harness(false, 390., 844., 412)?;
    ui.send_host_event("test.live", json!("modular_setup"))?;
    ui.wait_for("text:直播间 511")?;
    ui.send_host_event("test.live", json!("modular_reload"))?;
    ui.wait_for("id:live-demand")?;
    let window = ui
        .screen()
        .match_texts("id:live-demand")?
        .into_iter()
        .next()
        .unwrap_or_default();
    assert!(
        matches!(window.as_str(), "window:0..2" | "window:0..3"),
        "expected visible bottom block in window after same-list reload, got: {window}"
    );
    ui.send_host_event("test.live", json!("gallery_empty"))?;
    ui.wait_until(
        "window expands when following header disappears",
        std::time::Duration::from_secs(2),
        |s| {
            s.match_texts("id:live-demand")
                .ok()
                .and_then(|v| v.into_iter().next())
                .is_some_and(|w| matches!(w.as_str(), "window:0..3" | "window:0..4"))
        },
    )?;
    Ok(())
}
