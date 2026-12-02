use std::{collections::HashMap, num::NonZeroU64};

use serde::Deserialize;

use super::{Api, RequestError, SITE, links::Bvid};

#[derive(Clone)]
pub struct Graph {
    pub bvid: Bvid,
    version: NonZeroU64,
}

#[derive(Deserialize)]
struct PlayerInfo {
    interaction: Option<Interaction>,
}

#[derive(Deserialize)]
struct Interaction {
    graph_version: Option<NonZeroU64>,
}

#[derive(Deserialize)]
pub struct Node {
    edge_id: NonZeroU64,
    #[serde(default)]
    pub title: String,
    edges: Option<Edges>,
    hidden_vars: Option<Vec<Variable>>,
}

#[derive(Deserialize)]
struct Edges {
    #[serde(default)]
    questions: Vec<Question>,
}

#[derive(Deserialize)]
pub struct Question {
    #[serde(rename = "type")]
    kind: u8,
    start_time: Option<i64>,
    start_time_r: Option<i64>,
    duration: Option<i64>,
    pause_video: Option<u8>,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub choices: Vec<Choice>,
}

#[derive(Clone, Copy)]
pub enum Timing {
    End { automatic: bool },
    Pause { start: f64 },
    Timed { start: f64, deadline: f64 },
}

#[derive(Deserialize)]
pub struct Choice {
    id: u64,
    cid: u64,
    #[serde(default, rename = "option")]
    pub label: String,
    #[serde(default)]
    condition: String,
    #[serde(default)]
    native_action: String,
    is_hidden: Option<u8>,
    is_default: Option<u8>,
}

#[derive(Clone, Copy)]
pub struct Destination {
    pub edge: NonZeroU64,
    pub cid: NonZeroU64,
}

#[derive(Deserialize)]
struct Variable {
    id_v2: String,
    value: f64,
}

#[derive(Clone, Default)]
pub struct Variables(HashMap<String, f64>);

impl Api {
    pub fn interaction(&self, bvid: Bvid, cid: NonZeroU64) -> Result<(Graph, Node), RequestError> {
        let referer = format!("{SITE}video/{bvid}/");
        let info: PlayerInfo = self.get(
            "/x/player/v2",
            &referer,
            &[("bvid", bvid.as_str()), ("cid", &cid.to_string())],
        )?;
        let version = info
            .interaction
            .and_then(|info| info.graph_version)
            .ok_or_else(|| RequestError::Unavailable("哔哩哔哩未提供此视频的互动剧情。".into()))?;
        let graph = Graph { bvid, version };
        let node = self.interaction_node(&graph, None)?;
        Ok((graph, node))
    }

    pub fn interaction_node(
        &self,
        graph: &Graph,
        edge: Option<NonZeroU64>,
    ) -> Result<Node, RequestError> {
        let referer = format!("{SITE}video/{}/", graph.bvid);
        let version = graph.version.to_string();
        let edge_id = edge.map(|id| id.to_string());
        let mut query = vec![
            ("bvid", graph.bvid.as_str()),
            ("graph_version", version.as_str()),
        ];
        if let Some(edge_id) = edge_id.as_deref() {
            query.push(("edge_id", edge_id));
        }
        let node: Node = self.get("/x/stein/edgeinfo_v2", &referer, &query)?;
        if edge.is_some_and(|edge| node.edge_id != edge) {
            return Err(RequestError::Retryable(
                "哔哩哔哩返回了其他互动节点。".into(),
            ));
        }
        Ok(node)
    }
}

impl Node {
    pub fn questions(&self) -> &[Question] {
        self.edges
            .as_ref()
            .map_or(&[], |edges| edges.questions.as_slice())
    }

    pub fn load_variables(&self, variables: &mut Variables) {
        for variable in self.hidden_vars.iter().flatten() {
            variables
                .0
                .entry(variable.id_v2.clone())
                .or_insert(variable.value);
        }
    }
}

