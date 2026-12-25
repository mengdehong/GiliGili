use std::sync::OnceLock;

use nsh_core::{
    ApproxTextEngine, Core, Measurement,
    element::{EngineContext, Environment, Root, watch_measure},
    prelude::*,
};

use crate::RelatedStyle;

#[derive(Clone, Copy, Debug)]
enum Layout {
    Sidebar,
    Compact,
    List,
    Tile,
    Video(&'static str, &'static str),
    Season(Option<&'static str>, bool),
}

struct Sample {
    layout: Layout,
    parts: [OnceLock<Measurement>; 4],
}

#[component]
fn RelatedFixture() -> impl IntoElement {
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
            },
        );
        target
    };
    let cover = view().h(px(54.)).flex_none().element_ref(&part(0));
    let (title, subtitle) = match sample.layout {
        Layout::Video(title, owner) => (title, Some(owner)),
        Layout::Season(subtitle, _) => ("同名", subtitle),
        _ => ("标题", Some("作者")),
    };
    let title = text(title).element_ref(&part(1));
    let subtitle = text(subtitle.unwrap_or_default()).element_ref(&part(2));
    let colors = [rgb(0), rgb(0x555555)];
    match sample.layout {
        Layout::Video(..) | Layout::Season(..) => {
            let cover = if matches!(sample.layout, Layout::Video(..)) {
                cover.w(px(96.))
            } else {
                cover.w(px(48.)).h(px(64.))
            };
            RelatedStyle::desktop(0, 0x555555, 1.).row_with_labels(
                cover,
                title.font_weight(FontWeight::MEDIUM),
                (!matches!(sample.layout, Layout::Season(None, _))).then_some(subtitle),
                matches!(sample.layout, Layout::Season(_, true))
                    .then(|| view().h(px(22.)).element_ref(&part(3))),
            )
        }
        Layout::Sidebar => RelatedStyle {
            scale: 1.,
            ink: colors[0],
            meta: colors[1],
            gap: 12.,
            inset: 4.,
            menu: 30.,
            owner_size: 12.,
        }
        .row_with_labels(cover.w(px(96.)), title, Some(subtitle), None::<View>),
        Layout::Tile => RelatedStyle::tile(cover.w_full(), title, subtitle, colors, 8., [15., 13.]),
        layout => RelatedStyle::mobile_row(
            cover.w(px(96.)),
            title,
            subtitle,
            matches!(layout, Layout::Compact).then(|| text("42 播放").element_ref(&part(3))),
            colors,
            12.,
            || [18., 15.],
        ),
    }
}

fn measure(layout: Layout) -> Result<std::sync::Arc<Sample>, &'static str> {
    let context = EngineContext::default().with(Sample {
        layout,
        parts: Default::default(),
    });
    let _entered = context.enter();
    let mut core = Core::new(
        ApproxTextEngine,
        Size {
            width: px(320.),
            height: px(240.),
        },
    );
    core.set_environment(Environment {
        pixel_ratio: 4.,
        ..Default::default()
    });
    core.mount_root(&Root::of::<RelatedFixture>());
    assert!(core.commit().is_some());
    let sample = context.get::<Sample>().ok_or("missing related sample")?;
    Ok(sample)
}

#[test]
fn related_cards_keep_the_cover_text_and_menu_in_their_respective_columns()
-> Result<(), &'static str> {
    for (layout, inset, gap, menu) in [
        (Layout::Compact, 12., 10., 24.),
        (Layout::List, 6., 12., 0.),
        (Layout::Tile, 6., 8., 0.),
        (Layout::Sidebar, 4., 12., 30.),
    ] {
        let sample = measure(layout)?;
        let [cover, title, subtitle, stats] = sample.parts.each_ref().map(OnceLock::get);
        let (Some(cover), Some(title), Some(subtitle)) = (cover, title, subtitle) else {
            return Err("missing related content");
        };
        assert_eq!(cover.page.x, px(inset), "{layout:?}");
        if matches!(layout, Layout::Tile) {
            assert_eq!(cover.frame.size.width, px(320. - 2. * inset));
            assert_eq!(title.page.x, cover.page.x);
            assert_eq!(
                title.page.y,
                cover.page.y + cover.frame.size.height + px(gap)
            );
        } else {
            assert_eq!(title.page.x, px(inset + 96. + gap));
        }
        assert_eq!(subtitle.page.x, title.page.x);
        assert_eq!(subtitle.frame.size.width, title.frame.size.width - px(menu));
        assert_eq!(stats.is_some(), matches!(layout, Layout::Compact));
        if let Some(stats) = stats {
            assert_eq!(title.frame.size.height, px(19.));
            assert_eq!(
                stats.page.y,
                subtitle.page.y + subtitle.frame.size.height + px(3.)
            );
            assert_eq!(stats.frame.size.width, subtitle.frame.size.width);
        }
    }
    Ok(())
}

#[test]
fn desktop_related_rows_keep_video_and_season_geometry() -> Result<(), &'static str> {
    for layout in [
        Layout::Video("同名", "甲"),
        Layout::Video("同名", "乙"),
        Layout::Video("", "空标题"),
        Layout::Video("  原样  ", ""),
        Layout::Video("分行\n换行 🎬\n第三行", "ترحيب"),
        Layout::Season(None, false),
        Layout::Season(None, true),
        Layout::Season(Some(""), false),
        Layout::Season(Some(""), true),
        Layout::Season(Some("全 12 集"), false),
        Layout::Season(Some("日本 · 冒险"), true),
    ] {
        let sample = measure(layout)?;
        let [cover, title, subtitle, details] = sample.parts.each_ref().map(OnceLock::get);
        let cover = cover.ok_or("missing cover")?;
        let title = title.ok_or("missing title")?;
        let (width, height) = match layout {
            Layout::Video(..) => (96., 54.),
            _ => (48., 64.),
        };
        assert_eq!(cover.page.x, px(3.5));
        assert_eq!(
            cover.frame.size,
            Size {
                width: px(width),
                height: px(height)
            }
        );
        assert_eq!(title.page.x, px(3.5 + width + 10.5));
        assert!(title.frame.size.height <= px(44.));
        if matches!(layout, Layout::Video(s, _) if s.contains('\n')) {
            assert_eq!(title.frame.size.height, px(44.));
        }
        assert_eq!(
            subtitle.is_some(),
            !matches!(layout, Layout::Season(None, _))
        );
        assert_eq!(details.is_some(), matches!(layout, Layout::Season(_, true)));
        let mut previous = title;
        for part in [subtitle, details].into_iter().flatten() {
            assert_eq!(part.page.x, title.page.x);
            assert_eq!(
                part.page.y,
                previous.page.y + previous.frame.size.height + px(3.5)
            );
            previous = part;
        }
    }
    Ok(())
}
