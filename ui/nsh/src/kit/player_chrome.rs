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
        controls::{icon_hint, inset_divider, switch_row},
        focus::{focus_border_width, focus_ring_only, reveal_focused, shows_focus},
        sheet::{SheetConfig, SheetPresentation, adaptive_sheet, styled_row},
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

fn hud_target(
    ctx: Memo<UiContext>,
    focused: impl Fn() -> bool + Copy + 'static,
    active: impl Fn() -> bool + Copy + 'static,
    on_press: impl Fn() + 'static,
) -> View {
    let size = move || {
        px(ControlScale::for_distance(ctx.get().distance)
            .button
            .max(44.))
    };
    focus_ring_only(
        view()
            .min_w(size)
            .h(size)
            .flex_none()
            .items_center()
            .justify_center(),
        ctx,
        focused,
        tokens::radius::SM,
    )
    .bg(move || {
        if shows_focus(ctx.get(), focused()) {
            rgb(tokens::player::HOVER)
        } else {
            tokens::transparent()
        }
    })
    .hover(|s| s.bg(rgb(tokens::player::HOVER)))
    .active(|s| s.bg(rgb(tokens::player::PRESSED)))
    .role(AccessibilityRole::Button)
    .accessibility_state(move || selection(shows_focus(ctx.get(), focused()) || active()))
    .on_press(on_press)
}

pub fn floating_pill_button(
    ctx: Memo<UiContext>,
    glyph: &'static str,
    name: &'static str,
    focused: impl Fn() -> bool + Copy + 'static,
    on_press: impl Fn() + 'static,
) -> View {
    let size = move || {
        px(ControlScale::for_distance(ctx.get().distance)
            .button
            .max(44.))
    };
    view()
        .size(size)
        .flex_none()
        .items_center()
        .justify_center()
        .rounded(px(100.))
        .bg(tokens::player::floating_btn_bg())
        .hover(|s| s.bg(tokens::player::floating_btn_hover()))
        .active(|s| s.bg(rgb(tokens::player::PRESSED)))
        .border_1()
        .border_color(move || {
            if shows_focus(ctx.get(), focused()) {
                tokens::FOCUS_RING.rgba()
            } else {
                tokens::player::floating_btn_border()
            }
        })
        .role(AccessibilityRole::Button)
        .label(name)
        .tooltip(icon_hint(name))
        .on_press(on_press)
        .child(dynamic(move || {
            icon(
                glyph,
                ControlScale::for_distance(ctx.get().distance).icon,
                || rgb(tokens::player::INK),
            )
        }))
}

pub fn floating_back_button(
    ctx: Memo<UiContext>,
    focused: impl Fn() -> bool + Copy + 'static,
    on_press: impl Fn() + 'static,
) -> View {
    floating_pill_button(ctx, BACK, "返回", focused, on_press).test_id("player-floating-back")
}

pub fn hud_icon_button(
    ctx: Memo<UiContext>,
    glyph: &'static str,
    name: &'static str,
    focused: impl Fn() -> bool + Copy + 'static,
    active: impl Fn() -> bool + Copy + 'static,
    on_press: impl Fn() + 'static,
) -> View {
    hud_action(
        ctx,
        move || HudAction::new(glyph, name),
        focused,
        active,
        on_press,
    )
}

pub struct HudAction {
    glyph: &'static str,
    name: SharedString,
}

impl HudAction {
    pub fn new(glyph: &'static str, name: impl Into<SharedString>) -> Self {
        Self {
            glyph,
            name: name.into(),
        }
    }

    pub fn playback(playing: bool) -> Self {
        if playing {
            Self::new(tokens::icons::PAUSE, "暂停")
        } else {
            Self::new(tokens::icons::PLAY, "播放")
        }
    }

    pub fn audio(muted: bool) -> Self {
        if muted {
            Self::new(tokens::icons::MUTE, "取消静音")
        } else {
            Self::new(tokens::icons::SOUND, "静音")
        }
    }
}

