//! Isolate input handling from public endpoints which can be rate limited.
//! No cookies, transport responses, network hosts or article content needed.
use super::*;
use app_core::{article::ArticleSpan, dynamics::Person};
use mobile_client::article::{Body, Image};
use nsh_core::platform::Os;
use nsh_engine::EngineConfig;
use nsh_testing::{Headless, windowed_root};
use serde_json::json;
use std::{num::NonZeroU64, rc::Rc};

#[component]
fn Fixture() -> impl IntoElement {
    crate::with_shell(|shell| {
        let source = app_core::article::ArticleSource::Read(NonZeroU64::MIN).into();
        let nav = Navigation::new();
        nav.start(Target::Reading(source));
        let activated = signal(false);
        let grid_link: GridLink = stored(Rc::new(move |place, path| {
            if matches!(place, catalog::Browse::Creator(q) if q.at.uid.get() == 2) {
                activated.set(true);
            }
            nav.restore(path);
        }));
        let body = Body {
            blocks: (0..100)
                .map(|index| {
                    if index == 0 {
                        return Block::Image(1);
                    }
                    if index == 61 {
                        return Block::Media {
                            reference: 0,
                            cover: None,
                        };
                    }
                    Block::Paragraph(
                        TextKind::Paragraph,
                        vec![Run {
                            span: ArticleSpan {
                                text: format!("段落 {index}。").repeat(12),
                                ..Default::default()
                            },
                            reference: None,
                        }],
                    )
                })
                .collect(),
            images: vec![
                Image {
                    url: "https://example.invalid/1".to_owned(),
                    size: None,
                },
                Image {
                    url: "asset:/reading-test/long.png".to_owned(),
                    size: Some((1125, 20608)),
                },
            ],
            headings: vec![(60, "第六十一段".into())],
            references: vec![service::Reference {
                label: "关联项目".into(),
                target: Target::Creator(NonZeroU64::new(2).unwrap().into()),
            }],
        };
        let doc = Arc::new(Document {
            source,
            title: "试读".into(),
            author: Some(Person {
                id: NonZeroU64::MIN,
                name: "作者".to_string(),
                avatar: None,
            }),
            published: None,
            interactions: Default::default(),
            comments: None,
            topic: None,
            body,
        });
        view()
            .size_full()
            .child(dynamic(move || {
                let saved = match nav.route.get() {
                    navigation::DetailRoute::Closed => return None,
                    navigation::DetailRoute::Restoring { previous, .. } => match previous.take() {
                        Some(navigation::Previous::Article(location)) => location,
                        _ => Location {
                            document: doc.clone(),
                            top: 0,
                            scale: 1,
                        },
                    },
                    navigation::DetailRoute::Open { .. } => Location {
                        document: doc.clone(),
                        top: 0,
                        scale: 1,
                    },
                };
                Some(untracked(|| {
                    page(shell, source, nav, grid_link, Some(saved))
                }))
            }))
            .child(when(activated, || {
                view()
                    .absolute()
                    .top_0()
                    .right_0()
                    .size(px(20.))
                    .test_id("post-selected")
                    .child(text("✓"))
            }))
    })
}

#[test]
fn focus_outline_font_gallery_and_pop() -> Result<(), String> {
    let private = tempfile::tempdir().map_err(|_| "temporary storage")?;
    let root = windowed_root::<Fixture>()
        .app_id("io.github.giligili.fixture")
        .capabilities_json(
            r#"{"host":["giligili.environment","giligili.getEnvironment","giligili.key","giligili.codecs","giligili.fullscreen"]}"#,
        );
    let mut cfg = EngineConfig::new(root);
    cfg.environment.os = Os::Android;
    cfg.viewport = Size {
        width: px(960.),
        height: px(540.),
    };
    let dir = private.path();
    cfg.support_dir = Some(dir.join("runtime"));
    cfg.data_dir = Some(dir.join("state"));
    let start = json!({"tv":true,"secure_storage":false,"files":crate::fixture_storage().join("files"),"cache":crate::fixture_storage().join("cache")});
    cfg.host.send("giligili.environment", start)?;
    // A retained surface may hear more than one host attach. Only the
    // first launch should configure the private roots.
    cfg.host.send("giligili.environment", json!(null))?;
    cfg.host.handle("giligili.codecs", move |call| {
        call.resolve(json!(["video/avc"]))
    });
    let mut ui = Headless::start(cfg).map_err(|e| e.to_string())?;
    ui.first_render()?;
    ui.wait_for("id:article-body")?;
    let keys = |ui: &mut Headless, steps: &str| -> Result<(), String> {
        for word in steps.split_ascii_whitespace() {
            ui.send_host_event("giligili.key", json!(word))?;
        }
        Ok(())
    };
    ui.wait_for("id:article-image-1")?;
    ui.press("id:article-image-1")?;
    ui.wait_for("text:2 / 2").map_err(|_| "touch image")?;
    ui.back()?;
    ui.wait_for("id:article-image-1")?;
    assert!(
        !ui.screen()
            .accessibility_state("id:article-image-1")?
            .selected
    );
    keys(&mut ui, "ok")?;
    ui.wait_for("text:2 / 2").map_err(|_| "remote image")?;
    keys(&mut ui, "back")?;
    assert!(
        ui.screen()
            .accessibility_state("id:article-image-1")?
            .selected
    );
    keys(&mut ui, "tab ok")?;
    ui.wait_for("text:正文字号")?;
    keys(&mut ui, "down ok menu")?;
    ui.wait_for("text:目录与链接")?;
    keys(&mut ui, "down down ok")?;
    ui.wait_for("id:gallery")?;
    ui.wait_for("text:1 / 2")?;
    keys(&mut ui, "right")?;
    ui.wait_for("text:2 / 2")?;
    keys(&mut ui, "back menu down down down ok")?;
    ui.wait_for(&format!("text:{}", "段落 60。".repeat(12)))?;
    assert!(ui.screen().accessibility_state("id:post-media-0")?.selected);
    assert!(ui.screen().id("id:post-selected").is_err());
    keys(&mut ui, "ok")?;
    ui.wait_for("id:post-selected")?;
    ui.wait_for(&format!("text:{}", "段落 60。".repeat(12)))?;
    keys(&mut ui, "menu down ok")?;
    ui.wait_for(&format!("text:{}", "段落 60。".repeat(12)))?;
    keys(&mut ui, "back")?;
    assert!(ui.screen().id("id:article-body").is_err());
    Ok(())
}

#[test]
fn visible_image_keeps_original_number_and_video_shortcut() {
    let mut blocks = vec![
        Block::Rule,
        Block::Image(1),
        Block::Image(5),
        Block::Rule,
        Block::Rule,
    ];
    assert_eq!(visible_media(&blocks, 0, 0), None);
    assert_eq!(visible_media(&blocks, 1, 5), Some(Inline::Picture(5)));
    assert_eq!(visible_media(&blocks, 0, 2), Some(Inline::Picture(1)));
    blocks.push(Block::Media {
        reference: 4,
        cover: None,
    });
    assert_eq!(visible_media(&blocks, 1, 6), Some(Inline::Link(4)));
    assert_eq!(visible_media(&blocks, 9, usize::MAX), None);
}
