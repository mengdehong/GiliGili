use std::rc::Rc;

use gpui_kit::{
    AnyElement, App, Div, ElementId, IntoElement, SharedString, Stateful, Window,
    component::{Disableable, checkbox::Checkbox},
    div,
    prelude::*,
    px, rems, rgb, transparent_black,
};

use crate::ui::browse::nsh_host;
use super::{MediaLayout, ROW, RowActions, interactive_row_with_hover};
use crate::gallery::CardMenu;
use crate::ui::{MediaRow, Palette, browse::CONTROL_HEIGHT, grid::TileTitle, tabular_numbers};

type SelectionHandler = dyn Fn(&bool, &mut Window, &mut App);

pub struct RowSelection {
    checkbox: Checkbox,
    checked: bool,
    on_row_click: Option<Rc<SelectionHandler>>,
}

impl RowSelection {
    pub fn new(
        label: impl Into<SharedString>,
        checked: bool,
        disabled: bool,
        on_change: impl Fn(&bool, &mut Window, &mut App) + 'static,
    ) -> Self {
        let change: Rc<SelectionHandler> = Rc::new(on_change);
        let on_row_click = (!disabled).then(|| change.clone());
        let checkbox = Checkbox::new("select-video-row")
            .accessibility_label(label)
            .checked(checked)
            .disabled(disabled)
            .on_click(move |checked, window, cx| {
                cx.stop_propagation();
                change(checked, window, cx);
            });
        Self { checkbox, checked, on_row_click }
    }

    pub fn checkbox_only(checkbox: Checkbox, checked: bool) -> Self {
        Self { checkbox, checked, on_row_click: None }
    }
}

#[derive(PartialEq)]
pub(super) struct MediaContent {
    pub title: String,
    pub subtitle: String,
    pub thumbnail: Option<[f32; 2]>,
    pub menu: bool,
    pub layout: MediaLayout,
    pub natural: bool,
    pub rail: bool,
    pub projected: bool,
    pub weight: u16,
    pub wallpaper: bool,
}

impl nsh_host::Widget for MediaContent {
    fn tracks_hover(&self) -> bool {
        !self.projected && !self.rail
    }

    fn render(&self) -> nsh_core::element::View {
        use nsh_core::prelude::*;
        use ui_nsh_widgets::{VideoRow, RailStyle, tokens};
        let scale = nsh_host::desktop_scale();
        let grid = self.layout == MediaLayout::Grid;
        let style = RailStyle {
            title_size: 12.25 * scale,
            title_lines: if self.rail { 1 } else { 2 },
            title_weight: Some(self.weight),
            subtitle_size: 10.5 * scale,
            gap: if self.natural { 5. * scale } else { 3.5 * scale },
        };
        let cover = self.thumbnail.map(|[w, h]| {
            nsh_host::slot(0)
                .flex_none()
                .when(grid, |cover| cover.w_full().aspect_ratio(16. / 9.))
                .when(!grid, |cover| cover.w(px(w)).h(px(h)))
        });
        let label = if self.subtitle.is_empty() {
            self.title.clone()
        } else {
            format!("{}，{}", self.title, self.subtitle)
        };
        let gap = if self.rail {
            3.5
        } else if grid {
            7.
        } else {
            10.5
        };
        let row = VideoRow::new(grid, gap * scale, style.gap);
        if self.projected {
            let height = if grid {
                super::GRID_TITLE_LINE * 2. * scale
                    + if self.subtitle.is_empty() {
                        0.
                    } else {
                        style.gap + 16. * scale
                    }
            } else {
                self.thumbnail.map_or(54. * scale, |size| size[1])
            };
            return row
                .content(cover, view().h(px(height)).child(nsh_host::slot(1).size_full()))
                .label(label);
        }
        let hovered = nsh_host::hovered();
        let title = style
            .title(self.title.clone(), move || {
                if hovered.get() {
                    tokens::ACCENT.rgba()
                } else {
                    tokens::INK.rgba()
                }
            })
            .when(grid && !self.rail, |t| {
                t.line_height(px(super::GRID_TITLE_LINE * scale))
                    .when(!self.natural, |t| t.h(px(2. * super::GRID_TITLE_LINE * scale)))
            });
        let menu = 22. * scale;
        let subtitle = (!self.subtitle.is_empty() || self.rail).then(|| {
            style
                .subtitle(self.subtitle.clone(), tokens::MUTED)
                .when(self.wallpaper, |t| t.font_weight(FontWeight::MEDIUM))
                .when(self.menu || self.rail, |t| t.mr(px(menu)))
        });
        let labels = view()
            .gap(px(style.gap))
            .when(self.menu && self.subtitle.is_empty(), |v| v.pr(px(menu)))
            .child(title)
            .children(subtitle)
            .when(self.menu, |v| {
                v.child(nsh_host::slot(1).absolute().right_0().bottom_0().size(px(20. * scale)))
            });
        row.content(cover, labels).label(label)
    }
}

