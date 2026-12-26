//! Reuse the desktop episode picker. A selection carries no cookies, signed
//! tracks or network request handles. Only committing a batch mutates storage.
use std::{collections::BTreeSet, num::NonZeroU32};

use app_core::{
    RequestError,
    accounts::{Identity, Purpose},
    download::{self, Catalog, Episode, EpisodeIndex, Picker, Quality},
    links::{VideoId, VideoLink},
    offline::{Entry, Kind, Options},
};

use super::{Downloads, failure, queue_error};
use crate::catalog::Detail;

const MAX_EPISODES: usize = 4096;
const MAX_TASKS: usize = 1000;
pub const MAX_BATCH: usize = 100;

pub struct Selection {
    picker: Picker,
    initial_group: Option<usize>,
    kind: Kind,
    available: BTreeSet<EpisodeIndex>,
    other: BTreeSet<EpisodeIndex>,
    identity: Identity,
    video: Formats,
    audio: Formats,
    with_info: bool,
}

pub struct Batch {
    episodes: Vec<Episode>,
    options: Options,
    identity: Identity,
}

#[derive(Clone, PartialEq, Eq)]
pub struct Item {
    pub title: String,
    pub duration_ms: u64,
    pub current: bool,
    pub available: bool,
    pub selected: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Group,
    Quality,
    Audio,
}

struct Format {
    id: u32,
    label: String,
    size: Option<u64>,
}

#[derive(Default)]
struct Formats {
    choices: Vec<Format>,
    index: usize,
}

impl Formats {
    fn from_tracks(tracks: Vec<Quality>, preferred: Option<u32>) -> Self {
        let mut choices = Vec::<Format>::new();
        for q in tracks.into_iter().take(64) {
            if q.tracks.is_empty() || choices.iter().any(|c| c.id == q.id) {
                continue;
            }
            let label = if q.label.trim().is_empty() {
                format!("档位 {}", q.id)
            } else {
                q.label.chars().take(64).collect()
            };
            let size = q
                .tracks
                .iter()
                .try_fold(0u64, |sum, track| sum.checked_add(track.size?));
            choices.push(Format {
                id: q.id,
                label,
                size,
            });
        }
        let index = choices
            .iter()
            .position(|f| Some(f.id) == preferred)
            .unwrap_or_default();
        Self { choices, index }
    }

    fn selected(&self) -> Option<&Format> {
        self.choices.get(self.index)
    }

    fn options(&self) -> Vec<String> {
        self.choices
            .iter()
            .map(|choice| choice.label.clone())
            .collect()
    }

    fn choose(&mut self, index: usize) {
        if index < self.choices.len() {
            self.index = index;
        }
    }
}

impl Selection {
    fn new(
        catalog: Catalog,
        queued: &[Entry],
        identity: Identity,
        video: Formats,
        audio: Formats,
    ) -> Self {
        let kind = if video.selected().is_some() {
            Kind::Video
        } else {
            Kind::Audio
        };
        let other = if kind == Kind::Video {
            Kind::Audio
        } else {
            Kind::Video
        };
        let available = kind.available(&catalog, queued);
        let other = other.available(&catalog, queued);
        let picker = Picker::new(catalog);
        let initial_group = if picker.in_parts() {
            None
        } else {
            picker.group()
        };
        Self {
            initial_group,
            picker,
            kind,
            available,
            other,
            identity,
            video,
            audio,
            with_info: true,
        }
    }

    pub fn audio_only(&self) -> bool {
        self.kind == Kind::Audio
    }

