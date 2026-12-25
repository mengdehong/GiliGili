use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default)]
pub struct SystemMedia {
    pub enabled: bool,
    pub hide_metadata: bool,
    pub track_buttons: MediaTrackButtons,
    pub pause_on_disconnect: bool,
}

impl Default for SystemMedia {
    fn default() -> Self {
        Self {
            enabled: true,
            hide_metadata: false,
            track_buttons: MediaTrackButtons::Episodes,
            pause_on_disconnect: true,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MediaTrackButtons {
    #[default]
    Episodes,
    Seek,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct EpisodeNeighbors {
    pub previous: bool,
    pub next: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum TrackButton {
    Previous,
    Next,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrackButtonAction {
    Episode,
    Seek,
}

impl MediaTrackButtons {
    pub fn seeks(self, has_queue: bool) -> bool {
        self == Self::Seek || !has_queue
    }

    pub fn action(
        self,
        button: TrackButton,
        neighbors: Option<EpisodeNeighbors>,
        seekable: bool,
    ) -> Option<TrackButtonAction> {
        if self.seeks(neighbors.is_some()) {
            return seekable.then_some(TrackButtonAction::Seek);
        }
        let neighbors = neighbors?;
        match button {
            TrackButton::Previous => neighbors.previous,
            TrackButton::Next => neighbors.next,
        }
        .then_some(TrackButtonAction::Episode)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn track_buttons_use_the_queue_without_wrapping_or_falling_back_at_the_ends() {
        let first = Some(EpisodeNeighbors { previous: false, next: true });
        assert_eq!(MediaTrackButtons::Episodes.action(TrackButton::Previous, first, true), None,);
        assert_eq!(
            MediaTrackButtons::Episodes.action(TrackButton::Next, first, false),
            Some(TrackButtonAction::Episode),
        );
        assert_eq!(
            MediaTrackButtons::Episodes.action(TrackButton::Previous, None, true),
            Some(TrackButtonAction::Seek),
        );
        assert_eq!(
            MediaTrackButtons::Seek.action(TrackButton::Previous, first, true),
            Some(TrackButtonAction::Seek),
        );
        assert_eq!(MediaTrackButtons::Episodes.action(TrackButton::Next, None, false), None,);
    }
}
