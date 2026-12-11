use gpui_kit::{
    AnyElement, App, ClickEvent, Context, Div, ElementId, Entity, FontWeight, Hsla, IntoElement, Rems,
    RenderOnce, SharedString, Subscription, Window,
    base::{Tab, Tabs, input::InputState},
    component::{
        ActiveTheme, IndexPath, Placement, Sizable, ThemeMode,
        button::Button,
        input::Input,
        searchable_list::{SearchableListItem, SearchableVec},
        select::{Select, SelectEvent, SelectState},
        switch::Switch,
        tooltip::{Tooltip, tooltip_at},
    },
    div,
    prelude::*,
    px, rems, transparent_black, white,
};

use ui_core::{actions::OpenSettings, navigation::SettingsSection};

use super::Palette;

pub const SECTION_GAP: Rems = rems(24. / 14.);
pub const SECTION_PADDING: f32 = 16.;
pub const LABEL_SIZE: Rems = rems(13. / 14.);
const HELP_SIZE: Rems = rems(12. / 14.);
const HELP_LINE_HEIGHT: Rems = rems(17. / 14.);

pub const CONTROL_HEIGHT: Rems = rems(2.);
pub const CONTROL_RADIUS: Rems = rems(6. / 14.);
pub const SELECT_WIDTH: Rems = rems(11.);

pub fn more_settings(section: SettingsSection, palette: Palette) -> Div {
    div()
        .pt_1()
        .border_t_1()
        .border_color(gpui_kit::rgb(palette.border))
        .child(
            more_settings_button(section, format!("更多{}设置", section.label()), palette)
                .w_full()
                .child(div().flex_1())
                .child(div().child("↗")),
        )
}

pub fn more_settings_button(
    section: SettingsSection,
    label: impl Into<SharedString>,
    palette: Palette,
) -> Button {
    super::chip("more-player-settings", label, false, palette).on_click(move |_, window, cx| {
        window.dispatch_action(Box::new(OpenSettings::Section(section)), cx)
    })
}

pub fn control_border(cx: &App) -> Hsla {
    cx.theme().foreground.alpha(0.08)
}

pub fn inset_input(state: &Entity<InputState>, cx: &App) -> Input {
    Input::new(state)
        .h(CONTROL_HEIGHT)
        .bg(cx.theme().background)
        .border_color(control_border(cx))
        .rounded(CONTROL_RADIUS)
}

pub fn settings_switch(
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

pub fn section(
    title: &'static str,
    aside: Option<AnyElement>,
    rows: impl IntoIterator<Item = impl IntoElement>,
    cx: &App,
) -> Div {
    section_with_heading(hint(title, cx).font_weight(FontWeight::MEDIUM), aside, Some(rows), cx)
}

pub fn section_with_heading(
    heading: impl IntoElement,
    aside: Option<AnyElement>,
    rows: Option<impl IntoIterator<Item = impl IntoElement>>,
    cx: &App,
) -> Div {
    let theme = cx.theme();
    let surface = match theme.mode {
        ThemeMode::Light => white(),
        ThemeMode::Dark => theme.background.blend(white().alpha(0.028)),
    };
    div()
        .flex()
        .flex_col()
        .gap_2()
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap_x_3()
                .px_1()
                .child(heading)
                .children(aside),
        )
        .children(rows.map(|rows| {
            div()
                .flex()
                .flex_col()
                .rounded(CONTROL_RADIUS)
                .border_1()
                .border_color(control_border(cx))
                .bg(surface)
                .children(rows.into_iter().enumerate().map(|(index, row)| {
                    div()
                        .min_w_0()
                        .when(index > 0, |row| row.border_t_1().border_color(control_border(cx)))
                        .child(row)
                }))
        }))
}

pub fn row_inset() -> Div {
    div()
        .min_w_0()
        .min_h(rems(44. / 14.))
        .px(rems(SECTION_PADDING / 14.))
        .py(rems(8. / 14.))
}

