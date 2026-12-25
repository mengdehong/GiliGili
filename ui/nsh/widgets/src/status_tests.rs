use std::sync::OnceLock;

use nsh_core::{
    ApproxTextEngine, Core, EventKind,
    element::{EngineContext, Root, watch_measure},
    prelude::*,
};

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
    let panel = crate::status::notice_panel(
        move || view().size(px(24.)).element_ref(&icon),
        move || {
            if expanded.get() {
                "第一行\n第二行"
            } else {
                "第一行"
            }
        },
        None,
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
