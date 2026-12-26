use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use ui_model::shortcuts::{self, Shortcut, ShortcutSpec, app};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Bindings(BTreeMap<Shortcut, Option<String>>);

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

const EXTRA: &[&str] = &[
    ",",
    ".",
    "[",
    "]",
    shortcuts::PREVIOUS_EPISODE,
    shortcuts::NEXT_EPISODE,
    "shift-right",
    "/",
    "shift-/",
    "secondary-f",
    "secondary-o",
    "secondary-r",
    "secondary-,",
    "secondary-b",
];

pub fn choices() -> impl Iterator<Item = String> {
    ('a'..='z')
        .map(|key| key.to_string())
        .chain(('a'..='z').map(|key| format!("shift-{key}")))
        .chain(EXTRA.iter().map(|key| (*key).to_owned()))
}

fn supported(key: &str) -> bool {
    let letter = key.strip_prefix("shift-").unwrap_or(key);
    letter.len() == 1 && letter.as_bytes()[0].is_ascii_lowercase() || EXTRA.contains(&key)
}

#[derive(Clone, Copy)]
pub enum Edit<'a> {
    Bind(&'a str),
    Clear,
    Reset,
}

impl Bindings {
    pub(super) fn normalize(&mut self) {
        let mut seen = BTreeSet::new();
        self.0.retain(|&action, key| {
            spec(action).is_some()
                && key
                    .as_ref()
                    .is_none_or(|k| supported(k) && seen.insert(k.clone()))
        });
    }

    pub fn keys(
        &self,
        action: Shortcut,
        defaults: &'static [&'static str],
    ) -> impl Iterator<Item = &str> {
        shortcuts::keys(&self.0, action, defaults, |a, b| a == b)
    }

    pub fn conflict(&self, action: Shortcut, key: &str) -> Option<&'static str> {
        specs().find_map(|(other, label, defaults)| {
            (action != other && self.keys(other, defaults).any(|k| k == key)).then_some(label)
        })
    }

    pub fn edit(&mut self, action: Shortcut, change: Edit<'_>) -> Result<(), String> {
        let Some((_, _, defaults)) = spec(action) else {
            return Err("此操作使用固定按键".into());
        };
        let check = |key: &str| {
            if let Some(name) = self.conflict(action, key) {
                return Err(format!("已绑定到“{name}”"));
            }
            Ok(())
        };
        match change {
            Edit::Clear => {
                self.0.insert(action, None);
            }
            Edit::Reset => {
                for &key in defaults {
                    check(key)?;
                }
                self.0.remove(&action);
            }
            Edit::Bind(key) => {
                if !supported(key) {
                    return Err("请从可用按键中选择".into());
                }
                check(key)?;
                self.0.insert(action, Some(key.to_owned()));
            }
        }
        Ok(())
    }

    pub fn resolve(&self, key: &str) -> Option<Shortcut> {
        if let Some((&action, _)) = self
            .0
            .iter()
            .find(|(_, value)| value.as_deref() == Some(key))
        {
            return Some(action);
        }
        let default = shortcuts::default_app(key).or_else(|| shortcuts::default_player(key))?;
        (!self.0.contains_key(&default)
            && (default.primary_index().is_some()
                || spec(default).is_some_and(|s| s.2.contains(&key))))
        .then_some(default)
    }

    pub fn resolve_app(&self, key: &str) -> Option<Shortcut> {
        self.resolve(key).filter(|action| {
            action.primary_index().is_some() || APP.iter().any(|spec| spec.0 == *action)
        })
    }

    pub fn is_default(&self) -> bool {
        self.0.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn custom_chords_release_old_defaults_and_prevent_ambiguous_reset() {
        let mut keys = Bindings::default();
        assert_eq!(keys.resolve("m"), Some(Shortcut::Mute));
        assert!(keys.edit(Shortcut::Mute, Edit::Bind("f")).is_err());
        keys.edit(Shortcut::Mute, Edit::Bind("shift-x")).unwrap();
        assert_eq!(keys.resolve("m"), None);
        assert_eq!(keys.resolve("shift-x"), Some(Shortcut::Mute));
        assert_eq!(keys.resolve_app("shift-x"), None);
        assert_eq!(keys.resolve("q"), Some(Shortcut::Like));
        assert!(keys.edit(Shortcut::Search, Edit::Bind("q")).is_err());
        keys.edit(Shortcut::Like, Edit::Clear).unwrap();
        keys.edit(Shortcut::Search, Edit::Bind("q")).unwrap();
        assert_eq!(keys.resolve_app("q"), Some(Shortcut::Search));
        assert_eq!(keys.resolve_app("secondary-f"), None);
        assert_eq!(
            keys.resolve_app("secondary-3"),
            Some(Shortcut::ThirdPrimary)
        );
        keys.edit(Shortcut::Fullscreen, Edit::Bind("m")).unwrap();
        assert!(keys.edit(Shortcut::Mute, Edit::Reset).is_err());
        keys.edit(Shortcut::Fullscreen, Edit::Clear).unwrap();
        keys.edit(Shortcut::Mute, Edit::Reset).unwrap();
        assert_eq!(keys.resolve("m"), Some(Shortcut::Mute));
        assert_eq!(keys.resolve("f"), None);
        assert_eq!(keys.resolve("shift-x"), None);
    }

    #[test]
    fn reserved_keys_and_shortcut_contexts_survive_invalid_documents() {
        let mut keys = Bindings::default();
        for key in [
            "left",
            "right",
            "up",
            "back",
            "toggle",
            "space",
            "enter",
            "1",
            "secondary-3",
        ] {
            assert!(keys.edit(Shortcut::Search, Edit::Bind(key)).is_err());
        }
        for key in choices() {
            assert!(supported(&key));
        }
        keys.0.insert(Shortcut::PlayPause, None);
        keys.0.insert(Shortcut::Fullscreen, Some("right".into()));
        keys.normalize();
        assert!(keys.is_default());
        for (action, _, defaults) in specs() {
            for key in defaults {
                assert!(supported(key));
                assert_eq!(keys.resolve(key), Some(action));
            }
        }
        assert_eq!(keys.resolve("b"), Some(Shortcut::PlayerSidebar));
        assert_eq!(keys.resolve_app("b"), None);
        assert_eq!(keys.resolve("secondary-b"), Some(Shortcut::ToggleSidebar));
        assert_eq!(
            keys.resolve_app("secondary-b"),
            Some(Shortcut::ToggleSidebar)
        );
    }
}