#[derive(IntoElement)]
struct VideoCaption {
    #[cfg(feature = "playback-test")]
    id: ElementId,
    #[cfg(feature = "playback-test")]
    selected: bool,
    #[cfg(feature = "playback-test")]
    region: bool,
    layout: MediaLayout,
    palette: Palette,
    #[cfg(feature = "playback-test")]
    title: String,
    #[cfg(feature = "playback-test")]
    subtitle: String,
    title_label: AnyElement,
    subtitle_label: Option<AnyElement>,
    natural_title: bool,
    more: Option<Stateful<Div>>,
}

impl gpui_kit::RenderOnce for VideoCaption {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let menu = self.more.is_some();
        let empty = self.subtitle_label.is_none();
        #[cfg(feature = "playback-test")]
        let target = crate::gallery::probe::RowTarget {
            id: self.id,
            title: self.title,
            subtitle: self.subtitle,
            layout: self.layout,
            menu,
        };
        let accent = rgb(match self.layout {
            MediaLayout::Grid => self.palette.panel_accent(),
            MediaLayout::List => self.palette.accent,
        });
        let column = || div().min_w_0().flex_1().flex().flex_col();
        let status = || VideoRow::caption(self.palette, self.layout);
        let (text, title, subtitle, lines) = (
            column()
                .gap_1()
                .when(self.natural_title, |text| text.gap(crate::ui::rem(5.))),
            div()
                .text_sm()
                .font_weight(self.palette.title_weight())
                .child(self.title_label),
            status().text_xs().children(self.subtitle_label),
            2,
        );
        let text = text
            .child(
                title
                    .when(self.layout == MediaLayout::Grid && self.palette.has_wallpaper(), |title| {
                        title.text_color(rgb(self.palette.panel_ink()))
                    })
                    .when(self.layout == MediaLayout::Grid, |title| {
                        title
                            .line_height(crate::ui::rem(super::GRID_TITLE_LINE))
                            .when(!self.natural_title, |title| {
                                title.h(crate::ui::rem(2. * super::GRID_TITLE_LINE))
                            })
                    })
                    .line_clamp(lines)
                    .group_hover(ROW, move |title| title.text_color(accent)),
            )
            .when_some(self.more, |text, menu| {
                text.relative().child(menu.absolute().bottom_0().right_0())
            })
            .when(menu && empty, |text| text.pr(crate::ui::rem(22.)))
            .when(!empty, |text| {
                text.child(
                    subtitle
                        .when(menu, |caption| caption.pr(crate::ui::rem(22.)))
                        .truncate(),
                )
            });
        #[cfg(feature = "playback-test")]
        let text = if self.region {
            crate::gallery::probe::Grid::track_region(
                text,
                &target,
                None,
                self.palette.has_wallpaper(),
                self.selected,
                _cx,
            )
        } else {
            crate::gallery::probe::Grid::track(
                text,
                &target,
                None,
                self.palette.has_wallpaper(),
                false,
                false,
                _cx,
            )
        };
        text
    }
}

pub struct VideoRow {
    id: ElementId,
    region: bool,
    layout: MediaLayout,
    metrics: MediaRow,
    palette: Palette,
    metadata: String,
    compact: bool,
    natural_title: bool,
    selection: Option<RowSelection>,
    actions: Option<RowActions>,
    menu: Option<CardMenu>,
}

impl VideoRow {
    pub fn new(
        id: impl Into<ElementId>,
        layout: MediaLayout,
        metrics: MediaRow,
        palette: Palette,
    ) -> Self {
        Self {
            id: id.into(),
            region: false,
            layout,
            metrics,
            palette,
            metadata: String::new(),
            compact: false,
            natural_title: false,
            selection: None,
            actions: None,
            menu: None,
        }
    }

    fn caption(palette: Palette, layout: MediaLayout) -> Div {
        crate::ui::caption(palette).when(layout == MediaLayout::Grid, |caption| {
            caption.text_color(rgb(palette.panel_muted()))
        })
    }

    pub fn content(&self, title: &str, subtitle: &str, cover: Option<Div>) -> Stateful<Div> {
        self.content_in_region(&TileTitle::default(), title, subtitle, cover)
    }

