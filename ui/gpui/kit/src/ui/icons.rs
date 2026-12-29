#[path = "icon_motion.rs"]
pub mod motion;

use std::{borrow::Cow, f32::consts::PI, time::Duration};

use gpui_kit::{
    Animation, AnimationExt, App, AssetSource, ElementId, IntoElement, Pixels, RenderOnce, Result,
    SharedString, Styled, Transformation, Window,
    assets::IconName,
    component::{Icon, set_icon_resolver},
    div, point, ParentElement, px, radians, rgb, size,
};

use ui_core::motion::brand;
use ui_core::space::levels;

const SIDEBAR_PREFIX: &str = "sidebar/";
pub const RATING_STAR: &str = "rating-star.svg";
pub const RATING_SPARKLE: &str = "rating-sparkle.svg";

macro_rules! icons {
    ($($name:literal => $asset:literal),+ $(,)?) => {
        const ICONS: &[(&str, &[u8])] = &[
            $(($name, include_bytes!(concat!("../../../../../assets/icons/iconoir/", $asset, ".svg"))),)+
        ];
    };
}

macro_rules! custom_icons {
    ($($name:literal => $asset:literal),+ $(,)?) => {
        const CUSTOM_ICONS: &[(&str, &[u8])] = &[
            $(($name, include_bytes!(concat!("../../../../../assets/icons/custom/", $asset, ".svg"))),)+
        ];
    };
}

custom_icons! {
    "aspect" => "aspect",
    "captions" => "danmaku-on",
    "coin-double" => "coin-double",
    "coin-double-solid" => "coin-double-solid",
    "coin-single" => "coin-single",
    "coin-single-solid" => "coin-single-solid",
    "danmaku-bottom" => "danmaku-bottom",
    "danmaku-off" => "danmaku-off",
    "danmaku-on" => "danmaku-on",
    "danmaku-scroll" => "danmaku-scroll",
    "danmaku-settings" => "danmaku-settings",
    "danmaku-top" => "danmaku-top",
    "image-down" => "image-down",
    "lock" => "lock",
    "lock-open" => "unlock",
    "picture-in-picture" => "picture-in-picture",
    "repeat-2" => "repost",
    "restart" => "restart",
    "rotate-ccw" => "restart",
    "rotate-ccw-clock" => "history",
    "rotate-screen" => "rotate-screen",
    "speed" => "speed",
    "square-play" => "watch-later",
    "unlock" => "unlock",
}

