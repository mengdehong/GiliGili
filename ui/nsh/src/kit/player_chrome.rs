//! Shared VOD + Live player chrome primitives.
//!
//! Eliminates visual drift between `detail/video` and `browse/live`, enforces
//! TV overscan safety on fullscreen HUDs, unifies HUD pills into a single
//! borderless translucent dialect, and provides the hierarchical `More Tools`
//! sheet (with optional Phone/Touch top 4-tile quick actions row).

use std::rc::Rc;

use nsh_core::prelude::*;

use crate::{
    kit::{
        controls::inset_divider,
        focus::{focus_border_width, shows_focus},
        sheet::{SheetConfig, SheetPresentation, adaptive_sheet, sheet_row},
    },
    policy::UiContext,
    style::{BACK, icon, selection},
    tokens::{self, ControlScale, TypeScale},
};

/// Multi-stop top-to-bottom obsidian player gradient scrim (pointer-transparent).
/// Keeps white text & icons crisp even over pure-white video frames.
pub fn top_scrim(height: f32) -> View {
    view()
        .absolute()
        .top_0()
        .left_0()
        .right_0()
        .h(px(height))
        .bg_linear_to_b()
        .gradient_from(rgb(tokens::player::SCRIM).opacity(tokens::player::HUD_BAR_ALPHA))
        .gradient_via(rgb(tokens::player::SCRIM).opacity(tokens::player::HUD_SCRIM_MID_ALPHA))
        .gradient_via_position(Percentage(0.48))
        .gradient_to(tokens::transparent())
        .pointer_events(PointerEvents::None)
}

/// Multi-stop bottom-to-top obsidian player gradient scrim (pointer-transparent).
/// Keeps subtitles, scrub bars, and controls crisp over bright frames.
pub fn bottom_scrim(height: f32) -> View {
    view()
        .absolute()
        .bottom_0()
        .left_0()
        .right_0()
        .h(px(height))
        .bg_linear_to_t()
        .gradient_from(rgb(tokens::player::SCRIM).opacity(tokens::player::HUD_BAR_ALPHA))
        .gradient_via(rgb(tokens::player::SCRIM).opacity(tokens::player::HUD_SCRIM_MID_ALPHA))
        .gradient_via_position(Percentage(0.48))
        .gradient_to(tokens::transparent())
        .pointer_events(PointerEvents::None)
}

/// Overscan-safe container for top or bottom player HUD rows.
///
/// In fullscreen, honors [`UiContext::fullscreen_hud_insets`] (`>= 24dp H / 20dp V` on TV,
/// cutout-safe on phones/tablets). Inline uses compact edge padding.
pub fn hud_bar_container(ctx: Memo<UiContext>, fullscreen: bool) -> View {
    view()
        .w_full()
        .flex_row()
        .items_center()
        .gap(move || {
            px(if ctx.get().is_tv() {
                tokens::space::SM
            } else {
                tokens::space::XS
            })
        })
        .pl(move || {
            let policy = ctx.get();
            px(if fullscreen {
                policy.fullscreen_hud_insets().left
            } else {
                tokens::space::SM
            })
        })
        .pr(move || {
            let policy = ctx.get();
            px(if fullscreen {
                policy.fullscreen_hud_insets().right
            } else {
                tokens::space::SM
            })
        })
        .py(move || {
            let policy = ctx.get();
            px(if fullscreen {
                if policy.is_tv() {
                    tokens::space::SM
                } else {
                    tokens::space::XS
                }
            } else {
                tokens::space::XS
            })
        })
}

/// Consistent circular translucent obsidian overlay button (`rgba(15,18,22,0.76)` with
/// subtle `rgba(255,255,255,0.14)` ring) used for floating Back, Lock, and Rotate controls.
pub fn floating_pill_button(
    ctx: Memo<UiContext>,
    glyph: &'static str,
    name: &'static str,
    focused: impl Fn() -> bool + Copy + 'static,
    on_press: impl Fn() + 'static,
) -> View {
    view()
        .size(move || px(ControlScale::for_distance(ctx.get().distance).button))
        .flex_none()
        .items_center()
        .justify_center()
        .rounded_full()
        .bg(move || {
            if shows_focus(ctx.get(), focused()) {
                rgb(tokens::FOCUS_SURFACE)
            } else {
                tokens::player::floating_btn_bg()
            }
        })
        .border(move || {
            px(if shows_focus(ctx.get(), focused()) {
                focus_border_width(ctx.get())
            } else {
                1.
            })
        })
        .border_color(move || {
            if shows_focus(ctx.get(), focused()) {
                rgb(tokens::FOCUS_RING)
            } else {
                tokens::player::floating_btn_border()
            }
        })
        .hover(|s| s.bg(tokens::player::floating_btn_hover()))
        .active(|s| s.opacity(0.75))
        .role(AccessibilityRole::Button)
        .label(name)
        .accessibility_state(move || selection(shows_focus(ctx.get(), focused())))
        .on_press(on_press)
        .child(dynamic(move || {
            let size = ControlScale::for_distance(ctx.get().distance).icon;
            icon(glyph, size, || rgb(tokens::player::INK))
        }))
}

