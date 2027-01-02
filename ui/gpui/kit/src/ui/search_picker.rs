use std::{cell::RefCell, rc::Rc};

use gpui_kit::{
    App, Context, ElementId, Entity, FocusHandle, Focusable, Hsla, ScrollStrategy, SharedString,
    Subscription, Task, WeakEntity, Window,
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

trait PickerRow {
    fn title(&self) -> SharedString;
    fn matches(&self, query: &str) -> bool;
}

impl<T: SearchableListItem + 'static> PickerRow for T {
    fn title(&self) -> SharedString {
        SearchableListItem::title(self)
    }

    fn matches(&self, query: &str) -> bool {
        SearchableListItem::matches(self, query)
    }
}

#[derive(Clone)]
struct ErasedPickerItem {
    index: usize,
    row: Rc<dyn PickerRow>,
}

impl SearchableListItem for ErasedPickerItem {
    type Value = usize;

    fn title(&self) -> SharedString {
        self.row.title()
    }

    fn value(&self) -> &usize {
        &self.index
    }

    fn matches(&self, query: &str) -> bool {
        self.row.matches(query)
    }
}

fn erased_items<T: SearchableListItem + 'static>(items: &[T]) -> SearchableVec<ErasedPickerItem> {
    SearchableVec::new(
        items
            .iter()
            .enumerate()
            .map(|(index, item)| ErasedPickerItem { index, row: Rc::new(item.clone()) })
            .collect::<Vec<_>>(),
    )
}

struct Picker<T: 'static> {
    list: Entity<ListState<Rows>>,
    items: Rc<RefCell<Vec<T>>>,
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
) -> List<Rows>
where
    T: SearchableListItem + 'static,
    Row: Fn(IndexPath, &T) -> ListItem + 'static,
{
    let (list, _) = list_state(id, window, cx, init, on_select, true);
    List::new(&list)
}

pub fn list_with_filters<T, Row>(
    id: impl Into<ElementId>,
    window: &mut Window,
    cx: &mut Context<PopoverState>,
    init: impl FnOnce() -> Options<T, Row>,
    on_select: impl Fn(T::Value, &mut Window, &mut App) + 'static,
    placeholder: &'static str,
) -> (List<Rows>, FilterSearch<T>)
where
    T: SearchableListItem + 'static,
    Row: Fn(IndexPath, &T) -> ListItem + 'static,
{
    let id = id.into();
    let (list, items) = list_state(id.clone(), window, cx, init, on_select, false);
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
        items,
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
) -> (Entity<ListState<Rows>>, Rc<RefCell<Vec<T>>>)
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
        let store = Rc::new(RefCell::new(items));
        let erased = erased_items(&store.borrow());
        let render_store = Rc::clone(&store);
        let list = cx.new(|cx| {
            let mut list = ListState::new(
                Rows {
                    items: erased,
                    render_row: Box::new(move |index, item_index| {
                        render_store
                            .borrow()
                            .get(item_index)
                            .map(|item| render_row(index, item))
                    }),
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
        let confirm_store = Rc::clone(&store);
        let subscription = window.subscribe(&list, cx, move |list, event, window, cx| {
            let ListEvent::Confirm(index) = event else {
                return;
            };
            let Some(item_index) = list.read(cx).delegate().items.item(*index).map(|item| item.index)
            else {
                return;
            };
            let Some(value) = confirm_store.borrow().get(item_index).map(|item| item.value().clone())
            else {
                return;
            };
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
        Picker { list, items: store, _subscription: subscription }
    });
    let state = picker.read(cx);
    (state.list.clone(), Rc::clone(&state.items))
}

fn focus_on_open(focus: FocusHandle, popover: WeakEntity<PopoverState>, window: &mut Window) {
    window.on_next_frame(move |window, cx| {
        if popover.upgrade().is_some_and(|popover| popover.read(cx).is_open()) {
            window.focus(&focus, cx);
        }
    });
}

pub struct FilterSearch<T>
where
    T: SearchableListItem + 'static,
{
    input: Entity<InputState>,
    list: Entity<ListState<Rows>>,
    items: Rc<RefCell<Vec<T>>>,
}

impl<T> FilterSearch<T>
where
    T: SearchableListItem + 'static,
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
        let erased = erased_items(&items);
        *self.items.borrow_mut() = items;
        self.list.update(cx, |list, cx| {
            list.delegate_mut().items = erased;
            list.set_query(&query, window, cx);
            list.scroll_to_item(IndexPath::new(0), ScrollStrategy::Top, window, cx);
        });
        window.focus(&self.input.focus_handle(cx), cx);
    }
}

pub struct Rows {
    items: SearchableVec<ErasedPickerItem>,
    render_row: Box<dyn Fn(IndexPath, usize) -> Option<ListItem>>,
    empty_label: &'static str,
    empty_color: Option<Hsla>,
}

impl ListDelegate for Rows {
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
        let item_index = self.items.item(index)?.index;
        (self.render_row)(index, item_index)
    }

    fn render_empty(&mut self, _: &mut Window, cx: &mut Context<ListState<Self>>) -> impl IntoElement {
        div()
            .p_3()
            .text_sm()
            .text_color(self.empty_color.unwrap_or_else(|| cx.theme().muted_foreground))
            .child(self.empty_label)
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