pub fn hud_action(
    ctx: Memo<UiContext>,
    action: impl Fn() -> HudAction + Copy + 'static,
    focused: impl Fn() -> bool + Copy + 'static,
    active: impl Fn() -> bool + Copy + 'static,
    on_press: impl Fn() + 'static,
) -> View {
    hud_target(ctx, focused, active, on_press)
        .label(move || action().name)
        .tooltip(icon_hint(move || action().name))
        .child(dynamic(move || {
            let size = ControlScale::for_distance(ctx.get().distance).icon;
            view()
                .size(px(size + 10.))
                .items_center()
                .justify_center()
                .rounded(px(tokens::radius::SM))
                .bg(move || {
                    if active() {
                        tokens::PLAYER_ACCENT.rgba().opacity(0.16)
                    } else {
                        tokens::transparent()
                    }
                })
                .child(icon(action().glyph, size, move || {
                    (if active() {
                        tokens::PLAYER_ACCENT
                    } else {
                        tokens::Tone::Fixed(tokens::player::INK)
                    })
                    .rgba()
                }))
        }))
}

pub fn hud_switch(
    ctx: Memo<UiContext>,
    action: impl Fn() -> HudAction + Copy + 'static,
    focused: impl Fn() -> bool + Copy + 'static,
    checked: impl Fn() -> bool + Copy + 'static,
    on_press: impl Fn() + 'static,
) -> View {
    hud_action(ctx, action, focused, checked, on_press)
        .role(AccessibilityRole::Switch)
        .accessibility_state(move || {
            super::controls::switch_state(checked(), shows_focus(ctx.get(), focused()), true)
        })
}

