use crate::icons::*;
use nsh_core::{ResizeMode, prelude::*};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Previous,
    Next,
    Close,
    Rotate,
    Smaller,
    Larger,
    Fit,
    Copy,
    Save,
    Fullscreen,
    PopOut,
    Select(usize),
}

impl Action {
    pub fn key(key: &str) -> Option<Self> {
        Some(match key {
            "back" | "escape" => Self::Close,
            "pageUp" | "previous" => Self::Previous,
            "pageDown" | "next" => Self::Next,
            "ok" => Self::Fit,
            "r" => Self::Rotate,
            "-" => Self::Smaller,
            "=" | "+" => Self::Larger,
            "f" => Self::Fullscreen,
            _ => return None,
        })
    }
    pub fn destination(self, index: usize, count: usize) -> Option<usize> {
        let next = match self {
            Self::Previous => index.checked_sub(1)?,
            Self::Next => index.checked_add(1)?,
            Self::Select(i) => i,
            _ => return None,
        };
        (next < count && next != index).then_some(next)
    }
    pub fn title(self) -> &'static str {
        match self {
            Self::Previous => "上一张",
            Self::Next => "下一张",
            Self::Close => "关闭图片",
            Self::Rotate => "顺时针旋转",
            Self::Smaller => "缩小",
            Self::Larger => "放大",
            Self::Fit => "适应窗口",
            Self::Copy => "复制图片",
            Self::Save => "保存原图",
            Self::Fullscreen => "全屏",
            Self::PopOut => "在独立窗口打开",
            Self::Select(_) => "查看图片",
        }
    }
    fn glyph(self) -> &'static str {
        match self {
            Self::Previous => BACK,
            Self::Next => CHEVRON_RIGHT,
            Self::Close => CLOSE,
            Self::Rotate => ROTATE,
            Self::Smaller => include_str!("../../../../assets/icons/iconoir/minus.svg"),
            Self::Larger => PLUS,
            Self::Fit => SMALL,
            Self::Copy => COPY,
            Self::Save => DOWNLOAD,
            Self::Fullscreen => BIG,
            Self::PopOut => include_str!("../../../../assets/icons/iconoir/open-new-window.svg"),
            Self::Select(_) => MEDIA_IMAGE,
        }
    }
}

pub fn tool(action: Action, edge: f32) -> View {
    view()
        .size(px(edge))
        .items_center()
        .justify_center()
        .rounded(px(6.))
        .child(icon(action.glyph(), edge * 0.51, || rgb(0xffffff)))
}

pub fn counter(index: usize, count: usize, size: f32) -> Text {
    text(format!("{} / {count}", index.saturating_add(1)))
        .font_family("monospace")
        .text_size(px(size))
        .text_color(rgb(0xffffff))
        .number_of_lines(1)
}

pub fn strip_range(index: usize, count: usize) -> std::ops::Range<usize> {
    let first = index.saturating_sub(2).min(count.saturating_sub(5));
    first..first.saturating_add(5).min(count)
}

pub fn thumbnail_strip(index: usize, count: usize, thumbnail: impl Fn(usize) -> View) -> View {
    view()
        .flex_row()
        .self_center()
        .items_center()
        .gap(px(4.))
        .p(px(3.))
        .rounded(px(7.))
        .bg(rgb(0x14161a).opacity(0.83))
        .children(strip_range(index, count).map(|i| {
            view()
                .size(px(38.))
                .rounded(px(5.))
                .overflow_hidden()
                .border(px(2.))
                .border_color(rgb(0xffffff).opacity(if i == index { 1. } else { 0. }))
                .opacity(if i == index { 1.0_f32 } else { 0.72 })
                .child(thumbnail(i))
        }))
}

pub fn thumbnail_layout(single: bool, dimensions: Option<(u32, u32)>) -> (f32, f32, bool) {
    let Some((width, height)) = dimensions.filter(|&(w, h)| single && w > 0 && h > 0) else {
        return (96., 96., false);
    };
    let ratio = height as f32 / width as f32;
    if ratio > 2.2 {
        (140., 220., true)
    } else if ratio < 64. / 240. {
        (240., 64., false)
    } else {
        let maximum = 240_f32.min(220. / ratio);
        let minimum = 64_f32.max(64. / ratio).min(maximum);
        let width = (width as f32).clamp(minimum, maximum);
        (width, width * ratio, false)
    }
}

