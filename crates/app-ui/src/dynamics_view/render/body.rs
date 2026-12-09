use std::{ops::Range, rc::Rc};

use app_core::dynamics::DynamicId;
use gpui_kit::{
    App, Bounds, Context, HighlightStyle, InteractiveText, ObjectFit, SharedString, WeakEntity,
    Window, canvas, div, point, prelude::*, rgb, size,
};

use crate::{
    dynamics_view::{
        DynamicsEvent, DynamicsView, Screen,
        snapshot::{BodyPlan, SpanKind, TextAction},
    },
    ui,
};

const EMOJI_SIZE: gpui_kit::Rems = ui::rem(20.);
const EMOJI_PADDING: gpui_kit::Rems = ui::rem(1.);

#[derive(IntoElement)]
pub(super) struct BodyText {
    id: DynamicId,
    plan: Rc<BodyPlan>,
    accent: u32,
    emote_hints: bool,
    view: WeakEntity<DynamicsView>,
}

impl DynamicsView {
    pub(super) fn rich_text(
        &self,
        id: DynamicId,
        plan: Rc<BodyPlan>,
        cx: &Context<Self>,
    ) -> BodyText {
        BodyText {
            id,
            plan,
            accent: self.palette.accent,
            emote_hints: self.interactions.emote_hints,
            view: cx.weak_entity(),
        }
    }
}

struct ResolvedBody<T> {
    text: SharedString,
    highlights: Vec<(Range<usize>, HighlightStyle)>,
    ranges: Vec<Range<usize>>,
    actions: Vec<usize>,
    images: Vec<(usize, T)>,
}

fn resolve_body<T>(
    plan: &BodyPlan,
    accent: HighlightStyle,
    emote_hints: bool,
    mut load: impl FnMut(&str) -> Option<T>,
) -> ResolvedBody<T> {
    let mut text = String::new();
    let mut source_end = 0;
    let mut highlights = Vec::new();
    let mut ranges = Vec::new();
    let mut actions = Vec::new();
    let mut images = Vec::new();
    for (index, span) in plan.spans.iter().enumerate() {
        let start = text.len() + span.range.start - source_end;
        if let SpanKind::Emoji { url: Some(url), .. } = &span.kind
            && let Some(image) = load(url)
        {
            text.push_str(&plan.text[source_end..span.range.start]);
            text.push(ui::INLINE_OBJECT);
            source_end = span.range.end;
            images.push((start, image));
            if emote_hints {
                ranges.push(start..text.len());
                actions.push(index);
            }
            continue;
        }
        if span.range.is_empty() {
            continue;
        }

        let (highlight, clickable) = match &span.kind {
            SpanKind::Accent(action) => (true, action.is_some()),
            SpanKind::Emoji { .. } => (emote_hints, emote_hints),
        };
        let range = start..start + span.range.len();
        if highlight {
            highlights.push((range.clone(), accent));
        }
        if clickable {
            ranges.push(range);
            actions.push(index);
        }
    }

    let text = if images.is_empty() {
        plan.text.clone()
    } else {
        text.push_str(&plan.text[source_end..]);
        text.into()
    };
    ResolvedBody {
        text,
        highlights,
        ranges,
        actions,
        images,
    }
}

