use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::Rc,
};

use app_core::comments::Comment;
use gpui_kit::{
    AnyElement, App, AvailableSpace, Bounds, Context, Element, ElementId, FocusHandle,
    GlobalElementId, InspectorElementId, IntoElement, LayoutId, Pixels, Size, TextStyle,
    WeakEntity, Window, div, prelude::*, px, size,
};

use super::{CommentsPresentation, CommentsView, Id};

#[derive(Default)]
pub(super) struct FeedLayout {
    rows: RefCell<HashMap<Id, CachedRow>>,
    relayout_pending: Rc<Cell<bool>>,
}

struct CachedRow {
    comment: Rc<Comment>,
    focus: FocusHandle,
    layout: Rc<Layout>,
    presentation: Presentation,
}

#[derive(Clone, PartialEq)]
struct Presentation {
    width: Pixels,
    viewport_width: Pixels,
    rem: Pixels,
    fold_lines: u16,
    expanded: bool,
    separated: bool,
    has_thread: bool,
    notice: Option<String>,
}

#[derive(Default)]
struct Layout {
    dimensions: Cell<Option<Size<Pixels>>>,
    bounds: Cell<Option<Bounds<Pixels>>>,
    text_style: RefCell<Option<TextStyle>>,
}

pub(super) struct ViewportRow {
    owner: WeakEntity<CommentsView>,
    comment: Rc<Comment>,
    focus: FocusHandle,
    layout: Rc<Layout>,
    relayout_pending: Rc<Cell<bool>>,
    separated: bool,
    live: bool,
    reveal: bool,
    history_top: Option<f32>,
    scroll_presentation: CommentsPresentation,
}

impl FeedLayout {
    pub(super) fn history_anchor(
        &self,
        rows: &[&Comment],
        viewport: Bounds<Pixels>,
    ) -> Option<(Id, f32)> {
        let layout = self.rows.borrow();
        rows.iter().find_map(|row| {
            let bounds = layout.get(&row.id)?.layout.bounds.get()?;
            bounds
                .intersects(&viewport)
                .then(|| (row.id, f32::from(bounds.top() - viewport.top())))
        })
    }
}

impl CommentsView {
    pub(super) fn feed_elements(
        &self,
        visible: Vec<&Comment>,
        window: &Window,
        cx: &Context<Self>,
    ) -> Vec<ViewportRow> {
        let viewport_width = window.viewport_size().width;
        let width = if self.source.is_none() {
            px(self.width)
        } else {
            (viewport_width - px(32.)).min(px(940.))
        };
        let root = self.inline_thread().map(|thread| thread.root);
        let keyboard_target = self.keyboard_row_to_reveal(window);
        let mut cached = self.feed_layout.rows.borrow_mut();
        let mut current = HashMap::with_capacity(visible.len());
        let count = visible.len();
        let rows = visible
            .into_iter()
            .enumerate()
            .map(|(index, row)| {
                let id = row.id;
                let separated = index + 1 < count;
                let has_thread = root == Some(id);
                let presentation = Presentation {
                    width,
                    viewport_width,
                    rem: window.rem_size(),
                    fold_lines: self.prefs.fold_lines,
                    expanded: self.expanded.contains(&id),
                    separated,
                    has_thread,
                    notice: self
                        .row_notice
                        .as_ref()
                        .filter(|(target, _)| *target == id)
                        .map(|(_, notice)| notice.clone()),
                };
                let mut entry = cached.remove(&id).unwrap_or_else(|| CachedRow {
                    comment: Rc::new(row.clone()),
                    layout: Rc::default(),
                    focus: cx.focus_handle(),
                    presentation: presentation.clone(),
                });
                if entry.comment.as_ref() != row {
                    entry.comment = Rc::new(row.clone());
                    entry.layout = Rc::default();
                }
                if entry.presentation != presentation {
                    entry.presentation = presentation;
                    entry.layout = Rc::default();
                }
                let element = ViewportRow {
                    owner: cx.weak_entity(),
                    comment: entry.comment.clone(),
                    focus: entry.focus.clone(),
                    layout: entry.layout.clone(),
                    relayout_pending: self.feed_layout.relayout_pending.clone(),
                    separated,
                    live: has_thread || self.selected == Some(id),
                    reveal: keyboard_target == Some(id),
                    scroll_presentation: self.scroll.presentation,
                    history_top: self
                        .history_anchor
                        .filter(|(anchor, _)| *anchor == id)
                        .map(|(_, top)| top),
                };
                current.insert(id, entry);
                element
            })
            .collect();
        *cached = current;
        rows
    }
}

