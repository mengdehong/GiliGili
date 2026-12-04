use gpui_kit::{
    App, Context, Div, ElementId, Entity, FontWeight, Hsla, IntoElement, Rems, RenderOnce,
    SharedString, Subscription, Window,
    assets::IconName,
    base::{Tab, Tabs, input::InputState},
    component::{
        ActiveTheme, Disableable, IndexPath, Sizable,
        button::{Button, ButtonVariants},
        input::Input,
        searchable_list::{SearchableListItem, SearchableVec},
        select::{Select, SelectEvent, SelectState},
        switch::Switch,
    },
    div,
    prelude::*,
    px, rems, transparent_black,
};

use super::layout::hint;
use crate::{MainView, preferences::Settings};

pub(super) const SELECT_WIDTH: Rems = rems(11.);
pub(super) const CONTROL_HEIGHT: Rems = rems(2.);
pub(super) const CONTROL_RADIUS: Rems = rems(6. / 14.);

pub(super) fn control_border(cx: &App) -> Hsla {
    cx.theme().foreground.alpha(0.08)
}

pub(crate) fn inset_input(state: &Entity<InputState>, cx: &App) -> Input {
    Input::new(state)
        .h(CONTROL_HEIGHT)
        .bg(cx.theme().background)
        .border_color(control_border(cx))
        .rounded(CONTROL_RADIUS)
}

pub(super) fn numeric_input(state: &Entity<InputState>, unit: &'static str, cx: &App) -> Input {
    inset_input(state, cx).suffix(hint(unit, cx).pr_2())
}

pub(super) fn field(
    label: &'static str,
    help: Option<&'static str>,
    input: Input,
    cx: &App,
) -> Div {
    div()
        .min_w_0()
        .flex()
        .flex_col()
        .gap_1()
        .child(div().text_size(rems(13. / 14.)).child(label))
        .children(help.map(|help| hint(help, cx)))
        .child(input.w_full())
}

pub(super) fn segmented<T: Copy + Eq + 'static, const N: usize>(
    id: &'static str,
    options: [(T, &'static str); N],
    current: T,
    change: impl Fn(&mut MainView, T, &mut Window, &mut Context<MainView>) + 'static,
    cx: &Context<MainView>,
) -> Div {
    segmented_control(
        id,
        options.map(|(_, label)| label),
        options.iter().position(|(value, _)| *value == current),
        false,
        cx.listener(move |view, index: &usize, window, cx| {
            let value = options[*index].0;
            if value != current {
                change(view, value, window, cx);
            }
        }),
        cx,
    )
}

pub(super) fn segmented_control(
    id: impl Into<ElementId>,
    labels: impl IntoIterator<Item = impl Into<SharedString>>,
    selected: Option<usize>,
    disabled: bool,
    change: impl Fn(&usize, &mut Window, &mut App) + 'static,
    cx: &App,
) -> Div {
    let theme = cx.theme();
    let (foreground, muted, raised, hover, ring) = (
        theme.foreground,
        theme.muted_foreground,
        theme.popover.blend(theme.foreground.alpha(0.06)),
        theme.foreground.alpha(0.06),
        theme.ring,
    );
    let change = std::rc::Rc::new(change);
    let tabs = Tabs::new(id)
        .flex()
        .flex_wrap()
        .items_center()
        .max_w_full()
        .gap(px(2.))
        .p(px(2.))
        .rounded(CONTROL_RADIUS)
        .bg(theme.background)
        .border_1()
        .border_color(control_border(cx))
        .children(labels.into_iter().enumerate().map(|(index, label)| {
            let label = label.into();
            let change = change.clone();
            Tab::new(("choice", index))
                .accessibility_label(label.clone())
                .selected(selected == Some(index))
                .disabled(disabled)
                .flex()
                .items_center()
                .justify_center()
                .max_w_full()
                .whitespace_nowrap()
                .h(rems(24. / 14.))
                .px_2()
                .text_size(rems(12. / 14.))
                .text_color(muted)
                .rounded(rems(4. / 14.))
                .border_1()
                .border_color(transparent_black())
                .hover(move |tab| tab.bg(hover).text_color(foreground))
                .focus_visible(move |tab| tab.border_color(ring))
                .styles(|styles| {
                    styles
                        .selected(|tab| {
                            tab.bg(raised)
                                .text_color(foreground)
                                .font_weight(FontWeight::MEDIUM)
                        })
                        .disabled(|tab| tab.opacity(0.55))
                })
                .child(div().min_w_0().truncate().child(label))
                .on_click(move |_, window, cx| change(&index, window, cx))
        }));
    div().flex().max_w_full().child(tabs)
}

pub(crate) fn settings_switch(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    checked: bool,
    cx: &App,
) -> Switch {
    let theme = cx.theme();
    Switch::new(id)
        .accessibility_label(label)
        .small()
        .color(theme.background.blend(theme.ring.alpha(0.62)))
        .checked(checked)
}

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Choice<T> {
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

struct Picker<I: SearchableListItem + 'static> {
    items: Vec<I>,
    select: Entity<SelectState<SearchableVec<I>>>,
    _subscription: Subscription,
}

type OnSelect<T> = dyn Fn(T, &mut Window, &mut App);

#[derive(Clone, Copy)]
enum ChoicePresentation {
    Adaptive,
    Searchable,
    Dropdown(Rems),
}

#[derive(IntoElement)]
pub(crate) struct SettingsChoice<I: SearchableListItem + PartialEq + 'static> {
    id: ElementId,
    title: &'static str,
    items: Vec<I>,
    current: I::Value,
    placeholder: SharedString,
    presentation: ChoicePresentation,
    disabled: bool,
    change: Box<OnSelect<I::Value>>,
}

