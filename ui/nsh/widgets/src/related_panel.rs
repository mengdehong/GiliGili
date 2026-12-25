use crate::{RelatedMeta, RelatedStyle};
use nsh_core::prelude::*;

#[derive(Clone, Copy)]
pub struct RelatedPanel {
    pub style: RelatedStyle,
    pub title_weight: FontWeight,
    pub heading: [f32; 2],
    pub accent: Rgba,
    pub hover: Rgba,
    pub metadata: RelatedMeta,
    pub columns: usize,
}

pub enum RelatedCard {
    Video {
        title: String,
        owner: String,
    },
    Season {
        title: String,
        subtitle: Option<String>,
        badge: Option<String>,
        metadata: Option<String>,
    },
}

impl RelatedPanel {
    pub const HEADING: &'static str = "相关推荐";

    pub fn render(self, heading: bool, shortcut: Option<impl IntoElement>, body: View) -> View {
        let scale = self.style.scale;
        view()
            .w_full()
            .flex_none()
            .gap(px(7. * scale))
            .children(heading.then(|| {
                view()
                    .w_full()
                    .flex_none()
                    .child(
                        text(Self::HEADING)
                            .test_id("related-heading")
                            .text_size(px(self.heading[0]))
                            .line_height(px(self.heading[1]))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(self.style.ink),
                    )
                    .children(shortcut)
            }))
            .child(body)
    }

    pub fn items(self, count: usize, item: impl Fn(usize) -> View) -> View {
        let columns = self.columns.max(1);
        let gap = px(7. * self.style.scale);
        let body = view().w_full().flex_none().gap(gap);
        if columns == 1 {
            body.children((0..count).map(item))
        } else {
            body.children((0..count).step_by(columns).map(|first| {
                view().flex_row().w_full().flex_none().gap(gap).children(
                    (first..first + columns).map(|i| {
                        view()
                            .flex_1()
                            .min_w_0()
                            .children((i < count).then(|| item(i)))
                    }),
                )
            }))
        }
    }

    pub fn selected_fill(self) -> Rgba {
        self.accent.opacity(0.12)
    }

    pub fn card(
        self,
        index: usize,
        item: RelatedCard,
        selected: impl IntoReactive<bool>,
        cover: impl Interactive + Styled,
        actions: impl Interactive + Styled,
    ) -> View {
        let scale = self.style.scale;
        let video = matches!(item, RelatedCard::Video { .. });
        let (title, subtitle, width, height, details) = match item {
            RelatedCard::Video { title, owner } => (title, Some(owner), 96., 54., None),
            RelatedCard::Season {
                title,
                subtitle,
                badge,
                metadata,
            } => (
                title,
                subtitle,
                48.,
                64.,
                self.metadata.row(index, badge, metadata),
            ),
        };
        let title = text(title)
            .test_id(&format!("related-title-{index}"))
            .font_weight(self.title_weight);
        let subtitle = subtitle.map(|label| {
            text(label)
                .test_id(&format!("related-subtitle-{index}"))
                .tabular_nums()
                .when(self.metadata.medium, |label| {
                    label.font_weight(FontWeight::MEDIUM)
                })
        });
        let cover = cover
            .test_id(&format!("related-cover-{index}"))
            .w(px(width * scale))
            .h(px(height * scale))
            .flex_none();
        let body = self
            .style
            .row_with_labels(cover, title, subtitle, details)
            .overflow_hidden()
            .test_id(&format!("related-{index}"))
            .when(video, |row| row.pr(px(38. * scale)))
            .accessibility_elements_hidden(true)
            .pointer_events(PointerEvents::None);
        let selected = selected.into_reactive();
        view()
            .w_full()
            .flex_none()
            .rounded(px(5.25 * scale))
            .border_1()
            .border_color(selected.clone().map(move |on| {
                AdaptiveColor::from(if on {
                    self.accent
                } else {
                    self.accent.opacity(0.)
                })
            }))
            .bg(selected.map(move |on| {
                AdaptiveColor::from(if on {
                    self.selected_fill()
                } else {
                    self.accent.opacity(0.)
                })
            }))
            .hover(|row| row.bg(self.hover))
            .focus(|row| row.border_color(self.accent))
            .child(body)
            .child(
                actions
                    .test_id(&format!("related-actions-{index}"))
                    .absolute()
                    .top(px(-1.))
                    .right(px(-1.))
                    .bottom(px(-1.))
                    .left(px(-1.)),
            )
    }
}
