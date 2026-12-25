mod grid;

pub use grid::{GridCard, grid_cards, rail_cards};

use std::collections::HashMap;

use nsh_core::{
    ApproxTextEngine, AttributedText, Core, JsonValue, MountItem, NodeId, ROOT_ID, Size,
    element::{EngineContext, Environment, Root, native},
    prelude::*,
};

const COVER: &str = "giligili.cover";
const DETAILS: &str = "giligili.related.details";
const QUARTER_POINT_GRID: f32 = 4.;

pub struct Label {
    pub text: String,
    pub size: f32,
    pub weight: u16,
    pub line_height: f32,
    pub max_lines: usize,
}

impl Label {
    fn new(text: &AttributedText) -> Self {
        let style = text.paragraph_strut_or_first();
        Self {
            text: text.text.clone(),
            size: style.font_size.0,
            weight: style.font_weight,
            line_height: style.line_height.0,
            max_lines: text.max_lines as usize,
        }
    }
}

enum Part {
    Button,
    Cover(usize),
    Details,
    Label(Label),
}

#[derive(Default)]
struct Node {
    children: Vec<NodeId>,
    frame: Bounds<Points>,
    part: Option<Part>,
}

type Nodes = HashMap<NodeId, Node>;

impl Node {
    fn parts(self, nodes: &mut Nodes) -> Option<(usize, Bounds<Points>, Node)> {
        let Part::Button = self.part? else {
            return None;
        };
        let [image, copy] = self.children.as_slice() else {
            return None;
        };
        let image = nodes.remove(image)?;
        let copy = nodes.remove(copy)?;
        let Part::Cover(cover) = image.part? else {
            return None;
        };
        Some((cover, image.frame, copy))
    }
}

fn mount(root: &Root, viewport: Size<Points>, count: usize) -> Option<(Vec<NodeId>, Nodes)> {
    let mut core = Core::new(ApproxTextEngine, viewport);
    core.set_environment(Environment {
        pixel_ratio: QUARTER_POINT_GRID,
        ..Default::default()
    });
    core.mount_root(root);
    let mut nodes = Nodes::new();
    for item in core.commit()?.items {
        match item {
            MountItem::Insert {
                parent,
                child,
                before,
            } => {
                let siblings = &mut nodes.entry(parent).or_default().children;
                if let Some(before) = before {
                    siblings.insert(siblings.iter().position(|id| *id == before)?, child);
                } else {
                    siblings.push(child);
                }
            }
            MountItem::ViewProps { id, props }
                if props.accessibility.role == AccessibilityRole::Button =>
            {
                nodes.entry(id).or_default().part = Some(Part::Button);
            }
            MountItem::Text { id, text, .. } => {
                nodes.entry(id).or_default().part = Some(Part::Label(Label::new(&text)));
            }
            MountItem::Component { id, name, .. } => match &*name {
                DETAILS => nodes.entry(id).or_default().part = Some(Part::Details),
                COVER => {}
                _ => return None,
            },
            MountItem::ComponentProps { id, props } => {
                let (_, value) = props.into_iter().find(|(name, _)| &**name == "index")?;
                let index = usize::try_from(value?.as_u64()?).ok()?;
                nodes.entry(id).or_default().part = Some(Part::Cover(index));
            }
            MountItem::Frame { id, frame } => {
                nodes.entry(id).or_default().frame = frame;
            }
            _ => {}
        }
    }
    let root = nodes.remove(&ROOT_ID)?;
    let [list] = root.children.as_slice() else {
        return None;
    };
    let list = nodes.remove(list)?;
    (list.children.len() == count).then_some((list.children, nodes))
}
