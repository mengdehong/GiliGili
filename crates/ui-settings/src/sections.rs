use std::{cell::Cell, collections::HashMap};

use gpui_kit::{
    Context, Div, Entity, FocusHandle, Focusable, FontWeight, IntoElement, Subscription, Window,
    assets::IconName,
    base::Button,
    component::{
        ActiveTheme, Icon, IndexPath,
        select::{Select, SelectEvent, SelectState},
    },
    div,
    prelude::*,
    px, rgb, transparent_black,
};

use crate::{
    SettingsEvent, SettingsView,
    ui::{
        Palette,
        icons::{sidebar_icon, sidebar_icon_asset},
        secondary_sidebar,
    },
};

use crate::ui::settings::{CONTROL_HEIGHT, CONTROL_RADIUS, control_border};

use super::{controls::Choice, media::StreamPreset};

const SETTINGS_SIDEBAR_WIDTH: f32 = 145.;
const SETTINGS_SIDEBAR_MIN_WIDTH: f32 = 135.;

use crate::Section;

fn section_picker_index(section: Section) -> Option<IndexPath> {
    Section::all().position(|item| item == section).map(IndexPath::new)
}

fn section_icon(section: Section) -> Icon {
    match section {
        Section::Accounts => sidebar_icon(IconName::CircleUser),
        Section::Appearance => sidebar_icon(IconName::Palette),
        Section::Navigation => sidebar_icon(IconName::PanelLeft),
        Section::Playback => sidebar_icon(IconName::CirclePlay),
        Section::Subtitles => sidebar_icon_asset("closed-captions-tag"),
        Section::Danmaku => sidebar_icon_asset("menu-scale"),
        Section::Feed => sidebar_icon(IconName::SlidersHorizontal),
        Section::Search => sidebar_icon(IconName::Search),
        Section::Community => sidebar_icon(IconName::MessagesSquare),
        Section::Messages => sidebar_icon(IconName::Inbox),
        Section::Desktop => sidebar_icon(IconName::Settings),
        Section::Shortcuts => sidebar_icon_asset("key-command"),
        Section::Network => sidebar_icon(IconName::Globe),
        Section::Data => sidebar_icon(IconName::HardDrive),
    }
}

#[derive(Default)]
pub(super) struct PlaybackPanel {
    pub(super) preset: StreamPreset,
    pub(super) advanced: bool,
}

pub(crate) struct Sections {
    pub(super) playback: Entity<PlaybackPanel>,
    pub(super) picker: Entity<SelectState<Vec<Choice<Section>>>>,
    _subscription: Subscription,
    focus: HashMap<Section, FocusHandle>,
    compact: Cell<bool>,
    requested_sidebar_width: Cell<Option<f32>>,
}

impl Sections {
    pub(crate) fn new(section: Section, window: &mut Window, cx: &mut Context<SettingsView>) -> Self {
        let picker = cx.new(|cx| {
            SelectState::new(
                Section::all()
                    .map(|item| Choice::new(item, item.label()))
                    .collect::<Vec<_>>(),
                section_picker_index(section),
                window,
                cx,
            )
        });
        let subscription = cx.subscribe_in(&picker, window, |view, picker, event, _, cx| {
            if let SelectEvent::Confirm(Some(section)) = event
                && view
                    .active
                    .as_ref()
                    .is_some_and(|active| active.visit.sections.picker == *picker)
            {
                cx.emit(SettingsEvent::SelectSection(*section));
            }
        });
        Self {
            playback: cx.new(|_| PlaybackPanel::default()),
            picker,
            _subscription: subscription,
            focus: Section::all()
                .map(|section| (section, cx.focus_handle().tab_stop(true)))
                .collect(),
            compact: Cell::new(false),
            requested_sidebar_width: Cell::default(),
        }
    }

    pub(super) fn sidebar_width(&self, available: f32) -> Option<f32> {
        secondary_sidebar::width(
            available,
            self.requested_sidebar_width.get().or(Some(SETTINGS_SIDEBAR_WIDTH)),
            SETTINGS_SIDEBAR_MIN_WIDTH,
        )
    }

