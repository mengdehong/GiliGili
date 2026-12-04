use std::{cell::RefCell, collections::BTreeMap, ops::Range, rc::Rc};

use app_core::comments::{Emote, EmoteSize};
use gpui_kit::{
    AnyElement, App, AvailableSpace, Bounds, Element, ElementId, GlobalElementId, HighlightStyle,
    HitboxBehavior, InspectorElementId, IntoElement, LayoutId, Pixels, SharedString, StyledText,
    Subscription, Window,
    base::{TextSelectionHandle, TextSelectionRegistration, TextSelectionRun},
    div, img, point,
    prelude::*,
    px, quad, rgb, size, transparent_black,
};

use crate::ui::{self, Palette};

use super::render::highlights;

const SLOT: char = '\u{fffc}';
const PADDING: Pixels = px(1.);

struct Slot {
    offset: usize,
    emote: Emote,
}

impl Slot {
    fn size(&self) -> Pixels {
        match self.emote.size {
            EmoteSize::Small => px(20.),
            EmoteSize::Large => px(28.),
        }
    }

    fn width(&self) -> Pixels {
        self.size() + PADDING * 2.
    }
}

pub(crate) struct Message {
    text: SharedString,
    slots: Vec<Slot>,
    widths: Vec<(usize, Pixels)>,
}

impl Message {
    pub(crate) fn new(message: &str, emotes: &BTreeMap<String, Emote>) -> Self {
        let mut matches: Vec<_> = emotes
            .values()
            .filter(|emote| !emote.token.is_empty())
            .flat_map(|emote| {
                message
                    .match_indices(&emote.token)
                    .map(move |(offset, _)| (offset, emote))
            })
            .collect();
        matches.sort_unstable_by_key(|(offset, emote)| {
            (*offset, std::cmp::Reverse(emote.token.len()))
        });
        let (mut text, mut slots, mut widths) = (String::new(), Vec::new(), Vec::new());
        let mut consumed = 0;
        for (offset, emote) in matches {
            if offset < consumed {
                continue;
            }
            text.push_str(&message[consumed..offset]);
            let slot = Slot {
                offset: text.len(),
                emote: emote.clone(),
            };
            widths.push((slot.offset, slot.width()));
            slots.push(slot);
            text.push(SLOT);
            consumed = offset + emote.token.len();
        }
        text.push_str(&message[consumed..]);
        Self {
            text: text.into(),
            slots,
            widths,
        }
    }

    pub(super) fn text(&self) -> &SharedString {
        &self.text
    }

    pub(super) fn line_height(&self) -> Pixels {
        if self
            .slots
            .iter()
            .any(|slot| slot.emote.size == EmoteSize::Large)
        {
            px(30.)
        } else {
            px(22.)
        }
    }

    pub(super) fn has_emotes(&self) -> bool {
        !self.slots.is_empty()
    }

    pub(super) fn exceeds_lines(&self, width: Pixels, limit: usize, window: &Window) -> bool {
        if limit == 0 {
            return false;
        }
        let style = window.text_style();
        window
            .text_system()
            .shape_text_with_inline_widths(
                self.text.clone(),
                px(14.),
                &[style.to_run(self.text.len())],
                Some(width),
                Some(limit + 1),
                &self.widths,
            )
            .is_ok_and(|lines| {
                lines
                    .iter()
                    .map(|line| line.wrap_boundaries().len() + 1)
                    .sum::<usize>()
                    > limit
            })
    }

    pub(crate) fn into_text(
        self,
        tokens: Vec<String>,
        hints: bool,
        palette: Palette,
    ) -> AnyElement {
        let mut styles = highlights(&self.text, tokens, palette.accent);
        if self.slots.is_empty() {
            return gpui_kit::base::SelectableText::new("comment-message", self.text)
                .highlights(styles)
                .into_any_element();
        }
        styles.extend(self.slots.iter().map(|slot| {
            (
                slot.offset..slot.offset + SLOT.len_utf8(),
                HighlightStyle {
                    color: Some(transparent_black()),
                    ..Default::default()
                },
            )
        }));
        styles.sort_unstable_by_key(|(range, _)| range.start);
        let styled = StyledText::new(self.text.clone())
            .with_highlights(styles)
            .with_inline_widths(self.widths);
        InlineText {
            text: self.text,
            slots: self.slots,
            styled,
            hints,
            palette,
        }
        .into_any_element()
    }
}

struct InlineText {
    text: SharedString,
    slots: Vec<Slot>,
    styled: StyledText,
    hints: bool,
    palette: Palette,
}

#[derive(Clone)]
struct Selection {
    handle: TextSelectionHandle,
    text: Rc<RefCell<String>>,
    _refresh: Rc<Subscription>,
}

impl InlineText {
    fn copy_range(&self, range: Range<usize>) -> String {
        let mut text = String::new();
        let mut start = range.start;
        for slot in self
            .slots
            .iter()
            .filter(|slot| range.contains(&slot.offset))
        {
            text.push_str(&self.text[start..slot.offset]);
            text.push_str(&slot.emote.token);
            start = slot.offset + SLOT.len_utf8();
        }
        text.push_str(&self.text[start..range.end]);
        text
    }

