//! Capture one bounded slice of a visible catalog or the local library.
//! No stream URL, decoder or image bytes are retained between entries.

pub mod lookup;

use std::{collections::HashSet, num::NonZeroU32, sync::Arc, time::Duration};

use app_core::{
    Application, Episode, RequestError,
    links::Bvid,
    list::{Continuation, ListAction, PlaylistStart},
    offline::{Key, Kind, State},
};
use media_core::playlist::{EndBehavior, Order, Playlist};

use crate::{
    catalog::{self, Card, Destination, Detail, Target},
    downloads::{Poster, Row},
    history, library,
};

pub const LIMIT: usize = 512;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Start {
    First,
    Audio,
    Here,
    Continue,
    Reverse,
    Shuffle,
}

#[derive(Clone)]
pub struct Entries {
    items: Vec<Episode>,
    anchor: Option<usize>,
    pub truncated: bool,
}

impl Entries {
    pub fn capture<'a>(cards: impl Iterator<Item = &'a Card>, selected: Option<usize>) -> Self {
        let mut items = Vec::new();
        let mut anchor = None;
        let mut truncated = false;
        for (index, card) in cards.enumerate() {
            let Target::Online(link) = &card.target else {
                continue;
            };
            if items.len() == LIMIT {
                truncated = true;
                if selected.is_none_or(|at| at < index) {
                    break;
                }
                // If a user started from a card far down a long list, keep
                // the selected entry and the ones that follow it.
                if selected != Some(index) {
                    continue;
                }
                items.clear();
            }
            if selected == Some(index) {
                anchor = Some(items.len());
            }
            items.push(Episode {
                link: link.clone(),
                cid: None,
                title: card.display_title().into_owned(),
                duration: card.duration,
                cover: card.cover.clone(),
            });
        }
        Self {
            items,
            anchor,
            truncated,
        }
    }

    pub fn items(&self) -> &[Episode] {
        &self.items
    }
    pub fn anchor(&self) -> Option<usize> {
        self.anchor
    }

    pub fn feed(self) -> Option<Queue> {
        if self.items.len() < 2 {
            return None;
        }
        self.selected(Origin::Feed)
    }

    pub fn collection(self, next: Option<library::Cursor>) -> Option<Queue> {
        self.selected(Origin::Collection(next.map(Arc::new)))
    }

    fn selected(self, origin: Origin) -> Option<Queue> {
        let mut queue = self.build(Start::Here, None).ok()?;
        queue.origin = origin;
        Some(queue)
    }

    pub fn start(
        self,
        app: &Application,
        mode: Start,
        remember: bool,
        sync: bool,
    ) -> Result<Queue, RequestError> {
        if mode != Start::Continue {
            return self.build(mode, None);
        }
        let guard = history::recording(remember).ok_or_else(|| {
            RequestError::Unavailable("已关闭观看记录，请选择其他方式播放。".into())
        })?;
        let identity = history::identity(app)?;
        let history = app.episode_history(&self.items, identity, sync)?;
        let outcome = self.build(mode, Some(history.continuation()));
        guard.check()?;
        if identity != history::identity(app)? {
            return Err(RequestError::Unavailable(
                "观看记录账号已切换，请重新打开列表。".into(),
            ));
        }
        outcome
    }

    fn build(self, mode: Start, target: Option<Continuation>) -> Result<Queue, RequestError> {
        let invalid = || RequestError::Unavailable("列表中暂无可播放的投稿。".into());
        let start = match mode {
            Start::First => ListAction::All.start(&self.items, |_| Default::default()),
            Start::Audio => ListAction::Audio.start(&self.items, |_| Default::default()),
            Start::Reverse => ListAction::Reverse.start(&self.items, |_| Default::default()),
            Start::Continue => {
                return Queue::continuing(self.items, target.ok_or_else(invalid)?)
                    .ok_or_else(invalid);
            }
            Start::Here | Start::Shuffle => Some(PlaylistStart {
                index: if mode == Start::Here {
                    self.anchor.ok_or_else(invalid)?
                } else {
                    self.anchor.unwrap_or(0)
                },
                order: if mode == Start::Here {
                    Order::Forward
                } else {
                    Order::Shuffle
                },
                from_beginning: mode != Start::Here,
            }),
        }
        .ok_or_else(invalid)?;
        let items = self.items.into_iter().map(Clip::Online).collect();
        let list = Playlist::new(items, start.index, start.order).ok_or_else(invalid)?;
        Ok(Queue {
            list,
            from_beginning: start.from_beginning,
            initial: None,
            following: None,
            origin: Origin::Explicit,
            watch_later: false,
            start_audio: mode == Start::Audio,
        })
    }
}

