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

    #[test]
    fn poi_bounds_disabled_community_and_min_duration_threshold_are_enforced() {
        let poi = |point: f64| CommunitySegment {
            spec: SegmentSpec::new(Category::PoiHighlight, Action::Poi, [point, point]).unwrap(),
            uuid: Some(format!("poi-{point}")),
            description: None,
        };
        let skip = CommunitySegment {
            spec: SegmentSpec::new(Category::Sponsor, Action::Skip, [10., 14.]).unwrap(),
            uuid: Some("sponsor".into()),
            description: None,
        };
        let pgc = PgcSegment {
            kind: PgcKind::Opening,
            interval: Interval::new(0., 3.).unwrap(),
        };
        let clips = Clips {
            community: vec![poi(5.), poi(10.), poi(10.5), skip],
            pgc: vec![pgc],
        };
        let mut prefs = Preferences {
            enabled: true,
            min_duration: 4.,
            ..Preferences::default()
        };
        let visible: Vec<_> = clips
            .visible(&prefs, 10.)
            .map(|(_, behavior, policy)| (behavior, policy))
            .collect();
        assert_eq!(
            visible,
            [
                (Behavior::Poi(5.), Policy::ShowOnly),
                (Behavior::Poi(10.), Policy::ShowOnly),
                (Behavior::Skip(Interval::new(0., 3.).unwrap()), Policy::SkipOnce),
            ]
        );
        let at_20: Vec<_> = clips
            .visible(&prefs, 20.)
            .filter_map(|(_, behavior, policy)| match behavior {
                Behavior::Skip(i) if i.start() == 10. => Some(policy),
                _ => None,
            })
            .collect();
        assert_eq!(at_20, [Policy::SkipOnce]);
        prefs.min_duration = 4.01;
        let short: Vec<_> = clips
            .visible(&prefs, 20.)
            .filter_map(|(_, behavior, policy)| match behavior {
                Behavior::Skip(i) if i.start() == 10. => Some(policy),
                _ => None,
            })
            .collect();
        assert_eq!(short, [Policy::ShowOnly]);
        prefs.enabled = false;
        assert_eq!(clips.visible(&prefs, 20.).count(), 1);
        let mut run = SegmentRun::default();
        assert_eq!(run.skip_target(&clips, &prefs, 11., 20., 0), None);
    }

    #[test]
    fn forget_community_resets_community_clips_only_and_mute_controls_cover_all_policies() {
        let clips = Clips {
            community: vec![
                CommunitySegment {
                    spec: SegmentSpec::new(Category::Sponsor, Action::Skip, [2., 5.]).unwrap(),
                    uuid: Some("comm-1".into()),
                    description: None,
                },
                CommunitySegment {
                    spec: SegmentSpec::new(Category::Intro, Action::Skip, [6., 9.]).unwrap(),
                    uuid: None,
                    description: None,
                },
                CommunitySegment {
                    spec: SegmentSpec::new(Category::Jumpscare, Action::Mute, [12., 16.]).unwrap(),
                    uuid: Some("always-mute".into()),
                    description: None,
                },
                CommunitySegment {
                    spec: SegmentSpec::new(Category::Filler, Action::Mute, [18., 22.]).unwrap(),
                    uuid: Some("manual-mute".into()),
                    description: None,
                },
                CommunitySegment {
                    spec: SegmentSpec::new(Category::Selfpromo, Action::Mute, [24., 28.]).unwrap(),
                    uuid: Some("once-mute".into()),
                    description: None,
                },
            ],
            pgc: vec![PgcSegment {
                kind: PgcKind::Opening,
                interval: Interval::new(0., 1.5).unwrap(),
            }],
        };
        let mut prefs = Preferences { enabled: true, ..Preferences::default() };
        prefs.categories.insert(Category::Jumpscare, Policy::AlwaysSkip);
        prefs.categories.insert(Category::Filler, Policy::Manual);
        prefs.categories.insert(Category::Selfpromo, Policy::SkipOnce);

        let mut run = SegmentRun::default();
        assert_eq!(run.skip_target(&clips, &prefs, 0.5, 30., 0), Some(1.5));
        assert_eq!(run.skip_target(&clips, &prefs, 3., 30., 0), Some(5.));
        assert_eq!(run.skip_target(&clips, &prefs, 7., 30., 0), Some(9.));
        assert_eq!(run.skip_target(&clips, &prefs, 3., 30., 1), None);
        assert_eq!(run.skip_target(&clips, &prefs, 7., 30., 1), None);
        run.forget_community();
        assert_eq!(run.skip_target(&clips, &prefs, 0.5, 30., 2), None);
        assert_eq!(run.skip_target(&clips, &prefs, 3., 30., 2), Some(5.));
        assert_eq!(run.skip_target(&clips, &prefs, 7., 30., 2), Some(9.));

        assert!(!run.set_muted(false));
        assert!(!run.mute_at(&clips, &prefs, 13., 30., false));
        assert!(run.mute_at(&clips, &prefs, 13., 30., true));
        assert!(run.set_muted(true));
        assert!(!run.set_muted(true));
        assert!(run.mute_at(&clips, &prefs, 13., 30., false));
        assert!(!run.mute_at(&clips, &prefs, 16., 30., false));
        assert!(run.set_muted(false));
        assert!(!run.set_muted(false));
        assert!(run.mute_at(&clips, &prefs, 13., 30., true));

        let manual_interval = Interval::new(18., 22.).unwrap();
        assert!(!run.mute_at(&clips, &prefs, 19., 30., true));
        assert_eq!(run.manual(&clips, &prefs, 19., 30.).count(), 1);
        run.manual_mute(manual_interval);
        assert!(run.mute_at(&clips, &prefs, 19., 30., false));
        assert_eq!(run.manual(&clips, &prefs, 19., 30.).count(), 0);
        assert!(!run.mute_at(&clips, &prefs, 22., 30., true));
        assert_eq!(run.manual(&clips, &prefs, 19., 30.).count(), 1);

        run.manual_mute(manual_interval);
        assert!(run.mute_at(&clips, &prefs, 19., 30., false));
        run.clear_mutes();
        assert!(!run.mute_at(&clips, &prefs, 19., 30., false));

        assert!(run.mute_at(&clips, &prefs, 25., 30., true));
        assert!(run.mute_at(&clips, &prefs, 25., 30., false));
        run.clear_mutes();
        assert!(!run.mute_at(&clips, &prefs, 25., 30., false));
        assert!(!run.mute_at(&clips, &prefs, 25., 30., true));
    }

    mod property_tests {
        use super::*;
        use crate::segments::server_url;
        use proptest::prelude::*;

        fn policy_strategy() -> impl Strategy<Value = Policy> {
            prop_oneof![
                Just(Policy::AlwaysSkip),
                Just(Policy::SkipOnce),
                Just(Policy::Manual),
                Just(Policy::ShowOnly),
                Just(Policy::Disabled),
            ]
        }

        #[derive(Clone, Debug)]
        enum RunOp {
            EffectAt { position: f64, seek_revision: u64, playing: bool },
            DidSkip { end: f64, seek_revision: u64 },
            SeekStarted,
            ForgetCommunity,
            SetMuted(bool),
            ManualMute(usize),
            ClearMutes,
        }

        fn run_op_strategy() -> impl Strategy<Value = RunOp> {
            prop_oneof![
                (0u32..=220, 0u64..=4, any::<bool>()).prop_map(|(pos, rev, playing)| {
                    RunOp::EffectAt {
                        position: f64::from(pos) * 0.25,
                        seek_revision: rev,
                        playing,
                    }
                }),
                (1u32..=220, 0u64..=4).prop_map(|(end, rev)| RunOp::DidSkip {
                    end: f64::from(end) * 0.25,
                    seek_revision: rev,
                }),
                Just(RunOp::SeekStarted),
                Just(RunOp::ForgetCommunity),
                any::<bool>().prop_map(RunOp::SetMuted),
                (0usize..6).prop_map(RunOp::ManualMute),
                Just(RunOp::ClearMutes),
            ]
        }

        proptest! {
            #![proptest_config(ProptestConfig {
                cases: 128,
                failure_persistence: None,
                ..ProptestConfig::default()
            })]

            #[test]
            fn visible_clamps_intervals_enforces_poi_and_min_duration(
                enabled in any::<bool>(),
                min_duration in (0u32..=100).prop_map(|v| f64::from(v) * 0.25),
                duration in prop_oneof![
                    Just(-5.0),
                    Just(0.0),
                    Just(f64::NAN),
                    Just(f64::INFINITY),
                    (1u32..=200).prop_map(|v| f64::from(v) * 0.5),
                ],
                sponsor_policy in policy_strategy(),
                pgc_policy in policy_strategy(),
                start in (0u32..=120).prop_map(|v| f64::from(v) * 0.5),
                len in (1u32..=80).prop_map(|v| f64::from(v) * 0.5),
                poi_point in (0u32..=220).prop_map(|v| f64::from(v) * 0.5),
            ) {
                let end = start + len;
                let clips = Clips {
                    community: vec![
                        CommunitySegment {
                            spec: SegmentSpec::new(Category::Sponsor, Action::Skip, [start, end]).unwrap(),
                            uuid: Some("s".into()),
                            description: None,
                        },
                        CommunitySegment {
                            spec: SegmentSpec::new(Category::PoiHighlight, Action::Poi, [poi_point, poi_point]).unwrap(),
                            uuid: Some("p".into()),
                            description: None,
                        },
                    ],
                    pgc: vec![PgcSegment {
                        kind: PgcKind::Opening,
                        interval: Interval::new(start, end).unwrap(),
                    }],
                };
                let mut prefs = Preferences {
                    enabled,
                    min_duration,
                    opening: pgc_policy,
                    ..Preferences::default()
                };
                prefs.categories.insert(Category::Sponsor, sponsor_policy);

                let visible: Vec<_> = clips.visible(&prefs, duration).collect();
                if !duration.is_finite() || duration <= 0. {
                    prop_assert!(visible.is_empty());
                    return Ok(());
                }

                for &(clip, behavior, policy) in &visible {
                    prop_assert_ne!(policy, Policy::Disabled);
                    if !enabled {
                        prop_assert!(matches!(clip, Clip::Pgc(_)));
                    }
                    match behavior {
                        Behavior::Skip(i) | Behavior::Mute(i) => {
                            prop_assert!(0. <= i.start() && i.start() < i.end() && i.end() <= duration);
                            if matches!(clip, Clip::Community(_)) && i.end() - i.start() < min_duration {
                                prop_assert_eq!(policy, Policy::ShowOnly);
                            }
                        }
                        Behavior::Poi(pt) => prop_assert!(pt <= duration),
                        Behavior::Full => {}
                    }
                }

                let poi_visible = visible.iter().any(|(_, b, _)| matches!(b, Behavior::Poi(_)));
                prop_assert_eq!(poi_visible, enabled && poi_point <= duration);
            }

            #[test]
            fn segment_run_state_machine_respects_skip_loop_once_and_mute_invariants(
                enabled in any::<bool>(),
                sponsor_policy in policy_strategy(),
                intro_policy in policy_strategy(),
                mute_policy in policy_strategy(),
                opening_policy in policy_strategy(),
                duration in (20u32..=200).prop_map(|v| f64::from(v) * 0.25),
                ops in prop::collection::vec(run_op_strategy(), 1..=30),
            ) {
                let intervals = [
                    Interval::new(2., 8.).unwrap(),
                    Interval::new(6., 14.).unwrap(),
                    Interval::new(10., 18.).unwrap(),
                    Interval::new(16., 24.).unwrap(),
                    Interval::new(20., 30.).unwrap(),
                    Interval::new(1., 5.).unwrap(),
                ];
                let clips = Clips {
                    community: vec![
                        CommunitySegment {
                            spec: SegmentSpec::new(Category::Sponsor, Action::Skip, [2., 8.]).unwrap(),
                            uuid: Some("c-skip-1".into()),
                            description: None,
                        },
                        CommunitySegment {
                            spec: SegmentSpec::new(Category::Intro, Action::Skip, [6., 14.]).unwrap(),
                            uuid: None,
                            description: None,
                        },
                        CommunitySegment {
                            spec: SegmentSpec::new(Category::Jumpscare, Action::Mute, [10., 18.]).unwrap(),
                            uuid: Some("c-mute-1".into()),
                            description: None,
                        },
                        CommunitySegment {
                            spec: SegmentSpec::new(Category::Filler, Action::Mute, [16., 24.]).unwrap(),
                            uuid: None,
                            description: None,
                        },
                    ],
                    pgc: vec![PgcSegment {
                        kind: PgcKind::Opening,
                        interval: intervals[5],
                    }],
                };
                let mut prefs = Preferences {
                    enabled,
                    opening: opening_policy,
                    ..Preferences::default()
                };
                prefs.categories.insert(Category::Sponsor, sponsor_policy);
                prefs.categories.insert(Category::Intro, intro_policy);
                prefs.categories.insert(Category::Jumpscare, mute_policy);
                prefs.categories.insert(Category::Filler, Policy::Manual);

                let mut run = SegmentRun::default();
                let mut model_muted = false;
                let mut last_skip: Option<(f64, u64)> = None;
                let mut consumed_pgc = false;
                let mut consumed_comm: [bool; 4] = [false; 4];

                for op in ops {
                    match op {
                        RunOp::EffectAt { position, seek_revision, playing } => {
                            let effect = run.effect_at(
                                &clips,
                                &prefs,
                                position,
                                duration,
                                seek_revision,
                                playing,
                            );
                            if !playing {
                                prop_assert!(matches!(effect, Effect::Mute(_)));
                            }
                            if let Effect::Skip(end) = effect {
                                prop_assert!(playing);
                                prop_assert!(position < end && end <= duration);
                                let blocked_by_last = last_skip.is_some_and(|(last_end, rev)| {
                                    rev == seek_revision && end <= last_end
                                });
                                prop_assert!(!blocked_by_last);
                                for (idx, seg) in clips.community.iter().enumerate() {
                                    if enabled
                                        && let Behavior::Skip(raw) = seg.spec.behavior()
                                        && let Some(clamped) = Interval::new(raw.start(), raw.end().min(duration))
                                        && clamped.contains(position)
                                        && prefs.for_category(seg.spec.category()) == Policy::SkipOnce
                                        && !last_skip.is_some_and(|(le, r)| r == seek_revision && clamped.end() <= le)
                                    {
                                        consumed_comm[idx] = true;
                                    }
                                }
                                if let Some(clamped) = Interval::new(intervals[5].start(), intervals[5].end().min(duration))
                                    && clamped.contains(position)
                                    && opening_policy == Policy::SkipOnce
                                    && !last_skip.is_some_and(|(le, r)| r == seek_revision && clamped.end() <= le)
                                {
                                    consumed_pgc = true;
                                }
                            } else if playing && opening_policy == Policy::SkipOnce && !consumed_pgc
                                && let Some(clamped) = Interval::new(intervals[5].start(), intervals[5].end().min(duration))
                                && clamped.contains(position)
                                && !last_skip.is_some_and(|(le, r)| r == seek_revision && clamped.end() <= le)
                            {
                                prop_assert!(false, "unconsumed PGC SkipOnce did not skip");
                            }
                        }
                        RunOp::DidSkip { end, seek_revision } => {
                            run.did_skip(end, seek_revision);
                            last_skip = Some((end, seek_revision));
                        }
                        RunOp::SeekStarted => {
                            run.seek_started();
                            last_skip = None;
                        }
                        RunOp::ForgetCommunity => {
                            run.forget_community();
                            consumed_comm = [false; 4];
                        }
                        RunOp::SetMuted(muted) => {
                            let changed = run.set_muted(muted);
                            prop_assert_eq!(changed, model_muted != muted);
                            model_muted = muted;
                        }
                        RunOp::ManualMute(idx) => {
                            run.manual_mute(intervals[idx]);
                        }
                        RunOp::ClearMutes => {
                            run.clear_mutes();
                        }
                    }
                }
                let _ = consumed_comm;
            }

            #[test]
            fn server_url_accepts_only_clean_https_addresses(
                input in prop_oneof![
                    Just("https://bsb.prts.cc".to_owned()),
                    Just("https://example.com:8443/path".to_owned()),
                    Just("http://bsb.prts.cc".to_owned()),
                    Just("https://user@bsb.prts.cc".to_owned()),
                    Just("https://bsb.prts.cc?a=1".to_owned()),
                    Just("https://bsb.prts.cc#frag".to_owned()),
                    ".*",
                ],
            ) {
                if let Ok(url) = server_url(&input) {
                    prop_assert_eq!(url.scheme(), "https");
                    prop_assert!(url.host().is_some());
                    prop_assert!(url.username().is_empty());
                    prop_assert!(url.password().is_none());
                    prop_assert!(url.query().is_none());
                    prop_assert!(url.fragment().is_none());
                }
            }
        }
    }
}
