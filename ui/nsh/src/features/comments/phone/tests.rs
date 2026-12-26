use super::*;
use app_core::{
    VideoDetail,
    comments::{Author, Emote, EmoteSize, ReplyPreview},
    links::Bvid,
};
use nsh_core::platform::Os;
use nsh_engine::EngineConfig;
use nsh_testing::{Headless, windowed_root};
use serde_json::json;
use std::{num::NonZeroU64, time::Duration};

pub(in crate::features::comments) fn video() -> VideoDetail {
    VideoDetail {
        bvid: Bvid::parse("BV1B7411m7LV").unwrap(),
        aid: Some(NonZeroU64::MIN),
        title: String::new(),
        owner: String::new(),
        owner_id: Some(NonZeroU64::MIN),
        owner_avatar: None,
        published_at: None,
        stats: None,
        staff: vec![],
        warning: None,
        description: String::new(),
        cover: None,
        collection: None,
        interactive: false,
        redirected_episode: None,
        parts: vec![],
        playback: Ok(()),
    }
}
pub(in crate::features::comments) fn item() -> Comment {
    let emotes: std::collections::BTreeMap<_, _> = [(
        "[赞]".into(),
        Emote {
            token: "[赞]".into(),
            label: "赞".into(),
            url: "https://i0.hdslb.com/bfs/emote/test.png".into(),
            size: EmoteSize::Small,
        },
    )]
    .into();
    Comment {
        id: NonZeroU64::MIN,
        root: None,
        parent: None,
        author: Author {
            id: Some(NonZeroU64::MIN),
            name: "用户".repeat(32),
            ..Default::default()
        },
        message: "通栏评论正文[赞]".into(),
        posted_at: 1,
        ip_location: None,
        likes: 0,
        vote: Vote::None,
        reply_count: 9,
        previews: vec![ReplyPreview {
            id: NonZeroU64::new(2).unwrap(),
            author: "用户".into(),
            message: "一条预览[赞]".into(),
            emotes: emotes.clone(),
        }],
        pictures: vec![],
        emotes,
        mentions: Default::default(),
        links: Default::default(),
        folded: false,
        pin: None,
        author_liked: false,
        commercial: false,
    }
}

#[component]
fn Fixture() -> impl IntoElement {
    with_shell(|shell| {
        let video = video();
        let topic = Topic::phone_video(&video).unwrap();
        let d = Discussion::new(shell, Some(topic), Links::new(shell, true, || {}));
        let selected = signal("准备");
        let d = d.with_sharing(&video, signal(std::num::NonZeroU32::MIN), move |index| {
            if index == 0 {
                selected.set("当前主评论");
            }
        });
        let panel = element_ref();
        on_host_event("giligili.empty", move |_| {
            let mut blank = item();
            blank.message = "   ".into();
            d.rows.set(vec![Arc::new(blank)]);
        });
        on_host_event("giligili.key", move |key| {
            if let Some(key) = key.as_str()
                && !d.links.key(key)
                && key == "menu"
            {
                d.more_at(0, move || selected.set("打开回复"));
            }
        });
        on_host_event("giligili.testLatest", move |_| {
            d.sort.set(Sort::New);
            let mut row = item();
            row.previews.clear();
            row.message = "长评论".repeat(100);
            d.rows.set(vec![Arc::new(row)]);
        });
        on_host_event("giligili.testSent", move |_| {
            d.changed(&mobile_client::replies::Change::Posted {
                row: Some(Box::new(item())),
                root: None,
            });
        });
        shell.load(
            Task::new(),
            Priority::Interactive,
            move |app| topic.bind(app, None),
            move |result| {
                d.bound.set(Some(result.unwrap()));
                d.total.set(Some(12000));
                d.rows.set(vec![Arc::new(item())]);
            },
        );
        view()
            .size_full()
            .child(text(move || d.title("评论")))
            .child(text(move || selected.get()))
            .child(
                view()
                    .test_id("switch-account")
                    .h(px(40.))
                    .on_press(move || {
                        d.bound.set(None);
                        shell.identity_epoch.set(1);
                    })
                    .child(text("切换账号")),
            )
            .child(d.toolbar(
                || None,
                move |tool| {
                    d.activate(tool, panel);
                },
            ))
            .child(d.phone_view(
                panel,
                |_| false,
                move |_| selected.set("打开回复"),
                move || selected.set("登录"),
            ))
            .child(d.replies(panel))
            .child(d.links.layer())
    })
}

