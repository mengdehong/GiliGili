use app_core::{
    Episode,
    space::content::{ContentItem, ContentKind, ContentPage, Cursor, Profile, SpaceTab},
};

use super::{Mode, REACTIONS, video_entries, video_link};

pub(super) type Item = ui_kit::gallery::GridItem<ContentItem>;

pub(super) struct GridPage {
    pub items: Vec<Item>,
    pub next: Option<Cursor>,
}

pub(super) fn upload_video(tab: SpaceTab, kind: ContentKind, item: &ContentItem) -> bool {
    matches!(kind, ContentKind::Videos | ContentKind::ChargingVideos)
        || (tab == SpaceTab::Uploads && video_link(item).is_some())
}

pub(super) fn creator(item: &ContentItem, recent: bool) -> &str {
    item.video_metadata
        .as_ref()
        .filter(|_| recent)
        .and_then(|video| video.creator.as_deref())
        .unwrap_or_default()
}

pub(super) fn rail_labels(item: &ContentItem) -> (String, String) {
    (item.title.clone(), creator(item, true).to_owned())
}

impl GridPage {
    pub fn rail(page: ContentPage) -> Self {
        let items = Item::rail(page.items, rail_labels);
        Self { items, next: page.next }
    }

    pub fn new(tab: SpaceTab, kind: ContentKind, recent: bool, page: ContentPage) -> Self {
        let items = Item::prepare(page.items, |item| {
            (recent || upload_video(tab, kind, item))
                .then(|| (item.title.as_str(), creator(item, recent)))
        });
        Self { items, next: page.next }
    }

    pub fn videos(&self) -> impl Iterator<Item = Episode> + '_ {
        video_entries(self.items.iter().map(|item| &item.card))
    }
}

pub(super) struct DisplayProfile {
    pub info: Profile,
    pub previews: Vec<(ContentKind, GridPage)>,
}

impl std::ops::Deref for DisplayProfile {
    type Target = Profile;

    fn deref(&self) -> &Profile {
        &self.info
    }
}

impl DisplayProfile {
    pub fn new(mut info: Profile, mode: Mode) -> Self {
        let previews = std::mem::take(&mut info.previews)
            .into_iter()
            .map(|(kind, page)| {
                let page = if mode == Mode::Mine && REACTIONS.contains(&kind) {
                    GridPage::rail(page)
                } else {
                    GridPage::new(preview_tab(&info, kind), kind, false, page)
                };
                (kind, page)
            })
            .collect();
        Self { info, previews }
    }
}

pub(super) fn preview_tab(profile: &Profile, kind: ContentKind) -> SpaceTab {
    profile
        .tabs
        .iter()
        .find(|tab| tab.sections.contains(&kind))
        .map_or(SpaceTab::Home, |tab| tab.kind)
}
