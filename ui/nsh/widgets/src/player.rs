#[path = "player_panels.rs"]
mod panels;
#[path = "player_timeline.rs"]
pub mod timeline;
use crate::{
    controls::{icon_hint, inset_divider, selection, switch_row},
    focus::{focus_border_width, focus_ring_only, reveal_focused, shows_focus},
    icons::{self, BACK},
    sheet::{SheetPresentation, styled_row},
    tokens::{self, ControlContext, ControlLayout as DeviceLayout},
};
use nsh_core::prelude::*;
pub use panels::*;
use std::rc::Rc;
pub const INK: u32 = 0xf7f7f8;
pub const TRACK: u32 = 0x484f59;
const BUFFERED: u32 = 0x677180;
const HOVER: u32 = 0x424852;
const HUD_HOVER_ALPHA: f32 = 0.10;
const HUD_ACTIVE_ALPHA: f32 = 0.18;
const HUD_FOCUS_ALPHA: f32 = 0.16;
const HUD_TOGGLED_ALPHA: f32 = 0.14;
const TOP_SCRIM_ALPHA: f32 = 0.52;
const TOP_SCRIM_MID_ALPHA: f32 = 0.22;
const BOTTOM_SCRIM_ALPHA: f32 = 0.62;
const BOTTOM_SCRIM_MID_ALPHA: f32 = 0.24;
const SCRIM_MID_STOP: f32 = 0.52;
pub fn floating_btn_bg() -> Rgba {
    rgb(0x0f1216).opacity(0.76)
}
pub fn hud_notice(message: String, ctx: Memo<impl ControlContext>) -> Text {
    text(message)
        .max_w(relative(0.9))
        .text_size(move || px(ctx.get().controls().typography.body))
        .text_color(rgb(INK))
        .number_of_lines(2)
        .map(tokens::overlay_text)
}

pub fn top_scrim(height: f32) -> View {
    view()
        .absolute()
        .top_0()
        .left_0()
        .right_0()
        .h(px(height))
        .bg_linear_to_b()
        .gradient_from(rgb(tokens::player::SCRIM).opacity(TOP_SCRIM_ALPHA))
        .gradient_via(rgb(tokens::player::SCRIM).opacity(TOP_SCRIM_MID_ALPHA))
        .gradient_via_position(Percentage(SCRIM_MID_STOP))
        .gradient_to(rgb(tokens::player::SCRIM).opacity(0.))
        .pointer_events(PointerEvents::None)
}

pub fn bottom_scrim(height: f32) -> View {
    view()
        .absolute()
        .bottom_0()
        .left_0()
        .right_0()
        .h(px(height))
        .bg_linear_to_t()
        .gradient_from(rgb(tokens::player::SCRIM).opacity(BOTTOM_SCRIM_ALPHA))
        .gradient_via(rgb(tokens::player::SCRIM).opacity(BOTTOM_SCRIM_MID_ALPHA))
        .gradient_via_position(Percentage(SCRIM_MID_STOP))
        .gradient_to(rgb(tokens::player::SCRIM).opacity(0.))
        .pointer_events(PointerEvents::None)
}

fn hud_target(
    ctx: Memo<impl ControlContext>,
    focused: impl Fn() -> bool + Copy + 'static,
    active: impl Fn() -> bool + Copy + 'static,
    on_press: impl Fn() + 'static,
) -> View {
    let size = move || px(tokens::MIN_TOUCH_TARGET.max(ctx.get().controls().scale.button));
    view()
        .group()
        .min_w(size)
        .h(size)
        .flex_none()
        .items_center()
        .justify_center()
        .role(AccessibilityRole::Button)
        .accessibility_state(move || selection(shows_focus(ctx.get(), focused()) || active()))
        .on_press(on_press)
}

fn hud_surface(
    ctx: Memo<impl ControlContext>,
    inner: View,
    focused: impl Fn() -> bool + Copy + 'static,
    active: impl Fn() -> bool + Copy + 'static,
) -> View {
    focus_ring_only(inner, ctx, focused, tokens::radius::SM)
        .bg(move || {
            if shows_focus(ctx.get(), focused()) {
                rgb(0xffffff).opacity(HUD_FOCUS_ALPHA)
            } else if active() {
                tokens::PLAYER_ACCENT.rgba().opacity(HUD_TOGGLED_ALPHA)
            } else {
                tokens::transparent()
            }
        })
        .group_hover(|s| s.bg(rgb(0xffffff).opacity(HUD_HOVER_ALPHA)))
        .group_active(|s| s.bg(rgb(0xffffff).opacity(HUD_ACTIVE_ALPHA)))
}