impl Question {
    pub fn timing(&self, duration: f64) -> Timing {
        let limit = self.duration.unwrap_or_default() as f64 / 1000.;
        if self.kind != 4 {
            return if limit > 0. {
                Timing::Timed {
                    start: (duration - limit).max(0.),
                    deadline: duration,
                }
            } else {
                Timing::End {
                    automatic: self.kind == 0,
                }
            };
        }

        let start = self
            .start_time
            .filter(|time| *time != 0)
            .map(|time| time as f64 / 1000.)
            .or_else(|| self.start_time_r.map(|time| duration - time as f64 / 1000.))
            .unwrap_or_default()
            .clamp(0., duration);
        if limit > 0. && self.pause_video != Some(1) {
            Timing::Timed {
                start,
                deadline: (start + limit).min(duration),
            }
        } else {
            Timing::Pause { start }
        }
    }

    pub fn choices<'a>(
        &'a self,
        variables: &'a Variables,
    ) -> impl Iterator<Item = (usize, &'a Choice)> {
        self.choices
            .iter()
            .enumerate()
            .filter(|(_, choice)| choice.available(variables))
    }

    pub fn default_choice(&self, variables: &Variables) -> Option<usize> {
        self.choices(variables)
            .find(|(_, choice)| choice.is_default == Some(1))
            .or_else(|| self.choices(variables).next())
            .map(|(index, _)| index)
    }
}

impl Choice {
    pub fn destination(&self) -> Option<Destination> {
        Some(Destination {
            edge: NonZeroU64::new(self.id)?,
            cid: NonZeroU64::new(self.cid)?,
        })
    }

    pub fn visible(&self) -> bool {
        self.is_hidden != Some(1)
    }

    pub fn available(&self, variables: &Variables) -> bool {
        self.destination().is_some()
            && (self.condition.trim().is_empty()
                || variables
                    .evaluate(&self.condition)
                    .is_some_and(|value| value != 0.))
    }

    pub fn apply(&self, variables: &Variables) -> Option<Variables> {
        let mut updated = variables.clone();
        for assignment in self.native_action.split([';', '\n']).map(str::trim) {
            if assignment.is_empty() {
                continue;
            }
            let (name, expression) = assignment.split_once('=')?;
            let name = name.trim();
            if identifier_len(name) == 0 || identifier_len(name) != name.len() {
                return None;
            }
            let value = updated.evaluate(expression)?;
            updated.0.insert(name.to_owned(), value);
        }
        Some(updated)
    }
}

impl Variables {
    fn evaluate(&self, source: &str) -> Option<f64> {
        let mut parser = Expression {
            rest: source.trim(),
            variables: self,
        };
        let value = parser.value(1, 0)?;
        parser.rest.is_empty().then_some(value)
    }
}

struct Expression<'a> {
    rest: &'a str,
    variables: &'a Variables,
}

const OPERATORS: &[(&str, u8)] = &[
    ("||", 1),
    ("&&", 1),
    ("==", 2),
    ("!=", 2),
    (">=", 2),
    ("<=", 2),
    (">", 2),
    ("<", 2),
    ("+", 3),
    ("-", 3),
    ("*", 4),
    ("/", 4),
];

