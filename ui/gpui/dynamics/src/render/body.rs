use std::{ops::Range, rc::Rc};

use app_core::{comments::EmoteSize, dynamics::DynamicId};
use gpui_kit::{
    AnyElement, App, Context, HighlightStyle, Pixels, SharedString, WeakEntity, Window, div, prelude::*,
    rgb,
};

use crate::{
    DynamicsEvent, DynamicsView, Screen,
    snapshot::{BodyPlan, SpanKind, TextAction},
};
use ui_kit::ui::{
    self, Palette,
    inline_text::{ImageSource, InlineImage, InlineText},
};

const EMOJI_SIZE: gpui_kit::Rems = ui::rem(20.);
const EMOJI_PADDING: gpui_kit::Rems = ui::rem(1.);

#[derive(IntoElement)]
pub(super) struct BodyText {
    id: DynamicId,
    plan: Rc<BodyPlan>,
    palette: Palette,
    view: WeakEntity<DynamicsView>,
    preview: Option<Preview>,
}

struct Preview {
    width: Pixels,
    scale: f32,
    expand: AnyElement,
}

const MIN_LINES: usize = 5;
const MAX_LINES: usize = 12;
pub(super) const FONT_SIZE: f32 = 14.;
pub(super) const LINE_HEIGHT: f32 = 22.;
const EXPAND_HEIGHT: f32 = 32.;

fn preview_lines(height: f32, scale: f32) -> (usize, usize) {
    let lines = |height: f32| {
        (((height + 0.5) / (LINE_HEIGHT * scale)).floor() as usize).clamp(MIN_LINES, MAX_LINES)
    };
    (lines(height), lines(height - EXPAND_HEIGHT * scale))
}

impl BodyText {
    pub(super) fn preview(mut self, width: Pixels, scale: f32, expand: impl IntoElement) -> Self {
        self.preview = Some(Preview { width, scale, expand: expand.into_any_element() });
        self
    }
}

impl DynamicsView {
    pub(super) fn rich_text(&self, id: DynamicId, plan: Rc<BodyPlan>, cx: &Context<Self>) -> BodyText {
        BodyText {
            id,
            plan,
            palette: self.palette,
            view: cx.weak_entity(),
            preview: None,
        }
    }
}

struct ResolvedBody<T> {
    text: SharedString,
    highlights: Vec<(Range<usize>, HighlightStyle)>,
    ranges: Vec<Range<usize>>,
    actions: Vec<usize>,
    images: Vec<(usize, T, SharedString, EmoteSize)>,
}

fn resolve_body<T>(
    plan: &BodyPlan,
    accent: HighlightStyle,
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
        if let SpanKind::Emoji { url: Some(url), size, .. } = &span.kind
            && let Some(image) = load(url)
        {
            text.push_str(&plan.text[source_end..span.range.start]);
            text.push(ui::INLINE_OBJECT);
            source_end = span.range.end;
            images.push((start, image, plan.text[span.range.clone()].to_owned().into(), *size));
            ranges.push(start..text.len());
            actions.push(index);
            continue;
        }
        if span.range.is_empty() {
            continue;
        }

        let (highlight, clickable) = match &span.kind {
            SpanKind::Accent(action) => (true, action.is_some()),
            SpanKind::Emoji { .. } => (true, true),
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
    ResolvedBody { text, highlights, ranges, actions, images }
}

#[derive(IntoElement)]
struct UploadTitle {
    plan: BodyPlan,
    palette: Palette,
}

pub fn upload_title(
    title: &str,
    emotes: Option<&std::collections::HashMap<String, String>>,
    palette: Palette,
) -> gpui_kit::AnyElement {
    if !title.contains(['#', '[']) {
        return title.to_owned().into_any_element();
    }
    UploadTitle { plan: BodyPlan::upload(title, emotes), palette }.into_any_element()
}

impl RenderOnce for UploadTitle {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let (text, _, _) =
            inline_body("upload-title", &self.plan, self.palette, ui::rem(16.), true, window, cx);
        text.build()
    }
}

