pub mod compose;
pub mod danmaku;
pub mod frame;
mod fullscreen;
mod spectrum;
pub use spectrum::spectrum;
pub mod input;
pub mod menu;
pub mod overlay;
mod panel;
pub mod pip;
pub mod shell;
pub mod subtitles;
pub mod shutdown;
pub mod statistics;
pub mod volume;

use std::{f32::consts::TAU, time::Duration};

use ui_core::time::FrameInstant as Instant;

use gpui_kit::{
    App, Context, Div, ElementId, PathBuilder, Pixels, SharedString, Stateful, Task, Window,
    assets::IconName,
    base::motion::{Presence, PresenceSample, Transition},
    base::slider::{SliderEvent, SliderState},
    black, canvas,
    component::{
        ActiveTheme, Disableable, Icon, Selectable, Sizable, Size,
        button::{Button, ButtonCustomVariant, ButtonVariants},
        kbd::Kbd,
        tooltip::{ManagedTooltipExt as _, Tooltip},
    },
    div, point,
    prelude::*,
    px, relative, rgb, rgba, white,
};
use media_core::playback::Phase;
use ui_core::{services::CurrentSettings, shortcuts::Shortcut};

use super::{Palette, numeric, rem, theme::player as color};

pub use panel::CachedPanel;
pub use fullscreen::{FULLSCREEN_HEADER_HEIGHT, FullscreenHeader};

pub struct MiniPlayerContent {
    pub stage: Div,
    pub notice: Option<&'static str>,
    pub playback: Option<MiniPlayerToggle>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct AudioTimeline {
    pub elapsed: u64,
    pub total: u64,
    pub buffered: Option<u64>,
    pub step: i32,
    pub seekable: bool,
}

#[derive(PartialEq, Eq)]
pub struct BackgroundAudio {
    pub episode_label: Option<&'static str>,
    pub rate: Option<u16>,
    pub volume: u16,
    pub timeline: Option<AudioTimeline>,
    pub episodes: Option<app_core::system_media::EpisodeNeighbors>,
    pub restore: bool,
    pub title: String,
    pub subtitle: Option<String>,
    pub status: &'static str,
    pub toggle: Option<MiniPlayerToggle>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum MiniPlayerToggle {
    Pause,
    Resume,
}

pub use media_core::playback::ASPECT_RATIO;

pub const CONTROL_SIZE: f32 = 32.;

pub fn control_scale(requested: f32, available: f32, minimum: f32) -> f32 {
    requested.min((available / minimum).max(0.5))
}

pub fn vod_strip_height(scale: f32) -> f32 {
    vod::TIMELINE_HEIGHT + (vod::CONTROL_SIZE + 6.) * scale
}
pub const EXIT_FULLSCREEN_TOOLTIP: &str = "退出全屏  [Esc]";
const FRAME_RADIUS: f32 = 6.;

pub mod vod {
    use gpui_kit::{
        AnyElement, App, Context, ElementId, SharedString, StyleRefinement, Window,
        component::button::Button, div, prelude::*,
    };

    use super::{control, rem};

    pub const CONTROL_SIZE: f32 = 28.;
    pub const WAVE_TOP: f32 = 2.;
    pub const WAVE_HEIGHT: f32 = 18.;
    pub const WAVE_BOTTOM: f32 = WAVE_TOP + WAVE_HEIGHT;
    pub const WATCHED_HEIGHT: f32 = 3.;
    pub const WATCHED_TOP: f32 = WAVE_BOTTOM - WATCHED_HEIGHT;
    pub const RAIL_TOP: f32 = WAVE_BOTTOM + 2.;
    pub const RAIL_HEIGHT: f32 = 4.;
    pub const BUFFER_OPACITY: f32 = 0.25;
    pub const TIMELINE_HEIGHT: f32 = RAIL_TOP + RAIL_HEIGHT + 8.;

    pub fn cached_control<T: 'static, E: IntoElement>(
        id: &'static str,
        window: &mut Window,
        cx: &mut Context<T>,
        build: impl FnOnce(&T, &Context<T>) -> E + 'static,
    ) -> AnyElement {
        let owner = cx.weak_entity();
        window.cached_element(
            id,
            StyleRefinement::default().size(rem(CONTROL_SIZE)).flex_none(),
            cx,
            move |_, cx| {
                owner
                    .update(cx, |view, cx| build(view, cx).into_any_element())
                    .unwrap_or_else(|_| div().into_any_element())
            },
        )
    }

    pub fn text_button(id: impl Into<ElementId>, label: impl Into<SharedString>, cx: &App) -> Button {
        control(id, CONTROL_SIZE, cx).label(label)
    }

    pub fn speed_button(id: impl Into<ElementId>, label: String, cx: &App) -> Button {
        text_button(id, label, cx).min_w(rem(48.)).px_0()
    }

    pub fn icon_control(
        id: impl Into<ElementId>,
        icon: &'static str,
        label: impl Into<SharedString>,
        cx: &App,
    ) -> Button {
        hinted_icon_control(id, icon, label, None, cx)
    }

