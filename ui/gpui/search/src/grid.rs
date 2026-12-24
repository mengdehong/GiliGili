use app_core::search::{SearchItem, SearchPage};
use serde::{Deserialize, Deserializer, Serializer};

pub(super) type Item = ui_kit::gallery::GridItem<SearchItem>;

pub(super) struct Page {
    pub items: Vec<Item>,
    pub has_next: bool,
}

pub(super) fn prepare(items: Vec<SearchItem>) -> Vec<Item> {
    Item::prepare(items, |item| {
        let video = item.video()?;
        Some((&item.title, video.author.as_deref().unwrap_or_default()))
    })
}

impl From<SearchPage> for Page {
    fn from(page: SearchPage) -> Self {
        Self {
            items: prepare(page.items),
            has_next: page.has_next,
        }
    }
}

pub(super) fn serialize<S: Serializer>(items: &[Item], serializer: S) -> Result<S::Ok, S::Error> {
    serializer.collect_seq(items.iter().map(|item| &item.card))
}

pub(super) fn deserialize<'de, D: Deserializer<'de>>(reader: D) -> Result<Vec<Item>, D::Error> {
    Vec::<SearchItem>::deserialize(reader).map(prepare)
}
