use gpui_kit::{Context, Div, div, prelude::*, px, rgb, rgba};
use media_core::playback::{SubtitleOptions, SubtitlePolicy};

use crate::{
    Card, SettingsView,
    ui::{Palette, player::subtitles::caption as subtitle_caption, settings::row_inset},
    watching::{Detail, WatchRows},
};

pub(super) const AUTO: &str = "自动开启字幕";
const PREVIEW: &str = "字幕预览";
const SIZE: &str = "字体大小";
const OPACITY: &str = "背景不透明度";

const PREVIEW_HEIGHT: f32 = 136.;
const SAMPLE: &str = "这是一条字幕预览";

#[derive(Clone, Copy)]
enum Typography {
    Size { fullscreen: bool },
    Weight,
    Outline,
    SideMargin,
    BottomMargin,
}

impl Typography {
    const ALL: [Self; 6] = [
        Self::Size { fullscreen: false },
        Self::Size { fullscreen: true },
        Self::Weight,
        Self::Outline,
        Self::SideMargin,
        Self::BottomMargin,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::Size { fullscreen: false } => "窗口字号",
            Self::Size { fullscreen: true } => "全屏字号",
            Self::Weight => "字重",
            Self::Outline => "描边",
            Self::SideMargin => "左右边距",
            Self::BottomMargin => "底部边距",
        }
    }

    fn range(self) -> (u16, u16, u16) {
        let ((min, max), step) = match self {
            Self::Size { fullscreen: false } => (SubtitleOptions::WINDOW_SIZE_RANGE, 2),
            Self::Size { fullscreen: true } => (SubtitleOptions::FULLSCREEN_SIZE_RANGE, 2),
            Self::Weight => (SubtitleOptions::WEIGHT_RANGE, 100),
            Self::Outline => ((0, SubtitleOptions::MAX_OUTLINE), 1),
            Self::SideMargin | Self::BottomMargin => ((0, SubtitleOptions::MAX_MARGIN), 5),
        };
        (min, max, step)
    }

    fn field(self, options: &mut SubtitleOptions) -> &mut u16 {
        match self {
            Self::Size { fullscreen: false } => &mut options.window_size,
            Self::Size { fullscreen: true } => &mut options.fullscreen_size,
            Self::Weight => &mut options.weight,
            Self::Outline => &mut options.outline,
            Self::SideMargin => &mut options.side_margin,
            Self::BottomMargin => &mut options.bottom_margin,
        }
    }
}

