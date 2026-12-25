use std::rc::Rc;

use gpui_kit::{
    Anchor, AnyElement, App, BoxShadow, ClickEvent, Context, ElementId, Window,
    assets::IconName,
    base::Tab,
    component::{
        Icon, Sizable, Size,
        button::{Button, ButtonVariants},
        menu::{DropdownMenu, PopupMenu, PopupMenuItem},
    },
    div, point,
    prelude::*,
    px, rgb,
};

use super::{
    Palette,
    nsh_host::{self, Widget, Surface},
};
use ui_nsh_widgets::{nav_shell, icons};
#[derive(PartialEq)]
struct TabLabel(&'static str, bool, f32, Option<String>);
impl Widget for TabLabel {
    fn tracks_hover(&self) -> bool {
        !self.1
    }

    fn render(&self) -> nsh_core::element::View {
        let hover = nsh_host::hovered();
        let selected = self.1;
        nav_shell::tinted_tab_label(self.0, selected, self.2, self.3.clone(), move || {
            let palette = nsh_host::desktop_palette();
            nsh_core::color::rgb(if selected {
                palette.chrome_accent()
            } else if hover.get() {
                palette.ink
            } else {
                palette.muted
            })
        })
    }
}

#[derive(IntoElement, PartialEq)]
struct Glyph(&'static str, f32);

impl Widget for Glyph {
    fn render(&self) -> nsh_core::element::View {
        let glyph = self.0;
        nav_shell::tinted_toolbar_glyph(glyph, self.1, move || {
            let palette = nsh_host::desktop_palette();
            nsh_core::color::rgb(match glyph {
                icons::EYE => palette.muted,
                icons::HIDDEN => palette.chrome_accent(),
                _ => palette.ink,
            })
        })
    }
}

impl gpui_kit::RenderOnce for Glyph {
    fn render(mut self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        self.1 *= super::scale(window);
        div().size(px(self.1)).child(Surface {
            id: "toolbar-glyph".into(),
            model: self,
            palette: super::settings::panel_palette(cx),
            slots: vec![],
        })
    }
}

pub fn navigation_button(
    id: impl Into<ElementId>,
    icon: IconName,
    label: &'static str,
    size: f32,
) -> Button {
    let button = Button::new(id)
        .ghost()
        .with_size(Size::Size(px(size)))
        .tooltip(label)
        .accessibility_label(label);
    let glyph = match icon {
        IconName::Search => icons::SEARCH,
        IconName::RefreshCw => icons::REFRESH,
        IconName::Check => icons::DONE,
        IconName::X => icons::CLOSE,
        IconName::Settings => icons::SETTINGS,
        IconName::Eye => icons::EYE,
        IconName::EyeOff => icons::HIDDEN,
        IconName::ChevronLeft => icons::BACK,
        IconName::ChevronRight => icons::CHEVRON_RIGHT,
        IconName::MessagesSquare => icons::CHAT,
        IconName::PanelLeft => include_str!("../../../../../assets/icons/iconoir/layout-left.svg"),
        IconName::LogIn => include_str!("../../../../../assets/icons/iconoir/log-in.svg"),
        _ => return button.icon(Icon::new(icon).size(super::rem(size * 0.5))),
    };
    button.child(Glyph(glyph, size * 0.5))
}

pub const TOOLBAR_BUTTON: f32 = ui_core::design::TOOLBAR_BUTTON;

pub fn icon_button(id: impl Into<ElementId>, icon: IconName, label: &'static str, size: f32) -> Button {
    Button::new(id)
        .ghost()
        .with_size(Size::Size(px(size)))
        .icon(Icon::new(icon).size(px(size * 0.5)))
        .tooltip(label)
        .accessibility_label(label)
}

#[derive(IntoElement)]
struct ToolbarHint(gpui_kit::SharedString);

impl gpui_kit::RenderOnce for ToolbarHint {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        super::keycaps::hint_cap(self.0, super::scale(window), cx)
    }
}

pub fn hinted_icon_button(
    id: impl Into<ElementId>,
    icon: IconName,
    label: &'static str,
    hint: Option<gpui_kit::SharedString>,
    _cx: &App,
) -> Button {
    match hint {
        Some(key) => Button::new(id)
            .ghost()
            .tooltip(label)
            .accessibility_label(label)
            .child(ToolbarHint(key)),
        None => navigation_button(id, icon, label, TOOLBAR_BUTTON),
    }
}

type BuildMenu = Box<dyn Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu>;

pub struct ToolbarButton {
    button: Button,
    width: f32,
    label: Option<&'static str>,
    menu: Option<BuildMenu>,
}

impl ToolbarButton {
    pub fn labeled(button: Button, label: &'static str, width: f32) -> Self {
        Self { button, width, label: Some(label), menu: None }
    }

    pub fn menu(
        mut self,
        build: impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static,
    ) -> Self {
        self.menu = Some(Box::new(build));
        self
    }

    pub fn icon(button: Button) -> Self {
        Self {
            button,
            width: TOOLBAR_BUTTON,
            label: None,
            menu: None,
        }
    }

    pub fn width(&self) -> f32 {
        self.width
    }

    pub fn label(&self) -> Option<&'static str> {
        self.label
    }

    pub fn render(self, scale: f32) -> AnyElement {
        let button = self
            .button
            .with_size(Size::Size(px(TOOLBAR_BUTTON * 2. / 3. * scale)))
            .w(px(self.width * scale))
            .h(px(TOOLBAR_BUTTON * scale))
            .px(px(if self.label.is_some() { 8. * scale } else { 0. }))
            .flex_none()
            .when_some(self.label, |button, label| {
                button.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(ui_core::design::TAB_RADIUS * scale))
                        .text_size(px(ui_core::design::TAB_FONT * scale))
                        .whitespace_nowrap()
                        .child(label)
                        .children(
                            self.menu
                                .is_some()
                                .then(|| Icon::new(IconName::ChevronDown).size(px(12. * scale))),
                        ),
                )
            });
        match self.menu {
            Some(build) => button
                .dropdown_menu_with_anchor(Anchor::TopCenter, build)
                .into_any_element(),
            None if self.label.is_none() => super::page::scaled_content(scale, button),
            None => button.into_any_element(),
        }
    }
}

