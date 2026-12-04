use gpui_kit::{
    App, Context, Div, ElementId, Entity, Hsla, IntoElement, Rems, RenderOnce, SharedString,
    Subscription, WeakEntity, Window,
    assets::IconName,
    base::input::InputState,
    component::{
        ActiveTheme, Disableable, IndexPath,
        button::{Button, ButtonVariants},
        input::Input,
        searchable_list::{SearchableListItem, SearchableVec},
        select::{Select, SelectEvent, SelectState},
        switch::Switch,
        tab::TabBar,
    },
    div,
    prelude::*,
    rems,
};

use super::typography::{CONTROL_HEIGHT, CONTROL_RADIUS};
use crate::{MainView, preferences::Settings};

pub(super) const SELECT_WIDTH: Rems = rems(11.);

pub(super) fn control_border(cx: &App) -> Hsla {
    cx.theme().foreground.alpha(0.08)
}

pub(super) fn inset_input(state: &Entity<InputState>, cx: &App) -> Input {
    Input::new(state)
        .bg(cx.theme().background)
        .border_color(control_border(cx))
        .rounded(rems(0.45))
}

pub(crate) fn segmented<T: Copy + Eq + 'static, const N: usize>(
    id: &'static str,
    options: [(T, &'static str); N],
    current: T,
    change: impl Fn(&mut MainView, T, &mut Window, &mut Context<MainView>) + 'static,
    cx: &Context<MainView>,
) -> TabBar {
    crate::ui::page::segmented_filter(id, cx)
        .children(options.map(|(_, label)| label))
        .when_some(
            options.iter().position(|(value, _)| *value == current),
            TabBar::selected_index,
        )
        .on_click(cx.listener(move |view, &index: &usize, window, cx| {
            change(view, options[index].0, window, cx);
        }))
}

#[derive(Clone, PartialEq, Eq)]
struct Choice<T> {
    value: T,
    label: SharedString,
}

impl<T: Clone + Eq + 'static> SearchableListItem for Choice<T> {
    type Value = T;

    fn title(&self) -> SharedString {
        self.label.clone()
    }

    fn value(&self) -> &T {
        &self.value
    }
}

struct Picker<T: Clone + Eq + 'static> {
    items: Vec<Choice<T>>,
    select: Entity<SelectState<SearchableVec<Choice<T>>>>,
    _subscription: Subscription,
}

type OnSelect<T> = dyn Fn(&mut MainView, T, &mut Window, &mut Context<MainView>);

#[derive(IntoElement)]
pub(super) struct SettingsSelect<T: Clone + Eq + 'static> {
    id: ElementId,
    title: &'static str,
    items: Vec<Choice<T>>,
    current: Choice<T>,
    searchable: bool,
    view: WeakEntity<MainView>,
    change: Box<OnSelect<T>>,
}

pub(super) fn dropdown<T: Clone + Eq + 'static>(
    id: impl Into<ElementId>,
    title: &'static str,
    options: impl IntoIterator<Item = (T, impl Into<SharedString>)>,
    current: (T, impl Into<SharedString>),
    change: impl Fn(&mut MainView, T, &mut Window, &mut Context<MainView>) + 'static,
    cx: &Context<MainView>,
) -> SettingsSelect<T> {
    SettingsSelect {
        id: id.into(),
        title,
        items: options
            .into_iter()
            .map(|(value, label)| Choice {
                value,
                label: label.into(),
            })
            .collect(),
        current: Choice {
            value: current.0,
            label: current.1.into(),
        },
        searchable: false,
        view: cx.weak_entity(),
        change: Box::new(change),
    }
}

impl<T: Clone + Eq + 'static> SettingsSelect<T> {
    pub(super) fn searchable(mut self) -> Self {
        self.searchable = true;
        self
    }
}