    pub fn toggle_kind(&mut self) -> Result<(), &'static str> {
        self.kind = match self.kind {
            Kind::Video if self.audio.selected().is_none() => return Err("当前片源没有独立音轨"),
            Kind::Audio if self.video.selected().is_none() => return Err("当前片源没有可下载画质"),
            Kind::Video => Kind::Audio,
            Kind::Audio => Kind::Video,
        };
        std::mem::swap(&mut self.available, &mut self.other);
        Ok(())
    }

    fn selected(&self) -> impl Iterator<Item = &EpisodeIndex> {
        self.picker.selected().intersection(&self.available)
    }

    pub fn count(&self) -> usize {
        self.selected().count()
    }
    pub fn visible(&self) -> usize {
        self.picker.visible().len()
    }
    pub fn searchable(&self) -> bool {
        self.picker.needs_search()
    }
    pub fn filter(&mut self, term: &str) {
        self.picker
            .filter(&term.chars().take(80).collect::<String>());
    }

    pub fn current_index(&self) -> Option<usize> {
        self.picker
            .visible()
            .iter()
            .position(|id| *id == self.picker.catalog().selected)
    }

    pub fn item(&self, index: usize) -> Option<Item> {
        let id = *self.picker.visible().get(index)?;
        let ep = self.picker.catalog().episode(id)?;
        let name = if ep.title.trim().is_empty() {
            &ep.video_title
        } else {
            &ep.title
        };
        let name = name.chars().take(256).collect::<String>();
        let title = if self.picker.in_parts() {
            format!("P{}   {name}", ep.part)
        } else {
            name
        };
        Some(Item {
            title,
            duration_ms: ep.duration_ms,
            current: self.picker.catalog().selected == id,
            available: self.available.contains(&id),
            selected: self.available.contains(&id) && self.picker.selected().contains(&id),
        })
    }

    pub fn toggle(&mut self, index: usize, range: bool) -> bool {
        let Some(id) = self.picker.visible().get(index).copied() else {
            return false;
        };
        self.picker.check(
            id,
            !self.picker.selected().contains(&id),
            range,
            &self.available,
        )
    }

    pub fn select_all(&mut self) {
        self.picker.check_visible(&self.available);
    }
    pub fn only_current(&mut self) -> bool {
        if !self.available.contains(&self.picker.catalog().selected) {
            return false;
        }
        if let Some(group) = self.initial_group {
            self.picker.show_group(group);
        } else {
            self.picker.show_parts();
        }
        self.picker.filter("");
        self.picker.only_current(&self.available);
        true
    }
    pub fn clear(&mut self) {
        self.picker.clear();
    }

    pub fn include_info(&self) -> bool {
        self.with_info
    }
    pub fn toggle_info(&mut self) {
        self.with_info = !self.with_info;
    }

    pub fn duration_ms(&self) -> u64 {
        self.selected()
            .filter_map(|id| self.picker.catalog().episode(*id))
            .fold(0u64, |sum, ep| sum.saturating_add(ep.duration_ms))
    }

    /// The server only supplied sizes for the item requesting the catalog.
    pub fn current_bytes(&self) -> Option<u64> {
        if self.count() != 1 || self.selected().next() != Some(&self.picker.catalog().selected) {
            return None;
        }
        if self.audio_only() {
            return self.audio.selected()?.size;
        }
        let video = self.video.selected()?.size?;
        match self.audio.selected() {
            None => Some(video),
            Some(audio) => video.checked_add(audio.size?),
        }
    }

    pub fn label(&self, field: Field) -> &str {
        match field {
            Field::Audio => self
                .audio
                .selected()
                .map_or("内嵌音频", |entry| entry.label.as_str()),
            Field::Quality if self.audio_only() => "仅音频",
            Field::Quality => self
                .video
                .selected()
                .map_or("画质", |entry| entry.label.as_str()),
            Field::Group if self.picker.in_parts() => "本视频分 P",
            Field::Group => self
                .picker
                .group()
                .and_then(|i| self.picker.catalog().groups.get(i))
                .map_or("分集", |g| g.title.as_str()),
        }
    }

    pub fn choices(&self, field: Field) -> (Vec<String>, usize) {
        match field {
            Field::Audio => (self.audio.options(), self.audio.index),
            Field::Quality => (self.video.options(), self.video.index),
            Field::Group => {
                let parts = self.picker.has_parts();
                let labels = parts
                    .then(|| "本视频分 P".to_owned())
                    .into_iter()
                    .chain(
                        self.picker
                            .catalog()
                            .groups
                            .iter()
                            .map(|g| g.title.chars().take(160).collect()),
                    )
                    .collect();
                let index = if self.picker.in_parts() {
                    0
                } else {
                    self.picker.group().unwrap_or_default() + usize::from(parts)
                };
                (labels, index)
            }
        }
    }

    pub fn choose(&mut self, field: Field, index: usize) {
        match field {
            Field::Audio => self.audio.choose(index),
            Field::Quality => self.video.choose(index),
            Field::Group if self.picker.has_parts() && index == 0 => {
                self.picker.show_parts();
            }
            Field::Group => {
                self.picker
                    .show_group(index - usize::from(self.picker.has_parts()));
            }
        }
    }

    pub fn batch(&self) -> Result<Batch, &'static str> {
        if self.count() == 0 {
            return Err("请选择需要下载的分集");
        }
        if self.count() > MAX_BATCH {
            return Err("每批最多下载 100 集，请缩小选区");
        }
        let options = self
            .kind
            .options(
                self.video.selected().map(|v| v.id),
                self.audio.selected().map(|a| a.id),
                self.with_info,
            )
            .ok_or("所选格式不可用，请重新选择")?;
        let episodes = self
            .selected()
            .filter_map(|id| self.picker.catalog().episode(*id).cloned())
            .collect::<Vec<_>>();
        if episodes.len() != self.count() {
            return Err("分集目录已变更，请重新打开");
        }
        Ok(Batch {
            episodes,
            options,
            identity: self.identity,
        })
    }
}

