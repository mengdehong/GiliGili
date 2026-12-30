use super::*;
use crate::features::{
    comments::phone::tests::{item, video},
    rich::Links,
};
use app_core::comments::Replies;
use nsh_core::platform::Os;
use nsh_engine::EngineConfig;
use nsh_testing::{Headless, windowed_root};
use serde_json::json;
use std::time::Duration;

#[component]
fn Conversation() -> impl IntoElement {
    with_shell(|shell| {
        let topic = Topic::phone_video(&video()).unwrap();
        let discussion = Discussion::new(shell, Some(topic), Links::new(shell, true, || {}));
        let mut upload = video();
        upload.parts = (1..=2)
            .map(|n| app_core::VideoPart {
                number: NonZeroU32::new(n).unwrap(),
                cid: NonZeroU64::MIN,
                title: String::new(),
                duration: None,
            })
            .collect();
        let discussion =
            discussion.with_sharing(&upload, signal(NonZeroU32::new(2).unwrap()), |_| {});
        let root = item();
        let list = element_ref();
        let mut other = item();
        other.id = NonZeroU64::new(40).unwrap();
        other.message = "下一条主评论".into();
        discussion
            .rows
            .set(vec![Arc::new(root.clone()), Arc::new(other)]);
        let panel = Panel::new(
            discussion,
            topic,
            list,
            Arc::new(root.clone()),
            None,
            (!shell.tv).then(|| Rc::new(|| {}) as _),
        );
        let items = [
            (2, 1, "甲", "第一条"),
            (3, 1, "乙", "其他讨论"),
            (4, 2, "丙", "第二层"),
            (5, 4, "丁", "第三层"),
        ]
        .map(|(id, parent, name, message)| {
            let mut row = item();
            row.id = NonZeroU64::new(id).unwrap();
            row.author.id = Some(row.id);
            row.author.name = name.into();
            row.root = Some(root.id);
            row.parent = NonZeroU64::new(parent);
            row.message = message.into();
            row.likes = id;
            row
        })
        .to_vec();
        let load = move |location, empty| {
            let replies = Replies {
                root: root.clone(),
                items: if empty { Vec::new() } else { items.clone() },
                next: None,
            };
            panel.phase.set(PanelPhase::Idle);
            assert!(
                panel
                    .receive(
                        Request::Reset,
                        Batch {
                            pages: vec![(NonZeroU32::MIN, replies)],
                            location,
                            paused: None,
                        }
                    )
                    .is_ok()
            );
        };
        load(Location::Ordinary, false);
        on_host_event("giligili.testDepth", move |value| {
            let depth = value["depth"].as_u64().unwrap() as u16;
            shell.preferences.update(|p| p.comments.fold_depth = depth);
            let location = value["target"]
                .as_u64()
                .and_then(NonZeroU64::new)
                .map_or(Location::Ordinary, Location::Found);
            load(location, value["empty"] == true);
        });
        on_host_event("giligili.testFailure", move |_| {
            panel.request.cancel();
            panel.next.set(NonZeroU32::new(2));
            panel.failed(Request::Reset, RequestError::Unavailable("不可用".into()));
        });
        effect(move || {
            if panel.is_refreshing() {
                panel.request.cancel();
            }
        });
        on_host_event("giligili.testRefreshSuccess", move |_| {
            panel.request.cancel();
            let root = panel.root.get_untracked();
            let mut updated = item();
            updated.id = NonZeroU64::new(9).unwrap();
            updated.author.id = Some(updated.id);
            updated.author.name = "戊".into();
            updated.root = Some(root.id);
            updated.parent = Some(root.id);
            updated.message = "刷新后的回复".into();
            panel.phase.set(PanelPhase::Idle);
            assert!(
                panel
                    .receive(
                        Request::Reset,
                        Batch {
                            pages: vec![(
                                NonZeroU32::MIN,
                                Replies {
                                    root,
                                    items: vec![updated],
                                    next: None,
                                }
                            )],
                            location: Location::Ordinary,
                            paused: None,
                        }
                    )
                    .is_ok()
            );
        });
        on_host_event("giligili.testEpoch", move |value| {
            shell.identity_epoch.set(value.as_u64().unwrap_or(1));
        });
        on_host_event("giligili.testReply", move |value| {
            let mut row = item();
            let id = value.as_u64().unwrap();
            row.id = NonZeroU64::new(id).unwrap();
            row.author.name = format!("作者{id}");
            row.root = Some(NonZeroU64::MIN);
            row.parent = NonZeroU64::new(id - 1);
            row.message = format!("正文{id}");
            row.folded = id == 6;
            row.pictures.push(app_core::comments::Picture {
                url: "https://i0.hdslb.com/bfs/album/example.png".into(),
                height: 100,
                width: 120,
                motion: None,
            });
            panel.apply(&Change::Posted {
                root: row.root,
                row: Some(Box::new(row)),
            });
        });
        discussion.thread.set(Some(panel));
        crate::host::on_event(crate::host::KEY, move |value| {
            if let Some(key) = value.as_str()
                && !discussion.links.key(key)
            {
                discussion.key(key);
            }
        });
        view()
            .size_full()
            .child(text(move || {
                format!(
                    "reply_refreshing:{}:closed:{}",
                    panel.is_refreshing(),
                    panel.phase.with(PanelPhase::is_closed)
                )
            }))
            .child(
                discussion
                    .discussion_list(list, |row, index, _| {
                        view()
                            .test_id(&format!("comment-{index}"))
                            .child(text(row.message.clone()))
                    })
                    .element_ref(&list)
                    .flex_1()
                    .estimated_item_size(px(110.)),
            )
            .child(discussion.reply_editor(list))
            .child(panel.reader())
            .child(discussion.links.layer())
    })
}

