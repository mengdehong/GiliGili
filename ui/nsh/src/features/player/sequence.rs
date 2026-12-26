//! Explicit queue, local parts and PGC sections share player handoff and
//! session guards. Permission and track resolution still run for each item.
use app_core::{pgc::SeasonLink, system_media::EpisodeNeighbors};
use mobile_client::{
    catalog::{Destination, Target},
    playlist::{Finish, Queue},
};
use ui_model::playlist::{END_BEHAVIORS, ORDERS, playback_position};

use super::*;

#[derive(Clone, Copy)]
pub(in crate::features) struct Playlist {
    pub queue: Stored<Option<Queue>>,
}

impl Playlist {
    pub(in crate::features) fn new() -> Self {
        Self {
            queue: stored(None),
        }
    }

    pub(in crate::features) fn queued(self) -> bool {
        self.queue.with(|q| q.is_some())
    }

    pub(in crate::features) fn change(self, action: Move) -> Option<Target> {
        self.queue.with(|q| {
            let queue = q.as_mut()?;
            let action = match action {
                Move::Select(row) => {
                    let list = queue.list();
                    Move::Select(playback_position(row, list.entries().len(), list.order()))
                }
                other => other,
            };
            queue.change(action)
        })
    }

    pub(in crate::features) fn queue_position(self) -> Option<(usize, usize)> {
        self.queue.with(|q| {
            let list = q.as_ref()?.list();
            let len = list.entries().len();
            Some((
                playback_position(list.current_index(), len, list.order()),
                len,
            ))
        })
    }
}

impl Intent {
    fn for_move(action: &Move, session: &SessionState) -> Self {
        match action {
            Move::Select(_) => Self::Play,
            Move::Next | Move::Previous if session.is_requested() || session.is_playing() => {
                Self::Play
            }
            Move::Next | Move::Previous => Self::Pause,
        }
    }
}

impl Player {
    fn collection_neighbor(self, forward: bool) -> Option<Target> {
        if self.playlist.queued() {
            return None;
        }
        let data = self.detail.get();
        let episode = data.collection_neighbor(self.part.get_untracked(), forward, false)?;
        Some(Target::Online(episode.playback_link(false)))
    }

    pub(super) fn next_season(self) -> Option<Target> {
        let detail = self.detail.get();
        let series = detail.series()?;
        let next = series.info.next_season(series.selected)?;
        Some(Target::Series(SeasonLink::Season(next.id)))
    }

    pub(in crate::features) fn can_step(self, forward: bool) -> bool {
        self.has_neighbor(forward)
            || self.collection_neighbor(forward).is_some()
            || forward && !self.playlist.queued() && self.next_season().is_some()
    }

    fn media_neighbors(self) -> EpisodeNeighbors {
        EpisodeNeighbors {
            previous: self.can_step(false),
            next: self.can_step(true),
        }
    }

    fn seek_tracks(self, neighbors: EpisodeNeighbors) -> bool {
        let has_queue = self.playlist.queued() || neighbors.previous || neighbors.next;
        self.shell
            .preferences
            .with_untracked(|p| p.system_media.track_buttons.seeks(has_queue))
    }

    pub(super) fn media_keys_seek(self) -> bool {
        self.shell.system_media && self.seek_tracks(self.media_neighbors())
    }

    pub(super) fn media_navigation(self, source: &mut Value) {
        let neighbors = self.media_neighbors();
        source["hasPrevious"] = json!(neighbors.previous);
        source["hasNext"] = json!(neighbors.next);
        source["seekTrackKeys"] = json!(self.seek_tracks(neighbors));
    }

    pub(super) fn has_neighbor(self, forward: bool) -> bool {
        if self.playlist.queued() {
            self.playlist.queue.with(|queue| {
                queue.as_ref().is_some_and(|queue| {
                    if forward {
                        queue.list().next_index().is_some()
                    } else {
                        queue.list().previous_index().is_some()
                    }
                })
            })
        } else {
            self.detail
                .get()
                .adjacent(self.part.get_untracked(), forward, false)
                .is_some()
        }
    }