#[derive(Clone)]
pub enum Clip {
    Online(Episode),
    Offline {
        key: Key,
        title: String,
        cover: Option<Poster>,
        duration: Option<Duration>,
    },
}

impl Clip {
    pub fn title(&self) -> &str {
        match self {
            Self::Online(ep) => &ep.title,
            Self::Offline { title, .. } => title,
        }
    }

    pub fn duration(&self) -> Option<Duration> {
        match self {
            Self::Online(ep) => ep.duration,
            Self::Offline { duration, .. } => *duration,
        }
    }

    pub fn cover_url(&self, width: u16) -> Option<String> {
        match self {
            Self::Online(ep) => catalog::cover_url(ep.cover.as_deref(), width, false),
            Self::Offline { cover, .. } => Some(cover.as_ref()?.uri().to_owned()),
        }
    }
}

pub struct LocalEntries {
    items: Vec<Clip>,
    pub anchor: Option<usize>,
    pub truncated: bool,
}

impl LocalEntries {
    /// With an anchor use the server's collection / season order, otherwise
    /// the part number of the same upload. The whole library stays in the
    /// user's enqueue order. Never substitute an online source.
    pub fn capture<'a>(
        rows: impl IntoIterator<Item = &'a Row>,
        selected: Option<&Key>,
    ) -> Option<Self> {
        let mut ready: Vec<_> = rows
            .into_iter()
            .filter(|row| {
                row.state == State::Complete && selected.is_none_or(|key| row.key.kind == key.kind)
            })
            .collect();
        let mut anchor = None;
        if let Some(key) = selected {
            let group = &ready.iter().find(|row| row.key == *key)?.group;
            ready.retain(|row| &row.group == group);
            ready.sort_by_key(|row| row.order);
            anchor = ready.iter().position(|row| row.key == *key);
        }
        if ready.is_empty() {
            return None;
        }
        let truncated = ready.len() > LIMIT;
        // Keep previous entries too if the anchor is near the end, so
        // reverse and shuffle still have a full window to work with.
        let offset = anchor
            .filter(|&i| i >= LIMIT)
            .unwrap_or(0)
            .min(ready.len().saturating_sub(LIMIT));
        let items = ready
            .into_iter()
            .skip(offset)
            .take(LIMIT)
            .map(|row| Clip::Offline {
                key: row.key.clone(),
                title: if row.key.kind == Kind::Audio {
                    format!("音频 · {}", row.title)
                } else {
                    row.title.clone()
                },
                cover: row.cover.clone(),
                duration: (row.duration_ms > 0).then(|| Duration::from_millis(row.duration_ms)),
            })
            .collect();
        Some(Self {
            items,
            anchor: anchor.map(|i| i - offset),
            truncated,
        })
    }

    pub fn count(&self) -> usize {
        self.items.len()
    }

    pub fn start(self, order: Order, here: bool) -> Option<Queue> {
        let index = if here {
            self.anchor?
        } else if order == Order::Reverse {
            self.items.len().checked_sub(1)?
        } else {
            0
        };
        let list = Playlist::new(self.items, index, order)?;
        Some(Queue {
            list,
            from_beginning: false,
            initial: None,
            following: None,
            origin: Origin::Explicit,
            watch_later: false,
            start_audio: false,
        })
    }
}

