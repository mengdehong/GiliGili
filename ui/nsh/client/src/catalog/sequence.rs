//! Local sequence navigation. A season has multiple independent sections.
//! Never step from the last regular episode into extras or trailers.
use super::*;
use media_core::playlist::Order;
use ui_model::playlist::playback_position;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Destination {
    Part(NonZeroU32),
    Episode(NonZeroU64),
}

impl Detail {
    pub fn adjacent(
        &self,
        part: NonZeroU32,
        forward: bool,
        automatic: bool,
    ) -> Option<Destination> {
        self.destination(part, forward, automatic, false)
    }

    pub(crate) fn after_part(&self, part: NonZeroU32, repeat: bool) -> Option<Destination> {
        self.destination(part, true, true, repeat)
    }

    fn destination(
        &self,
        part: NonZeroU32,
        forward: bool,
        automatic: bool,
        repeat: bool,
    ) -> Option<Destination> {
        match &self.content {
            Content::Upload if !self.video.interactive => {
                let i = self.video.parts.iter().position(|p| p.number == part)?;
                let next = step(i, self.video.parts.len(), forward, repeat)?;
                let target = self.video.parts.get(next)?.number;
                (target != part || next == i).then_some(Destination::Part(target))
            }
            Content::Series(series) => {
                let (section, at) = *series.order.get(series.active_index())?;
                let group = series.info.sections.get(section)?;
                let episode = neighbor(
                    &group.episodes,
                    at,
                    series.selected,
                    forward,
                    automatic,
                    repeat,
                )?;
                Some(Destination::Episode(episode.id))
            }
            _ => None,
        }
    }

    pub fn collection_neighbor(
        &self,
        part: NonZeroU32,
        forward: bool,
        repeat: bool,
        order: Order,
    ) -> Option<&app_core::Episode> {
        if !self.is_upload() || self.video.interactive || self.video.parts.len() != 1 {
            return None;
        }
        let episodes = &self.video.collection.as_ref()?.episodes;
        if episodes.len() < 2 {
            return None;
        }
        let position = |index| playback_position(index, episodes.len(), order);
        let row = position(self.collection_index(part)?);
        episodes.get(position(step(row, episodes.len(), forward, repeat)?))
    }

    pub fn collection_index(&self, part: NonZeroU32) -> Option<usize> {
        let group = self.video.collection.as_ref()?;
        let cid = self.video.part(Some(part)).ok()?.cid;
        group
            .episodes
            .iter()
            .position(|item| item.cid == Some(cid))
            .or_else(|| {
                group.episodes.iter().position(|item| {
                    item.link.id.bvid().as_deref() == Some(&self.video.bvid)
                        && item.link.part.is_none_or(|n| n == part)
                })
            })
    }
}

// A blocked neighbor is not the end of a list. Only wrap at the final
// entry, and apply the same rights checks to the first one.
fn step(at: usize, len: usize, forward: bool, repeat: bool) -> Option<usize> {
    let next = at.checked_add_signed(if forward { 1 } else { -1 })?;
    if forward && repeat && next == len {
        return Some(0);
    }
    (next < len).then_some(next)
}

fn neighbor(
    entries: &[app_core::pgc::SeasonEpisode],
    at: usize,
    selected: NonZeroU64,
    forward: bool,
    automatic: bool,
    repeat: bool,
) -> Option<&app_core::pgc::SeasonEpisode> {
    if entries.get(at)?.id != selected {
        return None;
    }
    let index = step(at, entries.len(), forward, repeat)?;
    let next = entries.get(index)?;
    if (next.id == selected && index != at) || next.bvid.is_none() || next.cid.is_none() {
        return None;
    }
    if automatic && (next.restriction.is_some() || next.preview.is_some()) {
        return None;
    }
    Some(next)
}

impl Series {
    pub fn section_name(&self, index: usize) -> Option<&str> {
        let (section, at) = *self.order.get(index)?;
        let name = &self.info.sections.get(section)?.title;
        (at == 0 && !name.is_empty()).then_some(name)
    }

    pub fn active_season(&self) -> Option<usize> {
        self.info
            .seasons
            .iter()
            .position(|work| work.id == self.info.id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use app_core::{links::Bvid, pgc::SeasonEpisode, streams::PlaybackRestriction};

    fn episode(number: u64) -> SeasonEpisode {
        let id = NonZeroU64::new(number).unwrap();
        SeasonEpisode {
            id,
            title: String::new(),
            cover: None,
            badge: None,
            restriction: None,
            preview: None,
            aid: Some(id),
            bvid: Bvid::from_aid(id),
            cid: Some(id),
            duration_ms: 60_000,
        }
    }

    #[test]
    fn a_loop_checks_eligibility_before_wrap_and_cannot_jump_over_a_restriction() {
        let mut entries = [episode(1), episode(2), episode(3)];
        let id = entries[2].id;
        assert_eq!(
            neighbor(&entries, 2, id, true, true, true).unwrap().id,
            entries[0].id
        );
        entries[0].preview = Some("试看".into());
        assert!(neighbor(&entries, 2, id, true, true, true).is_none());
        entries[1].restriction = Some(PlaybackRestriction::Membership);
        assert!(neighbor(&entries, 0, entries[0].id, true, true, true).is_none());
        assert_eq!(
            neighbor(&entries[2..], 0, id, true, true, true).unwrap().id,
            id
        );
    }

    #[test]
    fn neighbors_stay_in_section_and_require_identity_and_rights_for_auto_advance() {
        let mut entries = [episode(1), episode(2)];
        let (first, second) = (entries[0].id, entries[1].id);
        assert!(neighbor(&entries, 0, first, false, false, false).is_none());
        assert!(neighbor(&entries, 1, second, true, true, false).is_none());
        assert!(neighbor(&entries, 0, second, true, true, false).is_none());
        assert_eq!(
            neighbor(&entries, 0, first, true, true, false).unwrap().id,
            second
        );
        assert_eq!(
            neighbor(&entries, 1, second, false, false, false)
                .unwrap()
                .id,
            first
        );
        entries[1].preview = Some("预览".into());
        assert!(neighbor(&entries, 0, first, true, true, false).is_none());
        entries[1].preview = None;
        entries[1].restriction = Some(PlaybackRestriction::Membership);
        assert!(neighbor(&entries, 0, first, true, true, false).is_none());
        assert!(neighbor(&entries, 0, first, true, false, false).is_some());
        entries[1].cid = None;
        assert!(neighbor(&entries, 0, first, true, false, false).is_none());
    }
}
