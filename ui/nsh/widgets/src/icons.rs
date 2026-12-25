use nsh_core::{element::ImageSrc, prelude::*};

pub const PAUSE: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="currentColor"><path d="M6 5h4v14H6zM14 5h4v14h-4z"/></svg>"#;
pub const SOCIAL: &str = include_str!("../../../../assets/icons/custom/social.svg");
pub const ASPECT: &str = include_str!("../../../../assets/icons/custom/aspect.svg");
pub const ROTATE: &str = include_str!("../../../../assets/icons/custom/rotate-screen.svg");
pub const PICTURE: &str = include_str!("../../../../assets/icons/custom/picture-in-picture.svg");

macro_rules! icons {
    ($($id:ident: $file:literal),* $(,)?) => {
        $(pub const $id:&str = include_str!(concat!("../../../../assets/icons/iconoir/", $file, ".svg"));)*
    };
}

icons!(
    INFO: "info-circle", THUMB: "thumbs-up", COINS: "coins", STAR: "star", SHARE: "share-android",
    PLUS: "plus", CHEVRON_UP: "nav-arrow-up", CHEVRON_DOWN: "nav-arrow-down",
    TROPHY: "trophy", CALENDAR: "calendar", FLAME: "fire-flame",
    MEDIA_IMAGE: "media-image",
    HOME: "home-simple", HISTORY: "clock-rotate-right", SEARCH: "search", REFRESH: "refresh",
    BACK: "nav-arrow-left", CLOSE: "xmark", PLAY: "play", BIG: "expand",
    SMALL: "collapse", CHAT: "chat-lines", CHAT_OFF: "chat-lines-off", SUBTITLE: "closed-captions-tag", EYE: "eye",
    BELL: "bell", SETTINGS: "settings", DOWNLOAD: "download", PROFILE: "user-circle",
    COPY: "copy", EDIT: "edit-pencil", ERASE: "trash", DONE: "check",
    SAVE: "bookmark", LIST: "list", SHIELD: "shield",
    SOUND: "sound-high", MUTE: "sound-off",
    ACTIVITY: "activity", BROADCAST: "antenna-signal", ANIME: "tv", FILM: "cinema-old",
    LIVE: "tv", FILTER: "filter-list", STATS: "stats-report", CLOCK: "clock",
    NEXT: "skip-next", PREV: "skip-prev",
    MOVE_UP: "arrow-up", MOVE_DOWN: "arrow-down", HIDDEN: "eye-closed",
    SKIP: "forward-15-seconds", REWIND: "backward-15-seconds",
    CHEVRON_RIGHT: "nav-arrow-right", MORE_HORIZ: "more-horiz", MORE_VERT: "more-vert",
    REPEAT: "repeat", FRAME: "frame",
);

/// Closed padlock glyph for control-lock active state.
pub const LOCK: &str = include_str!("../../../../assets/icons/custom/lock.svg");
/// Open padlock glyph for unlocked control state.
pub const UNLOCK: &str = include_str!("../../../../assets/icons/custom/unlock.svg");
/// Speedometer playback-rate glyph (distinct from `clock.svg` sleep timer).
pub const SPEED: &str = include_str!("../../../../assets/icons/custom/speed.svg");
pub const BRAND_MARK: &str = include_str!("../../../../assets/brand/mark.svg");
pub const MORE: &str = include_str!("../../../../assets/icons/custom/more.svg");

pub fn icon(
    source: &'static str,
    size: f32,
    tint: impl Fn() -> Rgba + 'static,
) -> impl IntoElement {
    svg(ImageSrc::svg_markup(source))
        .size(px(size))
        .flex_none()
        .text_color(tint)
}
