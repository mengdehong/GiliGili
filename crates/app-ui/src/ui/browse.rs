use std::cell::Cell;

use gpui_kit::{
    AnyElement, App, ClickEvent, ElementId, Pixels, Rems, RenderOnce, ScrollHandle, SharedString,
    Window,
    assets::IconName,
    base::{Tab, Tabs},
    component::{
        Icon, Sizable,
        button::{Button, ButtonCustomVariant, ButtonVariants},
        scroll::ScrollableMask,
    },
    div,
    prelude::*,
    px, rems, rgb, transparent_black,
};

use super::Palette;

const ROW_HEIGHT: Rems = rems(32. / 14.);
const CONTROL_HEIGHT: Rems = rems(2.);

pub(crate) enum ScrollArrows {
    Hidden,
    OnOverflow(Palette),
}

pub(crate) enum SubTabAlignment {
    Start,
    Center,
}

pub(crate) fn sub_tab_bar(
    id: &'static str,
    tabs: impl IntoIterator<Item = SubTab>,
    arrows: ScrollArrows,
    alignment: SubTabAlignment,
) -> Tabs {
    let mut selected_item = None;
    let tabs = tabs.into_iter().enumerate().map(|(index, tab)| {
        if tab.selected {
            selected_item = Some(index);
        }
        tab.element.selected(tab.selected)
    });
    let mut strip = ScrollStrip::new(id, tabs, arrows, alignment);
    strip.selected_item = selected_item;
    Tabs::new(id).flex().w_full().min_w_0().child(strip)
}

pub(crate) struct SubTab {
    element: Tab,
    selected: bool,
}

impl SubTab {
    pub(crate) fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.element = self.element.on_click(handler);
        self
    }
}

pub(crate) fn sub_tab(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    icon: Option<IconName>,
    selected: bool,
    palette: Palette,
) -> SubTab {
    let label = label.into();
    let accent = rgb(palette.accent);
    let foreground = rgb(if selected {
        palette.accent
    } else {
        palette.ink
    });
    let element = Tab::new(id)
        .accessibility_label(label.clone())
        .h(CONTROL_HEIGHT)
        .px_2()
        .gap_1()
        .rounded_md()
        .border_1()
        .border_color(transparent_black())
        .cursor_pointer()
        .whitespace_nowrap()
        .text_sm()
        .text_color(rgb(palette.muted))
        .styles(|styles| styles.selected(|tab| tab.bg(accent.opacity(0.15)).text_color(accent)))
        .hover(move |tab| tab.text_color(foreground))
        .focus_visible(move |tab| tab.border_color(foreground))
        .children(icon.map(|icon| Icon::new(icon).size(rems(1.))))
        .child(label);
    SubTab { element, selected }
}

enum FilterLayout {
    Wrap,
    Scroll { id: &'static str, palette: Palette },
}

#[derive(IntoElement)]
pub(crate) struct FilterBar {
    layout: FilterLayout,
    filters: Vec<AnyElement>,
    actions: Vec<AnyElement>,
}

impl FilterBar {
    pub(crate) fn wrapping() -> Self {
        Self::new(FilterLayout::Wrap)
    }

    pub(crate) fn scrolling(id: &'static str, palette: Palette) -> Self {
        Self::new(FilterLayout::Scroll { id, palette })
    }

    fn new(layout: FilterLayout) -> Self {
        Self {
            layout,
            filters: Vec::new(),
            actions: Vec::new(),
        }
    }

    pub(crate) fn filter(mut self, filter: impl IntoElement) -> Self {
        self.filters.push(filter.into_any_element());
        self
    }

    pub(crate) fn filters(mut self, filters: impl IntoIterator<Item = impl IntoElement>) -> Self {
        self.filters
            .extend(filters.into_iter().map(IntoElement::into_any_element));
        self
    }

    pub(crate) fn actions(mut self, actions: impl IntoIterator<Item = impl IntoElement>) -> Self {
        self.actions
            .extend(actions.into_iter().map(IntoElement::into_any_element));
        self
    }
}

impl RenderOnce for FilterBar {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let bar = div().flex().items_center().gap_2();
        match self.layout {
            FilterLayout::Wrap => bar
                .flex_wrap()
                .children(self.filters)
                .children(self.actions),
            FilterLayout::Scroll { id, palette } => bar
                .flex_none()
                .min_w_0()
                .child(ScrollStrip::new(
                    id,
                    self.filters,
                    ScrollArrows::OnOverflow(palette),
                    SubTabAlignment::Start,
                ))
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .gap_1()
                        .children(self.actions),
                ),
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) enum FilterSelection<'a> {
    Value {
        name: &'a str,
        selected: Option<&'a str>,
    },
    ValueOnly {
        placeholder: &'a str,
        selected: Option<&'a str>,
    },
    More(usize),
}