    pub(in crate::features) fn needs_recommendations(self) -> bool {
        if self.behavior.get() != Some(EndBehavior::Related) {
            return false;
        }
        self.order_changed.get();
        self.part.get();
        !self.can_step(true)
    }

    pub(super) fn finished(self) {
        let finished = self.trail.with(|trail| {
            self.playlist.queue.with(|queue| {
                self.related.with_untracked(|cards| {
                    trail.finish(
                        self.behavior.get_untracked(),
                        &self.detail.get(),
                        self.part.get_untracked(),
                        queue.as_mut(),
                        cards,
                    )
                })
            })
        });
        match finished {
            Finish::Stop => self.stop_at_end(),
            Finish::Replay => self.command("play", Value::Null),
            Finish::Local(next) => self.go_to(next, Intent::Advance),
            Finish::Queue(target) => self.transfer_to(target, Intent::Advance),
            Finish::Related(target) => {
                self.playlist.queue.replace(None);
                self.transfer_to(target, Intent::Advance);
            }
            Finish::NoRecommendation => {
                self.stop_at_end();
                self.message("暂无可连播的推荐视频");
            }
        }
    }

    pub(in crate::features) fn step(self, action: Move) {
        let intent = self
            .session
            .with_untracked(|s| Intent::for_move(&action, s));
        if self.playlist.queued() {
            if let Some(target) = self.playlist.change(action) {
                self.transfer_to(target, intent);
                return;
            }
        } else if !matches!(action, Move::Select(_))
            && let Some(next) = self.detail.get().adjacent(
                self.part.get_untracked(),
                !matches!(action, Move::Previous),
                false,
            )
        {
            self.go_to(next, intent);
            return;
        } else if !matches!(action, Move::Select(_))
            && let Some(next) = self.collection_neighbor(matches!(action, Move::Next))
        {
            self.transfer_to(next, intent);
            return;
        } else if matches!(action, Move::Next)
            && let Some(next) = self.next_season()
        {
            self.transfer_to(next, intent);
            return;
        }
        self.message("已到列表边界");
    }

    fn go_to(self, next: Destination, intent: Intent) {
        match next {
            Destination::Part(part) => {
                self.auto_transfer.replace(intent == Intent::Advance);
                self.open(part, Duration::ZERO, intent != Intent::Pause);
            }
            Destination::Episode(episode) => {
                self.transfer_to(Target::Series(SeasonLink::Episode(episode)), intent);
            }
        }
    }

    fn can_change_end(self) -> bool {
        if self.detail.get().video.interactive {
            self.message("互动视频请按剧情选择");
        } else if self.access.get_untracked().is_limited() {
            self.message("当前片段播完即停");
        } else {
            return true;
        }
        false
    }

    pub(in crate::features) fn end_options(self) {
        if self.can_change_end() {
            self.show_menu(Menu::End);
        }
    }

    fn policies(self) -> impl Iterator<Item = (Option<EndBehavior>, &'static str)> {
        let upload = self.detail.get().is_upload();
        END_BEHAVIORS
            .into_iter()
            .filter(move |(value, _)| upload || *value != Some(EndBehavior::Related))
    }

    pub(super) fn end_labels(self) -> Vec<String> {
        let mut labels: Vec<_> = self
            .policies()
            .map(|(value, title)| match value {
                None if self.playlist.queued() => "跟随来源  ·  队列连播".to_owned(),
                None => "跟随来源  ·  单集暂停".to_owned(),
                Some(EndBehavior::Stop) => "播完暂停".to_owned(),
                _ => title.to_owned(),
            })
            .collect();
        if self.playlist.queued() {
            labels.push(format!("播放顺序  ·  {}  ›", ORDERS[self.order_index()].1));
        }
        labels
    }