    pub fn content_in_region(
        &self,
        slot: &TileTitle,
        title: &str,
        subtitle: &str,
        cover: Option<Div>,
    ) -> Stateful<Div> {
        let projected = self.region || slot.projected();
        let model = MediaContent {
            title: title.to_owned(),
            subtitle: subtitle.to_owned(),
            thumbnail: cover
                .as_ref()
                .map(|_| [self.metrics.cover.width.into(), self.metrics.cover.height.into()]),
            menu: self.menu.is_some(),
            layout: self.layout,
            natural: self.natural_title,
            rail: false,
            projected,
            weight: self.palette.title_weight().0 as u16,
            wallpaper: self.palette.has_wallpaper(),
        };
        let mut slots = vec![cover.unwrap_or_else(div).into_any_element()];
        if projected {
            let (title_label, subtitle_label) =
                slot.row_labels(title, subtitle, self.palette, self.layout);
            let caption = VideoCaption {
                #[cfg(feature = "playback-test")]
                id: self.id.clone(),
                #[cfg(feature = "playback-test")]
                selected: self.selection.as_ref().is_some_and(|selection| selection.checked),
                #[cfg(feature = "playback-test")]
                region: self.region,
                layout: self.layout,
                palette: self.palette,
                #[cfg(feature = "playback-test")]
                title: title.to_owned(),
                #[cfg(feature = "playback-test")]
                subtitle: subtitle.to_owned(),
                title_label,
                subtitle_label: (!subtitle.is_empty()).then_some(subtitle_label),
                natural_title: self.natural_title,
                more: self.menu.as_ref().map(CardMenu::more),
            };
            slots.push(
                div()
                    .size_full()
                    .flex()
                    .when(self.layout == MediaLayout::List, |v| v.items_center())
                    .child(caption)
                    .into_any_element(),
            );
        } else if let Some(menu) = &self.menu {
            slots.push(menu.more().into_any_element());
        }
        div()
            .id("video-row-content")
            .flex_1()
            .min_w_0()
            .child(nsh_host::Surface {
                id: "row-media".into(),
                model,
                palette: self.palette,
                slots,
            })
    }

    pub fn region(self) -> Self {
        Self { region: true, ..self }
    }

    pub fn menu(mut self, menu: Option<CardMenu>) -> Self {
        self.menu = menu;
        self
    }

    pub fn natural_title(mut self) -> Self {
        self.natural_title = true;
        self
    }

    pub fn compact(mut self, compact: bool) -> Self {
        self.compact = compact;
        self
    }

    pub fn metadata(mut self, labels: impl IntoIterator<Item = String>) -> Self {
        self.metadata = labels.into_iter().collect::<Vec<_>>().join(" · ");
        self
    }

    pub fn selection(mut self, selection: Option<RowSelection>) -> Self {
        self.selection = selection;
        self
    }

    pub fn actions(mut self, actions: Option<RowActions>) -> Self {
        self.actions = actions.map(|actions| actions.on_card(self.palette));
        self
    }

