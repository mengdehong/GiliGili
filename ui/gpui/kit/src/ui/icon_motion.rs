use std::time::Duration;

use ui_core::time::FrameInstant as Instant;

use gpui_kit::{
    AnyElement, App, Pixels, RenderOnce, Transformation, Window,
    assets::IconName,
    component::{ActiveTheme, Icon, Sizable, Size, button::Button},
    div, point,
    prelude::*,
    radians, size,
};
use ui_core::motion::glyph::{self, Glyph, HOVER_DELAY_MS};

pub fn named(name: IconName) -> Option<&'static Glyph> {
    let path = name.path();
    lookup(path.strip_prefix("icons/")?)
}

pub(super) fn lookup(file: &str) -> Option<&'static Glyph> {
    glyph::lookup(std::str::from_utf8(super::icon(file)?).ok()?)
}

pub fn button(button: Button, name: IconName) -> Button {
    button_icon(button, name, false)
}

pub(crate) fn button_icon(button: Button, name: IconName, on_cover: bool) -> Button {
    let glyph = named(name);
    if !on_cover && glyph.is_none() {
        return button.icon(name);
    }
    button.icon_with(move |hovered, size| {
        let icon = match glyph {
            Some(glyph) => MotionIcon {
                glyph,
                size: Sizing::Button(size),
                bold: on_cover,
                hovered,
                toggle: false,
            }
            .into_any_element(),
            None => super::bold_icon(name).with_size(size).into_any_element(),
        };
        if on_cover {
            CoverIcon(icon).into_any_element()
        } else {
            icon
        }
    })
}

#[derive(IntoElement)]
struct CoverIcon(AnyElement);

impl RenderOnce for CoverIcon {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        if !cx.theme().is_dark() {
            return self.0;
        }
        div()
            .flex_none()
            .text_color(gpui_kit::white().opacity(window.text_style().color.a))
            .child(self.0)
            .into_any_element()
    }
}

pub fn symbol(glyph: &'static Glyph, size: Pixels, bold: bool, hovered: bool) -> AnyElement {
    MotionIcon {
        glyph,
        size: Sizing::Button(Size::Size(size)),
        bold,
        hovered,
        toggle: false,
    }
    .into_any_element()
}

pub(in crate::ui) fn player(button: Button, name: &'static str, px: f32) -> Button {
    let toggle = matches!(
        name,
        "play"
            | "pause"
            | "restart"
            | "danmaku-on"
            | "danmaku-off"
            | "sound-high"
            | "sound-off"
            | "lock"
    );
    match lookup(&format!("{name}.svg")) {
        Some(glyph) => sized(button, glyph, px, toggle),
        None => button.icon_with(move |_, _| {
            super::super::player::control_glyph(name)
                .size(super::super::rem(px))
                .into_any_element()
        }),
    }
}

pub(in crate::ui) fn sized(button: Button, glyph: &'static Glyph, px: f32, toggle: bool) -> Button {
    button.icon_with(move |hovered, _| {
        MotionIcon {
            glyph,
            size: Sizing::Relative(px),
            bold: false,
            hovered,
            toggle,
        }
        .into_any_element()
    })
}

enum Sizing {
    Relative(f32),
    Button(Size),
}

#[derive(IntoElement)]
struct MotionIcon {
    glyph: &'static Glyph,
    size: Sizing,
    bold: bool,
    hovered: bool,
    toggle: bool,
}

#[derive(Default)]
struct Playback {
    current: Option<&'static Glyph>,
    hovered: bool,
    start: Option<Instant>,
}

impl Playback {
    fn sample(&mut self, icon: &MotionIcon, now: Instant, reduced: bool) -> Option<f32> {
        let changed = self.current.is_some_and(|last| !std::ptr::eq(last, icon.glyph));
        if reduced {
            self.start = None;
        } else if changed {
            self.start = icon.toggle.then_some(now);
        } else if icon.hovered && !self.hovered && self.start.is_none() {
            self.start = Some(now + Duration::from_millis(HOVER_DELAY_MS));
        } else if !icon.hovered && self.start.is_some_and(|start| start > now) {
            self.start = None;
        }
        self.current = Some(icon.glyph);
        self.hovered = icon.hovered;
        let start = self.start?;
        let elapsed = now.saturating_duration_since(start);
        let duration = Duration::from_millis(icon.glyph.duration_ms);
        if elapsed >= duration {
            self.start = None;
            return None;
        }
        Some(elapsed.as_secs_f32() / duration.as_secs_f32())
    }
}