    pub(super) fn end_index(self) -> usize {
        let value = match self.behavior.get_untracked() {
            Some(EndBehavior::Related) if !self.detail.get().is_upload() => {
                Some(EndBehavior::Advance)
            }
            other => other,
        };
        self.policies()
            .position(|(key, _)| key == value)
            .unwrap_or_default()
    }

    pub(super) fn choose_end(self, index: usize) {
        if let Some((value, label)) = self.policies().nth(index) {
            if value == Some(EndBehavior::RepeatCurrent) && self.behavior.get_untracked() != value {
                self.before_repeat.replace(self.behavior.get_untracked());
            }
            self.behavior.set(value);
            self.message(format!("播完后 · {label}"));
        } else if self.playlist.queued() {
            self.show_menu(Menu::Order);
        }
    }

    pub(super) fn toggle_repeat(self) {
        if !self.can_change_end() {
            return;
        }
        let current = self.behavior.get_untracked();
        let next = if current == Some(EndBehavior::RepeatCurrent) {
            self.before_repeat.replace(None)
        } else {
            self.before_repeat.replace(current);
            Some(EndBehavior::RepeatCurrent)
        };
        self.behavior.set(next);
        self.message(
            if next.is_some_and(|mode| mode == EndBehavior::RepeatCurrent) {
                "已开启单集循环"
            } else {
                "已关闭单集循环"
            },
        );
    }

    pub(super) fn order_index(self) -> usize {
        self.playlist
            .queue
            .with(|queue| {
                let order = queue.as_ref()?.list().order();
                ORDERS.iter().position(|(key, _)| *key == order)
            })
            .unwrap_or_default()
    }

    pub(super) fn choose_order(self, index: usize) {
        let Some(&(order, title)) = ORDERS.get(index) else {
            return;
        };
        let previous = self.playlist.queue.with(|queue| {
            let queue = queue.as_mut()?;
            let previous = queue.list().order();
            queue.set_order(order);
            Some(previous)
        });
        if previous != Some(order) {
            self.order_changed.set(previous);
        }
        // Only the capabilities advertised to platform media controls change.
        // Keep the same source ID, playhead and decoder.
        self.source.update(|source| {
            if source.is_object() {
                self.media_navigation(source);
            }
        });
        self.message(format!("播放顺序 · {title}"));
    }

    pub(in crate::features) fn select_episode(self, target: Target) {
        self.transfer_to(target, Intent::Play);
    }

    fn transfer_to(self, target: Target, intent: Intent) {
        self.persist();
        let transfer = Transfer {
            state: self.checkpoint(),
            full: self.is_fullscreen_untracked(),
            locked: self.is_locked_untracked(),
            intent,
            pause_by: self.shell.sleep.deadline(),
        };
        self.session.set(SessionState::Idle);
        self.stall.cancel();
        self.video.command("pause", Value::Null);
        self.replace.with(|replace| replace(target, Some(transfer)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skip_preserves_pause_and_buffering_while_selection_starts_playback() {
        let idle = SessionState::Idle;
        assert_eq!(Intent::for_move(&Move::Previous, &idle), Intent::Pause);
        assert_eq!(Intent::for_move(&Move::Next, &idle), Intent::Pause);
        assert_eq!(Intent::for_move(&Move::Select(2), &idle), Intent::Play);
        let mut native = NativeStatus::from(RawStatus::default());
        native.requested = true;
        let active = SessionState::Active {
            session_id: 1,
            clip: Clip::from(NonZeroU32::MIN),
            catalog: None,
            native: native.clone(),
            pending_seek: None,
        };
        assert_eq!(Intent::for_move(&Move::Next, &active), Intent::Play);
        native.requested = false;
        native.playing = true;
        let playing = SessionState::Active {
            session_id: 1,
            clip: Clip::from(NonZeroU32::MIN),
            catalog: None,
            native,
            pending_seek: None,
        };
        assert_eq!(Intent::for_move(&Move::Previous, &playing), Intent::Play);
    }
}