pub(super) fn choice<T: Clone + Eq + 'static, V: 'static>(
    id: impl Into<ElementId>,
    title: &'static str,
    options: impl IntoIterator<Item = (T, impl Into<SharedString>)>,
    current: (T, impl Into<SharedString>),
    change: impl Fn(&mut V, T, &mut Window, &mut Context<V>) + 'static,
    cx: &Context<V>,
) -> SettingsChoice<Choice<T>> {
    SettingsChoice::new(
        id,
        title,
        options.into_iter().map(|(value, label)| Choice {
            value,
            label: label.into(),
        }),
        current,
        change,
        cx,
    )
}

impl<I: SearchableListItem + PartialEq + 'static> SettingsChoice<I>
where
    I::Value: 'static,
{
    pub(crate) fn new<V: 'static>(
        id: impl Into<ElementId>,
        title: &'static str,
        items: impl IntoIterator<Item = I>,
        current: (I::Value, impl Into<SharedString>),
        change: impl Fn(&mut V, I::Value, &mut Window, &mut Context<V>) + 'static,
        cx: &Context<V>,
    ) -> Self {
        let view = cx.weak_entity();
        Self {
            id: id.into(),
            title,
            items: items.into_iter().collect(),
            current: current.0,
            placeholder: current.1.into(),
            presentation: ChoicePresentation::Adaptive,
            disabled: false,
            change: Box::new(move |value, window, cx| {
                let _ = view.update(cx, |view, cx| change(view, value, window, cx));
            }),
        }
    }

    pub(super) fn searchable(mut self) -> Self {
        self.presentation = ChoicePresentation::Searchable;
        self
    }

    pub(crate) fn dropdown(mut self, width: Rems) -> Self {
        self.presentation = ChoicePresentation::Dropdown(width);
        self
    }

    pub(crate) fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

impl<I: SearchableListItem + PartialEq + 'static> RenderOnce for SettingsChoice<I>
where
    I::Value: 'static,
{
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let index = self
            .items
            .iter()
            .position(|item| item.value() == &self.current);
        if matches!(self.presentation, ChoicePresentation::Adaptive)
            && (2..=4).contains(&self.items.len())
        {
            let labels = self
                .items
                .iter()
                .map(SearchableListItem::title)
                .collect::<Vec<_>>();
            return segmented_control(
                self.id,
                labels,
                index,
                self.disabled,
                move |&position, window, cx| {
                    if Some(position) != index {
                        (self.change)(self.items[position].value().clone(), window, cx);
                    }
                },
                cx,
            )
            .into_any_element();
        }
        let selected = index.map(|index| self.items[index].value());
        let index = index.map(IndexPath::new);
        let searchable = matches!(self.presentation, ChoicePresentation::Searchable);
        let width = match self.presentation {
            ChoicePresentation::Adaptive => SELECT_WIDTH,
            ChoicePresentation::Searchable => rems(16.),
            ChoicePresentation::Dropdown(width) => width,
        };
        let picker = window.use_keyed_state(self.id.clone(), cx, |window, cx| {
            let select = cx.new(|cx| {
                SelectState::new(SearchableVec::new(self.items.clone()), index, window, cx)
                    .searchable(searchable)
            });
            let change = self.change;
            let subscription = window.subscribe(&select, cx, move |_, event, window, cx| {
                if let SelectEvent::Confirm(Some(value)) = event {
                    change(value.clone(), window, cx);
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
                select.set_selected_value(&self.current, window, cx)
            });
        }
        div()
            .w(width)
            .max_w_full()
            .child(
                Select::new(&select)
                    .id(self.id)
                    .accessibility_label(self.title)
                    .placeholder(self.placeholder)
                    .when(searchable, |select| select.search_placeholder("搜索字体"))
                    .bg(cx.theme().background)
                    .border_color(control_border(cx))
                    .h(CONTROL_HEIGHT)
                    .rounded(CONTROL_RADIUS)
                    .disabled(self.disabled || self.items.len() <= 1)
                    .w_full(),
            )
            .into_any_element()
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
        settings_switch(id, label, enabled, cx).on_change(cx.listener(
            move |view, &checked, window, cx| {
                view.edit_settings(window, cx, |settings| *value(settings) = checked);
            },
        ))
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
        .rounded(CONTROL_RADIUS)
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