fn inline_body(
    id: impl Into<gpui_kit::ElementId>,
    plan: &BodyPlan,
    palette: Palette,
    size: gpui_kit::Rems,
    compact: bool,
    window: &mut Window,
    cx: &mut App,
) -> (InlineText, Vec<Range<usize>>, Vec<usize>) {
    let accent = HighlightStyle {
        color: Some(rgb(palette.accent).into()),
        ..Default::default()
    };
    let emoji_size = size.to_pixels(window.rem_size());
    let ResolvedBody { text, highlights, ranges, actions, images } =
        resolve_body(plan, accent, |url| ui::emote::load(&url.into(), window, cx));
    let emoji_padding = EMOJI_PADDING.to_pixels(window.rem_size());
    let images = images
        .into_iter()
        .map(|(offset, image, token, size)| {
            let large = !compact && size == EmoteSize::Large;
            let source = ImageSource::Emote(gpui_kit::ImageSource::Render(image));
            let side = if large {
                ui::rem(40.).to_pixels(window.rem_size())
            } else {
                emoji_size
            };
            InlineImage::new(offset, source, side, emoji_padding).copy_as(token)
        })
        .collect();
    let text = InlineText::new(id, text, palette)
        .highlights(highlights)
        .images(images, false);
    (text, ranges, actions)
}

impl RenderOnce for BodyText {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let view = self.view;
        let plan = self.plan;
        let (text, ranges, actions) = inline_body(
            ("dynamic-body", self.id.0.get()),
            &plan,
            self.palette,
            EMOJI_SIZE,
            self.preview.is_some(),
            window,
            cx,
        );
        let body = text
            .link_previews(actions.iter().map(|index| match &plan.spans[*index].kind {
                SpanKind::Accent(Some(TextAction::Link(url))) => Some(url),
                _ => None,
            }))
            .on_activate(ranges, move |index, _, cx| {
                let _ = view.update(cx, |view, cx| match &plan.spans[actions[index]].kind {
                    SpanKind::Accent(Some(TextAction::User(id))) => cx.emit(DynamicsEvent::User(*id)),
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
            });
        match self.preview {
            Some(preview) => preview.render(body, window),
            None => body.build(),
        }
    }
}

impl Preview {
    fn render(self, text: InlineText, window: &Window) -> AnyElement {
        let minimum = (MIN_LINES as f32 * LINE_HEIGHT + EXPAND_HEIGHT) * self.scale;
        let total =
            text.line_count(gpui_kit::px(FONT_SIZE * self.scale), self.width, MAX_LINES + 1, window);
        let body = text.build();
        if total <= preview_lines(minimum, self.scale).0 {
            return body;
        }
        super::card::preview_slot(minimum, move |_, height| {
            let (full, collapsed) = preview_lines(height, self.scale);
            if total <= full {
                return div().child(body);
            }
            div()
                .flex()
                .flex_col()
                .gap_2()
                .min_w_0()
                .child(
                    div()
                        .line_clamp(collapsed)
                        .text_ellipsis()
                        .overflow_hidden()
                        .child(body),
                )
                .child(self.expand)
        })
        .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use app_core::dynamics::Segment;
    use url::Url;

    use super::*;

    #[test]
    fn extra_height_reveals_text_and_reclaims_the_expand_button_when_everything_fits() {
        assert_eq!(preview_lines(0., 1.), (5, 5));
        assert_eq!(preview_lines(180., 1.), (8, 6));
        assert_eq!(preview_lines(225., 1.25), (8, 6));
        assert_eq!(preview_lines(2000., 1.), (12, 12));
    }

    #[cfg(debug_assertions)]
    #[test]
    fn expand_action_tracks_the_available_height_and_remains_clickable() -> Result<(), &'static str> {
        use gpui_kit::{TestAppContext, TestDispatcher, px};
        struct Panel {
            height: f32,
            opened: bool,
        }
        impl Render for Panel {
            fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                window.set_rem_size(ui::BASE_REM_SIZE);
                let preview = Preview {
                    width: px(300.),
                    scale: 1.,
                    expand: div()
                        .id("more")
                        .debug_selector(|| "more".into())
                        .h(px(24.))
                        .w(px(80.))
                        .on_click(cx.listener(|view, _, _, _| view.opened = true))
                        .into_any_element(),
                };
                let text = InlineText::new(
                    "body",
                    "1\n2\n3\n4\n5\n6\n7\n8".into(),
                    Palette::for_dark(Default::default()),
                );
                div().child(
                    div()
                        .flex()
                        .flex_col()
                        .w(preview.width)
                        .h(px(self.height))
                        .line_height(px(LINE_HEIGHT))
                        .child(preview.render(text, window)),
                )
            }
        }
        let mut app = TestAppContext::build(TestDispatcher::new(0), None);
        app.update(gpui_kit::init);
        let (panel, cx) = app.add_window_view(|_, _| Panel { height: 164., opened: false });
        cx.run_until_parked();
        for height in [164., 176., 200., 164.] {
            cx.update(|_, cx| {
                panel.update(cx, |panel, cx| {
                    panel.height = height;
                    cx.notify();
                })
            });
            cx.run_until_parked();
            let more = cx.debug_bounds("more");
            assert_eq!(more.is_some(), height < 176.);
            if let Some(bounds) = more {
                assert!((bounds.top() - px(6. * LINE_HEIGHT + 7.)).abs() <= px(1.), "{bounds:?}");
                assert!(bounds.bottom() <= px(height));
            }
        }
        let button = cx.debug_bounds("more").ok_or("more")?;
        cx.simulate_click(button.center(), Default::default());
        assert!(cx.update(|_, cx| panel.read(cx).opened));
        Ok(())
    }

