use app_core::space::content::{ContentItem, ContentKind, Profile, SpaceTab};

use super::video_link;

pub(super) fn video_labels(
    tab: SpaceTab,
    kind: ContentKind,
    recent: bool,
    item: &ContentItem,
) -> Option<(&str, &str)> {
    let upload = matches!(kind, ContentKind::Videos | ContentKind::ChargingVideos)
        || (tab == SpaceTab::Uploads && video_link(item).is_some());
    (recent || upload).then(|| (item.title.as_str(), if recent { creator(item) } else { "" }))
}

fn creator(item: &ContentItem) -> &str {
    item.video_metadata
        .as_ref()
        .and_then(|video| video.creator.as_deref())
        .unwrap_or_default()
}

pub(super) fn rail_labels(item: &ContentItem) -> (String, String) {
    (item.title.clone(), creator(item).to_owned())
}

pub(super) fn preview_tab(profile: &Profile, kind: ContentKind) -> SpaceTab {
    profile
        .tabs
        .iter()
        .find(|tab| tab.sections.contains(&kind))
        .map_or(SpaceTab::Home, |tab| tab.kind)
}
