use gpui_kit::{
    Anchor, Context, ElementId, IntoElement, SharedString, Window,
    assets::IconName,
    component::{
        ActiveTheme, Disableable, Sizable,
        button::{Button, ButtonVariants},
        menu::{DropdownMenu, PopupMenuItem},
        switch::Switch,
        tab::TabBar,
    },
    div,
    prelude::*,
    rems,
};

use crate::{MainView, preferences::Settings};

pub(super) fn segmented<T: Copy + Eq + 'static, const N: usize>(
    id: &'static str,
    options: [(T, &'static str); N],
    current: T,
    change: impl Fn(&mut MainView, T, &mut Window, &mut Context<MainView>) + 'static,
    cx: &Context<MainView>,
) -> TabBar {
    TabBar::new(id)
        .segmented()
        .small()
        .max_w_full()
        .border_1()
        .border_color(cx.theme().border)
        .bg(cx.theme().accent)
        .children(options.map(|(_, label)| label))
        .when_some(
            options.iter().position(|(value, _)| *value == current),
            TabBar::selected_index,
        )
        .on_click(cx.listener(move |view, &index: &usize, window, cx| {
            change(view, options[index].0, window, cx);
        }))
}

pub(super) fn dropdown<T: Copy + Eq + 'static>(
    id: impl Into<ElementId>,
    title: &'static str,
    options: impl IntoIterator<Item = (T, impl Into<SharedString>)>,
    current: (T, impl Into<SharedString>),
    change: impl Fn(&mut MainView, T, &mut Window, &mut Context<MainView>) + 'static,
    cx: &Context<MainView>,
) -> impl IntoElement {
    let (selected, label) = (current.0, current.1.into());
    let items: Vec<_> = options
        .into_iter()
        .map(|(value, label)| (value, label.into()))
        .collect();
    let change = std::rc::Rc::new(change);
    let view = cx.weak_entity();
    Button::new(id)
        .outline()
        .accessibility_label(format!("{title} · {label}"))
        .label(label)
        .dropdown_caret(true)
        .min_w(rems(7.))
        .max_w_full()
        .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
            items
                .iter()
                .fold(menu.scrollable(true), |menu, (value, label)| {
                    let value = *value;
                    let view = view.clone();
                    let change = change.clone();
                    menu.item(
                        PopupMenuItem::new(label.clone())
                            .checked(value == selected)
                            .on_click(move |_, window, cx| {
                                let _ = view.update(cx, |view, cx| change(view, value, window, cx));
                            }),
                    )
                })
        })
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
    ) -> impl IntoElement {
        let (minimum, maximum, step) = range;
        let adjust = |increase: bool, name, icon| {
            let next = move |value: u16| {
                if increase {
                    value.saturating_add(step).min(maximum)
                } else {
                    value.saturating_sub(step).max(minimum)
                }
            };
            Button::new(name)
                .ghost()
                .size(rems(2.))
                .icon(icon)
                .disabled(next(value) == value)
                .accessibility_label(format!("{name}{label}"))
                .on_click(cx.listener(move |view, _, window, cx| {
                    view.edit_settings(window, cx, |settings| {
                        let value = value_mut(settings);
                        *value = next(*value);
                    });
                }))
        };
        div()
            .id(id)
            .flex()
            .items_center()
            .border_1()
            .border_color(cx.theme().border)
            .rounded_md()
            .bg(cx.theme().muted)
            .child(adjust(false, "减小", IconName::Minus))
            .child(
                div()
                    .min_w(rems(5.))
                    .px_2()
                    .text_sm()
                    .text_center()
                    .whitespace_nowrap()
                    .border_x_1()
                    .border_color(cx.theme().border)
                    .line_height(rems(2.))
                    .font_family(cx.theme().mono_font_family.clone())
                    .child(format!("{value}{unit}")),
            )
            .child(adjust(true, "增大", IconName::Plus))
    }
}
