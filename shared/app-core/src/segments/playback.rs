//! Playback decisions for official opening/ending markers and voluntary
//! community segments. Times are seconds on the active media timeline.
use super::{Behavior, CommunitySegment, Interval, PgcSegment, Policy, Preferences, SegmentSpec};

#[derive(Default)]
pub struct Clips {
    pub community: Vec<CommunitySegment>,
    pub pgc: Vec<PgcSegment>,
}

#[derive(Clone, Copy)]
pub enum Clip<'a> {
    Community(&'a CommunitySegment),
    Pgc(PgcSegment),
}

#[derive(PartialEq)]
enum ClipKey {
    Community(String),
    Unidentified(SegmentSpec),
    Pgc(PgcSegment),
}

impl Clip<'_> {
    fn behavior(self, duration: f64) -> Option<Behavior> {
        if !duration.is_finite() || duration <= 0. {
            return None;
        }
        let behavior = match self {
            Self::Community(segment) => segment.spec.behavior(),
            Self::Pgc(segment) => Behavior::Skip(segment.interval),
        };
        let bounded = |interval: Interval| Interval::new(interval.start(), interval.end().min(duration));
        match behavior {
            Behavior::Skip(interval) => bounded(interval).map(Behavior::Skip),
            Behavior::Mute(interval) => bounded(interval).map(Behavior::Mute),
            Behavior::Poi(point) if point > duration => None,
            Behavior::Full | Behavior::Poi(_) => Some(behavior),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Community(segment) => segment.spec.category().label(),
            Self::Pgc(segment) => segment.kind.label(),
        }
    }

    fn policy(self, prefs: &Preferences, behavior: Behavior) -> Policy {
        let policy = match self {
            Self::Community(segment) if prefs.enabled => prefs.for_category(segment.spec.category()),
            Self::Community(_) => Policy::Disabled,
            Self::Pgc(segment) => prefs.for_pgc(segment.kind),
        };
        if policy != Policy::Disabled
            && let Some(interval) = behavior.interval()
            && (matches!(self, Self::Community(_))
                && interval.end() - interval.start() < prefs.min_duration)
        {
            return Policy::ShowOnly;
        }
        policy
    }

    fn key(self) -> ClipKey {
        match self {
            Self::Community(segment) => match &segment.uuid {
                Some(id) => ClipKey::Community(id.clone()),
                None => ClipKey::Unidentified(segment.spec),
            },
            Self::Pgc(segment) => ClipKey::Pgc(segment),
        }
    }

    fn matches(self, key: &ClipKey) -> bool {
        match (self, key) {
            (Self::Community(segment), ClipKey::Community(id)) => segment.uuid.as_ref() == Some(id),
            (Self::Community(segment), ClipKey::Unidentified(spec)) => {
                segment.uuid.is_none() && &segment.spec == spec
            }
            (Self::Pgc(segment), ClipKey::Pgc(candidate)) => &segment == candidate,
            _ => false,
        }
    }
}

