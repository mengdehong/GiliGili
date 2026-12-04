use std::{cell::Cell, collections::HashMap};

use gpui_kit::{
    Context, Div, Entity, FocusHandle, Focusable, IntoElement, Subscription, Window,
    assets::IconName,
    component::{
        ActiveTheme, IndexPath,
        searchable_list::SearchableListItem,
        select::{Select, SelectEvent, SelectState},
    },
    div,
    prelude::*,
    px, rems, rgb,
};

use crate::{
    MainView, PageContent,
    ui::{Palette, secondary_sidebar},
};

use super::controls::control_border;

const MIN_SETTINGS_SIDEBAR_WIDTH: f32 = secondary_sidebar::MIN_WIDTH * 0.8;

#[derive(Clone, Copy, Default, Hash, PartialEq, Eq)]
pub(crate) enum Section {
    #[default]
    Accounts,
    Appearance,
    Navigation,
    Playback,
    Subtitles,
    Danmaku,
    Feed,
    Community,
    Messages,
    Desktop,
    Network,
    Data,
}

impl Section {
    const GROUPS: [(&'static str, [Self; 3]); 4] = [
        (
            "个人与界面",
            [Self::Accounts, Self::Appearance, Self::Navigation],
        ),
        ("观看体验", [Self::Playback, Self::Subtitles, Self::Danmaku]),
        ("内容与互动", [Self::Feed, Self::Community, Self::Messages]),
        ("应用与数据", [Self::Desktop, Self::Network, Self::Data]),
    ];

    fn all() -> impl Iterator<Item = Self> {
        Self::GROUPS.into_iter().flat_map(|(_, sections)| sections)
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Accounts => "账号与登录",
            Self::Appearance => "外观",
            Self::Navigation => "导航",
            Self::Playback => "播放",
            Self::Subtitles => "字幕",
            Self::Danmaku => "弹幕",
            Self::Feed => "推荐与过滤",
            Self::Community => "社区与互动",
            Self::Messages => "消息",
            Self::Desktop => "窗口与快捷键",
            Self::Network => "网络",
            Self::Data => "数据与备份",
        }
    }

    fn icon(self) -> IconName {
        match self {
            Self::Accounts => IconName::CircleUser,
            Self::Appearance => IconName::Palette,
            Self::Navigation => IconName::PanelLeft,
            Self::Playback => IconName::CirclePlay,
            Self::Subtitles => IconName::Captions,
            Self::Danmaku => IconName::MessagesSquare,
            Self::Feed => IconName::SlidersHorizontal,
            Self::Community => IconName::MessagesSquare,
            Self::Messages => IconName::Inbox,
            Self::Desktop => IconName::Frame,
            Self::Network => IconName::Globe,
            Self::Data => IconName::HardDrive,
        }
    }
}

#[derive(gpui_kit::Action, Clone, PartialEq)]
#[action(no_json)]
pub(crate) struct OpenSettings(pub(crate) Section);

pub(crate) fn more_settings(section: Section, palette: Palette) -> Div {
    let label = format!("更多{}设置 ↗", section.label());
    div()
        .pt_1()
        .border_t_1()
        .border_color(gpui_kit::rgb(palette.border))
        .child(
            crate::ui::chip("more-player-settings", label, false, palette)
                .w_full()
                .child(div().flex_1())
                .on_click(move |_, window, cx| {
                    window.dispatch_action(Box::new(OpenSettings(section)), cx)
                }),
        )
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
    focus: HashMap<Section, FocusHandle>,
    compact: Cell<bool>,
    selected: Cell<Section>,
    requested_sidebar_width: Cell<Option<f32>>,
}

impl Sections {
    pub(crate) fn new(window: &mut Window, cx: &mut Context<MainView>) -> Self {
        let picker = cx.new(|cx| {
            SelectState::new(
                Section::all().collect::<Vec<_>>(),
                Some(IndexPath::new(0)),
                window,
                cx,
            )
        });
        let subscription = cx.subscribe_in(&picker, window, |view, _, event, window, cx| {
            if let SelectEvent::Confirm(Some(section)) = event {
                view.select_settings_section(*section, window, cx);
            }
        });
        Self {
            picker,
            _subscription: subscription,
            focus: Section::all()
                .map(|section| (section, cx.focus_handle().tab_stop(true)))
                .collect(),
            compact: Cell::new(false),
            selected: Cell::default(),
            requested_sidebar_width: Cell::default(),
        }
    }