fn start_ui(
    tv: bool,
    width: f32,
) -> Result<(mobile_client::IsolatedProcessGuard, Headless), String> {
    let dir = crate::fixture_root();
    let root = windowed_root::<Conversation>().capabilities_json(
        r#"{"clipboard":true,"host":["giligili.environment","giligili.getEnvironment","giligili.key","giligili.codecs","giligili.testRefreshSuccess","giligili.testEpoch"]}"#,
    );
    let mut cfg = EngineConfig::new(root);
    cfg.environment.os = Os::Android;
    cfg.viewport = Size {
        width: px(width),
        height: px(800.),
    };
    cfg.support_dir = Some(dir.runtime());
    cfg.data_dir = Some(dir.state());
    cfg.host
        .send(
            "giligili.environment",
            json!({
                "tv": tv,
                "clipboard": true,
                "smallest_width_dp": width,
                "secure_storage": false,
                "offline_replay": true,
                "files": dir.files(),
                "cache": dir.cache()
            }),
        )
        .map_err(|_| "launch")?;
    cfg.host
        .handle("giligili.codecs", |call| call.resolve(json!(["video/avc"])));
    let mut ui = Headless::start(cfg).map_err(|e| e.to_string())?;
    ui.first_render()?;
    ui.wait_for_within("id:reply-context-5", Duration::from_secs(5))?;
    Ok((dir, ui))
}