impl FilterSelection<'_> {
    pub(crate) fn label(self) -> String {
        match self {
            Self::Value {
                name,
                selected: Some(value),
            } => format!("{name} · {value}"),
            Self::Value {
                name,
                selected: None,
            } => name.to_owned(),
            Self::ValueOnly {
                placeholder,
                selected,
            } => selected.unwrap_or(placeholder).to_owned(),
            Self::More(0) => "更多筛选".to_owned(),
            Self::More(count) => format!("更多筛选 ({count})"),
        }
    }

    pub(crate) fn active(self) -> bool {
        match self {
            Self::Value { selected, .. } | Self::ValueOnly { selected, .. } => selected.is_some(),
            Self::More(count) => count > 0,
        }
    }
}

pub(crate) fn filter_select(
    id: impl Into<ElementId>,
    selection: FilterSelection<'_>,
    palette: Palette,
    cx: &App,
) -> Button {
    let active = selection.active();
    let accent = rgb(palette.accent);
    let fill = if active {
        accent.opacity(0.15)
    } else {
        rgb(palette.hover).opacity(0.6)
    };
    let colors = if active {
        ButtonCustomVariant::new(cx)
            .foreground(accent.into())
            .hover(accent.opacity(0.22).into())
            .active(accent.opacity(0.26).into())
    } else {
        ghost_colors(palette.muted, palette, cx)
    };
    toolbar_button(id)
        .custom(colors)
        .bg(fill)
        .label(selection.label())
        .dropdown_caret(true)
}

pub(crate) fn sort_select(
    id: impl Into<ElementId>,
    label: &str,
    palette: Palette,
    cx: &App,
) -> Button {
    toolbar_button(id)
        .custom(ghost_colors(palette.ink, palette, cx))
        .icon(IconName::ArrowUpDown)
        .accessibility_label(format!("排序 · {label}"))
        .label(label.to_owned())
        .dropdown_caret(true)
}

pub(crate) fn reset_filters(id: impl Into<ElementId>, palette: Palette, cx: &App) -> Button {
    toolbar_button(id)
        .custom(ghost_colors(palette.muted, palette, cx))
        .label("重置")
        .tooltip("重置筛选")
}

fn toolbar_button(id: impl Into<ElementId>) -> Button {
    Button::new(id).small().h(CONTROL_HEIGHT).cursor_pointer()
}

fn ghost_colors(foreground: u32, palette: Palette, cx: &App) -> ButtonCustomVariant {
    ButtonCustomVariant::new(cx)
        .foreground(rgb(foreground).into())
        .hover_foreground(rgb(palette.ink).into())
        .hover(rgb(palette.hover).into())
        .active(rgb(palette.pressed).into())
}

#[derive(IntoElement)]
struct ScrollStrip {
    id: &'static str,
    items: Vec<AnyElement>,
    arrows: ScrollArrows,
    alignment: SubTabAlignment,
    selected_item: Option<usize>,
}

#[derive(Default)]
struct StripScroll {
    handle: ScrollHandle,
    keyboard_item: Cell<Option<usize>>,
    selected_item: Cell<Option<usize>>,
}

impl ScrollStrip {
    fn new(
        id: &'static str,
        items: impl IntoIterator<Item = impl IntoElement>,
        arrows: ScrollArrows,
        alignment: SubTabAlignment,
    ) -> Self {
        Self {
            id,
            items: items
                .into_iter()
                .map(IntoElement::into_any_element)
                .collect(),
            arrows,
            alignment,
            selected_item: None,
        }
    }
}