/// Floating translucent Back pill rendered on the video scrim (used on Tablet & Phone
/// Detail inline players so titles never print twice).
pub fn floating_back_button(
    ctx: Memo<UiContext>,
    focused: impl Fn() -> bool + Copy + 'static,
    on_press: impl Fn() + 'static,
) -> View {
    floating_pill_button(ctx, BACK, "返回", focused, on_press).test_id("player-floating-back")
}

/// Unified obsidian glass VOD + Live HUD icon button.
///
/// Resting: `HUD_PILL_BG` (`rgba(15,18,22,0.62)`) + subtle `1px` `hud_pill_border()`.
/// Active: crisp `ACCENT` ink + soft accent tint.
/// Focused (TV/keyboard): `FOCUS_SURFACE` lift + crisp `FOCUS_RING`.
pub fn hud_icon_button(
    ctx: Memo<UiContext>,
    glyph: &'static str,
    name: &'static str,
    focused: impl Fn() -> bool + Copy + 'static,
    active: impl Fn() -> bool + Copy + 'static,
    on_press: impl Fn() + 'static,
) -> View {
    view()
        .size(move || px(ControlScale::for_distance(ctx.get().distance).button))
        .flex_none()
        .flex_col()
        .items_center()
        .justify_center()
        .rounded_full()
        .border(move || {
            px(if shows_focus(ctx.get(), focused()) {
                focus_border_width(ctx.get())
            } else {
                1.
            })
        })
        .border_color(move || {
            if shows_focus(ctx.get(), focused()) {
                rgb(tokens::FOCUS_RING)
            } else {
                tokens::player::hud_pill_border()
            }
        })
        .bg(move || {
            if shows_focus(ctx.get(), focused()) {
                rgb(tokens::FOCUS_SURFACE)
            } else if active() {
                tokens::player::hud_pill_active_bg()
            } else {
                tokens::player::hud_pill_bg()
            }
        })
        .hover(|s| s.bg(tokens::player::hud_pill_hover()))
        .active(|s| s.opacity(0.74))
        .role(AccessibilityRole::Button)
        .label(name)
        .accessibility_state(move || selection(shows_focus(ctx.get(), focused()) || active()))
        .on_press(on_press)
        .child(dynamic(move || {
            let size = ControlScale::for_distance(ctx.get().distance).icon;
            icon(glyph, size, move || {
                rgb(if shows_focus(ctx.get(), focused()) || active() {
                    tokens::ACCENT
                } else {
                    tokens::player::INK
                })
            })
        }))
}

