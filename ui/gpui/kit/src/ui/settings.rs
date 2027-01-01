use std::{cell::RefCell, rc::Rc};

use gpui_kit::{
    AnyElement, App, Context, Div, ElementId, Entity, FontWeight, Hsla, IntoElement, Rems, RenderOnce,
    SharedString, Stateful, Subscription, Window,
    assets::IconName,
    base::{Tab, Tabs, input::InputState},
    component::{
        ActiveTheme, Icon, IndexPath, Selectable, Sizable, ThemeMode,
        button::{Button, ButtonVariants},
        input::Input,
        searchable_list::{SearchableListItem, SearchableVec},
        select::{Select, SelectEvent, SelectState},
        switch::Switch,
        tooltip::{ManagedTooltipExt, Tooltip},
    },
    div,
    prelude::*,
    px, rems, rgb, transparent_black, white,
};

use ui_core::{actions::OpenSettings, navigation::SettingsSection};

use super::Palette;

pub const READING_WIDTH: f32 = ui_core::design::SETTINGS_WIDTH;
pub const SECTION_GAP: Rems = rems(28. / 14.);
pub const SECTION_PADDING: f32 = 16.;
pub const LABEL_SIZE: Rems = rems(13. / 14.);
const HELP_SIZE: Rems = rems(12. / 14.);
pub const HELP_LINE_HEIGHT: Rems = rems(17. / 14.);

pub use super::{CONTROL_HEIGHT, CONTROL_RADIUS_PX};
pub const CONTROL_RADIUS: Rems = rems(CONTROL_RADIUS_PX / 14.);
pub const SEGMENT_RADIUS: Rems = super::rem(CONTROL_RADIUS_PX - 1.);
pub const SELECT_WIDTH: Rems = rems(11.);

pub fn reading_scale(viewport: f32, scale: f32) -> f32 {
    let extra = (viewport / scale - 1200.) / 6000.;
    scale * (1. + extra.clamp(0., 0.2))
}

