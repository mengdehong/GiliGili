use std::sync::OnceLock;

use nsh_core::{
    ApproxTextEngine, Core, EventKind, Measurement,
    element::{EngineContext, Root, watch_measure},
    prelude::*,
};

use crate::RelatedStatus;

#[derive(Clone, Copy)]
enum State {
    Loading(bool),
    Caption,
    Panel(bool),
}

struct Sample {
    state: State,
    scale: f32,
    parts: [OnceLock<Measurement>; 3],
    retry: OnceLock<u32>,
}

#[component]
fn StatusFixture() -> impl IntoElement {
    let Some(sample) = engine_context::<Sample>() else {
        return view();
    };
    let part = |index: usize| {
        let target = element_ref();
        let sample = sample.clone();
        watch_measure(
            move || target.node(),
            move |measurement, _| {
                let _ = sample.parts[index].set(*measurement);
                if index == 2
                    && let Some(id) = target.node()
                {
                    let _ = sample.retry.set(id);
                }
            },
        );
        target
    };
    let style = RelatedStatus {
        scale: sample.scale,
        ink: rgb(0),
        muted: rgb(0x555555),
        meta: rgb(0x888888),
        wallpaper: false,
    };
    let status = match sample.state {
        State::Loading(season) => style.loading(1, season, rgb(0xcccccc), rgb(0).opacity(0.06)),
        State::Caption => style.empty(),
        State::Panel(retry) => style.panel(
            view().size_full().element_ref(&part(1)),
            if retry {
                RelatedStatus::FAILED
            } else {
                RelatedStatus::EMPTY
            },
            retry.then(|| "网络错误".to_owned()),
            retry.then(|| {
                view()
                    .w(px(64.))
                    .h(px(28.))
                    .element_ref(&part(2))
                    .on_press(|| {})
            }),
        ),
    };
    view().w_full().child(status.element_ref(&part(0)))
}

fn measure(state: State, scale: f32) -> Result<[Option<Measurement>; 3], &'static str> {
    let context = EngineContext::default().with(Sample {
        state,
        scale,
        parts: Default::default(),
        retry: OnceLock::new(),
    });
    let _entered = context.enter();
    let mut core = Core::new(
        ApproxTextEngine,
        Size {
            width: px(400.),
            height: px(480.),
        },
    );
    core.mount_root(&Root::of::<StatusFixture>());
    assert!(core.commit().is_some());
    let sample = context.get::<Sample>().ok_or("missing status sample")?;
    assert_eq!(
        sample
            .retry
            .get()
            .is_some_and(|&id| core.listens(id, EventKind::Press)),
        matches!(state, State::Panel(true))
    );
    Ok(sample.parts.each_ref().map(|part| part.get().copied()))
}

#[test]
fn loading_uses_the_cover_height_and_both_insets() -> Result<(), &'static str> {
    for scale in [1., 2.] {
        for (season, height) in [(false, 61.), (true, 71.)] {
            let [row, _, _] = measure(State::Loading(season), scale)?;
            let size = row.ok_or("missing loading row")?.frame.size;
            assert_eq!(size.width, px(400.));
            assert_eq!(size.height, px(height * scale));
        }
    }
    Ok(())
}

#[test]
fn empty_caption_stays_inline_and_panel_centers_the_retry_control() -> Result<(), &'static str> {
    let [caption, _, _] = measure(State::Caption, 1.)?;
    let height = caption.ok_or("missing caption")?.frame.size.height;
    assert!(height > px(0.) && height < px(32.));
    for retry in [false, true] {
        let [panel, icon, action] = measure(State::Panel(retry), 1.)?;
        let panel = panel.ok_or("missing panel")?;
        let icon = icon.ok_or("missing icon")?;
        assert_eq!(panel.frame.size.height, px(192.));
        assert_eq!(
            icon.frame.size,
            Size {
                width: px(24.),
                height: px(24.)
            }
        );
        assert_eq!(icon.page.x, px(188.));
        if retry {
            let action = action.ok_or("missing retry")?;
            assert_eq!(action.page.x, px(168.));
            assert_eq!(action.frame.size.height, px(28.));
            assert_eq!(action.page.y + px(28.), px(192.) - icon.page.y);
        } else {
            assert!(action.is_none());
        }
    }
    Ok(())
}

#[derive(Default)]
struct MobileSample {
    icon: OnceLock<u32>,
    action: OnceLock<u32>,
}

#[component]
fn MobileNoticeFixture() -> impl IntoElement {
    let Some(sample) = engine_context::<MobileSample>() else {
        return view();
    };
    let icon = element_ref();
    let action = element_ref();
    watch_measure(move || icon.node(), {
        let sample = sample.clone();
        move |_, _| {
            if let Some(id) = icon.node() {
                let _ = sample.icon.set(id);
            }
        }
    });
    watch_measure(
        move || action.node(),
        move |_, _| {
            if let Some(id) = action.node() {
                let _ = sample.action.set(id);
            }
        },
    );
    let expanded = signal(false);
    let panel = crate::notice_panel(
        move || view().size(px(24.)).element_ref(&icon),
        move || {
            if expanded.get() {
                "第一行\n第二行"
            } else {
                "第一行"
            }
        },
        None,
        [rgb(0), rgb(0x777777)],
        || [16., 14.],
    );
    view().size_full().child(
        panel.child(
            view()
                .w(px(56.))
                .h(px(24.))
                .element_ref(&action)
                .on_press(move || expanded.set(true)),
        ),
    )
}

#[test]
fn mobile_notice_reacts_to_available_height_and_title_without_replacing_the_action()
-> Result<(), &'static str> {
    use nsh_core::{EventPayload, element::JsEvent};

    let context = EngineContext::default().with(MobileSample::default());
    let _entered = context.enter();
    let viewport = |height| Size {
        width: px(320.),
        height: px(height),
    };
    let mut core = Core::new(ApproxTextEngine, viewport(127.));
    core.mount_root(&Root::of::<MobileNoticeFixture>());
    let sample = context
        .get::<MobileSample>()
        .ok_or("missing mobile sample")?;
    for height in [127., 128., 240., 96.] {
        core.set_viewport(viewport(height));
        core.commit();
        let mut events = Vec::new();
        core.take_events(&mut events);
        for event in events {
            match event {
                JsEvent::Event(id, kind, payload) => {
                    core.component_event(id, kind, &payload);
                }
                JsEvent::LayoutListener {
                    host,
                    id,
                    listener,
                    frame,
                } => {
                    core.component_layout(host, id, &listener, frame);
                }
                _ => {}
            }
        }
        core.commit();
        let icon = sample.icon.get().and_then(|id| core.measure(*id));
        assert_eq!(icon.is_some(), height >= 128., "height {height}");
        let id = *sample.action.get().ok_or("missing mobile action")?;
        assert!(core.listens(id, EventKind::Press));
        let action = core.measure(id).ok_or("missing mobile action bounds")?;
        assert_eq!(action.page.x, px(132.));
        if height == 240. {
            core.component_event(id, EventKind::Press, &EventPayload::None);
            core.commit();
            let updated = core.measure(id).ok_or("lost action after title change")?;
            assert!(updated.page.y > action.page.y);
        }
    }
    Ok(())
}