impl Downloads {
    pub fn selection(
        &self,
        detail: &Detail,
        part: NonZeroU32,
        preferred: (u32, Option<u32>),
    ) -> Result<Selection, RequestError> {
        if detail.local().is_some() || !self.0.shared.lock()?.lifecycle.is_foreground() {
            return Err(failure("请在前台打开在线内容。"));
        }
        let video = &detail.video;
        let selected = video.part(Some(part)).map_err(RequestError::Unavailable)?;
        let episode = detail.series().map(|series| series.selected);
        let source = if let Some(id) = episode {
            download::Source::Episode(id)
        } else if video.redirected_episode.is_none() {
            download::Source::Video(VideoLink {
                id: VideoId::Bv(video.bvid.clone()),
                part: Some(part),
                start: None,
            })
        } else {
            return Err(failure("请从番剧入口下载此内容。"));
        };
        let app = &self.0.app;
        let account = app.playback_account()?;
        let identity = account.uid.map_or(Identity::Guest, Identity::Saved);
        let api = app.downloads();
        let catalog = api.download_catalog(&source, account.cookie.as_ref())?;
        if catalog.entries().count() > MAX_EPISODES
            || catalog.groups.len() > 256
            || catalog
                .groups
                .iter()
                .map(|g| g.episodes.len())
                .sum::<usize>()
                > MAX_EPISODES * 4
        {
            return Err(failure("目录过大，请选择较小的分组。"));
        }
        let reference = catalog
            .episode(catalog.selected)
            .filter(|ep| {
                ep.bvid == video.bvid
                    && ep.cid == selected.cid
                    && ep.episode_id == episode
                    && ep.part == part
            })
            .ok_or_else(|| failure("分集目录已变化，请重新打开此内容。"))?;
        // Request the downloadable variants for one reference. The desktop
        // adapter verifies entitlement and rejects previews for each transfer.
        let streams = api.download_streams(reference, 127, account.cookie.as_ref())?;
        let video = Formats::from_tracks(streams.video, Some(preferred.0));
        let audio = Formats::from_tracks(streams.audio, preferred.1);
        if video.selected().is_none() && audio.selected().is_none() {
            return Err(failure("没有可下载的媒体轨道。"));
        }
        app.verify_reader(Purpose::Playback, identity)?;
        let queue = self.0.shared.lock()?;
        Ok(Selection::new(
            catalog,
            queue.store.entries(),
            identity,
            video,
            audio,
        ))
    }