impl ViewportRow {
    fn build(&self, window: &Window, cx: &mut App) -> AnyElement {
        self.owner
            .update(cx, |view, cx| {
                view.feed_row(&self.comment, self.separated, window, cx)
            })
            .unwrap_or_else(|_| div().into_any_element())
    }

    fn request_relayout(&self, window: &mut Window) {
        if !self.relayout_pending.replace(true) {
            let pending = self.relayout_pending.clone();
            window.on_next_frame(move |window, _| {
                pending.set(false);
                window.refresh();
            });
        }
    }
}

impl Element for ViewportRow {
    type RequestLayoutState = Option<AnyElement>;
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        Some(("comment-feed-row", self.comment.id.get()).into())
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let style = window.text_style();
        if self.layout.text_style.borrow().as_ref() != Some(&style) {
            self.layout.dimensions.set(None);
            self.layout.text_style.replace(Some(style));
        }
        if !self.live
            && let Some(dimensions) = self.layout.dimensions.get()
        {
            let node = div()
                .w_full()
                .h(dimensions.height)
                .into_any_element()
                .request_layout(window, cx);
            (node, None)
        } else {
            let mut row = self.build(window, cx);
            (row.request_layout(window, cx), Some(row))
        }
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        row: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.layout.bounds.set(Some(bounds));
        if let Some(top) = self.history_top {
            let owner = self.owner.clone();
            let id = self.comment.id;
            let current_top = bounds.top();
            let presentation = self.scroll_presentation;
            window.on_next_frame(move |window, cx| {
                let _ = owner.update(cx, |view, cx| {
                    if view.scroll.presentation == presentation
                        && view
                            .history_anchor
                            .take_if(|(anchor, _)| *anchor == id)
                            .is_some()
                    {
                        let scroll = &view.scroll.active().handle;
                        let mut offset = scroll.offset();
                        offset.y += px(top) - (current_top - scroll.bounds().top());
                        scroll.set_offset(offset);
                        window.refresh();
                        cx.notify();
                    }
                });
            });
        }
        let visible = bounds.intersects(&window.content_mask().bounds)
            || self.reveal
            || self.live
            || self.focus.contains_focused(window, cx);
        if let Some(element) = row.as_mut() {
            self.layout.dimensions.set(Some(bounds.size));
            if visible {
                window.set_focus_handle(&self.focus, cx);
                element.prepaint(window, cx);
            } else {
                *row = None;
            }
            return;
        }
        if self
            .layout
            .dimensions
            .get()
            .is_some_and(|dimensions| dimensions.width != bounds.size.width)
        {
            self.layout.dimensions.set(None);
            self.request_relayout(window);
        }
        if visible {
            let mut element = self.build(window, cx);
            let measured = element.layout_as_root(
                size(
                    AvailableSpace::Definite(bounds.size.width),
                    AvailableSpace::MaxContent,
                ),
                window,
                cx,
            );
            if bounds.size != measured {
                self.layout.dimensions.set(Some(measured));
                self.request_relayout(window);
            }
            window.set_focus_handle(&self.focus, cx);
            element.prepaint_at(bounds.origin, window, cx);
            *row = Some(element);
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        row: &mut Self::RequestLayoutState,
        _: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(row) = row {
            row.paint(window, cx);
        }
    }
}
