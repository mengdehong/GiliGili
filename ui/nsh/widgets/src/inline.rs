mod finished;
mod grid;

pub use finished::{Card, finished_cards};
pub use grid::{GridCard, grid_cards, rail_cards};

use std::collections::HashMap;

use nsh_core::{
    ApproxTextEngine, AttributedText, Core, JsonValue, MountItem, NodeId, ROOT_ID, Size,
    element::{EngineContext, Environment, Root, native},
    prelude::*,
};

use super::RelatedStyle;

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

pub struct Row {
    pub cover: usize,
    pub cover_size: [f32; 2],
    pub inset: f32,
    pub cover_gap: f32,
    pub label_gap: f32,
    pub title: Label,
    pub subtitle: Option<Label>,
    pub details: bool,
}

struct Item {
    title: String,
    subtitle: Option<String>,
    details: bool,
}

struct List {
    items: Vec<Item>,
    cover_size: [f32; 2],
}

#[component]
fn Recommendations() -> impl IntoElement {
    let Some(list) = engine_context::<List>() else {
        return view();
    };
    view().children(list.items.iter().enumerate().map(|(index, item)| {
        let cover = native(COVER)
            .prop("index", JsonValue::from(index))
            .w(px(list.cover_size[0]))
            .h(px(list.cover_size[1]))
            .flex_none();
        RelatedStyle::desktop(0, 0).row_with_details(
            cover,
            item.title.clone(),
            item.subtitle.clone(),
            item.details.then(|| native(DETAILS)),
        )
    }))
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

    fn row(self, nodes: &mut Nodes) -> Option<Row> {
        let (cover, image, copy) = self.parts(nodes)?;
        let [title, more @ ..] = copy.children.as_slice() else {
            return None;
        };
        let title = nodes.remove(title)?;
        let inset = image.origin.x.0;
        let cover_gap = copy.frame.origin.x.0 - inset - image.size.width.0;
        let mut label_gap = 0.;
        let mut subtitle = None;
        let mut details = false;
        for id in more {
            let line = nodes.remove(id)?;
            if subtitle.is_none() {
                label_gap =
                    line.frame.origin.y.0 - title.frame.origin.y.0 - title.frame.size.height.0;
            }
            match line.part? {
                Part::Label(label) if subtitle.is_none() && !details => subtitle = Some(label),
                Part::Details if !details => details = true,
                _ => return None,
            }
        }
        let Part::Label(title) = title.part? else {
            return None;
        };
        Some(Row {
            cover,
            cover_size: [image.size.width.0, image.size.height.0],
            inset,
            cover_gap,
            label_gap,
            title,
            subtitle,
            details,
        })
    }
}

pub fn related_rows(videos: impl Iterator<Item = (String, String)>) -> Option<Vec<Row>> {
    mount_rows(List {
        items: videos
            .map(|(title, owner)| Item {
                title,
                subtitle: Some(owner),
                details: false,
            })
            .collect(),
        cover_size: [96., 54.],
    })
}

pub fn related_seasons(
    seasons: impl Iterator<Item = (String, Option<String>, bool)>,
) -> Option<Vec<Row>> {
    mount_rows(List {
        items: seasons
            .map(|(title, subtitle, details)| Item {
                title,
                subtitle,
                details,
            })
            .collect(),
        cover_size: [48., 64.],
    })
}

fn mount_rows(list: List) -> Option<Vec<Row>> {
    if list.items.is_empty() {
        return Some(Vec::new());
    }
    let context = EngineContext::default().with(list);
    let _entered = context.enter();
    let source = engine_context::<List>()?;
    let (children, mut nodes) = mount(
        &Root::of::<Recommendations>(),
        Size::default(),
        source.items.len(),
    )?;
    children
        .into_iter()
        .enumerate()
        .map(|(index, id)| {
            let row = nodes.remove(&id)?.row(&mut nodes)?;
            let item = &source.items[index];
            (row.cover == index
                && row.cover_size == source.cover_size
                && row.title.text == item.title
                && row.subtitle.as_ref().map(|s| &s.text) == item.subtitle.as_ref()
                && row.details == item.details)
                .then_some(row)
        })
        .collect()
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
            let owner = row.subtitle.as_ref().unwrap();
            assert_eq!(owner.size, 12.25);
            assert_eq!(row.title.max_lines, 2);
            assert_eq!(owner.text, "投稿人");
            assert_eq!(owner.max_lines, 1);
            assert!(!row.details);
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
            assert_eq!(result[index].subtitle.as_ref().unwrap().text, owner);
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

    #[test]
    fn portrait_rows_keep_optional_subtitles_and_badges_in_order() {
        let inputs = [
            ("同名", None, false),
            ("新番", Some("全 12 集"), false),
            ("同名", None, true),
            ("特别篇", Some("日本 · 冒险"), true),
            ("剧场版", Some(""), true),
        ];
        let rows = related_seasons(inputs.iter().map(|&(title, subtitle, details)| {
            (title.to_owned(), subtitle.map(str::to_owned), details)
        }))
        .unwrap();
        assert_eq!(rows.len(), inputs.len());
        for (index, (title, subtitle, details)) in inputs.into_iter().enumerate() {
            let row = &rows[index];
            assert_eq!(row.cover, index);
            assert_eq!(row.cover_size, [48., 64.]);
            assert_eq!(row.inset, 3.5);
            assert_eq!(row.cover_gap, 10.5);
            assert_eq!(row.title.text, title);
            assert_eq!(row.title.max_lines, 2);
            assert_eq!(
                row.subtitle.as_ref().map(|label| label.text.as_str()),
                subtitle
            );
            assert_eq!(row.details, details);
            if subtitle.is_some() || details {
                assert_eq!(row.label_gap, 3.5);
            }
        }
    }
}
