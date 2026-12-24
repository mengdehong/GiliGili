//! Playback-independent interaction decisions. A scene is immutable. Following
//! a choice prepares new variables and does not commit them to the old scene.
use super::*;

pub struct Scene {
    graph: Graph,
    node: Node,
    cid: NonZeroU64,
    variables: Variables,
    available: Vec<Option<Available>>,
}

struct Available {
    default: usize,
    visible: Vec<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Prompt {
    cid: NonZeroU64,
    pub question: usize,
    pub deadline: Option<f64>,
    pub action: Action,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// Leave the frame at the end of the current clip.
    Wait,
    /// A mid-video decision that suspends playback.
    Pause,
    /// Show the choices while the media clock continues to run.
    Countdown,
    /// No visible choice, an automatic edge or an expired deadline.
    Automatic(usize),
}

impl Prompt {
    pub fn waiting(self) -> bool {
        self.action != Action::Countdown
    }

    pub fn remaining(self, position: f64) -> Option<u64> {
        self.deadline
            .map(|deadline| (deadline - position).max(0.).ceil() as u64)
    }
}

pub struct Transition {
    graph: Graph,
    destination: Destination,
    variables: Variables,
}

impl Transition {
    pub fn load(
        self,
        api: &dyn InteractiveVideo,
        cookie: Option<&HeaderValue>,
    ) -> Result<Scene, RequestError> {
        let node = api.interaction_node(&self.graph, Some(self.destination.edge), cookie)?;
        Ok(Scene::new(self.graph, node, self.destination.cid, self.variables))
    }
}

impl Scene {
    pub fn open(
        api: &dyn InteractiveVideo,
        bvid: Bvid,
        cid: NonZeroU64,
        cookie: Option<&HeaderValue>,
    ) -> Result<Self, RequestError> {
        let (graph, node) = api.interaction(bvid, cid, cookie)?;
        Ok(Self::new(graph, node, cid, Variables::default()))
    }

    fn new(graph: Graph, node: Node, cid: NonZeroU64, mut variables: Variables) -> Self {
        node.load_variables(&mut variables);
        // A scene never mutates. Evaluate availability here, off the render
        // thread, instead of parsing expressions on every progress update.
        let available = node
            .questions()
            .iter()
            .map(|q| {
                let default = q.default_choice(&variables)?;
                let visible = q
                    .choices(&variables)
                    .filter_map(|(i, c)| c.visible().then_some(i))
                    .collect();
                Some(Available { default, visible })
            })
            .collect();
        Self { graph, node, cid, variables, available }
    }

    pub fn bvid(&self) -> &Bvid {
        &self.graph.bvid
    }
    pub fn cid(&self) -> NonZeroU64 {
        self.cid
    }

    pub fn title(&self) -> Option<&str> {
        let text = self.node.title.trim();
        (!text.is_empty()).then_some(text)
    }

    fn question(&self, prompt: Prompt) -> Option<&Question> {
        if prompt.cid != self.cid {
            return None;
        }
        self.node.questions().get(prompt.question)
    }

    pub fn prompt_title(&self, prompt: Prompt) -> &str {
        self.question(prompt)
            .map(|q| q.title.trim())
            .filter(|t| !t.is_empty())
            .unwrap_or("选择剧情分支")
    }

    pub fn buttons(&self, prompt: Prompt) -> impl Iterator<Item = (usize, &Choice)> {
        self.question(prompt).into_iter().flat_map(move |q| {
            self.available[prompt.question]
                .iter()
                .flat_map(|options| options.visible.iter().map(|&index| (index, &q.choices[index])))
        })
    }

    /// Use only confirmed playback time. An ended decoder can report a last
    /// presentation timestamp just below the container's declared duration.
    pub fn prompt(&self, position: f64, duration: f64, ended: bool) -> Option<Prompt> {
        if duration <= 0. || !duration.is_finite() || !position.is_finite() {
            return None;
        }
        let position = if ended { duration } else { position };
        let (_, question, timing, available) = self
            .node
            .questions()
            .iter()
            .enumerate()
            .filter_map(|(index, q)| {
                let timing = q.timing(duration);
                let start = match timing {
                    Timing::End { .. } if ended => duration,
                    Timing::End { .. } => return None,
                    Timing::Pause { start } | Timing::Timed { start, .. } => start,
                };
                if position < start {
                    return None;
                }
                Some((start, index, timing, self.available[index].as_ref()?))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))?;
        let visible = !available.visible.is_empty();
        let default = available.default;
        let (deadline, action) = match timing {
            Timing::End { automatic } if automatic || !visible => (None, Action::Automatic(default)),
            Timing::End { .. } => (None, Action::Wait),
            Timing::Pause { .. } if !visible => (None, Action::Automatic(default)),
            Timing::Pause { .. } => (None, Action::Pause),
            Timing::Timed { deadline, .. } if ended || position >= deadline => {
                (Some(deadline), Action::Automatic(default))
            }
            Timing::Timed { deadline, .. } => (Some(deadline), Action::Countdown),
        };
        Some(Prompt { cid: self.cid, question, deadline, action })
    }