impl Expression<'_> {
    fn value(&mut self, minimum: u8, depth: u8) -> Option<f64> {
        let mut left = self.atom(depth)?;
        while let Some(&(operator, priority)) = OPERATORS
            .iter()
            .find(|(operator, _)| self.rest.starts_with(operator))
        {
            if priority < minimum {
                break;
            }
            self.advance(operator.len());
            let right = self.value(priority + 1, depth + 1)?;
            left = match operator {
                "||" => f64::from(left != 0. || right != 0.),
                "&&" => f64::from(left != 0. && right != 0.),
                "==" => f64::from(left == right),
                "!=" => f64::from(left != right),
                ">=" => f64::from(left >= right),
                "<=" => f64::from(left <= right),
                ">" => f64::from(left > right),
                "<" => f64::from(left < right),
                "+" => left + right,
                "-" => left - right,
                "*" => left * right,
                "/" => left / right,
                _ => unreachable!(),
            };
            if !left.is_finite() {
                return None;
            }
        }
        Some(left)
    }

    fn atom(&mut self, depth: u8) -> Option<f64> {
        if depth >= 64 {
            return None;
        }
        if self.take("(") {
            let value = self.value(1, depth + 1)?;
            return self.take(")").then_some(value);
        }
        if self.take("-") {
            return Some(-self.atom(depth + 1)?);
        }
        if self.take("+") {
            return self.atom(depth + 1);
        }
        if self.take("!") {
            return Some(f64::from(self.atom(depth + 1)? == 0.));
        }
        let len = identifier_len(self.rest);
        if len > 0 {
            let value = self.variables.0.get(&self.rest[..len]).copied();
            self.advance(len);
            return Some(value.unwrap_or_default());
        }
        let len = self
            .rest
            .bytes()
            .take_while(|byte| byte.is_ascii_digit() || *byte == b'.')
            .count();
        let number = self.rest[..len].parse::<f64>().ok()?;
        self.advance(len);
        number.is_finite().then_some(number)
    }

    fn take(&mut self, token: &str) -> bool {
        if self.rest.starts_with(token) {
            self.advance(token.len());
            true
        } else {
            false
        }
    }

    fn advance(&mut self, len: usize) {
        self.rest = self.rest[len..].trim_start();
    }
}

fn identifier_len(source: &str) -> usize {
    let letter = |byte: u8| byte.is_ascii_alphabetic() || matches!(byte, b'$' | b'_');
    let mut bytes = source.bytes();
    if !bytes.next().is_some_and(letter) {
        return 0;
    }
    1 + bytes
        .take_while(|byte| letter(*byte) || byte.is_ascii_digit())
        .count()
}

#[cfg(test)]
mod tests {
    use serde_json::{from_value, json};

    use super::{Node, Question, Timing, Variables};

    #[test]
    fn chooses_eligible_destinations_using_the_values_from_this_run() {
        let root: Node = from_value(json!({
            "edge_id": 1,
            "hidden_vars": [{ "id_v2": "$score", "value": 1 }],
            "edges": { "questions": [{
                "type": 1,
                "choices": [
                    { "id": 2, "cid": 20, "option": "捡起钥匙", "native_action": "$score=$score+2;$flag=1" },
                    { "id": 3, "cid": 30, "option": "离开" }
                ]
            }] }
        }))
        .unwrap();
        let mut variables = Variables::default();
        root.load_variables(&mut variables);
        let first = &root.questions()[0].choices[0];
        assert_eq!(first.label, "捡起钥匙");
        assert_eq!(first.destination().unwrap().cid.get(), 20);

        let branch: Node = from_value(json!({
            "edge_id": 2,
            "hidden_vars": [{ "id_v2": "$score", "value": 1 }],
            "edges": { "questions": [{
                "type": 1,
                "choices": [
                    { "id": 3, "cid": 30, "condition": "$score>=2.00 && $flag==1" },
                    { "id": 4, "cid": 40, "condition": "$score<2.00", "is_default": 1 }
                ]
            }] }
        }))
        .unwrap();
        let question = &branch.questions()[0];
        assert_eq!(question.default_choice(&variables), Some(1));
        let mut selected = first.apply(&variables).unwrap();
        branch.load_variables(&mut selected);
        assert_eq!(question.default_choice(&selected), Some(0));
        assert_eq!(question.choices(&selected).count(), 1);
    }

    #[test]
    fn interprets_end_choices_countdowns_and_mid_video_pauses() {
        let end: Question =
            from_value(json!({ "type": 1, "duration": -1, "start_time_r": 300 })).unwrap();
        assert!(matches!(end.timing(10.), Timing::End { automatic: false }));
        let countdown: Question = from_value(json!({ "type": 1, "duration": 2000 })).unwrap();
        assert!(matches!(
            countdown.timing(10.),
            Timing::Timed {
                start: 8.,
                deadline: 10.
            }
        ));
        let pause: Question = from_value(
            json!({ "type": 4, "duration": 700, "pause_video": 1, "start_time_r": 3000 }),
        )
        .unwrap();
        assert!(matches!(pause.timing(10.), Timing::Pause { start: 7. }));
    }
}