pub enum Move {
    Next,
    Previous,
    Select(usize),
}

enum Origin {
    Explicit,
    Collection(Option<Arc<library::Cursor>>),
    Feed,
}

pub struct Queue {
    list: Playlist<Clip>,
    from_beginning: bool,
    initial: Option<Continuation>,
    following: Option<usize>,
    origin: Origin,
    pub watch_later: bool,
    start_audio: bool,
}

impl Queue {
    /// Starting from a collection is an explicit new queue. The original
    /// detail and any prior queue remain in the navigation history.
    pub fn open_collection(
        app: &Application,
        place: crate::creator::Location,
        sync: bool,
        guard: history::Recording,
    ) -> Result<Option<Self>, RequestError> {
        let crate::creator::Shelf::List(id) = place.shelf else {
            return Ok(None);
        };
        let Some((items, target)) =
            app.collection_playback(place.uid, id, sync, || guard.is_current())?
        else {
            return Ok(None);
        };
        guard.check()?;
        let offset = target
            .index()
            .saturating_sub(LIMIT / 2)
            .min(items.len().saturating_sub(LIMIT));
        let mut queue = Self::window(
            items.into_iter().skip(offset).take(LIMIT).collect(),
            target,
            offset,
        );
        if let Some(queue) = &mut queue {
            queue.origin = Origin::Collection(None);
        }
        Ok(queue)
    }

    pub fn collection_start(
        collection: &app_core::Collection,
        history: &app_core::list::EpisodeHistory,
        order: Order,
    ) -> Continuation {
        let target = history.continuation();
        if order != Order::Reverse || matches!(target, Continuation::Resume { .. }) {
            return target;
        }
        Continuation::Next(
            history
                .latest()
                .and_then(|index| index.checked_sub(1))
                .unwrap_or_else(|| collection.episodes.len().saturating_sub(1)),
        )
    }

    pub fn collection(collection: &app_core::Collection, target: Continuation) -> Option<Self> {
        let offset = target
            .index()
            .saturating_sub(LIMIT / 2)
            .min(collection.episodes.len().saturating_sub(LIMIT));
        let items = collection
            .episodes
            .iter()
            .skip(offset)
            .take(LIMIT)
            .cloned()
            .collect();
        Self::window(items, target, offset)
    }

    fn continuing(items: Vec<Episode>, target: Continuation) -> Option<Self> {
        Self::window(items, target, 0)
    }

    fn window(items: Vec<Episode>, target: Continuation, offset: usize) -> Option<Self> {
        let entries = items.into_iter().map(Clip::Online).collect();
        let list = Playlist::new(entries, target.index().checked_sub(offset)?, Order::Forward)?;
        Some(Self {
            list,
            origin: Origin::Explicit,
            watch_later: false,
            initial: Some(target),
            following: Some(target.index().checked_sub(offset)?),
            from_beginning: false,
            start_audio: false,
        })
    }

    /// The initial command only. Later entries inherit the current playback
    /// choice, including any explicit request to return to video.
    pub fn start_audio(&self) -> bool {
        self.start_audio
    }

    pub fn play_immediately(&self) -> bool {
        matches!(self.origin, Origin::Explicit)
    }

    pub fn advance_by_default(&self) -> bool {
        !matches!(self.origin, Origin::Feed)
    }

    pub fn next_page(&self) -> Option<Arc<library::Cursor>> {
        let Origin::Collection(next) = &self.origin else {
            return None;
        };
        let len = self.list.entries().len();
        if self.list.order() != Order::Forward
            || len >= LIMIT
            || len - self.list.current_index() > 5
        {
            return None;
        }
        next.clone()
    }