    pub fn hinted_icon_control(
        id: impl Into<ElementId>,
        icon: &'static str,
        label: impl Into<SharedString>,
        hint: Option<SharedString>,
        cx: &App,
    ) -> Button {
        control(id, CONTROL_SIZE, cx)
            .w(rem(CONTROL_SIZE))
            .px_0()
            .map(|button| match hint {
                Some(key) => button.child(crate::ui::keycaps::hint_cap(key, 1., cx)),
                None => crate::ui::icons::motion::player(button, icon, 16.),
            })
            .accessibility_label(label)
    }
}

const DANMAKU_RADIUS: Pixels = px(6.);

pub fn danmaku_toolbar(
    toggle: impl IntoElement,
    settings: impl IntoElement,
    editor: Option<compose::ToolbarEditor>,
) -> Div {
    div()
        .flex()
        .items_center()
        .h(rem(vod::CONTROL_SIZE))
        .flex_none()
        .min_w_0()
        .rounded(DANMAKU_RADIUS)
        .bg(white().opacity(0.05))
        .child(toggle)
        .child(settings)
        .when_some(editor, |toolbar, editor| {
            let toolbar =
                toolbar.child(div().w(px(1.)).h(px(14.)).flex_none().bg(white().opacity(0.08)));
            match editor {
                compose::ToolbarEditor::Inline(input) => toolbar.flex_1().max_w(rem(440.)).child(input),
                compose::ToolbarEditor::Trigger(trigger) => toolbar.child(trigger),
            }
        })
}

pub fn danmaku_toggle(button: Button, enabled: bool, palette: Palette, cx: &App) -> Div {
    const TOGGLE_FILL_INSET: Pixels = px(2.);
    let ink = rgb(color::INK);
    let accent = rgb(palette.accent);
    let toggle_style = if enabled {
        ButtonCustomVariant::new(cx).foreground(accent.into())
    } else {
        ButtonCustomVariant::new(cx)
            .foreground(ink.opacity(0.52).into())
            .hover(ink.opacity(0.08).into())
            .active(ink.opacity(0.12).into())
    };
    div()
        .relative()
        .flex_none()
        .when(enabled, |slot| {
            slot.child(
                div()
                    .absolute()
                    .inset(TOGGLE_FILL_INSET)
                    .rounded(DANMAKU_RADIUS - TOGGLE_FILL_INSET)
                    .bg(accent.opacity(0.14)),
            )
        })
        .child(
            button
                .rounded(DANMAKU_RADIUS)
                .custom(toggle_style)
                .selected(enabled)
                .toggled(enabled),
        )
}

pub fn danmaku_setting(label: impl IntoElement) -> Div {
    div()
        .flex()
        .items_center()
        .gap_2()
        .child(div().w(rem(74.)).flex_none().child(label))
}

#[derive(Clone, Copy)]
pub enum QuickNumber {
    Danmaku(danmaku_core::preferences::Numeric),
    Linear {
        id: &'static str,
        range: (u16, u16, u16),
        unit: &'static str,
    },
}

pub fn danmaku_slider<T: 'static>(
    kind: QuickNumber,
    label: &'static str,
    value: u16,
    palette: Palette,
    window: &mut Window,
    cx: &mut Context<T>,
    change: impl Fn(&mut T, u16, bool, &mut Context<T>) + Copy + 'static,
) -> Div {
    use danmaku_core::preferences::{Numeric, Prefs};
    let speed = matches!(kind, QuickNumber::Danmaku(Numeric::ScrollDuration));
    let (id, (minimum, maximum, step), display) = match kind {
        QuickNumber::Danmaku(kind) => {
            let setting = kind.setting();
            let display = if speed {
                Prefs::format_scroll_speed(value)
            } else {
                (setting.format)(value)
            };
            (setting.label, (setting.minimum, setting.maximum, setting.step), display)
        }
        QuickNumber::Linear { id, range, unit } => (id, range, format!("{value}{unit}")),
    };
    let position = move |value| {
        if speed {
            Prefs::scroll_speed_slider_position(value)
        } else {
            value
        }
    };
    let selected = f32::from(position(value));
    let view = cx.weak_entity();
    let slider = window
        .use_keyed_state(id, cx, |_, cx| {
            let slider = cx.new(|_| {
                SliderState::new()
                    .min(f32::from(minimum))
                    .max(f32::from(maximum))
                    .step(f32::from(step))
                    .default_value(selected)
            });
            let events = cx.subscribe(&slider, move |_, _, event, cx| {
                let (value, released) = match event {
                    SliderEvent::Change(value) => (value, false),
                    SliderEvent::Release(value) => (value, true),
                };
                let _ = view.update(cx, |view, cx| {
                    change(view, position(value.end().round() as u16), released, cx);
                });
            });
            (slider, events)
        })
        .read(cx)
        .0
        .clone();
    if slider.read(cx).value().end() != selected {
        slider.update(cx, |slider, cx| slider.set_value(selected, window, cx));
    }
    let readout = numeric::readout(
        "value",
        label,
        display,
        palette,
        cx.processor(move |view, number, _, cx| {
            let next = match kind {
                QuickNumber::Danmaku(kind) => kind.from_display(number),
                QuickNumber::Linear { range, .. } => ui_core::settings::snap_numeric(number, range),
            };
            change(view, next, true, cx);
        }),
    );
    let row = danmaku_setting(label)
        .id(id)
        .h(rem(28.))
        .when(speed, |row| {
            row.managed_tooltip(move |window, cx| {
                Tooltip::new(Prefs::scroll_speed_tooltip(value)).build(window, cx)
            })
        })
        .child(
            div()
                .flex_1()
                .min_w_0()
                .px(rem(6.))
                .child(numeric::slider(&slider, label, palette).accessibility_id(id)),
        )
        .child(readout);
    div().child(row)
}

pub fn danmaku_presets(palette: Palette) -> Div {
    div()
        .flex()
        .flex_1()
        .min_w_0()
        .gap(px(2.))
        .p(px(2.))
        .rounded_md()
        .bg(palette.surface_fill())
}

pub fn danmaku_preset(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    selected: bool,
    palette: Palette,
) -> Button {
    super::chip(id, label, selected, palette)
        .flex_1()
        .min_w_0()
        .px_0()
        .h(rem(24.))
        .toggled(selected)
}

pub fn title(text: impl Into<SharedString>, palette: Palette) -> Div {
    div()
        .min_w_0()
        .text_size(rem(20.))
        .line_height(rem(30.))
        .font_weight(palette.title_weight())
        .child(text.into())
}

