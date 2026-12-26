use clap::ValueEnum;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SceneTier {
    Core,
    Extended,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, ValueEnum)]
pub(super) enum Suite {
    #[default]
    Core,
    Extended,
    All,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub(super) enum Scene {
    Package,
    Startup,
    Idle,
    #[value(name = "1080p")]
    Hd,
    #[value(name = "4k")]
    Uhd,
    Opening,
    Switch,
    Hidden,
    #[value(name = "detail-ui")]
    DetailUi,
    #[value(name = "idle-anim")]
    IdleAnim,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct SceneSpec {
    pub(super) scene: Scene,
    pub(super) name: &'static str,
    pub(super) tier: SceneTier,
    pub(super) default_runs: u32,
    pub(super) fixture_size: Option<&'static str>,
    pub(super) worker_scenario: Option<&'static str>,
    pub(super) sample_secs: Option<u64>,
    pub(super) cpu_metric: Option<&'static str>,
    pub(super) memory_metric: Option<&'static str>,
    pub(super) parse_switch_trace: bool,
}

pub(super) const SCENES: &[SceneSpec] = &[
    SceneSpec {
        scene: Scene::Package,
        name: "package",
        tier: SceneTier::Core,
        default_runs: 1,
        fixture_size: None,
        worker_scenario: None,
        sample_secs: None,
        cpu_metric: None,
        memory_metric: None,
        parse_switch_trace: false,
    },
    SceneSpec {
        scene: Scene::Startup,
        name: "startup",
        tier: SceneTier::Core,
        default_runs: 5,
        fixture_size: None,
        worker_scenario: None,
        sample_secs: None,
        cpu_metric: None,
        memory_metric: None,
        parse_switch_trace: false,
    },
    SceneSpec {
        scene: Scene::Idle,
        name: "idle",
        tier: SceneTier::Core,
        default_runs: 3,
        fixture_size: None,
        worker_scenario: None,
        sample_secs: None,
        cpu_metric: None,
        memory_metric: None,
        parse_switch_trace: false,
    },
    SceneSpec {
        scene: Scene::Hd,
        name: "1080p",
        tier: SceneTier::Core,
        default_runs: 3,
        fixture_size: Some("1920x1080"),
        worker_scenario: None,
        sample_secs: None,
        cpu_metric: None,
        memory_metric: None,
        parse_switch_trace: false,
    },
    SceneSpec {
        scene: Scene::Uhd,
        name: "4k",
        tier: SceneTier::Core,
        default_runs: 3,
        fixture_size: Some("3840x2160"),
        worker_scenario: None,
        sample_secs: None,
        cpu_metric: None,
        memory_metric: None,
        parse_switch_trace: false,
    },
    SceneSpec {
        scene: Scene::Opening,
        name: "opening",
        tier: SceneTier::Core,
        default_runs: 10,
        fixture_size: Some("1920x1080"),
        worker_scenario: None,
        sample_secs: None,
        cpu_metric: None,
        memory_metric: None,
        parse_switch_trace: false,
    },
    SceneSpec {
        scene: Scene::Switch,
        name: "switch",
        tier: SceneTier::Extended,
        default_runs: 3,
        fixture_size: Some("1920x1080"),
        worker_scenario: Some("switch"),
        sample_secs: None,
        cpu_metric: None,
        memory_metric: None,
        parse_switch_trace: true,
    },
    SceneSpec {
        scene: Scene::Hidden,
        name: "hidden",
        tier: SceneTier::Extended,
        default_runs: 2,
        fixture_size: Some("1920x1080"),
        worker_scenario: Some("hidden"),
        sample_secs: Some(5),
        cpu_metric: Some("Hidden CPU %"),
        memory_metric: Some("Hidden Memory MB"),
        parse_switch_trace: false,
    },
    SceneSpec {
        scene: Scene::DetailUi,
        name: "detail-ui",
        tier: SceneTier::Extended,
        default_runs: 3,
        fixture_size: Some("1920x1080"),
        worker_scenario: Some("detail-ui"),
        sample_secs: None,
        cpu_metric: None,
        memory_metric: None,
        parse_switch_trace: false,
    },
    SceneSpec {
        scene: Scene::IdleAnim,
        name: "idle-anim",
        tier: SceneTier::Extended,
        default_runs: 2,
        fixture_size: None,
        worker_scenario: Some("idle-anim"),
        sample_secs: Some(4),
        cpu_metric: Some("Idle anim CPU %"),
        memory_metric: Some("Idle anim Memory MB"),
        parse_switch_trace: false,
    },
];

impl Scene {
    pub(super) const fn spec(self) -> &'static SceneSpec {
        let index = match self {
            Self::Package => 0,
            Self::Startup => 1,
            Self::Idle => 2,
            Self::Hd => 3,
            Self::Uhd => 4,
            Self::Opening => 5,
            Self::Switch => 6,
            Self::Hidden => 7,
            Self::DetailUi => 8,
            Self::IdleAnim => 9,
        };
        &SCENES[index]
    }
}

pub(super) fn is_registered_scene(name: &str) -> bool {
    SCENES.iter().any(|spec| spec.name == name)
}

pub(super) fn scene_names() -> impl Iterator<Item = &'static str> {
    SCENES.iter().map(|spec| spec.name)
}

