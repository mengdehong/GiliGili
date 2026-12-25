use nsh_core::prelude::*;

#[derive(Clone, Copy)]
pub struct FinishedMetrics {
    pub sidebar_inset: f32,
    pub card_width: f32,
    pub cover_height: f32,
    pub gap: f32,
    pub padding: [f32; 2],
    pub menu: f32,
    pub header_size: f32,
    pub title_size: f32,
    pub title_height: f32,
    pub title_line: f32,
    pub meta_size: f32,
    pub meta_line: f32,
}

#[derive(Clone, Copy)]
pub enum FinishedPanel {
    Desktop(FinishedMetrics),
    Mobile {
        card_width: f32,
        gap: f32,
        hover: Rgba,
    },
}

impl FinishedPanel {
    pub const HEADING: &'static str = "相关推荐";
    pub const REPLAY: &'static str = "重播";

    pub fn play_label(title: &str) -> String {
        format!("播放 {title}")
    }

    const OVERLAY: Rgba = Rgba { a: 0.78, ..rgb(0) };
    const FILL: Rgba = Rgba {
        a: 0.78,
        ..rgb(0x121418)
    };
    const HOVER: Rgba = Rgba {
        a: 0.88,
        ..rgb(0x1e2128)
    };
    const BORDER: Rgba = Rgba {
        a: 0.08,
        ..rgb(0xffffff)
    };
    const HOVER_BORDER: Rgba = Rgba {
        a: 0.22,
        ..rgb(0xffffff)
    };
    const FOCUS_BORDER: Rgba = Rgba {
        a: 0.7,
        ..rgb(0xffffff)
    };

    pub fn desktop_colors() -> [Rgba; 6] {
        [
            Self::OVERLAY,
            Self::FILL,
            Self::HOVER,
            Self::BORDER,
            Self::HOVER_BORDER,
            Self::FOCUS_BORDER,
        ]
    }

    pub fn desktop(metrics: FinishedMetrics) -> Self {
        Self::Desktop(metrics)
    }

