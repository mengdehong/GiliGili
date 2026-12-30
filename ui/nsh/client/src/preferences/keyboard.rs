use ui_model::shortcuts::{self, Shortcut, ShortcutSpec, app};

const APP: [ShortcutSpec; 6] = [
    app::FIND,
    app::OPEN,
    app::REFRESH,
    app::SETTINGS,
    app::HELP,
    app::TOGGLE_SIDEBAR,
];

pub fn specs() -> impl Iterator<Item = ShortcutSpec> {
    APP.into_iter().chain(
        shortcuts::player_shortcuts()
            .filter(|&(key, _, _)| {
                matches!(
                    key,
                    Shortcut::Mute
                        | Shortcut::RateDown
                        | Shortcut::RateUp
                        | Shortcut::RateNormal
                        | Shortcut::SkipSegment
                        | Shortcut::Fullscreen
                        | Shortcut::PlayerSidebar
                        | Shortcut::Theater
                        | Shortcut::Like
                        | Shortcut::Coin
                        | Shortcut::Favorite
                        | Shortcut::ToggleOwnerFollow
                        | Shortcut::WatchLater
                        | Shortcut::ComposeDanmaku
                        | Shortcut::Lock
                        | Shortcut::Rotate
                        | Shortcut::Stats
                        | Shortcut::Repeat
                        | Shortcut::Quality
                        | Shortcut::Danmaku
                        | Shortcut::Captions
                        | Shortcut::VideoDetails
                        | Shortcut::OwnerProfile
                        | Shortcut::PreviousEpisode
                        | Shortcut::NextEpisode
                        | Shortcut::Pip
                        | Shortcut::AudioOnly
                        | Shortcut::CopyTimeLink
                )
            })
            .map(|(action, label, keys)| {
                if action == Shortcut::ComposeDanmaku {
                    (action, label, &["/"][..])
                } else if action == Shortcut::Like {
                    (action, "点赞", keys)
                } else {
                    (action, label, keys)
                }
            }),
    )
}

pub fn spec(action: Shortcut) -> Option<ShortcutSpec> {
    specs().find(|s| s.0 == action)
}

pub fn resolve(key: &str) -> Option<Shortcut> {
    let default = shortcuts::default_app(key).or_else(|| shortcuts::default_player(key))?;
    (default.primary_index().is_some() || spec(default).is_some_and(|s| s.2.contains(&key)))
        .then_some(default)
}

pub fn resolve_app(key: &str) -> Option<Shortcut> {
    resolve(key).filter(|action| {
        action.primary_index().is_some() || APP.iter().any(|spec| spec.0 == *action)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_specs_resolve_without_reserved_or_unsupported_chords() {
        for (action, _, defaults) in specs() {
            for key in defaults {
                assert_eq!(resolve(key), Some(action));
            }
        }
        for key in [
            "left", "right", "up", "down", "back", "toggle", "space", "enter", "s", "1", "M",
            "shift-x",
        ] {
            assert_eq!(resolve(key), None, "{key}");
            assert_eq!(resolve_app(key), None, "{key}");
        }
    }

    #[test]
    fn app_and_player_shortcut_contexts_stay_distinct() {
        assert_eq!(resolve("m"), Some(Shortcut::Mute));
        assert_eq!(resolve_app("m"), None);
        assert_eq!(resolve("b"), Some(Shortcut::PlayerSidebar));
        assert_eq!(resolve_app("b"), None);
        assert_eq!(resolve("secondary-b"), Some(Shortcut::ToggleSidebar));
        assert_eq!(resolve_app("secondary-b"), Some(Shortcut::ToggleSidebar));
        assert_eq!(resolve("/"), Some(Shortcut::ComposeDanmaku));
        assert_eq!(resolve("enter"), None);
        assert_eq!(resolve("secondary-3"), Some(Shortcut::ThirdPrimary));
        assert_eq!(resolve_app("secondary-3"), Some(Shortcut::ThirdPrimary));
        assert_eq!(resolve_app("secondary-f"), Some(Shortcut::Search));
        assert_eq!(resolve_app("shift-/"), Some(Shortcut::Help));
    }
}