impl RenderOnce for BodyText {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let accent = HighlightStyle {
            color: Some(rgb(self.accent).into()),
            ..Default::default()
        };
        let ResolvedBody {
            text,
            highlights,
            ranges,
            actions,
            images,
        } = resolve_body(&self.plan, accent, self.emote_hints, |url| {
            ui::load_original_image(url, window, cx)
        });
        let emoji_size = EMOJI_SIZE.to_pixels(window.rem_size());
        let emoji_padding = EMOJI_PADDING.to_pixels(window.rem_size());
        let emoji_width = emoji_size + emoji_padding * 2.;
        let styled = ui::inline_text(
            text,
            highlights,
            images
                .iter()
                .map(|(offset, _)| (*offset, emoji_width))
                .collect(),
        );
        let layout = styled.layout().clone();
        let view = self.view;
        let plan = self.plan;
        let text = InteractiveText::new(format!("dynamic-body-{}", self.id.0), styled).on_click(
            ranges,
            move |index, _, cx| {
                cx.stop_propagation();
                let _ = view.update(cx, |view, cx| match &plan.spans[actions[index]].kind {
                    SpanKind::Accent(Some(TextAction::User(id))) => {
                        cx.emit(DynamicsEvent::User(*id))
                    }
                    SpanKind::Accent(Some(TextAction::Topic(topic))) => {
                        cx.emit(DynamicsEvent::Open(Screen::Topic(topic.clone())))
                    }
                    SpanKind::Accent(Some(TextAction::Search(query))) => {
                        cx.emit(DynamicsEvent::Search(query.clone()))
                    }
                    SpanKind::Accent(Some(TextAction::Link(url))) => {
                        cx.emit(DynamicsEvent::Link(url.clone()))
                    }
                    SpanKind::Emoji { token, .. } => {
                        view.notice = Some(token.clone());
                        cx.notify();
                    }
                    SpanKind::Accent(None) => {}
                });
            },
        );
        div()
            .relative()
            .child(text)
            .when(!images.is_empty(), |body| {
                body.child(
                    canvas(
                        |_, _, _| (),
                        move |_, (), window, _| {
                            let visible = layout.text();
                            let clip = window.content_mask().bounds;
                            for (offset, image) in images {
                                let end = offset + ui::INLINE_OBJECT.len_utf8();
                                if visible
                                    .get(offset..end)
                                    .is_none_or(|text| !text.starts_with(ui::INLINE_OBJECT))
                                {
                                    continue;
                                }
                                let Some(end) = layout.position_for_index(end) else {
                                    continue;
                                };
                                let bounds = Bounds::new(
                                    point(
                                        end.x - emoji_width + emoji_padding,
                                        end.y + (layout.line_height() - emoji_size) / 2.,
                                    ),
                                    size(emoji_size, emoji_size),
                                );
                                if bounds.intersects(&clip) {
                                    let image_bounds =
                                        ObjectFit::Contain.get_bounds(bounds, image.size(0));
                                    let _ = window.paint_image(
                                        bounds,
                                        image_bounds,
                                        Default::default(),
                                        image,
                                        0,
                                        false,
                                    );
                                }
                            }
                        },
                    )
                    .absolute()
                    .inset_0(),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use app_core::dynamics::Segment;
    use url::Url;

    use super::*;

    #[test]
    fn inline_emojis_keep_utf8_action_ranges_and_fallback_styles() {
        let plan = BodyPlan::new(
            &[
                Segment::Text("前言".into()),
                Segment::Emoji {
                    token: "[就绪]".into(),
                    url: Some("ready".into()),
                },
                Segment::Text("#活动#".into()),
                Segment::Emoji {
                    token: "[稍后]".into(),
                    url: Some("missing".into()),
                },
                Segment::Lottery {
                    label: "抽奖".into(),
                    url: None,
                },
                Segment::Link {
                    label: "链接".into(),
                    url: Url::parse("https://example.net/").unwrap(),
                },
            ],
            None,
        );
        let resolve = |ready, hints| {
            resolve_body(&plan, HighlightStyle::default(), hints, |url| {
                (ready && url == "ready").then_some(())
            })
        };
        let shown = |text: &str, ranges: Vec<Range<usize>>| {
            ranges
                .into_iter()
                .map(|range| text[range].to_owned())
                .collect::<Vec<_>>()
        };
        let ready = resolve(true, true);
        let object = ui::INLINE_OBJECT.to_string();
        assert_eq!(
            ready.text.as_ref(),
            format!("前言{object}#活动#[稍后]🎁 抽奖链接")
        );
        assert_eq!(ready.images, [("前言".len(), ())]);
        assert_eq!(ready.actions, [0, 1, 2, 4]);
        assert_eq!(
            shown(&ready.text, ready.ranges),
            [object.as_str(), "#活动#", "[稍后]", "链接"]
        );
        assert_eq!(
            shown(
                &ready.text,
                ready
                    .highlights
                    .into_iter()
                    .map(|(range, _)| range)
                    .collect()
            ),
            ["#活动#", "[稍后]", "🎁 抽奖", "链接"]
        );

        let fallback = resolve(false, true);
        assert_eq!(fallback.text.as_ref(), "前言[就绪]#活动#[稍后]🎁 抽奖链接");
        assert!(fallback.images.is_empty());
        assert_eq!(
            shown(&fallback.text, fallback.ranges),
            ["[就绪]", "#活动#", "[稍后]", "链接"]
        );

        let without_hints = resolve(true, false);
        assert_eq!(without_hints.text, ready.text);
        assert_eq!(
            shown(&without_hints.text, without_hints.ranges),
            ["#活动#", "链接"]
        );
    }
}
