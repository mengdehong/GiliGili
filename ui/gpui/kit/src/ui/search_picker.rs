use gpui_kit::{
    App, Context, ElementId, Entity, FocusHandle, Focusable, Hsla, ScrollStrategy, Subscription, Task,
    WeakEntity, Window,
    assets::IconName,
    base::actions::{Cancel, Confirm, SelectDown, SelectUp},
    component::{
        ActiveTheme, Icon, IndexPath, Sizable,
        input::{Enter, Escape, Input, InputEvent, InputState, MoveDown, MoveUp},
        list::{List, ListDelegate, ListEvent, ListItem, ListState},
        popover::PopoverState,
        searchable_list::{SearchableListDelegate, SearchableListItem, SearchableVec},
    },
    div,
    prelude::*,
};

use super::{
    Palette,
    nsh_host::{Surface, Widget, control_style_from_desktop, desktop_scale},
};
#[derive(PartialEq)]
struct EmptyResults(&'static str);
impl Widget for EmptyResults {
    fn render(&self) -> nsh_core::element::View {
        let style =
            nsh_core::prelude::computed(|| control_style_from_desktop(&Palette::LIGHT, desktop_scale()));
        ui_nsh_widgets::status::Notice::Empty.inline(style, self.0)
    }
}

pub enum DismissOnConfirm {
    BeforeSelection,
    AfterSelection,
}

pub struct Options<T, Row> {
    pub items: Vec<T>,
    pub render_row: Row,
    pub first_visible: Option<usize>,
    pub empty_label: &'static str,
    pub empty_color: Option<Hsla>,
    pub dismiss: DismissOnConfirm,
}

struct Picker<D: ListDelegate + 'static> {
    list: Entity<ListState<D>>,
    _subscription: Subscription,
}

struct SearchField {
    input: Entity<InputState>,
    _subscription: Subscription,
}

pub fn list<T, Row>(
    id: impl Into<ElementId>,
    window: &mut Window,
    cx: &mut Context<PopoverState>,
    init: impl FnOnce() -> Options<T, Row>,
    on_select: impl Fn(T::Value, &mut Window, &mut App) + 'static,
) -> List<Rows<T, Row>>
where
    T: SearchableListItem + 'static,
    Row: Fn(IndexPath, &T) -> ListItem + 'static,
{
    List::new(&list_state(id, window, cx, init, on_select, true))
}

pub fn list_with_filters<T, Row>(
    id: impl Into<ElementId>,
    window: &mut Window,
    cx: &mut Context<PopoverState>,
    init: impl FnOnce() -> Options<T, Row>,
    on_select: impl Fn(T::Value, &mut Window, &mut App) + 'static,
    placeholder: &'static str,
) -> (List<Rows<T, Row>>, FilterSearch<T, Row>)
where
    T: SearchableListItem + 'static,
    Row: Fn(IndexPath, &T) -> ListItem + 'static,
{
    let id = id.into();
    let list = list_state(id.clone(), window, cx, init, on_select, false);
    let popover = cx.weak_entity();
    let field = window.use_keyed_state((id, "search"), cx, |window, cx| {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        focus_on_open(input.focus_handle(cx), popover, window);
        let list = list.clone();
        let subscription = window.subscribe(&input, cx, move |input, event, window, cx| {
            if matches!(event, InputEvent::Change) {
                let query = input.read(cx).value();
                list.update(cx, |list, cx| list.set_query(&query, window, cx));
            }
        });
        SearchField { input, _subscription: subscription }
    });
    let search = FilterSearch {
        input: field.read(cx).input.clone(),
        list: list.clone(),
    };
    (List::new(&list), search)
}

fn list_state<T, Row>(
    id: impl Into<ElementId>,
    window: &mut Window,
    cx: &mut Context<PopoverState>,
    init: impl FnOnce() -> Options<T, Row>,
    on_select: impl Fn(T::Value, &mut Window, &mut App) + 'static,
    searchable: bool,
) -> Entity<ListState<Rows<T, Row>>>
where
    T: SearchableListItem + 'static,
    Row: Fn(IndexPath, &T) -> ListItem + 'static,
{
    let popover = cx.weak_entity();
    let picker = window.use_keyed_state(id, cx, |window, cx| {
        let Options {
            items,
            render_row,
            first_visible,
            empty_label,
            empty_color,
            dismiss,
        } = init();
        let list = cx.new(|cx| {
            let mut list = ListState::new(
                Rows {
                    items: SearchableVec::new(items),
                    render_row,
                    empty_label,
                    empty_color,
                },
                window,
                cx,
            )
            .searchable(searchable);
            if let Some(first) = first_visible {
                let index = IndexPath::new(first);
                list.set_selected_index(Some(index), window, cx);
                list.scroll_to_item(index, ScrollStrategy::Top, window, cx);
            }
            list
        });
        if searchable {
            focus_on_open(list.focus_handle(cx), popover.clone(), window);
        }
        let subscription = window.subscribe(&list, cx, move |list, event, window, cx| {
            let ListEvent::Confirm(index) = event else {
                return;
            };
            let Some(item) = list.read(cx).delegate().items.item(*index) else {
                return;
            };
            let value = item.value().clone();
            let close = |window: &mut Window, cx: &mut App| {
                let _ = popover.update(cx, |popover, cx| popover.dismiss(window, cx));
            };
            match dismiss {
                DismissOnConfirm::BeforeSelection => {
                    close(window, cx);
                    on_select(value, window, cx);
                }
                DismissOnConfirm::AfterSelection => {
                    on_select(value, window, cx);
                    close(window, cx);
                }
            }
        });
        Picker { list, _subscription: subscription }
    });
    picker.read(cx).list.clone()
}

