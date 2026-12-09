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

pub(super) fn title_span(
    custom_titlebar: bool,
    center: f32,
    left: f32,
    right: f32,
) -> Option<(f32, f32)> {
    let half = (center - left).min(right - center);
    (custom_titlebar && half > 0.).then_some((center - half, 2. * half))
}

fn title_is_truncated(shaped_width: Pixels, available_width: Pixels) -> bool {
    shaped_width > available_width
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
    (start, width): (f32, f32),
    scale: f32,
    palette: Palette,
    windows_controls: bool,
    font_family: SharedString,
    window: &Window,
) -> Div {
    let full: SharedString = title.into();
    let label = single_line(&full);
    let width = px(width);
    let font_size = px(14. * scale);
    let font_weight = FontWeight::MEDIUM;
    let mut style = window.text_style();
    style.font_family = font_family.clone();
    style.font_weight = font_weight;
    let truncated = window
        .text_system()
        .shape_text(
            label.clone(),
            font_size,
            &[style.to_run(label.len())],
            None,
            None,
        )
        .is_ok_and(|lines| {
            lines
                .iter()
                .any(|line| title_is_truncated(line.size(font_size).width, width))
        });
    div()
        .absolute()
        .top_0()
        .left(px(start))
        .w(width)
        .h_full()
        .flex()
        .items_center()
        .justify_center()
        .child(
            div()
                .id("playback-title")
                .role(gpui_kit::Role::Label)
                .aria_value(full.clone())
                .min_w_0()
                .max_w_full()
                .truncate()
                .text_size(font_size)
                .font_family(font_family)
                .font_weight(font_weight)
                .text_color(rgb(palette.ink))
                .when(windows_controls, |label| label.occlude())
                .child(label)
                .when(truncated, |label| {
                    label.tooltip(move |window, cx| {
                        Tooltip::new(full.clone())
                            .max_w((window.viewport_size().width - px(32.)).min(px(520.)))
                            .build(window, cx)
                    })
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
            let (x, w) = title_span(true, center, 80., viewport - start - end - 80.).unwrap();
            assert_eq!(start + x + w / 2., viewport / 2.);
            assert!(w > 0. && x >= 80. && start + x + w <= viewport - end - 80.);
        }
    }

    #[test]
    fn title_stays_in_the_page_without_custom_chrome_or_room_to_draw() {
        assert_eq!(title_span(false, 100., 50., 150.), None);
        assert_eq!(title_span(true, 30., 35., 45.), None);
        assert!(title_span(true, 100., 50., 150.).is_some());
    }

    #[test]
    fn title_tooltip_is_only_needed_when_the_shaped_label_exceeds_the_span() {
        assert!(!title_is_truncated(px(99.), px(100.)));
        assert!(!title_is_truncated(px(100.), px(100.)));
        assert!(title_is_truncated(px(100.5), px(100.)));
    }
}