    pub fn append_page(&mut self, cursor: &Arc<library::Cursor>, page: library::Page) -> bool {
        if !self
            .next_page()
            .is_some_and(|next| Arc::ptr_eq(&next, cursor))
        {
            return false;
        }
        self.origin = Origin::Collection(page.next.map(Arc::new));
        self.append_videos(&page.items)
    }

    fn append_videos(&mut self, cards: &[Card]) -> bool {
        let before = self.list.entries().len();
        let key = |episode: &Episode| {
            (
                episode.link.id.clone(),
                episode.link.part.unwrap_or(NonZeroU32::MIN),
            )
        };
        let mut seen: HashSet<_> = self
            .list
            .entries()
            .iter()
            .filter_map(|item| match item {
                Clip::Online(episode) => Some(key(episode)),
                Clip::Offline { .. } => None,
            })
            .collect();
        let entries = Entries::capture(cards.iter(), None);
        self.list.extend(
            entries
                .items
                .into_iter()
                .filter(|episode| seen.insert(key(episode)))
                .take(LIMIT - before)
                .map(Clip::Online),
        );
        self.list.entries().len() > before
    }

    pub fn reviewing(&self) -> bool {
        self.following
            .is_some_and(|index| self.list.current_index() < index)
    }

    pub fn list(&self) -> &Playlist<Clip> {
        &self.list
    }

    pub fn target(&self) -> Target {
        match self.list.current() {
            Clip::Online(ep) => Target::Online(self.initial.map_or_else(
                || ep.playback_link(self.from_beginning),
                |target| target.link(ep),
            )),
            Clip::Offline { key, .. } => Target::Offline(key.clone()),
        }
    }

    pub fn set_order(&mut self, order: Order) {
        self.list.set_order(order);
    }

    fn finished(&mut self, behavior: EndBehavior) -> Option<Target> {
        self.list.on_finished(behavior)?;
        if self.following.is_some() && self.list.order() == Order::Forward {
            self.following = Some(self.list.current_index());
        }
        self.initial = None;
        self.from_beginning = true;
        Some(self.target())
    }

