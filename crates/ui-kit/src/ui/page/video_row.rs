use std::rc::Rc;

use gpui_kit::{
    App, Div, ElementId, FontWeight, IntoElement, SharedString, Stateful, Window,
    component::{Disableable, checkbox::Checkbox},
    div,
    prelude::*,
    px, rems, rgb, transparent_black,
};

use super::{MediaLayout, ROW, RowActions, interactive_row_with_hover};
use crate::ui::{MediaRow, Palette, browse::CONTROL_HEIGHT, tabular_numbers};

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

pub struct VideoRow {
    id: ElementId,
    layout: MediaLayout,
    metrics: MediaRow,
    palette: Palette,
    metadata: String,
    selection: Option<RowSelection>,
    actions: Option<RowActions>,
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
            layout,
            metrics,
            palette,
            metadata: String::new(),
            selection: None,
            actions: None,
        }
    }

    pub fn content(&self, title: &str, subtitle: &str, cover: Option<Div>) -> Stateful<Div> {
        let content = div().id("video-row-content").flex().flex_1().min_w_0();
        let content = match self.layout {
            MediaLayout::List => content.items_center().gap_3(),
            MediaLayout::Grid => content.flex_col().gap_2(),
        };
        let accent = rgb(self.palette.accent);
        content
            .children(cover.map(|cover| {
                match self.layout {
                    MediaLayout::List => self.metrics.thumbnail(cover),
                    MediaLayout::Grid => div()
                        .relative()
                        .flex_none()
                        .w_full()
                        .aspect_ratio(16. / 9.)
                        .child(div().absolute().inset_0().child(cover)),
                }
            }))
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::MEDIUM)
                            .line_clamp(2)
                            .group_hover(ROW, move |title| title.text_color(accent))
                            .child(title.to_owned()),
                    )
                    .when(!subtitle.is_empty(), |text| {
                        text.child(
                            div()
                                .text_xs()
                                .truncate()
                                .text_color(rgb(self.palette.muted))
                                .child(subtitle.to_owned()),
                        )
                    }),
            )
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
        self.actions = actions;
        self
    }

    pub fn render(self, content: impl IntoElement) -> Stateful<Div> {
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
                    .top_2()
                    .left_2()
                    .p_1()
                    .rounded_md()
                    .bg(rgb(self.palette.popover))
            })
        });
        let metadata = (!self.metadata.is_empty()).then(|| {
            div()
                .min_w_0()
                .truncate()
                .text_xs()
                .text_color(rgb(self.palette.muted))
                .font_features(tabular_numbers())
                .child(self.metadata)
        });
        let hover = rgb(if selected {
            self.palette.selection
        } else {
            self.palette.hover
        });
        let row = interactive_row_with_hover(self.id, hover)
            .relative()
            .flex()
            .min_w_0()
            .p_2()
            .border_1()
            .border_color(transparent_black())
            .when(selected, |row| {
                row.bg(rgb(self.palette.selection))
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
                        .bg(rgb(self.palette.border)),
                )
            })
            .when_some(click, |row, click| {
                row.cursor_pointer().on_click(move |_, window, cx| {
                    click(&!selected, window, cx);
                })
            });
        if grid {
            let actions = self.actions.map(|mut actions| {
                actions.surface = Some(rgb(self.palette.popover));
                div().absolute().top_2().right_2().child(actions)
            });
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
}