pub fn more_settings(section: SettingsSection, palette: Palette) -> Div {
    div().pt_1().border_t_1().border_color(palette.panel_border()).child(
        super::player::menu_button(more_settings_button(
            section,
            format!("更多{}设置", section.label()),
            palette,
        ))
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

pub fn control_surface(cx: &App) -> Hsla {
    let theme = cx.theme();
    theme.input_surface.unwrap_or(if theme.is_dark() {
        theme.background
    } else {
        theme.popover
    })
}

pub fn input_surface(cx: &App) -> Hsla {
    let theme = cx.theme();
    if theme.is_dark() && Palette::wallpaper(cx).is_none() {
        theme.button
    } else {
        control_surface(cx)
    }
}

pub fn toggle_chip(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    accessible_label: impl Into<SharedString>,
    selected: bool,
    palette: Palette,
) -> Button {
    let label = label.into();
    let colors = SegmentColors::from_palette(palette);
    super::secondary_button(id)
        .px_4()
        .when(!label.is_empty(), |button| button.label(label))
        .flex_none()
        .accessibility_label(accessible_label)
        .toggled(selected)
        .selected(selected)
        .text_color(colors.muted)
        .when(!selected, |button| {
            button.when_some(colors.unselected_chip_bg(), |button, bg| button.bg(bg))
        })
        .when(selected, |button| {
            button
                .bg(colors.selected())
                .active(|style| style.bg(colors.pressed()))
                .text_color(colors.selected_ink)
                .font_weight(colors.selected_weight())
                .border_color(colors.selected_border())
        })
}

pub fn removable_chip(id: impl Into<ElementId>, label: &str, accessible_label: String) -> Button {
    Button::new(id)
        .secondary()
        .outline()
        .rounded_full()
        .small()
        .max_w_full()
        .child(div().min_w_0().truncate().child(label.to_owned()))
        .child(gpui_kit::component::Icon::new(IconName::X).size(rems(12. / 14.)))
        .accessibility_label(accessible_label)
}

pub fn inset_input(state: &Entity<InputState>, cx: &App) -> Input {
    Input::new(state)
        .h(CONTROL_HEIGHT)
        .bg(input_surface(cx))
        .focus_bordered(true)
        .rounded(CONTROL_RADIUS)
}

pub fn settings_switch(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    checked: bool,
    cx: &App,
) -> Switch {
    super::switch(id, label, checked)
        .when_some(cx.try_global::<super::theme::SwitchOnFill>(), |toggle, fill| {
            toggle.color(fill.0)
        })
}

pub enum Entry {
    Page,
    Disclosure(bool),
}

pub fn disclosure_icon(expanded: bool) -> IconName {
    if expanded {
        IconName::ChevronUp
    } else {
        IconName::ChevronDown
    }
}

pub fn detail_entry(title: &'static str, summary: Div, entry: Entry) -> Button {
    let mut button = Button::new(title)
        .ghost()
        .w_full()
        .h(rems(44. / 14.))
        .px(rems(SECTION_PADDING / 14.))
        .accessibility_label(title);
    let icon = match entry {
        Entry::Page => IconName::ChevronRight,
        Entry::Disclosure(open) => {
            button = button.aria_expanded(open);
            disclosure_icon(open)
        }
    };
    button.child(
        div()
            .w_full()
            .flex()
            .items_center()
            .gap_2()
            .child(
                div()
                    .debug_selector(move || title.to_owned())
                    .flex_1()
                    .min_w(rems(6.))
                    .truncate()
                    .text_size(LABEL_SIZE)
                    .child(title),
            )
            .child(summary.min_w_0().max_w(rems(16.)))
            .child(Icon::new(icon).size(rems(12. / 14.)).flex_none()),
    )
}

pub fn grouped_controls(fields: impl IntoIterator<Item = (&'static str, AnyElement)>) -> Div {
    row_inset()
        .flex()
        .items_center()
        .flex_wrap()
        .gap_x_6()
        .gap_y_2()
        .children(fields.into_iter().map(|(label, control)| {
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(div().w(super::rem(82.)).flex_none().text_size(LABEL_SIZE).child(label))
                .child(control)
        }))
}

pub fn child_rows(cx: &App) -> Div {
    div().min_w_0().border_t_1().border_color(cx.theme().border)
}

pub fn section(
    title: &'static str,
    aside: Option<AnyElement>,
    rows: impl IntoIterator<Item = impl IntoElement>,
    cx: &App,
) -> Div {
    let heading = hint(title, cx).font_weight(FontWeight::MEDIUM).when(
        Palette::wallpaper(cx).is_some(),
        |heading| {
            heading
                .text_color(cx.theme().foreground)
                .font_weight(FontWeight::SEMIBOLD)
        },
    );
    div()
        .flex()
        .flex_col()
        .gap(rems(8. / 14.))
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
        .child(section_card(rows, cx))
}

pub fn section_card(rows: impl IntoIterator<Item = impl IntoElement>, cx: &App) -> Div {
    let theme = cx.theme();
    let (surface, edge, divider) = if let Some(palette) = Palette::wallpaper(cx) {
        let alpha = palette.interface_alpha();
        (
            palette.surface_fill().into(),
            white().alpha(alpha * if palette.is_dark() { 0.10 } else { 0.32 }),
            theme.foreground.alpha(alpha * 0.12),
        )
    } else {
        let surface = match theme.mode {
            ThemeMode::Light => white(),
            ThemeMode::Dark => theme.background.blend(white().alpha(0.028)),
        };
        (surface, theme.border, theme.border)
    };
    div()
        .flex()
        .flex_col()
        .rounded(CONTROL_RADIUS)
        .border_1()
        .border_color(edge)
        .bg(surface)
        .when_some(Palette::wallpaper(cx), |card, palette| {
            card.text_color(gpui_kit::rgb(palette.panel_ink()))
        })
        .children(rows.into_iter().enumerate().map(|(index, row)| {
            div()
                .min_w_0()
                .when(index > 0, |row| row.border_t_1().border_color(divider))
                .child(row)
        }))
}

pub fn row_inset() -> Div {
    div()
        .min_w_0()
        .min_h(rems(44. / 14.))
        .px(rems(SECTION_PADDING / 14.))
        .py(rems(8. / 14.))
}

pub fn status_row(content: Div) -> Div {
    row_inset().flex().flex_col().justify_center().child(content)
}

#[derive(Clone, Copy)]
pub enum RowLayout {
    Inline,
    Editor,
}

pub struct SettingRow {
    title: SharedString,
    leading: Option<AnyElement>,
    status: Option<AnyElement>,
    help: Option<SharedString>,
    control: AnyElement,
    layout: RowLayout,
}

impl SettingRow {
    pub fn new(title: impl Into<SharedString>, control: impl IntoElement) -> Self {
        Self {
            title: title.into(),
            leading: None,
            status: None,
            help: None,
            control: control.into_any_element(),
            layout: RowLayout::Inline,
        }
    }

    pub fn leading(mut self, element: impl IntoElement) -> Self {
        self.leading = Some(element.into_any_element());
        self
    }

    pub fn status(mut self, status: Option<AnyElement>) -> Self {
        self.status = status;
        self
    }

    pub fn help(mut self, text: impl Into<SharedString>) -> Self {
        let text = text.into();
        self.help = (!text.is_empty()).then_some(text);
        self
    }

    pub fn layout(mut self, layout: RowLayout) -> Self {
        self.layout = layout;
        self
    }

    pub fn render(self, cx: &App) -> Div {
        let editor = matches!(self.layout, RowLayout::Editor);
        let label = setting_label(self.title, self.help, cx);
        let label = match self.leading {
            Some(leading) => div()
                .flex()
                .items_center()
                .gap_2()
                .child(leading)
                .child(label)
                .into_any_element(),
            None => label,
        };
        let mut status = self.status.map(|status| hint_style(cx).min_w_0().child(status));
        row_inset()
            .flex()
            .gap_2()
            .items_center()
            .when(!editor, |row| row.flex_wrap())
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_start()
                    .min_w_0()
                    .when(editor, |label| {
                        label
                            .self_start()
                            .min_h(CONTROL_HEIGHT)
                            .justify_center()
                            .w(rems(11.))
                            .max_w(gpui_kit::relative(0.38))
                    })
                    .when(!editor, |label| label.flex_1().min_w(rems(9.)).max_w_full())
                    .child(label),
            )
            .child(
                div()
                    .min_w_0()
                    .max_w_full()
                    .when(editor, |control| control.flex_1().flex().flex_col().gap_1())
                    .when(!editor, |control| {
                        control
                            .ml_auto()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .justify_end()
                            .gap_3()
                    })
                    .when(!editor, |row| row.children(status.take()))
                    .child(self.control)
                    .children(status),
            )
    }
}

pub fn setting_label(
    title: impl Into<SharedString>,
    help: Option<SharedString>,
    cx: &App,
) -> AnyElement {
    let title = title.into();
    let text = div()
        .debug_selector(|| title.to_string())
        .text_size(LABEL_SIZE)
        .when(Palette::wallpaper(cx).is_some(), |label| {
            label.font_weight(FontWeight::MEDIUM)
        })
        .line_height(rems(18. / 14.))
        .child(title.clone());
    if let Some(help) = help {
        let help = if help.ends_with('。') {
            SharedString::from(help.trim_end_matches('。').to_owned())
        } else {
            help
        };
        let foreground = cx.theme().foreground;
        let hint = |help: SharedString| {
            move |window: &mut Window, cx: &mut App| {
                let help = help.clone();
                Tooltip::element(move |_, _| {
                    div().debug_selector(|| help.to_string()).child(help.clone())
                })
                .max_w(window.viewport_size().width - px(32.))
                .build(window, cx)
            }
        };
        div()
            .id(title.clone())
            .group("setting-help")
            .flex()
            .items_center()
            .gap_1()
            .min_w_0()
            .child(text.id("label").min_w_0().managed_tooltip(hint(help.clone())))
            .child(
                div()
                    .id("help")
                    .debug_selector(|| format!("help-{help}"))
                    .flex()
                    .items_center()
                    .h(rems(18. / 14.))
                    .flex_none()
                    .text_color(foreground.alpha(0.4))
                    .group_hover("setting-help", move |style| style.text_color(foreground.alpha(0.8)))
                    .child(Icon::new(IconName::Info).size(rems(12. / 14.)))
                    .managed_tooltip(hint(help)),
            )
            .into_any_element()
    } else {
        text.into_any_element()
    }
}

fn hint_style(cx: &App) -> Div {
    div()
        .text_size(HELP_SIZE)
        .line_height(HELP_LINE_HEIGHT)
        .text_color(cx.theme().muted_foreground)
        .when_some(Palette::wallpaper(cx), |hint, palette| {
            hint.text_color(gpui_kit::rgb(palette.panel_muted()))
                .font_weight(FontWeight::MEDIUM)
        })
}

pub fn hint(text: impl Into<SharedString>, cx: &App) -> Div {
    hint_style(cx).child(text.into())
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

pub fn segmented_control(
    id: impl Into<ElementId>,
    labels: impl IntoIterator<Item = impl Into<SharedString>>,
    selected: Option<usize>,
    disabled: bool,
    change: impl Fn(&usize, &mut Window, &mut App) + 'static,
    cx: &App,
) -> Div {
    let theme = cx.theme();
    let palette = Palette::wallpaper(cx);
    let thumb = theme.segmented_thumb;
    let selected_ink = palette.map_or(theme.ring, |p| gpui_kit::rgb(p.panel_accent()).into());
    let (foreground, muted, raised, hover, ring) = (
        theme.foreground,
        palette.map_or(theme.muted_foreground, |p| gpui_kit::rgb(p.panel_muted()).into()),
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
        .bg(theme.tab_bar_segmented)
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
                            let tab = if let Some(fill) = thumb {
                                tab.bg(fill)
                            } else if theme.is_dark() {
                                tab.bg(raised)
                            } else {
                                gpui_kit::component::tab::light_segment_thumb(tab)
                            };
                            tab.text_color(if thumb.is_some() { selected_ink } else { foreground })
                                .font_weight(theme.selected_tab_weight.unwrap_or(FontWeight::MEDIUM))
                        })
                        .disabled(|tab| tab.opacity(0.55))
                })
                .child(div().min_w_0().truncate().child(label))
                .on_click(move |_, window, cx| change(&index, window, cx))
        }));
    div().flex().max_w_full().child(tabs)
}