    pub fn choose(&self, prompt: Prompt, index: usize) -> Result<Transition, RequestError> {
        let unavailable = || RequestError::Unavailable("剧情选项已失效，请重新选择。".into());
        let choice = self
            .question(prompt)
            .and_then(|q| q.choices.get(index))
            .ok_or_else(unavailable)?;
        let automatic = prompt.action == Action::Automatic(index);
        let destination = choice
            .destination()
            .filter(|_| (automatic || choice.visible()) && choice.available(&self.variables))
            .ok_or_else(unavailable)?;
        let variables = choice
            .apply(&self.variables)
            .ok_or_else(|| RequestError::Unavailable("无法应用此选项的互动设置。".into()))?;
        Ok(Transition { graph: self.graph.clone(), destination, variables })
    }
}

impl Choice {
    pub fn display_label(&self, index: usize) -> String {
        match self.label.trim() {
            "" => format!("选项 {}", index + 1),
            label => label.to_owned(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn choice(label: &str) -> Choice {
        Choice {
            label: label.to_owned(),
            condition: String::new(),
            native_action: String::new(),
            destination: Some(Destination { edge: NonZeroU64::MIN, cid: 2.try_into().unwrap() }),
            visible: true,
            is_default: false,
        }
    }

    fn scene(schedule: Schedule, choices: Vec<Choice>) -> Scene {
        Scene::new(
            Graph {
                bvid: Bvid::parse("BV11t411n7EH").unwrap(),
                version: NonZeroU64::MIN,
            },
            Node::new(
                "   ".into(),
                vec![Question { title: String::new(), schedule, choices }],
                vec![("x".into(), 2.)],
            ),
            NonZeroU64::MIN,
            Variables::default(),
        )
    }

    #[test]
    fn an_ended_decoder_can_finish_before_the_container_duration() {
        let scene = scene(Schedule::End { automatic: false }, vec![choice("")]);
        assert!(scene.prompt(30., 30., false).is_none());
        assert!(scene.prompt(0., 0., true).is_none());
        assert!(scene.prompt(f64::NAN, 30., true).is_none());
        let prompt = scene.prompt(29.94, 30., true).unwrap();
        assert_eq!(prompt.action, Action::Wait);
        assert_eq!(scene.prompt_title(prompt), "选择剧情分支");
        assert_eq!(scene.buttons(prompt).next().unwrap().1.display_label(0), "选项 1");
        assert!(scene.title().is_none());
        assert!(scene.choose(prompt, 1).is_err());
    }

    #[test]
    fn countdown_follows_playback_and_preserves_original_choice_indices() {
        let choices = vec![
            Choice { condition: "x < 0".into(), ..choice("unavailable") },
            choice("visible"),
            Choice {
                visible: false,
                is_default: true,
                ..choice("hidden")
            },
        ];
        let scene = scene(Schedule::Countdown { length: 8. }, choices);
        assert!(scene.prompt(21.99, 30., false).is_none());
        let prompt = scene.prompt(22.05, 30., false).unwrap();
        assert_eq!(prompt.action, Action::Countdown);
        assert_eq!(prompt.remaining(26.99), Some(4));
        assert!(!prompt.waiting());
        assert_eq!(scene.buttons(prompt).map(|(i, _)| i).collect::<Vec<_>>(), vec![1]);
        assert!(scene.choose(prompt, 0).is_err());
        assert!(scene.choose(prompt, 1).is_ok());
        assert!(scene.choose(prompt, 2).is_err());
        let expired = scene.prompt(30., 30., true).unwrap();
        assert_eq!(expired.action, Action::Automatic(2));
        assert!(scene.choose(expired, 2).is_ok());
    }

    #[test]
    fn a_branch_only_changes_its_own_variables_and_invalid_actions_are_atomic() {
        let scene = scene(
            Schedule::MidVideo { start: StartTime::FromEnd(2.), length: None },
            vec![
                Choice {
                    native_action: "x = x + 1; y = x * 3".into(),
                    ..choice("ok")
                },
                Choice {
                    native_action: "x = 7; y = 1 / 0".into(),
                    ..choice("invalid")
                },
            ],
        );
        let prompt = scene.prompt(8., 10., false).unwrap();
        assert_eq!(prompt.action, Action::Pause);
        assert!(scene.choose(prompt, 1).is_err());
        let next = scene.choose(prompt, 0).unwrap();
        let child = Scene::new(
            next.graph,
            Node::new("  child ".into(), vec![], vec![("x".into(), 5.)]),
            next.destination.cid,
            next.variables,
        );
        assert_eq!(scene.variables.evaluate("x"), Some(2.));
        assert_eq!(child.variables.evaluate("x"), Some(3.));
        assert_eq!(child.variables.evaluate("y"), Some(9.));
        assert_eq!(child.title(), Some("child"));
        assert!(child.choose(prompt, 0).is_err());
        assert!(child.prompt(8., 10., true).is_none());
    }

    #[test]
    fn hidden_and_automatic_questions_never_leave_an_empty_prompt_blocking_playback() {
        for schedule in [
            Schedule::MidVideo { start: StartTime::Absolute(4.), length: None },
            Schedule::End { automatic: false },
        ] {
            let hidden = scene(schedule, vec![Choice { visible: false, ..choice("hidden") }]);
            assert_eq!(hidden.prompt(10., 10., true).unwrap().action, Action::Automatic(0));
        }
        let empty = scene(
            Schedule::End { automatic: false },
            vec![Choice { destination: None, ..choice("bad") }],
        );
        assert!(empty.prompt(10., 10., true).is_none());
    }
}