pub fn floating_icon_button(
    ctx: Memo<impl ControlContext>,
    glyph: &'static str,
    name: &'static str,
    focused: impl Fn() -> bool + Copy + 'static,
    active: impl Fn() -> bool + Copy + 'static,
    on_press: impl Fn() + 'static,
) -> View {
    let size = move || px(tokens::MIN_TOUCH_TARGET.max(ctx.get().controls().scale.button));
    let motion = icons::IconMotion::new();
    motion
        .attach_icon(view(), glyph, move || {
            ctx.get().controls().layout != DeviceLayout::Tv
        })
        .size(size)
        .flex_none()
        .items_center()
        .justify_center()
        .rounded_full()
        .bg(move || {
            if ctx.get().controls().layout == DeviceLayout::Tv {
                floating_btn_bg()
            } else {
                rgb(tokens::player::SCRIM).opacity(tokens::player::COVER_ICON_BG_ALPHA)
            }
        })
        .hover(|s| s.bg(rgb(tokens::player::SCRIM).opacity(0.52)))
        .active(|s| s.bg(rgb(tokens::player::SCRIM).opacity(0.64)))
        .border(move || {
            px(if shows_focus(ctx.get(), focused()) {
                focus_border_width(ctx.get())
            } else if active() || ctx.get().controls().layout == DeviceLayout::Tv {
                1.
            } else {
                0.
            })
        })
        .border_color(move || {
            if shows_focus(ctx.get(), focused()) {
                tokens::FOCUS_RING.rgba()
            } else if active() {
                tokens::PLAYER_ACCENT.rgba().opacity(0.45)
            } else {
                rgb(0xffffff).opacity(0.14)
            }
        })
        .role(AccessibilityRole::Button)
        .accessibility_state(move || selection(shows_focus(ctx.get(), focused()) || active()))
        .label(name)
        .tooltip(icon_hint(name))
        .on_press(on_press)
        .child(dynamic(move || {
            motion.icon(glyph, ctx.get().controls().scale.icon, false, move || {
                if active() {
                    tokens::PLAYER_ACCENT.rgba()
                } else {
                    rgb(INK)
                }
            })
        }))
}

pub fn floating_pill_button(
    ctx: Memo<impl ControlContext>,
    glyph: &'static str,
    name: &'static str,
    focused: impl Fn() -> bool + Copy + 'static,
    on_press: impl Fn() + 'static,
) -> View {
    floating_icon_button(ctx, glyph, name, focused, || false, on_press)
}

pub fn floating_back_button(
    ctx: Memo<impl ControlContext>,
    focused: impl Fn() -> bool + Copy + 'static,
    on_press: impl Fn() + 'static,
) -> View {
    floating_pill_button(ctx, BACK, "返回", focused, on_press).test_id("player-floating-back")
}

pub fn hud_icon_button(
    ctx: Memo<impl ControlContext>,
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
    motion: icons::ToggleMotion,
}

impl HudAction {
    pub fn new(glyph: &'static str, name: impl Into<SharedString>) -> Self {
        Self {
            glyph,
            name: name.into(),
            motion: icons::ToggleMotion::None,
        }
    }

    pub fn with_motion(mut self, motion: icons::ToggleMotion) -> Self {
        self.motion = motion;
        self
    }

    pub fn playback(playing: bool) -> Self {
        if playing {
            Self::new(icons::PAUSE, "暂停").with_motion(icons::ToggleMotion::Pulse)
        } else {
            Self::new(icons::PLAY_SOLID, "播放").with_motion(icons::ToggleMotion::Pulse)
        }
    }

    pub fn audio(muted: bool) -> Self {
        if muted {
            Self::new(icons::MUTE, "取消静音").with_motion(icons::ToggleMotion::RejectShake)
        } else {
            Self::new(icons::SOUND, "静音").with_motion(icons::ToggleMotion::Pulse)
        }
    }

    pub fn danmaku(enabled: bool) -> Self {
        if enabled {
            Self::new(icons::DANMAKU_ON, "弹幕").with_motion(icons::ToggleMotion::Pulse)
        } else {
            Self::new(icons::DANMAKU_OFF, "弹幕").with_motion(icons::ToggleMotion::RejectShake)
        }
    }
}