#[test]
fn tablet_copies_the_selected_reply_after_rotation_and_keeps_the_thread() -> Result<(), String> {
    let (_dir, mut ui) = start_ui(false, 820.)?;
    ui.press("id:comment-more-4")?;
    ui.wait_for("text:复制评论链接")?;
    ui.set_viewport(Size {
        width: px(390.),
        height: px(900.),
    })?;
    for key in ["down", "down", "down", "ok"] {
        ui.send_host_event("giligili.key", json!(key))?;
    }
    assert!(ui.screen().accessibility_state("id:reply-2")?.selected);
    assert_eq!(
        ui.screen().clipboard(),
        Some(
            "https://www.bilibili.com/video/BV1B7411m7LV?p=2&comment_on=1&comment_root_id=1&comment_secondary_id=4"
        )
    );
    assert!(ui.screen().id("id:comment-thread-close").is_ok());
    ui.press("id:comment-more-4")?;
    ui.press("text:查看全文")?;
    ui.wait_for("id:full-comment")?;
    ui.send_host_event("giligili.key", json!("menu"))?;
    ui.press("text:复制整条评论")?;
    assert_eq!(ui.screen().clipboard(), Some("第二层"));
    assert!(ui.screen().id("id:full-comment").is_ok());
    ui.send_host_event("giligili.key", json!("back"))?;
    assert!(ui.screen().id("id:full-comment").is_err());
    ui.set_viewport(Size {
        width: px(1024.),
        height: px(800.),
    })?;
    ui.send_host_event("giligili.testReply", json!(6))?;
    ui.press("id:comment-more-6")?;
    ui.wait_for("text:复制评论链接")?;
    assert!(!ui.shows("复制整条评论"));
    Ok(())
}

#[test]
fn phone_thread_only_opens_full_text_from_the_menu() -> Result<(), String> {
    let (_dir, mut ui) = start_ui(false, 390.)?;
    for target in ["text:通栏评论正文\u{fffc}", "text:第一条", "text:甲"] {
        ui.screen().id(target)?;
        assert!(ui.screen().press_target(target)?.is_none(), "{target}");
    }
    ui.press("id:comment-more-1")?;
    ui.press("text:查看全文")?;
    ui.wait_for("id:full-comment")?;
    ui.send_host_event("giligili.key", json!("back"))?;
    assert!(ui.screen().id("id:full-comment").is_err());
    assert!(ui.shows("第一条"));
    Ok(())
}

#[test]
fn touch_order_context_and_back_keep_the_conversation() -> Result<(), String> {
    for width in [320., 820.] {
        let (_dir, mut ui) = start_ui(false, width)?;
        let position =
            |ui: &Headless, id: &str| ui.screen().layout(id).unwrap().unwrap().bounds.origin;
        assert!(ui.shows("评论详情"));
        assert!(ui.shows("相关回复共 9 条"));
        assert!(position(&ui, "id:comment-thread-close").y < position(&ui, "id:reply-time").y);
        let other = "id:comment-reply-3";
        let child = "id:comment-reply-4";
        assert!(position(&ui, other).y < position(&ui, child).y);
        ui.press("id:reply-hot")?;
        assert!(position(&ui, "id:comment-reply-5").y < position(&ui, child).y);
        if width == 320. {
            assert!(ui.screen().id("id:reply-tree").is_err());
        } else {
            ui.press("id:reply-tree")?;
            assert!(position(&ui, child).y < position(&ui, other).y);
            assert!(position(&ui, child).x >= position(&ui, other).x + px(24.));
        }
        ui.press("id:reply-context-5")?;
        assert!(ui.shows("对话上下文"));
        assert!(!ui.shows("其他讨论"));
        for text in ["第一条", "第二层", "第三层"] {
            assert!(ui.shows(text), "{text}");
        }
        if width == 320. {
            ui.send_host_event("giligili.key", json!("back"))?;
            assert!(!ui.screen().accessibility_state("id:reply-2")?.selected);
            assert!(ui.screen().accessibility_state("id:reply-hot")?.selected);
        } else {
            ui.press("id:reply-context-back")?;
            assert!(ui.screen().accessibility_state("id:reply-tree")?.selected);
        }
        assert!(ui.shows("其他讨论"));
    }
    Ok(())
}