#[derive(Clone, Copy)]
pub struct SegmentColors {
    pub ink: Hsla,
    pub selected_ink: Hsla,
    pub muted: Hsla,
    selected: Hsla,
    hover_selected: Hsla,
    hover_unselected: Hsla,
    pressed: Hsla,
    divider: Hsla,
    selected_border: Hsla,
    unselected_chip_bg: Option<Hsla>,
    selected_weight: FontWeight,
}

impl SegmentColors {
    pub fn from_palette(palette: Palette) -> Self {
        use ui_core::design::theme::{LightSegmentPalette, light_translucent_segment, shade};

        let ink: Hsla = rgb(palette.panel_ink()).into();
        let muted: Hsla = rgb(palette.panel_muted()).into();
        if palette.is_dark() {
            return Self::dark(ink, muted);
        }
        if palette.has_wallpaper() {
            let alpha = palette.interface_alpha();
            let accent = palette.panel_accent();
            let base = light_translucent_segment(palette.selection, accent);
            return Self {
                ink,
                selected_ink: ink,
                muted,
                selected: rgb(base).opacity(0.28 + 0.56 * alpha).into(),
                hover_selected: rgb(shade(base, accent, 10)).opacity(0.36 + 0.54 * alpha).into(),
                hover_unselected: rgb(base).opacity(0.14 + 0.24 * alpha).into(),
                pressed: rgb(shade(base, accent, 18)).opacity(0.42 + 0.52 * alpha).into(),
                divider: rgb(accent).opacity(0.22 + 0.14 * alpha).into(),
                selected_border: rgb(accent).opacity(0.22 + 0.20 * alpha).into(),
                unselected_chip_bg: None,
                selected_weight: FontWeight::MEDIUM,
            };
        }
        Self::light_solid(
            LightSegmentPalette::new(palette.popover, palette.selection, palette.accent, palette.ink),
            palette.popover,
            palette.accent,
            ink,
            muted,
        )
    }