type SelectTab = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

pub struct ToolbarTab {
    label: &'static str,
    selected: bool,
    select: SelectTab,
}

impl ToolbarTab {
    pub fn new(
        label: &'static str,
        selected: bool,
        select: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self { label, selected, select: Rc::new(select) }
    }

    pub fn is_selected(&self) -> bool {
        self.selected
    }

    pub fn defer_select(&self, window: &mut Window, cx: &mut App) {
        let select = self.select.clone();
        window.defer(cx, move |window, cx| select(&ClickEvent::default(), window, cx));
    }

    pub fn width(&self) -> f32 {
        ui_core::design::toolbar_tab_width(self.label)
    }

    pub fn segment(self, scale: f32, palette: Palette, hint: Option<String>) -> Tab {
        let width = self.width();
        let Self { label, selected, select } = self;
        let ring = rgb(palette.focus_ring()).into();
        Tab::new(label)
            .selected(selected)
            .accessibility_label(label)
            .rounded(px(ui_core::design::TAB_RADIUS * scale))
            .w(px(width * scale))
            .h(px(ui_core::design::TAB_HEIGHT * scale))
            .styles(|styles| styles.selected(|tab| tab.bg(palette.selection_fill())))
            .hover(move |tab| {
                if selected {
                    tab
                } else {
                    tab.text_color(rgb(palette.ink)).bg(palette.hover_fill())
                }
            })
            .active(move |tab| tab.bg(palette.pressed_fill()))
            .focus_visible(move |tab| {
                tab.shadow(vec![BoxShadow {
                    color: ring,
                    offset: point(px(0.), px(0.)),
                    blur_radius: px(0.),
                    spread_radius: px(2.),
                    inset: true,
                }])
            })
            .whitespace_nowrap()
            .child(div().w(px(width * scale)).child(Surface {
                id: "tab-label".into(),
                model: TabLabel(label, selected, scale, hint),
                palette,
                slots: vec![],
            }))
            .on_click(move |event, window, cx| select(event, window, cx))
    }
}

pub fn toolbar_tabs_menu(
    id: &'static str,
    tabs: Vec<ToolbarTab>,
    tooltip: &'static str,
    width: f32,
) -> ToolbarButton {
    let label = tabs.iter().find(|tab| tab.selected).unwrap_or(&tabs[0]).label;
    ToolbarButton::labeled(
        Button::new(id)
            .ghost()
            .tooltip(tooltip)
            .accessibility_label(format!("{tooltip}，当前{label}")),
        label,
        width,
    )
    .menu(move |mut menu, _, _| {
        for tab in &tabs {
            let select = tab.select.clone();
            menu = menu.item(
                PopupMenuItem::new(tab.label)
                    .checked(tab.selected)
                    .on_click(move |event, window, cx| select(event, window, cx)),
            );
        }
        menu
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{TestAppContext, TestDispatcher, point};
    #[test]
    fn embedded_glyph_and_tab_keep_native_click_targets() {
        struct Bar(Vec<usize>);
        impl Render for Bar {
            fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                let button = navigation_button("go", IconName::Search, "搜索", 32.)
                    .on_click(cx.listener(|bar, _, _, _| bar.0.push(1)));
                let tab = ToolbarTab::new("推荐", true, cx.listener(|bar, _, _, _| bar.0.push(2)));
                div().flex().child(button).child(tab.segment(1., Palette::DARK, None))
            }
        }
        let mut app = TestAppContext::build(TestDispatcher::new(0), None);
        app.update(gpui_kit::init);
        let (bar, cx) = app.add_window_view(|window, cx| {
            crate::ui::theme::apply(&Default::default(), window, "System", cx);
            Bar(Vec::new())
        });
        cx.run_until_parked();
        for x in [16., 55.] {
            cx.simulate_click(point(px(x), px(14.)), Default::default());
        }
        bar.update(cx, |bar, _| assert_eq!(bar.0, [1, 2]));
    }
}