#[test]
fn remote_back_leaves_full_text_before_context_and_restores_the_reply() -> Result<(), String> {
    let (_dir, mut ui) = start_ui(true, 1280.)?;
    for key in [
        "down", "right", "right", "ok", "down", "down", "right", "ok",
    ] {
        ui.send_host_event("giligili.key", json!(key))?;
    }
    assert!(ui.shows("对话上下文"));
    assert!(ui.screen().id("id:reply-input").is_err());
    ui.send_host_event("giligili.key", json!("ok"))?;
    ui.wait_for("id:full-comment")?;
    ui.send_host_event("giligili.key", json!("back"))?;
    assert!(ui.screen().id("id:full-comment").is_err());
    assert!(ui.shows("对话上下文"));
    assert!(ui.screen().id("id:reply-input").is_err());
    ui.send_host_event("giligili.key", json!("back"))?;
    assert!(ui.screen().accessibility_state("id:reply-tree")?.selected);
    assert!(ui.shows("其他讨论"));
    assert!(ui.screen().accessibility_state("id:reply-1")?.selected);
    ui.send_host_event("giligili.key", json!("ok"))?;
    ui.wait_for("id:full-comment")?;
    assert!(ui.shows("丙"));
    Ok(())
}

#[test]
fn posted_replies_preserve_pictures_and_never_quote_folded_content() -> Result<(), String> {
    let (_dir, mut ui) = start_ui(false, 820.)?;
    ui.press("id:reply-tree")?;
    ui.send_host_event("giligili.testReply", json!(6))?;
    ui.send_host_event("giligili.testReply", json!(7))?;
    assert!(ui.shows("正文7"));
    assert!(!ui.shows("正文6"));
    assert!(ui.shows("作者6：评论已折叠"));
    assert_eq!(ui.screen().count("id:reply-picture-0")?, 1);
    Ok(())
}

#[test]
fn overlay_branch_toggles_keep_the_next_main_comment_and_posted_path() -> Result<(), String> {
    let (_dir, mut ui) = start_ui(false, 820.)?;
    ui.press("id:reply-tree")?;
    ui.send_host_event("giligili.testReply", json!(6))?;
    ui.send_host_event("giligili.testReply", json!(7))?;
    let branch = "id:reply-branch-5";
    assert_eq!(
        ui.screen().accessibility_state(branch)?.expanded,
        Some(true)
    );
    ui.press(branch)?;
    assert_eq!(
        ui.screen().accessibility_state(branch)?.expanded,
        Some(false)
    );
    assert!(!ui.shows("正文7"));
    assert!(ui.shows("下一条主评论"));
    ui.press(branch)?;
    assert!(ui.shows("正文7"));
    ui.press("id:reply-collapse")?;
    assert!(ui.screen().id("id:comment-replies").is_err());
    assert!(ui.screen().id("id:reply-input").is_err());
    assert!(ui.shows("下一条主评论"));
    Ok(())
}

#[test]
fn remote_can_toggle_a_deep_branch_without_leaving_the_tree() -> Result<(), String> {
    let (_dir, mut ui) = start_ui(true, 1280.)?;
    ui.send_host_event("giligili.testReply", json!(6))?;
    for key in [
        "pageUp", "up", "right", "right", "ok", "down", "down", "down", "right", "right", "ok",
    ] {
        ui.send_host_event("giligili.key", json!(key))?;
    }
    let branch = "id:reply-branch-5";
    assert_eq!(
        ui.screen().accessibility_state(branch)?.expanded,
        Some(true)
    );
    ui.send_host_event("giligili.key", json!("ok"))?;
    let state = ui.screen().accessibility_state(branch)?;
    assert!(state.selected);
    assert_eq!(state.expanded, Some(false));
    Ok(())
}

#[test]
fn interrupted_sort_keeps_loaded_rows_and_marks_partial_results() -> Result<(), String> {
    let (_dir, mut ui) = start_ui(false, 320.)?;
    ui.press("id:reply-hot")?;
    ui.send_host_event("giligili.testFailure", json!(true))?;
    assert!(ui.shows("仅对已加载的 4 条回复排序"));
    assert!(ui.shows("第三层"));
    assert!(ui.shows("重试"));
    ui.press("id:reply-time")?;
    assert!(!ui.shows("仅对已加载的 4 条回复排序"));
    Ok(())
}