    pub fn render(self, content: Stateful<Div>) -> Stateful<Div> {
        let content = match self.menu {
            Some(menu) => menu.bind(content),
            None => content.into_any_element(),
        };
        let grid = self.layout == MediaLayout::Grid;
        let selected = self.selection.as_ref().is_some_and(|selection| selection.checked);
        let click = self
            .selection
            .as_ref()
            .and_then(|selection| selection.on_row_click.clone());
        let checkbox = self.selection.map(|selection| {
            div().flex_none().child(selection.checkbox).when(grid, |checkbox| {
                checkbox
                    .absolute()
                    .block_mouse_except_scroll()
                    .top_2()
                    .left_2()
                    .size(CONTROL_HEIGHT)
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_md()
                    .bg(self.palette.card_action_fill())
            })
        });
        let metadata = (!self.metadata.is_empty()).then(|| {
            Self::caption(self.palette, self.layout)
                .min_w_0()
                .truncate()
                .text_xs()
                .font_features(tabular_numbers())
                .child(self.metadata)
        });
        let colors = if grid && !selected {
            Some(self.palette.card_colors())
        } else {
            None
        };
        let hover = if selected {
            self.palette.selection_fill().into()
        } else {
            colors.map_or(self.palette.hover_fill().into(), |(_, hover)| {
                self.palette.card_material(hover)
            })
        };
        let row = interactive_row_with_hover(self.id, hover)
            .relative()
            .flex()
            .min_w_0()
            .p_2()
            .border_1()
            .border_color(transparent_black())
            .when_some(colors, |row, (fill, _)| {
                row.bg(self.palette.card_material(fill))
                    .border_color(self.palette.card_edge(fill))
            })
            .when(selected, |row| {
                row.bg(self.palette.selection_fill())
                    .border_color(rgb(self.palette.accent).opacity(0.35))
            })
            .when(!grid && !selected, |row| {
                row.child(
                    div()
                        .absolute()
                        .bottom_0()
                        .left_0()
                        .right_0()
                        .h(px(1.))
                        .bg(self.palette.panel_border())
                        .when(self.compact, |line| line.opacity(0.5)),
                )
            })
            .when_some(click, |row, click| {
                row.cursor_pointer().on_click(move |_, window, cx| {
                    click(&!selected, window, cx);
                })
            });
        if grid {
            let actions = self.actions.map(RowActions::overlay);
            row.flex_col()
                .gap_1()
                .child(content)
                .children(metadata)
                .children(checkbox)
                .children(actions)
        } else {
            let details = (metadata.is_some() || self.actions.is_some()).then(|| {
                div()
                    .self_stretch()
                    .min_w_0()
                    .max_w(rems(17.))
                    .flex()
                    .flex_col()
                    .gap_1()
                    .items_end()
                    .child(div().flex_none().h(CONTROL_HEIGHT).children(self.actions))
                    .children(metadata.map(|metadata| metadata.text_right()))
            });
            row.items_center()
                .min_h(self.metrics.height)
                .gap_3()
                .children(checkbox)
                .child(content)
                .children(details)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selected_video_rows_register_hover_once() {
        for layout in [MediaLayout::List, MediaLayout::Grid] {
            let row = VideoRow::new("video", layout, MediaRow::new(720., 1.), Palette::DARK);
            let content = row.content("视频", "", None);
            let _row = row
                .selection(Some(RowSelection::new("选择视频", true, false, |_, _, _| {})))
                .render(content);
        }
    }

    #[test]
    fn batch_checkbox_keeps_the_card_action_surface_when_selected() {
        use gpui_kit::{Context, Render, TestAppContext, TestDispatcher, point};

        struct Grid(bool);

        impl Render for Grid {
            fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                let row =
                    VideoRow::new("video", MediaLayout::Grid, MediaRow::new(300., 1.), Palette::DARK);
                let content = row.content("视频", "", Some(div().size_full()));
                let checkbox = RowSelection::new(
                    "选择视频",
                    self.0,
                    false,
                    cx.listener(|view, checked: &bool, _, cx| {
                        view.0 = *checked;
                        cx.notify();
                    }),
                );
                div().w(px(300.)).child(row.selection(Some(checkbox)).render(content))
            }
        }

        let mut app = TestAppContext::build(TestDispatcher::new(0), None);
        app.update(gpui_kit::init);
        let (grid, cx) = app.add_window_view(|window, _| {
            window.set_rem_size(crate::ui::BASE_REM_SIZE);
            Grid(false)
        });
        for selected in [false, true] {
            cx.run_until_parked();
            grid.update(cx, |grid, _| assert_eq!(grid.0, selected));
            cx.update(|window, cx| {
                window.draw(cx).clear(cx);
                let edge = CONTROL_HEIGHT.to_pixels(window.rem_size());
                let size = gpui_kit::size(edge, edge).scale(window.scale_factor());
                assert!(window.painted_quads().iter().any(|quad| {
                    quad.bounds.size == size
                        && quad.background == Palette::DARK.card_action_fill().into()
                }));
            });
            cx.simulate_click(point(px(22.), px(22.)), Default::default());
        }
    }

    #[test]
    fn removal_stays_aligned_across_quick_actions_and_metadata() {
        use std::num::NonZeroU64;
        use app_core::links::{VideoId, VideoLink};
        use gpui_kit::{Context, Render, TestAppContext, TestDispatcher};
        use crate::gallery::{CardRemoval, VideoCardMenu};

        struct Rows(MediaLayout);

        impl Render for Rows {
            fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                let link = VideoLink {
                    id: VideoId::Av(NonZeroU64::MIN),
                    part: None,
                    start: None,
                };
                let video = VideoCardMenu::new(link, "视频", None, None);
                let remove = CardRemoval::new("移除", false, |_, _, _| {});
                let metrics = MediaRow::new(360., 1.);
                let rows = [
                    (
                        "history",
                        Some(video.later(cx).button().into_any_element()),
                        Some("12:34"),
                        true,
                    ),
                    ("later", Some(video.favorite_button(None, false, cx)), None, true),
                    (
                        "favorites",
                        Some(video.later(cx).button().into_any_element()),
                        Some("昨天 · 20播放"),
                        false,
                    ),
                    ("single", None, None, false),
                ];
                div().flex().flex_col().w(px(360.)).children(rows.into_iter().map(
                    |(id, quick, metadata, compact)| {
                        let row = VideoRow::new(id, self.0, metrics, Palette::DARK)
                            .compact(compact)
                            .metadata(metadata.map(str::to_owned));
                        let content = row.content("视频", "UP 主", Some(div().size_full()));
                        let actions = RowActions::default().children(quick).child(
                            div()
                                .debug_selector(move || format!("{id}-remove"))
                                .child(remove.button()),
                        );
                        row.actions(Some(actions))
                            .render(content)
                            .debug_selector(move || id.into())
                    },
                ))
            }
        }

        for layout in [MediaLayout::List, MediaLayout::Grid] {
            let mut app = TestAppContext::build(TestDispatcher::new(0), None);
            app.update(gpui_kit::init);
            let (_, cx) = app.add_window_view(|window, _| {
                window.set_rem_size(crate::ui::BASE_REM_SIZE);
                Rows(layout)
            });
            cx.run_until_parked();
            let mut offset = |id: &'static str, button: &'static str| {
                let row = cx.debug_bounds(id).unwrap();
                let remove = cx.debug_bounds(button).unwrap();
                (row.right() - remove.right(), remove.top() - row.top(), remove.size)
            };
            let later = offset("later", "later-remove");
            assert_eq!(offset("history", "history-remove"), later);
            assert_eq!(offset("favorites", "favorites-remove"), later);
            assert_eq!(offset("single", "single-remove"), later);
        }
    }