fn size_choices(fullscreen: bool) -> [(u16, &'static str); 3] {
    let defaults = SubtitleOptions::default();
    let (small, standard, large) = if fullscreen {
        (26, defaults.fullscreen_size, 40)
    } else {
        (16, defaults.window_size, 24)
    };
    [(small, "小"), (standard, "标准"), (large, "大")]
}

fn preview_scale(options: SubtitleOptions, fullscreen: bool, width: f32) -> f32 {
    let size = f32::from(if fullscreen {
        options.fullscreen_size
    } else {
        options.window_size
    });
    let height = f32::from(options.bottom_margin) + size * 1.25;
    let line = f32::from(options.side_margin) * 2. + size * SAMPLE.chars().count() as f32;
    0.55_f32
        .min((PREVIEW_HEIGHT - 6.) / height)
        .min((width - 20.).max(1.) / line)
}

impl SettingsView {
    pub(super) fn subtitle_rows(
        &self,
        rows: &mut WatchRows,
        mut options: SubtitleOptions,
        palette: Palette,
        cx: &Context<Self>,
    ) {
        let mut form = crate::Form::default();
        if rows.matches(Card::Subtitles, AUTO) {
            form.choice(
                AUTO,
                match options.policy {
                    SubtitlePolicy::Off => "可在播放器中手动开启字幕，也可单独阅读字幕列表。",
                    SubtitlePolicy::PreferManual => "没有人工字幕时自动使用 AI 字幕。",
                    SubtitlePolicy::SkipAutomatic => "仅自动开启人工字幕。",
                    SubtitlePolicy::WhenMuted => {
                        "优先使用人工字幕。仅有 AI 字幕时，静音开启，恢复声音后关闭。"
                    }
                },
                SubtitlePolicy::ALL,
                options.policy,
                cx,
                |view, policy, _, cx| {
                    view.edit_player_options(cx, |o| o.subtitles.policy = policy);
                },
            );
        }
        if rows.matches(Card::Subtitles, "允许拖拽字幕") {
            form.bind(
                crate::Row::new("允许拖拽字幕", crate::Control::Toggle(options.draggable)),
                cx,
                |view, i, _, cx| {
                    view.edit_player_options(cx, |o| o.subtitles.draggable = i != 0);
                },
            );
        }
        rows.form(Card::Subtitles, "subtitle-policy", form);
        let card = Card::SubtitleStyle;
        let fullscreen = self.subtitle_fullscreen_preview;
        let sizes = size_choices(fullscreen);
        let size = Typography::Size { fullscreen };
        let current = *size.field(&mut options);
        let direct = !rows.query.is_empty()
            && ("精细排版".contains(rows.query)
                || Typography::ALL.iter().any(|field| field.label().contains(rows.query)));
        let precise = direct || rows.expanded(Detail::Subtitle, cx) && rows.matches(card, SIZE);
        if precise || [SIZE, OPACITY, PREVIEW].iter().any(|title| rows.matches(card, title)) {
            rows.push(
                card,
                row_inset()
                    .id(PREVIEW)
                    .child(self.subtitle_preview(options, rows.width, precise, palette, cx)),
            );
        }
        let mut form = crate::Form::default();
        if rows.matches(card, SIZE) {
            form.choice(SIZE, "", sizes, current, cx, move |view, value, _, cx| {
                view.edit_player_options(cx, |o| *size.field(&mut o.subtitles) = value);
            });
            if !direct {
                rows.disclosure(&mut form, Detail::Subtitle, cx);
            }
        }
        if rows.matches(card, OPACITY) {
            form.step(
                OPACITY,
                options.opacity,
                (0, SubtitleOptions::MAX_OPACITY, 5),
                format!("{}%", options.opacity),
                cx,
                |view, value, _, cx| {
                    view.edit_player_options(cx, |o| o.subtitles.opacity = value);
                },
            );
        }
        if precise {
            for field in Typography::ALL {
                let value = *field.field(&mut options);
                let unit = if matches!(field, Typography::Weight) {
                    ""
                } else {
                    " px"
                };
                form.step(
                    field.label(),
                    value,
                    field.range(),
                    format!("{value}{unit}"),
                    cx,
                    move |view, next, _, cx| {
                        if let Typography::Size { fullscreen } = field {
                            view.subtitle_fullscreen_preview = fullscreen;
                        }
                        view.edit_player_options(cx, |o| *field.field(&mut o.subtitles) = next);
                    },
                );
            }
        }
        rows.form(card, "subtitle-style", form);
    }

    fn subtitle_preview(
        &self,
        options: SubtitleOptions,
        width: f32,
        precise: bool,
        palette: Palette,
        cx: &Context<Self>,
    ) -> Div {
        let fullscreen = self.subtitle_fullscreen_preview;
        let scale = preview_scale(options, fullscreen, width * self.content_scale());
        let side = px(f32::from(options.side_margin) * scale);
        let bottom = px(f32::from(options.bottom_margin) * scale);
        let mut form = crate::Form::default();
        form.choice(
            PREVIEW,
            "",
            [(false, "窗口"), (true, "全屏")],
            fullscreen,
            cx,
            |view, fullscreen, _, cx| {
                view.subtitle_fullscreen_preview = fullscreen;
                cx.notify();
            },
        );
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(form.render("subtitle-preview-mode", None, None, false))
            .child(
                div()
                    .relative()
                    .h(px(PREVIEW_HEIGHT))
                    .flex()
                    .flex_col()
                    .justify_end()
                    .rounded_md()
                    .overflow_hidden()
                    .border_1()
                    .border_color(rgb(palette.border))
                    .bg(rgb(0x384653))
                    .when(precise, |preview| {
                        preview.child(
                            div()
                                .absolute()
                                .top_0()
                                .left(side)
                                .right(side)
                                .bottom(bottom)
                                .border_x_1()
                                .border_b_1()
                                .border_color(rgba(0xffffff50)),
                        )
                    })
                    .child(
                        div()
                            .flex()
                            .justify_center()
                            .mx(side)
                            .mb(bottom)
                            .child(subtitle_caption(SAMPLE.into(), options, fullscreen, scale)),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changing_size_only_affects_the_previewed_mode() {
        for fullscreen in [false, true] {
            let mut options = SubtitleOptions::default();
            let size = Typography::Size { fullscreen };
            let choices = size_choices(fullscreen);
            assert_eq!(choices[1].0, *size.field(&mut options));
            for (value, _) in choices {
                *size.field(&mut options) = value;
                let (min, max, _) = size.range();
                assert!((min..=max).contains(&value));
                let other = Typography::Size { fullscreen: !fullscreen };
                assert_eq!(*other.field(&mut options), size_choices(!fullscreen)[1].0);
            }
        }
    }

    #[test]
    fn large_margins_and_text_fit_inside_the_preview() {
        let options = SubtitleOptions {
            fullscreen_size: SubtitleOptions::FULLSCREEN_SIZE_RANGE.1,
            bottom_margin: SubtitleOptions::MAX_MARGIN,
            side_margin: SubtitleOptions::MAX_MARGIN,
            ..SubtitleOptions::default()
        };
        for width in [300., 420., 688.] {
            let scale = preview_scale(options, true, width);
            assert!(scale > 0.);
            assert!((200. + 96. * 1.22) * scale < PREVIEW_HEIGHT);
            assert!((400. + 96. * SAMPLE.chars().count() as f32) * scale < width);
        }
    }
}