#[test]
fn tablet_tree_uses_current_depth_for_reloads_and_located_replies() -> Result<(), String> {
    let (_dir, mut ui) = start_ui(false, 820.)?;
    let branch = "id:reply-branch-2";
    ui.send_host_event("giligili.testDepth", json!({"depth":1}))?;
    assert!(ui.shows("第三层"));
    ui.press("id:reply-tree")?;
    assert_eq!(
        ui.screen().accessibility_state(branch)?.expanded,
        Some(false)
    );
    assert!(!ui.shows("第二层"));
    ui.press(branch)?;
    ui.press("id:reply-context-5")?;
    assert!(ui.shows("第三层"));
    ui.press("id:reply-context-back")?;
    ui.press(branch)?;
    ui.send_host_event("giligili.testDepth", json!({"depth":1, "target":5}))?;
    assert_eq!(
        ui.screen().accessibility_state(branch)?.expanded,
        Some(true)
    );
    ui.press("id:reply-time")?;
    ui.send_host_event("giligili.testDepth", json!({"depth":1, "target":5}))?;
    ui.press("id:reply-tree")?;
    assert!(ui.shows("第三层"));
    assert_eq!(
        ui.screen().accessibility_state(branch)?.expanded,
        Some(true)
    );
    for depth in [0, 30] {
        ui.send_host_event("giligili.testDepth", json!({"depth":depth, "target":5}))?;
        assert!(ui.shows("第三层"));
        assert!(ui.screen().id(branch).is_err());
    }
    ui.send_host_event("giligili.testDepth", json!({"depth":1, "empty":true}))?;
    assert!(ui.shows("暂无回复"));
    ui.send_host_event("giligili.testFailure", json!(true))?;
    assert!(ui.shows("重试"));
    ui.send_host_event("giligili.testDepth", json!({"depth":1}))?;
    assert!(!ui.shows("重试"));
    assert_eq!(
        ui.screen().accessibility_state(branch)?.expanded,
        Some(false)
    );
    Ok(())
}

#[test]
fn phone_hides_tree_and_tv_ignores_imported_tablet_depth() -> Result<(), String> {
    {
        let (_dir, mut phone) = start_ui(false, 390.)?;
        phone.send_host_event("giligili.testDepth", json!({"depth":1}))?;
        assert!(phone.screen().id("id:reply-tree").is_err());
        assert!(phone.shows("第三层"));
        assert!(phone.screen().id("id:reply-branch-2").is_err());
    }

    let (_dir, mut tv) = start_ui(true, 1280.)?;
    tv.send_host_event("giligili.testDepth", json!({"depth":1}))?;
    tv.press("id:reply-tree")?;
    assert!(tv.shows("第三层"));
    assert!(tv.screen().id("id:reply-branch-2").is_err());
    Ok(())
}

