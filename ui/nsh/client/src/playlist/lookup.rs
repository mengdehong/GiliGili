//! A locator refers to *display* rows. It never reorders a playlist or
//! copies playback links into the UI. Only queue titles need a snapshot.
use super::{Detail, Queue};
use media_core::playlist::Order;
use std::{ops::Range, sync::Arc};
use ui_model::playlist::{playback_position, playback_positions};

pub enum Index {
    Queue(Vec<String>),
    Parts(Arc<Detail>),
    Collection(Arc<Detail>, Order),
    Seasons(Arc<Detail>),
}

pub struct Entry<'a> {
    pub number: usize,
    pub title: &'a str,
}

impl Index {
    pub fn queue(queue: &Queue) -> Self {
        let list = queue.list();
        let items = list.entries();
        Self::Queue(
            playback_positions(items.len(), list.order())
                .map(|source| items[source].title().to_owned())
                .collect(),
        )
    }

    pub fn len(&self) -> usize {
        match self {
            Self::Queue(v) => v.len(),
            Self::Parts(d) => d.series().map_or(d.video.parts.len(), |s| s.len()),
            Self::Collection(d, _) => d.video.collection.as_ref().map_or(0, |c| c.episodes.len()),
            Self::Seasons(d) => d.series().map_or(0, |s| s.info.seasons.len()),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn entry(&self, row: usize) -> Option<Entry<'_>> {
        let title = match self {
            Self::Queue(v) => v.get(row)?,
            Self::Collection(d, order) => {
                let items = &d.video.collection.as_ref()?.episodes;
                let index = playback_position(row, items.len(), *order);
                return Some(Entry {
                    number: index + 1,
                    title: &items.get(index)?.title,
                });
            }
            Self::Seasons(d) => &d.series()?.info.seasons.get(row)?.title,
            Self::Parts(d) => {
                if let Some(series) = d.series() {
                    &series.episode(row)?.title
                } else {
                    let part = d.video.parts.get(row)?;
                    return Some(Entry {
                        number: part.number.get() as usize,
                        title: &part.title,
                    });
                }
            }
        };
        Some(Entry {
            number: row + 1,
            title,
        })
    }

    /// Keep all identical titles. Exact numbers take precedence over a
    /// number embedded in a title. #N is an exact row. PN refers to a
    /// part, not row N of a queue that might be in reverse order.
    pub fn search(&self, input: &str) -> Vec<usize> {
        let input = normalized(input.trim());
        if input.is_empty() {
            return Vec::new();
        }
        let row_number = input
            .strip_prefix('#')
            .and_then(|s| s.trim().parse::<usize>().ok());
        let part = match self {
            Self::Parts(d) if d.series().is_none() => app_core::list::part_query(&input),
            _ => None,
        };
        let number = part
            .map(|p| p.get() as usize)
            .or_else(|| input.parse::<usize>().ok());
        let terms: Vec<_> = input.split_whitespace().collect();
        let mut exact = Vec::new();
        let mut matches = Vec::new();
        for row in 0..self.len() {
            let Some(entry) = self.entry(row) else {
                continue;
            };
            let numbered = if matches!(self, Self::Collection(..)) {
                entry.number
            } else {
                row + 1
            };
            if Some(numbered) == row_number || Some(entry.number) == number {
                exact.push(row);
            } else if part.is_none() && row_number.is_none() {
                let title = normalized(entry.title);
                if terms.iter().all(|term| title.contains(term)) {
                    matches.push(row);
                }
            }
        }
        exact.extend(matches);
        exact
    }
}

fn normalized(input: &str) -> String {
    input
        .chars()
        .map(|c| match c {
            '０'..='９' => char::from(b'0' + (c as u32 - '０' as u32) as u8),
            'Ｐ' | 'ｐ' => 'p',
            '＃' => '#',
            _ => c,
        })
        .flat_map(char::to_lowercase)
        .collect()
}

/// Keep every level reachable with a D-pad. Only the open level needs
/// labels and views, including when every episode matches a search.
pub fn groups(range: Range<usize>) -> impl Iterator<Item = Range<usize>> {
    let mut width = 1usize;
    while range.len().div_ceil(width) > 20 {
        width *= 10;
    }
    let end = range.end;
    range
        .step_by(width)
        .map(move |start| start..start.saturating_add(width).min(end))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn episode_numbers_keep_display_identity_and_duplicate_matches() {
        let entries = Index::Queue(
            ["2026 · 2D", "机器人 Intro", "Intro 机器人", "机器人 Intro"]
                .map(str::to_owned)
                .to_vec(),
        );
        assert_eq!(entries.search(" #2 "), [1]);
        assert_eq!(entries.search("＃３"), [2]);
        assert!(entries.search("ｐ９９").is_empty());
        assert_eq!(entries.search("２"), [1, 0]);
        assert_eq!(entries.search("2026"), [0]);
        assert_eq!(entries.search(" Intro   机器 "), [1, 2, 3]);
        assert!(entries.search("").is_empty());
        assert!(entries.entry(usize::MAX).is_none());
        let reversed = Index::Queue(vec!["P314 · 机器人".into(), "P2 · 机器人".into()]);
        assert_eq!(reversed.search("Ｐ３１４"), [0]);
        assert_eq!(reversed.search("#2"), [1]);
    }

    #[test]
    fn a_remote_can_reach_every_row_exactly_once() {
        fn visit(range: Range<usize>, rows: &mut Vec<usize>) {
            let choices = groups(range).collect::<Vec<_>>();
            assert!(choices.len() <= 20);
            for item in choices {
                if item.len() == 1 {
                    rows.push(item.start);
                } else {
                    visit(item, rows);
                }
            }
        }
        for count in [0, 1, 20, 21, 200, 201, 512, 940, 12011] {
            let mut rows = Vec::new();
            visit(0..count, &mut rows);
            assert!(rows.into_iter().eq(0..count));
        }
    }
}
