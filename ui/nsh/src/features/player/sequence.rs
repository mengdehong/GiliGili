//! Explicit queue, local parts and PGC sections share player handoff and
//! session guards. Permission and track resolution still run for each item.
use app_core::{pgc::SeasonLink, system_media::EpisodeNeighbors};
use nsh_client::{
    catalog::{Destination, Target},
    playlist::{Finish, Queue},
};
use ui_model::playlist::{END_BEHAVIORS, ORDERS, playback_position};

use super::*;

#[derive(Clone, PartialEq, Eq)]
enum CollectionKey {
    Id(std::num::NonZeroU64),
    First(app_core::links::VideoId),
}

#[derive(Clone, Copy)]
pub(in crate::features) struct Playlist {
    pub queue: Stored<Option<Queue>>,
    reversed: Signal<Option<CollectionKey>>,
}

impl Playlist {
    pub(in crate::features) fn new() -> Self {
        Self {
            queue: stored(None),
            reversed: signal(None),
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
    pub(in crate::features) fn prefetch_queue(self) {
        let Some(cursor) = self
            .playlist
            .queue
            .with(|queue| queue.as_ref()?.next_page())
        else {
            return;
        };
        let epoch = self.shell.identity_epoch.get_untracked();
        let request = cursor.clone();
        self.shell.load(
            Task::new(),
            Priority::Background,
            move |app| request.load(app),
            move |result| {
                if self.shell.identity_epoch.get_untracked() != epoch {
                    return;
                }
                let page = match result {
                    Ok(page) => page,
                    Err(error) => {
                        log::warn!("favorite queue page: {}", error.diagnostic());
                        return;
                    }
                };
                if self
                    .playlist
                    .queue
                    .with(|queue| queue.as_mut().is_some_and(|q| q.append_page(&cursor, page)))
                {
                    self.order_changed.set(None);
                    self.update_media_navigation();
                }
            },
        );
    }

    fn collection_key(self) -> Option<CollectionKey> {
        let data = self.detail.get();
        let collection = data.video.collection.as_ref()?;
        if let Some(id) = collection.id {
            Some(CollectionKey::Id(id))
        } else {
            Some(CollectionKey::First(
                collection.episodes.first()?.link.id.clone(),
            ))
        }
    }

    pub(in crate::features) fn collection_order(self) -> Order {
        if self
            .playlist
            .reversed
            .with(|key| key.is_some() && *key == self.collection_key())
        {
            Order::Reverse
        } else {
            Order::Forward
        }
    }

    pub(in crate::features) fn reverse_collection(self) {
        let key = if self.collection_order() == Order::Forward {
            self.collection_key()
        } else {
            None
        };
        self.playlist.reversed.set(key);
        self.update_media_navigation();
    }

    fn collection_neighbor(self, forward: bool) -> Option<Target> {
        if self.playlist.queued() {
            return None;
        }
        let data = self.detail.get();
        let episode = data.collection_neighbor(
            self.part.get_untracked(),
            forward,
            false,
            self.collection_order(),
        )?;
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
        self.shell.caps.system_media && self.seek_tracks(self.media_neighbors())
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

    pub(super) fn maybe_auto_remove_watch_later(self, outcome: &Finish, show_hint: bool) {
        let detail = self.detail.get();
        let part = self.part.get_untracked();
        let has_next_part = detail.adjacent(part, true, true).is_some();
        let enabled = self
            .shell
            .preferences
            .with_untracked(|p| p.watch_later_auto_remove);
        if !should_auto_remove_watch_later(
            self.shell.tv,
            self.shell.caps.secure_storage,
            enabled,
            detail.is_upload(),
            has_next_part,
            self.watch_later_auto_removed.get(),
            outcome,
        ) {
            return;
        }
        self.watch_later_auto_removed.replace(true);
        if let Some(cb) = self.watch_later_complete.get() {
            cb(show_hint);
        }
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
                        self.collection_order(),
                    )
                })
            })
        });
        self.maybe_auto_remove_watch_later(&finished, matches!(finished, Finish::Stop));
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
                None if self
                    .playlist
                    .queue
                    .with(|q| q.as_ref().is_some_and(Queue::advance_by_default)) =>
                {
                    "跟随来源  ·  队列连播".to_owned()
                }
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
        self.update_media_navigation();
        self.message(format!("播放顺序 · {title}"));
    }

    fn update_media_navigation(self) {
        self.source.update(|source| {
            if source.is_object() {
                self.media_navigation(source);
            }
        });
    }

    pub(in crate::features) fn select_episode(self, target: Target) {
        self.transfer_to(target, Intent::Play);
    }

    fn transfer_to(self, target: Target, intent: Intent) {
        self.levels.flush_volume();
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

fn should_auto_remove_watch_later(
    tv: bool,
    secure_storage: bool,
    enabled: bool,
    is_upload: bool,
    has_next_part: bool,
    already_removed: bool,
    outcome: &Finish,
) -> bool {
    tv && secure_storage
        && enabled
        && is_upload
        && !has_next_part
        && !already_removed
        && !matches!(
            outcome,
            Finish::Replay | Finish::Local(Destination::Part(_))
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::num::NonZeroU64;

    #[test]
    fn watch_later_auto_remove_respects_platform_setting_parts_and_finish_mode() {
        let next_target = Target::Online(
            nsh_client::catalog::direct("https://www.bilibili.com/video/av170001").unwrap(),
        );
        let queue_finish = Finish::Queue(next_target.clone());
        let related_finish = Finish::Related(next_target);
        let next_part = Finish::Local(Destination::Part(NonZeroU32::new(2).unwrap()));
        let next_ep = Finish::Local(Destination::Episode(NonZeroU64::MIN));

        for outcome in [
            Finish::Stop,
            Finish::NoRecommendation,
            queue_finish,
            related_finish,
            next_ep,
        ] {
            assert!(should_auto_remove_watch_later(
                true, true, true, true, false, false, &outcome
            ));
            assert!(!should_auto_remove_watch_later(
                true, true, true, true, true, false, &outcome
            ));
        }
        for outcome in [Finish::Replay, next_part] {
            assert!(!should_auto_remove_watch_later(
                true, true, true, true, false, false, &outcome
            ));
        }
        assert!(!should_auto_remove_watch_later(
            false,
            true,
            true,
            true,
            false,
            false,
            &Finish::Stop
        ));
        assert!(!should_auto_remove_watch_later(
            true,
            false,
            true,
            true,
            false,
            false,
            &Finish::Stop
        ));
        assert!(!should_auto_remove_watch_later(
            true,
            true,
            false,
            true,
            false,
            false,
            &Finish::Stop
        ));
        assert!(!should_auto_remove_watch_later(
            true,
            true,
            true,
            false,
            false,
            false,
            &Finish::Stop
        ));
        assert!(!should_auto_remove_watch_later(
            true,
            true,
            true,
            true,
            false,
            true,
            &Finish::Stop
        ));
    }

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
