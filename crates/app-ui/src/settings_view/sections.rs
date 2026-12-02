use std::cell::Cell;

use gpui_kit::{
    Context, Div, Entity, FocusHandle, Focusable, FontWeight, Subscription, Window,
    component::{
        IndexPath, Selectable,
        button::{Button, ButtonVariants},
        searchable_list::SearchableListItem,
        select::{Select, SelectEvent, SelectState},
    },
    div,
    prelude::*,
    px, rgb,
};

use crate::{MainView, PageContent, ui::Palette};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum Section {
    #[default]
    Appearance,
    Navigation,
    Playback,
    Feed,
    Community,
    Desktop,
    Network,
    Data,
}

impl Section {
    pub(crate) const ALL: [Self; 8] = [
        Self::Appearance,
        Self::Navigation,
        Self::Playback,
        Self::Feed,
        Self::Community,
        Self::Desktop,
        Self::Network,
        Self::Data,
    ];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Appearance => "外观",
            Self::Navigation => "导航",
            Self::Playback => "播放",
            Self::Feed => "推荐与过滤",
            Self::Community => "社区与互动",
            Self::Desktop => "窗口与快捷键",
            Self::Network => "网络",
            Self::Data => "数据与备份",
        }
    }
}

impl SearchableListItem for Section {
    type Value = Self;

    fn title(&self) -> gpui_kit::SharedString {
        self.label().into()
    }

    fn value(&self) -> &Self {
        self
    }
}

pub(crate) struct Sections {
    picker: Entity<SelectState<Vec<Section>>>,
    _subscription: Subscription,
    focus: [FocusHandle; Section::ALL.len()],
    compact: Cell<bool>,
    selected: Cell<Section>,
}

impl Sections {
    pub(crate) fn new(window: &mut Window, cx: &mut Context<MainView>) -> Self {
        let picker = cx
            .new(|cx| SelectState::new(Section::ALL.to_vec(), Some(IndexPath::new(0)), window, cx));
        let subscription = cx.subscribe_in(&picker, window, |view, _, event, window, cx| {
            if let SelectEvent::Confirm(Some(section)) = event {
                view.select_settings_section(*section, window, cx);
            }
        });
        Self {
            picker,
            _subscription: subscription,
            focus: Section::ALL.map(|_| cx.focus_handle().tab_stop(true)),
            compact: Cell::new(false),
            selected: Cell::default(),
        }
    }

    pub(crate) fn selected(&self) -> Section {
        self.selected.get()
    }

    pub(crate) fn sidebar(&self, palette: Palette, scale: f32, cx: &Context<MainView>) -> Div {
        div()
            .w(px(176. * scale))
            .pr(px(12. * scale))
            .flex()
            .flex_col()
            .flex_none()
            .gap_1()
            .border_r_1()
            .border_color(rgb(palette.border))
            .children(
                Section::ALL
                    .into_iter()
                    .zip(&self.focus)
                    .map(|(section, focus)| {
                        let selected = self.selected.get() == section;
                        Button::new(("settings-section", section as usize))
                            .ghost()
                            .accessibility_label(section.label())
                            .child(div().w_full().text_left().child(section.label()))
                            .track_focus(focus)
                            .w_full()
                            .h(px(36. * scale))
                            .justify_start()
                            .selected(selected)
                            .when(selected, |button| {
                                button
                                    .bg(rgb(palette.selection))
                                    .text_color(rgb(palette.accent))
                                    .font_weight(FontWeight::MEDIUM)
                                    .border_l_2()
                                    .border_color(rgb(palette.accent))
                            })
                            .on_click(cx.listener(move |view, _, window, cx| {
                                view.select_settings_section(section, window, cx)
                            }))
                    }),
            )
    }

    pub(crate) fn picker(&self) -> Select<Vec<Section>> {
        Select::new(&self.picker)
            .w_full()
            .accessibility_label("设置分类")
    }

    pub(crate) fn update_layout(
        &self,
        compact: bool,
        window: &mut Window,
        cx: &mut Context<MainView>,
    ) {
        if self.compact.replace(compact) == compact {
            return;
        }
        let picker = self.picker.read(cx).focus_handle(cx);
        let next = if compact && self.focus.iter().any(|focus| focus.is_focused(window)) {
            Some(picker)
        } else if !compact && picker.contains_focused(window, cx) {
            Some(self.focus[self.selected.get() as usize].clone())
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
}

impl MainView {
    fn select_settings_section(
        &mut self,
        section: Section,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(page) = self.current_page() else {
            return;
        };
        let PageContent::Settings {
            sections, input, ..
        } = &page.content
        else {
            return;
        };
        if sections.selected.replace(section) != section {
            sections.picker.update(cx, |picker, cx| {
                picker.set_selected_index(Some(IndexPath::new(section as usize)), window, cx)
            });
        }
        if !input.read(cx).value().is_empty() {
            input.update(cx, |input, cx| input.set_value("", window, cx));
        }
        page.scroll.set_offset(Default::default());
        cx.notify();
    }
}