#[derive(Clone, Copy)]
pub enum RowLayout {
    Inline,
    Stacked,
}

pub struct SettingRow {
    title: SharedString,
    description: Option<AnyElement>,
    inline_note: Option<&'static str>,
    control: AnyElement,
    layout: RowLayout,
}

impl SettingRow {
    pub fn new(title: impl Into<SharedString>, control: impl IntoElement) -> Self {
        Self {
            title: title.into(),
            description: None,
            inline_note: None,
            control: control.into_any_element(),
            layout: RowLayout::Inline,
        }
    }

    pub fn description(mut self, description: Option<AnyElement>) -> Self {
        self.description = description;
        self
    }

    pub fn inline_note(mut self, note: Option<&'static str>) -> Self {
        self.inline_note = note;
        self
    }

    pub fn layout(mut self, layout: RowLayout) -> Self {
        self.layout = layout;
        self
    }

    pub fn render(self, cx: &App) -> Div {
        let stacked = matches!(self.layout, RowLayout::Stacked);
        row_inset()
            .flex()
            .gap_2()
            .when(stacked, |row| row.flex_col())
            .when(!stacked, |row| row.flex_wrap().items_center())
            .child(
                div()
                    .when(!stacked, |label| label.flex_1().min_w(rems(9.)).max_w_full())
                    .child(
                        div()
                            .text_size(LABEL_SIZE)
                            .line_height(rems(18. / 14.))
                            .child(self.title)
                            .when_some(self.inline_note, |label, note| {
                                label
                                    .flex()
                                    .flex_wrap()
                                    .items_baseline()
                                    .gap_x_1()
                                    .child(hint(format!("· {note}"), cx))
                            }),
                    )
                    .children(self.description.map(|description| hint_style(cx).child(description))),
            )
            .child(
                div()
                    .min_w_0()
                    .max_w_full()
                    .when(!stacked, |control| control.ml_auto().flex())
                    .child(self.control),
            )
    }
}

fn hint_style(cx: &App) -> Div {
    div()
        .text_size(HELP_SIZE)
        .line_height(HELP_LINE_HEIGHT)
        .text_color(cx.theme().muted_foreground)
}

pub fn hint(text: impl Into<SharedString>, cx: &App) -> Div {
    hint_style(cx).child(text.into())
}

pub fn form_grid(width: f32) -> Div {
    div()
        .grid()
        .grid_cols(if width >= 400. { 2 } else { 1 })
        .gap_x(rems(SECTION_PADDING / 14.))
        .gap_y_3()
}

pub fn form_status(changed: bool, error: Option<&str>, saved: &'static str, cx: &App) -> Div {
    if let Some(error) = error {
        hint(error.to_owned(), cx).text_color(cx.theme().danger)
    } else if changed {
        hint("有未保存的更改", cx).text_color(cx.theme().warning)
    } else {
        hint(saved, cx)
    }
}

pub fn action_footer(status: Option<Div>, actions: impl IntoElement) -> Div {
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_2()
        .children(status)
        .child(div().ml_auto().min_w_0().max_w_full().child(actions))
}

pub fn segmented_control(
    id: impl Into<ElementId>,
    labels: impl IntoIterator<Item = impl Into<SharedString>>,
    selected: Option<usize>,
    disabled: bool,
    change: impl Fn(&usize, &mut Window, &mut App) + 'static,
    cx: &App,
) -> Div {
    segmented_control_with_clicks(
        id,
        labels.into_iter().map(|label| (label, None)),
        selected,
        disabled,
        move |index, _, window, cx| change(&index, window, cx),
        cx,
    )
}

