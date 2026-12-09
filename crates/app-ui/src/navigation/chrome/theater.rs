use super::*;
use crate::detail::DetailView;
use gpui_kit::{Entity, SharedString, component::tooltip::Tooltip};

impl MainView {
    pub(crate) fn set_theater_view(
        &mut self,
        next: Option<Entity<DetailView>>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(detail) = departing_view(&mut self.theater_view, next)
            && detail.read(cx).player_pinned()
        {
            detail.update(cx, |detail, cx| detail.toggle_player_pin(window, cx));
        }
    }
}

fn departing_view<T: PartialEq>(current: &mut Option<T>, next: Option<T>) -> Option<T> {
    if *current == next {
        None
    } else {
        std::mem::replace(current, next)
    }
}

pub(super) fn pin_button(
    detail: &Entity<DetailView>,
    palette: Palette,
    cx: &Context<MainView>,
) -> ToolbarButton {
    let pinned = detail.read(cx).player_pinned();
    ToolbarButton::icon(
        MainView::icon_button(
            "theater-pin",
            IconName::Pin,
            if pinned {
                "取消置顶"
            } else {
                "置顶窗口"
            },
            TOOLBAR_BUTTON,
        )
        .custom(ui::browse::ghost_colors(
            if pinned {
                palette.accent
            } else {
                palette.muted
            },
            palette,
            cx,
        ))
        .when(pinned, |button| {
            button.bg(rgb(palette.accent).opacity(0.14))
        })
        .toggled(pinned)
        .disabled(crate::desktop::is_wayland(cx))
        .on_click(cx.listener(|view, _, window, cx| {
            if let Route::Detail { view, .. } = view.history.current()
                && view.read(cx).is_theater(window)
            {
                view.update(cx, |detail, cx| detail.toggle_player_pin(window, cx));
                cx.notify();
            }
        })),
    )
}

fn centered_span(center: f32, left: f32, right: f32) -> (f32, f32) {
    let half = (center - left).min(right - center).max(0.);
    (center - half, 2. * half)
}

fn single_line(title: &SharedString) -> SharedString {
    if title.contains(['\n', '\r', '\u{2028}', '\u{2029}']) {
        title
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .into()
    } else {
        title.clone()
    }
}

pub(super) fn title(
    title: String,
    center: f32,
    left: f32,
    right: f32,
    scale: f32,
    palette: Palette,
    windows_controls: bool,
) -> Div {
    let (start, width) = centered_span(center, left, right);
    let full: SharedString = title.into();
    let label = single_line(&full);
    div()
        .absolute()
        .top_0()
        .left(px(start))
        .w(px(width))
        .h_full()
        .flex()
        .items_center()
        .justify_center()
        .child(
            div()
                .id("theater-title")
                .role(gpui_kit::Role::Label)
                .aria_value(full.clone())
                .min_w_0()
                .max_w_full()
                .truncate()
                .text_size(px(14. * scale))
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgb(palette.ink))
                .when(windows_controls, |label| label.occlude())
                .child(label)
                .tooltip(move |window, cx| {
                    Tooltip::new(full.clone())
                        .max_w((window.viewport_size().width - px(32.)).min(px(520.)))
                        .build(window, cx)
                }),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_title_preserves_tooltip_text_and_flattens_only_the_label() {
        let long = "很长的电影名称".repeat(50);
        let full: SharedString = format!("{long}\r\n第二章\u{2028}片尾").into();
        assert_eq!(single_line(&full).as_ref(), format!("{long} 第二章 片尾"));
        assert!(full.ends_with("\r\n第二章\u{2028}片尾"));
        assert_eq!(single_line(&long.clone().into()).as_ref(), long);
    }

    #[test]
    fn leaving_theater_or_switching_videos_releases_only_the_previous_owner() {
        let mut owner = None;
        assert_eq!(departing_view(&mut owner, Some(1)), None);
        assert_eq!(departing_view(&mut owner, Some(1)), None);
        assert_eq!(departing_view(&mut owner, Some(2)), Some(1));
        assert_eq!(owner, Some(2));
        assert_eq!(departing_view(&mut owner, None), Some(2));
        assert_eq!(departing_view(&mut owner, None), None);
        assert_eq!(owner, None);
    }

    #[test]
    fn centered_between_asymmetric_native_controls() {
        for (viewport, start, end) in [(800., 80., 0.), (800., 12., 102.), (365., 80., 0.)] {
            let center = viewport / 2. - start;
            let (x, w) = centered_span(center, 80., viewport - start - end - 80.);
            assert_eq!(start + x + w / 2., viewport / 2.);
            assert!(w > 0. && x >= 80. && start + x + w <= viewport - end - 80.);
        }
        assert_eq!(centered_span(30., 35., 45.), (30., 0.));
    }
}
