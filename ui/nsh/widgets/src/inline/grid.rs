use super::*;
use crate::GridStyle;

pub struct GridCard {
    pub title: Label,
    pub owner: Label,
    pub title_gap: f32,
    pub metadata_height: f32,
}

struct Feed {
    items: Vec<(String, String)>,
    style: GridStyle,
}

#[component]
fn VideoGrid() -> impl IntoElement {
    let Some(feed) = engine_context::<Feed>() else {
        return view();
    };
    view().children(
        feed.items
            .iter()
            .enumerate()
            .map(|(index, (title, owner))| {
                feed.style.tile(
                    native(COVER).prop("index", JsonValue::from(index)).w_full(),
                    title.clone(),
                    owner.clone(),
                    native(DETAILS),
                )
            }),
    )
}

impl Node {
    fn grid_item(self, index: usize, nodes: &mut Nodes) -> Option<GridCard> {
        let (cover, frame, copy) = self.parts(nodes)?;
        if cover != index {
            return None;
        }
        let [title, details] = copy.children.as_slice() else {
            return None;
        };
        let details = nodes.remove(details)?;
        let [owner, slot] = details.children.as_slice() else {
            return None;
        };
        let (Part::Label(title), Part::Label(owner), Part::Details) = (
            nodes.remove(title)?.part?,
            nodes.remove(owner)?.part?,
            nodes.remove(slot)?.part?,
        ) else {
            return None;
        };
        Some(GridCard {
            title,
            owner,
            title_gap: copy.frame.origin.y.0 - frame.origin.y.0 - frame.size.height.0,
            metadata_height: details.frame.size.height.0,
        })
    }
}

pub fn grid_cards(
    style: GridStyle,
    items: impl Iterator<Item = (String, String)>,
) -> Option<Vec<GridCard>> {
    let feed = Feed {
        items: items.collect(),
        style,
    };
    if feed.items.is_empty() {
        return Some(Vec::new());
    }
    let context = EngineContext::default().with(feed);
    let _entered = context.enter();
    let source = engine_context::<Feed>()?;
    let (children, mut nodes) = mount(
        &Root::of::<VideoGrid>(),
        Size::default(),
        source.items.len(),
    )?;
    children
        .into_iter()
        .enumerate()
        .map(|(index, id)| {
            let card = nodes.remove(&id)?.grid_item(index, &mut nodes)?;
            let (title, owner) = &source.items[index];
            (card.title.text == *title && card.owner.text == *owner).then_some(card)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grid_labels_keep_data_and_desktop_style_across_page_sizes() {
        let style = GridStyle {
            title_size: 15.,
            title_line: 22.,
            title_weight: 600,
            title_gap: 6.,
            metadata_height: 28.,
        };
        let data = [
            ("同名", "甲"),
            ("同名", "乙"),
            ("标题 🪐\n第二行", ""),
            ("", "作者"),
        ];
        for count in [0, 1, 25, 384, 3] {
            let input = data
                .iter()
                .cycle()
                .take(count)
                .map(|(title, owner)| (title.to_string(), owner.to_string()));
            let cards = grid_cards(style, input).unwrap();
            assert_eq!(cards.len(), count);
            for (index, card) in cards.iter().enumerate() {
                let (title, owner) = data[index % data.len()];
                assert_eq!(card.title.text, title);
                assert_eq!(card.owner.text, owner);
                assert_eq!(card.title.max_lines, 2);
                assert_eq!(card.title.size, style.title_size);
                assert_eq!(card.title.weight, style.title_weight);
                assert_eq!(card.title.line_height, style.title_line);
                assert_eq!(card.title_gap, style.title_gap);
                assert_eq!(card.metadata_height, style.metadata_height);
                assert_eq!(card.owner.size, 12.);
                assert_eq!(card.owner.weight, 500);
                assert_eq!(card.owner.max_lines, 1);
            }
        }
    }
}
