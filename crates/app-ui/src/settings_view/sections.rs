use std::{cell::Cell, collections::HashMap};

use gpui_kit::{
    Context, Div, Entity, FocusHandle, Focusable, FontWeight, IntoElement, Subscription, Window,
    assets::IconName,
    base::Button,
    component::{
        ActiveTheme, Icon, IndexPath,
        searchable_list::SearchableListItem,
        select::{Select, SelectEvent, SelectState},
    },
    div,
    prelude::*,
    px, rgb, transparent_black,
};

use crate::{
    MainView, PageContent, PageState,
    navigation::{Destination, Page, Route},
    ui::{
        Palette,
        icons::{sidebar_icon, sidebar_icon_asset},
        secondary_sidebar,
    },
};

use crate::ui::settings::{CONTROL_HEIGHT, CONTROL_RADIUS, control_border};

use super::media::StreamPreset;

const SETTINGS_SIDEBAR_WIDTH: f32 = 145.;
const SETTINGS_SIDEBAR_MIN_WIDTH: f32 = 135.;

#[derive(Clone, Copy, Debug, Default, Hash, PartialEq, Eq)]
pub(crate) enum Section {
    #[default]
    Accounts,
    Appearance,
    Navigation,
    Playback,
    Subtitles,
    Danmaku,
    Feed,
    Search,
    Community,
    Messages,
    Desktop,
    Shortcuts,
    Network,
    Data,
}

impl Section {
    const GROUPS: &[(&'static str, &'static [Self])] = &[
        (
            "偏好",
            &[Self::Accounts, Self::Appearance, Self::Navigation],
        ),
        ("观看", &[Self::Playback, Self::Subtitles, Self::Danmaku]),
        (
            "内容",
            &[Self::Feed, Self::Search, Self::Community, Self::Messages],
        ),
        (
            "系统",
            &[Self::Desktop, Self::Shortcuts, Self::Network, Self::Data],
        ),
    ];

    fn all() -> impl Iterator<Item = Self> {
        Self::GROUPS
            .iter()
            .flat_map(|(_, sections)| sections.iter().copied())
    }

    fn picker_index(self) -> Option<IndexPath> {
        Self::all()
            .position(|section| section == self)
            .map(IndexPath::new)
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Accounts => "账号",
            Self::Appearance => "外观",
            Self::Navigation => "导航",
            Self::Playback => "播放",
            Self::Subtitles => "字幕",
            Self::Danmaku => "弹幕",
            Self::Feed => "推荐与过滤",
            Self::Search => "搜索",
            Self::Community => "评论与动态",
            Self::Messages => "消息",
            Self::Desktop => "通用",
            Self::Shortcuts => "快捷键",
            Self::Network => "网络",
            Self::Data => "数据",
        }
    }

    fn icon(self) -> Icon {
        match self {
            Self::Accounts => sidebar_icon(IconName::CircleUser),
            Self::Appearance => sidebar_icon(IconName::Palette),
            Self::Navigation => sidebar_icon(IconName::PanelLeft),
            Self::Playback => sidebar_icon(IconName::CirclePlay),
            Self::Subtitles => sidebar_icon_asset("closed-captions-tag"),
            Self::Danmaku => sidebar_icon_asset("menu-scale"),
            Self::Feed => sidebar_icon(IconName::SlidersHorizontal),
            Self::Search => sidebar_icon(IconName::Search),
            Self::Community => sidebar_icon(IconName::MessagesSquare),
            Self::Messages => sidebar_icon(IconName::Inbox),
            Self::Desktop => sidebar_icon(IconName::Settings),
            Self::Shortcuts => sidebar_icon_asset("key-command"),
            Self::Network => sidebar_icon(IconName::Globe),
            Self::Data => sidebar_icon(IconName::HardDrive),
        }
    }
}

#[derive(gpui_kit::Action, Clone, Copy, PartialEq, Eq)]
#[action(no_json)]
pub(crate) enum OpenSettings {
    Page,
    Section(Section),
}