fn comments_ui(width: u16, clipboard: bool) -> Result<(tempfile::TempDir, Headless), String> {
    let private = tempfile::tempdir().map_err(|e| e.to_string())?;
    let dir = private.path();
    let root = windowed_root::<Fixture>().capabilities_json(
        r#"{"clipboard":true,"host":["giligili.key","giligili.environment","giligili.getEnvironment","giligili.codecs"]}"#,
    );
    let mut cfg = EngineConfig::new(root);
    cfg.environment.os = Os::Android;
    cfg.environment.clipboard_write_result = true;
    cfg.viewport = Size {
        width: px(f32::from(width)),
        height: px(660.),
    };
    cfg.support_dir = Some(dir.join("runtime"));
    cfg.data_dir = Some(dir.join("state"));
    cfg.host.send("giligili.environment",json!({"tv":false,"clipboard":clipboard,"smallest_width_dp":width,"secure_storage":false,"files":crate::fixture_storage().join("files"),"cache":crate::fixture_storage().join("cache")})).map_err(|_|"launch")?;
    cfg.host
        .handle("giligili.codecs", |call| call.resolve(json!(["video/avc"])));
    let mut ui = Headless::start(cfg).map_err(|e| e.to_string())?;
    ui.first_render()?;
    ui.wait_for_within("id:comment-thread-1", Duration::from_secs(5))?;
    Ok((private, ui))
}

#[test]
fn tablet_shares_raw_long_comments_only_when_available() -> Result<(), String> {
    for (width, clipboard) in [(320, true), (820, false)] {
        let (_dir, mut ui) = comments_ui(width, clipboard)?;
        ui.press("id:comment-more-1")?;
        ui.wait_for("text:查看回复")?;
        assert!(!ui.shows("复制整条评论") && !ui.shows("复制评论链接"));
    }
    let (_dir, mut ui) = comments_ui(820, true)?;
    ui.send_host_event("giligili.testLatest", json!(true))?;
    ui.press("id:comment-more-1")?;
    ui.press("text:复制整条评论")?;
    assert_eq!(ui.screen().clipboard(), Some("长评论".repeat(100).as_str()));
    ui.engine().control().dispatch_event(
        nsh_core::ROOT_ID,
        nsh_core::EventKind::ClipboardWrite,
        nsh_core::EventPayload::Map(vec![("written", nsh_core::PayloadValue::Bool(false))]),
    );
    ui.wait_for("text:复制失败")?;
    assert!(ui.shows("当前主评论"));
    ui.send_host_event("giligili.empty", json!(true))?;
    ui.send_host_event("giligili.key", json!("menu"))?;
    ui.wait_for("text:复制评论链接")?;
    assert!(!ui.shows("复制整条评论"));
    ui.press("text:复制评论链接")?;
    assert_eq!(
        ui.screen().clipboard(),
        Some("https://www.bilibili.com/video/BV1B7411m7LV?comment_on=1&comment_root_id=1")
    );
    Ok(())
}

#[test]
fn phone_comments_keep_guest_actions_local_and_reset_draft_on_account_change() -> Result<(), String>
{
    let (_dir, mut ui) = comments_ui(320, false)?;
    assert_eq!(ui.screen().count("label:[赞]")?, 2);
    for text in [
        "热门",
        "最新",
        "评论 · 1.2万",
        "UP",
        "通栏评论正文\u{fffc}",
        "用户：一条预览\u{fffc}",
        "共 9 条回复",
    ] {
        assert!(ui.shows(text), "{text}");
    }
    assert!(ui.shows("1.2万"));
    assert!(!ui.shows("热门评论 · 1.2万"));
    assert!(ui.screen().id("id:comment-mine").is_err());
    assert!(!ui.shows("0 赞"));
    for id in [
        "id:comment-sort-new",
        "id:comment-refresh",
        "id:comment-thread-1",
        "id:comment-like-1",
        "id:comment-dislike-1",
        "id:comment-more-1",
        "id:comment-input",
    ] {
        let layout = ui.screen().layout(id)?.ok_or(id)?;
        assert!(!layout.hidden && !layout.clipped, "{id}");
    }
    let refresh = ui.screen().layout("id:comment-refresh")?.unwrap().bounds;
    let sort = ui.screen().layout("id:comment-sort-new")?.unwrap().bounds;
    assert_eq!(refresh.size.height.0, 30.);
    assert_eq!(refresh.size.height.0, sort.size.height.0 + 4.);
    let like = ui.screen().layout("id:comment-like-1")?.unwrap().bounds;
    let thread = ui.screen().layout("id:comment-thread-1")?.unwrap().bounds;
    assert!(like.origin.y.0 + like.size.height.0 <= thread.origin.y.0);
    ui.press("id:comment-thread-1")?;
    assert!(ui.shows("打开回复"));
    ui.press("id:comment-like-1")?;
    assert!(ui.shows("登录"));
    assert!(
        !ui.screen()
            .accessibility_state("id:comment-like-1")?
            .selected
    );
    ui.send_host_event("giligili.testLatest", json!(true))?;
    assert!(ui.shows("1.2万"));
    assert!(!ui.shows("最新评论 · 1.2万"));
    assert!(ui.shows("评论 · 1.2万"));
    assert!(ui.shows("查看 9 条回复"));
    ui.press("id:comment-expand-1")?;
    assert!(ui.shows("收起"));
    ui.press("id:comment-expand-1")?;
    assert!(ui.shows("展开全文"));
    ui.type_text("id:comment-input", "草稿")?;
    assert!(!ui.screen().accessibility_state("id:comment-send")?.disabled);
    ui.send_host_event("giligili.testSent", json!(true))?;
    let mine = ui.screen().layout("id:comment-mine")?.ok_or("mine")?;
    assert!(!mine.hidden && !mine.clipped);
    ui.press("id:switch-account")?;
    assert!(ui.screen().id("id:comment-mine").is_err());
    assert!(ui.screen().id("id:comment-send").is_err());
    Ok(())
}

