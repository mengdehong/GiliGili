use nsh_client::search::hints::Source;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Tab {
    History,
    Hot,
    Discovery,
    Suggestions,
}

impl Tab {
    pub(super) fn group(self) -> ui_nsh_widgets::search::Group {
        use ui_nsh_widgets::search::Group;
        match self {
            Self::History => Group::History,
            Self::Discovery => Group::Discovery,
            Self::Hot => Group::Hot,
            Self::Suggestions => Group::Suggestions,
        }
    }
    pub(super) const ALL: [Self; 4] =
        [Self::History, Self::Hot, Self::Discovery, Self::Suggestions];

    pub(super) fn source(self) -> Option<Source> {
        match self {
            Self::History => None,
            Self::Hot => Some(Source::Hot),
            Self::Discovery => Some(Source::Discovery),
            Self::Suggestions => Some(Source::Suggestions),
        }
    }

    pub(super) fn title(self) -> &'static str {
        match self {
            Self::History => "历史",
            Self::Hot => "热搜",
            Self::Discovery => "发现",
            Self::Suggestions => "联想",
        }
    }

    pub(super) fn id(self) -> &'static str {
        match self {
            Self::History => "search-recent",
            Self::Hot => "search-hot",
            Self::Discovery => "search-discovery",
            Self::Suggestions => "search-suggestions",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Item {
    Back,
    Field,
    Voice,
    Submit,
    Topics,
    Paste,
    Refresh,
    Recording,
    Expand,
    Switch(Tab),
    Clear,
    Query,
    Complete(usize),
    Row(usize),
    Delete(usize),
}

pub(super) fn step(
    at: Item,
    key: &str,
    tab: Option<Tab>,
    n: usize,
    tabs: &[Tab],
    voice: bool,
) -> Item {
    use Item::*;
    let end = tabs.last().copied().unwrap_or(Tab::History);
    let can_clear = tab == Some(Tab::History) && n > 0;
    let enter = tab.map(Switch).unwrap_or(Field);
    let last = if can_clear {
        Delete(n - 1)
    } else if n > 0 {
        Row(n - 1)
    } else {
        tab.map_or(Submit, |_| Switch(end))
    };
    match (at, key) {
        (Back, "right" | "tab") => Field,
        (Field, "left" | "shiftTab") => Back,
        (Field, "right" | "tab") => {
            if voice {
                Voice
            } else {
                Submit
            }
        }
        (Voice, "left" | "shiftTab") => Field,
        (Voice, "right" | "tab") => Submit,
        (Submit, "left" | "shiftTab") => {
            if voice {
                Voice
            } else {
                Field
            }
        }
        (Back | Field | Voice | Submit, "down") if tab.is_some() => enter,
        (Submit, "tab") if tab.is_some() => tabs.first().copied().map_or(Back, Switch),
        (Switch(first), "left" | "shiftTab") => tabs
            .iter()
            .take_while(|t| **t != first)
            .last()
            .copied()
            .map(Switch)
            .unwrap_or(if key == "shiftTab" { Submit } else { at }),
        (Switch(first), "right" | "tab") => tabs
            .iter()
            .skip_while(|t| **t != first)
            .nth(1)
            .copied()
            .map(Switch)
            .unwrap_or_else(|| {
                if can_clear {
                    Clear
                } else if key == "tab" && n > 0 {
                    Row(0)
                } else if key == "tab" {
                    Back
                } else {
                    at
                }
            }),
        (Switch(_), "up") => Field,
        (Switch(_) | Clear, "down") if n > 0 => Row(0),
        (Clear, "up") => Submit,
        (Clear, "left" | "shiftTab") => Switch(end),
        (Clear, "tab") if can_clear => Row(0),
        (Row(0), "up") => enter,
        (Delete(0), "up") | (Row(0), "shiftTab") if can_clear => Clear,
        (Row(0), "shiftTab") => Switch(end),
        (Row(i), "up") => Row(i.saturating_sub(1)),
        (Row(i), "shiftTab") if can_clear => Delete(i.saturating_sub(1)),
        (Row(i), "shiftTab") => Row(i.saturating_sub(1)),
        (Delete(i), "up") => Delete(i.saturating_sub(1)),
        (Row(i), "down") | (Delete(i), "tab") if i + 1 < n => Row(i + 1),
        (Delete(i), "down") if i + 1 < n => Delete(i + 1),
        (Row(i), "right" | "tab") if can_clear => Delete(i),
        (Row(i), "tab") if i + 1 < n => Row(i + 1),
        (Delete(i), "left" | "shiftTab") => Row(i),
        (Row(i), "pageUp") => Row(i.saturating_sub(5)),
        (Row(i), "pageDown") if n > 0 => Row((i + 5).min(n - 1)),
        (_, "tab") => Back,
        (Back, "shiftTab") => last,
        _ => at,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn navigation_skips_hidden_modules_in_both_directions() {
        let tabs = [Tab::History, Tab::Discovery];
        let step = |from, key| step(from, key, Some(Tab::History), 1, &tabs, false);
        assert_eq!(
            step(Item::Switch(Tab::History), "right"),
            Item::Switch(Tab::Discovery)
        );
        assert_eq!(step(Item::Switch(Tab::Discovery), "right"), Item::Clear);
        assert_eq!(step(Item::Clear, "left"), Item::Switch(Tab::Discovery));
        assert_eq!(
            step(Item::Switch(Tab::Discovery), "left"),
            Item::Switch(Tab::History)
        );
    }

    #[test]
    fn controller_reaches_last_history_term_and_delete() {
        let move_key = |at, key| step(at, key, Some(Tab::History), 3, &Tab::ALL, false);
        let mut current = Item::Field;
        for key in ["down", "down", "down", "right", "down"] {
            current = move_key(current, key);
        }
        assert_eq!(current, Item::Delete(2));
        assert_eq!(move_key(current, "down"), current);
        assert_eq!(move_key(current, "left"), Item::Row(2));
        assert_eq!(move_key(Item::Row(0), "up"), Item::Switch(Tab::History));
        assert_eq!(
            step(Item::Field, "down", None, 0, &Tab::ALL, false),
            Item::Field
        );
    }

    #[test]
    fn voice_search_sits_between_field_and_submit_when_available() {
        let move_key = |at, key| step(at, key, Some(Tab::History), 1, &Tab::ALL, true);
        assert_eq!(move_key(Item::Field, "right"), Item::Voice);
        assert_eq!(move_key(Item::Voice, "right"), Item::Submit);
        assert_eq!(move_key(Item::Submit, "left"), Item::Voice);
        assert_eq!(move_key(Item::Voice, "left"), Item::Field);
        assert_eq!(move_key(Item::Voice, "down"), Item::Switch(Tab::History));
        assert_eq!(
            step(Item::Voice, "down", None, 0, &Tab::ALL, true),
            Item::Voice
        );
        assert_eq!(
            step(
                Item::Field,
                "right",
                Some(Tab::History),
                1,
                &Tab::ALL,
                false
            ),
            Item::Submit
        );
    }

    #[test]
    fn remote_words_never_reach_a_deletion_action_and_tab_cycle_is_reversible() {
        for voice in [false, true] {
            for tab in Tab::ALL {
                for n in [0, 1, 20] {
                    let mut at = Item::Back;
                    let mut visited = vec![at];
                    for _ in 0..64 {
                        let next = step(at, "tab", Some(tab), n, &Tab::ALL, voice);
                        assert_eq!(step(next, "shiftTab", Some(tab), n, &Tab::ALL, voice), at);
                        if next == Item::Back {
                            break;
                        }
                        assert!(!visited.contains(&next));
                        visited.push(next);
                        at = next;
                    }
                    assert_eq!(
                        visited.len(),
                        7 + usize::from(voice)
                            + n
                            + if tab == Tab::History && n > 0 {
                                1 + n
                            } else {
                                0
                            }
                    );
                    if tab != Tab::History {
                        for key in ["left", "right", "up", "down", "tab", "shiftTab"] {
                            for item in &visited {
                                assert!(!matches!(
                                    step(*item, key, Some(tab), n, &Tab::ALL, voice),
                                    Item::Delete(_) | Item::Clear
                                ));
                            }
                        }
                    }
                }
            }
        }
    }
}
