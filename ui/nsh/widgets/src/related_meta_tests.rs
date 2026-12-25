use std::sync::OnceLock;

use nsh_core::{
    ApproxTextEngine, Core,
    element::{EngineContext, Root, watch_measure},
    prelude::*,
};

use crate::RelatedMeta;

type Rows = [OnceLock<u32>; 4];

#[component]
fn Fixture() -> impl IntoElement {
    let Some(rows) = engine_context::<Rows>() else {
        return view();
    };
    let style = RelatedMeta {
        scale: engine_context::<f32>().as_deref().copied().unwrap_or(1.),
        badge_fill: rgb(0x23252a).opacity(0.6),
        badge_ink: rgb(0xa8aaaf),
        meta: rgb(0x878990),
        medium: true,
    };
    let contents = [
        (None, None),
        (Some("独家"), None),
        (None, Some("9.5 分 · 1200 万播放")),
        (Some("会员"), Some("8.9 分 · 132.4 万追看")),
    ];
    view().children(
        contents
            .into_iter()
            .enumerate()
            .map(|(index, (badge, meta))| {
                let target = element_ref();
                let rows = rows.clone();
                watch_measure(
                    move || target.node(),
                    move |_, _| {
                        if let Some(id) = target.node() {
                            let _ = rows[index].set(id);
                        }
                    },
                );
                view().w_full().element_ref(&target).children(style.row(
                    index,
                    badge.map(str::to_owned),
                    meta.map(str::to_owned),
                ))
            }),
    )
}

#[test]
fn related_details_reserve_only_one_scaled_line_even_in_a_narrow_column() {
    for (width, scale) in [(240., 1.), (90., 1.5)] {
        let context = EngineContext::default().with(Rows::default()).with(scale);
        let _entered = context.enter();
        let mut core = Core::new(
            ApproxTextEngine,
            Size {
                width: px(width),
                height: px(240.),
            },
        );
        core.mount_root(&Root::of::<Fixture>());
        assert!(core.commit().is_some());
        let rows = context.get::<Rows>().unwrap_or_default();
        let sizes = rows
            .iter()
            .filter_map(OnceLock::get)
            .filter_map(|&id| core.measure(id))
            .map(|row| row.frame.size)
            .collect::<Vec<_>>();
        assert_eq!(
            sizes,
            [0., 18., 22., 22.].map(|height| Size {
                width: px(width),
                height: px(height * scale)
            })
        );
    }
}