    pub(super) fn resize_sidebar(&self, width: Option<f32>, available: f32) -> bool {
        let width = width
            .map(|width| secondary_sidebar::clamp_width(available, width, SETTINGS_SIDEBAR_MIN_WIDTH));
        self.requested_sidebar_width.replace(width) != width
    }

    pub(super) fn sidebar(
        &self,
        active: Section,
        width: f32,
        search: impl IntoElement,
        palette: Palette,
        scale: f32,
        cx: &Context<SettingsView>,
    ) -> Div {
        let accent = rgb(palette.accent);
        let surface = cx.theme().foreground.alpha(0.075);
        let hover = cx.theme().foreground.alpha(0.05);
        secondary_sidebar::panel(width, scale, cx)
            .border_color(control_border(cx))
            .child(div().flex_none().child(search))
            .child(
                div()
                    .id("settings-sections")
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .gap(px(14. * scale))
                    .children(Section::GROUPS.iter().map(|&(heading, sections)| {
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2. * scale))
                            .flex_none()
                            .child(
                                div()
                                    .px(px(10. * scale))
                                    .pb(px(3. * scale))
                                    .text_size(px(11. * scale))
                                    .line_height(px(16. * scale))
                                    .text_color(rgb(palette.muted))
                                    .child(heading),
                            )
                            .children(sections.iter().copied().map(|section| {
                                let selected = active == section;
                                Button::new(("settings-section", section as usize))
                                    .accessibility_label(section.label())
                                    .track_focus(&self.focus[&section])
                                    .aria_selected(selected)
                                    .flex()
                                    .items_center()
                                    .justify_start()
                                    .gap(px(9. * scale))
                                    .h(px(30. * scale))
                                    .px(px(10. * scale))
                                    .text_size(px(13. * scale))
                                    .rounded(CONTROL_RADIUS)
                                    .border_1()
                                    .border_color(transparent_black())
                                    .cursor_pointer()
                                    .text_color(rgb(palette.ink))
                                    .hover(move |item| item.bg(if selected { surface } else { hover }))
                                    .focus_visible(move |item| item.border_color(accent))
                                    .when(selected, |item| {
                                        item.bg(surface).font_weight(FontWeight::MEDIUM)
                                    })
                                    .child(
                                        section_icon(section).size(px(15. * scale)).text_color(
                                            if selected { accent } else { rgb(palette.muted) },
                                        ),
                                    )
                                    .child(div().min_w_0().truncate().child(section.label()))
                                    .on_click(cx.listener(move |_, _, _, cx| {
                                        cx.emit(SettingsEvent::SelectSection(section));
                                    }))
                            }))
                    })),
            )
    }

    pub(super) fn picker(&self, cx: &Context<SettingsView>) -> impl IntoElement {
        Select::new(&self.picker)
            .w_full()
            .bg(cx.theme().background)
            .border_color(control_border(cx))
            .rounded(CONTROL_RADIUS)
            .h(CONTROL_HEIGHT)
            .accessibility_label("设置分类")
    }

    pub(crate) fn update_layout(
        &self,
        active: Section,
        available: f32,
        window: &mut Window,
        cx: &mut Context<SettingsView>,
    ) {
        let compact = self.sidebar_width(available).is_none();
        if self.compact.replace(compact) == compact {
            return;
        }
        let picker = self.picker.read(cx).focus_handle(cx);
        let next = if compact && self.focus.values().any(|focus| focus.is_focused(window)) {
            Some(picker)
        } else if !compact && picker.contains_focused(window, cx) {
            Some(self.focus[&active].clone())
        } else {
            None
        };
        if let Some(next) = next {
            let weak = cx.weak_entity();
            window.defer(cx, move |window, cx| {
                if weak.upgrade().is_some() {
                    window.focus(&next, cx);
                }
            });
        }
    }

    pub(super) fn navigation_focus(&self, window: &Window, cx: &gpui_kit::App) -> Option<FocusHandle> {
        let picker = self.picker.read(cx).focus_handle(cx);
        if picker.contains_focused(window, cx) {
            return Some(picker);
        }
        self.focus.values().find(|focus| focus.is_focused(window)).cloned()
    }
}