pub fn frame(palette: Palette) -> Div {
    div()
        .relative()
        .w_full()
        .rounded(px(FRAME_RADIUS))
        .overflow_hidden()
        .border_1()
        .border_color(rgb(palette.ink).opacity(0.08))
        .bg(rgb(palette.background))
}

pub fn stage(height: f32, embedded: bool) -> Div {
    div()
        .relative()
        .w_full()
        .h(px(height))
        .flex_none()
        .overflow_hidden()
        .bg(rgb(color::CANVAS))
        .when(embedded, |stage| stage.rounded_t(px(FRAME_RADIUS - 1.)))
}

pub fn poster(cover: impl IntoElement) -> Div {
    div()
        .absolute()
        .inset_0()
        .child(cover)
        .child(div().absolute().inset_0().bg(rgb(color::CANVAS).opacity(0.36)))
}

pub fn sidebar_tabs(palette: Palette) -> Div {
    div()
        .flex()
        .flex_none()
        .flex_wrap()
        .items_center()
        .min_h_8()
        .gap_1()
        .pb_1()
        .border_b_1()
        .border_color(palette.panel_border())
}

pub const SIDEBAR_ROW_HEIGHT: f32 = 32.;
pub const SIDEBAR_COLUMN_GAP: gpui_kit::Rems = rem(10.);
const SIDEBAR_TOOL_SIZE: gpui_kit::Rems = rem(28.);

pub fn sidebar_toolbar(summary: impl IntoElement, actions: Div, palette: Palette) -> Div {
    div()
        .h(SIDEBAR_TOOL_SIZE)
        .flex_none()
        .flex()
        .items_center()
        .gap_2()
        .pl_2()
        .text_xs()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_color(rgb(palette.muted))
                .child(summary),
        )
        .child(actions.flex_none().flex().items_center().gap(px(2.)))
}

pub fn follow_chip(
    id: &'static str,
    label: impl Into<SharedString>,
    following: bool,
    palette: Palette,
) -> Button {
    follow_chip_base(id, label, false, palette).text_color(rgb(if following {
        palette.muted
    } else {
        palette.ink
    }))
}

pub fn season_chip(label: impl Into<SharedString>, following: bool, palette: Palette) -> Button {
    let accent = rgb(palette.accent);
    follow_chip_base("season-follow", label, !following, palette)
        .border_1()
        .when(following, |button| {
            button
                .bg(palette.subtle_fill())
                .border_color(palette.panel_border().opacity(0.45))
                .text_color(rgb(palette.muted))
        })
        .when(!following, |button| {
            button
                .bg(accent.opacity(0.14))
                .border_color(accent.opacity(0.32))
                .text_color(rgb(palette.selection_ink()))
        })
}

fn follow_chip_base(
    id: &'static str,
    label: impl Into<SharedString>,
    selected: bool,
    palette: Palette,
) -> Button {
    super::chip(id, label, selected, palette)
        .flex_none()
        .w(rem(56.))
        .h(rem(24.))
        .px_2()
        .rounded(px(5.))
        .text_xs()
}

pub fn detail_tool_button(id: impl Into<ElementId>, icon: &'static str, label: &str) -> Button {
    Button::new(id)
        .ghost()
        .rounded(px(16.))
        .h(px(32.))
        .flex_none()
        .map(|button| super::icons::motion::player(button, icon, 18.))
        .tooltip(label.to_owned())
        .accessibility_label(label.to_owned())
}

pub fn sidebar_tool_button(
    id: impl Into<ElementId>,
    icon: &'static str,
    label: impl Into<SharedString>,
) -> Button {
    super::icons::motion::player(sidebar_tool(id, label), icon, 14.)
}

pub fn sidebar_tool_control(
    id: impl Into<ElementId>,
    icon: impl IntoElement,
    label: impl Into<SharedString>,
) -> Button {
    sidebar_tool(id, label).child(icon)
}