impl RenderOnce for ScrollStrip {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let (scroll, items) = window.with_id(self.id, |window| {
            let state = window.use_keyed_state("scroll-strip", cx, |_, _| StripScroll::default());
            let mut keyboard_item = None;
            let centered = matches!(self.alignment, SubTabAlignment::Center);
            let item_count = self.items.len();
            let items = self
                .items
                .into_iter()
                .enumerate()
                .map(|(index, item)| {
                    let focus = window.use_keyed_state(index, cx, |_, cx| cx.focus_handle());
                    let focus = focus.read(cx);
                    if window.last_input_was_keyboard() && focus.contains_focused(window, cx) {
                        keyboard_item = Some(index);
                    }
                    div()
                        .flex_none()
                        .when(centered && index == 0, |item| item.ml_auto())
                        .when(centered && index + 1 == item_count, |item| item.mr_auto())
                        .track_focus(focus)
                        .child(item)
                })
                .collect::<Vec<_>>();
            let state = state.read(cx);
            let keyboard_changed = state.keyboard_item.replace(keyboard_item) != keyboard_item;
            let selected_item = self.selected_item;
            let selection_changed = state.selected_item.replace(selected_item) != selected_item;
            if let Some(index) = keyboard_item
                .filter(|_| keyboard_changed)
                .or(selected_item.filter(|_| selection_changed))
            {
                state.handle.scroll_to_item(index);
            }
            (state.handle.clone(), items)
        });
        let viewport = div()
            .id("viewport")
            .flex()
            .size_full()
            .min_w_0()
            .items_center()
            .gap_1()
            .overflow_x_scroll()
            .restrict_scroll_to_axis()
            .track_scroll(&scroll)
            .children(items);
        let strip = div()
            .relative()
            .flex_1()
            .h(ROW_HEIGHT)
            .min_w_0()
            .child(viewport)
            .child(ScrollableMask::vertical_wheel(&scroll));
        let strip = match self.arrows {
            ScrollArrows::Hidden => strip,
            ScrollArrows::OnOverflow(palette) => {
                let view = window.current_view();
                let edges = overflow_edges(&scroll);
                let edge_scroll = scroll.clone();
                strip
                    .on_children_prepainted(move |_, window, _| {
                        if overflow_edges(&edge_scroll) != edges {
                            window.on_next_frame(move |_, cx| cx.notify(view));
                        }
                    })
                    .children(
                        edges
                            .left
                            .then(|| scroll_arrow(&scroll, Edge::Left, palette)),
                    )
                    .children(
                        edges
                            .right
                            .then(|| scroll_arrow(&scroll, Edge::Right, palette)),
                    )
            }
        };
        strip.id(self.id).on_scroll(move |event, window, cx| {
            let delta = event.delta.pixel_delta(window.line_height());
            if event.delta.precise()
                && !event.source.is_trackpad()
                && delta.x == px(0.)
                && scroll_by(&scroll, delta.y, window)
            {
                cx.stop_propagation();
            }
        })
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct OverflowEdges {
    left: bool,
    right: bool,
}

fn overflow_edges(scroll: &ScrollHandle) -> OverflowEdges {
    let max = scroll.max_offset().x;
    let position = -scroll.offset().x.clamp(-max, px(0.));
    OverflowEdges {
        left: position > px(0.5),
        right: max - position > px(0.5),
    }
}

fn scroll_by(scroll: &ScrollHandle, delta: Pixels, window: &mut Window) -> bool {
    if !f32::from(delta).is_finite() {
        return false;
    }
    let mut offset = scroll.offset();
    let next = (offset.x + delta).clamp(-scroll.max_offset().x, px(0.));
    if next == offset.x {
        return false;
    }
    offset.x = next;
    scroll.set_offset(offset);
    window.refresh();
    true
}

#[derive(Clone, Copy)]
enum Edge {
    Left,
    Right,
}

fn scroll_arrow(scroll: &ScrollHandle, edge: Edge, palette: Palette) -> impl IntoElement {
    let (id, icon, label, direction) = match edge {
        Edge::Left => ("previous-controls", IconName::ChevronLeft, "向左滚动", 1.),
        Edge::Right => ("next-controls", IconName::ChevronRight, "向右滚动", -1.),
    };
    let scroll = scroll.clone();
    div()
        .id(id)
        .absolute()
        .top_0()
        .bottom_0()
        .when(matches!(edge, Edge::Left), |arrow| arrow.left_0())
        .when(matches!(edge, Edge::Right), |arrow| arrow.right_0())
        .flex()
        .items_center()
        .bg(rgb(palette.background))
        .block_mouse_except_scroll()
        .child(
            Button::new("scroll")
                .xsmall()
                .ghost()
                .icon(icon)
                .text_color(rgb(palette.muted))
                .accessibility_label(label)
                .tab_stop(false)
                .on_click(move |_, window, _| {
                    scroll_by(
                        &scroll,
                        scroll.bounds().size.width * (0.75 * direction),
                        window,
                    );
                }),
        )
}
