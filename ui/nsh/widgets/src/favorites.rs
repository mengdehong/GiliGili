use crate::{
    controls::{self, ButtonVariant, button, selection},
    focus::focus_chrome,
    icons::*,
    tokens::{self, ControlContext},
};
use nsh_core::prelude::*;

pub fn sidebar_width(width: f32) -> f32 {
    if width < 640. {
        0.
    } else {
        (width * 0.2).clamp(168., 228.)
    }
}

#[derive(Clone, PartialEq)]
pub struct DirectoryRow {
    pub title: String,
    pub count: Option<u64>,
    pub expanded: Option<bool>,
    pub selected: bool,
    pub enabled: bool,
}

impl DirectoryRow {
    pub fn render(
        &self,
        ctx: Memo<impl ControlContext>,
        height: f32,
        focused: impl Fn() -> bool + Copy + 'static,
        press: impl Fn() + 'static,
    ) -> View {
        let active = self.selected;
        let group = self.expanded.is_some();
        let ink = if active {
            tokens::ACCENT
        } else if group || !self.enabled {
            tokens::MUTED
        } else {
            tokens::INK
        };
        let enabled = self.enabled;
        let scale = ctx.get_untracked().controls().typography.body / 14.;
        let row = view()
            .w_full()
            .h(px(height))
            .flex_row()
            .items_center()
            .gap(px(6. * scale))
            .pl(px(if group { 4. } else { 22. } * scale))
            .pr(px(7. * scale))
            .role(AccessibilityRole::Button)
            .label(self.title.clone())
            .tooltip(controls::icon_hint(self.title.clone()))
            .disabled(!enabled)
            .accessibility_state(move || AccessibilityState {
                disabled: !enabled,
                ..selection(active)
            })
            .on_press(move || {
                if enabled {
                    press()
                }
            })
            .child(self.expanded.map(|open| {
                icon(
                    if open { CHEVRON_DOWN } else { CHEVRON_RIGHT },
                    13. * scale,
                    || tokens::MUTED.rgba(),
                )
            }))
            .child(
                text(self.title.clone())
                    .number_of_lines(1)
                    .text_size(px(if group { 12. } else { 14. } * scale))
                    .text_color(ink)
                    .font_weight(if group {
                        FontWeight::MEDIUM
                    } else {
                        FontWeight::NORMAL
                    })
                    .flex_1()
                    .min_w_0(),
            )
            .child(self.count.map(|n| {
                text(n.to_string())
                    .text_size(px(12. * scale))
                    .text_color(tokens::MUTED)
            }));
        focus_chrome(row, ctx, focused, move || active, tokens::radius::SM)
    }
}

pub fn heading(title: String, count: Option<u64>) -> View {
    view()
        .flex_row()
        .min_w_0()
        .items_center()
        .gap(px(6.))
        .child(
            text(title)
                .text_size(px(16.))
                .text_color(tokens::INK)
                .font_weight(FontWeight::MEDIUM)
                .number_of_lines(1)
                .min_w_0()
                .test_id("favorites-heading"),
        )
        .child(count.map(|n| {
            text(format!("{n} 个视频"))
                .text_size(px(12.))
                .text_color(tokens::MUTED)
                .flex_none()
        }))
}

#[derive(Clone, Copy, PartialEq)]
pub enum FolderAction {
    Privacy,
    Save,
}

pub fn folder_form(
    ctx: Memo<impl ControlContext>,
    fields: impl IntoElement,
    extra: impl IntoElement,
    public: impl Fn() -> bool + Copy + 'static,
    busy: impl Fn() -> bool + Copy + 'static,
    enabled: impl Fn() -> bool + Copy + 'static,
    press: impl Fn(FolderAction) + Copy + 'static,
) -> View {
    view()
        .w_full()
        .gap(px(8.))
        .child(fields)
        .child(
            controls::switch_row(
                ctx,
                None,
                "公开收藏夹",
                None,
                || false,
                public,
                move || !busy(),
                move || press(FolderAction::Privacy),
            )
            .test_id("folder-public"),
        )
        .child(extra)
        .child(
            button(
                ctx,
                None,
                move || if busy() { "正在保存…" } else { "保存" },
                ButtonVariant::Primary,
                || false,
                || false,
                move || enabled() && !busy(),
                move || press(FolderAction::Save),
            )
            .test_id("save-folder"),
        )
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum BatchAction {
    Copy,
    Move,
    Remove,
}
impl BatchAction {
    pub fn label(self) -> &'static str {
        match self {
            Self::Copy => "复制到",
            Self::Move => "移动到",
            Self::Remove => "移出收藏夹",
        }
    }
}
pub fn batch_actions(owned: bool, has_target: bool) -> Vec<BatchAction> {
    [
        has_target.then_some(BatchAction::Copy),
        (owned && has_target).then_some(BatchAction::Move),
        owned.then_some(BatchAction::Remove),
    ]
    .into_iter()
    .flatten()
    .collect()
}
