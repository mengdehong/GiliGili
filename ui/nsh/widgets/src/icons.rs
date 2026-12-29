#[rustfmt::skip]
#[path = "../../../../shared/ui-model/src/motion/glyph.rs"]
pub(crate) mod glyph;
#[path = "icon_motion.rs"]
mod motion;
pub(crate) use motion::IconMotion;

#[path = "brand.rs"]
mod brand;
pub use brand::{BRAND_MARK, Brand};

use nsh_core::{element::ImageSrc, prelude::*};

pub const REPOST: &str = include_str!("../../../../assets/icons/custom/repost.svg");
pub const SOCIAL: &str = include_str!("../../../../assets/icons/custom/social.svg");
pub const ASPECT: &str = include_str!("../../../../assets/icons/custom/aspect.svg");
pub const RESTART: &str = include_str!("../../../../assets/icons/custom/restart.svg");
pub const ROTATE: &str = include_str!("../../../../assets/icons/custom/rotate-screen.svg");
pub const PICTURE: &str = include_str!("../../../../assets/icons/custom/picture-in-picture.svg");
pub const COINS: &str = include_str!("../../../../assets/icons/custom/coin-single.svg");
pub const COINS_SOLID: &str = include_str!("../../../../assets/icons/custom/coin-single-solid.svg");
pub const COINS_DOUBLE: &str = include_str!("../../../../assets/icons/custom/coin-double.svg");
pub const COINS_DOUBLE_SOLID: &str =
    include_str!("../../../../assets/icons/custom/coin-double-solid.svg");
pub const DANMAKU_ON: &str = include_str!("../../../../assets/icons/custom/danmaku-on.svg");
pub const DANMAKU_OFF: &str = include_str!("../../../../assets/icons/custom/danmaku-off.svg");
pub const DANMAKU_SETTINGS: &str =
    include_str!("../../../../assets/icons/custom/danmaku-settings.svg");
pub const DANMAKU_SCROLL: &str = include_str!("../../../../assets/icons/custom/danmaku-scroll.svg");
pub const DANMAKU_TOP: &str = include_str!("../../../../assets/icons/custom/danmaku-top.svg");
pub const DANMAKU_BOTTOM: &str = include_str!("../../../../assets/icons/custom/danmaku-bottom.svg");
pub const WATCH_LATER: &str = include_str!("../../../../assets/icons/custom/watch-later.svg");
pub const HISTORY: &str = include_str!("../../../../assets/icons/custom/history.svg");

macro_rules! icons {
    ($($id:ident: $file:literal),* $(,)?) => {
        $(pub const $id:&str = include_str!(concat!("../../../../assets/icons/iconoir/", $file, ".svg"));)*
    };
}