impl<T: Clone + Eq + 'static> RenderOnce for SettingsSelect<T> {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let index = self
            .items
            .iter()
            .position(|item| item.value == self.current.value);
        let selected = index.map(|index| &self.items[index].value);
        let index = index.map(IndexPath::new);
        let picker = window.use_keyed_state(self.id.clone(), cx, |window, cx| {
            let select = cx.new(|cx| {
                SelectState::new(SearchableVec::new(self.items.clone()), index, window, cx)
                    .searchable(self.searchable)
            });
            let view = self.view;
            let change = self.change;
            let subscription = window.subscribe(&select, cx, move |_, event, window, cx| {
                if let SelectEvent::Confirm(Some(value)) = event {
                    let _ = view.update(cx, |view, cx| change(view, value.clone(), window, cx));
                }
            });
            Picker {
                items: self.items.clone(),
                select,
                _subscription: subscription,
            }
        });
        let select = picker.read(cx).select.clone();
        if picker.read(cx).items != self.items {
            select.update(cx, |select, cx| {
                select.set_items(SearchableVec::new(self.items.clone()), window, cx)
            });
            picker.update(cx, |picker, _| picker.items = self.items.clone());
        }
        if select.read(cx).selected_value() != selected {
            select.update(cx, |select, cx| {
                select.set_selected_value(&self.current.value, window, cx)
            });
        }
        div()
            .w(if self.searchable {
                rems(16.)
            } else {
                SELECT_WIDTH
            })
            .max_w_full()
            .child(
                Select::new(&select)
                    .id(self.id)
                    .accessibility_label(self.title)
                    .placeholder(self.current.label)
                    .when(self.searchable, |select| {
                        select
                            .search_placeholder("搜索字体")
                            .h(CONTROL_HEIGHT)
                            .rounded(CONTROL_RADIUS)
                    })
                    .bg(cx.theme().background)
                    .border_color(control_border(cx))
                    .when(!self.searchable, |select| select.rounded(rems(0.45)))
                    .w_full(),
            )
    }
}

impl MainView {
    pub(super) fn settings_toggle(
        &self,
        id: &'static str,
        label: &'static str,
        enabled: bool,
        value: fn(&mut Settings) -> &mut bool,
        cx: &Context<Self>,
    ) -> Switch {
        Switch::new(id)
            .accessibility_label(label)
            .checked(enabled)
            .on_change(cx.listener(move |view, &checked, window, cx| {
                view.edit_settings(window, cx, |settings| *value(settings) = checked);
            }))
    }

    pub(super) fn stepper(
        id: &'static str,
        label: &'static str,
        value_mut: fn(&mut Settings) -> &mut u16,
        value: u16,
        range: (u16, u16, u16),
        unit: &'static str,
        cx: &Context<Self>,
    ) -> Div {
        step_control(
            id,
            label,
            value,
            range,
            format!("{value}{unit}"),
            move |view, next, window, cx| {
                view.edit_settings(window, cx, |settings| *value_mut(settings) = next);
            },
            cx,
        )
    }
}

pub(super) fn step_control(
    id: &'static str,
    label: &'static str,
    value: u16,
    range: (u16, u16, u16),
    display: String,
    change: impl Fn(&mut MainView, u16, &mut Window, &mut Context<MainView>) + 'static,
    cx: &Context<MainView>,
) -> Div {
    let change = std::rc::Rc::new(change);
    let (minimum, maximum, step) = range;
    let adjust = |increase, name, icon| {
        let next = if increase {
            value.saturating_add(step).min(maximum)
        } else {
            value.saturating_sub(step).max(minimum)
        };
        let change = change.clone();
        Button::new(name)
            .ghost()
            .size(rems(2.))
            .icon(icon)
            .disabled(next == value)
            .accessibility_label(format!("{name}{label}"))
            .on_click(cx.listener(move |view, _, window, cx| change(view, next, window, cx)))
    };
    let control = div()
        .id(id)
        .flex()
        .items_center()
        .border_1()
        .border_color(control_border(cx))
        .rounded_md()
        .bg(cx.theme().background)
        .child(adjust(false, "减小", IconName::Minus))
        .child(
            div()
                .w(rems(5.25))
                .px_2()
                .text_sm()
                .text_center()
                .whitespace_nowrap()
                .border_x_1()
                .border_color(control_border(cx))
                .line_height(rems(2.))
                .font_family(cx.theme().mono_font_family.clone())
                .child(display),
        )
        .child(adjust(true, "增大", IconName::Plus));
    div().flex().child(control)
}