fn focus_on_open(focus: FocusHandle, popover: WeakEntity<PopoverState>, window: &mut Window) {
    window.on_next_frame(move |window, cx| {
        if popover.upgrade().is_some_and(|popover| popover.read(cx).is_open()) {
            window.focus(&focus, cx);
        }
    });
}

pub struct FilterSearch<T, Row>
where
    T: SearchableListItem + 'static,
    Row: Fn(IndexPath, &T) -> ListItem + 'static,
{
    input: Entity<InputState>,
    list: Entity<ListState<Rows<T, Row>>>,
}

impl<T, Row> FilterSearch<T, Row>
where
    T: SearchableListItem + 'static,
    Row: Fn(IndexPath, &T) -> ListItem + 'static,
{
    pub fn render(&self, cx: &App) -> impl IntoElement {
        let focus = self.list.focus_handle(cx);
        div()
            .px_1p5()
            .border_b_1()
            .border_color(cx.theme().border)
            .capture_action({
                let focus = focus.clone();
                move |_: &MoveDown, window, cx| {
                    focus.dispatch_action(&SelectDown, window, cx);
                    cx.stop_propagation();
                }
            })
            .capture_action({
                let focus = focus.clone();
                move |_: &MoveUp, window, cx| {
                    focus.dispatch_action(&SelectUp, window, cx);
                    cx.stop_propagation();
                }
            })
            .capture_action({
                let focus = focus.clone();
                move |action: &Enter, window, cx| {
                    focus.dispatch_action(&Confirm { secondary: action.secondary }, window, cx);
                    cx.stop_propagation();
                }
            })
            .on_action(move |_: &Escape, window, cx| {
                focus.dispatch_action(&Cancel, window, cx);
                cx.stop_propagation();
            })
            .child(
                Input::new(&self.input)
                    .small()
                    .prefix(Icon::new(IconName::Search).text_color(cx.theme().muted_foreground))
                    .cleanable(true)
                    .p_0()
                    .appearance(false),
            )
    }

    pub fn replace_items(&self, items: Vec<T>, window: &mut Window, cx: &mut App) {
        let query = self.input.read(cx).value();
        self.list.update(cx, |list, cx| {
            list.delegate_mut().items = items.into();
            list.set_query(&query, window, cx);
            list.scroll_to_item(IndexPath::new(0), ScrollStrategy::Top, window, cx);
        });
        window.focus(&self.input.focus_handle(cx), cx);
    }
}

pub struct Rows<T, Row> {
    items: SearchableVec<T>,
    render_row: Row,
    empty_label: &'static str,
    empty_color: Option<Hsla>,
}

impl<T, Row> ListDelegate for Rows<T, Row>
where
    T: SearchableListItem + 'static,
    Row: Fn(IndexPath, &T) -> ListItem + 'static,
{
    type Item = ListItem;

    fn items_count(&self, section: usize, _: &App) -> usize {
        self.items.items_count(section)
    }

    fn render_item(
        &mut self,
        index: IndexPath,
        _: &mut Window,
        _: &mut Context<ListState<Self>>,
    ) -> Option<ListItem> {
        Some((self.render_row)(index, self.items.item(index)?))
    }

    fn render_empty(&mut self, _: &mut Window, cx: &mut Context<ListState<Self>>) -> impl IntoElement {
        let mut palette = super::settings::panel_palette(cx);
        if let Some(color) = self.empty_color {
            let color: gpui::Rgba = color.into();
            palette.muted = u32::from(color) >> 8;
        }
        div().w_full().child(Surface {
            id: "picker-empty".into(),
            model: EmptyResults(self.empty_label),
            palette,
            slots: vec![],
        })
    }

    fn perform_search(
        &mut self,
        query: &str,
        window: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> Task<()> {
        self.items.perform_search(query, window, cx)
    }

    fn set_selected_index(
        &mut self,
        _: Option<IndexPath>,
        _: &mut Window,
        _: &mut Context<ListState<Self>>,
    ) {
    }
}
