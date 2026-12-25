use crate::icons::*;
use nsh_core::prelude::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Previous,
    Next,
    Close,
    Rotate,
    Smaller,
    Larger,
    Fit,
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

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn strip_keeps_the_current_photo() {
        assert_eq!(strip_range(0, 3), 0..3);
        assert_eq!(strip_range(14, 100), 12..17);
        assert_eq!(strip_range(99, 100), 95..100);
    }
}