pub fn segmented_control_with_clicks(
    id: impl Into<ElementId>,
    options: impl IntoIterator<Item = (impl Into<SharedString>, Option<&'static str>)>,
    selected: Option<usize>,
    disabled: bool,
    click: impl Fn(usize, &ClickEvent, &mut Window, &mut App) + 'static,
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
    let click = std::rc::Rc::new(click);
    let options = options.into_iter();
    let tabs = Tabs::new(id)
        .flex()
        .flex_wrap()
        .items_center()
        .max_w_full()
        .gap(px(2.))
        .p(px(2.))
        .rounded(CONTROL_RADIUS)
        .bg(theme.tab_bar_segmented)
        .children(options.enumerate().map(|(index, (label, tooltip))| {
            let label = label.into();
            let click = click.clone();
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
                            let tab = if theme.is_dark() {
                                tab.bg(raised)
                            } else {
                                gpui_kit::component::tab::light_segment_thumb(tab)
                            };
                            tab.text_color(foreground).font_weight(FontWeight::MEDIUM)
                        })
                        .disabled(|tab| tab.opacity(0.55))
                })
                .child(div().min_w_0().truncate().child(label))
                .when_some(tooltip, |tab, text| {
                    tooltip_at(tab, Placement::Top, move |window, cx| {
                        Tooltip::new(text).m_1().build(window, cx)
                    })
                })
                .on_click(move |event, window, cx| click(index, event, window, cx))
        }));
    div().flex().max_w_full().child(tabs)
}

#[derive(Clone, PartialEq, Eq)]
pub struct Choice<T> {
    value: T,
    label: SharedString,
}

impl<T> Choice<T> {
    pub fn new(value: T, label: impl Into<SharedString>) -> Self {
        Self { value, label: label.into() }
    }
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
    Searchable(Rems),
    Dropdown(Rems),
}

#[derive(IntoElement)]
pub struct SettingsChoice<I: SearchableListItem + PartialEq + 'static> {
    id: ElementId,
    title: &'static str,
    items: Vec<I>,
    current: I::Value,
    placeholder: SharedString,
    presentation: ChoicePresentation,
    disabled: bool,
    muted: bool,
    change: Box<OnSelect<I::Value>>,
}

pub fn choice<T: Clone + Eq + 'static, V: 'static>(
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
        options
            .into_iter()
            .map(|(value, label)| Choice { value, label: label.into() }),
        current,
        change,
        cx,
    )
}

impl<I: SearchableListItem + PartialEq + 'static> SettingsChoice<I>
where
    I::Value: 'static,
{
    pub fn new<V: 'static>(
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
            muted: false,
            change: Box::new(move |value, window, cx| {
                let _ = view.update(cx, |view, cx| change(view, value, window, cx));
            }),
        }
    }

    pub fn searchable(mut self, width: Rems) -> Self {
        self.presentation = ChoicePresentation::Searchable(width);
        self
    }

    pub fn dropdown(mut self, width: Rems) -> Self {
        self.presentation = ChoicePresentation::Dropdown(width);
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn muted(mut self, muted: bool) -> Self {
        self.muted = muted;
        self
    }
}

impl<I: SearchableListItem + PartialEq + 'static> RenderOnce for SettingsChoice<I>
where
    I::Value: 'static,
{
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let index = self.items.iter().position(|item| item.value() == &self.current);
        if matches!(self.presentation, ChoicePresentation::Adaptive)
            && (2..=4).contains(&self.items.len())
        {
            let labels = self.items.iter().map(SearchableListItem::title).collect::<Vec<_>>();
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
        let searchable = matches!(self.presentation, ChoicePresentation::Searchable(_));
        let width = match self.presentation {
            ChoicePresentation::Adaptive => SELECT_WIDTH,
            ChoicePresentation::Searchable(width) | ChoicePresentation::Dropdown(width) => width,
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
            select.update(cx, |select, cx| select.set_selected_value(&self.current, window, cx));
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
                    .when(self.muted, |select| select.text_color(cx.theme().muted_foreground))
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

pub fn action_flow() -> Div {
    div().flex().flex_wrap().items_center().gap_2()
}