icons! {
    "a-large-small" => "text-size",
    "activity" => "activity",
    "airplay" => "airplay",
    "antenna" => "antenna-signal",
    "arrow-down" => "arrow-down",
    "arrow-left" => "arrow-left",
    "arrow-right" => "arrow-right",
    "arrow-up" => "arrow-up",
    "arrow-up-down" => "data-transfer-both",
    "asterisk" => "asterisk",
    "at-sign" => "at-sign",
    "ban" => "prohibition",
    "battery" => "battery-empty",
    "battery-charging" => "battery-charging",
    "battery-full" => "battery-full",
    "battery-low" => "battery-25",
    "battery-medium" => "battery-50",
    "battery-warning" => "battery-warning",
    "bell" => "bell",
    "bell-off" => "bell-off",
    "book-open" => "open-book",
    "bookmark" => "bookmark",
    "bookmark-solid" => "bookmark-solid",
    "bot" => "info-circle",
    "building-2" => "building",
    "calendar" => "calendar",
    "camera" => "camera",
    "case-sensitive" => "text",
    "chart-pie" => "stats-report",
    "chat-lines" => "chat-lines",
    "chat-lines-off" => "chat-lines-off",
    "check" => "check",
    "check-check" => "double-check",
    "check-circle" => "check-circle",
    "chevron-down" => "nav-arrow-down",
    "chevron-left" => "nav-arrow-left",
    "chevron-right" => "nav-arrow-right",
    "chevron-up" => "nav-arrow-up",
    "chevrons-up-down" => "expand",
    "circle" => "circle",
    "circle-alert" => "warning-circle",
    "circle-check" => "check-circle",
    "circle-help" => "help-circle",
    "circle-play" => "play",
    "circle-user" => "user-circle",
    "circle-x" => "xmark-circle",
    "clapperboard" => "cinema-old",
    "clipboard" => "paste-clipboard",
    "clock" => "clock",
    "clock-rotate-right" => "clock-rotate-right",
    "close" => "xmark",
    "closed-captions-tag" => "closed-captions-tag",
    "coins" => "coins",
    "coins-solid" => "coins-solid",
    "collapse" => "collapse",
    "copy" => "copy",
    "cpu" => "cpu",
    "dash" => "minus",
    "delete" => "erase",
    "download" => "download",
    "download-solid" => "download-solid",
    "ellipsis" => "more-horiz",
    "ellipsis-vertical" => "more-vert",
    "emoji-satisfied" => "emoji-satisfied",
    "expand" => "expand",
    "external-link" => "open-new-window",
    "eye" => "eye",
    "eye-off" => "eye-closed",
    "face-slightly-smiling" => "emoji-satisfied",
    "file" => "page",
    "file-text" => "page-edit",
    "fire-flame" => "fire-flame",
    "flag" => "white-flag",
    "flash" => "flash",
    "folder" => "folder",
    "folder-closed" => "folder",
    "folder-cog" => "folder-settings",
    "folder-open" => "folder",
    "frame" => "frame",
    "funnel" => "filter",
    "gallery-vertical-end" => "view-structure-down",
    "github" => "github",
    "globe" => "globe",
    "hard-drive" => "hard-drive",
    "hash" => "hashtag",
    "hd-display" => "hd-display",
    "headset" => "headset",
    "heart" => "heart",
    "heart-off" => "heart",
    "heart-solid" => "heart-solid",
    "home-simple" => "home-simple",
    "house" => "home-simple",
    "image" => "media-image",
    "inbox" => "mail-in",
    "info" => "info-circle",
    "info-circle" => "info-circle",
    "inspector" => "developer",
    "key-command" => "key-command",
    "layout-dashboard" => "view-grid",
    "link" => "link",
    "link-2" => "link",
    "list-video" => "playlist-play",
    "loader" => "refresh",
    "loader-circle" => "refresh",
    "log-in" => "log-in",
    "map" => "map",
    "maximize" => "expand",
    "maximize-2" => "expand",
    "medal" => "medal",
    "media-video" => "media-video",
    "memory-stick" => "cpu-warning",
    "menu" => "menu",
    "menu-scale" => "menu-scale",
    "message-circle" => "chat-bubble-empty",
    "message-square" => "chat-lines",
    "messages-square" => "chat-bubble",
    "mic" => "microphone",
    "minimize" => "collapse",
    "minus" => "minus",
    "moon" => "half-moon",
    "more-horiz" => "more-horiz",
    "nav-arrow-down" => "nav-arrow-down",
    "network" => "network-right",
    "palette" => "palette",
    "panel-bottom" => "view-structure-down",
    "panel-bottom-open" => "view-structure-down",
    "panel-left" => "layout-left",
    "panel-left-close" => "layout-left",
    "panel-left-open" => "layout-left",
    "panel-right" => "layout-right",
    "panel-right-close" => "layout-right",
    "panel-right-open" => "layout-right",
    "pause" => "pause-solid",
    "pencil" => "edit-pencil",
    "pin" => "pin",
    "pin-off" => "pin-slash",
    "play" => "play-solid",
    "play-outline" => "play",
    "plus" => "plus",
    "qr-code" => "qr-code",
    "radio" => "antenna-signal",
    "redo" => "redo-action",
    "redo-2" => "redo-action",
    "refresh" => "refresh",
    "refresh-cw" => "refresh",
    "repeat" => "repeat",
    "replace" => "switch-off",
    "resize-corner" => "expand",
    "rotate-cw" => "refresh",
    "scan-line" => "scan-qr-code",
    "search" => "search",
    "send" => "send-diagonal",
    "settings" => "settings",
    "settings-2" => "settings",
    "share-ios" => "share-ios",
    "share-ios-solid" => "share-ios-solid",
    "shield" => "shield",
    "shield-off" => "shield-xmark",
    "skip-next" => "skip-next",
    "skip-prev" => "skip-prev",
    "sliders-horizontal" => "filter-list",
    "sort-ascending" => "sort-up",
    "sort-descending" => "sort-down",
    "sound-high" => "sound-high",
    "sound-off" => "sound-off",
    "square" => "square",
    "square-check-big" => "check-square",
    "square-pen" => "edit-pencil",
    "square-terminal" => "terminal",
    "star" => "star",
    "star-fill" => "star-solid",
    "star-off" => "star",
    "step-back" => "skip-prev",
    "step-forward" => "skip-next",
    "sticky-note" => "notes",
    "subtitles" => "closed-captions-tag",
    "sun" => "sun-light",
    "thumbs-down" => "thumbs-down",
    "thumbs-down-solid" => "thumbs-down-solid",
    "thumbs-up" => "thumbs-up",
    "thumbs-up-solid" => "thumbs-up-solid",
    "timer" => "timer",
    "trash" => "trash",
    "triangle-alert" => "warning-triangle",
    "tv" => "tv",
    "undo" => "undo-action",
    "undo-2" => "undo-action",
    "user" => "user",
    "user-circle" => "user-circle",
    "users" => "group",
    "video-camera" => "video-camera",
    "volume-2" => "sound-high",
    "volume-x" => "sound-off",
    "warning-circle" => "warning-circle",
    "window-close" => "xmark",
    "window-maximize" => "square",
    "window-minimize" => "minus",
    "window-restore" => "copy",
    "x" => "xmark",
    "xmark" => "xmark",
}