/// Unified obsidian glass VOD + Live HUD text chip (e.g. `1080P`, `1.25×`, `选集`, `弹幕`, `更多`).
pub fn hud_chip(
    ctx: Memo<UiContext>,
    caption: impl IntoReactive<SharedString>,
    focused: impl Fn() -> bool + Copy + 'static,
    active: impl Fn() -> bool + Copy + 'static,
    on_press: impl Fn() + 'static,
) -> View {
    let caption = caption.into_reactive();
    let label_a11y = caption.clone();
    view()
        .h(move || px(ControlScale::for_distance(ctx.get().distance).pill_height))
        .px(move || {
            px(if ctx.get().is_tv() {
                tokens::space::LG
            } else {
                tokens::space::MD
            })
        })
        .flex_none()
        .flex_row()
        .items_center()
        .justify_center()
        .rounded_full()
        .border(move || {
            px(if shows_focus(ctx.get(), focused()) {
                focus_border_width(ctx.get())
            } else {
                1.
            })
        })
        .border_color(move || {
            if shows_focus(ctx.get(), focused()) {
                rgb(tokens::FOCUS_RING)
            } else {
                tokens::player::hud_pill_border()
            }
        })
        .bg(move || {
            if shows_focus(ctx.get(), focused()) {
                rgb(tokens::FOCUS_SURFACE)
            } else if active() {
                tokens::player::hud_pill_active_bg()
            } else {
                tokens::player::hud_pill_bg()
            }
        })
        .hover(|s| s.bg(tokens::player::hud_pill_hover()))
        .active(|s| s.opacity(0.74))
        .role(AccessibilityRole::Button)
        .label(move || label_a11y.get())
        .accessibility_state(move || selection(shows_focus(ctx.get(), focused()) || active()))
        .on_press(on_press)
        .child(
            text(caption)
                .text_size(move || px(TypeScale::for_distance(ctx.get().distance).label))
                .text_color(move || {
                    rgb(if shows_focus(ctx.get(), focused()) || active() {
                        tokens::ACCENT
                    } else {
                        tokens::player::INK
                    })
                })
                .font_weight(FontWeight::MEDIUM)
                .number_of_lines(1),
        )
}

/// Clean progress track with buffered bar and played accent bar.
pub fn progress_bar(
    progress: impl Fn() -> f32 + Copy + 'static,
    buffered: impl Fn() -> f32 + Copy + 'static,
    height: f32,
) -> View {
    view()
        .w_full()
        .h(px(height))
        .rounded_full()
        .bg(rgb(tokens::player::TRACK))
        .overflow_hidden()
        .child(
            view()
                .absolute()
                .left_0()
                .top_0()
                .bottom_0()
                .bg(rgb(tokens::player::BUFFERED))
                .w(move || relative(buffered().clamp(0., 1.))),
        )
        .child(
            view()
                .absolute()
                .left_0()
                .top_0()
                .bottom_0()
                .bg(rgb(tokens::ACCENT))
                .w(move || relative(progress().clamp(0., 1.))),
        )
}

/// Unified player status / buffering / error overlay (including `audio_output` recovery CTA).
pub fn status_overlay(
    ctx: Memo<UiContext>,
    message: impl IntoReactive<SharedString>,
    action_label: Option<&'static str>,
    on_action: Option<Rc<dyn Fn()>>,
) -> View {
    let action_btn = action_label.zip(on_action).map(|(caption, callback)| {
        view()
            .role(AccessibilityRole::Button)
            .label(caption)
            .h(move || px(ControlScale::for_distance(ctx.get().distance).pill_height))
            .px(px(tokens::space::XL))
            .rounded_full()
            .bg(rgb(tokens::FOCUS_SURFACE))
            .border(move || px(focus_border_width(ctx.get())))
            .border_color(rgb(tokens::FOCUS_RING))
            .items_center()
            .justify_center()
            .hover(|s| s.bg(rgb(tokens::RAISED)))
            .active(|s| s.opacity(0.75))
            .on_press(move || callback())
            .child(
                text(caption)
                    .text_size(move || px(TypeScale::for_distance(ctx.get().distance).label))
                    .text_color(rgb(tokens::ACCENT))
                    .font_weight(FontWeight::MEDIUM)
                    .number_of_lines(1),
            )
    });

    view()
        .absolute()
        .inset_0()
        .bg(rgb(tokens::player::SCRIM).opacity(0.76))
        .items_center()
        .justify_center()
        .gap(px(tokens::space::MD))
        .p(px(tokens::space::XL))
        .child(
            text(message)
                .text_size(move || px(TypeScale::for_distance(ctx.get().distance).body))
                .text_color(rgb(tokens::player::INK))
                .number_of_lines(3),
        )
        .children(action_btn)
}

// ---- Hierarchical More Tools sheet builder ----

/// Quick action tile displayed in the top 4-tile row of `More Tools` on Phone/Touch
/// [`SheetPresentation::BottomSheet`] (e.g. `倍速`, `清晰度`, `仅音频`, `定时暂停`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QuickActionTile {
    pub id: &'static str,
    pub icon: &'static str,
    pub label: SharedString,
    pub value: Option<SharedString>,
    pub active: bool,
    pub enabled: bool,
}

impl QuickActionTile {
    pub fn new(id: &'static str, icon: &'static str, label: impl Into<SharedString>) -> Self {
        Self {
            id,
            icon,
            label: label.into(),
            value: None,
            active: false,
            enabled: true,
        }
    }

