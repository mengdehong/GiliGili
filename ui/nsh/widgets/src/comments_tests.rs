use crate::{
    comments::*,
    composer, emote_picker,
    rich_text::{self, Run},
    tokens::ControlStyle,
};
use nsh_core::{
    ApproxTextEngine, Core, EventKind, EventPayload, MountBatch, MountItem, element::Root,
    prelude::*,
};

#[test]
fn topic_and_article_boundaries_keep_surrounding_text() {
    let runs = rich_text::references("看 #Rust# cv42 cv0 acv12 cv3a", |s| Some(s.to_owned()));
    assert_eq!(
        runs.iter().filter_map(Run::action).collect::<Vec<_>>(),
        ["#Rust#", "cv42"]
    );
    assert_eq!(
        runs.iter().map(Run::label).collect::<String>(),
        "看 #Rust# cv42 cv0 acv12 cv3a"
    );
}

#[test]
fn attachments_fit_without_dividing_by_zero() {
    assert_eq!(thumbnail_size(false, None, 76.), (76., 76.));
    assert_eq!(thumbnail_size(true, Some((0, 0)), 76.), (156., 156.));
    assert_eq!(thumbnail_size(true, Some((4, 1)), 76.).0, 192.);
}

#[test]
fn composer_rejects_stale_or_empty_submissions() {
    assert!(!composer::can_send(" ", false, false));
    assert!(composer::can_send("", true, false));
    assert!(!composer::can_send("hello", false, true));
    assert!(!composer::can_send(&"字".repeat(1001), false, false));
    assert_eq!(composer::reply_address(Some((7, 9)), Some(7)), Some((7, 9)));
    assert_eq!(composer::reply_address(None, Some(7)), Some((7, 7)));
    assert_eq!(composer::reply_address(None, None::<u32>), None);
}

#[component]
fn Fixture() -> impl IntoElement {
    let ctx = computed(ControlStyle::default);
    let event = signal(String::new());
    let draft = composer::Draft::new();
    let target = signal(Some("Ada".to_owned()));
    let runs = vec![
        Run::Plain("你好".into()),
        Run::Emote {
            source: "https://example.org/a".into(),
            label: "[赞]".into(),
            large: false,
        },
        Run::link("1:30", 90u64),
    ];
    let body = rich_text::paragraph(runs, 14., true, move |seconds| {
        event.set(seconds.to_string())
    });
    let card = Card::new("7", "Ada", body)
        .action(Action::Like, "1", false)
        .action(Action::Reply, "回复", false)
        .replies("查看回复", vec![text("一条预览")]);
    view()
        .w_full()
        .child(text(move || event.get()))
        .child(card.render(
            ctx,
            || false,
            |_| false,
            move |a| event.set(format!("{a:?}")),
        ))
        .child(composer::Composer::new(draft, "写回复…").render(
            move || target.get(),
            || false,
            move |e| match e {
                composer::Event::CancelReply => target.set(None),
                composer::Event::Submit(value) => event.set(value),
                _ => {}
            },
        ))
        .child(emote_picker::picker(
            &[
                emote_picker::Pack {
                    name: "默认".into(),
                    cover: None,
                },
                emote_picker::Pack {
                    name: "其他".into(),
                    cover: None,
                },
            ],
            0,
            vec![emote_picker::Choice::Text("^_^".into())],
            false,
            move |selection| event.set(format!("{selection:?}")),
        ))
}

fn control(batch: &MountBatch, name: &str) -> Result<u32, String> {
    batch
        .items
        .iter()
        .find_map(|item| match item {
            MountItem::ViewProps { id, props }
                if props.accessibility.label.as_deref() == Some(name)
                    || props.test_id.as_deref() == Some(name) =>
            {
                Some(*id)
            }
            _ => None,
        })
        .ok_or_else(|| name.to_owned())
}

#[test]
fn rich_body_actions_previews_draft_and_picker_are_interactive() -> Result<(), String> {
    let mut core = Core::new(
        ApproxTextEngine,
        Size {
            width: px(320.),
            height: px(900.),
        },
    );
    core.mount_root(&Root::of::<Fixture>());
    let batch = core.commit().ok_or("empty fixture")?;
    assert!(
        batch
            .items
            .iter()
            .any(|item| matches!(item,MountItem::Text{text,..} if text.text=="你好\u{fffc}1:30"))
    );
    let link = batch
        .items
        .iter()
        .find_map(|item| match item {
            MountItem::Text { text, .. } => text.links.first().map(|l| l.node),
            _ => None,
        })
        .ok_or("missing seek link")?;
    core.component_event(link, EventKind::Press, &EventPayload::None);
    assert!(
        core.commit()
            .ok_or("seek")?
            .items
            .iter()
            .any(|item| matches!(item,MountItem::Text{text,..} if text.text=="90"))
    );
    let field = control(&batch, "comment-input")?;
    let send = control(&batch, "comment-send")?;
    core.component_event(
        field,
        EventKind::ChangeText,
        &EventPayload::Text {
            text: "你好".to_owned(),
            count: 1,
        },
    );
    let _ = core.commit();
    core.component_event(send, EventKind::Press, &EventPayload::None);
    assert!(
        core.commit()
            .ok_or("submit")?
            .items
            .iter()
            .any(|item| matches!(item,MountItem::Text{text,..} if text.text=="你好"))
    );
    control(&batch, "[赞]")?;
    let like = control(&batch, "comment-like-7")?;
    let replies = control(&batch, "comment-thread-7")?;
    let frame = |node| {
        batch
            .items
            .iter()
            .find_map(|item| match item {
                MountItem::Frame { id, frame } if *id == node => Some(*frame),
                _ => None,
            })
            .ok_or("frame")
    };
    assert!(frame(like)?.size.height.0 > 0. && frame(replies)?.size.width.0 < 320.);
    for (name, result) in [
        ("comment-like-7", "Like"),
        ("comment-thread-7", "Thread"),
        ("其他", "Pack(1)"),
        ("^_^", "Item(0)"),
    ] {
        core.component_event(
            control(&batch, name)?,
            EventKind::Press,
            &EventPayload::None,
        );
        assert!(
            core.commit()
                .ok_or(name)?
                .items
                .iter()
                .any(|item| matches!(item,MountItem::Text{text,..} if text.text==result)),
            "{name}"
        );
    }
    core.component_event(
        control(&batch, "取消回复")?,
        EventKind::Press,
        &EventPayload::None,
    );
    assert!(core.commit().is_some());
    Ok(())
}
