use crate::common::key;
use app_core::{VideoDetail, VideoPart, accounts::Identity, history::ResumePoint, links::Bvid};
use nsh_core::{
    platform::Os,
    prelude::{Size, px},
};
use nsh_engine::EngineConfig;
use nsh_testing::{Headless, windowed_root};
use serde_json::{Value, json};
use std::{
    future::Future,
    num::{NonZeroU32, NonZeroU64},
    path::Path,
    pin::pin,
    sync::Arc,
    task::{Context, Poll, Wake, Waker},
    thread::{self, Thread},
    time::Duration,
};

struct ThreadWaker(Thread);

impl Wake for ThreadWaker {
    fn wake(self: Arc<Self>) {
        self.0.unpark();
    }
}

fn block_on<F: Future>(future: F) -> F::Output {
    let waker = Waker::from(Arc::new(ThreadWaker(thread::current())));
    let mut cx = Context::from_waker(&waker);
    let mut future = pin!(future);
    loop {
        match future.as_mut().poll(&mut cx) {
            Poll::Ready(output) => return output,
            Poll::Pending => thread::park(),
        }
    }
}

fn launch_app(
    dir: &Path,
    tv: bool,
    device_kind: &str,
    os: Os,
    viewport: Size<nsh_core::prelude::Points>,
    smallest_width_dp: u16,
) -> Result<Headless, String> {
    crate::common::install_native_bootstrap();
    let root = windowed_root::<ui_nsh::App>()
        .app_id("io.github.giligili.test")
        .links(ui_nsh::incoming_links())
        .capabilities_json(
            r#"{"clipboard":true,"host":["giligili.environment","giligili.getEnvironment","giligili.key","giligili.keyUp","giligili.shortcut","giligili.codecs","giligili.fullscreen","giligili.rotate","giligili.canRotate","giligili.finish","giligili.canBack","giligili.pip","giligili.pipMode"],"network":{"hosts":[]}}"#,
        );
    let mut cfg = EngineConfig::new(root);
    cfg.environment.os = os;
    cfg.viewport = viewport;
    cfg.support_dir = Some(dir.join("runtime"));
    cfg.data_dir = Some(dir.join("state"));
    let launch = json!({
        "tv": tv,
        "device_kind": device_kind,
        "smallest_width_dp": smallest_width_dp,
        "can_rotate": !tv,
        "online_audio": !tv,
        "background_audio": !tv,
        "pip": false,
        "secure_storage": false,
        "system_menu": tv,
        "offline": false,
        "incoming": false,
        "clipboard": !tv,
        "offline_replay": true,
        "files": dir.join("files"),
        "cache": dir.join("cache")
    });
    cfg.host
        .send("giligili.environment", launch)
        .map_err(|e| e.to_string())?;
    cfg.host
        .handle("giligili.codecs", |call| call.resolve(json!(["video/avc"])));
    for name in ["giligili.canBack", "giligili.fullscreen", "giligili.finish"] {
        cfg.host.handle(name, |call| call.resolve(Value::Null));
    }
    cfg.host
        .handle("giligili.rotate", |call| call.resolve(json!(false)));
    let mut ui = Headless::start(cfg).map_err(|e| e.to_string())?;
    ui.first_render().map_err(|e| e.to_string())?;
    Ok(ui)
}

fn seed_guest_history(dir: &Path) -> Result<(), String> {
    let files = dir.join("files");
    let cache = dir.join("cache");
    let client = block_on(mobile_client::open(files, cache, false))
        .map_err(|e| e.diagnostic().to_owned())?;
    let unfinished_bvid = Bvid::parse("BV1B7411m7LV").ok_or("bvid")?;
    let finished_bvid = Bvid::parse("BV1et411b73Z").ok_or("bvid")?;
    let p1 = NonZeroU32::MIN;
    let p2 = NonZeroU32::new(2).ok_or("part")?;
    let c11 = NonZeroU64::new(11).ok_or("cid")?;
    let c12 = NonZeroU64::new(12).ok_or("cid")?;
    let c21 = NonZeroU64::new(21).ok_or("cid")?;
    block_on(client.write(move |app| {
        let history = app
            .history()
            .map_err(|_| app_core::RequestError::Retryable("history unavailable".into()))?;
        let unfinished_detail = VideoDetail {
            bvid: unfinished_bvid.clone(),
            aid: NonZeroU64::new(10001),
            title: "电视首页续播超长标题测试视频用于核实两行截断表现".into(),
            owner: "示例创作者".into(),
            owner_id: NonZeroU64::new(1001),
            owner_avatar: None,
            published_at: None,
            stats: None,
            staff: vec![],
            supporter: Default::default(),
            warning: None,
            description: String::new(),
            cover: None,
            collection: None,
            interactive: false,
            redirected_episode: None,
            parts: vec![
                VideoPart {
                    number: p1,
                    cid: c11,
                    title: "P1".into(),
                    duration: Some(Duration::from_secs(600)),
                },
                VideoPart {
                    number: p2,
                    cid: c12,
                    title: "P2".into(),
                    duration: Some(Duration::from_secs(600)),
                },
            ],
            playback: Ok(()),
        };
        let _ = history.save_metadata(&unfinished_detail, p2);
        let _ = history.save_resume(
            &unfinished_bvid,
            ResumePoint {
                cid: c12,
                part: p2,
                position: Duration::from_secs(125),
            },
        );
        let finished_detail = VideoDetail {
            bvid: finished_bvid.clone(),
            aid: NonZeroU64::new(10002),
            title: "已经看完的投稿不应出现在继续观看".into(),
            owner: "其他作者".into(),
            owner_id: NonZeroU64::new(1002),
            owner_avatar: None,
            published_at: None,
            stats: None,
            staff: vec![],
            supporter: Default::default(),
            warning: None,
            description: String::new(),
            cover: None,
            collection: None,
            interactive: false,
            redirected_episode: None,
            parts: vec![VideoPart {
                number: p1,
                cid: c21,
                title: "P1".into(),
                duration: Some(Duration::from_secs(300)),
            }],
            playback: Ok(()),
        };
        let _ = history.save_metadata(&finished_detail, p1);
        let _ = history.save_guest_completion(&finished_bvid, c21, p1);
        Ok(())
    }))
    .map_err(|e| e.diagnostic().to_owned())
}