    pub fn from_theme(cx: &App) -> Self {
        use ui_core::design::theme::LightSegmentPalette;

        if let Some(palette) = Palette::wallpaper(cx) {
            return Self::from_palette(palette);
        }
        let theme = cx.theme();
        if theme.is_dark() {
            return Self::dark(theme.foreground, theme.muted_foreground);
        }
        let hex = |color: Hsla| {
            let rgb = color.to_rgb();
            let ch = |v: f32| (v.clamp(0., 1.) * 255.).round() as u32;
            (ch(rgb.r) << 16) | (ch(rgb.g) << 8) | ch(rgb.b)
        };
        let popover = hex(theme.popover);
        let selection = hex(theme.selection);
        let accent = hex(theme.link);
        let ink = hex(theme.foreground);
        Self::light_solid(
            LightSegmentPalette::new(popover, selection, accent, ink),
            popover,
            accent,
            theme.foreground,
            theme.muted_foreground,
        )
    }

    fn dark(ink: Hsla, muted: Hsla) -> Self {
        Self {
            ink,
            selected_ink: ink,
            muted,
            selected: ink.opacity(0.09),
            hover_selected: ink.opacity(0.13),
            hover_unselected: ink.opacity(0.045),
            pressed: ink.opacity(0.16),
            divider: ink.opacity(0.16),
            selected_border: transparent_black(),
            unselected_chip_bg: None,
            selected_weight: FontWeight::MEDIUM,
        }
    }

    fn light_solid(
        tone: ui_core::design::theme::LightSegmentPalette,
        popover: u32,
        accent: u32,
        ink: Hsla,
        muted: Hsla,
    ) -> Self {
        Self {
            ink,
            selected_ink: rgb(tone.selected_ink).into(),
            muted,
            selected: rgb(tone.selected).into(),
            hover_selected: rgb(tone.hover_selected).into(),
            hover_unselected: rgb(tone.hover_unselected).into(),
            pressed: rgb(tone.pressed).into(),
            divider: rgb(tone.divider).into(),
            selected_border: rgb(accent).opacity(0.32).into(),
            unselected_chip_bg: Some(rgb(popover).into()),
            selected_weight: FontWeight::NORMAL,
        }
    }