pub fn hud_reaction(
    ctx: Memo<impl ControlContext>,
    triple: crate::detail::TripleMotion,
    button: crate::detail::Action,
    active: impl Fn() -> bool + Copy + 'static,
    on_press: impl Fn() + 'static,
) -> View {
    let name = button.info().1;
    hud_target(ctx, || false, active, on_press)
        .label(name)
        .tooltip(icon_hint(name))
        .child(dynamic(move || {
            triple.icon(
                button,
                ctx.get().controls().scale.icon,
                active,
                || rgb(INK),
                || tokens::PLAYER_ACCENT.rgba(),
            )
        }))
}

pub fn hud_action(
    ctx: Memo<impl ControlContext>,
    action: impl Fn() -> HudAction + Copy + 'static,
    focused: impl Fn() -> bool + Copy + 'static,
    active: impl Fn() -> bool + Copy + 'static,
    on_press: impl Fn() + 'static,
) -> View {
    let motion = icons::IconMotion::new();
    motion
        .attach(hud_target(ctx, focused, active, on_press), move || {
            ctx.get().controls().layout != DeviceLayout::Tv
                && action().motion == icons::ToggleMotion::None
                && icons::glyph::lookup(action().glyph).is_some()
        })
        .label(move || action().name)
        .tooltip(icon_hint(move || action().name))
        .child(
            hud_surface(
                ctx,
                view()
                    .size(move || {
                        let style = ctx.get().controls();
                        px(style.scale.icon
                            + if style.layout == DeviceLayout::Tv {
                                14.
                            } else {
                                8.
                            })
                    })
                    .items_center()
                    .justify_center()
                    .pointer_events(PointerEvents::None),
                focused,
                active,
            )
            .child(dynamic(move || {
                let size = ctx.get().controls().scale.icon;
                icons::toggle(
                    motion,
                    move || action().glyph,
                    move || action().motion,
                    size,
                    move || {
                        (if active() {
                            tokens::PLAYER_ACCENT
                        } else {
                            tokens::Tone::Fixed(INK)
                        })
                        .rgba()
                    },
                )
            })),
        )
}

pub fn hud_switch(
    ctx: Memo<impl ControlContext>,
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
    ctx: Memo<impl ControlContext>,
    caption: impl IntoReactive<SharedString>,
    focused: impl Fn() -> bool + Copy + 'static,
    active: impl Fn() -> bool + Copy + 'static,
    on_press: impl Fn() + 'static,
) -> View {
    let caption = caption.into_reactive();
    let label_a11y = caption.clone();
    hud_target(ctx, focused, active, on_press)
        .px(move || {
            px(if ctx.get().controls().layout == DeviceLayout::Tv {
                4.
            } else {
                2.
            })
        })
        .label(move || label_a11y.get())
        .child(
            hud_surface(
                ctx,
                view()
                    .max_w_full()
                    .h(move || {
                        px(if ctx.get().controls().layout == DeviceLayout::Tv {
                            38.
                        } else {
                            28.
                        })
                    })
                    .px(move || {
                        px(if ctx.get().controls().layout == DeviceLayout::Tv {
                            10.
                        } else {
                            6.
                        })
                    })
                    .items_center()
                    .justify_center()
                    .pointer_events(PointerEvents::None),
                focused,
                active,
            )
            .child(
                text(caption)
                    .text_size(move || px(ctx.get().controls().typography.label))
                    .text_color(move || {
                        (if active() {
                            tokens::PLAYER_ACCENT
                        } else {
                            tokens::Tone::Fixed(INK)
                        })
                        .rgba()
                    })
                    .font_weight(FontWeight::MEDIUM)
                    .number_of_lines(1),
            ),
        )
}