pub(super) fn selected_scenes(suite: Suite, only: &[Scene]) -> Vec<Scene> {
    if !only.is_empty() {
        return SCENES
            .iter()
            .map(|spec| spec.scene)
            .filter(|scene| only.contains(scene))
            .collect();
    }
    match suite {
        Suite::Core => SCENES
            .iter()
            .filter(|spec| spec.tier == SceneTier::Core)
            .map(|spec| spec.scene)
            .collect(),
        Suite::Extended => SCENES
            .iter()
            .filter(|spec| spec.tier == SceneTier::Extended)
            .map(|spec| spec.scene)
            .collect(),
        Suite::All => SCENES.iter().map(|spec| spec.scene).collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scene_registry_matches_enum_variants_and_invariants() {
        assert_eq!(SCENES.len(), Scene::value_variants().len());
        for &scene in Scene::value_variants() {
            let spec = scene.spec();
            assert_eq!(spec.scene, scene);
            assert_eq!(
                scene.to_possible_value().map(|value| value.get_name().to_owned()),
                Some(spec.name.to_owned())
            );
            assert!(spec.default_runs >= 1);
            match spec.tier {
                SceneTier::Core => {
                    assert!(spec.worker_scenario.is_none());
                    assert!(spec.sample_secs.is_none());
                }
                SceneTier::Extended => {
                    assert_eq!(spec.worker_scenario, Some(spec.name));
                }
            }
            if spec.sample_secs.is_some() {
                assert!(spec.cpu_metric.is_some());
                assert!(spec.memory_metric.is_some());
            }
        }
    }

    #[test]
    fn selected_scenes_respects_suites_and_canonical_order() {
        assert_eq!(
            selected_scenes(Suite::Core, &[]),
            vec![
                Scene::Package,
                Scene::Startup,
                Scene::Idle,
                Scene::Hd,
                Scene::Uhd,
                Scene::Opening,
            ]
        );
        assert_eq!(
            selected_scenes(Suite::Extended, &[]),
            vec![
                Scene::Switch,
                Scene::Hidden,
                Scene::DetailUi,
                Scene::IdleAnim,
            ]
        );
        assert_eq!(selected_scenes(Suite::All, &[]).len(), SCENES.len());
        assert_eq!(
            selected_scenes(
                Suite::Core,
                &[Scene::IdleAnim, Scene::Idle, Scene::Startup, Scene::Idle]
            ),
            vec![Scene::Startup, Scene::Idle, Scene::IdleAnim]
        );
        assert_eq!(
            selected_scenes(Suite::Extended, &[Scene::Package]),
            vec![Scene::Package]
        );
    }
}