#[derive(IntoElement)]
pub struct BrandBadge;

impl RenderOnce for BrandBadge {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        let side = window.rem_size() * 2.;
        let mark = side * (brand::MARK_SIZE / brand::BADGE_SIZE);
        let layer =
            |svg: &str, color| Icon::empty().data(svg.as_bytes()).size(mark).text_color(rgb(color));
        let edge = layer(brand::EDGE, brand::BLUE).with_animation(
            "brand-edge",
            Animation::new(Duration::from_millis(brand::DURATION_MS)),
            move |icon, phase| {
                let x = brand::edge_offset(phase, f32::from(mark));
                icon.transform(Transformation::default().with_translation(point(px(x), px(0.))))
            },
        );
        div()
            .size(side)
            .flex_none()
            .rounded(side * 0.25)
            .bg(rgb(brand::PLATE))
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .relative()
                    .size(mark)
                    .flex_none()
                    .child(edge)
                    .child(layer(brand::MARK, brand::INK).absolute().inset_0()),
            )
    }
}

pub struct Icons;

impl AssetSource for Icons {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if path.starts_with("levels/") {
            return Ok(levels::all()
                .find(|badge| badge.path == path)
                .map(|badge| Cow::Borrowed(badge.svg.as_bytes())));
        }
        let asset: Option<&'static [u8]> = match path {
            RATING_STAR => Some(include_bytes!("../../assets/rating-star.svg")),
            RATING_SPARKLE => Some(include_bytes!("../../assets/rating-sparkle.svg")),
            _ => None,
        };
        if let Some(bytes) = asset {
            return Ok(Some(Cow::Borrowed(bytes)));
        }
        if let Some(name) = path
            .strip_prefix(SIDEBAR_PREFIX)
            .and_then(|path| path.strip_prefix("icons/"))
        {
            let Some(bytes) = icon(name) else {
                return Ok(None);
            };
            let svg = std::str::from_utf8(bytes)?;
            return Ok(Some(Cow::Owned(ui_core::design::sidebar_icon(svg).into_bytes())));
        }
        if let Some(name) = path.strip_prefix("iconoir/").or_else(|| path.strip_prefix("icons/")) {
            if name == "LICENSE" {
                return Ok(Some(Cow::Borrowed(include_bytes!(
                    "../../../../../assets/icons/iconoir/LICENSE"
                ))));
            }
            if let Some(bytes) = icon(name) {
                return Ok(Some(Cow::Borrowed(bytes)));
            }
        }
        Ok(None)
    }

    fn list(&self, prefix: &str) -> Result<Vec<SharedString>> {
        if prefix.starts_with("levels") {
            return Ok(levels::all()
                .filter(|badge| badge.path.starts_with(prefix))
                .map(|badge| badge.path.into())
                .collect());
        }
        if prefix.starts_with("iconoir") {
            return Ok(ICONS
                .iter()
                .chain(CUSTOM_ICONS.iter())
                .map(|(name, _)| format!("iconoir/{name}.svg"))
                .filter(|name| name.starts_with(prefix))
                .map(Into::into)
                .collect());
        }
        Ok(Vec::new())
    }
}