pub fn status_overlay(
    ctx: Memo<impl ControlContext>,
    message: impl IntoReactive<SharedString>,
    action_label: Option<&'static str>,
    on_action: Option<Rc<dyn Fn()>>,
) -> View {
    let action_btn = action_label.zip(on_action).map(|(caption, callback)| {
        view()
            .role(AccessibilityRole::Button)
            .label(caption)
            .test_id("player-status-action")
            .h(move || px(tokens::MIN_TOUCH_TARGET.max(ctx.get().controls().scale.pill_height)))
            .flex_none()
            .px(px(tokens::space::XL))
            .rounded(px(tokens::radius::SM))
            .bg(move || tokens::PLAYER_ACCENT.rgba().opacity(0.13))
            .border(move || {
                px(if ctx.get().controls().focus_visible {
                    focus_border_width(ctx.get())
                } else {
                    0.
                })
            })
            .border_color(tokens::FOCUS_RING)
            .items_center()
            .justify_center()
            .hover(|s| s.bg(rgb(HOVER)))
            .active(|s| s.opacity(0.75))
            .on_press(move || callback())
            .child(
                text(caption)
                    .text_size(move || px(ctx.get().controls().typography.label))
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
                .text_size(move || px(ctx.get().controls().typography.body))
                .text_color(rgb(INK))
                .number_of_lines(3),
        )
        .children(action_btn)
}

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

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ToolEntryKind {
    Action,
    Toggle { active: bool },
    Submenu { summary: Option<String> },
    Divider,
}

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
            ((from.saturating_add(1))..entries.len()).find(|&i| entries[i].is_focusable())
        } else {
            (0..from.min(entries.len()))
                .rev()
                .find(|&i| entries[i].is_focusable())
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

#[allow(clippy::too_many_arguments)]
pub fn tools_body(
    ctx: Memo<impl ControlContext>,
    presentation: impl Fn() -> SheetPresentation + Copy + 'static,
    touch: impl Fn() -> bool + Copy + 'static,
    anchored: bool,
    quick_actions: Signal<Vec<QuickActionTile>>,
    entries: Signal<Vec<ToolEntry>>,
    focused: Signal<usize>,
    on_quick_action: impl Fn(usize) + Copy + 'static,
    on_select: impl Fn(usize) + Copy + 'static,
) -> impl IntoElement {
    let compact = ctx.get_untracked().controls().layout != DeviceLayout::Tv;
    let row_height = move || {
        px(if anchored {
            tokens::MIN_TOUCH_TARGET
        } else {
            ctx.get().controls().sheet_row_height
        })
    };
    let show_quick = move || {
        touch()
            && presentation() == SheetPresentation::BottomSheet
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
                    let motion = icons::IconMotion::new();
                    motion
                        .attach_icon(view(), tile.icon, move || {
                            enabled && ctx.get().controls().layout != DeviceLayout::Tv
                        })
                        .test_id(tile.id)
                        .flex_1()
                        .min_w_0()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .gap(px(tokens::space::XS))
                        .py(px(tokens::space::MD))
                        .px(px(tokens::space::XS))
                        .rounded(px(tokens::radius::LG))
                        .bg(tokens::RAISED)
                        .opacity(if enabled { 1. } else { 0.45 })
                        .disabled(!enabled)
                        .role(AccessibilityRole::Button)
                        .label(label_text.clone())
                        .accessibility_state(move || AccessibilityState {
                            disabled: !enabled,
                            ..selection(active)
                        })
                        .when(enabled, move |v| {
                            v.hover(|s| s.bg(tokens::HOVER))
                                .active(|s| s.opacity(0.75))
                                .on_press(move || on_quick_action(index))
                        })
                        .child(dynamic(move || {
                            let icon_size = ctx.get().controls().scale.icon * 0.9;
                            motion.icon(tile.icon, icon_size, false, move || {
                                (if active { tokens::ACCENT } else { tokens::INK }).rgba()
                            })
                        }))
                        .children(value_text.map(|value| {
                            text(value)
                                .max_w_full()
                                .text_size(move || px(ctx.get().controls().typography.badge))
                                .text_color(if active { tokens::ACCENT } else { tokens::INK })
                                .font_weight(FontWeight::SEMIBOLD)
                                .number_of_lines(1)
                        }))
                        .child(
                            text(label_text)
                                .max_w_full()
                                .text_size(move || px(ctx.get().controls().typography.badge))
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
            let presentation = presentation();
            let quick = if show_quick() {
                quick_actions.get()
            } else {
                Vec::new()
            };
            let list = entries.get();
            let visible = visible_entries_for_presentation(presentation, &quick, &list);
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
                } else if anchored {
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
                        .when(!compact && !anchored, |v| {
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
                                            v.h(row_height)
                                                .min_h(row_height)
                                                .px(px(tokens::space::SM))
                                                .gap(px(tokens::space::SM))
                                        })
                                        .element_ref(&target),
                                    )
                                    .children((has_next && !compact).then(|| inset_divider(48.)))
                            },
                        ))
                }))
        });

    scroll().flex_1().scrollbar(false).child(
        view()
            .flex_col()
            .p(px(if compact {
                if anchored { 0. } else { 8. }
            } else if anchored {
                4.
            } else {
                tokens::space::MD
            }))
            .child(quick_row)
            .child(grouped_entries),
    )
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