fn clear_guest_history(dir: &Path) -> Result<(), String> {
    let files = dir.join("files");
    let cache = dir.join("cache");
    let client = block_on(mobile_client::open(files, cache, false))
        .map_err(|e| e.diagnostic().to_owned())?;
    block_on(client.write(|app| mobile_client::history::delete(app, Identity::Guest, None)))
        .map_err(|e| e.diagnostic().to_owned())
}

#[test]
fn tv_home_continue_row_gates_platforms_hides_empty_and_restores_remote_focus() -> Result<(), String>
{
    let dir = mobile_client::IsolatedProcessGuard::new().map_err(|e| e.to_string())?;
    let root = dir.path();

    {
        let mut ui = launch_app(
            root,
            true,
            "android_tv",
            Os::Android,
            Size {
                width: px(960.),
                height: px(540.),
            },
            540,
        )?;
        ui.wait_for("id:side-rail")?;
        assert!(ui.screen().id("id:continue-watching").is_err());
        assert!(!ui.shows("继续观看"));
    }

    seed_guest_history(root)?;

    for (device_kind, os) in [("android_tv", Os::Android), ("apple_tv", Os::Ios)] {
        let mut ui = launch_app(
            root,
            true,
            device_kind,
            os,
            Size {
                width: px(960.),
                height: px(540.),
            },
            540,
        )?;
        ui.wait_for("id:continue-watching-0")?;
        assert!(ui.shows("继续观看"));
        assert!(ui.shows("02:05/10:00"));
        assert!(!ui.shows("已经看完的投稿不应出现在继续观看"));
        assert!(ui.screen().id("id:continue-watching-1").is_err());
        assert!(
            ui.screen()
                .accessibility_state("id:continue-watching-0")?
                .selected
        );

        key(&mut ui, "left").map_err(str::to_owned)?;
        assert!(ui.screen().accessibility_state("id:rail-home")?.selected);
        key(&mut ui, "back").map_err(str::to_owned)?;
        assert!(
            ui.screen()
                .accessibility_state("id:continue-watching-0")?
                .selected
        );

        key(&mut ui, "up").map_err(str::to_owned)?;
        assert!(ui.screen().accessibility_state("id:home-tab-0")?.selected);
        key(&mut ui, "right").map_err(str::to_owned)?;
        key(&mut ui, "ok").map_err(str::to_owned)?;
        ui.wait_until("popular tab selected", Duration::from_secs(2), |s| {
            s.accessibility_state("id:home-tab-1")
                .is_ok_and(|a| a.selected)
        })?;
        assert!(ui.screen().id("id:continue-watching").is_err());

        key(&mut ui, "back").map_err(str::to_owned)?;
        ui.wait_for("id:continue-watching-0")?;
    }

    for (viewport, sw) in [
        (
            Size {
                width: px(412.),
                height: px(915.),
            },
            412,
        ),
        (
            Size {
                width: px(1280.),
                height: px(800.),
            },
            880,
        ),
    ] {
        let mut ui = launch_app(root, false, "handheld", Os::Android, viewport, sw)?;
        ui.wait_for("id:videos")?;
        assert!(ui.screen().id("id:continue-watching").is_err());
        assert!(!ui.shows("继续观看"));
    }

    clear_guest_history(root)?;
    {
        let mut ui = launch_app(
            root,
            true,
            "android_tv",
            Os::Android,
            Size {
                width: px(960.),
                height: px(540.),
            },
            540,
        )?;
        ui.wait_for("id:side-rail")?;
        assert!(ui.screen().id("id:continue-watching").is_err());
        assert!(!ui.shows("继续观看"));
    }

    Ok(())
}