    pub fn selected(self) -> Hsla {
        self.selected
    }

    pub fn hover(self, selected: bool) -> Hsla {
        if selected {
            self.hover_selected
        } else {
            self.hover_unselected
        }
    }

    pub fn pressed(self) -> Hsla {
        self.pressed
    }

    pub fn divider(self) -> Hsla {
        self.divider
    }

    fn selected_border(self) -> Hsla {
        self.selected_border
    }

    fn unselected_chip_bg(self) -> Option<Hsla> {
        self.unselected_chip_bg
    }

    pub fn selected_weight(self) -> FontWeight {
        self.selected_weight
    }
}

pub struct ToggleSegment {
    selected: bool,
    button: Button,
    wrapper: Option<Stateful<Div>>,
}

impl ToggleSegment {
    pub fn new(button: Button, selected: bool) -> Self {
        Self { selected, button, wrapper: None }
    }

    pub fn configure(mut self, configure: impl FnOnce(Button) -> Button) -> Self {
        self.button = configure(self.button);
        self
    }

    pub fn wrap(mut self, wrapper: Stateful<Div>) -> Self {
        self.wrapper = Some(wrapper);
        self
    }
}

pub fn joined_segments(
    mut group: Div,
    buttons: impl IntoIterator<Item = ToggleSegment>,
    selected_divider: Hsla,
    unselected_divider: Hsla,
) -> Div {
    let mut buttons = buttons.into_iter().peekable();
    let mut previous = None;
    while let Some(segment) = buttons.next() {
        let next = buttons.peek().map(|next| next.selected);
        let edges = ui_core::navigation::SegmentEdges::for_selection(previous, segment.selected, next);
        if edges.divider_left {
            let divider = if segment.selected {
                selected_divider
            } else {
                unselected_divider
            };
            group = group.child(div().w(px(1.)).ml(-px(1.)).h(super::rem(16.)).flex_none().bg(divider));
        }
        let button = segment
            .button
            .when(!edges.round_left, |button| button.rounded_l(px(0.)))
            .when(!edges.round_right, |button| button.rounded_r(px(0.)));
        group = match segment.wrapper {
            Some(wrapper) => group.child(wrapper.child(button)),
            None => group.child(button),
        };
        previous = Some(segment.selected);
    }
    group
}

pub fn preference_segments(
    id: impl Into<ElementId>,
    labels: impl IntoIterator<Item = impl Into<SharedString>>,
    selected: Option<usize>,
    disabled: bool,
    change: impl Fn(&usize, &mut Window, &mut App) + 'static,
    cx: &App,
) -> Div {
    let tab = preference_tab(selected, disabled, cx);
    let change = std::rc::Rc::new(change);
    let mut tabs = Tabs::new(id)
        .flex()
        .flex_auto()
        .flex_wrap()
        .min_w_0()
        .min_h(CONTROL_HEIGHT)
        .border_1()
        .border_color(cx.theme().input)
        .rounded(CONTROL_RADIUS)
        .bg(input_surface(cx));
    for (index, label) in labels.into_iter().enumerate() {
        let change = change.clone();
        tabs = tabs
            .child(tab(index, label.into()).on_click(move |_, window, cx| change(&index, window, cx)));
    }
    div().flex().max_w_full().child(tabs)
}