    fn emote_bounds(&self, slot: &Slot) -> Option<Bounds<Pixels>> {
        let layout = self.styled.layout();
        let end = layout.position_for_index(slot.offset + SLOT.len_utf8())?;
        Some(Bounds::new(
            point(
                end.x - slot.width() + PADDING,
                end.y + (layout.line_height() - slot.size()) / 2.,
            ),
            size(slot.size(), slot.size()),
        ))
    }
}

impl Element for InlineText {
    type RequestLayoutState = Selection;
    type PrepaintState = Vec<AnyElement>;

    fn id(&self) -> Option<ElementId> {
        Some("comment-message".into())
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Selection) {
        let selection =
            window.with_element_state(id.unwrap(), |state: Option<Selection>, window| {
                let selection = state.unwrap_or_else(|| {
                    let handle = TextSelectionHandle::new(self.text.clone(), cx);
                    let text = Rc::new(RefCell::new(String::new()));
                    let copied = text.clone();
                    handle.copy_with(move |_| copied.borrow().clone(), cx);
                    Selection {
                        _refresh: Rc::new(handle.refresh_window_on_change(window, cx)),
                        handle,
                        text,
                    }
                });
                (selection.clone(), selection)
            });
        (
            self.styled.request_layout(id, inspector, window, cx).0,
            selection,
        )
    }

    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        selection: &mut Selection,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        self.styled
            .prepaint(id, inspector, bounds, &mut (), window, cx);
        let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
        let registration = TextSelectionRegistration::new(hitbox, bounds)
            .with_text_bounds(vec![bounds])
            .with_rendered_element(&selection.handle, window, cx);
        selection.handle.register(registration, window, cx);
        if !self.hints {
            return Vec::new();
        }
        let clip = window.content_mask().bounds;
        self.slots
            .iter()
            .filter_map(|slot| {
                let bounds = self.emote_bounds(slot)?.intersect(&clip);
                if bounds.size.width <= px(0.) || bounds.size.height <= px(0.) {
                    return None;
                }
                let emote = slot.emote.clone();
                let palette = self.palette;
                let mut hover = div()
                    .id(("inline-emote", slot.offset))
                    .w(bounds.size.width)
                    .h(bounds.size.height)
                    .tooltip(move |_, cx| {
                        cx.new(|_| Preview {
                            emote: emote.clone(),
                            palette,
                        })
                        .into()
                    })
                    .into_any_element();
                hover.prepaint_as_root(
                    bounds.origin,
                    bounds.size.map(AvailableSpace::Definite),
                    window,
                    cx,
                );
                Some(hover)
            })
            .collect()
    }

    fn paint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        selection: &mut Selection,
        hover: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let layout = self.styled.layout();
        let projection = selection.handle.update_runs(
            &[TextSelectionRun::new(
                self.text.clone(),
                layout.clone(),
                bounds,
            )],
            cx,
        );
        let range = projection.ranges().first().and_then(Clone::clone);
        *selection.text.borrow_mut() = range
            .clone()
            .map_or_else(String::new, |range| self.copy_range(range));
        if let Some(range) = range
            && let (Some(start), Some(end)) = (
                layout.position_for_index(range.start),
                layout.position_for_index(range.end),
            )
        {
            let mut top = start.y;
            let line_height = layout.line_height();
            while top <= end.y {
                let left = if top == start.y {
                    start.x
                } else {
                    bounds.left()
                };
                let right = if top == end.y { end.x } else { bounds.right() };
                if right > left {
                    window.paint_quad(quad(
                        Bounds::from_corners(point(left, top), point(right, top + line_height)),
                        px(0.),
                        rgb(self.palette.selection),
                        px(0.),
                        transparent_black(),
                        gpui_kit::BorderStyle::Solid,
                    ));
                }
                top += line_height;
            }
        }
        self.styled
            .paint(id, inspector, bounds, &mut (), &mut (), window, cx);
        let clip = window.content_mask().bounds;
        for slot in &self.slots {
            if let Some(bounds) = self.emote_bounds(slot)
                && bounds.intersects(&clip)
                && let Some(image) = ui::load_original_image(&slot.emote.url, window, cx)
            {
                let _ = window.paint_image(bounds, bounds, Default::default(), image, 0, false);
            }
        }
        for element in hover {
            element.paint(window, cx);
        }
    }
}

struct Preview {
    emote: Emote,
    palette: Palette,
}

impl Render for Preview {
    fn render(
        &mut self,
        window: &mut Window,
        cx: &mut gpui_kit::Context<Self>,
    ) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .items_center()
            .gap_2()
            .p_2()
            .rounded_md()
            .border_1()
            .border_color(rgb(self.palette.border))
            .bg(rgb(self.palette.surface))
            .text_color(rgb(self.palette.ink))
            .shadow_md()
            .child(div().size(px(72.)).children(
                ui::load_original_image(&self.emote.url, window, cx).map(|image| {
                    img(image)
                        .size_full()
                        .object_fit(gpui_kit::ObjectFit::Contain)
                }),
            ))
            .child(div().text_sm().child(self.emote.label.clone()))
    }
}
