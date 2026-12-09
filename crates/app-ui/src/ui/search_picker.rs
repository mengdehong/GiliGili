use gpui_kit::{
    App, Context, ElementId, Entity, Focusable, Hsla, ScrollStrategy, Subscription, Task, Window,
    component::{
        ActiveTheme, IndexPath,
        list::{List, ListDelegate, ListEvent, ListItem, ListState},
        popover::PopoverState,
        searchable_list::{SearchableListDelegate, SearchableListItem, SearchableVec},
    },
    div,
    prelude::*,
};

pub(crate) enum DismissOnConfirm {
    BeforeSelection,
    AfterSelection,
}

pub(crate) struct Options<T, Row> {
    pub(crate) items: Vec<T>,
    pub(crate) render_row: Row,
    pub(crate) first_visible: Option<usize>,
    pub(crate) empty_label: &'static str,
    pub(crate) empty_color: Option<Hsla>,
    pub(crate) dismiss: DismissOnConfirm,
}

struct Picker<D: ListDelegate + 'static> {
    list: Entity<ListState<D>>,
    _subscription: Subscription,
}

pub(crate) fn list<T, Row>(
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
            .searchable(true);
            if let Some(first) = first_visible {
                list.scroll_to_item(IndexPath::new(first), ScrollStrategy::Top, window, cx);
            }
            list
        });
        let focus = list.read(cx).focus_handle(cx);
        let open = popover.clone();
        window.on_next_frame(move |window, cx| {
            if open
                .upgrade()
                .is_some_and(|popover| popover.read(cx).is_open())
            {
                window.focus(&focus, cx);
            }
        });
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
        Picker {
            list,
            _subscription: subscription,
        }
    });
    List::new(&picker.read(cx).list)
}

pub(crate) struct Rows<T, Row> {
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

    fn render_empty(
        &mut self,
        _: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> impl IntoElement {
        div()
            .p_3()
            .text_sm()
            .text_color(
                self.empty_color
                    .unwrap_or_else(|| cx.theme().muted_foreground),
            )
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