fn preference_tab(
    selected: Option<usize>,
    disabled: bool,
    cx: &App,
) -> impl Fn(usize, SharedString) -> Tab {
    let theme = cx.theme();
    let colors = SegmentColors::from_theme(cx);
    let divider = theme.border;
    move |index, label| {
        let chosen = selected == Some(index);
        let active_ink = if chosen { colors.selected_ink } else { colors.ink };
        Tab::new(("choice", index))
            .accessibility_label(label.clone())
            .selected(chosen)
            .disabled(disabled)
            .relative()
            .flex_1()
            .min_h(super::rem(24.))
            .px(super::rem(5.))
            .whitespace_nowrap()
            .text_size(HELP_SIZE)
            .text_color(colors.muted)
            .border_1()
            .border_color(transparent_black())
            .rounded(SEGMENT_RADIUS)
            .when(chosen, |tab| {
                tab.bg(colors.selected())
                    .text_color(colors.selected_ink)
                    .font_weight(colors.selected_weight())
            })
            .when(disabled, |tab| tab.opacity(0.55))
            .when(!disabled, |tab| {
                tab.hover(move |tab| tab.bg(colors.hover(chosen)).text_color(active_ink))
                    .active(|tab| tab.bg(colors.pressed()).text_color(colors.selected_ink))
                    .focus_visible(|tab| tab.border_color(theme.ring))
            })
            .when(index > 0 && !chosen && selected != Some(index - 1), |tab| {
                tab.child(div().absolute().left(-px(1.)).w(px(1.)).h(super::rem(14.)).bg(divider))
            })
            .child(label)
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct Choice<T> {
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

trait ChoiceRow {
    fn title(&self) -> SharedString;
    fn display_title(&self) -> Option<AnyElement>;
    fn render(&self, window: &mut Window, cx: &mut App) -> AnyElement;
    fn render_highlighted(&self, query: &str, window: &mut Window, cx: &mut App) -> AnyElement;
    fn matches(&self, query: &str) -> bool;
}

impl<I: SearchableListItem + 'static> ChoiceRow for I {
    fn title(&self) -> SharedString {
        SearchableListItem::title(self)
    }

    fn display_title(&self) -> Option<AnyElement> {
        SearchableListItem::display_title(self)
    }

    fn render(&self, window: &mut Window, cx: &mut App) -> AnyElement {
        SearchableListItem::render(self, window, cx).into_any_element()
    }

    fn render_highlighted(&self, query: &str, window: &mut Window, cx: &mut App) -> AnyElement {
        SearchableListItem::render_highlighted(self, query, window, cx).into_any_element()
    }

    fn matches(&self, query: &str) -> bool {
        SearchableListItem::matches(self, query)
    }
}

#[derive(Clone)]
struct ErasedChoice {
    index: usize,
    row: Rc<dyn ChoiceRow>,
}

impl SearchableListItem for ErasedChoice {
    type Value = usize;

    fn title(&self) -> SharedString {
        self.row.title()
    }

    fn display_title(&self) -> Option<AnyElement> {
        self.row.display_title()
    }

    fn render(&self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        self.row.render(window, cx)
    }

    fn render_highlighted(&self, query: &str, window: &mut Window, cx: &mut App) -> impl IntoElement {
        self.row.render_highlighted(query, window, cx)
    }

    fn value(&self) -> &usize {
        &self.index
    }

    fn matches(&self, query: &str) -> bool {
        self.row.matches(query)
    }
}

fn erased_choices<I: SearchableListItem + 'static>(items: &[I]) -> SearchableVec<ErasedChoice> {
    SearchableVec::new(
        items
            .iter()
            .enumerate()
            .map(|(index, item)| ErasedChoice { index, row: Rc::new(item.clone()) })
            .collect::<Vec<_>>(),
    )
}

struct Picker<I: SearchableListItem + 'static> {
    items: Vec<I>,
    values: Rc<RefCell<Vec<I::Value>>>,
    select: Entity<SelectState<SearchableVec<ErasedChoice>>>,
    _subscription: Subscription,
}

type OnSelect<T> = dyn Fn(T, &mut Window, &mut App);

#[derive(Clone)]
enum ChoicePresentation {
    Adaptive,
    Searchable(Rems, SharedString),
    Dropdown(gpui_kit::Length),
}