impl RenderOnce for MotionIcon {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let reduced = cx.reduce_motion() || !window.is_window_active();
        let progress = if self.hovered || self.toggle {
            let state = window.use_state(cx, |_, _| Playback::default());
            let now = cx.background_executor().now();
            state.update(cx, |state, _| state.sample(&self, now, reduced))
        } else {
            None
        };
        let rem = window.rem_size();
        let side = match self.size {
            Sizing::Relative(px) => super::super::rem(px).to_pixels(rem),
            Sizing::Button(size) => match size {
                Size::Size(px) => px,
                Size::XSmall => rem * 0.75,
                Size::Small => rem * 0.875,
                Size::Medium => rem,
                Size::Large => rem * 1.5,
            },
        };
        if progress.is_some() {
            window.request_animation_frame();
        }
        let Some(t) = progress.filter(|t| *t > 0.) else {
            return Icon::empty()
                .data(self.glyph.svg(self.bold).as_bytes())
                .size(side)
                .into_any_element();
        };
        frame(self.glyph, side, self.bold, t)
    }
}

pub fn frame(glyph: &'static Glyph, side: Pixels, bold: bool, t: f32) -> AnyElement {
    frame_with_icon(glyph, side, bold, t, None)
}

pub fn frame_with_icon(
    glyph: &'static Glyph,
    side: Pixels,
    bold: bool,
    t: f32,
    mut primary: Option<Icon>,
) -> AnyElement {
    div()
        .debug_selector(|| "motion-icon-layers".into())
        .relative()
        .flex_none()
        .size(side)
        .children(glyph.layers.iter().filter_map(|layer| {
            let pose = layer.pose(t);
            if pose.alpha <= 0. {
                return None;
            }
            let transform = Transformation::scale(size(pose.sx, pose.sy))
                .with_rotation(radians(pose.degrees.to_radians()))
                .with_translation(point(side * (pose.x / 24.), side * (pose.y / 24.)))
                .with_alpha(pose.alpha);
            Some(
                primary
                    .take()
                    .unwrap_or_else(|| Icon::empty().data(layer.svg(bold).as_bytes()))
                    .absolute()
                    .inset_0()
                    .size(side)
                    .transform(transform),
            )
        }))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn destination_artwork_and_actual_button_hover() {
        use gpui_kit::{Context, Modifiers, TestAppContext, TestDispatcher, component::Theme, px};
        for destination in ui_core::navigation::Destination::ALL {
            assert!(named(destination.icon()).is_some(), "{destination:?}");
        }
        struct Control;
        impl Render for Control {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div()
                    .size_full()
                    .p(px(10.))
                    .child(button(Button::new("test-icon"), IconName::Tv).size(px(40.)))
            }
        }
        let mut app = TestAppContext::build(TestDispatcher::new(0), None);
        app.update(|cx| {
            gpui_kit::init(cx);
            Theme::update(cx, |theme| crate::ui::motion::configure(&mut theme.motion));
        });
        let executor = app.executor();
        let (_, cx) = app.add_window_view(|_, _| Control);
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
        let draw = |cx: &mut gpui_kit::VisualTestContext, ms| {
            executor.advance_clock(Duration::from_millis(ms));
            cx.update(|window, cx| window.draw(cx).clear(cx));
            cx.debug_bounds("motion-icon-layers").is_some()
        };
        assert!(!draw(cx, 0));
        cx.simulate_mouse_move(point(px(20.), px(20.)), None, Modifiers::default());
        assert!(!draw(cx, 0));
        assert!(!draw(cx, 40));
        assert!(draw(cx, 100));
        cx.update(|_, cx| cx.set_reduce_motion(true));
        assert!(!draw(cx, 10));
        cx.simulate_mouse_move(point(px(90.), px(90.)), None, Modifiers::default());
        assert!(!draw(cx, 0));
        cx.simulate_mouse_move(point(px(20.), px(20.)), None, Modifiers::default());
        assert!(!draw(cx, 0));
        assert!(!draw(cx, 180));
    }

    #[test]
    fn hover_waits_once_and_reduction_cancels_without_replaying() {
        let mut icon = MotionIcon {
            glyph: &glyph::ANIME,
            size: Sizing::Button(Size::Medium),
            bold: false,
            hovered: true,
            toggle: false,
        };
        let mut state = Playback::default();
        let now = Instant::now();
        let at = |ms| now + Duration::from_millis(ms);
        assert_eq!(state.sample(&icon, now, false), Some(0.));
        icon.hovered = false;
        assert_eq!(state.sample(&icon, at(40), false), None);
        icon.hovered = true;
        assert_eq!(state.sample(&icon, at(60), false), Some(0.));
        assert_eq!(state.sample(&icon, at(310), false), Some(0.5));
        assert_eq!(state.sample(&icon, at(320), true), None);
        assert_eq!(state.sample(&icon, at(330), false), None);
        assert_eq!(state.sample(&icon, at(560), false), None);
        icon.toggle = true;
        icon.glyph = &glyph::PAUSE;
        assert_eq!(state.sample(&icon, at(600), true), None);
        assert_eq!(state.sample(&icon, at(620), false), None);
        icon.glyph = &glyph::PLAY;
        assert_eq!(state.sample(&icon, at(630), false), Some(0.));
        assert_eq!(state.sample(&icon, at(900), false), None);
        assert_eq!(state.sample(&icon, at(950), false), None);
    }
}