#[test]
fn timestamps_are_relative_and_never_negative() {
    assert_eq!(relative(0, 123), "");
    assert_eq!(relative(200, 123), "刚刚");
    assert_eq!(relative(100, 160), "1分钟前");
    assert_eq!(relative(100, 3700), "1小时前");
    assert_eq!(relative(100, 86500), "1天前");
}

#[component]
fn EpochSwitchFixture() -> impl IntoElement {
    with_shell(|shell| {
        let gate = EpochGate::new(0);
        assert_eq!(gate.current(), 0);
        assert!(gate.matches(0));
        assert!(!gate.observe(0));
        let req_a = gate.current();
        assert!(gate.observe(1));
        assert!(!gate.matches(req_a));
        assert!(gate.matches(1));
        let req_b = gate.current();
        assert!(gate.observe(2));
        assert!(!gate.matches(req_a));
        assert!(!gate.matches(req_b));
        assert!(gate.matches(2));

        let video = video();
        let topic = Topic::phone_video(&video).unwrap();
        let d = Discussion::new(shell, Some(topic), Links::new(shell, true, || {}));
        let probe = signal(String::from("init"));
        on_host_event("giligili.testEpoch", move |value| {
            let next = value.as_u64().unwrap();
            shell.identity_epoch.set(next);
        });
        on_host_event("giligili.testProbe", move |_| {
            let current = shell.identity_epoch.get_untracked();
            probe.set(format!(
                "epoch:{current}:gate:{}:matches:{}:loading:{}",
                d.epoch.current(),
                d.epoch.matches(current),
                d.load.with_untracked(DiscussionLoad::is_loading),
            ));
        });
        on_host_event("giligili.testDoubleRefresh", move |_| {
            d.load(false);
            d.load(false);
        });
        view()
            .size_full()
            .child(text(move || probe.get()).test_id("epoch-status"))
            .child(text(move || {
                format!("live_loading:{}", d.load.with(DiscussionLoad::is_loading))
            }))
    })
}

#[test]
fn discussion_epoch_gate_tracks_rapid_account_switches_and_never_swallows_reloads()
-> Result<(), String> {
    let private = tempfile::tempdir().map_err(|e| e.to_string())?;
    let dir = private.path();
    let root = windowed_root::<EpochSwitchFixture>().capabilities_json(
        r#"{"host":["giligili.environment","giligili.getEnvironment","giligili.codecs","giligili.testEpoch","giligili.testProbe","giligili.testDoubleRefresh"]}"#,
    );
    let mut cfg = EngineConfig::new(root);
    cfg.environment.os = Os::Android;
    cfg.viewport = Size {
        width: px(320.),
        height: px(660.),
    };
    cfg.support_dir = Some(dir.join("runtime"));
    cfg.data_dir = Some(dir.join("state"));
    cfg.host.send("giligili.environment",json!({"tv":false,"smallest_width_dp":320,"secure_storage":false,"files":crate::fixture_storage().join("files"),"cache":crate::fixture_storage().join("cache")})).map_err(|_|"launch")?;
    cfg.host
        .handle("giligili.codecs", |call| call.resolve(json!(["video/avc"])));
    let mut ui = Headless::start(cfg).map_err(|e| e.to_string())?;
    ui.first_render()?;
    ui.send_host_event("giligili.testProbe", json!(true))?;
    ui.wait_for("text:epoch:0:gate:0:matches:true:loading:false")?;

    for next in [1u64, 2, 3] {
        ui.send_host_event("giligili.testEpoch", json!(next))?;
        ui.send_host_event("giligili.testProbe", json!(true))?;
        ui.wait_for(&format!(
            "text:epoch:{next}:gate:{next}:matches:true:loading:false"
        ))?;
    }

    ui.send_host_event("giligili.testDoubleRefresh", json!(true))?;
    ui.wait_for("text:live_loading:false")?;
    ui.send_host_event("giligili.testProbe", json!(true))?;
    ui.wait_for("text:epoch:3:gate:3:matches:true:loading:false")?;
    Ok(())
}
