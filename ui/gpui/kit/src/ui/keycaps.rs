mod hints;
pub use hints::{FixedHints, HintMode, ShortcutHints, hint_cap};

use gpui_kit::{Keystroke, OperatingSystem};
pub use ui_nsh_widgets::shortcuts::Keycaps;

pub fn keycaps(keys: &[&str], os: OperatingSystem) -> Keycaps {
    keys.iter().map(|key| sequence_caps(key, os)).collect()
}

pub fn shortcut_keycaps(keys: &[&str], os: OperatingSystem) -> Keycaps {
    range_caps(keys, os).map_or_else(|| keycaps(keys, os), |range| vec![range])
}

pub fn sequence_caps(key: &str, os: OperatingSystem) -> Vec<String> {
    if key == "shift-/" {
        return vec!["?".into()];
    }
    key.split_whitespace()
        .flat_map(|key| {
            let Ok(stroke) = Keystroke::parse_with_os(key, os) else {
                return vec![key.to_owned()];
            };
            let mac = os == OperatingSystem::Mac;
            let modifiers = stroke.modifiers;
            let platform = match os {
                OperatingSystem::Mac => "⌘",
                OperatingSystem::Windows => "Win",
                _ => "Super",
            };
            [
                (modifiers.control, if mac { "⌃" } else { "Ctrl" }),
                (modifiers.alt, if mac { "⌥" } else { "Alt" }),
                (modifiers.platform, platform),
                (modifiers.shift, if mac { "⇧" } else { "Shift" }),
                (modifiers.function, "Fn"),
            ]
            .into_iter()
            .filter(|&(enabled, _)| enabled)
            .map(|(_, label)| label.to_owned())
            .chain([key_name(&stroke.key, mac)])
            .collect()
        })
        .collect()
}

pub fn key_name(key: &str, mac: bool) -> String {
    match key {
        "enter" => if mac { "↩" } else { "Enter" }.into(),
        "tab" => if mac { "⇥" } else { "Tab" }.into(),
        "escape" => if mac { "⎋" } else { "Esc" }.into(),
        "backspace" => if mac { "⌫" } else { "Backspace" }.into(),
        "pageup" => "Page Up".into(),
        "pagedown" => "Page Down".into(),
        "up" => "↑".into(),
        "down" => "↓".into(),
        "left" => "←".into(),
        "right" => "→".into(),
        key => {
            let mut chars = key.chars();
            let Some(first) = chars.next() else {
                return String::new();
            };
            first.to_uppercase().chain(chars).collect()
        }
    }
}

pub fn range_caps(keys: &[&str], os: OperatingSystem) -> Option<Vec<String>> {
    let mut strokes = keys.iter().map(|key| Keystroke::parse_with_os(key, os).ok());
    let first = strokes.next()??;
    let start = first.key.parse::<u8>().ok()?;
    let mut end = start;
    for stroke in strokes {
        let stroke = stroke?;
        let digit = stroke.key.parse::<u8>().ok()?;
        if digit > 9 || digit != end.checked_add(1)? || stroke.modifiers != first.modifiers {
            return None;
        }
        end = digit;
    }
    if end == start {
        return None;
    }
    let mut caps = sequence_caps(keys[0], os);
    *caps.last_mut()? = format!("{start}–{end}");
    Some(caps)
}
