use super::*;
use app_core::{
    article::ArticleSource,
    dynamics::{DynamicId, Person},
    links::{VideoId, VideoLink},
};
use mobile_client::article::Source;
use nsh_core::platform::Os;
use nsh_engine::EngineConfig;
use nsh_testing::{Headless, windowed_root};
use std::num::NonZeroU64;

fn sample() -> PostPreview {
    PostPreview {
        source: Source::post(DynamicId(NonZeroU64::MIN)),
        author: Some(Person {
            id: NonZeroU64::MIN,
            name: "自然观察员".repeat(12),
            avatar: None,
        }),
        published: "昨天 19:30".into(),
        action: None,
        title: "雨后".into(),
        text: "春雨过后，山间的溪水涨了。".into(),
        spans: vec![],
        pictures: vec![],
        media: None,
        original: None,
        stats: Default::default(),
        commercial: false,
        folded: None,
    }
}

fn media(label: &str, target: Target) -> PostMedia {
    PostMedia {
        label: label.into(),
        target: Some(target),
        cover: Some("https://i0.hdslb.com/fixture.jpg".into()),
        duration: None,
        views: None,
        danmaku: None,
    }
}

#[component]
fn Fixture() -> impl IntoElement {
    let ctx = crate::policy::reactive_context(
        crate::policy::DeviceKind::Handheld,
        signal(false),
        Some(320.),
    );
    let selected = signal("");
    let activate = move |action| {
        selected.set(match action {
            Action::Open(Target::Creator(_)) => "作者空间",
            Action::Open(Target::Online(_)) => "视频播放",
            Action::Open(Target::Live(_)) => "进入直播",
            Action::Open(Target::Reading(s)) if s == sample().source => "原动态",
            Action::Open(Target::Reading(_)) => "专栏阅读",
            Action::Pictures(items, 2) if items.len() == 4 => "大图三",
            Action::Read => "动态阅读",
            _ => "未知目标",
        });
    };
    let mut video = sample();
    video.title = "溪流实录".into();
    video.media = Some(media(
        "溪流实录",
        Target::Online(VideoLink {
            id: VideoId::Av(NonZeroU64::MIN),
            part: None,
            start: None,
        }),
    ));
    let mut photos = sample();
    photos.pictures = (0..4)
        .map(|i| Picture {
            url: format!("https://i0.hdslb.com/fixture-{i}.jpg"),
            size: Some((640, 480)),
        })
        .collect();
    let mut repost = sample();
    repost.source = Source::post(DynamicId(NonZeroU64::new(2).unwrap()));
    repost.text = "转发给朋友".into();
    repost.original = Some(Box::new(photos));
    let mut article = sample();
    article.media = Some(media(
        "山间日记",
        Target::Reading(ArticleSource::Read(NonZeroU64::MIN).into()),
    ));
    let mut live = sample();
    live.media = Some(media("溪边直播", Target::Live(NonZeroU64::MIN)));
    let mut long = sample();
    long.text = "没有配图的长文。".repeat(48);
    view()
        .size_full()
        .flex_col()
        .child(text(move || selected.get()))
        .children(
            [video, repost, article, live, long]
                .iter()
                .enumerate()
                .map(move |(i, item)| {
                    view()
                        .w_full()
                        .p(px(16.))
                        .on_press(move || activate(Action::Read))
                        .child(post_view(ctx, &i.to_string(), item, false, activate))
                }),
        )
}

#[test]
fn narrow_feed_routes_each_tap_and_reserves_picture_space() -> Result<(), String> {
    let mut cfg = EngineConfig::new(windowed_root::<Fixture>());
    cfg.environment.os = Os::Android;
    cfg.viewport = Size {
        width: px(320.),
        height: px(2300.),
    };
    let mut ui = Headless::start(cfg).map_err(|e| e.to_string())?;
    ui.first_render()?;
    let height = |ui: &Headless| {
        ui.screen()
            .layout("id:social-body-4")
            .unwrap()
            .unwrap()
            .bounds
            .size
            .height
            .0
    };
    let collapsed = height(&ui);
    ui.press("text:展开全文")?;
    assert!(height(&ui) > collapsed);
    ui.press("text:收起")?;
    assert_eq!(height(&ui), collapsed);
    assert_eq!(
        ui.screen()
            .texts()
            .iter()
            .filter(|s| **s == "溪流实录")
            .count(),
        1
    );
    for (id, expected) in [
        ("id:social-author-0", "作者空间"),
        ("id:social-body-0", "动态阅读"),
        ("id:social-cover-0", "视频播放"),
        ("id:social-body-1-original", "原动态"),
        ("id:social-picture-1-original-2", "大图三"),
        ("id:social-summary-2", "专栏阅读"),
        ("id:social-media-3", "进入直播"),
        ("id:social-body-4", "动态阅读"),
        ("text:溪流实录", "视频播放"),
    ] {
        let bounds = ui.screen().layout(id)?.ok_or(id)?.bounds;
        assert!(
            bounds.size.width.0 > 0. && bounds.origin.x.0 + bounds.size.width.0 <= 320.,
            "{id}: {bounds:?}"
        );
        ui.press(id)?;
        assert!(ui.shows(expected), "{id} should open {expected}");
    }
    let left = ui
        .screen()
        .layout("id:social-picture-1-original-0")?
        .ok_or("image")?
        .bounds;
    let right = ui
        .screen()
        .layout("id:social-picture-1-original-1")?
        .ok_or("image")?
        .bounds;
    assert!(left.size.width.0 > 100. && (left.size.width.0 - left.size.height.0).abs() < 1.);
    assert!(right.origin.x.0 >= left.origin.x.0 + left.size.width.0);
    Ok(())
}

#[component]
fn DesktopPost() -> impl IntoElement {
    let selected = signal("");
    let activate = move |action| {
        selected.set(match action {
            Action::Open(Target::Online(_)) => "打开视频",
            Action::Open(Target::Creator(_)) => "打开作者",
            _ => "阅读正文",
        })
    };
    let mut video = sample();
    video.title = "溪流实录".into();
    video.media = Some(media(
        "溪流实录",
        Target::Online(VideoLink {
            id: VideoId::Av(NonZeroU64::MIN),
            part: None,
            start: None,
        }),
    ));
    view()
        .size_full()
        .child(text(move || selected.get()))
        .child(
            view()
                .w_full()
                .on_press(move || activate(Action::Read))
                .child(large_screen::post(
                    "0",
                    &video,
                    crate::policy::reactive_context(
                        crate::policy::DeviceKind::AndroidTv,
                        signal(false),
                        Some(540.),
                    ),
                    610.,
                    false,
                    activate,
                )),
        )
}

#[test]
fn desktop_attachment_and_author_are_distinct_targets() -> Result<(), String> {
    let mut cfg = EngineConfig::new(windowed_root::<DesktopPost>());
    cfg.environment.os = Os::Android;
    cfg.viewport = Size {
        width: px(610.),
        height: px(640.),
    };
    let mut ui = Headless::start(cfg).map_err(|e| e.to_string())?;
    ui.first_render()?;
    for (id, title) in [
        ("id:social-media-0", "打开视频"),
        ("id:social-author-0", "打开作者"),
        ("id:social-body-0", "阅读正文"),
    ] {
        ui.press(id)?;
        assert!(ui.shows(title));
    }
    assert!(
        ui.screen()
            .layout("id:social-cover-0")?
            .unwrap()
            .bounds
            .size
            .width
            .0
            < 300.
    );
    Ok(())
}
