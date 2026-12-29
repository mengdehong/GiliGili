use super::{Browse, LiveArea, LiveRoomCard};
use serde::{Deserialize, Serialize};
use std::{collections::HashSet, num::NonZeroU32};
pub use ui_model::navigation::AreaSelection as Area;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Source {
    Popular,
    Area(Area),
    Platform,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Layout {
    pub following: bool,
    pub pins: Vec<Area>,
    pub blocks: Vec<(Source, usize)>,
}

impl Default for Layout {
    fn default() -> Self {
        let mut layout = Self {
            following: true,
            pins: Vec::new(),
            blocks: vec![(Source::Popular, 4), (Source::Platform, 1)],
        };
        for (parent, child, count) in [(2, 86, 4), (6, 236, 2), (3, 874, 0)] {
            if let Some(parent) = NonZeroU32::new(parent) {
                layout.add(
                    Area {
                        parent,
                        child: NonZeroU32::new(child),
                    },
                    count,
                );
            }
        }
        layout
    }
}

impl Layout {
    pub const MAX_PINS: usize = 24;

    pub fn add(&mut self, area: Area, count: usize) {
        if self.pins.len() >= Self::MAX_PINS || self.pins.contains(&area) {
            return;
        }
        self.pins.push(area);
        let at = self
            .blocks
            .iter()
            .position(|(s, _)| *s == Source::Platform)
            .unwrap_or(self.blocks.len());
        self.blocks.insert(at, (Source::Area(area), count));
    }

    pub fn remove(&mut self, area: Area) {
        self.pins.retain(|a| *a != area);
        self.blocks.retain(|(s, _)| *s != Source::Area(area));
    }

    pub fn normalize(&mut self) {
        let mut pins = HashSet::new();
        self.pins
            .retain(|a| pins.len() < Self::MAX_PINS && pins.insert(*a));
        let mut seen = HashSet::new();
        self.blocks.retain_mut(|(source, count)| {
            if !seen.insert(*source) {
                return false;
            }
            match source {
                Source::Platform => *count = usize::from(*count > 0),
                Source::Area(a) if !pins.contains(a) => return false,
                _ if !matches!(*count, 0 | 2 | 4 | 6) => *count = 2,
                _ => {}
            }
            true
        });
        for source in [Source::Popular, Source::Platform]
            .into_iter()
            .chain(self.pins.iter().copied().map(Source::Area))
        {
            if seen.insert(source) {
                self.blocks.push((source, 0))
            }
        }
    }

    pub fn visible(&self) -> impl Iterator<Item = (Source, usize)> + '_ {
        self.blocks.iter().copied().filter(|(_, count)| *count > 0)
    }
}

pub fn selection(section: Browse) -> Option<Area> {
    match section {
        Browse::Area { parent, child } => Some(Area { parent, child }),
        Browse::Channel { area, .. } => Some(area),
        _ => None,
    }
}

pub fn name(areas: &[LiveArea], area: Area) -> Option<&str> {
    let parent = areas.iter().find(|a| a.id == area.parent)?;
    match area.child {
        Some(id) => parent
            .children
            .iter()
            .find(|c| c.id == id)
            .map(|c| c.name.as_str()),
        None => Some(&parent.name),
    }
}

pub fn find(areas: &[LiveArea], name: &str) -> Option<Area> {
    areas.iter().find_map(|a| {
        let child = if a.name == name {
            None
        } else {
            Some(a.children.iter().find(|c| c.name == name)?.id)
        };
        Some(Area {
            parent: a.id,
            child,
        })
    })
}

pub fn samples(areas: &[LiveArea]) -> Vec<Area> {
    let mut ids = HashSet::new();
    ["网游", "手游", "单机游戏", "虚拟主播", "娱乐", "生活"]
        .into_iter()
        .filter_map(|n| areas.iter().find(|a| a.name == n))
        .chain(areas.iter())
        .filter(|a| ids.insert(a.id))
        .take(6)
        .map(|a| Area {
            parent: a.id,
            child: None,
        })
        .collect()
}

pub fn ranked<'a>(
    groups: impl Iterator<Item = &'a [LiveRoomCard]>,
    balanced: bool,
) -> Vec<&'a LiveRoomCard> {
    let mut rooms = Vec::new();
    for group in groups {
        let mut live: Vec<_> = group.iter().filter(|r| r.live).collect();
        live.sort_by_key(|r| std::cmp::Reverse(r.online));
        rooms.extend(live.into_iter().enumerate());
    }
    rooms.sort_by_key(|(rank, r)| {
        (
            if balanced { *rank } else { 0 },
            std::cmp::Reverse(r.online),
        )
    });
    let mut seen = HashSet::new();
    rooms
        .into_iter()
        .filter_map(|(_, r)| seen.insert(r.room).then_some(r))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::num::NonZeroU64;

    #[test]
    fn ranking_balances_sources_and_rejects_duplicates_and_ended_rooms() {
        let room = |id, online, live| LiveRoomCard {
            room: NonZeroU64::new(id).unwrap(),
            online: Some(online),
            live,
            title: String::new(),
            streamer_id: None,
            streamer: None,
            area: None,
            cover: None,
            first_frame: None,
        };
        let a = [room(1, 90, true), room(2, 100, true), room(3, 110, false)];
        let b = [room(4, 50, true), room(1, 20, true)];
        let ids = |balanced| {
            ranked([&a[..], &b[..]].into_iter(), balanced)
                .iter()
                .map(|r| r.room.get())
                .collect::<Vec<_>>()
        };
        assert_eq!(ids(false), [2, 1, 4]);
        assert_eq!(ids(true), [2, 4, 1]);
    }

    #[test]
    fn layout_keeps_shortcuts_independent_of_order_and_disabled_sources() {
        let mut l = Layout::default();
        let pin = l.pins[0];
        l.pins.swap(0, 1);
        l.blocks.push((Source::Area(pin), 6));
        l.blocks.retain(|(s, _)| *s != Source::Platform);
        l.normalize();
        assert_eq!(l.visible().nth(1), Some((Source::Area(pin), 4)));
        assert!(!l.visible().any(|(s, _)| s == Source::Platform));
        l.remove(pin);
        l.add(pin, 0);
        assert!(!l.visible().any(|(s, _)| s == Source::Area(pin)));
        assert_eq!(l.pins.last(), Some(&pin));
    }
}