icons!(
    INFO: "info-circle", THUMB: "thumbs-up", LIKED: "thumbs-up-solid", STAR: "star", STAR_SOLID: "star-solid", HEART: "heart", HEART_SOLID: "heart-solid", SHARE: "share-ios",
    COMMENT: "chat-bubble-empty", SCAN_LINE: "scan-qr-code", MEDAL: "medal", NOTES: "notes", QR_CODE: "qr-code", CPU: "cpu", NETWORK: "network-right",
    PLUS: "plus", CHEVRON_UP: "nav-arrow-up", CHEVRON_DOWN: "nav-arrow-down",
    TROPHY: "trophy", CALENDAR: "calendar", FLAME: "fire-flame",
    MEDIA_IMAGE: "media-image",
    HOME: "home-simple", SEARCH: "search", REFRESH: "refresh",
    BACK: "nav-arrow-left", CLOSE: "xmark", PLAY: "play", PLAY_SOLID: "play-solid", PAUSE: "pause-solid", BIG: "expand",
    SMALL: "collapse", CHAT: "chat-lines", CHAT_OFF: "chat-lines-off", SUBTITLE: "closed-captions-tag", EYE: "eye",
    BELL: "bell", SETTINGS: "settings", DOWNLOAD: "download", DOWNLOAD_SOLID: "download-solid", PROFILE: "user-circle",
    COPY: "copy", EDIT: "edit-pencil", COMPOSE: "page-edit", LOG_IN: "log-in", ERASE: "trash", DONE: "check",
    SAVE: "bookmark", SAVE_SOLID: "bookmark-solid", LIST: "list", SHIELD: "shield",
    SOUND: "sound-high", MUTE: "sound-off", HEADSET: "headset", AIRPLAY: "airplay", HD_DISPLAY: "hd-display", TIMER: "timer",
    SUN: "sun-light", CHECK_CIRCLE: "check-circle", WARNING_CIRCLE: "warning-circle",
    ACTIVITY: "activity", BROADCAST: "antenna-signal", ANIME: "tv", FILM: "cinema-old",
    LIVE: "antenna-signal", FILTER: "filter-list", STATS: "stats-report", CLOCK: "clock",
    NEXT: "skip-next", PREV: "skip-prev",
    MOVE_UP: "arrow-up", MOVE_DOWN: "arrow-down", HIDDEN: "eye-closed",
    SKIP: "forward-15-seconds", REWIND: "backward-15-seconds",
    CHEVRON_RIGHT: "nav-arrow-right", MORE_HORIZ: "more-horiz", MORE_VERT: "more-vert",
    REPEAT: "repeat", FRAME: "frame", CAMERA: "camera", MICROPHONE: "microphone", EMOJI: "emoji-satisfied",
    PANEL_RIGHT: "layout-right", MAXIMIZE: "maximize", VIEW_GRID: "view-grid", MENU: "menu",
    MEDIA_VIDEO: "media-video",
    LINK: "link", PLAYLIST: "playlist-play", DISLIKE: "thumbs-down", DISLIKE_SOLID: "thumbs-down-solid", FUNNEL: "filter",
    BLOCK: "prohibition", FOLDER: "folder", FLAG: "white-flag", KEYWORD: "text",
    UNDO: "undo-action", REVERSE: "sort-up", WIFI: "wifi", SHUFFLE: "shuffle", CHECKBOX: "check-square",
    SEND: "send-diagonal", EXTERNAL: "open-new-window", REMOVE: "minus",
);

/// Closed padlock glyph for control-lock active state.
pub const LOCK: &str = include_str!("../../../../assets/icons/custom/lock.svg");
/// Open padlock glyph for unlocked control state.
pub const UNLOCK: &str = include_str!("../../../../assets/icons/custom/unlock.svg");
/// Speedometer playback-rate glyph (distinct from `clock.svg` sleep timer).
pub const SPEED: &str = include_str!("../../../../assets/icons/custom/speed.svg");
pub const MORE: &str = include_str!("../../../../assets/icons/custom/more.svg");

pub fn triple_icon() -> &'static str {
    glyph::TRIPLE.svg(false)
}

pub(crate) fn artwork(source: &str) -> Option<&'static glyph::Glyph> {
    glyph::lookup(source).or_else(|| {
        [&glyph::TRIPLE, &glyph::FOLLOW]
            .into_iter()
            .find(|g| g.svg(false) == source)
    })
}

pub fn icon(
    source: &'static str,
    size: f32,
    tint: impl Fn() -> Rgba + 'static,
) -> impl IntoElement {
    icon_inner(source, size, tint.into_reactive())
}