    #[test]
    fn upload_emotes_preserve_whole_topics_and_unknown_tokens() {
        let emotes = std::collections::HashMap::from([("[妙啊]".into(), "cat".into())]);
        let plan = BodyPlan::upload("正文[妙啊]#崩坏三#[未知]", Some(&emotes));
        let ready = resolve_body(&plan, HighlightStyle::default(), |url| (url == "cat").then_some(()));
        assert_eq!(ready.images, [("正文".len(), (), "[妙啊]".into(), EmoteSize::Small)]);
        let tag = &ready.text[ready.highlights[0].0.clone()];
        assert_eq!(tag, "#\u{2060}崩\u{2060}坏\u{2060}三\u{2060}#");
        assert!(ready.text.ends_with("[未知]"));
        let fallback = resolve_body::<()>(&plan, HighlightStyle::default(), |_| None);
        assert!(fallback.text.starts_with("正文[妙啊]"));
    }

    #[test]
    fn inline_emojis_keep_utf8_action_ranges_and_fallback_styles()
    -> Result<(), Box<dyn std::error::Error>> {
        let plan = BodyPlan::new(
            &[
                Segment::Text("前言".into()),
                Segment::Emoji {
                    token: "[就绪]".into(),
                    url: Some("ready".into()),
                    size: EmoteSize::Large,
                },
                Segment::Text("#活动#".into()),
                Segment::Emoji {
                    token: "[稍后]".into(),
                    url: Some("missing".into()),
                    size: EmoteSize::Small,
                },
                Segment::Lottery { label: "抽奖".into(), url: None },
                Segment::Link {
                    label: "链接".into(),
                    url: Url::parse("https://example.net/")?,
                },
            ],
            None,
        );
        let resolve = |ready| {
            resolve_body(&plan, HighlightStyle::default(), |url| {
                (ready && url == "ready").then_some(())
            })
        };
        let shown = |text: &str, ranges: Vec<Range<usize>>| {
            ranges
                .into_iter()
                .map(|range| text[range].to_owned())
                .collect::<Vec<_>>()
        };
        let ready = resolve(true);
        let object = ui::INLINE_OBJECT.to_string();
        assert_eq!(ready.text.as_ref(), format!("前言{object}#活动#[稍后]🎁 抽奖链接"));
        assert_eq!(ready.images, [("前言".len(), (), "[就绪]".into(), EmoteSize::Large)]);
        assert_eq!(ready.actions, [0, 1, 2, 4]);
        assert_eq!(
            shown(&ready.text, ready.ranges),
            [object.as_str(), "#活动#", "[稍后]", "链接"]
        );
        assert_eq!(
            shown(&ready.text, ready.highlights.into_iter().map(|(range, _)| range).collect()),
            ["#活动#", "[稍后]", "🎁 抽奖", "链接"]
        );

        let fallback = resolve(false);
        assert_eq!(fallback.text.as_ref(), "前言[就绪]#活动#[稍后]🎁 抽奖链接");
        assert!(fallback.images.is_empty());
        assert_eq!(shown(&fallback.text, fallback.ranges), ["[就绪]", "#活动#", "[稍后]", "链接"]);
        Ok(())
    }
}