    pub fn render(self, replay: impl Interactive, cards: Vec<View>) -> View {
        let (inset, overlay_color, header_size, gap) = match self {
            Self::Desktop(m) => (m.sidebar_inset, Self::OVERLAY, m.header_size, m.gap),
            Self::Mobile { gap, .. } => (0., rgb(0).opacity(0.68), 14., gap),
        };
        let overlay = view()
            .absolute()
            .inset_0()
            .pr(px(inset))
            .when(matches!(self, Self::Mobile { .. }), |v| {
                v.pointer_events(PointerEvents::BoxNone)
            })
            .bg(overlay_color)
            .items_center()
            .justify_center();
        let panel = view().test_id("finished-panel");
        let replay = replay.test_id("playback-replay");
        if cards.is_empty() {
            return overlay.child(panel.child(replay));
        }
        let heading = text(Self::HEADING)
            .test_id("finished-heading")
            .number_of_lines(1)
            .text_size(px(header_size))
            .text_color(rgb(0xffffff))
            .when(matches!(self, Self::Desktop(_)), |t| {
                t.font_weight(FontWeight::MEDIUM)
            });
        overlay.child(
            panel
                .gap(px(gap))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(heading)
                        .child(replay),
                )
                .child(view().flex_row().gap(px(gap)).children(cards)),
        )
    }

    pub fn card(
        self,
        index: usize,
        title: impl IntoReactive<SharedString>,
        metadata: impl IntoReactive<SharedString>,
        cover: impl Interactive + Styled,
        input: Option<impl IntoElement + Styled>,
    ) -> View {
        let title = title.into_reactive();
        let label = match self {
            Self::Desktop(_) => title.clone().map(|title| Self::play_label(&title).into()),
            Self::Mobile { .. } => title.clone(),
        };
        let card = view().test_id(&format!("finished-related-{index}"));
        let card = if input.is_some() {
            card.accessibility_elements_hidden(true)
        } else {
            card.role(AccessibilityRole::Button).label(label)
        };
        let cover = cover.test_id(&format!("finished-cover-{index}")).w_full();
        let title = text(title)
            .test_id(&format!("finished-title-{index}"))
            .number_of_lines(2)
            .text_color(rgb(0xffffff));
        let metadata = text(metadata)
            .test_id(&format!("finished-meta-{index}"))
            .number_of_lines(1);
        let (card, cover, caption, title, metadata) = match self {
            Self::Desktop(m) => (
                card.w(px(m.card_width))
                    .flex_none()
                    .rounded(px(6.))
                    .border_1()
                    .border_color(Self::BORDER)
                    .bg(Self::FILL)
                    .overflow_hidden()
                    .cursor_pointer()
                    .hover(|v| v.bg(Self::HOVER).border_color(Self::HOVER_BORDER))
                    .focus(|v| v.border_color(Self::FOCUS_BORDER)),
                cover.h(px(m.cover_height)).flex_none(),
                view().px(px(m.padding[0])).py(px(m.padding[1])),
                title
                    .h(px(m.title_height))
                    .text_size(px(m.title_size))
                    .line_height(px(m.title_line)),
                metadata
                    .h(px(m.meta_line))
                    .mr(px(m.menu))
                    .line_height(px(m.meta_line))
                    .text_size(px(m.meta_size))
                    .text_color(rgb(0xffffff))
                    .opacity(0.66),
            ),
            Self::Mobile {
                card_width, hover, ..
            } => (
                card.w(px(card_width)).gap(px(3.)).hover(|v| v.bg(hover)),
                cover,
                view().gap(px(3.)),
                title.text_size(px(13.)),
                metadata.text_size(px(12.)).text_color(rgb(0xcccccc)),
            ),
        };
        card.child(cover)
            .child(caption.child(title).child(metadata))
            .children(input.map(|layer| {
                layer
                    .absolute()
                    .top(px(-1.))
                    .left(px(-1.))
                    .right(px(-1.))
                    .bottom(px(-1.))
            }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::OnceLock;

    type Controls = Vec<OnceLock<u32>>;

    #[component]
    fn Fixture() -> impl IntoElement {
        let Some(controls) = engine_context::<Controls>() else {
            return view();
        };
        let control = |index: usize| {
            let target = element_ref();
            let controls = controls.clone();
            nsh_core::element::watch_measure(
                move || target.node(),
                move |_, _| {
                    if let Some(id) = target.node() {
                        let _ = controls[index].set(id);
                    }
                },
            );
            target
        };
        let panel = FinishedPanel::desktop(FinishedMetrics {
            sidebar_inset: 80.,
            card_width: 160.,
            cover_height: 90.,
            gap: 10.,
            padding: [7., 4.],
            menu: 20.,
            header_size: 13.,
            title_size: 13.,
            title_height: 36.,
            title_line: 18.,
            meta_size: 11.,
            meta_line: 16.,
        });
        let replay = view()
            .w(px(60.))
            .h(px(32.))
            .element_ref(&control(0))
            .on_press(|| {});
        let cards = (0..controls.len() - 1)
            .map(|index| {
                panel
                    .card(
                        index,
                        format!("标题 {index}"),
                        "作者".to_owned(),
                        view(),
                        None::<View>,
                    )
                    .element_ref(&control(index + 1))
                    .on_press(|| {})
            })
            .collect();
        panel.render(replay, cards)
    }

    #[test]
    fn finished_panel_centers_replay_or_the_complete_row_before_the_sidebar() {
        use nsh_core::{
            ApproxTextEngine, Core, EventKind,
            element::{EngineContext, Root},
        };

        for count in 0..=3usize {
            let context = EngineContext::default()
                .with((0..=count).map(|_| OnceLock::new()).collect::<Controls>());
            let _entered = context.enter();
            let mut core = Core::new(
                ApproxTextEngine,
                Size {
                    width: px(800.),
                    height: px(480.),
                },
            );
            core.mount_root(&Root::of::<Fixture>());
            assert!(core.commit().is_some());
            let ids = context.get::<Controls>().unwrap_or_default();
            let controls = ids
                .iter()
                .filter_map(OnceLock::get)
                .copied()
                .filter(|&id| core.listens(id, EventKind::Press))
                .filter_map(|id| core.measure(id))
                .collect::<Vec<_>>();
            assert_eq!(controls.len(), count + 1);
            let replay = &controls[0];
            if count == 0 {
                assert_eq!(replay.page, point(px(330.), px(224.)));
                continue;
            }
            let width = 170. * count as f32 - 10.;
            assert_eq!(replay.page, point(px(360. + width / 2. - 60.), px(143.)));
            for (index, card) in controls[1..].iter().enumerate() {
                assert_eq!(
                    card.frame.size,
                    Size {
                        width: px(160.),
                        height: px(152.)
                    }
                );
                assert_eq!(
                    card.page,
                    point(px(360. - width / 2. + 170. * index as f32), px(185.))
                );
            }
        }
    }
}
