use super::*;
use crate::FinishedStyle;

pub struct Card {
    pub cover: usize,
    pub inset: [f32; 2],
    pub menu: f32,
    pub title: Label,
    pub metadata: Label,
}

struct Finished {
    items: Vec<(String, String)>,
    style: FinishedStyle,
}

#[component]
fn EndScreen() -> impl IntoElement {
    let Some(list) = engine_context::<Finished>() else {
        return view();
    };
    view().children(
        list.items
            .iter()
            .enumerate()
            .map(|(index, (title, metadata))| {
                let cover = native(COVER).prop("index", JsonValue::from(index)).w_full();
                list.style.tile(cover, title.clone(), metadata.clone())
            }),
    )
}

impl Node {
    fn finished(self, nodes: &mut Nodes) -> Option<Card> {
        let (cover, _, copy) = self.parts(nodes)?;
        let [title, metadata] = copy.children.as_slice() else {
            return None;
        };
        let title = nodes.remove(title)?;
        let metadata = nodes.remove(metadata)?;
        let inset = [title.frame.origin.x.0, title.frame.origin.y.0];
        let menu = title.frame.size.width.0 - metadata.frame.size.width.0;
        let (Part::Label(title), Part::Label(metadata)) = (title.part?, metadata.part?) else {
            return None;
        };
        Some(Card {
            cover,
            inset,
            menu,
            title,
            metadata,
        })
    }
}

pub fn finished_cards(
    style: FinishedStyle,
    items: impl Iterator<Item = (String, String)>,
) -> Option<Vec<Card>> {
    let list = Finished {
        items: items.collect(),
        style,
    };
    if list.items.is_empty() {
        return Some(Vec::new());
    }
    let context = EngineContext::default().with(list);
    let _entered = context.enter();
    let source = engine_context::<Finished>()?;
    let (children, mut nodes) = mount(
        &Root::of::<EndScreen>(),
        size(px(style.max_width), px(0.)),
        source.items.len(),
    )?;
    children
        .into_iter()
        .enumerate()
        .map(|(index, id)| {
            let card = nodes.remove(&id)?.finished(&mut nodes)?;
            let (title, metadata) = &source.items[index];
            (card.cover == index && card.title.text == *title && card.metadata.text == *metadata)
                .then_some(card)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finished_cards_preserve_two_title_lines_and_reserve_the_overflow_menu() {
        let titles = ["键盘", "多行标题\n中英文 Arabic العربية 🙉", "同名"];
        let labels = ["", "甲 · 11.4万", "乙"];
        for (count, width) in [(0, 206.), (1, 128.), (2, 172.5), (3, 206.), (3, 240.)] {
            let style = FinishedStyle {
                max_width: width,
                title_line: 17.,
                metadata_line: 16.,
            };
            let cards = finished_cards(
                style,
                (0..count).map(|i| (titles[i].to_owned(), labels[i].to_owned())),
            )
            .unwrap();
            assert_eq!(cards.len(), count);
            for (index, card) in cards.iter().enumerate() {
                assert_eq!(card.cover, index);
                assert_eq!(card.inset, [7., 3.5]);
                assert_eq!(card.menu, 20.);
                assert_eq!(card.title.text, titles[index]);
                assert_eq!(card.title.size, 12.25);
                assert_eq!(card.title.line_height, 17.);
                assert_eq!(card.title.max_lines, 2);
                assert_eq!(card.metadata.text, labels[index]);
                assert_eq!(card.metadata.size, 10.5);
                assert_eq!(card.metadata.line_height, 16.);
                assert_eq!(card.metadata.max_lines, 1);
            }
        }
    }
}
