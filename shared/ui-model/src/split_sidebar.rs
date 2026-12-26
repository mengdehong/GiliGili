use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tab {
    Queue,
    Danmaku,
    Related,
    Parts,
    Comments,
    Notes,
    About,
    Chapters,
    Collection,
    Seasons,
}

impl Tab {
    pub fn is_section(self) -> bool {
        matches!(
            self,
            Self::Parts | Self::Collection | Self::Chapters | Self::Queue | Self::Seasons
        )
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Queue => "队列",
            Self::Danmaku => "弹幕列表",
            Self::Related => "推荐",
            Self::Parts => "选集",
            Self::Comments => "评论",
            Self::Notes => "笔记",
            Self::About => "简介",
            Self::Chapters => "章节",
            Self::Collection => "合集",
            Self::Seasons => "系列",
        }
    }
}

pub const MIN_PANE_HEIGHT: f32 = 180.;
pub const MIN_HEIGHT: f32 = 380.;

fn default_ratio() -> f32 {
    0.5
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SplitSidebar {
    pub top: Tab,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bottom: Option<Tab>,
    #[serde(default = "default_ratio")]
    pub ratio: f32,
}

impl SplitSidebar {
    pub fn new(top: Tab) -> Self {
        Self { top, bottom: None, ratio: 0.5 }
    }

    pub fn normalize(mut self) -> Self {
        self.ratio = if self.ratio.is_finite() {
            self.ratio.clamp(0.25, 0.75)
        } else {
            0.5
        };
        if self.bottom == Some(self.top) {
            self.bottom = None;
        }
        self
    }

    pub fn contains(self, tab: Tab) -> bool {
        self.top == tab || self.bottom == Some(tab)
    }

    fn complement(tab: Tab, tabs: &[Tab]) -> Option<Tab> {
        use Tab::*;
        [Comments, Parts, Collection, About, Related]
            .into_iter()
            .chain(tabs.iter().copied())
            .find(|&candidate| candidate != tab && tabs.contains(&candidate))
    }

    pub fn reconcile(mut self, tabs: &[Tab]) -> Option<Self> {
        if !tabs.contains(&self.top) {
            self.top = tabs
                .iter()
                .copied()
                .find(|&t| Some(t) != self.bottom)
                .unwrap_or(*tabs.first()?);
        }
        if self.bottom.is_some_and(|t| t == self.top || !tabs.contains(&t)) {
            self.bottom = Self::complement(self.top, tabs);
        }
        Some(self)
    }

    pub fn split(&mut self, tabs: &[Tab]) {
        self.bottom = Self::complement(self.top, tabs);
    }

    pub fn select(&mut self, bottom: bool, tab: Tab) {
        if let Some(other) = self.bottom {
            if bottom {
                if self.top == tab {
                    self.top = other;
                }
                self.bottom = Some(tab);
                return;
            }
            if other == tab {
                self.bottom = Some(self.top);
            }
        }
        self.top = tab;
    }

    pub fn dock(&mut self, tab: Tab, ratio: f32, tabs: &[Tab]) {
        if !tabs.contains(&tab) {
            return;
        }
        if self.top == tab {
            let Some(other) = Self::complement(tab, tabs) else {
                return;
            };
            self.top = other;
        }
        self.bottom = Some(tab);
        self.ratio = ratio.clamp(0.25, 0.75);
    }

    pub fn merge(&mut self, keep_bottom: bool) {
        if let Some(tab) = self.bottom.take()
            && keep_bottom
        {
            self.top = tab;
        }
    }

    pub fn release(&mut self, ratio: f32) {
        if !(0.18..=0.82).contains(&ratio) {
            self.merge(ratio < 0.18);
        } else {
            self.ratio = [1. / 3., 0.5, 2. / 3.]
                .into_iter()
                .find(|r| (ratio - r).abs() <= 0.035)
                .unwrap_or(ratio.clamp(0.25, 0.75));
        }
    }

    pub fn divider(self, height: f32) -> Option<f32> {
        self.bottom?;
        Self::position(height, self.ratio)
    }

    pub fn position(height: f32, ratio: f32) -> Option<f32> {
        if height < MIN_HEIGHT || !height.is_finite() || !ratio.is_finite() {
            return None;
        }
        let limit = MIN_PANE_HEIGHT.max(height * 0.25);
        Some((height * ratio).clamp(limit, height - limit))
    }
}

#[derive(Default, Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(from = "StoredSidebarMemory", into = "StoredSidebarMemory")]
pub struct SidebarMemory([Option<SplitSidebar>; 2]);

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct StoredSidebarMemory {
    #[serde(skip_serializing_if = "Option::is_none")]
    single: Option<SplitSidebar>,
    #[serde(skip_serializing_if = "Option::is_none")]
    multi: Option<SplitSidebar>,
}

impl From<StoredSidebarMemory> for SidebarMemory {
    fn from(stored: StoredSidebarMemory) -> Self {
        Self([
            stored.single.map(SplitSidebar::normalize),
            stored.multi.map(SplitSidebar::normalize),
        ])
    }
}

impl From<SidebarMemory> for StoredSidebarMemory {
    fn from(memory: SidebarMemory) -> Self {
        Self {
            single: memory.0[0].map(SplitSidebar::normalize),
            multi: memory.0[1].map(SplitSidebar::normalize),
        }
    }
}

impl PartialEq for SidebarMemory {
    fn eq(&self, other: &Self) -> bool {
        let slot = |item: Option<SplitSidebar>| {
            item.map(|layout| {
                let layout = layout.normalize();
                (layout.top, layout.bottom, layout.ratio.to_bits())
            })
        };
        slot(self.0[0]) == slot(other.0[0]) && slot(self.0[1]) == slot(other.0[1])
    }
}

impl Eq for SidebarMemory {}

impl SidebarMemory {
    pub fn multi(tabs: &[Tab]) -> bool {
        tabs.iter().any(|t| matches!(t, Tab::Parts | Tab::Collection))
    }

    pub fn is_empty(self) -> bool {
        self.0[0].is_none() && self.0[1].is_none()
    }

    pub fn normalize(&mut self) {
        for slot in &mut self.0 {
            *slot = slot.map(SplitSidebar::normalize);
        }
    }

    pub fn save(&mut self, tabs: &[Tab], layout: SplitSidebar) {
        self.0[usize::from(Self::multi(tabs))] = Some(layout.normalize());
    }

    pub fn restore(self, tabs: &[Tab]) -> Option<SplitSidebar> {
        self.0[usize::from(Self::multi(tabs))]?.normalize().reconcile(tabs)
    }
}

#[cfg(test)]
mod tests {
    use super::{*, Tab::*};
    const MULTI: &[Tab] = &[Related, Parts, Comments, Notes, Danmaku];
    const SINGLE: &[Tab] = &[Related, Comments, Danmaku];

    #[test]
    fn pairs_and_swaps() {
        for top in [Related, Parts, Danmaku, About] {
            let mut s = SplitSidebar::new(top);
            assert_eq!(s.bottom, None);
            s.split(MULTI);
            assert_eq!(s.bottom, Some(Comments));
            s.select(false, Comments);
            assert_eq!((s.top, s.bottom), (Comments, Some(top)));
            s.select(true, Comments);
            assert_eq!((s.top, s.bottom), (top, Some(Comments)));
        }
        let mut s = SplitSidebar::new(Comments);
        s.split(MULTI);
        assert_eq!(s.bottom, Some(Parts));
        s.split(&[About, Comments, Notes, Danmaku]);
        assert_eq!(s.bottom, Some(About));
        s.split(SINGLE);
        assert_eq!(s.bottom, Some(Related));
        s.dock(Comments, 0.5, MULTI);
        assert_eq!((s.top, s.bottom), (Parts, Some(Comments)));
    }

    #[test]
    fn resize_and_merge() {
        let mut s = SplitSidebar::new(Parts);
        s.split(MULTI);
        assert_eq!(s.divider(379.), None);
        s.release(0.21);
        assert_eq!(s.divider(380.), Some(180.));
        assert_eq!(s.divider(800.), Some(200.));
        for (input, want) in [(0.31, 1. / 3.), (0.53, 0.5), (0.68, 2. / 3.), (0.59, 0.59)] {
            s.release(input);
            assert_eq!(s.ratio, want);
        }
        let mut other = s;
        s.release(0.17);
        other.release(0.83);
        assert_eq!((s.top, s.bottom), (Comments, None));
        assert_eq!((other.top, other.bottom), (Parts, None));
    }

    #[test]
    fn restores_each_kind_and_repairs_missing_tabs() {
        let mut memory = SidebarMemory::default();
        let mut s = SplitSidebar::new(Notes);
        s.dock(Parts, 0.4, MULTI);
        memory.save(MULTI, s);
        let mut single = SplitSidebar::new(Related);
        single.dock(Comments, 0.65, SINGLE);
        memory.save(SINGLE, single);
        assert_eq!(memory.restore(SINGLE), Some(single));
        assert_eq!(memory.restore(MULTI), Some(s));
        assert_eq!(memory.restore(&MULTI[..3]).unwrap().top, Related);
        assert_eq!(s.reconcile(&[Related]).unwrap().bottom, None);
        assert_eq!(s.reconcile(&[]), None);
    }

    #[test]
    fn sidebar_memory_round_trips_and_normalizes_invalid_ratios_and_duplicate_tabs()
    -> Result<(), serde_json::Error> {
        let empty = SidebarMemory::default();
        assert!(empty.is_empty());
        assert_eq!(serde_json::to_value(empty)?, serde_json::json!({}));

        let mut memory = SidebarMemory::default();
        let mut multi = SplitSidebar::new(Parts);
        multi.dock(Comments, 1. / 3., MULTI);
        memory.save(MULTI, multi);
        let mut single = SplitSidebar::new(About);
        single.dock(Danmaku, 0.65, &[About, Comments, Danmaku]);
        memory.save(&[About, Comments, Danmaku], single);

        let encoded = serde_json::to_value(memory)?;
        let decoded: SidebarMemory = serde_json::from_value(encoded)?;
        assert_eq!(decoded, memory);
        assert_eq!(decoded.restore(MULTI), Some(multi));
        assert_eq!(decoded.restore(&[About, Comments, Danmaku]), Some(single));

        let repaired: SidebarMemory = serde_json::from_value(serde_json::json!({
            "single": { "top": "comments", "bottom": "comments", "ratio": 9.0 },
            "multi": { "top": "parts", "bottom": "notes", "ratio": 0.05 }
        }))?;
        assert_eq!(
            repaired.restore(SINGLE),
            Some(SplitSidebar { top: Comments, bottom: None, ratio: 0.75 })
        );
        assert_eq!(
            repaired.restore(MULTI),
            Some(SplitSidebar { top: Parts, bottom: Some(Notes), ratio: 0.25 })
        );
        let normalized_nan = SplitSidebar {
            top: Related,
            bottom: Some(Comments),
            ratio: f32::NAN,
        }
        .normalize();
        assert_eq!(normalized_nan.ratio, 0.5);
        Ok(())
    }
}
