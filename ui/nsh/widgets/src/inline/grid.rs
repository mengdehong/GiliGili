use super::*;
use crate::{GridStyle, RailStyle};

pub struct GridCard {
    pub title: Label,
    pub owner: Label,
    pub title_gap: f32,
    pub metadata_height: f32,
}

struct Feed {
    items: Vec<(String, String)>,
    style: Style,
}

#[derive(Clone, Copy)]
enum Style {
    Grid(GridStyle),
    Rail(RailStyle),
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
                let cover = native(COVER).prop("index", JsonValue::from(index)).w_full();
                let details = native(DETAILS);
                match feed.style {
                    Style::Grid(style) => style.tile(cover, title.clone(), owner.clone(), details),
                    Style::Rail(style) => style.tile(
                        cover,
                        title.clone(),
                        owner.clone(),
                        [rgb(0); 2],
                        Some(details),
                    ),
                }
            }),
    )
}

impl Node {
    fn grid_item(self, style: Style, index: usize, nodes: &mut Nodes) -> Option<GridCard> {
        let (cover, frame, top, title, details) = match style {
            Style::Grid(_) => {
                let (cover, frame, copy) = self.parts(nodes)?;
                let [title, details] = copy.children.as_slice() else {
                    return None;
                };
                (cover, frame, copy.frame.origin.y.0, *title, *details)
            }
            Style::Rail(_) => {
                let Part::Button = self.part? else {
                    return None;
                };
                let [cover, title, details] = self.children.as_slice() else {
                    return None;
                };
                let image = nodes.remove(cover)?;
                let Part::Cover(cover) = image.part? else {
                    return None;
                };
                (
                    cover,
                    image.frame,
                    nodes.get(title)?.frame.origin.y.0,
                    *title,
                    *details,
                )
            }
        };
        if cover != index {
            return None;
        }
        let details = nodes.remove(&details)?;
        let [owner, slot] = details.children.as_slice() else {
            return None;
        };
        let (Part::Label(title), Part::Label(owner), Part::Details) = (
            nodes.remove(&title)?.part?,
            nodes.remove(owner)?.part?,
            nodes.remove(slot)?.part?,
        ) else {
            return None;
        };
        Some(GridCard {
            title,
            owner,
            title_gap: top - frame.origin.y.0 - frame.size.height.0,
            metadata_height: details.frame.size.height.0,
        })
    }
}

pub fn grid_cards(
    style: GridStyle,
    items: impl Iterator<Item = (String, String)>,
) -> Option<Vec<GridCard>> {
    cards(Style::Grid(style), items)
}

pub fn rail_cards(
    style: RailStyle,
    items: impl Iterator<Item = (String, String)>,
) -> Option<Vec<GridCard>> {
    cards(Style::Rail(style), items)
}

fn cards(style: Style, items: impl Iterator<Item = (String, String)>) -> Option<Vec<GridCard>> {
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
            let card = nodes.remove(&id)?.grid_item(style, index, &mut nodes)?;
            let (title, owner) = &source.items[index];
            (card.title.text == *title && card.owner.text == *owner).then_some(card)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compact_rail_keeps_two_title_lines_and_one_status_line() {
        let style = RailStyle {
            title_size: 12.25,
            title_lines: 2,
            title_weight: Some(500),
            subtitle_size: 10.5,
            gap: 3.5,
        };
        let labels = [("第一行\n第二行".to_owned(), "已看完".to_owned())];
        let cards = rail_cards(style, labels.into_iter()).unwrap();
        assert_eq!(cards[0].title.max_lines, 2);
        assert_eq!(cards[0].owner.max_lines, 1);
        assert_eq!(cards[0].title.text, "第一行\n第二行");
        assert_eq!(cards[0].owner.text, "已看完");
    }

    #[test]
    fn media_rail_keeps_single_line_labels_in_cover_order() {
        let labels = [
            ("同名", "作者"),
            ("同名", "作者 · 看到 01:23"),
            ("带换行的长标题\n第二行", ""),
            ("", "已看完"),
        ];
        let style = crate::RailStyle {
            title_size: 12.25,
            title_lines: 1,
            title_weight: Some(500),
            subtitle_size: 10.5,
            gap: 3.5,
        };
        for count in [0, 1, 20, 80, 2] {
            let input = labels
                .iter()
                .cycle()
                .take(count)
                .map(|(a, b)| (a.to_string(), b.to_string()));
            let cards = rail_cards(style, input).unwrap();
            assert_eq!(cards.len(), count);
            for (index, card) in cards.iter().enumerate() {
                let (title, owner) = labels[index % labels.len()];
                assert_eq!(card.title.text, title);
                assert_eq!(card.owner.text, owner);
                assert_eq!(card.title.max_lines, 1);
                assert_eq!(card.owner.max_lines, 1);
                assert_eq!(card.title.weight, 500);
                assert_eq!(card.title.size, style.title_size);
                assert_eq!(card.owner.size, style.subtitle_size);
                assert_eq!(card.title_gap, style.gap);
            }
        }
    }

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