pub fn tile(content: impl IntoElement, radius: f32) -> View {
    view()
        .size_full()
        .rounded(px(radius))
        .overflow_hidden()
        .child(content)
        .child(
            view()
                .absolute()
                .inset_0()
                .rounded(px(radius))
                .border_1()
                .border_color(rgb(0xffffff).opacity(0.1))
                .pointer_events(PointerEvents::None),
        )
}

pub fn photo_grid(pictures: Vec<super::Picture>, open: impl Fn(usize) + Copy + 'static) -> View {
    let single = pictures.len() == 1;
    view().w_full().flex_row().flex_wrap().gap(px(6.)).children(
        pictures.into_iter().enumerate().map(|(i, picture)| {
            let (width, height, tall) = thumbnail_layout(single, picture.size);
            let image = image(picture.thumbnail.unwrap_or(picture.url))
                .size_full()
                .object_fit(ResizeMode::Cover);
            tile(image, 8.)
                .w(px(width))
                .h(px(height))
                .max_w_full()
                .role(AccessibilityRole::Button)
                .label(format!("查看第 {} 张图片", i + 1))
                .child(tall.then(|| {
                    text("长图")
                        .absolute()
                        .bottom(px(4.))
                        .right(px(4.))
                        .text_color(rgb(0xffffff))
                        .bg(rgb(0).opacity(0.6))
                }))
                .on_press(move || open(i))
        }),
    )
}

#[derive(PartialEq)]
pub struct Toolbar {
    pub still: bool,
    pub independent: bool,
    pub ready: bool,
    pub rotating: bool,
    pub copying: bool,
    pub saving: bool,
    pub scale: f32,
}

impl Toolbar {
    pub fn actions(&self) -> impl Iterator<Item = (Action, bool)> {
        [
            (Action::Smaller, self.still, self.ready),
            (Action::Fit, self.still, self.ready),
            (Action::Larger, self.still, self.ready),
            (Action::Rotate, self.still, self.ready && !self.rotating),
            (Action::Copy, true, self.ready && !self.copying),
            (Action::Save, true, self.ready && !self.saving),
            (Action::Fullscreen, self.independent, true),
        ]
        .into_iter()
        .filter(|(_, visible, _)| *visible)
        .map(|(action, _, enabled)| (action, enabled))
    }

    pub fn width(&self) -> f32 {
        self.actions()
            .map(|(action, _)| if action == Action::Fit { 64. } else { 32. })
            .sum::<f32>()
            - 4.
    }

    pub fn view(&self, host: impl Fn(usize) -> View) -> View {
        view()
            .flex_row()
            .items_center()
            .gap(px(4.))
            .h(px(28.))
            .children(self.actions().enumerate().map(|(i, (action, enabled))| {
                let control = if action == Action::Fit {
                    view()
                        .w(px(60.))
                        .h(px(28.))
                        .items_center()
                        .justify_center()
                        .child(
                            text(format!("{:.0}%", self.scale * 100.))
                                .text_color(rgb(0xffffff))
                                .text_size(px(12.)),
                        )
                } else {
                    tool(action, 28.)
                };
                control
                    .flex_none()
                    .opacity(if enabled { 1.0_f32 } else { 0.42 })
                    .child(host(i).absolute().inset_0())
            }))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn grid_limits_extreme_aspect_ratios_and_strip_keeps_the_current_photo() {
        assert_eq!(
            thumbnail_layout(true, Some((1200, 4000))),
            (140., 220., true)
        );
        assert_eq!(
            thumbnail_layout(true, Some((1200, 100))),
            (240., 64., false)
        );
        assert_eq!(
            thumbnail_layout(false, Some((1200, 100))),
            (96., 96., false)
        );
        assert_eq!(thumbnail_layout(true, Some((0, 0))), (96., 96., false));
        assert_eq!(strip_range(0, 3), 0..3);
        assert_eq!(strip_range(14, 100), 12..17);
        assert_eq!(strip_range(99, 100), 95..100);
    }
}