#[test]
fn reply_overlay_pull_to_refresh_tracks_state_and_tv_disables_it() -> Result<(), String> {
    {
        let (_dir, mut ui) = start_ui(false, 390.)?;
        assert!(ui.screen().id("id:pull-refresh-indicator").is_ok());
        let nodes = ui.screen().layout_nodes();
        let indicator = nodes
            .iter()
            .find(|node| node.test_id.as_deref() == Some("pull-refresh-indicator"))
            .ok_or("pull-refresh-indicator")?;
        let parent = nodes
            .iter()
            .find(|node| node.id == indicator.parent)
            .ok_or("pull-refresh-indicator parent")?;
        assert!(
            parent.bounds.size.width > px(0.) && parent.bounds.size.height > px(0.),
            "expected pull-refresh-indicator parent to have non-zero size, got {:?}",
            parent.bounds.size
        );
        assert!(ui.shows("reply_refreshing:false:closed:false"));
        assert!(ui.shows("第一条"));

        ui.drag(
            "id:reply-0",
            point(px(0.), px(160.)),
            nsh_testing::DragOptions::default(),
        )?;
        assert!(ui.shows("reply_refreshing:true:closed:false"));
        assert!(ui.shows("第一条"));
        assert!(!ui.shows("正在加载回复…"));

        ui.send_host_event("giligili.testRefreshSuccess", json!(true))?;
        assert!(ui.shows("reply_refreshing:false:closed:false"));
        assert!(ui.shows("刷新后的回复"));
        assert!(!ui.shows("第一条"));

        ui.drag(
            "id:reply-0",
            point(px(0.), px(160.)),
            nsh_testing::DragOptions::default(),
        )?;
        assert!(ui.shows("reply_refreshing:true:closed:false"));
        ui.send_host_event("giligili.testFailure", json!(true))?;
        assert!(ui.shows("reply_refreshing:false:closed:false"));
        assert!(ui.shows("刷新后的回复"));
        assert!(ui.shows("重试"));

        ui.drag(
            "id:reply-0",
            point(px(0.), px(160.)),
            nsh_testing::DragOptions::default(),
        )?;
        assert!(ui.shows("reply_refreshing:true:closed:false"));
        ui.send_host_event("giligili.testEpoch", json!(1))?;
        assert!(ui.shows("reply_refreshing:false:closed:true"));
    }

    let (_dir, tv) = start_ui(true, 1280.)?;
    assert!(tv.screen().id("id:pull-refresh-indicator").is_err());
    Ok(())
}

#[test]
fn phone_hides_reply_collapse_row_while_keeping_footer_statuses_and_large_screens()
-> Result<(), String> {
    {
        let (_dir, mut phone) = start_ui(false, 390.)?;
        assert!(phone.screen().id("id:reply-footer").is_err());
        assert!(phone.screen().id("id:reply-collapse").is_err());
        assert!(!phone.shows("收起回复"));

        phone.press("id:reply-context-5")?;
        assert!(phone.shows("对话上下文"));
        assert!(phone.screen().id("id:reply-footer").is_err());
        assert!(phone.screen().id("id:reply-collapse").is_err());
        phone.press("id:reply-context-back")?;
        assert!(phone.shows("其他讨论"));
        assert!(phone.screen().id("id:reply-footer").is_err());
        assert!(phone.screen().id("id:reply-collapse").is_err());

        phone.send_host_event("giligili.testFailure", json!(true))?;
        assert!(phone.screen().id("id:reply-footer").is_ok());
        assert!(phone.shows("重试"));
        assert!(phone.screen().id("id:reply-collapse").is_err());

        phone.send_host_event("giligili.testDepth", json!({"depth": 1, "empty": true}))?;
        assert!(phone.screen().id("id:reply-footer").is_ok());
        assert!(phone.shows("暂无回复"));
        assert!(phone.screen().id("id:reply-collapse").is_err());

        phone.press("id:comment-thread-close")?;
        assert!(phone.screen().id("id:comment-replies").is_err());
        assert!(phone.screen().id("id:reply-input").is_err());
        assert!(phone.shows("reply_refreshing:false:closed:true"));
    }

    {
        let (_dir, tablet) = start_ui(false, 820.)?;
        assert!(tablet.screen().id("id:reply-footer").is_ok());
        assert!(tablet.screen().id("id:reply-collapse").is_ok());
        assert!(tablet.shows("收起回复"));
    }

    let (_dir, tv) = start_ui(true, 1280.)?;
    assert!(tv.screen().id("id:reply-footer").is_ok());
    assert!(tv.screen().id("id:reply-collapse").is_ok());
    assert!(tv.shows("收起回复"));
    Ok(())
}
