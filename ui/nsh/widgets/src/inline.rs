use std::collections::HashMap;

use nsh_core::{
    ApproxTextEngine, AttributedText, Core, JsonValue, MountItem, NodeId, ROOT_ID, Size,
    element::{EngineContext, Environment, Root, native},
    prelude::*,
};

use super::RelatedStyle;

const COVER: &str = "giligili.cover";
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

pub struct Row {
    pub cover: usize,
    pub cover_size: [f32; 2],
    pub inset: f32,
    pub cover_gap: f32,
    pub label_gap: f32,
    pub title: Label,
    pub owner: Label,
}

struct Videos(Vec<(String, String)>);

#[component]
fn Recommendations() -> impl IntoElement {
    let Some(videos) = engine_context::<Videos>() else {
        return view();
    };
    view().children(videos.0.iter().enumerate().map(|(index, (title, owner))| {
        let cover = native(COVER)
            .prop("index", JsonValue::from(index))
            .w(px(96.))
            .h(px(54.))
            .flex_none();
        RelatedStyle::desktop(0, 0).row(cover, title.clone(), owner.clone())
    }))
}

enum Part {
    Button,
    Cover(usize),
    Label(Label),
}

#[derive(Default)]
struct Node {
    children: Vec<NodeId>,
    frame: Bounds<Points>,
    part: Option<Part>,
}

impl Node {
    fn row(self, nodes: &mut HashMap<NodeId, Node>) -> Option<Row> {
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
        let [title, owner] = copy.children.as_slice() else {
            return None;
        };
        let title = nodes.remove(title)?;
        let owner = nodes.remove(owner)?;
        let inset = image.frame.origin.x.0;
        let cover_gap = copy.frame.origin.x.0 - inset - image.frame.size.width.0;
        let label_gap = owner.frame.origin.y.0 - title.frame.origin.y.0 - title.frame.size.height.0;
        let Part::Label(title) = title.part? else {
            return None;
        };
        let Part::Label(owner) = owner.part? else {
            return None;
        };
        Some(Row {
            cover,
            cover_size: [image.frame.size.width.0, image.frame.size.height.0],
            inset,
            cover_gap,
            label_gap,
            title,
            owner,
        })
    }
}

pub fn related_rows(videos: impl Iterator<Item = (String, String)>) -> Option<Vec<Row>> {
    let videos = Videos(videos.collect());
    let count = videos.0.len();
    if count == 0 {
        return Some(Vec::new());
    }
    let context = EngineContext::default().with(videos);
    let _entered = context.enter();
    let mut core = Core::new(ApproxTextEngine, Size::default());
    core.set_environment(Environment {
        pixel_ratio: QUARTER_POINT_GRID,
        ..Default::default()
    });
    core.mount_root(&Root::of::<Recommendations>());
    let mut nodes = HashMap::<NodeId, Node>::new();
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
            MountItem::Component { name, .. } if &*name != COVER => return None,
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
    if list.children.len() != count {
        return None;
    }
    list.children
        .into_iter()
        .enumerate()
        .map(|(index, id)| {
            let row = nodes.remove(&id)?.row(&mut nodes)?;
            (row.cover == index).then_some(row)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sidebar_mounts_cover_title_and_owner_for_every_video() {
        let long = "一个很长的标题".repeat(12);
        let titles = ["短标题", long.as_str(), "🦀 GPUI"];
        let contents = related_rows(
            titles
                .iter()
                .map(|title| ((*title).to_owned(), "投稿人".into())),
        )
        .unwrap();
        assert_eq!(contents.len(), titles.len());
        for (index, (row, title)) in contents.iter().zip(titles).enumerate() {
            assert_eq!(row.cover, index);
            assert_eq!(row.cover_size, [96., 54.]);
            assert_eq!(row.inset, 3.5);
            assert_eq!(row.cover_gap, 10.5);
            assert_eq!(row.label_gap, 3.5);
            assert_eq!(row.title.text, title);
            assert_eq!(row.title.size, 14.);
            assert_eq!(row.title.weight, 500);
            assert_eq!(row.title.line_height, 22.);
            assert_eq!(row.owner.size, 12.25);
            assert_eq!(row.title.max_lines, 2);
            assert_eq!(row.owner.text, "投稿人");
            assert_eq!(row.owner.max_lines, 1);
        }
    }

    #[test]
    fn empty_owner_and_whitespace_do_not_shift_later_covers() {
        let data = [
            ("  原样  ", ""),
            ("", "空标题"),
            ("同名", "甲"),
            ("同名", "乙"),
            ("分行\n换行\u{200b} 🎬", "ترحيب"),
        ];
        let result = related_rows(
            data.iter()
                .map(|(title, owner)| (title.to_string(), owner.to_string())),
        )
        .unwrap();
        assert_eq!(result.len(), data.len());
        for (index, &(title, owner)) in data.iter().enumerate() {
            assert_eq!(result[index].cover, index);
            assert_eq!(result[index].title.text, title);
            assert_eq!(result[index].owner.text, owner);
            assert_eq!(result[index].label_gap, 3.5);
        }
    }

    #[test]
    fn changing_the_snapshot_discards_removed_entries() {
        for count in [40, 5, 0, 1] {
            let result =
                related_rows((0..count).map(|i| (format!("视频 {i}"), "作者".into()))).unwrap();
            assert_eq!(result.len(), count);
            for (index, row) in result.iter().enumerate() {
                assert_eq!(row.cover, index);
                assert_eq!(row.title.text, format!("视频 {index}"));
            }
        }
    }
}