    #[test]
    fn grid_actions_stay_visible_under_the_pointer_and_block_the_underlying_video() {
        use gpui_kit::{
            Context, MouseButton, Render, TestAppContext, TestDispatcher, assets::IconName, point,
        };

        #[derive(Default)]
        struct Grid {
            actions: Vec<&'static str>,
            disabled: bool,
            presses: usize,
            opens: usize,
        }

        impl Render for Grid {
            fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                let mut palette = Palette::DARK;
                palette.popover = 0x123456;
                let row = VideoRow::new("video", MediaLayout::Grid, MediaRow::new(720., 1.), palette);
                let content = row
                    .content("视频", "", Some(div().size_full()))
                    .on_mouse_down(MouseButton::Left, cx.listener(|view, _, _, _| view.presses += 1))
                    .on_click(cx.listener(|view, _, _, _| view.opens += 1));
                let action = |id: &'static str, icon| {
                    div().debug_selector(move || id.into()).child(
                        RowActions::icon_button(id, icon, id)
                            .disabled(self.disabled)
                            .on_click(cx.listener(move |view, _, _, _| view.actions.push(id))),
                    )
                };
                let actions = RowActions::default()
                    .child(action("later", IconName::Clock))
                    .child(action("remove", IconName::Trash));
                div()
                    .w(px(300.))
                    .h(px(260.))
                    .child(row.actions(Some(actions)).render(content))
            }
        }

        let mut app = TestAppContext::build(TestDispatcher::new(0), None);
        app.update(gpui_kit::init);
        let (view, cx) = app.add_window_view(|_, _| Grid::default());
        cx.run_until_parked();
        let visible = |cx: &mut gpui_kit::VisualTestContext| {
            cx.update(|window, app| {
                window.draw(app).clear(app);
                window
                    .painted_quads()
                    .iter()
                    .any(|quad| quad.background == rgb(0x123456).opacity(0.65).into())
            })
        };
        let outside = point(px(340.), px(60.));
        let cover = point(px(60.), px(60.));
        cx.simulate_mouse_move(outside, None, Default::default());
        assert!(!visible(cx));
        cx.simulate_mouse_move(cover, None, Default::default());
        assert!(visible(cx));
        for id in ["later", "remove"] {
            let position = cx.debug_bounds(id).unwrap().center();
            cx.simulate_mouse_move(position, None, Default::default());
            assert!(visible(cx), "{id} disappeared on hover");
            cx.simulate_click(position, Default::default());
        }
        view.update(cx, |view, cx| {
            view.disabled = true;
            cx.notify();
        });
        cx.run_until_parked();
        let disabled = cx.debug_bounds("remove").unwrap().center();
        cx.simulate_click(disabled, Default::default());
        view.update(cx, |view, _| {
            assert_eq!(view.actions, ["later", "remove"]);
            assert_eq!((view.presses, view.opens), (0, 0));
        });
        cx.simulate_mouse_move(outside, None, Default::default());
        assert!(!visible(cx));
        cx.simulate_click(cover, Default::default());
        view.update(cx, |view, _| assert_eq!((view.presses, view.opens), (1, 1)));
    }
}