    /// Called on the serial writer, after explicit confirmation. Recheck the
    /// identity and queue under the same conditions as a single-item insert.
    pub fn enqueue(&self, mut batch: Batch) -> Result<usize, RequestError> {
        self.0
            .app
            .verify_reader(Purpose::Playback, batch.identity)?;
        let mut queue = self.0.shared.lock()?;
        if !queue.lifecycle.is_foreground() {
            return Err(failure("应用已离开前台，未添加下载。"));
        }
        batch
            .episodes
            .retain(|ep| queue.store.get(&batch.options.kind().key(ep)).is_none());
        if batch.episodes.is_empty() {
            return Ok(0);
        }
        if queue.store.entries().len() + batch.episodes.len() > MAX_TASKS {
            return Err(failure("任务总数将超过 1000，请减少选择或移除旧任务。"));
        }
        let count = queue
            .store
            .enqueue(batch.episodes, batch.options, batch.identity, &self.0.root)
            .map_err(queue_error)?;
        drop(queue);
        self.0.shared.wake.notify_one();
        Ok(count)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use app_core::links::Bvid;
    use std::num::NonZeroU64;

    fn episode(no: u32) -> Episode {
        Episode {
            bvid: Bvid::parse("BV1B7411m7LV").unwrap(),
            aid: None,
            cid: NonZeroU64::new(u64::from(no)).unwrap(),
            part: NonZeroU32::new(no).unwrap(),
            episode_id: None,
            title: format!("章节 {no}"),
            video_title: "课程".into(),
            cover: None,
            duration_ms: 120_000,
            group: None,
        }
    }

    fn media() -> Formats {
        Formats {
            choices: vec![
                Format {
                    id: 16,
                    label: "360".into(),
                    size: Some(100),
                },
                Format {
                    id: 32,
                    label: "480".into(),
                    size: Some(300),
                },
            ],
            index: 0,
        }
    }

    fn selection(queued: &[u32]) -> Selection {
        let current = episode(3);
        let catalog = Catalog::new(
            (1..=110).map(episode).collect(),
            vec![("附录".into(), vec![episode(10), episode(111)])],
            (&current.bvid, current.cid),
        )
        .unwrap();
        let queued: Vec<_> = queued
            .iter()
            .map(|&i| {
                Entry::new(
                    episode(i),
                    Options::Video {
                        video: 16,
                        audio: None,
                        play_info: false,
                    },
                    Identity::Guest,
                    Default::default(),
                )
            })
            .collect();
        Selection::new(catalog, &queued, Identity::Guest, media(), media())
    }

    #[test]
    fn filtered_selection_retains_other_groups_and_omits_preexisting_tasks() {
        let mut s = selection(&[2, 111]);
        assert_eq!(s.current_index(), Some(2));
        assert_eq!(s.current_bytes(), Some(200));
        s.choose(Field::Quality, 1);
        assert_eq!(s.current_bytes(), Some(400));
        assert!(!s.toggle(1, false));
        s.filter("P85");
        assert_eq!(s.visible(), 1);
        s.select_all();
        assert_eq!(s.count(), 2);
        assert_eq!(s.duration_ms(), 240_000);
        assert!(s.current_bytes().is_none());
        s.choose(Field::Group, 1);
        assert_eq!(s.visible(), 2);
        s.select_all();
        s.toggle_info();
        let batch = s.batch().unwrap();
        assert_eq!(
            batch
                .episodes
                .iter()
                .map(|e| e.part.get())
                .collect::<Vec<_>>(),
            [3, 10, 85]
        );
        assert!(matches!(
            batch.options,
            Options::Video {
                video: 32,
                audio: Some(16),
                play_info: false
            }
        ));
        assert!(s.only_current());
        assert_eq!(s.count(), 1);
        assert_eq!(s.current_index(), Some(2));
    }

    #[test]
    fn switching_kind_uses_its_own_queue_and_never_substitutes_video() {
        let mut s = selection(&[3]);
        assert_eq!(s.count(), 0);
        s.toggle_kind().unwrap();
        assert_eq!(s.count(), 1);
        assert!(s.item(2).unwrap().selected);
        assert_eq!(s.current_bytes(), Some(100));
        s.choose(Field::Audio, 1);
        assert_eq!(s.current_bytes(), Some(300));
        assert!(matches!(
            s.batch().unwrap().options,
            Options::Audio { audio_quality: 32 }
        ));
        s.toggle_kind().unwrap();
        assert_eq!(s.count(), 0);
        assert!(!s.item(2).unwrap().selected);
        assert!(s.batch().is_err());
        s.audio = Formats::default();
        assert!(s.toggle_kind().is_err());
        assert!(!s.audio_only());
    }

    #[test]
    fn range_respects_existing_entries_and_overflow_never_creates_a_partial_batch() {
        let mut s = selection(&[2, 3]);
        assert_eq!(s.count(), 0);
        assert!(!s.only_current());
        assert!(s.toggle(0, false));
        assert!(s.toggle(5, true));
        assert_eq!(s.count(), 4);
        s.select_all();
        assert_eq!(s.count(), 108);
        assert!(s.batch().is_err());
        s.clear();
        assert!(s.batch().is_err());
    }
}