    pub fn change(&mut self, action: Move) -> Option<Target> {
        match action {
            Move::Next => self.list.next_item(),
            Move::Previous => self.list.previous_item(),
            Move::Select(index) => self.list.select(index),
        }?;
        self.initial = None;
        self.from_beginning = !matches!(action, Move::Select(_));
        Some(self.target())
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Finish {
    Stop,
    Replay,
    Local(Destination),
    Queue(Target),
    Related(Target),
    NoRecommendation,
}

/// Only identities are carried across automatic transitions. At the limit
/// stop recommending rather than forget old IDs and enter a cycle.
#[derive(Default, Clone)]
pub struct Trail(HashSet<Bvid>);

impl Trail {
    pub fn finish(
        &mut self,
        preference: Option<EndBehavior>,
        detail: &Detail,
        part: NonZeroU32,
        queue: Option<&mut Queue>,
        related: &[Card],
        collection_order: Order,
    ) -> Finish {
        use EndBehavior::*;
        let behavior = EndBehavior::resolve(
            preference,
            queue.as_deref().is_some_and(Queue::advance_by_default),
        );
        if detail.video.interactive || behavior == Stop {
            return Finish::Stop;
        }
        if behavior == RepeatCurrent {
            return Finish::Replay;
        }
        if behavior == Related && detail.is_upload() && self.0.len() < LIMIT {
            self.0.insert(detail.video.bvid.clone());
        }
        if let Some(queue) = queue {
            if detail.is_upload()
                && let Clip::Online(entry) = queue.list.current()
                && let Some(next) =
                    entry.next_part(&detail.video, part, behavior, queue.list.entries().len())
            {
                return Finish::Local(Destination::Part(next));
            }
            if behavior == RepeatList && queue.list.entries().len() == 1 {
                return Finish::Replay;
            }
            if let Some(target) = queue.finished(behavior) {
                return Finish::Queue(target);
            }
        } else if detail.local().is_some() {
            if behavior == RepeatList {
                return Finish::Replay;
            }
        } else if let Some(next) =
            detail.collection_neighbor(part, true, behavior == RepeatList, collection_order)
        {
            return Finish::Queue(Target::Online(next.playback_link(true)));
        } else if let Some(next) = detail.after_part(part, behavior == RepeatList) {
            return match next {
                Destination::Part(id) if id == part => Finish::Replay,
                Destination::Episode(id) if detail.series().is_some_and(|s| s.selected == id) => {
                    Finish::Replay
                }
                _ => Finish::Local(next),
            };
        }
        if behavior == Advance
            && let Some(series) = detail.series()
            && let Some(next) = series.info.next_season(series.selected)
        {
            return Finish::Queue(Target::Series(app_core::pgc::SeasonLink::Season(next.id)));
        }
        if behavior == Related && detail.is_upload() {
            self.recommendation(related)
                .map_or(Finish::NoRecommendation, Finish::Related)
        } else {
            Finish::Stop
        }
    }

    fn recommendation(&self, cards: &[Card]) -> Option<Target> {
        if self.0.len() >= LIMIT {
            return None;
        }
        cards.iter().find_map(|card| {
            let Target::Online(link) = &card.target else {
                return None;
            };
            if self.0.contains(link.id.bvid()?.as_ref()) {
                return None;
            }
            let mut link = link.clone();
            link.start = Some(Duration::ZERO);
            Some(Target::Online(link))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use app_core::links::{VideoId, VideoLink};
    use std::num::{NonZeroU32, NonZeroU64};
    use std::time::Duration;

    fn video(n: u64) -> Card {
        Card {
            target: Target::Online(VideoLink {
                id: VideoId::Av(NonZeroU64::new(n).unwrap()),
                start: None,
                part: None,
            }),
            title: n.to_string(),
            owner: String::new(),
            views: None,
            duration: None,
            document: None,
            post: None,
            published: None,
            owner_id: None,
            danmaku: None,
            viewed_at: None,
            history_key: None,
            badge: None,
            cover: None,
            progress: None,
        }
    }

    fn local(n: u32) -> Row {
        Row {
            key: Key {
                bvid: Bvid::parse("BV1B7411m7LV").unwrap(),
                cid: NonZeroU64::new(u64::from(n)).unwrap(),
                kind: Kind::Video,
            },
            title: format!("part {n}"),
            cover: None,
            quality: None,
            order: (0, n),
            group: app_core::offline::GroupKey::Video(Bvid::parse("BV1B7411m7LV").unwrap()),
            state: State::Complete,
            progress: app_core::offline::Progress::default(),
            duration_ms: u64::from(n) * 1000,
            position_ms: 0,
        }
    }

    #[test]
    fn offline_rows_use_part_order_and_never_fall_back_to_online() {
        let mut rows = [local(85), local(4), local(1), local(2), local(3)];
        rows[1].state = State::Paused;
        rows[4].key.kind = Kind::Audio;
        assert!(LocalEntries::capture(&rows, Some(&rows[1].key)).is_none());
        let entries = LocalEntries::capture(&rows, Some(&rows[3].key)).unwrap();
        assert_eq!(entries.count(), 3);
        assert_eq!(entries.anchor, Some(1));
        let mut queue = entries.start(Order::Forward, true).unwrap();
        assert!(matches!(queue.target(),Target::Offline(k) if k == rows[3].key));
        assert_eq!(queue.list().current().title(), "part 2");
        assert_eq!(
            queue.list().current().duration(),
            Some(Duration::from_secs(2))
        );
        assert!(queue.list().current().cover_url(512).is_none());
        assert!(
            matches!(queue.finished(EndBehavior::Advance),Some(Target::Offline(k)) if k == rows[0].key)
        );
        assert!(queue.change(Move::Next).is_none());
        let queue = LocalEntries::capture(&rows, None)
            .unwrap()
            .start(Order::Reverse, false)
            .unwrap();
        assert_eq!(queue.list().current().title(), "音频 · part 3");
        assert!(matches!(queue.target(), Target::Offline(k) if k == rows[4].key));
    }

    #[test]
    fn same_episode_in_both_modes_does_not_cross_group_or_resume_keys() {
        let mut rows = [local(1), local(1), local(2), local(2)];
        rows[1].key.kind = Kind::Audio;
        rows[3].key.kind = Kind::Audio;
        assert_ne!(rows[0].key.storage_id(), rows[1].key.storage_id());
        assert_eq!(LocalEntries::capture(&rows, None).unwrap().count(), 4);
        for at in 0..=1 {
            let entries = LocalEntries::capture(&rows, Some(&rows[at].key)).unwrap();
            assert_eq!(entries.count(), 2);
            let mut queue = entries.start(Order::Forward, true).unwrap();
            assert!(matches!(queue.target(), Target::Offline(k) if k == rows[at].key));
            assert!(
                matches!(queue.change(Move::Next), Some(Target::Offline(k)) if k == rows[at+2].key)
            );
        }
    }

    #[test]
    fn offline_groups_require_both_identity_and_kind_and_follow_server_order() {
        use app_core::{download::GroupKind, offline::GroupKey};
        let mut rows = [local(1), local(2), local(3), local(4)];
        let first = GroupKey::Album(GroupKind::Bangumi, NonZeroU64::MIN);
        rows[0].group = first.clone();
        rows[0].order.0 = 10;
        rows[1].group = GroupKey::Album(GroupKind::Collection, NonZeroU64::MIN);
        rows[2].group = first;
        rows[3].group = GroupKey::Album(GroupKind::Bangumi, NonZeroU64::new(2).unwrap());
        let entries = LocalEntries::capture(&rows, Some(&rows[0].key)).unwrap();
        assert_eq!(entries.count(), 2);
        let mut queue = entries.start(Order::Forward, false).unwrap();
        assert_eq!(queue.list().current().title(), "part 3");
        assert!(matches!(queue.change(Move::Next),Some(Target::Offline(k)) if k == rows[0].key));
    }

    #[test]
    fn long_offline_group_bounds_memory_and_keeps_the_chosen_anchor() {
        let rows = (1..=1000).map(local).collect::<Vec<_>>();
        let all = LocalEntries::capture(&rows, None).unwrap();
        assert!(all.truncated);
        assert_eq!(all.count(), LIMIT);
        let batch = LocalEntries::capture(&rows, Some(&rows[998].key)).unwrap();
        assert!(batch.truncated);
        assert_eq!(batch.count(), LIMIT);
        let mut queue = batch.start(Order::Forward, true).unwrap();
        assert_eq!(queue.list().current().title(), "part 999");
        assert!(matches!(queue.change(Move::Next),Some(Target::Offline(k)) if k == rows[999].key));
    }

    #[test]
    fn feed_keeps_the_clicked_video_and_respects_playback_preferences() {
        let cards = [video(1), video(2), video(3)];
        let mut queue = Entries::capture(cards.iter(), Some(1)).feed().unwrap();
        assert_eq!(queue.target(), cards[1].target);
        assert!(!queue.play_immediately());
        assert!(!queue.advance_by_default());
        assert_eq!(queue.change(Move::Select(2)), Some(cards[2].target.clone()));
        assert!(
            Entries::capture(cards[..1].iter(), Some(0))
                .feed()
                .is_none()
        );
        let explicit = Entries::capture(cards.iter(), Some(1))
            .build(Start::Here, None)
            .unwrap();
        assert!(explicit.play_immediately() && explicit.advance_by_default());
    }

    #[test]
    fn collection_starts_at_selection_and_advances_only_to_the_end() {
        let cards = [video(1), video(2), video(3)];
        let mut queue = Entries::capture(cards.iter(), Some(1))
            .collection(None)
            .unwrap();
        assert_eq!(queue.target(), cards[1].target);
        assert_eq!(queue.list().entries().len(), 3);
        assert!(!queue.play_immediately());
        let advance = queue.advance_by_default();
        let default = EndBehavior::resolve(None, advance);
        let stop = EndBehavior::resolve(Some(EndBehavior::Stop), advance);
        assert_eq!(queue.finished(stop), None);
        assert!(queue.finished(default).is_some());
        assert_eq!(queue.list().current_index(), 2);
        assert_eq!(queue.finished(default), None);
    }

    #[test]
    fn collection_appends_new_videos_in_order_without_restarting_the_selection() {
        let cards = [video(1), video(2)];
        let mut queue = Entries::capture(cards.iter(), Some(1))
            .collection(None)
            .unwrap();
        let mut note = video(3);
        note.target = Target::Note(NonZeroU64::MIN);
        assert!(queue.append_videos(&[video(2), note, video(5), video(4), video(5)]));
        assert_eq!(queue.list().current_index(), 1);
        assert_eq!(queue.target(), cards[1].target);
        assert_eq!(queue.finished(EndBehavior::Advance).unwrap().key(), "av5/1");
        assert_eq!(queue.finished(EndBehavior::Advance).unwrap().key(), "av4/1");
        assert!(queue.finished(EndBehavior::Advance).is_none());
    }

    #[test]
    fn listen_from_start_follows_the_desktop_audio_action() {
        let cards = [video(1), video(2), video(3)];
        let mut queue = Entries::capture(cards.iter(), Some(2))
            .build(Start::Audio, None)
            .unwrap();
        assert!(queue.start_audio() && queue.from_beginning);
        assert_eq!(queue.target().key(), "av1/1");
        assert_eq!(queue.finished(EndBehavior::Advance).unwrap().key(), "av2/1");
    }

    #[test]
    fn reverse_uses_shared_order_and_stops_without_wrapping() {
        let cards = [video(1), video(2), video(3)];
        let mut queue = Entries::capture(cards.iter(), None)
            .build(Start::Reverse, None)
            .unwrap();
        assert_eq!(queue.target().key(), "av3/1");
        assert_eq!(queue.finished(EndBehavior::Advance).unwrap().key(), "av2/1");
        assert_eq!(queue.change(Move::Previous).unwrap().key(), "av3/1");
        assert_eq!(queue.change(Move::Select(0)).unwrap().key(), "av1/1");
        assert!(queue.finished(EndBehavior::Advance).is_none());
        assert_eq!(queue.list().current_index(), 0);
    }

    #[test]
    fn changing_order_preserves_current_and_wraps_in_the_new_order() {
        let cards = [video(1), video(2), video(3)];
        let mut queue = Entries::capture(cards.iter(), Some(0))
            .build(Start::Here, None)
            .unwrap();
        queue.set_order(Order::Reverse);
        assert_eq!(queue.target().key(), "av1/1");
        assert!(queue.finished(EndBehavior::Stop).is_none());
        assert_eq!(
            queue.finished(EndBehavior::RepeatList).unwrap().key(),
            "av3/1"
        );
        queue.set_order(Order::Shuffle);
        assert_eq!(queue.target().key(), "av3/1");
        let next = queue.finished(EndBehavior::Advance).unwrap();
        assert_ne!(next.key(), "av3/1");
        let last = queue.finished(EndBehavior::Advance).unwrap();
        assert_ne!(next, last);
        assert_ne!(last.key(), "av3/1");
        assert_eq!(
            queue.finished(EndBehavior::RepeatList).unwrap().key(),
            "av3/1"
        );
    }

    #[test]
    fn recommendations_skip_seen_ids_other_routes_and_old_resume_points() {
        let mut cards = [video(1), video(2), video(3)];
        cards[1].target = Target::Live(NonZeroU64::MIN);
        let mut trail = Trail::default();
        let id = |n| Bvid::from_aid(NonZeroU64::new(n).unwrap()).unwrap();
        trail.0.insert(id(1));
        let Target::Online(link) = trail.recommendation(&cards).unwrap() else {
            panic!()
        };
        assert_eq!(link.id.bvid().unwrap().as_ref(), &id(3));
        assert_eq!(link.start, Some(Duration::ZERO));
        trail.0.insert(id(3));
        assert!(trail.recommendation(&cards).is_none());
        trail.0.extend((1..=LIMIT as u64).map(id));
        assert!(trail.recommendation(&[video(1000)]).is_none());
    }

    #[test]
    fn collection_starts_at_the_saved_episode_without_moving_explicit_selections() {
        let cards = [video(1), video(2), video(3)];
        let items = Entries::capture(cards.iter(), None).items;
        let target = Continuation::Resume {
            index: 1,
            part: NonZeroU32::new(2),
            position: Duration::from_secs(19),
        };
        let mut queue = Queue::continuing(items, target).unwrap();
        assert_eq!(queue.list().current_index(), 1);
        assert!(
            matches!(queue.target(), Target::Online(link) if link.part == NonZeroU32::new(2) && link.start == Some(Duration::from_secs(19)))
        );
        assert!(
            matches!(queue.change(Move::Select(0)), Some(Target::Online(link)) if link.start.is_none())
        );
        assert_eq!(queue.list().current_index(), 0);
        assert!(queue.reviewing());
    }

    #[test]
    fn continue_honors_requested_part_and_only_resumes_the_initial_item() {
        let mut first = video(1);
        let mut second = first.clone();
        first.target = Target::Online(
            crate::catalog::direct("https://www.bilibili.com/video/BV1B7411m7LV?p=1").unwrap(),
        );
        second.target = Target::Online(
            crate::catalog::direct("https://www.bilibili.com/video/BV1B7411m7LV?p=2").unwrap(),
        );
        let cards = [first, second, video(3)];
        let point = Continuation::Resume {
            index: 1,
            part: NonZeroU32::new(2),
            position: Duration::from_secs(42),
        };
        let mut queue = Entries::capture(cards.iter(), None)
            .build(Start::Continue, Some(point))
            .unwrap();
        assert_eq!(queue.list().current_index(), 1);
        assert!(
            matches!(queue.target(), Target::Online(link) if link.start == Some(Duration::from_secs(42)) && link.part == NonZeroU32::new(2))
        );
        assert!(
            matches!(queue.finished(EndBehavior::Advance), Some(Target::Online(link)) if link.start == Some(Duration::ZERO))
        );
    }

    #[test]
    fn only_videos_are_queued_and_far_anchors_are_never_displaced() {
        let mut cards = (1..=1100).map(video).collect::<Vec<_>>();
        cards[0].target = Target::Live(NonZeroU64::MIN);
        let batch = Entries::capture(cards.iter(), Some(544));
        assert!(batch.truncated);
        assert_eq!(batch.items().len(), LIMIT);
        let queue = batch.build(Start::Here, None).unwrap();
        assert_eq!(queue.target().key(), "av545/1");
        let batch = Entries::capture(cards.iter(), Some(3));
        assert_eq!(batch.anchor(), Some(2));
        assert!(
            Entries::capture(cards[..1].iter(), None)
                .build(Start::First, None)
                .is_err()
        );
        let mut queue = Entries::capture(cards[1..3].iter(), None)
            .build(Start::First, None)
            .unwrap();
        assert!(!queue.watch_later);
        queue.watch_later = true;
        assert_eq!(queue.finished(EndBehavior::Advance).unwrap().key(), "av3/1");
        assert!(queue.watch_later);
        assert_eq!(queue.change(Move::Previous).unwrap().key(), "av2/1");
        assert!(queue.watch_later);
    }
}
