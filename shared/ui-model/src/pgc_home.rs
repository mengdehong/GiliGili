use app_core::pgc_browse::{
    BrowseKind, FilmCategory, IndexCategory, IndexField, IndexFilters, IndexGroup, IndexOption,
};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PgcSelection {
    pub field: IndexField,
    pub keywords: Vec<String>,
    #[serde(default)]
    pub sort: Option<String>,
}

impl PgcSelection {
    pub fn order(keyword: impl Into<String>, sort: Option<&str>) -> Self {
        Self {
            field: IndexField::Order,
            keywords: vec![keyword.into()],
            sort: sort.map(str::to_owned),
        }
    }

    pub fn single(field: IndexField, keyword: impl Into<String>) -> Self {
        Self { field, keywords: vec![keyword.into()], sort: None }
    }

    pub fn order_keyword(&self) -> Option<&str> {
        (self.field == IndexField::Order)
            .then(|| self.keywords.first().map(String::as_str))
            .flatten()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PgcView {
    pub category: IndexCategory,
    #[serde(default)]
    pub selections: Vec<PgcSelection>,
}

impl PgcView {
    pub fn sort(category: IndexCategory, keyword: &str, sort: Option<&str>) -> Self {
        let mut view = Self {
            category,
            selections: vec![PgcSelection::order(keyword, sort)],
        };
        view.canonicalize();
        view
    }

    pub fn category_only(category: IndexCategory) -> Self {
        Self { category, selections: Vec::new() }
    }

    pub fn kind(&self) -> BrowseKind {
        match self.category {
            IndexCategory::Anime => BrowseKind::Anime,
            IndexCategory::Film(_) => BrowseKind::Film,
        }
    }

    pub fn from_filters(category: IndexCategory, filters: &IndexFilters) -> Self {
        let mut selections = Vec::new();
        for group in filters.groups() {
            if *group.field() == IndexField::Order {
                let opt = group.selected_option();
                selections.push(PgcSelection {
                    field: IndexField::Order,
                    keywords: vec![opt.keyword.clone()],
                    sort: opt.sort.clone(),
                });
                continue;
            }
            let keywords: Vec<String> = group.active_options().map(|opt| opt.keyword.clone()).collect();
            if !keywords.is_empty() {
                selections.push(PgcSelection { field: group.field().clone(), keywords, sort: None });
            }
        }
        let mut view = Self { category, selections };
        view.canonicalize();
        view
    }

    pub fn canonicalize(&mut self) {
        for selection in &mut self.selections {
            let mut seen = HashSet::new();
            selection
                .keywords
                .retain(|k| !k.trim().is_empty() && seen.insert(k.clone()));
            if selection.field == IndexField::Order {
                selection.keywords.truncate(1);
            }
        }
        self.selections.retain(|s| !s.keywords.is_empty());
        let mut seen_fields = Vec::new();
        self.selections.retain(|s| {
            if seen_fields.contains(&s.field) {
                false
            } else {
                seen_fields.push(s.field.clone());
                true
            }
        });
        self.selections.sort_by(|a, b| {
            field_rank(&a.field)
                .cmp(&field_rank(&b.field))
                .then_with(|| field_extra(&a.field).cmp(field_extra(&b.field)))
        });
    }

    pub fn apply_to(&self, template: &IndexFilters) -> IndexFilters {
        let mut filters = template.clone();
        for (i, group) in template.groups().iter().enumerate() {
            let Some(selection) = self.selections.iter().find(|s| s.field == *group.field()) else {
                continue;
            };
            if *group.field() == IndexField::Order {
                if let Some(keyword) = selection.keywords.first()
                    && let Some(pos) =
                        find_order_option(group.items(), keyword, selection.sort.as_deref())
                {
                    filters.select(i, pos);
                }
                continue;
            }
            let matched: Vec<usize> = group
                .items()
                .iter()
                .enumerate()
                .skip(1)
                .filter_map(|(j, opt)| selection.keywords.contains(&opt.keyword).then_some(j))
                .collect();
            if matched.is_empty() {
                continue;
            }
            if group.is_year() && matched.len() > 1 {
                filters.select_years(i, matched[0], matched[matched.len() - 1]);
            } else if matched.len() == 1 {
                filters.select(i, matched[0]);
            } else {
                for j in matched {
                    filters.toggle(i, j);
                }
            }
        }
        filters
    }

    pub fn auto_label(&self, template: &IndexFilters) -> String {
        let resolved = self.apply_to(template);
        let mut parts = Vec::new();
        if let IndexCategory::Film(cat) = self.category
            && cat != FilmCategory::All
        {
            parts.push(cat.label().to_owned());
        }
        let mut filter_parts = Vec::new();
        for group in resolved.groups() {
            if *group.field() == IndexField::Order || group.active_option().is_none() {
                continue;
            }
            filter_parts.push(summarize_group(group));
        }
        let order_name = resolved
            .groups()
            .iter()
            .find(|g| *g.field() == IndexField::Order)
            .map(|g| g.selected_option().name.clone());
        let order_explicit = self.selections.iter().any(|s| s.field == IndexField::Order);
        if filter_parts.is_empty() {
            if let Some(order) = order_name
                && (order_explicit || parts.is_empty())
            {
                parts.push(order);
            }
        } else {
            parts.extend(filter_parts);
            if let Some(group) = resolved.groups().iter().find(|g| *g.field() == IndexField::Order)
                && group.active_option().is_some()
            {
                parts.push(group.selected_option().name.clone());
            }
        }
        if parts.is_empty() {
            match self.category {
                IndexCategory::Anime => "全部番剧".into(),
                IndexCategory::Film(cat) => {
                    if cat == FilmCategory::All {
                        "全部影视".into()
                    } else {
                        cat.label().into()
                    }
                }
            }
        } else {
            parts.join(" · ")
        }
    }

    pub fn is_sort_only(&self) -> bool {
        self.selections.len() == 1 && self.selections[0].field == IndexField::Order
    }
}

fn find_order_option(items: &[IndexOption], keyword: &str, sort: Option<&str>) -> Option<usize> {
    if let Some(sort) = sort
        && let Some(pos) = items
            .iter()
            .position(|opt| opt.keyword == keyword && opt.sort.as_deref() == Some(sort))
    {
        return Some(pos);
    }
    items.iter().position(|opt| opt.keyword == keyword)
}

fn summarize_group(group: &IndexGroup) -> String {
    let names: Vec<&str> = group.active_options().map(|o| o.name.as_str()).collect();
    if group.is_year() && names.len() > 1 {
        let oldest = names[names.len() - 1];
        let start = oldest.rsplit_once('-').map_or(oldest, |(_, from)| from);
        let end = names[0].split_once('-').map_or(names[0], |(to, _)| to);
        format!("{start}–{end}")
    } else if names.len() > 2 {
        format!("{} 等{}项", names[0], names.len())
    } else {
        names.join("、")
    }
}

fn field_rank(field: &IndexField) -> u8 {
    match field {
        IndexField::Order => 0,
        IndexField::Region => 1,
        IndexField::Style => 2,
        IndexField::Year | IndexField::ReleaseDate => 3,
        IndexField::Status => 4,
        IndexField::Version => 5,
        IndexField::Filter(_) => 6,
    }
}

fn field_extra(field: &IndexField) -> &str {
    match field {
        IndexField::Filter(name) => name.as_str(),
        _ => "",
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PgcPin {
    pub view: PgcView,
    pub label: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PgcSource {
    View(PgcView),
    Fallback,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ContinueStyle {
    #[default]
    Compact,
    Poster,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PgcHomeLayout {
    pub continue_watching: bool,
    #[serde(default)]
    pub continue_style: ContinueStyle,
    pub pins: Vec<PgcPin>,
    pub blocks: Vec<(PgcSource, u8)>,
    pub fallback_order: PgcSelection,
}

impl PgcHomeLayout {
    pub const MAX_PINS: usize = 24;

    pub fn default_for(kind: BrowseKind) -> Self {
        match kind {
            BrowseKind::Anime => {
                let mut layout = Self {
                    continue_watching: true,
                    continue_style: ContinueStyle::Compact,
                    pins: Vec::new(),
                    blocks: vec![(PgcSource::Fallback, 1)],
                    fallback_order: PgcSelection::order("8", Some("0")),
                };
                for (keyword, label, rows) in [
                    ("0", "最近更新", 1),
                    ("4", "最高评分", 1),
                    ("3", "最多追番", 0),
                    ("2", "最多播放", 0),
                ] {
                    layout.add(
                        PgcPin {
                            view: PgcView::sort(IndexCategory::Anime, keyword, Some("0")),
                            label: label.into(),
                        },
                        rows,
                    );
                }
                layout
            }
            BrowseKind::Film => {
                let category = IndexCategory::Film(FilmCategory::All);
                let mut layout = Self {
                    continue_watching: true,
                    continue_style: ContinueStyle::Compact,
                    pins: Vec::new(),
                    blocks: vec![(PgcSource::Fallback, 1)],
                    fallback_order: PgcSelection::order("2", Some("0")),
                };
                for (keyword, label, rows) in
                    [("0", "最近更新", 1), ("6", "最新上映", 1), ("2", "最多播放", 0)]
                {
                    layout.add(
                        PgcPin {
                            view: PgcView::sort(category, keyword, Some("0")),
                            label: label.into(),
                        },
                        rows,
                    );
                }
                layout
            }
        }
    }

    pub fn default_fallback_order(kind: BrowseKind) -> PgcSelection {
        match kind {
            BrowseKind::Anime => PgcSelection::order("8", Some("0")),
            BrowseKind::Film => PgcSelection::order("2", Some("0")),
        }
    }

    pub fn contains(&self, view: &PgcView) -> bool {
        self.pins.iter().any(|pin| pin.view == *view)
    }

    pub fn label_for(&self, view: &PgcView) -> Option<&str> {
        self.pins
            .iter()
            .find(|pin| pin.view == *view)
            .map(|pin| pin.label.as_str())
    }

    pub fn add(&mut self, mut pin: PgcPin, rows: u8) {
        pin.view.canonicalize();
        if self.pins.len() >= Self::MAX_PINS || self.contains(&pin.view) {
            return;
        }
        let source = PgcSource::View(pin.view.clone());
        self.pins.push(pin);
        let at = self
            .blocks
            .iter()
            .position(|(s, _)| *s == PgcSource::Fallback)
            .unwrap_or(self.blocks.len());
        self.blocks.insert(at, (source, rows.min(2)));
    }

    pub fn remove(&mut self, view: &PgcView) {
        self.pins.retain(|pin| pin.view != *view);
        self.blocks
            .retain(|(source, _)| !matches!(source, PgcSource::View(v) if v == view));
    }

    pub fn normalize(&mut self, kind: BrowseKind) {
        let mut seen_views = HashSet::new();
        self.pins.retain_mut(|pin| {
            pin.view.canonicalize();
            pin.view.kind() == kind
                && !pin.label.trim().is_empty()
                && seen_views.len() < Self::MAX_PINS
                && seen_views.insert(pin.view.clone())
        });
        let mut seen_blocks = HashSet::new();
        self.blocks.retain_mut(|(source, rows)| {
            if let PgcSource::View(view) = source {
                view.canonicalize();
                if !seen_views.contains(view) {
                    return false;
                }
            }
            if !seen_blocks.insert(source.clone()) {
                return false;
            }
            match source {
                PgcSource::Fallback => *rows = u8::from(*rows > 0),
                PgcSource::View(_) => *rows = (*rows).min(2),
            }
            true
        });
        for pin in &self.pins {
            let source = PgcSource::View(pin.view.clone());
            if seen_blocks.insert(source.clone()) {
                self.blocks.push((source, 0));
            }
        }
        if seen_blocks.insert(PgcSource::Fallback) {
            self.blocks.push((PgcSource::Fallback, 0));
        }
        if self.fallback_order.field != IndexField::Order
            || self.fallback_order.keywords.is_empty()
            || self.fallback_order.keywords[0].trim().is_empty()
        {
            self.fallback_order = Self::default_fallback_order(kind);
        } else {
            self.fallback_order.keywords.truncate(1);
        }
    }

    pub fn visible(&self) -> impl Iterator<Item = (&PgcSource, u8)> + '_ {
        self.blocks
            .iter()
            .filter(|(_, rows)| *rows > 0)
            .map(|(source, rows)| (source, *rows))
    }

    pub fn fallback_view(&self, kind: BrowseKind) -> PgcView {
        let category = match kind {
            BrowseKind::Anime => IndexCategory::Anime,
            BrowseKind::Film => IndexCategory::Film(FilmCategory::All),
        };
        let mut view = PgcView {
            category,
            selections: vec![self.fallback_order.clone()],
        };
        view.canonicalize();
        view
    }

    pub fn fallback_label(&self, kind: BrowseKind, template: Option<&IndexFilters>) -> String {
        if let Some(filters) = template
            && let Some(group) = filters.groups().iter().find(|g| *g.field() == IndexField::Order)
            && let Some(keyword) = self.fallback_order.order_keyword()
            && let Some(pos) =
                find_order_option(group.items(), keyword, self.fallback_order.sort.as_deref())
        {
            return group.items()[pos].name.clone();
        }
        match (kind, self.fallback_order.order_keyword()) {
            (BrowseKind::Anime, Some("8")) => "综合排序".into(),
            (BrowseKind::Anime, Some("3")) => "最多追番".into(),
            (BrowseKind::Anime, Some("2")) => "最多播放".into(),
            (BrowseKind::Anime, Some("0")) => "最近更新".into(),
            (BrowseKind::Anime, Some("4")) => "最高评分".into(),
            (BrowseKind::Film, Some("2")) => "最多播放".into(),
            (BrowseKind::Film, Some("0")) => "最近更新".into(),
            (BrowseKind::Film, Some("6")) => "最新上映".into(),
            (BrowseKind::Anime, _) => "综合排序".into(),
            (BrowseKind::Film, _) => "最多播放".into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_anime_filters() -> IndexFilters {
        let group = |name: &str, field: IndexField, items: &[(&str, &str, Option<&str>)]| {
            IndexGroup::new(
                name.into(),
                field,
                items
                    .iter()
                    .map(|&(k, n, s)| IndexOption {
                        keyword: k.into(),
                        name: n.into(),
                        sort: s.map(str::to_owned),
                    })
                    .collect(),
            )
            .unwrap()
        };
        IndexFilters(vec![
            group(
                "排序",
                IndexField::Order,
                &[
                    ("8", "综合排序", Some("0")),
                    ("3", "最多追番", Some("0")),
                    ("2", "最多播放", Some("0")),
                    ("0", "最近更新", Some("0")),
                    ("4", "最高评分", Some("0")),
                ],
            ),
            group(
                "地区",
                IndexField::Region,
                &[("-1", "全部地区", None), ("1,6,7", "国产", None), ("2", "日本", None)],
            ),
            group(
                "风格",
                IndexField::Style,
                &[
                    ("-1", "全部风格", None),
                    ("10010", "原创", None),
                    ("10022", "日常", None),
                    ("10057", "悬疑", None),
                ],
            ),
            group(
                "年份",
                IndexField::Year,
                &[
                    ("-1", "全部年份", None),
                    ("[2026,2027)", "2026", None),
                    ("[2025,2026)", "2025", None),
                    ("[2024,2025)", "2024", None),
                ],
            ),
        ])
    }

    #[test]
    fn pgc_view_round_trips_multi_select_year_range_and_auto_labels() {
        let template = sample_anime_filters();
        let mut draft = template.clone();
        draft.select(0, 4);
        draft.select(1, 2);
        draft.toggle(2, 2);
        draft.toggle(2, 3);
        draft.select_years(3, 1, 2);

        let view = PgcView::from_filters(IndexCategory::Anime, &draft);
        assert_eq!(view.auto_label(&template), "日本 · 日常、悬疑 · 2025–2026 · 最高评分");

        let restored = view.apply_to(&template);
        assert!(restored.same_query(&draft));

        let sort_only = PgcView::sort(IndexCategory::Anime, "0", Some("0"));
        assert_eq!(sort_only.auto_label(&template), "最近更新");
        let applied_sort = sort_only.apply_to(&template);
        assert_eq!(applied_sort.groups()[0].selected_option().keyword, "0");
    }

    #[test]
    fn layout_normalization_keeps_order_clamps_rows_and_preserves_hidden_blocks() {
        let mut layout = PgcHomeLayout::default_for(BrowseKind::Anime);
        assert_eq!(layout.pins.len(), 4);
        assert_eq!(layout.visible().count(), 3);

        let first = layout.pins[0].view.clone();
        layout.pins.swap(0, 1);
        layout.blocks.push((PgcSource::View(first.clone()), 9));
        layout.blocks.retain(|(s, _)| *s != PgcSource::Fallback);
        layout.pins.push(PgcPin {
            view: PgcView::sort(IndexCategory::Film(FilmCategory::All), "0", Some("0")),
            label: "跨品类无效".into(),
        });
        layout.normalize(BrowseKind::Anime);

        assert_eq!(layout.pins.len(), 4);
        assert!(!layout.visible().any(|(s, _)| *s == PgcSource::Fallback));
        assert!(
            layout
                .blocks
                .iter()
                .any(|(s, rows)| *s == PgcSource::View(first.clone()) && *rows == 1)
        );

        layout.remove(&first);
        assert!(!layout.contains(&first));
        layout.add(PgcPin { view: first.clone(), label: "最近更新".into() }, 0);
        assert!(!layout.visible().any(|(s, _)| *s == PgcSource::View(first.clone())));
        assert_eq!(layout.pins.last().map(|p| &p.view), Some(&first));
    }
}
