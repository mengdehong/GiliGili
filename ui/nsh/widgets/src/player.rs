#[path = "player_panels.rs"]
mod panels;
#[path = "player_timeline.rs"]
pub mod timeline;
use crate::{
    controls::{icon_hint, inset_divider, selection, switch_row},
    focus::{focus_border_width, focus_ring_only, reveal_focused, shows_focus},
    icons::{self, BACK, icon},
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
const PRESSED: u32 = 0x515963;
const HUD_BAR_ALPHA: f32 = 0.83;
const HUD_SCRIM_MID_ALPHA: f32 = 0.43;
pub fn floating_btn_bg() -> Rgba {
    rgb(0x0f1216).opacity(0.76)
}
pub fn top_scrim(height: f32) -> View {
    view()
        .absolute()
        .top_0()
        .left_0()
        .right_0()
        .h(px(height))
        .bg_linear_to_b()
        .gradient_from(rgb(tokens::player::SCRIM).opacity(HUD_BAR_ALPHA))
        .gradient_via(rgb(tokens::player::SCRIM).opacity(HUD_SCRIM_MID_ALPHA))
        .gradient_via_position(Percentage(0.48))
        .gradient_to(tokens::transparent())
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
        .gradient_from(rgb(tokens::player::SCRIM).opacity(HUD_BAR_ALPHA))
        .gradient_via(rgb(tokens::player::SCRIM).opacity(HUD_SCRIM_MID_ALPHA))
        .gradient_via_position(Percentage(0.48))
        .gradient_to(tokens::transparent())
        .pointer_events(PointerEvents::None)
}

fn hud_target(
    ctx: Memo<impl ControlContext>,
    focused: impl Fn() -> bool + Copy + 'static,
    active: impl Fn() -> bool + Copy + 'static,
    on_press: impl Fn() + 'static,
) -> View {
    let size = move || px(ctx.get().controls().scale.button.max(44.));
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
            rgb(HOVER)
        } else {
            tokens::transparent()
        }
    })
    .hover(|s| s.bg(rgb(HOVER)))
    .active(|s| s.bg(rgb(PRESSED)))
    .role(AccessibilityRole::Button)
    .accessibility_state(move || selection(shows_focus(ctx.get(), focused()) || active()))
    .on_press(on_press)
}

pub fn floating_pill_button(
    ctx: Memo<impl ControlContext>,
    glyph: &'static str,
    name: &'static str,
    focused: impl Fn() -> bool + Copy + 'static,
    on_press: impl Fn() + 'static,
) -> View {
    let size = move || px(ctx.get().controls().scale.button.max(44.));
    view()
        .size(size)
        .flex_none()
        .items_center()
        .justify_center()
        .rounded(px(100.))
        .bg(floating_btn_bg())
        .hover(|s| s.bg(rgb(0x292e34).opacity(0.86)))
        .active(|s| s.bg(rgb(PRESSED)))
        .border_1()
        .border_color(move || {
            if shows_focus(ctx.get(), focused()) {
                tokens::FOCUS_RING.rgba()
            } else {
                rgb(0xffffff).opacity(0.14)
            }
        })
        .role(AccessibilityRole::Button)
        .label(name)
        .tooltip(icon_hint(name))
        .on_press(on_press)
        .child(dynamic(move || {
            icon(glyph, ctx.get().controls().scale.icon, || rgb(INK))
        }))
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
            Self::new(icons::PAUSE, "暂停")
        } else {
            Self::new(icons::PLAY, "播放")
        }
    }

    pub fn audio(muted: bool) -> Self {
        if muted {
            Self::new(icons::MUTE, "取消静音")
        } else {
            Self::new(icons::SOUND, "静音")
        }
    }
}