fn sidebar_tool(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Button {
    let label = label.into();
    Button::new(id)
        .ghost()
        .size(SIDEBAR_TOOL_SIZE)
        .px_0()
        .rounded(px(4.))
        .flex_none()
        .accessibility_label(label.clone())
        .tooltip(label)
}

pub fn control_row() -> Div {
    div().flex_1().min_h_0().flex().items_center().justify_between().gap_2()
}

pub fn control_group() -> Div {
    div().flex_none().flex().items_center().gap_1()
}

const MENU_LINE_HEIGHT: gpui_kit::Rems = rem(14.);
pub const MENU_ROW_HEIGHT: gpui_kit::Rems = rem(24.);

pub fn menu_heading(label: &'static str, palette: Palette) -> Div {
    div().px_2().text_xs().text_color(rgb(palette.muted)).child(label)
}

pub fn menu_action(button: Button) -> Button {
    button
        .small()
        .h(MENU_ROW_HEIGHT)
        .min_h(MENU_ROW_HEIGHT)
        .line_height(MENU_LINE_HEIGHT)
}

pub fn menu_button(button: Button) -> Button {
    menu_action(button).ghost().w_full().flex_none().px_2().justify_start()
}

pub fn menu_row(button: Button, icon: &'static str) -> Button {
    super::icons::motion::player(menu_button(button), icon, 16.).child(div().flex_1())
}

pub fn menu_shortcut(shortcut: Shortcut, cx: &App) -> Option<Kbd> {
    cx.global::<CurrentSettings>()
        .0
        .shortcuts
        .label(shortcut, cx.platform_info().os)
        .map(Kbd::label)
}

pub fn menu_choice(id: impl Into<ElementId>, selected: bool, palette: Palette, content: Div) -> Button {
    let accent = rgb(palette.accent);
    menu_button(Button::new(id))
        .toggled(selected)
        .selected(selected)
        .when(selected, |row| row.bg(accent.opacity(0.09)).text_color(rgb(palette.ink)))
        .child(content.flex_1().min_w_0())
        .child(
            div().flex_none().w(rem(14.)).children(
                selected.then(|| Icon::new(IconName::Check).size(rem(14.)).text_color(accent)),
            ),
        )
}

pub fn popover_scroll(id: &'static str, width: f32, height: f32) -> Stateful<Div> {
    div()
        .id(id)
        .w(px(width))
        .max_w_full()
        .max_h(px(height))
        .overflow_y_scroll()
        .on_scroll(|_, _, cx| cx.stop_propagation())
}

pub fn text_button(id: impl Into<ElementId>, label: impl Into<SharedString>, cx: &App) -> Button {
    control(id, CONTROL_SIZE, cx).label(label)
}

pub fn icon_button(
    id: impl Into<ElementId>,
    icon: &'static str,
    label: impl Into<SharedString>,
    cx: &App,
) -> Button {
    let label = label.into();
    icon_control(id, icon, label.clone(), cx).tooltip(label)
}

pub(crate) fn icon_button_with(
    id: impl Into<ElementId>,
    icon: impl Into<Icon>,
    label: impl Into<SharedString>,
    cx: &App,
) -> Button {
    let label = label.into();
    control(id, CONTROL_SIZE, cx)
        .w(rem(CONTROL_SIZE))
        .px_0()
        .icon(icon)
        .accessibility_label(label.clone())
        .tooltip(label)
}

pub fn icon_control(
    id: impl Into<ElementId>,
    icon: &'static str,
    label: impl Into<SharedString>,
    cx: &App,
) -> Button {
    control(id, CONTROL_SIZE, cx)
        .w(rem(CONTROL_SIZE))
        .px_0()
        .map(|button| super::icons::motion::player(button, icon, 16.))
        .accessibility_label(label)
}

pub(crate) fn control_glyph(icon: &'static str) -> Icon {
    Icon::empty().path(format!("iconoir/{icon}.svg")).size(rem(16.))
}

fn control(id: impl Into<ElementId>, size: f32, cx: &App) -> Button {
    Button::new(id)
        .custom(
            ButtonCustomVariant::new(cx)
                .foreground(rgb(color::INK).into())
                .hover(rgb(color::HOVER).into())
                .active(rgb(color::PRESSED).into()),
        )
        .with_size(Size::Size(px(size)))
        .h(rem(size))
        .flex_none()
        .text_size(rem(13.))
        .line_height(rem(18.))
}

pub fn strip(height: f32, fullscreen: bool) -> Div {
    div()
        .w_full()
        .h(px(height))
        .flex_none()
        .flex()
        .flex_col()
        .text_color(rgb(color::INK))
        .when(fullscreen, |strip| strip.bg(rgba(color::OVERLAY)))
        .when(!fullscreen, |strip| {
            strip
                .bg(rgb(color::STRIP))
                .rounded_b(px(FRAME_RADIUS - 1.))
                .border_t_1()
                .border_color(rgb(color::BORDER))
        })
}

pub fn presence(
    id: impl Into<ElementId>,
    visible: bool,
    immediate: bool,
    window: &mut Window,
    cx: &mut App,
) -> PresenceSample {
    let tokens = cx.theme().motion_tokens();
    let duration = if immediate {
        tokens.duration_instant
    } else if visible {
        tokens.duration_hover
    } else {
        tokens.duration_fast
    };
    Presence::new(id.into(), visible)
        .transition(Transition::new(duration))
        .sample(window, cx)
}

pub fn danmaku_hint(enabled: bool) -> &'static str {
    if enabled {
        "弹幕已开启"
    } else {
        "弹幕已关闭"
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VolumeHint {
    pub level: u16,
    pub limit: u16,
    pub muted: bool,
}

impl VolumeHint {
    pub fn new(effective: media_core::playback::Volume, muted: bool) -> Self {
        Self {
            level: if muted { 0 } else { effective.level },
            limit: effective.limit.max(1),
            muted,
        }
    }

    pub fn icon(self) -> &'static str {
        if self.muted || self.level == 0 {
            "sound-off"
        } else {
            "sound-high"
        }
    }

    pub fn label(self) -> String {
        if self.muted {
            "静音".into()
        } else {
            format!("{}%", self.level)
        }
    }

    pub fn fraction(self) -> f32 {
        (f32::from(self.level) / f32::from(self.limit.max(1))).clamp(0., 1.)
    }

    pub fn unity_marker(self) -> Option<f32> {
        (self.limit > 100).then(|| 100. / f32::from(self.limit))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum HintContent {
    Text(String),
    Volume(VolumeHint),
}

#[derive(Default)]
pub struct Hint {
    content: Option<HintContent>,
    visible: bool,
    timer: Option<Task<()>>,
}

impl Hint {
    pub fn clear(&mut self) {
        self.timer.take();
        self.content = None;
        self.visible = false;
    }

    pub fn active_text(&self) -> Option<&str> {
        match &self.content {
            Some(HintContent::Text(text)) if self.visible => Some(text),
            _ => None,
        }
    }

    pub fn active_volume(&self) -> Option<VolumeHint> {
        if !self.visible {
            return None;
        }
        match self.content {
            Some(HintContent::Volume(volume)) => Some(volume),
            _ => None,
        }
    }

    fn present<T: 'static>(
        get: fn(&mut T) -> &mut Hint,
        content: HintContent,
        window: &Window,
        cx: &mut Context<T>,
    ) -> Self {
        Self {
            content: Some(content),
            visible: true,
            timer: Some(cx.spawn_in(window, async move |view, cx| {
                cx.background_executor().timer(Duration::from_secs(2)).await;
                let _ = view.update_in(cx, |view, _, cx| {
                    let hint = get(view);
                    hint.visible = false;
                    cx.notify();
                });
            })),
        }
    }

    pub fn show<T: 'static>(
        get: fn(&mut T) -> &mut Hint,
        text: impl Into<String>,
        window: &Window,
        cx: &mut Context<T>,
    ) -> Self {
        Self::present(get, HintContent::Text(text.into()), window, cx)
    }

    pub fn show_volume<T: 'static>(
        get: fn(&mut T) -> &mut Hint,
        volume: VolumeHint,
        window: &Window,
        cx: &mut Context<T>,
    ) -> Self {
        Self::present(get, HintContent::Volume(volume), window, cx)
    }

    fn sample(&self, window: &mut Window, cx: &mut App) -> Option<f32> {
        let opacity = presence("player-hint-fade", self.visible, false, window, cx);
        if !opacity.should_render() {
            return None;
        }
        if (!self.visible || opacity.progress < 1.) && !window.is_window_active() {
            window.request_animation_frame_while_inactive();
        }
        Some(opacity.progress)
    }

    fn volume_capsule(volume: VolumeHint, accent: u32, compact: Option<f32>) -> Div {
        let dimmed = volume.muted || volume.level == 0;
        let track = div()
            .relative()
            .h(px(4.))
            .rounded_full()
            .bg(white().opacity(0.22))
            .overflow_hidden()
            .child(
                div()
                    .h_full()
                    .rounded_full()
                    .bg(rgb(accent))
                    .w(relative(volume.fraction())),
            )
            .children(volume.unity_marker().map(|marker| {
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left(relative(marker))
                    .w(px(1.))
                    .bg(white().opacity(0.45))
            }));
        let capsule = div()
            .flex()
            .items_center()
            .rounded(px(6.))
            .border_1()
            .border_color(white().opacity(0.12))
            .bg(rgba(color::OVERLAY))
            .text_color(rgb(color::INK))
            .font_features(super::tabular_numbers());
        match compact {
            Some(available_width) => {
                let track_width = (available_width - 104.).clamp(36., 76.);
                capsule
                    .max_w(px((available_width - 16.).max(1.)))
                    .gap(px(6.))
                    .px(px(8.))
                    .py(px(6.))
                    .child(
                        Icon::empty()
                            .path(format!("iconoir/{}.svg", volume.icon()))
                            .size(px(14.))
                            .flex_none()
                            .when(dimmed, |icon| icon.text_color(rgb(color::INK).opacity(0.64))),
                    )
                    .child(track.w(px(track_width)).flex_shrink_1())
                    .child(
                        div()
                            .min_w(px(34.))
                            .flex_none()
                            .text_right()
                            .text_size(px(12.))
                            .line_height(px(16.))
                            .child(volume.label()),
                    )
            }
            None => capsule
                .gap(rem(8.))
                .px(rem(12.))
                .py(rem(7.))
                .child(
                    control_glyph(volume.icon())
                        .flex_none()
                        .when(dimmed, |icon| icon.text_color(rgb(color::INK).opacity(0.64))),
                )
                .child(track.w(rem(96.)))
                .child(
                    div()
                        .min_w(rem(36.))
                        .flex_none()
                        .text_right()
                        .text_size(rem(13.))
                        .line_height(rem(18.))
                        .child(volume.label()),
                ),
        }
    }

    pub fn render(&self, accent: u32, window: &mut Window, cx: &mut App) -> Option<Div> {
        let opacity = self.sample(window, cx)?;
        let body = match self.content.as_ref()? {
            HintContent::Text(message) => div()
                .rounded(px(6.))
                .bg(rgba(color::OVERLAY))
                .text_color(rgb(color::INK))
                .text_size(rem(14.))
                .line_height(rem(22.))
                .px(px(12.))
                .py(px(8.))
                .child(message.clone()),
            HintContent::Volume(volume) => Self::volume_capsule(*volume, accent, None),
        };
        Some(
            div()
                .absolute()
                .top(px(24.))
                .left_0()
                .right_0()
                .flex()
                .justify_center()
                .opacity(opacity)
                .child(body),
        )
    }

    pub fn render_centered(
        &self,
        available_width: f32,
        accent: u32,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Div> {
        let opacity = self.sample(window, cx)?;
        let body = match self.content.as_ref()? {
            HintContent::Text(message) => div()
                .max_w(px((available_width - 16.).max(1.)))
                .rounded(px(6.))
                .border_1()
                .border_color(white().opacity(0.12))
                .bg(rgba(color::OVERLAY))
                .text_color(rgb(color::INK))
                .text_size(px(12.))
                .line_height(px(16.))
                .px(px(10.))
                .py(px(6.))
                .child(message.clone()),
            HintContent::Volume(volume) => Self::volume_capsule(*volume, accent, Some(available_width)),
        };
        Some(
            div()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .opacity(opacity)
                .child(body),
        )
    }
}

const WAIT_DELAY: Duration = Duration::from_millis(200);
const WAIT_SPINNER_PERIOD: Duration = Duration::from_millis(900);

#[derive(Clone, Debug, PartialEq, Eq)]
enum WaitKind {
    Spinner,
    Labeled(SharedString),
}

#[derive(IntoElement)]
pub struct Waiting(Option<WaitKind>);

impl Waiting {
    pub fn none() -> Self {
        Self(None)
    }

    pub fn loading() -> Self {
        Self(Some(WaitKind::Spinner))
    }

    pub fn from_label(label: Option<&'static str>) -> Self {
        Self(label.map(|label| WaitKind::Labeled(SharedString::from(label))))
    }

    pub fn video(
        phase: &Phase,
        waiting_for_first_paint: bool,
        quality_switch: Option<&SharedString>,
    ) -> Self {
        match phase {
            Phase::Ended | Phase::Failed(_) => Self(None),
            _ if waiting_for_first_paint => match quality_switch {
                Some(quality) => Self(Some(WaitKind::Labeled(format!("切换 {quality}").into()))),
                None => Self::loading(),
            },
            Phase::Buffering => Self::loading(),
            _ => Self(None),
        }
    }
}

impl gpui_kit::RenderOnce for Waiting {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        struct Wait {
            since: Instant,
            _wakes: Task<()>,
        }

        let now = cx.background_executor().now();
        let visible = self.0.and_then(|label| {
            let state = window.use_keyed_state("player-wait", cx, |_, cx| Wait {
                since: now,
                _wakes: cx.spawn(async move |state, cx| {
                    cx.background_executor().timer(WAIT_DELAY).await;
                    let _ = state.update(cx, |_, cx| cx.notify());
                }),
            });
            let elapsed = now.saturating_duration_since(state.read(cx).since);
            (elapsed >= WAIT_DELAY).then_some((label, elapsed))
        });
        let duration = if visible.is_some() {
            Duration::ZERO
        } else {
            super::motion::MENU
        };
        let scrim = Presence::new("player-wait-scrim", visible.is_some())
            .transition(Transition::new(duration))
            .sample(window, cx);
        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .when(scrim.should_render(), |waiting| {
                waiting.bg(black().opacity(0.25 * scrim.progress))
            })
            .children(visible.map(|(kind, elapsed)| {
                let angle = if !window.is_window_active() || !window.is_visible() || cx.reduce_motion() {
                    -TAU / 4.
                } else {
                    window.request_animation_frame();
                    TAU * (elapsed.as_secs_f32() / WAIT_SPINNER_PERIOD.as_secs_f32()).fract() - TAU / 4.
                };
                let (box_size, radius, stroke) = match &kind {
                    WaitKind::Spinner => (20., px(8.25), px(1.8)),
                    WaitKind::Labeled(_) => (14., px(5.75), px(1.5)),
                };
                let spinner = canvas(
                    |_, _, _| (),
                    move |bounds, _, window, _| {
                        let center = bounds.center();
                        let at = |angle: f32| center + point(radius * angle.cos(), radius * angle.sin());
                        let mut arc = PathBuilder::stroke(stroke);
                        arc.move_to(at(angle));
                        arc.arc_to(point(radius, radius), px(0.), true, true, at(angle + 0.75 * TAU));
                        if let Ok(arc) = arc.build() {
                            window.paint_path(arc, white());
                        }
                    },
                )
                .size(px(box_size))
                .flex_none();
                match kind {
                    WaitKind::Spinner => div()
                        .flex()
                        .items_center()
                        .justify_center()
                        .p(px(10.))
                        .rounded_full()
                        .border_1()
                        .border_color(white().opacity(0.12))
                        .bg(rgba(color::OVERLAY))
                        .child(spinner),
                    WaitKind::Labeled(label) => div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .px_3()
                        .py_2()
                        .rounded(px(6.))
                        .border_1()
                        .border_color(white().opacity(0.12))
                        .bg(rgba(color::OVERLAY))
                        .text_color(white())
                        .child(spinner)
                        .child(label),
                }
            }))
    }
}