pub fn icon_bold(
    source: &'static str,
    size: f32,
    tint: impl Fn() -> Rgba + 'static,
) -> impl IntoElement {
    let bold = source.replace(r#"stroke-width="1.5""#, r#"stroke-width="2""#);
    svg(ImageSrc::svg_markup(&bold))
        .size(px(size))
        .flex_none()
        .text_color(tint.into_reactive())
}

fn icon_inner(source: &'static str, size: f32, tint: Reactive<AdaptiveColor>) -> impl IntoElement {
    svg(ImageSrc::svg_markup(source))
        .size(px(size))
        .flex_none()
        .text_color(tint)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ToggleMotion {
    #[default]
    None,
    Pulse,
    RejectShake,
}

pub fn rotating_chevron(
    expanded: impl Fn() -> bool + Copy + 'static,
    size: f32,
    tint: impl Fn() -> Rgba + 'static,
) -> impl IntoElement {
    let initial = expanded();
    let angle = animated_value(if initial { 180. } else { 0. });
    let previous = stored(initial);
    effect(move || {
        let now = expanded();
        if now == previous.replace(now) {
            return;
        }
        let target = if now { 180. } else { 0. };
        if reduce_motion() {
            angle.set(target);
        } else {
            let _ = Animation::timing(
                &angle,
                target,
                Timing::new(crate::tokens::motion::CHEVRON_TURN_MS, Easing::EaseOut),
            )
            .start();
        }
    });
    view()
        .size(px(size))
        .flex_none()
        .items_center()
        .justify_center()
        .bind_rotate(&angle)
        .child(icon(CHEVRON_DOWN, size, tint))
}

pub fn pop_icon(
    glyph: impl Fn() -> &'static str + Copy + 'static,
    active: impl Fn() -> bool + Copy + 'static,
    size: f32,
    tint: impl Fn() -> Rgba + Copy + 'static,
) -> impl IntoElement {
    let scale = animated_value(1.);
    let previous = stored(untracked(active));
    let pop = Animation::sequence([
        Animation::timing(
            &scale,
            crate::tokens::motion::CONFIRM_POP_PEAK_SCALE,
            Timing::new(crate::tokens::motion::CONFIRM_POP_UP_MS, Easing::EaseOut),
        ),
        Animation::timing(
            &scale,
            1.0,
            Timing::new(
                crate::tokens::motion::CONFIRM_POP_SETTLE_MS,
                Easing::EaseInOut,
            ),
        ),
    ]);
    effect(move || {
        let now = active();
        let was = previous.replace(now);
        if reduce_motion() {
            pop.stop();
            scale.set(1.);
        } else if now && !was {
            scale.set(crate::tokens::motion::CONFIRM_POP_START_SCALE);
            let _ = pop.start();
        }
    });
    view()
        .size(px(size))
        .flex_none()
        .items_center()
        .justify_center()
        .bind_scale(&scale)
        .child(dynamic(move || icon(glyph(), size, tint)))
}

pub fn toggle_icon(
    glyph: impl Fn() -> &'static str + Copy + 'static,
    motion: impl Fn() -> ToggleMotion + Copy + 'static,
    size: f32,
    tint: impl Fn() -> Rgba + Copy + 'static,
) -> impl IntoElement {
    toggle(IconMotion::new(), glyph, motion, size, tint)
}

pub(crate) fn toggle(
    animation: IconMotion,
    glyph: impl Fn() -> &'static str + Copy + 'static,
    motion: impl Fn() -> ToggleMotion + Copy + 'static,
    size: f32,
    tint: impl Fn() -> Rgba + Copy + 'static,
) -> impl IntoElement {
    let scale = animated_value(1.);
    let shift = animated_value(0.);
    let previous = stored(untracked(glyph));
    let pulse = Animation::sequence([
        Animation::timing(
            &scale,
            crate::tokens::motion::TOGGLE_PULSE_PEAK_SCALE,
            Timing::new(crate::tokens::motion::TOGGLE_PULSE_UP_MS, Easing::EaseOut),
        ),
        Animation::timing(
            &scale,
            1.0,
            Timing::new(
                crate::tokens::motion::TOGGLE_PULSE_SETTLE_MS,
                Easing::EaseInOut,
            ),
        ),
    ]);
    let step = crate::tokens::motion::REJECT_SHAKE_STEP_MS;
    let dx = crate::tokens::motion::REJECT_SHAKE_PX;
    let shake = Animation::sequence([
        Animation::timing(&shift, -dx, Timing::new(step, Easing::EaseOut)),
        Animation::timing(&shift, dx, Timing::new(step, Easing::EaseInOut)),
        Animation::timing(&shift, -dx * 0.48, Timing::new(step, Easing::EaseInOut)),
        Animation::timing(&shift, 0., Timing::new(step, Easing::EaseOut)),
    ]);
    effect(move || {
        let now = glyph();
        let was = previous.replace(now);
        if reduce_motion() {
            pulse.stop();
            shake.stop();
            scale.set(1.);
            shift.set(0.);
            return;
        }
        if now == was {
            return;
        }
        if motion() != ToggleMotion::None && glyph::lookup(now).is_some() {
            animation.activate();
            return;
        }
        match motion() {
            ToggleMotion::None => {}
            ToggleMotion::Pulse => {
                scale.set(crate::tokens::motion::TOGGLE_PULSE_START_SCALE);
                let _ = pulse.start();
            }
            ToggleMotion::RejectShake => {
                shift.set(0.);
                let _ = shake.start();
            }
        }
    });
    view()
        .size(px(size))
        .flex_none()
        .items_center()
        .justify_center()
        .bind_scale(&scale)
        .bind_translate_x(&shift)
        .child(dynamic(move || animation.icon(glyph(), size, false, tint)))
}