pub fn hud_chip(
    ctx: Memo<UiContext>,
    caption: impl IntoReactive<SharedString>,
    focused: impl Fn() -> bool + Copy + 'static,
    active: impl Fn() -> bool + Copy + 'static,
    on_press: impl Fn() + 'static,
) -> View {
    let caption = caption.into_reactive();
    let label_a11y = caption.clone();
    hud_target(ctx, focused, active, on_press)
        .px(move || px(if ctx.get().is_tv() { 8. } else { 3. }))
        .label(move || label_a11y.get())
        .child(
            text(caption)
                .text_size(move || px(TypeScale::for_distance(ctx.get().distance).label))
                .text_color(move || {
                    (if active() {
                        tokens::PLAYER_ACCENT
                    } else {
                        tokens::Tone::Fixed(tokens::player::INK)
                    })
                    .rgba()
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
                .bg(tokens::PLAYER_ACCENT)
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
            .rounded(px(tokens::radius::SM))
            .bg(move || tokens::PLAYER_ACCENT.rgba().opacity(0.13))
            .border(move || {
                px(if ctx.get().shows_focus_ring() {
                    focus_border_width(ctx.get())
                } else {
                    0.
                })
            })
            .border_color(tokens::FOCUS_RING)
            .items_center()
            .justify_center()
            .hover(|s| s.bg(tokens::RAISED))
            .active(|s| s.opacity(0.75))
            .on_press(move || callback())
            .child(
                text(caption)
                    .text_size(move || px(TypeScale::for_distance(ctx.get().distance).label))
                    .text_color(tokens::PLAYER_ACCENT)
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
    tools_menu(
        ctx,
        title,
        None,
        quick_actions,
        entries,
        focused,
        on_dismiss,
        on_quick_action,
        on_select,
    )
}
#[allow(clippy::too_many_arguments)]
pub(crate) fn tools_menu(
    ctx: Memo<UiContext>,
    title: impl Into<SharedString>,
    anchor: Option<ElementRef>,
    quick_actions: Signal<Vec<QuickActionTile>>,
    entries: Signal<Vec<ToolEntry>>,
    focused: Signal<usize>,
    on_dismiss: impl Fn() + Copy + 'static,
    on_quick_action: impl Fn(usize) + Copy + 'static,
    on_select: impl Fn(usize) + Copy + 'static,
) -> View {
    let title = title.into();
    let compact = !ctx.get_untracked().is_tv();
    let show_quick = move || {
        ctx.get().is_touch()
            && SheetPresentation::from_context(ctx.get()) == SheetPresentation::BottomSheet
            && !quick_actions.with(Vec::is_empty)
    };
    let quick_row = when(show_quick, move || {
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
                            tokens::RAISED.rgba()
                        })
                        .opacity(if enabled { 1. } else { 0.45 })
                        .hover(|s| s.bg(tokens::HOVER))
                        .active(|s| s.opacity(0.75))
                        .role(AccessibilityRole::Button)
                        .label(label_text.clone())
                        .accessibility_state(move || selection(active))
                        .when(enabled, move |v| v.on_press(move || on_quick_action(index)))
                        .child(dynamic(move || {
                            let icon_size =
                                ControlScale::for_distance(ctx.get().distance).icon * 0.9;
                            icon(tile.icon, icon_size, move || {
                                (if active { tokens::ACCENT } else { tokens::INK }).rgba()
                            })
                        }))
                        .children(value_text.map(|value| {
                            text(value)
                                .text_size(move || {
                                    px(TypeScale::for_distance(ctx.get().distance).badge)
                                })
                                .text_color(if active { tokens::ACCENT } else { tokens::INK })
                                .font_weight(FontWeight::SEMIBOLD)
                                .number_of_lines(1)
                        }))
                        .child(
                            text(label_text)
                                .text_size(move || {
                                    px(TypeScale::for_distance(ctx.get().distance).badge)
                                })
                                .text_color(if active {
                                    tokens::ACCENT
                                } else {
                                    tokens::MUTED
                                })
                                .number_of_lines(1),
                        )
                }))
        })
    });

    let grouped_entries =
        dynamic(move || {
            let presentation = SheetPresentation::from_context(ctx.get());
            let quick = if show_quick() {
                quick_actions.get()
            } else {
                Vec::new()
            };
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
                .gap(px(if compact {
                    0.
                } else if anchor.is_some() {
                    4.
                } else {
                    tokens::space::MD
                }))
                .children(groups.into_iter().enumerate().map(move |(i, group)| {
                    let len = group.len();
                    view()
                        .w_full()
                        .flex_col()
                        .when(compact && i > 0, |v| {
                            v.border_t(move || px(1. / pixel_ratio().max(1.)))
                                .border_color(tokens::hairline)
                        })
                        .when(!compact && anchor.is_none(), |v| {
                            v.rounded(px(tokens::radius::XL))
                                .bg(move || tokens::SURFACE.rgba().opacity(0.85))
                                .border_1()
                                .border_color(tokens::hairline)
                        })
                        .overflow_hidden()
                        .children(group.into_iter().enumerate().map(
                            move |(pos, (index, entry))| {
                                let has_next = pos + 1 < len;
                                let row = match entry.kind {
                                    ToolEntryKind::Action => styled_row(
                                        ctx,
                                        entry.icon,
                                        entry.label,
                                        SharedString::default(),
                                        move || focused.get() == index,
                                        || false,
                                        false,
                                        move || entry.enabled,
                                        move || on_select(index),
                                        compact,
                                        false,
                                    )
                                    .test_id(entry.id),
                                    ToolEntryKind::Toggle { active } => switch_row(
                                        ctx,
                                        entry.icon,
                                        entry.label,
                                        None,
                                        move || focused.get() == index,
                                        move || active,
                                        move || entry.enabled,
                                        move || on_select(index),
                                    )
                                    .test_id(entry.id),
                                    ToolEntryKind::Submenu { summary } => styled_row(
                                        ctx,
                                        entry.icon,
                                        entry.label,
                                        summary.map(SharedString::from).unwrap_or_default(),
                                        move || focused.get() == index,
                                        || false,
                                        true,
                                        move || entry.enabled,
                                        move || on_select(index),
                                        compact,
                                        false,
                                    )
                                    .test_id(entry.id),
                                    ToolEntryKind::Divider => view(),
                                };
                                let target = reveal_focused(ctx, move || focused.get() == index);
                                view()
                                    .w_full()
                                    .flex_col()
                                    .child(
                                        row.when(compact, |v| {
                                            v.h(px(36.)).min_h(|| px(36.)).px(px(6.)).gap(px(6.))
                                        })
                                        .element_ref(&target),
                                    )
                                    .children((has_next && !compact).then(|| inset_divider(48.)))
                            },
                        ))
                }))
        });

    let body = scroll().flex_1().scrollbar(false).child(
        view()
            .flex_col()
            .p(px(if compact {
                if anchor.is_some() { 0. } else { 8. }
            } else if anchor.is_some() {
                4.
            } else {
                tokens::space::MD
            }))
            .child(quick_row)
            .child(grouped_entries),
    );
    if let Some(anchor) = anchor {
        super::sheet::Popover {
            id: "player-more-tools",
            anchor,
            title,
            back: false,
            width: if ctx.get_untracked().is_tv() {
                330.
            } else {
                276.
            },
            rows: entries.with_untracked(Vec::len) + 1,
        }
        .view_with_row_height(ctx, compact.then_some(36.), body, |_| {}, on_dismiss)
    } else {
        adaptive_sheet(
            ctx,
            if compact {
                SheetConfig::new("player-more-tools", title)
                    .translucent()
                    .without_header()
            } else {
                SheetConfig::new("player-more-tools", title).translucent()
            },
            on_dismiss,
            body,
        )
    }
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