pub fn menu_icon(name: IconName) -> Icon {
    use gpui_kit::Styled;
    Icon::new(name).size(super::rem(16.)).mr_1()
}

pub fn sidebar_icon(name: IconName) -> Icon {
    Icon::default().path(format!("{SIDEBAR_PREFIX}{}", name.path()))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ChevronTransition {
    from: bool,
    open: bool,
    generation: u64,
}

impl ChevronTransition {
    fn new(open: bool) -> Self {
        Self { from: open, open, generation: 0 }
    }

    fn advance(&mut self, open: bool, reduce_motion: bool) -> Self {
        if self.open != open {
            self.from = self.open;
            self.open = open;
            if reduce_motion {
                self.generation = 0;
            } else {
                self.generation = self.generation.wrapping_add(1).max(1);
            }
        }
        *self
    }
}

#[derive(IntoElement)]
pub struct RotatingChevron {
    id: ElementId,
    open: bool,
    size: Pixels,
}

pub fn rotating_chevron(id: impl Into<ElementId>, open: bool, size: Pixels) -> RotatingChevron {
    RotatingChevron { id: id.into(), open, size }
}

impl RenderOnce for RotatingChevron {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let open = self.open;
        let state = window
            .use_keyed_state((self.id.clone(), "icon-chevron"), cx, |_, _| ChevronTransition::new(open));
        let reduce = cx.reduce_motion();
        let transition = state.update(cx, |state, _| state.advance(open, reduce));
        let base = Icon::new(IconName::ChevronDown).size(self.size);
        if transition.generation == 0 || reduce {
            return base.rotate(radians(if open { PI } else { 0. })).into_any_element();
        }
        let from = transition.from;
        base.with_animation(
            (self.id, format!("icon-chevron-{}", transition.generation)),
            Animation::new(Duration::from_millis(ui_core::motion::CHEVRON_TURN_MS)),
            move |icon, t| {
                icon.rotate(radians(ui_core::motion::chevron_degrees(from, open, t).to_radians()))
            },
        )
        .into_any_element()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum IconEffect {
    None,
    Pulse,
    ConfirmPop,
    RejectShake,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum MotionRule {
    PulseOnChange,
    ConfirmOnTrue,
    Toggle { reject_when: bool },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct IconTransition {
    key: u64,
    effect: IconEffect,
    generation: u64,
}

impl IconTransition {
    fn new(key: u64) -> Self {
        Self { key, effect: IconEffect::None, generation: 0 }
    }

    fn advance(&mut self, key: u64, rule: MotionRule, reduce_motion: bool) -> Self {
        if self.key != key {
            let previous = self.key;
            self.key = key;
            let effect = if reduce_motion {
                IconEffect::None
            } else {
                match rule {
                    MotionRule::PulseOnChange => IconEffect::Pulse,
                    MotionRule::ConfirmOnTrue => {
                        if previous == 0 && key == 1 {
                            IconEffect::ConfirmPop
                        } else {
                            IconEffect::None
                        }
                    }
                    MotionRule::Toggle { reject_when } => {
                        if (key == 1) == reject_when {
                            IconEffect::RejectShake
                        } else {
                            IconEffect::Pulse
                        }
                    }
                }
            };
            self.effect = effect;
            if effect != IconEffect::None {
                self.generation = self.generation.wrapping_add(1).max(1);
            }
        }
        *self
    }
}

#[derive(IntoElement)]
pub struct AnimatedIcon {
    id: ElementId,
    key: u64,
    rule: MotionRule,
    icon: Icon,
}

pub fn pulse_on_change(id: impl Into<ElementId>, key: u64, icon: Icon) -> AnimatedIcon {
    AnimatedIcon {
        id: id.into(),
        key,
        rule: MotionRule::PulseOnChange,
        icon,
    }
}

pub fn confirm_pop(id: impl Into<ElementId>, confirmed: bool, icon: Icon) -> AnimatedIcon {
    AnimatedIcon {
        id: id.into(),
        key: u64::from(confirmed),
        rule: MotionRule::ConfirmOnTrue,
        icon,
    }
}

pub fn toggle_motion(
    id: impl Into<ElementId>,
    state: bool,
    reject_when: bool,
    icon: Icon,
) -> AnimatedIcon {
    AnimatedIcon {
        id: id.into(),
        key: u64::from(state),
        rule: MotionRule::Toggle { reject_when },
        icon,
    }
}

impl RenderOnce for AnimatedIcon {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let key = self.key;
        let rule = self.rule;
        let state = window
            .use_keyed_state((self.id.clone(), "icon-motion"), cx, |_, _| IconTransition::new(key));
        let reduce = cx.reduce_motion();
        let transition = state.update(cx, |state, _| state.advance(key, rule, reduce));
        if reduce || transition.generation == 0 || transition.effect == IconEffect::None {
            return self.icon.into_any_element();
        }
        let effect = transition.effect;
        let duration = Duration::from_millis(match effect {
            IconEffect::None => 0,
            IconEffect::Pulse => ui_core::motion::TOGGLE_PULSE_MS,
            IconEffect::ConfirmPop => ui_core::motion::CONFIRM_POP_MS,
            IconEffect::RejectShake => ui_core::motion::REJECT_SHAKE_MS,
        });
        self.icon
            .with_animation(
                (self.id, format!("icon-motion-{}", transition.generation)),
                Animation::new(duration),
                move |icon, t| {
                    let transform = match effect {
                        IconEffect::None => Transformation::default(),
                        IconEffect::Pulse => {
                            let s = ui_core::motion::toggle_pulse_scale(t);
                            Transformation::default().with_scaling(size(s, s))
                        }
                        IconEffect::ConfirmPop => {
                            let s = ui_core::motion::confirm_pop_scale(t);
                            Transformation::default().with_scaling(size(s, s))
                        }
                        IconEffect::RejectShake => {
                            let x = ui_core::motion::reject_shake_px(t);
                            Transformation::default().with_translation(point(px(x), px(0.)))
                        }
                    };
                    icon.transform(transform)
                },
            )
            .into_any_element()
    }
}

fn icon(name: &str) -> Option<&'static [u8]> {
    let name = name.strip_suffix(".svg")?;
    if let Ok(index) = ICONS.binary_search_by_key(&name, |(name, _)| *name) {
        return Some(ICONS[index].1);
    }
    let index = CUSTOM_ICONS.binary_search_by_key(&name, |(name, _)| *name).ok()?;
    Some(CUSTOM_ICONS[index].1)
}

pub fn install(cx: &mut App) {
    set_icon_resolver(cx, |path, _| {
        let name = path.strip_prefix("icons/")?;
        icon(name)?;
        Some(format!("iconoir/{name}").into())
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_every_embedded_icon() {
        assert!(ICONS.windows(2).all(|pair| pair[0].0 < pair[1].0));
        for icon in [
            IconName::ArrowUpDown,
            IconName::BellOff,
            IconName::CheckCheck,
            IconName::Circle,
            IconName::Clipboard,
            IconName::FaceSlightlySmiling,
            IconName::FolderCog,
            IconName::Hash,
            IconName::Image,
            IconName::ImageDown,
            IconName::Link2,
            IconName::Lock,
            IconName::LockOpen,
            IconName::Maximize2,
            IconName::Medal,
            IconName::MessageCircle,
            IconName::Pin,
            IconName::PinOff,
            IconName::QrCode,
            IconName::Repeat2,
            IconName::RotateCcw,
            IconName::ScanLine,
            IconName::ShieldOff,
            IconName::StickyNote,
        ] {
            let path = icon.path();
            assert!(Icons.load(&path).unwrap().is_some(), "{path}");
        }
        assert!(CUSTOM_ICONS.windows(2).all(|pair| pair[0].0 < pair[1].0));
        for &(name, bytes) in ICONS.iter().chain(CUSTOM_ICONS.iter()) {
            let path = format!("iconoir/{name}.svg");
            assert_eq!(Icons.load(&path).unwrap().as_deref(), Some(bytes), "{path}");
        }
    }

    #[test]
    fn primary_navigation_icons_use_distinct_bold_sidebar_assets() {
        use ui_core::navigation::Destination;

        for (destination, svg) in [
            (
                Destination::Home,
                include_str!("../../../../../assets/icons/iconoir/home-simple.svg"),
            ),
            (
                Destination::Dynamics,
                include_str!("../../../../../assets/icons/iconoir/activity.svg"),
            ),
            (
                Destination::Live,
                include_str!("../../../../../assets/icons/iconoir/antenna-signal.svg"),
            ),
            (Destination::Anime, include_str!("../../../../../assets/icons/iconoir/tv.svg")),
            (
                Destination::Film,
                include_str!("../../../../../assets/icons/iconoir/cinema-old.svg"),
            ),
        ] {
            let path = format!("{SIDEBAR_PREFIX}{}", destination.icon().path());
            let expected = svg.replace(r#"stroke-width="1.5""#, r#"stroke-width="2""#);
            assert_eq!(Icons.load(&path).unwrap().as_deref(), Some(expected.as_bytes()),);
        }
    }

    #[test]
    fn icon_motion_only_animates_on_transition_and_respects_reduced_motion() {
        use gpui_kit::{Context, TestAppContext, TestDispatcher, div, prelude::*};

        let mut chevron = ChevronTransition::new(false);
        assert_eq!(chevron.advance(false, false).generation, 0);
        assert_eq!(
            chevron.advance(true, false),
            ChevronTransition { from: false, open: true, generation: 1 }
        );
        assert_eq!(
            chevron.advance(false, true),
            ChevronTransition { from: true, open: false, generation: 0 }
        );

        let mut confirm = IconTransition::new(0);
        assert_eq!(confirm.advance(0, MotionRule::ConfirmOnTrue, false).generation, 0);
        assert_eq!(
            confirm.advance(1, MotionRule::ConfirmOnTrue, false).effect,
            IconEffect::ConfirmPop
        );
        assert_eq!(confirm.advance(0, MotionRule::ConfirmOnTrue, false).effect, IconEffect::None);

        let mut mute = IconTransition::new(0);
        let rule = MotionRule::Toggle { reject_when: true };
        assert_eq!(mute.advance(1, rule, false).effect, IconEffect::RejectShake);
        assert_eq!(mute.advance(0, rule, false).effect, IconEffect::Pulse);
        assert_eq!(mute.advance(1, rule, true).effect, IconEffect::None);

        struct Fixture {
            open: bool,
            confirmed: bool,
            muted: bool,
        }

        impl Render for Fixture {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div()
                    .child(rotating_chevron("test-chevron", self.open, px(14.)))
                    .child(confirm_pop("test-confirm", self.confirmed, Icon::new(IconName::Check)))
                    .child(toggle_motion(
                        "test-mute",
                        self.muted,
                        true,
                        Icon::new(if self.muted {
                            IconName::VolumeX
                        } else {
                            IconName::Volume2
                        }),
                    ))
            }
        }

        let mut app = TestAppContext::build(TestDispatcher::new(0), None);
        app.update(gpui_kit::init);
        let (view, cx) =
            app.add_window_view(|_, _| Fixture { open: false, confirmed: false, muted: false });
        let draw = |cx: &mut gpui_kit::VisualTestContext| {
            cx.update(|window, cx| {
                window.draw(cx).clear(cx);
            });
        };
        draw(cx);
        cx.update(|_, cx| {
            view.update(cx, |v, cx| {
                v.open = true;
                v.confirmed = true;
                v.muted = true;
                cx.notify();
            });
        });
        draw(cx);
        cx.update(|_, cx| {
            cx.set_reduce_motion(true);
            view.update(cx, |v, cx| {
                v.open = false;
                v.muted = false;
                cx.notify();
            });
        });
        draw(cx);
    }
}