    pub(crate) fn selected(&self) -> Section {
        self.selected.get()
    }

    pub(super) fn sidebar_width(&self, available: f32) -> Option<f32> {
        secondary_sidebar::width(
            available,
            self.requested_sidebar_width.get(),
            MIN_SETTINGS_SIDEBAR_WIDTH,
        )
    }

    pub(super) fn resize_sidebar(&self, width: Option<f32>, available: f32) -> bool {
        let width = width.map(|width| {
            secondary_sidebar::clamp_width(available, width, MIN_SETTINGS_SIDEBAR_WIDTH)
        });
        self.requested_sidebar_width.replace(width) != width
    }

    pub(super) fn sidebar(
        &self,
        width: f32,
        search: impl IntoElement,
        palette: Palette,
        scale: f32,
        cx: &Context<MainView>,
    ) -> Div {
        let narrow = width < secondary_sidebar::MIN_WIDTH;
        secondary_sidebar::panel(width, scale, cx)
            .when(narrow, |sidebar| sidebar.pr(px(6. * scale)))
            .child(div().flex_none().child(search))
            .child(
                div()
                    .id("settings-sections")
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .gap(px(12. * scale))
                    .children(Section::GROUPS.map(|(heading, sections)| {
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4. * scale))
                            .flex_none()
                            .child(
                                div()
                                    .px(px(9. * scale))
                                    .text_size(px(12. * scale))
                                    .line_height(px(17. * scale))
                                    .text_color(rgb(palette.muted))
                                    .child(heading),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .rounded(px(8. * scale))
                                    .p(px(2. * scale))
                                    .bg(cx.theme().foreground.alpha(0.025))
                                    .children(sections.map(|section| {
                                        let selected = self.selected.get() == section;
                                        let focus = self.focus[&section].clone();
                                        secondary_sidebar::item(
                                            ("settings-section", section as usize),
                                            section.icon(),
                                            section.label(),
                                            selected,
                                            palette,
                                            scale,
                                            cx,
                                        )
                                        .h(px(30. * scale))
                                        .when(narrow, |item| item.px(px(4. * scale)))
                                        .track_focus(&focus)
                                        .on_click(
                                            cx.listener(move |view, _, window, cx| {
                                                window.focus(&focus, cx);
                                                view.select_settings_section(section, window, cx);
                                            }),
                                        )
                                    })),
                            )
                    })),
            )
    }

    pub(super) fn picker(&self, cx: &Context<MainView>) -> Select<Vec<Section>> {
        Select::new(&self.picker)
            .w_full()
            .bg(cx.theme().background)
            .border_color(control_border(cx))
            .rounded(rems(0.45))
            .accessibility_label("设置分类")
    }

    pub(crate) fn update_layout(
        &self,
        available: f32,
        window: &mut Window,
        cx: &mut Context<MainView>,
    ) {
        let compact = self.sidebar_width(available).is_none();
        if self.compact.replace(compact) == compact {
            return;
        }
        let picker = self.picker.read(cx).focus_handle(cx);
        let next = if compact && self.focus.values().any(|focus| focus.is_focused(window)) {
            Some(picker)
        } else if !compact && picker.contains_focused(window, cx) {
            Some(self.focus[&self.selected.get()].clone())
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
    pub(crate) fn open_settings_section(
        &mut self,
        section: Section,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.navigate(crate::navigation::Destination::Settings, window, cx);
        self.select_settings_section(section, window, cx);
    }

    pub(crate) fn select_settings_section(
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
            let index = Section::all()
                .position(|item| item == section)
                .map(IndexPath::new);
            sections.picker.update(cx, |picker, cx| {
                picker.set_selected_index(index, window, cx)
            });
        }
        if !input.read(cx).value().is_empty() {
            input.update(cx, |input, cx| input.set_value("", window, cx));
        }
        page.scroll.set_offset(Default::default());
        cx.notify();
    }
}