pub fn current_rate_label(rate: u16) -> String {
    if rate == media_core::playback::NORMAL_RATE {
        "1.0×".into()
    } else {
        rate_label(rate)
    }
}

pub fn rate_label(rate: u16) -> String {
    let rate = format!("{:.2}", f64::from(rate) / 100.);
    format!("{}×", rate.trim_end_matches('0').trim_end_matches('.'))
}

pub fn audio_delay_panel<V: 'static>(
    prefix: &'static str,
    current_ms: i32,
    palette: Palette,
    on_set: fn(&mut V, i32, &mut Context<V>),
    cx: &Context<V>,
) -> Div {
    use media_core::playback::{
        AUDIO_DELAY_COARSE_STEP_MS, AUDIO_DELAY_MAX_MS, AUDIO_DELAY_MIN_MS, AUDIO_DELAY_STEP_MS,
        format_audio_delay_ms, normalize_audio_delay_ms,
    };

    let current = normalize_audio_delay_ms(current_ms);
    let adjusted = current != 0;
    let step_button = |index: usize, label: &'static str, delta: i32| {
        let next = normalize_audio_delay_ms(current.saturating_add(delta));
        let tooltip = if delta < 0 {
            format!("音频提前 {} ms", delta.unsigned_abs())
        } else {
            format!("音频延后 {delta} ms")
        };
        Button::new((prefix, index))
            .ghost()
            .small()
            .flex_1()
            .label(label)
            .tooltip(tooltip.clone())
            .accessibility_label(tooltip)
            .debug_selector(move || format!("{prefix}-{label}"))
            .disabled(next == current)
            .on_click(cx.listener(move |view, _, _, cx| on_set(view, next, cx)))
    };

    div()
        .flex()
        .flex_col()
        .gap_2()
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .px_2()
                .text_sm()
                .text_color(rgb(palette.ink))
                .child("当前偏移")
                .child(div().flex_1())
                .when(adjusted, |row| {
                    row.child(
                        numeric::reset((prefix, 4_usize), "恢复同步 · 0 ms")
                            .debug_selector(move || format!("{prefix}-reset"))
                            .on_click(cx.listener(move |view, _, _, cx| on_set(view, 0, cx))),
                    )
                })
                .child(
                    numeric::readout(
                        (prefix, 5_usize),
                        "音画同步偏移（毫秒）",
                        format_audio_delay_ms(current),
                        palette,
                        cx.processor(move |view, value: f64, _, cx| {
                            on_set(view, normalize_audio_delay_ms(value.round() as i32), cx);
                        }),
                    )
                    .w(rem(84.)),
                ),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap_1()
                .p(px(2.))
                .rounded_md()
                .bg(palette.control_fill())
                .child(step_button(0, "-100", -AUDIO_DELAY_COARSE_STEP_MS))
                .child(step_button(1, "-25", -AUDIO_DELAY_STEP_MS))
                .child(step_button(2, "+25", AUDIO_DELAY_STEP_MS))
                .child(step_button(3, "+100", AUDIO_DELAY_COARSE_STEP_MS)),
        )
        .child(super::caption(palette).px_2().text_xs().child(format!(
            "声音偏慢调负值 (−)，偏快调正值 (+)，范围 {AUDIO_DELAY_MIN_MS} ~ +{AUDIO_DELAY_MAX_MS} ms"
        )))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(debug_assertions)]
    #[test]
    fn danmaku_size_slider_previews_then_commits_and_reaches_both_limits() {
        use danmaku_core::preferences::Numeric;
        use gpui_kit::{Modifiers, MouseButton, TestAppContext, TestDispatcher};

        struct Form {
            current: u16,
            saved: Vec<u16>,
        }
        impl Render for Form {
            fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                window.set_rem_size(crate::ui::BASE_REM_SIZE);
                div().child(div().w(px(300.)).child(danmaku_slider(
                    QuickNumber::Danmaku(Numeric::WindowSize),
                    "弹幕字号",
                    self.current,
                    Palette::LIGHT.player(),
                    window,
                    cx,
                    |form, value, released, cx| {
                        form.current = value;
                        if released {
                            form.saved.push(value);
                        }
                        cx.notify();
                    },
                )))
            }
        }

        let mut app = TestAppContext::build(TestDispatcher::new(0), None);
        app.update(gpui_kit::init);
        let (form, cx) = app.add_window_view(|_, _| Form { current: 100, saved: Vec::new() });
        let track = cx.update(|window, _| {
            use gpui_kit::{Role, test::TestQueryExt};
            let controls = window.find_all_by_role(Role::Slider);
            assert_eq!(controls[0].numeric_value(), Some(100.));
            controls[0].bounds()
        });
        let at = track.center();
        cx.simulate_mouse_move(at, None, Modifiers::default());
        cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::default());
        let end = point(track.right(), at.y);
        cx.simulate_mouse_move(point(at.x + px(10.), at.y), MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_move(end, MouseButton::Left, Modifiers::default());
        cx.run_until_parked();
        assert_eq!(cx.read(|cx| form.read(cx).current), 200);
        assert!(cx.read(|cx| form.read(cx).saved.is_empty()));
        cx.simulate_mouse_up(end, MouseButton::Left, Modifiers::default());
        cx.simulate_keystrokes("home right end");
        assert_eq!(cx.read(|cx| form.read(cx).saved.clone()), [200, 50, 51, 200]);
    }

    #[cfg(debug_assertions)]
    #[test]
    fn playback_controls_follow_interface_zoom_independently_of_display_density() {
        use gpui_kit::{TestAppContext, TestDispatcher};

        struct Controls(f32);
        impl Render for Controls {
            fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                window.set_rem_size(crate::ui::BASE_REM_SIZE * self.0);
                div()
                    .flex()
                    .items_center()
                    .child(div().flex().debug_selector(|| "speed".into()).child(vod::speed_button(
                        "rate",
                        current_rate_label(125),
                        cx,
                    )))
                    .child(
                        div()
                            .flex()
                            .debug_selector(|| "play".into())
                            .child(vod::icon_control("play", "play", "播放", cx)),
                    )
                    .child(div().flex().debug_selector(|| "mirror".into()).child(crate::ui::switch(
                        "mirror-picture",
                        "水平镜像",
                        false,
                    )))
            }
        }

        let mut app = TestAppContext::build(TestDispatcher::new(0), None);
        app.update(gpui_kit::init);
        let (controls, cx) = app.add_window_view(|_, _| Controls(1.));
        for scale in [1., 1.25, 1.5, 1.75, 2., 0.5, 1.] {
            for density in [1., 1.25, 1.5, 2.] {
                cx.update(|window, cx| {
                    window.set_scale_factor(density);
                    controls.update(cx, |controls, cx| {
                        controls.0 = scale;
                        cx.notify();
                    });
                });
                cx.run_until_parked();
                let speed = cx.debug_bounds("speed").unwrap();
                let play = cx.debug_bounds("play").unwrap();
                assert!(speed.size.width >= px(48. * scale) - px(1.));
                assert!((play.size.width - px(28. * scale)).abs() <= px(1.));
                assert_eq!(play.size.height, speed.size.height);
                assert!(play.left() >= speed.right());
                let mirror = cx.debug_bounds("mirror").unwrap();
                assert!((mirror.size.width - px(28. * scale)).abs() <= px(1.));
                assert!((mirror.size.height - px(16. * scale)).abs() <= px(1.));
            }
        }
    }

    #[test]
    fn start_and_rebuffering_use_spinner_without_copy() {
        assert_eq!(Waiting::video(&Phase::Buffering, true, None).0, Some(WaitKind::Spinner));
        assert_eq!(Waiting::video(&Phase::Buffering, false, None).0, Some(WaitKind::Spinner));
        assert!(Waiting::video(&Phase::Playing, false, None).0.is_none());
    }

    #[test]
    fn a_quality_switch_uses_its_target_until_the_first_frame() {
        let target = SharedString::from("4K");
        assert_eq!(
            Waiting::video(&Phase::Buffering, true, Some(&target)).0,
            Some(WaitKind::Labeled(SharedString::from("切换 4K")))
        );
        assert_eq!(
            Waiting::video(&Phase::Buffering, false, Some(&target)).0,
            Some(WaitKind::Spinner)
        );
        assert!(Waiting::video(&Phase::Ended, true, Some(&target)).0.is_none());
    }

    #[test]
    fn volume_hint_distinguishes_explicit_mute_from_zero_and_boosted_range() {
        use media_core::playback::Volume;

        let muted = VolumeHint::new(Volume { level: 0, limit: 100, ..Volume::default() }, true);
        assert_eq!(muted.icon(), "sound-off");
        assert_eq!(muted.label(), "静音");
        assert_eq!(muted.fraction(), 0.);
        assert_eq!(muted.unity_marker(), None);

        let zero = VolumeHint::new(Volume { level: 0, limit: 100, ..Volume::default() }, false);
        assert_eq!(zero.icon(), "sound-off");
        assert_eq!(zero.label(), "0%");
        assert_eq!(zero.fraction(), 0.);

        let normal = VolumeHint::new(Volume { level: 80, limit: 100, ..Volume::default() }, false);
        assert_eq!(normal.icon(), "sound-high");
        assert_eq!(normal.label(), "80%");
        assert!((normal.fraction() - 0.8).abs() < 1e-6);
        assert_eq!(normal.unity_marker(), None);

        let boosted = VolumeHint::new(Volume { level: 150, limit: 200, ..Volume::default() }, false);
        assert_eq!(boosted.icon(), "sound-high");
        assert_eq!(boosted.label(), "150%");
        assert!((boosted.fraction() - 0.75).abs() < 1e-6);
        assert_eq!(boosted.unity_marker(), Some(0.5));
    }

    #[cfg(debug_assertions)]
    #[test]
    fn volume_hint_fits_compact_pip_width_and_clears_after_timeout() {
        use gpui_kit::{TestAppContext, TestDispatcher};

        struct Stage {
            hint: Hint,
            compact_width: Option<f32>,
        }

        impl Render for Stage {
            fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                let hud = match self.compact_width {
                    Some(width) => self.hint.render_centered(width, Palette::DARK.accent, window, cx),
                    None => self.hint.render(Palette::DARK.accent, window, cx),
                };
                div()
                    .relative()
                    .w(px(self.compact_width.unwrap_or(480.)))
                    .h(px(120.))
                    .children(hud.map(|hud| hud.debug_selector(|| "volume-hud".into())))
            }
        }

        let mut app = TestAppContext::build(TestDispatcher::new(0), None);
        app.update(gpui_kit::init);
        let (stage, cx) =
            app.add_window_view(|_, _| Stage { hint: Hint::default(), compact_width: Some(164.) });
        cx.update(|window, cx| {
            stage.update(cx, |stage, cx| {
                stage.hint = Hint::show_volume(
                    |stage: &mut Stage| &mut stage.hint,
                    VolumeHint { level: 70, limit: 100, muted: false },
                    window,
                    cx,
                );
                cx.notify();
            });
        });
        cx.run_until_parked();
        let compact = cx.debug_bounds("volume-hud").unwrap();
        assert!(compact.size.width <= px(164.));
        assert_eq!(
            cx.update(|_, cx| stage.read(cx).hint.active_volume()),
            Some(VolumeHint { level: 70, limit: 100, muted: false })
        );

        cx.update(|window, cx| {
            stage.update(cx, |stage, cx| {
                stage.compact_width = None;
                stage.hint = Hint::show_volume(
                    |stage: &mut Stage| &mut stage.hint,
                    VolumeHint { level: 0, limit: 100, muted: true },
                    window,
                    cx,
                );
                cx.notify();
            });
        });
        cx.run_until_parked();
        assert_eq!(
            cx.update(|_, cx| stage.read(cx).hint.active_volume()),
            Some(VolumeHint { level: 0, limit: 100, muted: true })
        );
        assert!(cx.debug_bounds("volume-hud").is_some());

        cx.dispatcher.advance_clock(Duration::from_secs(2));
        cx.run_until_parked();
        assert_eq!(cx.update(|_, cx| stage.read(cx).hint.active_volume()), None);
    }

    #[cfg(debug_assertions)]
    #[test]
    fn audio_delay_panel_steps_clamps_and_resets() {
        use gpui_kit::{Modifiers, TestAppContext, TestDispatcher};

        struct Host {
            delay: i32,
        }

        impl Host {
            fn set_delay(&mut self, ms: i32, cx: &mut Context<Self>) {
                self.delay = ms;
                cx.notify();
            }
        }

        impl Render for Host {
            fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                div().w(px(260.)).child(audio_delay_panel(
                    "test-delay",
                    self.delay,
                    Palette::DARK,
                    Self::set_delay,
                    cx,
                ))
            }
        }

        let mut app = TestAppContext::build(TestDispatcher::new(0), None);
        app.update(gpui_kit::init);
        let (host, cx) = app.add_window_view(|_, _| Host { delay: 0 });
        cx.run_until_parked();

        for (selector, expected) in [
            ("test-delay--100", -100),
            ("test-delay--25", -125),
            ("test-delay-+25", -100),
            ("test-delay-+100", 0),
            ("test-delay-+100", 100),
            ("test-delay-reset", 0),
        ] {
            let center = cx.debug_bounds(selector).unwrap().center();
            cx.simulate_click(center, Modifiers::default());
            cx.run_until_parked();
            assert_eq!(cx.update(|_, cx| host.read(cx).delay), expected, "{selector}");
        }

        cx.update(|_, cx| {
            host.update(cx, |host, cx| host.set_delay(media_core::playback::AUDIO_DELAY_MAX_MS, cx));
        });
        cx.run_until_parked();
        let plus = cx.debug_bounds("test-delay-+100").unwrap().center();
        cx.simulate_click(plus, Modifiers::default());
        cx.run_until_parked();
        assert_eq!(
            cx.update(|_, cx| host.read(cx).delay),
            media_core::playback::AUDIO_DELAY_MAX_MS
        );
    }
}