    pub fn with_value(mut self, value: impl Into<SharedString>) -> Self {
        self.value = Some(value.into());
        self
    }

    pub fn active(mut self, active: bool) -> Self {
        self.active = active;
        self
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }
}

/// Row kind inside the consolidated `More Tools` player sheet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ToolEntryKind {
    Action,
    Toggle { active: bool },
    Submenu { summary: Option<String> },
    Divider,
}

/// Entry displayed in [`more_tools_sheet`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolEntry {
    pub id: &'static str,
    pub icon: Option<&'static str>,
    pub label: String,
    pub kind: ToolEntryKind,
    pub enabled: bool,
}

impl ToolEntry {
    pub fn action(id: &'static str, icon: &'static str, label: impl Into<String>) -> Self {
        Self {
            id,
            icon: Some(icon),
            label: label.into(),
            kind: ToolEntryKind::Action,
            enabled: true,
        }
    }

    pub fn toggle(
        id: &'static str,
        icon: &'static str,
        label: impl Into<String>,
        active: bool,
    ) -> Self {
        Self {
            id,
            icon: Some(icon),
            label: label.into(),
            kind: ToolEntryKind::Toggle { active },
            enabled: true,
        }
    }

    pub fn submenu(
        id: &'static str,
        icon: &'static str,
        label: impl Into<String>,
        summary: Option<String>,
    ) -> Self {
        Self {
            id,
            icon: Some(icon),
            label: label.into(),
            kind: ToolEntryKind::Submenu { summary },
            enabled: true,
        }
    }

    pub fn divider() -> Self {
        Self {
            id: "divider",
            icon: None,
            label: String::new(),
            kind: ToolEntryKind::Divider,
            enabled: false,
        }
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.enabled = !disabled;
        self
    }

    pub fn is_focusable(&self) -> bool {
        self.enabled && !matches!(self.kind, ToolEntryKind::Divider)
    }
}

/// Focus-trapped key handler for [`more_tools_sheet`] that automatically skips dividers
/// and disabled items.
pub fn more_tools_key(
    key: &str,
    entries: &[ToolEntry],
    focus: Signal<usize>,
    on_dismiss: impl FnOnce(),
    on_select: impl FnOnce(usize),
) -> bool {
    let current = focus.get_untracked();
    let step = |from: usize, forward: bool| -> Option<usize> {
        if entries.is_empty() {
            return None;
        }
        if forward {
            ((from + 1)..entries.len()).find(|&i| entries[i].is_focusable())
        } else {
            (0..from).rev().find(|&i| entries[i].is_focusable())
        }
    };
    match key {
        "back" | "left" => {
            on_dismiss();
            true
        }
        "ok" | "right" => {
            if entries.get(current).is_some_and(ToolEntry::is_focusable) {
                on_select(current);
            }
            true
        }
        "up" | "shiftTab" => {
            if let Some(next) = step(current, false) {
                focus.set(next);
            }
            true
        }
        "down" | "tab" => {
            if let Some(next) = step(current, true) {
                focus.set(next);
            }
            true
        }
        _ => false,
    }
}

/// Return entries visible for the given sheet presentation, omitting rows whose
/// `id` is already surfaced by the top Quick Actions row on [`SheetPresentation::BottomSheet`].
/// Preserves original indices so selection callbacks map directly to the backing action list.
pub fn visible_entries_for_presentation(
    presentation: SheetPresentation,
    quick_actions: &[QuickActionTile],
    entries: &[ToolEntry],
) -> Vec<(usize, ToolEntry)> {
    let hide_covered = presentation == SheetPresentation::BottomSheet && !quick_actions.is_empty();
    entries
        .iter()
        .enumerate()
        .filter(|(_, entry)| {
            if !hide_covered || matches!(entry.kind, ToolEntryKind::Divider) {
                return true;
            }
            !quick_actions.iter().any(|tile| tile.id == entry.id)
        })
        .map(|(idx, entry)| (idx, entry.clone()))
        .collect()
}

/// Consolidated `More Tools` sheet rendered inside [`adaptive_sheet`].
/// For a Phone/Touch top 4-tile Quick Actions row, use [`more_tools_sheet_with_quick_actions`].
pub fn more_tools_sheet(
    ctx: Memo<UiContext>,
    title: impl Into<SharedString>,
    entries: Signal<Vec<ToolEntry>>,
    focused: Signal<usize>,
    on_dismiss: impl Fn() + Copy + 'static,
    on_select: impl Fn(usize) + Copy + 'static,
) -> View {
    let empty_quick = signal(Vec::new());
    more_tools_sheet_with_quick_actions(
        ctx,
        title,
        empty_quick,
        entries,
        focused,
        on_dismiss,
        |_| {},
        on_select,
    )
}