pub(crate) fn more_settings(section: Section, palette: Palette) -> Div {
    let label = format!("更多{}设置", section.label());
    div()
        .pt_1()
        .border_t_1()
        .border_color(gpui_kit::rgb(palette.border))
        .child(
            crate::ui::chip("more-player-settings", label, false, palette)
                .w_full()
                .child(div().flex_1())
                .child(div().child("↗"))
                .on_click(move |_, window, cx| {
                    window.dispatch_action(Box::new(OpenSettings::Section(section)), cx)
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

#[derive(Default)]
pub(super) struct PlaybackPanel {
    pub(super) preset: StreamPreset,
    pub(super) advanced: bool,
}

pub(crate) struct Sections {
    pub(super) playback: Entity<PlaybackPanel>,
    picker: Entity<SelectState<Vec<Section>>>,
    _subscription: Subscription,
    focus: HashMap<Section, FocusHandle>,
    compact: Cell<bool>,
    requested_sidebar_width: Cell<Option<f32>>,
}

impl Sections {
    pub(crate) fn new(section: Section, window: &mut Window, cx: &mut Context<MainView>) -> Self {
        let picker = cx.new(|cx| {
            SelectState::new(
                Section::all().collect::<Vec<_>>(),
                section.picker_index(),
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
            self.requested_sidebar_width
                .get()
                .or(Some(SETTINGS_SIDEBAR_WIDTH)),
            SETTINGS_SIDEBAR_MIN_WIDTH,
        )
    }

    pub(super) fn resize_sidebar(&self, width: Option<f32>, available: f32) -> bool {
        let width = width.map(|width| {
            secondary_sidebar::clamp_width(available, width, SETTINGS_SIDEBAR_MIN_WIDTH)
        });
        self.requested_sidebar_width.replace(width) != width
    }

    pub(super) fn sidebar(
        &self,
        active: Section,
        width: f32,
        search: impl IntoElement,
        palette: Palette,
        scale: f32,
        cx: &Context<MainView>,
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
                                    .hover(move |item| {
                                        item.bg(if selected { surface } else { hover })
                                    })
                                    .focus_visible(move |item| item.border_color(accent))
                                    .when(selected, |item| {
                                        item.bg(surface).font_weight(FontWeight::MEDIUM)
                                    })
                                    .child(section.icon().size(px(15. * scale)).text_color(
                                        if selected { accent } else { rgb(palette.muted) },
                                    ))
                                    .child(div().min_w_0().truncate().child(section.label()))
                                    .on_click(cx.listener(move |view, _, window, cx| {
                                        view.select_settings_section(section, window, cx);
                                    }))
                            }))
                    })),
            )
    }

    pub(super) fn picker(&self, cx: &Context<MainView>) -> Select<Vec<Section>> {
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

    fn navigation_focus(&self, window: &Window, cx: &Context<MainView>) -> Option<FocusHandle> {
        let picker = self.picker.read(cx).focus_handle(cx);
        if picker.contains_focused(window, cx) {
            return Some(picker);
        }
        self.focus
            .values()
            .find(|focus| focus.is_focused(window))
            .cloned()
    }
}

impl MainView {
    pub(crate) fn open_settings(
        &mut self,
        action: OpenSettings,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            OpenSettings::Page => self.navigate(Destination::Settings, window, cx),
            OpenSettings::Section(section) => {
                if matches!(self.history.current(), Route::List(Page::Settings(_), _)) {
                    self.select_settings_section(section, window, cx);
                } else {
                    self.open_page(Page::Settings(section), window, cx);
                }
            }
        }
    }

    pub(crate) fn select_settings_section(
        &mut self,
        section: Section,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Route::List(Page::Settings(current), page) = self.history.current() else {
            return;
        };
        let PageContent::Settings { sections, .. } = &page.content else {
            return;
        };
        Self::reset_settings_search(page, window, cx);
        if *current == section {
            cx.notify();
            return;
        }
        page.resume_focus
            .replace(sections.navigation_focus(window, cx));
        self.open_page(Page::Settings(section), window, cx);
    }

    pub(crate) fn activate_settings_section(
        &self,
        section: Section,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        #[cfg(windows)]
        super::system_switches::refresh_on_entry(section, cx);
        if let Some(page) = self.current_page()
            && let PageContent::Settings { sections, .. } = &page.content
            && sections.picker.read(cx).selected_value() != Some(&section)
        {
            Self::reset_settings_search(page, window, cx);
            sections.picker.update(cx, |picker, cx| {
                picker.set_selected_value(&section, window, cx)
            });
        }
    }

    fn reset_settings_search(page: &PageState, window: &mut Window, cx: &mut Context<Self>) {
        if let PageContent::Settings { input, .. } = &page.content
            && !input.read(cx).value().is_empty()
        {
            input.update(cx, |input, cx| input.set_value("", window, cx));
        }
        page.scroll.set_offset(Default::default());
    }
}