impl Clips {
    pub fn visible<'a>(
        &'a self,
        prefs: &'a Preferences,
        duration: f64,
    ) -> impl Iterator<Item = (Clip<'a>, Behavior, Policy)> {
        self.community
            .iter()
            .map(Clip::Community)
            .chain(self.pgc.iter().copied().map(Clip::Pgc))
            .filter_map(move |clip| {
                let behavior = clip.behavior(duration)?;
                let policy = clip.policy(prefs, behavior);
                (policy != Policy::Disabled).then_some((clip, behavior, policy))
            })
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Effect {
    Skip(f64),
    Mute(bool),
}

#[derive(Default)]
pub struct SegmentRun {
    consumed: Vec<ClipKey>,
    once_mutes: Vec<Interval>,
    manual_mute: Option<Interval>,
    muted: bool,
    last_skip: Option<(f64, u64)>,
}

impl SegmentRun {
    pub fn effect_at(
        &mut self,
        clips: &Clips,
        prefs: &Preferences,
        position: f64,
        duration: f64,
        seek_revision: u64,
        playing: bool,
    ) -> Effect {
        if playing && let Some(end) = self.skip_target(clips, prefs, position, duration, seek_revision) {
            return Effect::Skip(end);
        }
        Effect::Mute(self.mute_at(clips, prefs, position, duration, playing))
    }

    /// A different server may reuse community IDs. Official episode markers
    /// and their once-only state are independent of the community source.
    pub fn forget_community(&mut self) {
        self.consumed.retain(|key| matches!(key, ClipKey::Pgc(_)));
    }

    pub fn did_skip(&mut self, end: f64, seek_revision: u64) {
        self.last_skip = Some((end, seek_revision));
    }

    /// Explicit seeks re-arm AlwaysSkip without forgetting SkipOnce.
    pub fn seek_started(&mut self) {
        self.last_skip = None;
    }

    pub fn set_muted(&mut self, muted: bool) -> bool {
        std::mem::replace(&mut self.muted, muted) != muted
    }

    pub fn clear_mutes(&mut self) {
        self.manual_mute = None;
        self.once_mutes.clear();
    }

    pub fn manual_mute(&mut self, interval: Interval) {
        self.manual_mute = Some(interval);
    }

    pub fn manual<'a>(
        &'a self,
        clips: &'a Clips,
        prefs: &'a Preferences,
        position: f64,
        duration: f64,
    ) -> impl Iterator<Item = (Clip<'a>, Behavior)> {
        clips
            .visible(prefs, duration)
            .filter_map(move |(clip, behavior, policy)| {
                let interval = behavior.interval()?;
                (policy == Policy::Manual
                    && interval.contains(position)
                    && self.manual_mute != Some(interval))
                .then_some((clip, behavior))
            })
    }

    /// Invoke only during active, confirmed playback. A successful decision
    /// consumes every matching SkipOnce interval, including overlapping ones.
    pub fn skip_target(
        &mut self,
        clips: &Clips,
        prefs: &Preferences,
        position: f64,
        duration: f64,
        seek_revision: u64,
    ) -> Option<f64> {
        let mut end = None;
        for (clip, behavior, policy) in clips.visible(prefs, duration) {
            let Behavior::Skip(interval) = behavior else {
                continue;
            };
            if !interval.contains(position) {
                continue;
            }
            if self.last_skip.is_some_and(|(last_end, revision)| {
                seek_revision == revision && interval.end() <= last_end
            }) {
                continue;
            }
            match policy {
                Policy::AlwaysSkip => {}
                Policy::SkipOnce if !self.consumed.iter().any(|key| clip.matches(key)) => {
                    self.consumed.push(clip.key());
                }
                _ => continue,
            }
            end = Some(interval.end().max(end.unwrap_or_default()));
        }
        end
    }

    pub fn mute_at(
        &mut self,
        clips: &Clips,
        prefs: &Preferences,
        position: f64,
        duration: f64,
        playing: bool,
    ) -> bool {
        self.once_mutes.retain(|interval| interval.contains(position));
        self.manual_mute = self.manual_mute.filter(|interval| interval.contains(position));
        let mut always = false;
        for (clip, behavior, policy) in clips.visible(prefs, duration) {
            let Behavior::Mute(interval) = behavior else {
                continue;
            };
            if !interval.contains(position) {
                continue;
            }
            match policy {
                Policy::AlwaysSkip => always |= playing || self.muted,
                Policy::SkipOnce if playing && !self.consumed.iter().any(|key| clip.matches(key)) => {
                    self.consumed.push(clip.key());
                    self.once_mutes.push(interval);
                }
                _ => {}
            }
        }
        always || !self.once_mutes.is_empty() || self.manual_mute.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::segments::{Action, Category, PgcKind};

    #[test]
    fn paused_or_short_clips_do_not_consume_effects_and_a_skip_takes_priority() {
        let community = [
            (Category::Sponsor, Action::Skip, 4.),
            (Category::Jumpscare, Action::Mute, 6.),
        ]
        .into_iter()
        .map(|(category, action, end)| CommunitySegment {
            spec: SegmentSpec::new(category, action, [2., end]).unwrap(),
            uuid: None,
            description: None,
        })
        .collect();
        let clips = Clips { community, ..Default::default() };
        let mut run = SegmentRun::default();
        let mut prefs = Preferences {
            enabled: true,
            min_duration: 5.,
            ..Default::default()
        };
        assert_eq!(run.effect_at(&clips, &prefs, 3., 10., 0, true), Effect::Mute(false));
        prefs.min_duration = 0.;
        assert_eq!(run.effect_at(&clips, &prefs, 3., 10., 0, false), Effect::Mute(false));
        assert_eq!(run.effect_at(&clips, &prefs, 3., 10., 0, true), Effect::Skip(4.));
        run.did_skip(4., 0);
        assert_eq!(run.effect_at(&clips, &prefs, 4., 10., 0, true), Effect::Mute(true));
        assert_eq!(run.effect_at(&clips, &prefs, 6., 10., 0, true), Effect::Mute(false));
        run.seek_started();
        assert_eq!(run.effect_at(&clips, &prefs, 3., 10., 1, true), Effect::Mute(false));
    }

    #[test]
    fn official_markers_are_clamped_and_only_manual_markers_offer_actions() {
        let clips = Clips {
            pgc: vec![PgcSegment {
                kind: PgcKind::Ending,
                interval: Interval::new(5., 11.).unwrap(),
            }],
            ..Default::default()
        };
        let mut prefs = Preferences { ending: Policy::Manual, ..Default::default() };
        let mut run = SegmentRun::default();
        let manual = |prefs: &Preferences| {
            run.manual(&clips, prefs, 5., 10.).next().map(|(_, behavior)| behavior)
        };
        assert_eq!(manual(&prefs), Some(Behavior::Skip(Interval::new(5., 10.).unwrap())));
        assert!(run.manual(&clips, &prefs, 10., 10.).next().is_none());
        for duration in [0., 5., f64::INFINITY, f64::NAN] {
            assert!(clips.visible(&prefs, duration).next().is_none());
        }
        prefs.ending = Policy::ShowOnly;
        assert_eq!(clips.visible(&prefs, 10.).count(), 1);
        assert!(manual(&prefs).is_none());
        assert_eq!(run.skip_target(&clips, &prefs, 7., 10., 0), None);
        prefs.ending = Policy::Disabled;
        assert!(clips.visible(&prefs, 10.).next().is_none());
        assert_eq!(run.skip_target(&clips, &prefs, 7., 10., 0), None);
    }

    #[test]
    fn changing_community_source_or_seeking_preserves_consumed_official_markers() {
        let clips = Clips {
            pgc: vec![PgcSegment {
                kind: PgcKind::Opening,
                interval: Interval::new(2., 8.).unwrap(),
            }],
            ..Default::default()
        };
        let mut run = SegmentRun::default();
        let mut prefs = Preferences::default();
        assert_eq!(run.skip_target(&clips, &prefs, 2., 10., 0), Some(8.));
        run.did_skip(8., 0);
        run.forget_community();
        run.seek_started();
        assert_eq!(run.skip_target(&clips, &prefs, 2., 10., 0), None);
        prefs.opening = Policy::AlwaysSkip;
        assert_eq!(run.skip_target(&clips, &prefs, 2., 10., 0), Some(8.));
        run.did_skip(8., 0);
        assert_eq!(run.skip_target(&clips, &prefs, 2.5, 10., 0), None);
        assert_eq!(run.skip_target(&clips, &prefs, 2.5, 10., 1), Some(8.));
    }

    #[test]
    fn overlap_skips_once_but_always_reapplies_after_user_seek() {
        let community = [("once", 2., 4., Category::Sponsor), ("always", 3., 6., Category::Intro)]
            .into_iter()
            .map(|(id, start, end, category)| CommunitySegment {
                spec: SegmentSpec::new(category, Action::Skip, [start, end]).unwrap(),
                uuid: Some(id.into()),
                description: None,
            })
            .collect();
        let clips = Clips { community, pgc: vec![] };
        let mut prefs = Preferences { enabled: true, ..Preferences::default() };
        prefs.categories.insert(Category::Intro, Policy::AlwaysSkip);
        let mut run = SegmentRun::default();
        assert_eq!(run.skip_target(&clips, &prefs, 3.5, 20., 1), Some(6.));
        run.did_skip(6., 2);
        assert_eq!(run.skip_target(&clips, &prefs, 5.95, 20., 2), None);
        assert_eq!(run.skip_target(&clips, &prefs, 2.5, 20., 3), None);
        assert_eq!(run.skip_target(&clips, &prefs, 3.5, 20., 3), Some(6.));
    }

    #[test]
    fn mute_once_releases_at_end_and_pgc_policy_is_independent() {
        let clips = Clips {
            community: vec![CommunitySegment {
                spec: SegmentSpec::new(Category::Jumpscare, Action::Mute, [2., 4.]).unwrap(),
                uuid: None,
                description: None,
            }],
            pgc: vec![
                PgcSegment {
                    kind: PgcKind::Opening,
                    interval: Interval::new(0., 2.).unwrap(),
                },
                PgcSegment {
                    kind: PgcKind::Ending,
                    interval: Interval::new(8., 10.).unwrap(),
                },
            ],
        };
        let mut prefs = Preferences {
            enabled: true,
            opening: Policy::AlwaysSkip,
            ending: Policy::Manual,
            ..Preferences::default()
        };
        let mut run = SegmentRun::default();
        assert!(!run.mute_at(&clips, &prefs, 2.5, 10., false));
        assert!(run.mute_at(&clips, &prefs, 2.5, 10., true));
        assert!(run.mute_at(&clips, &prefs, 3., 10., false));
        assert!(!run.mute_at(&clips, &prefs, 4., 10., true));
        assert!(!run.mute_at(&clips, &prefs, 2.5, 10., true));
        prefs.enabled = false;
        assert_eq!(run.skip_target(&clips, &prefs, 0.5, 10., 0), Some(2.));
        assert_eq!(run.skip_target(&clips, &prefs, 8.5, 9.9, 0), None);
        prefs.ending = Policy::AlwaysSkip;
        assert_eq!(run.skip_target(&clips, &prefs, 8.5, 9.9, 0), Some(9.9));
        assert_eq!(run.skip_target(&clips, &prefs, 7.9, 7.9, 0), None);
    }
}