pub fn hud_action(
    ctx: Memo<impl ControlContext>,
    action: impl Fn() -> HudAction + Copy + 'static,
    focused: impl Fn() -> bool + Copy + 'static,
    active: impl Fn() -> bool + Copy + 'static,
    on_press: impl Fn() + 'static,
) -> View {
    hud_target(ctx, focused, active, on_press)
        .label(move || action().name)
        .tooltip(icon_hint(move || action().name))
        .child(dynamic(move || {
            let size = ctx.get().controls().scale.icon;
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
                        tokens::Tone::Fixed(INK)
                    })
                    .rgba()
                }))
        }))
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
                8.
            } else {
                3.
            })
        })
        .label(move || label_a11y.get())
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
        )
}

pub fn progress_bar(
    progress: impl Fn() -> f32 + Copy + 'static,
    buffered: impl Fn() -> f32 + Copy + 'static,
    height: f32,
) -> View {
    timeline::Rail::playback(height)
        .view(progress, buffered)
        .overflow_hidden()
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
            .h(move || px(ctx.get().controls().scale.pill_height))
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
            .hover(|s| s.bg(tokens::RAISED))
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
                            let icon_size = ctx.get().controls().scale.icon * 0.9;
                            icon(tile.icon, icon_size, move || {
                                (if active { tokens::ACCENT } else { tokens::INK }).rgba()
                            })
                        }))
                        .children(value_text.map(|value| {
                            text(value)
                                .text_size(move || px(ctx.get().controls().typography.badge))
                                .text_color(if active { tokens::ACCENT } else { tokens::INK })
                                .font_weight(FontWeight::SEMIBOLD)
                                .number_of_lines(1)
                        }))
                        .child(
                            text(label_text)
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
                                            v.h(px(36.)).min_h(|| px(36.)).px(px(6.)).gap(px(6.))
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
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ControlLayout {
    Wide,
    Medium,
    Compact,
    CompactMedia,
}

impl ControlLayout {
    pub fn compact(self) -> bool {
        matches!(self, Self::Compact | Self::CompactMedia)
    }

    pub fn for_strip(width: f32, docked: bool, next: bool, picker: bool) -> Self {
        let available = width - if next { 28. + 4. } else { 0. } - if picker { 46. } else { 0. };
        let layout = if docked {
            Self::dock(available)
        } else {
            Self::at_width(available)
        };
        if layout == Self::Compact && available >= 340. {
            Self::CompactMedia
        } else {
            layout
        }
    }

    pub fn at_width(width: f32) -> Self {
        if width >= 780. {
            Self::Wide
        } else if width >= 520. {
            Self::Medium
        } else {
            Self::Compact
        }
    }

    pub fn dock(width: f32) -> Self {
        if width >= 740. {
            Self::Wide
        } else if width >= 600. {
            Self::Medium
        } else {
            Self::Compact
        }
    }
}

pub const RETURN: &str = include_str!("../../../../assets/icons/iconoir/open-new-window.svg");
pub const THEATER: &str = include_str!("../../../../assets/icons/iconoir/media-video.svg");
pub const UNDO: &str = include_str!("../../../../assets/icons/iconoir/undo-action.svg");
pub const REDO: &str = include_str!("../../../../assets/icons/iconoir/redo-action.svg");

#[derive(Clone, PartialEq)]
pub enum Face {
    Glyph(&'static str),
    Skip(&'static str, u32),
    Caption(String),
    Slot,
}

#[derive(Clone, PartialEq)]
pub struct Control {
    pub face: Face,
    pub width: f32,
    pub height: f32,
    pub dimmed: bool,
}

impl Control {
    pub fn new(face: Face, size: f32) -> Self {
        Self {
            face,
            width: size,
            height: size,
            dimmed: false,
        }
    }

    pub fn view(&self, scale: f32, action: impl IntoElement) -> View {
        let color = rgb(INK).opacity(if self.dimmed { 0.52 } else { 1. });
        let button = view()
            .flex_none()
            .w(px(self.width * scale))
            .h(px(self.height * scale))
            .flex_row()
            .gap(px(2. * scale))
            .items_center()
            .justify_center()
            .child(action);
        match &self.face {
            Face::Slot => button,
            Face::Glyph(src) => button.child(icon(src, 16. * scale, move || color)),
            Face::Skip(src, n) => button.child(icon(src, 14. * scale, move || color)).child(
                text(n.to_string())
                    .text_size(px(11. * scale))
                    .text_color(color)
                    .number_of_lines(1),
            ),
            Face::Caption(label) => button.child(
                text(label.clone())
                    .text_size(px(13. * scale))
                    .text_color(color)
                    .number_of_lines(1),
            ),
        }
    }
}

pub fn control_group<E: IntoElement>(
    controls: &[Control],
    gap: f32,
    scale: f32,
    target: impl Fn(usize) -> E,
) -> View {
    view()
        .flex_row()
        .items_center()
        .gap(px(gap * scale))
        .children(
            controls
                .iter()
                .enumerate()
                .map(|(i, c)| c.view(scale, target(i))),
        )
}

pub fn fullscreen_header(
    title: impl IntoReactive<SharedString>,
    owner: Option<String>,
    scale: f32,
    back: impl IntoElement,
    clock: impl IntoElement,
    actions: Option<impl IntoElement>,
) -> View {
    view()
        .w_full()
        .flex_row()
        .items_center()
        .h(px(44. * scale))
        .gap(px(8. * scale))
        .child(back)
        .child(
            text(title)
                .number_of_lines(1)
                .min_w_0()
                .text_size(px(15. * scale))
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgb(INK)),
        )
        .children(owner.map(|s| {
            text(format!("· {s}"))
                .number_of_lines(1)
                .min_w_0()
                .max_w(px(200. * scale))
                .text_size(px(13. * scale))
                .text_color(rgb(INK).opacity(0.68))
        }))
        .child(view().flex_1().min_w_0())
        .child(clock)
        .children(actions)
}

#[derive(PartialEq)]
pub enum MenuRow {
    Entry(ToolEntry, Option<String>),
    Native,
}

pub fn tools_list<E: IntoElement>(
    rows: &[MenuRow],
    scale: f32,
    target: impl Fn(usize) -> E,
) -> View {
    let mut index = 0;
    view()
        .w_full()
        .gap(px(3.5 * scale))
        .children(rows.iter().map(|row| {
            if matches!(
                row,
                MenuRow::Entry(
                    ToolEntry {
                        kind: ToolEntryKind::Divider,
                        ..
                    },
                    _
                )
            ) {
                return view()
                    .w_full()
                    .my(px(3.5 * scale))
                    .h(px(1.))
                    .bg(tokens::BORDER);
            }
            let line = view()
                .flex_row()
                .h(px(24. * scale))
                .w_full()
                .items_center()
                .px(px(7. * scale))
                .gap(px(6. * scale))
                .child(target(index));
            index += 1;
            let MenuRow::Entry(entry, key) = row else {
                return line;
            };
            let detail = |s: &String| {
                text(s.clone())
                    .text_size(px(11. * scale))
                    .text_color(tokens::MUTED)
                    .min_w_0()
                    .number_of_lines(1)
            };
            let line = line
                .opacity(if entry.enabled { 1. } else { 0.45 })
                .children(
                    entry
                        .icon
                        .map(|src| icon(src, 16. * scale, || tokens::INK.rgba())),
                )
                .child(
                    text(entry.label.clone())
                        .text_size(px(13. * scale))
                        .number_of_lines(1)
                        .text_color(tokens::INK)
                        .flex_none(),
                )
                .child(view().flex_1().min_w_0())
                .children(key.as_ref().map(detail));
            match &entry.kind {
                ToolEntryKind::Toggle { active: true } => {
                    line.child(icon(icons::DONE, 14. * scale, || tokens::INK.rgba()))
                }
                ToolEntryKind::Submenu { summary } => line
                    .children(summary.as_ref().map(detail))
                    .child(icon(icons::CHEVRON_RIGHT, 14. * scale, || {
                        tokens::INK.rgba()
                    })),
                _ => line,
            }
        }))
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