#[derive(IntoElement)]
pub struct SettingsChoice<I: SearchableListItem + PartialEq + 'static> {
    id: ElementId,
    title: &'static str,
    items: Vec<I>,
    current: I::Value,
    placeholder: SharedString,
    presentation: ChoicePresentation,
    dropdown_height: Rems,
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
            dropdown_height: CONTROL_HEIGHT,
            disabled: false,
            muted: false,
            change: Box::new(move |value, window, cx| {
                let _ = view.update(cx, |view, cx| change(view, value, window, cx));
            }),
        }
    }

    pub fn searchable(mut self, width: Rems, placeholder: impl Into<SharedString>) -> Self {
        self.presentation = ChoicePresentation::Searchable(width, placeholder.into());
        self
    }

    pub fn dropdown(mut self, width: impl Into<gpui_kit::Length>) -> Self {
        self.presentation = ChoicePresentation::Dropdown(width.into());
        self
    }

    pub fn dropdown_height(mut self, height: Rems) -> Self {
        self.dropdown_height = height;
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
        let selected_index = self.items.iter().position(|item| item.value() == &self.current);
        if matches!(self.presentation, ChoicePresentation::Adaptive)
            && (2..=4).contains(&self.items.len())
        {
            let labels = self.items.iter().map(SearchableListItem::title).collect::<Vec<_>>();
            return preference_segments(
                self.id,
                labels,
                selected_index,
                self.disabled,
                move |&position, window, cx| {
                    if Some(position) != selected_index {
                        (self.change)(self.items[position].value().clone(), window, cx);
                    }
                },
                cx,
            )
            .into_any_element();
        }
        let index = selected_index.map(IndexPath::new);
        let search_placeholder = match &self.presentation {
            ChoicePresentation::Searchable(_, placeholder) => Some(placeholder.clone()),
            _ => None,
        };
        let searchable = search_placeholder.is_some();
        let width = match self.presentation {
            ChoicePresentation::Adaptive => SELECT_WIDTH.into(),
            ChoicePresentation::Searchable(width, _) => width.into(),
            ChoicePresentation::Dropdown(width) => width,
        };
        let picker = window.use_keyed_state(self.id.clone(), cx, |window, cx| {
            let values = Rc::new(RefCell::new(
                self.items.iter().map(|item| item.value().clone()).collect::<Vec<_>>(),
            ));
            let select = cx.new(|cx| {
                SelectState::new(erased_choices(&self.items), index, window, cx)
                    .searchable(searchable)
            });
            let change = self.change;
            let chosen_values = Rc::clone(&values);
            let subscription = window.subscribe(&select, cx, move |_, event, window, cx| {
                if let SelectEvent::Confirm(Some(chosen)) = event {
                    let value = chosen_values.borrow().get(*chosen).cloned();
                    if let Some(value) = value {
                        change(value, window, cx);
                    }
                }
            });
            Picker {
                items: self.items.clone(),
                values,
                select,
                _subscription: subscription,
            }
        });
        let select = picker.read(cx).select.clone();
        let items_changed = picker.read(cx).items != self.items;
        if items_changed {
            let next_values = self.items.iter().map(|item| item.value().clone()).collect::<Vec<_>>();
            let next_choices = erased_choices(&self.items);
            picker.update(cx, |picker, _| {
                picker.items = self.items.clone();
                *picker.values.borrow_mut() = next_values;
            });
            select.update(cx, |select, cx| select.set_items(next_choices, window, cx));
        }
        if items_changed || select.read(cx).selected_value().copied() != selected_index {
            select.update(cx, |select, cx| match selected_index {
                Some(idx) => select.set_selected_value(&idx, window, cx),
                None => select.set_selected_index(None, window, cx),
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
                    .when_some(search_placeholder, |select, placeholder| {
                        select.search_placeholder(placeholder)
                    })
                    .when(self.muted, |select| select.text_color(cx.theme().muted_foreground))
                    .bg(input_surface(cx))
                    .h(self.dropdown_height)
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

#[cfg(all(test, debug_assertions))]
mod tests {
    use super::*;
    use gpui_kit::{Modifiers, TestAppContext, TestDispatcher, component::Root, point};
    use std::time::Duration;

    #[test]
    fn reading_controls_grow_only_inside_the_form_and_respect_interface_zoom() {
        struct Form;

        impl Render for Form {
            fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                window.set_rem_size(crate::ui::BASE_REM_SIZE);
                let control =
                    |id: &'static str| div().size(CONTROL_HEIGHT).debug_selector(move || id.into());
                div()
                    .child(crate::ui::page::scaled_content(reading_scale(2400., 1.), control("form")))
                    .child(crate::ui::page::scaled_content(
                        reading_scale(2400., 1.),
                        div().flex().child(
                            div().debug_selector(|| "toggle".into()).child(settings_switch(
                                "test-toggle",
                                "开关",
                                true,
                                cx,
                            )),
                        ),
                    ))
                    .child(control("toolbar"))
            }
        }

        let mut app = TestAppContext::build(TestDispatcher::new(0), None);
        app.update(gpui_kit::init);
        let (_, cx) = app.add_window_view(|_, _| Form);
        cx.run_until_parked();
        let form = cx.debug_bounds("form").unwrap().size.height;
        let toolbar = cx.debug_bounds("toolbar").unwrap().size.height;
        assert!((form - toolbar * 1.2).abs() <= px(1.));
        assert_eq!(toolbar, px(28.));
        let toggle = cx.debug_bounds("toggle").unwrap();
        assert!((toggle.size.width - toolbar * 1.2).abs() <= px(1.));
        assert_eq!(reading_scale(960., 1.), 1.);
        assert_eq!(reading_scale(4800., 1.), 1.2);
        assert_eq!(reading_scale(2400., 2.), 2.);
        assert_eq!(reading_scale(3600., 2.), reading_scale(1800., 1.) * 2.);
    }

    struct Rows;

    impl Render for Rows {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let control = || div().size(CONTROL_HEIGHT);
            div()
                .w(px(600.))
                .child(
                    SettingRow::new(
                        "标题关键词",
                        div()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .child(
                                div()
                                    .w_full()
                                    .h(CONTROL_HEIGHT)
                                    .debug_selector(|| "keyword-input".into()),
                            )
                            .child(
                                div()
                                    .w_full()
                                    .h(CONTROL_HEIGHT)
                                    .debug_selector(|| "keyword-tags".into()),
                            ),
                    )
                    .layout(RowLayout::Editor)
                    .render(cx),
                )
                .child(
                    SettingRow::new(
                        "服务器地址",
                        div().w_full().h(CONTROL_HEIGHT).debug_selector(|| "address".into()),
                    )
                    .help("HTTPS")
                    .layout(RowLayout::Editor)
                    .render(cx),
                )
                .child(
                    SettingRow::new(
                        "私人用户 ID",
                        div().w_full().h(CONTROL_HEIGHT).debug_selector(|| "user-id".into()),
                    )
                    .layout(RowLayout::Editor)
                    .render(cx),
                )
                .child(
                    SettingRow::new(
                        "最短片段时长",
                        div()
                            .w_full()
                            .h(CONTROL_HEIGHT)
                            .debug_selector(|| "compact-control".into()),
                    )
                    .help("秒")
                    .layout(RowLayout::Editor)
                    .render(cx)
                    .w(px(350.)),
                )
                .child(
                    SettingRow::new("普通设置", control())
                        .render(cx)
                        .debug_selector(|| "plain".into()),
                )
                .child(
                    SettingRow::new("设置标题", control().debug_selector(|| "control".into()))
                        .help("设置说明。")
                        .status(Some(
                            div()
                                .debug_selector(|| "status".into())
                                .child("当前状态")
                                .into_any_element(),
                        ))
                        .render(cx)
                        .debug_selector(|| "with-help".into()),
                )
        }
    }

    #[test]
    fn editor_rows_keep_aligned_controls_beside_labels() {
        let mut app = TestAppContext::build(TestDispatcher::new(0), None);
        app.update(gpui_kit::init);
        let rows = app.update(|cx| cx.new(|_| Rows));
        let (_, cx) = app.add_window_view(|window, cx| Root::new(rows, window, cx));
        cx.run_until_parked();
        let address = cx.debug_bounds("address").unwrap();
        let user = cx.debug_bounds("user-id").unwrap();
        let keywords = cx.debug_bounds("keyword-input").unwrap();
        let tags = cx.debug_bounds("keyword-tags").unwrap();
        assert_eq!(keywords.left(), user.left());
        assert_eq!(keywords.right(), user.right());
        assert!(tags.top() > keywords.bottom());
        assert_eq!(address.left(), user.left());
        assert_eq!(address.right(), user.right());
        for (title, control) in [
            ("标题关键词", keywords),
            ("服务器地址", address),
            ("最短片段时长", cx.debug_bounds("compact-control").unwrap()),
        ] {
            let label = cx.debug_bounds(title).unwrap();
            assert!(label.right() < control.left());
            assert!((label.center().y - control.center().y).abs() <= px(1.));
            assert!(control.size.width > px(150.));
        }
    }

    #[test]
    fn help_covers_title_and_badge_while_status_stays_by_control() {
        let mut app = TestAppContext::build(TestDispatcher::new(0), None);
        app.update(gpui_kit::init);
        let rows = app.update(|cx| cx.new(|_| Rows));
        let executor = app.executor();
        let (_, cx) = app.add_window_view(|window, cx| Root::new(rows, window, cx));
        cx.run_until_parked();
        let plain = cx.debug_bounds("plain").unwrap();
        let row = cx.debug_bounds("with-help").unwrap();
        let label = cx.debug_bounds("设置标题").unwrap();
        let status = cx.debug_bounds("status").unwrap();
        let control = cx.debug_bounds("control").unwrap();
        assert_eq!(plain.size.height, row.size.height);
        assert!(label.right() < row.center().x);
        let icon = cx.debug_bounds("help-设置说明").unwrap();
        assert!((label.center().y - icon.center().y).abs() <= px(0.5));
        assert!((status.center().y - control.center().y).abs() <= px(0.5));
        assert!(status.right() < control.left() && status.right() > control.left() - px(20.));
        for target in [
            label.center(),
            point(label.right() - px(4.), label.top() + px(4.)),
            icon.center(),
        ] {
            for (position, visible) in [(row.center(), false), (target, true)] {
                cx.simulate_mouse_move(position, None, Modifiers::default());
                cx.run_until_parked();
                executor.advance_clock(Duration::from_secs(1));
                cx.run_until_parked();
                assert_eq!(cx.debug_bounds("设置说明").is_some(), visible);
            }
        }
    }
}
