//! Navigation preferences use stable identities. Each host chooses which
//! destinations exist and which slots are fixed for the active layout.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum FeedTab {
    #[default]
    All,
    Video,
    TextAndImage,
    Forward,
    Pgc,
}

impl FeedTab {
    pub const TABS: [(Self, &'static str); 5] = [
        (Self::All, "全部"),
        (Self::Video, "投稿"),
        (Self::TextAndImage, "图文"),
        (Self::Forward, "转发"),
        (Self::Pgc, "番剧"),
    ];

    pub fn source(self) -> app_core::dynamics::Source {
        use app_core::dynamics::Source;
        match self {
            Self::All => Source::All,
            Self::Video => Source::Video,
            Self::TextAndImage => Source::TextAndImage,
            Self::Forward => Source::Forward,
            Self::Pgc => Source::Pgc,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NavigationLayout {
    #[default]
    Sidebar,
    Bottom,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum HomeTab {
    #[default]
    Recommend,
    Popular,
    Ranking,
    Weekly,
    Classics,
}

impl HomeTab {
    pub const ALL: [Self; 5] = [
        Self::Recommend,
        Self::Popular,
        Self::Ranking,
        Self::Weekly,
        Self::Classics,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Recommend => "推荐",
            Self::Popular => "热门",
            Self::Ranking => "排行榜",
            Self::Weekly => "每周必看",
            Self::Classics => "入站必刷",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct Placement<T> {
    pub item: T,
    pub visible: bool,
}

impl<T: Copy + PartialEq> Placement<T> {
    pub fn normalize(items: &mut Vec<Self>, defaults: &[T]) {
        let mut seen = Vec::new();
        items.retain(|entry| {
            if seen.contains(&entry.item) {
                return false;
            }
            seen.push(entry.item);
            true
        });
        for &item in defaults {
            if !seen.contains(&item) {
                items.push(Self { item, visible: true });
            }
        }
    }

    /// Move by identity, leaving every non-editable slot in place.
    pub fn move_to(items: &mut [Self], source: T, target: T, editable: impl Fn(T) -> bool) {
        if !editable(source) || !editable(target) {
            return;
        }
        let position = |item| items.iter().position(|entry| entry.item == item);
        let (Some(from), Some(to)) = (position(source), position(target)) else {
            return;
        };
        let mut current = from;
        for offset in 1..=from.abs_diff(to) {
            let next = if from < to { from + offset } else { from - offset };
            if editable(items[next].item) {
                items.swap(current, next);
                current = next;
            }
        }
    }

    pub fn defaults(items: &[T]) -> Vec<Self> {
        items.iter().map(|&item| Self { item, visible: true }).collect()
    }

    pub fn visible(items: &[Self]) -> impl Iterator<Item = T> + '_ {
        items.iter().filter(|e| e.visible).map(|e| e.item)
    }

    pub fn can_toggle(items: &[Self], item: T) -> bool {
        Self::visible(items).any(|other| other != item)
    }

    /// At least one tab must remain accessible.
    pub fn toggle(items: &mut [Self], item: T) {
        if Self::can_toggle(items, item)
            && let Some(entry) = items.iter_mut().find(|entry| entry.item == item)
        {
            entry.visible = !entry.visible;
        }
    }
}

impl<T: Copy + PartialEq + Default> Placement<T> {
    pub fn normalize_tabs(items: &mut Vec<Self>, defaults: &[T]) {
        Self::normalize(items, defaults);
        if !items.iter().any(|entry| entry.visible)
            && let Some(entry) = items.iter_mut().find(|entry| entry.item == T::default())
        {
            entry.visible = true;
        }
    }

    pub fn available(items: &[Self], preferred: T, start: Option<T>) -> T {
        if Self::visible(items).any(|tab| tab == preferred) {
            preferred
        } else {
            Self::first(items, start)
        }
    }

    /// Prefer the configured startup tab, then the product default, then
    /// the first visible tab in the user's order.
    pub fn first(items: &[Self], start: Option<T>) -> T {
        start
            .into_iter()
            .chain([T::default()])
            .find(|&item| Self::visible(items).any(|tab| tab == item))
            .or_else(|| Self::visible(items).next())
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reorder_preserves_fixed_slots_and_first_occurrences() {
        let mut entries = Placement::defaults(&[2, 1, 3, 1, 4]);
        entries[1].visible = false;
        Placement::normalize(&mut entries, &[1, 2, 3, 4, 5]);
        Placement::move_to(&mut entries, 5, 2, |item| item != 3);
        assert_eq!(entries.iter().map(|p| p.item).collect::<Vec<_>>(), [5, 2, 3, 1, 4]);
        assert_eq!(Placement::visible(&entries).collect::<Vec<_>>(), [5, 2, 3, 4]);
    }

    #[test]
    fn hidden_selection_falls_back_without_losing_the_last_tab() {
        use HomeTab::*;
        let mut entries = Placement::defaults(&[Weekly, Popular, Recommend]);
        Placement::toggle(&mut entries, Popular);
        assert_eq!(Placement::first(&entries, Some(Popular)), Recommend);
        assert_eq!(Placement::available(&entries, Weekly, Some(Recommend)), Weekly);
        Placement::toggle(&mut entries, Recommend);
        Placement::toggle(&mut entries, Weekly);
        assert_eq!(Placement::available(&entries, Popular, None), Weekly);
        assert_eq!(Placement::visible(&entries).count(), 1);
    }
}