/// Consolidated `More Tools` sheet supporting an optional top 4-tile Quick Actions row
/// on Phone/Touch (`BottomSheet`) above clean grouped secondary rows, all on the opaque
/// elevated sheet surface.
#[allow(clippy::too_many_arguments)]
pub fn more_tools_sheet_with_quick_actions(
    ctx: Memo<UiContext>,
    title: impl Into<SharedString>,
    quick_actions: Signal<Vec<QuickActionTile>>,
    entries: Signal<Vec<ToolEntry>>,
    focused: Signal<usize>,
    on_dismiss: impl Fn() + Copy + 'static,
    on_quick_action: impl Fn(usize) + Copy + 'static,
    on_select: impl Fn(usize) + Copy + 'static,
) -> View {
    let config = SheetConfig::new("player-more-tools", title).translucent();
    let quick_row = when(
        move || {
            SheetPresentation::from_context(ctx.get()) == SheetPresentation::BottomSheet
                && !quick_actions.with(Vec::is_empty)
        },
        move || {
            dynamic(move || {
                let tiles: Vec<_> = quick_actions.get().into_iter().take(4).collect();
                view()
                    .w_full()
                    .flex_row()
                    .gap(px(tokens::space::SM))
                    .pb(px(tokens::space::MD))
                    .children(tiles.into_iter().enumerate().map(move |(index, tile)| {
                        let active = tile.active;
                        let enabled = tile.enabled;
                        let label_text = tile.label.clone();
                        let value_text = tile.value.clone();
                        view()
                            .test_id(tile.id)
                            .flex_1()
                            .min_w_0()
                            .flex_col()
                            .items_center()
                            .justify_center()
                            .gap(px(4.))
                            .py(px(tokens::space::MD))
                            .px(px(tokens::space::XS))
                            .rounded(px(tokens::radius::LG))
                            .bg(if active {
                                tokens::active_fill_rgba()
                            } else {
                                rgb(tokens::RAISED)
                            })
                            .opacity(if enabled { 1. } else { 0.45 })
                            .hover(|s| s.bg(rgb(tokens::HOVER)))
                            .active(|s| s.opacity(0.75))
                            .role(AccessibilityRole::Button)
                            .label(label_text.clone())
                            .accessibility_state(move || selection(active))
                            .when(enabled, move |v| v.on_press(move || on_quick_action(index)))
                            .child(dynamic(move || {
                                let icon_size =
                                    ControlScale::for_distance(ctx.get().distance).icon * 0.9;
                                icon(tile.icon, icon_size, move || {
                                    rgb(if active { tokens::ACCENT } else { tokens::INK })
                                })
                            }))
                            .children(value_text.map(|value| {
                                text(value)
                                    .text_size(move || {
                                        px(TypeScale::for_distance(ctx.get().distance).badge)
                                    })
                                    .text_color(rgb(if active {
                                        tokens::ACCENT
                                    } else {
                                        tokens::INK
                                    }))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .number_of_lines(1)
                            }))
                            .child(
                                text(label_text)
                                    .text_size(move || {
                                        px(TypeScale::for_distance(ctx.get().distance).badge)
                                    })
                                    .text_color(rgb(if active {
                                        tokens::ACCENT
                                    } else {
                                        tokens::MUTED
                                    }))
                                    .number_of_lines(1),
                            )
                    }))
            })
        },
    );

    let grouped_entries =
        dynamic(move || {
            let presentation = SheetPresentation::from_context(ctx.get());
            let quick = quick_actions.get();
            let list = entries.get();
            let visible = visible_entries_for_presentation(presentation, &quick, &list);
            // Split entries by ToolEntryKind::Divider into calm grouped surface cards.
            let mut groups: Vec<Vec<(usize, ToolEntry)>> = Vec::new();
            let mut current: Vec<(usize, ToolEntry)> = Vec::new();
            for (index, entry) in visible {
                if matches!(entry.kind, ToolEntryKind::Divider) {
                    if !current.is_empty() {
                        groups.push(std::mem::take(&mut current));
                    }
                } else {
                    current.push((index, entry));
                }
            }
            if !current.is_empty() {
                groups.push(current);
            }

            view()
                .flex_col()
                .gap(px(tokens::space::MD))
                .children(groups.into_iter().map(move |group| {
                    let len = group.len();
                    view()
                        .w_full()
                        .flex_col()
                        .rounded(px(tokens::radius::XL))
                        .bg(rgb(tokens::SURFACE).opacity(0.85))
                        .border_1()
                        .border_color(tokens::hairline())
                        .overflow_hidden()
                        .children(group.into_iter().enumerate().map(
                            move |(pos, (index, entry))| {
                                let has_next = pos + 1 < len;
                                let row = match entry.kind {
                                    ToolEntryKind::Action => sheet_row(
                                        ctx,
                                        entry.icon,
                                        entry.label,
                                        None,
                                        move || focused.get() == index,
                                        || false,
                                        false,
                                        entry.enabled,
                                        move || on_select(index),
                                    )
                                    .test_id(entry.id),
                                    ToolEntryKind::Toggle { active } => sheet_row(
                                        ctx,
                                        entry.icon,
                                        entry.label,
                                        None,
                                        move || focused.get() == index,
                                        move || active,
                                        false,
                                        entry.enabled,
                                        move || on_select(index),
                                    )
                                    .test_id(entry.id),
                                    ToolEntryKind::Submenu { summary } => sheet_row(
                                        ctx,
                                        entry.icon,
                                        entry.label,
                                        summary.map(SharedString::from),
                                        move || focused.get() == index,
                                        || false,
                                        true,
                                        entry.enabled,
                                        move || on_select(index),
                                    )
                                    .test_id(entry.id),
                                    ToolEntryKind::Divider => view(),
                                };
                                view()
                                    .w_full()
                                    .flex_col()
                                    .child(row)
                                    .children(has_next.then(|| inset_divider(48.)))
                            },
                        ))
                }))
        });

    let body = scroll().flex_1().scrollbar(false).child(
        view()
            .flex_col()
            .p(px(tokens::space::MD))
            .child(quick_row)
            .child(grouped_entries),
    );
    adaptive_sheet(ctx, config, on_dismiss, body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tool_entry_focusability_skips_dividers_and_disabled() {
        let items = [
            ToolEntry::toggle("repeat", "repeat", "单集循环", true),
            ToolEntry::divider(),
            ToolEntry::submenu("picture", "frame", "画面调整", Some("默认".into())),
            ToolEntry::action("stats", "stats", "播放统计").disabled(true),
            ToolEntry::action("lock", "shield", "锁定控件"),
        ];
        assert!(items[0].is_focusable());
        assert!(!items[1].is_focusable());
        assert!(items[2].is_focusable());
        assert!(!items[3].is_focusable());
        assert!(items[4].is_focusable());
    }

    #[test]
    fn bottom_sheet_deduplicates_quick_action_rows_while_right_drawer_keeps_all() {
        let quick = vec![
            QuickActionTile::new("more-speed", "clock", "倍速"),
            QuickActionTile::new("more-quality", "settings", "清晰度"),
            QuickActionTile::new("more-audio-only", "sound", "仅音频"),
            QuickActionTile::new("more-timer", "clock", "定时暂停"),
        ];
        let entries = vec![
            ToolEntry::submenu("more-quality", "settings", "画质与编码", None),
            ToolEntry::toggle("more-audio-only", "sound", "仅播放音频", false),
            ToolEntry::submenu("more-speed", "clock", "播放速度", None),
            ToolEntry::submenu("more-danmaku", "chat", "弹幕设置", None),
            ToolEntry::divider(),
            ToolEntry::submenu("more-timer", "clock", "定时暂停", None),
            ToolEntry::action("more-stats", "stats", "播放统计"),
        ];

        let bottom =
            visible_entries_for_presentation(SheetPresentation::BottomSheet, &quick, &entries);
        let bottom_ids: Vec<(usize, &str)> = bottom.iter().map(|(i, e)| (*i, e.id)).collect();
        assert_eq!(
            bottom_ids,
            vec![(3, "more-danmaku"), (4, "divider"), (6, "more-stats")]
        );

        let drawer =
            visible_entries_for_presentation(SheetPresentation::RightDrawer, &quick, &entries);
        assert_eq!(drawer.len(), entries.len());
    }
}
