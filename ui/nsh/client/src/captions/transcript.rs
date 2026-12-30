use std::{collections::BTreeSet, sync::OnceLock};

use serde::Serialize;

use super::{MAX_CUES, RequestError, invalid};

const MAX_TEXT: usize = 1000;
pub(crate) const MAX_WINDOW: usize = 400;

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Subtitle {
    pub start_ms: u64,
    pub end_ms: u64,
    pub text: String,
}

pub struct Line {
    pub start_ms: u64,
    pub end_ms: u64,
    pub text: String,
}

#[derive(Clone, Copy)]
struct Change {
    at: u64,
    active: Option<usize>,
}

/// The list retains all original lines. The overlay chooses the most
/// recently started active line and restores a longer one after an overlap.
pub struct Transcript {
    lines: Box<[Line]>,
    changes: Box<[Change]>,
    folded: OnceLock<Vec<String>>,
}

impl Transcript {
    pub(super) fn new(
        input: impl IntoIterator<Item = (u64, u64, String)>,
    ) -> Result<Self, RequestError> {
        let mut lines = Vec::new();
        for (start_ms, end_ms, mut text) in input {
            if lines.len() == MAX_CUES || start_ms >= end_ms || end_ms > i64::MAX as u64 {
                return Err(invalid());
            }
            if let Some((cut, _)) = text.char_indices().nth(MAX_TEXT) {
                text.truncate(cut);
            }
            if !text.trim().is_empty() {
                lines.push(Line {
                    start_ms,
                    end_ms,
                    text,
                });
            }
        }
        if lines.is_empty() {
            return Err(invalid());
        }
        if !lines.is_sorted_by_key(|line| line.start_ms) {
            lines.sort_by_key(|line| line.start_ms);
        }
        let mut events = Vec::with_capacity(lines.len() * 2);
        for (i, line) in lines.iter().enumerate() {
            events.push((line.start_ms, true, i));
            events.push((line.end_ms, false, i));
        }
        events.sort_unstable();
        let mut showing = BTreeSet::new();
        let mut changes = Vec::with_capacity(events.len());
        let mut last = None;
        let mut events = events.into_iter().peekable();
        while let Some((at, begin, i)) = events.next() {
            if begin {
                showing.insert(i);
            } else {
                showing.remove(&i);
            }
            if events.peek().is_some_and(|e| e.0 == at) {
                continue;
            }
            let active = showing.last().copied();
            if active != last {
                changes.push(Change { at, active });
                last = active;
            }
        }
        Ok(Self {
            lines: lines.into_boxed_slice(),
            changes: changes.into_boxed_slice(),
            folded: OnceLock::new(),
        })
    }

    pub fn lines(&self) -> &[Line] {
        &self.lines
    }

    pub fn active(&self, position_ms: u64, offset_ms: i32) -> Option<usize> {
        let at = position_ms.checked_add_signed(-i64::from(offset_ms))?;
        let end = self.changes.partition_point(|change| change.at <= at);
        self.changes.get(end.checked_sub(1)?)?.active
    }

    pub fn nearest(&self, position_ms: u64, offset_ms: i32) -> usize {
        self.active(position_ms, offset_ms).unwrap_or_else(|| {
            let at = position_ms.saturating_add_signed(-i64::from(offset_ms));
            self.lines
                .partition_point(|line| line.start_ms <= at)
                .saturating_sub(1)
        })
    }

    pub fn start(&self, index: usize, offset_ms: i32) -> Option<u64> {
        Some(
            self.lines
                .get(index)?
                .start_ms
                .saturating_add_signed(i64::from(offset_ms)),
        )
    }

    /// Local substring search. Never persists or submits a user's query.
    pub fn search(&self, query: &str) -> Vec<usize> {
        let needle = query
            .trim()
            .chars()
            .take(96)
            .collect::<String>()
            .to_lowercase();
        if needle.is_empty() {
            return (0..self.lines.len()).collect();
        }
        let folded = self.folded.get_or_init(|| {
            self.lines
                .iter()
                .map(|line| line.text.to_lowercase())
                .collect()
        });
        folded
            .iter()
            .enumerate()
            .filter_map(|(i, line)| line.contains(&needle).then_some(i))
            .collect()
    }

    pub(super) fn window(
        &self,
        second: Option<&Transcript>,
        start: u64,
        end: u64,
        offset_ms: i32,
    ) -> Vec<Subtitle> {
        let mut main = Cursor::at(Some(self), start, offset_ms);
        let mut other = Cursor::at(second, start, offset_ms);
        let mut at = start;
        let mut cues = Vec::new();
        while at < end && cues.len() < MAX_WINDOW {
            let until = main.next().min(other.next()).min(end);
            let text = match (main.text(), other.text()) {
                (Some(a), Some(b)) if a != b => Some(format!("{a}\n{b}")),
                (Some(text), _) | (_, Some(text)) => Some(text.to_owned()),
                _ => None,
            };
            if let Some(text) = text {
                cues.push(Subtitle {
                    start_ms: at,
                    end_ms: until,
                    text,
                });
            }
            at = until;
            main.advance(at);
            other.advance(at);
        }
        cues
    }
}

struct Cursor<'a> {
    lines: &'a [Line],
    changes: &'a [Change],
    offset_ms: i64,
    active: Option<usize>,
}

impl<'a> Cursor<'a> {
    fn at(doc: Option<&'a Transcript>, start: u64, offset_ms: i32) -> Self {
        let mut cursor = Self {
            lines: doc.map_or(&[], |v| &v.lines),
            changes: doc.map_or(&[], |v| &v.changes),
            offset_ms: i64::from(offset_ms),
            active: None,
        };
        cursor.advance(start);
        cursor
    }

    fn next(&self) -> u64 {
        self.changes
            .first()
            .map_or(u64::MAX, |c| c.at.saturating_add_signed(self.offset_ms))
    }

    fn advance(&mut self, at: u64) {
        let count = self
            .changes
            .partition_point(|c| c.at.saturating_add_signed(self.offset_ms) <= at);
        if count > 0 {
            self.active = self.changes[count - 1].active;
            self.changes = &self.changes[count..];
        }
    }

    fn text(&self) -> Option<&str> {
        Some(&self.lines.get(self.active?)?.text)
    }
}

impl Transcript {
    pub(super) fn from_cache(vtt: &str) -> Result<Self, RequestError> {
        Self::new(cached_lines(vtt).map_err(|_| invalid())?)
    }
}

// Decode the exact WebVTT subset emitted by media_core::subtitles::render.
fn cached_lines(vtt: &str) -> Result<Vec<(u64, u64, String)>, String> {
    fn milliseconds(raw: &str) -> Option<u64> {
        let (h, rest) = raw.split_once(':')?;
        let (m, rest) = rest.split_once(':')?;
        let (s, ms) = rest.split_once('.')?;
        let hours = h.parse::<u64>().ok()?;
        let minutes = m.parse::<u64>().ok()?;
        let seconds = s.parse::<u64>().ok()?;
        let fraction = ms.parse::<u64>().ok()?;
        if minutes >= 60 || seconds >= 60 || ms.len() != 3 || fraction >= 1000 {
            return None;
        }
        hours
            .checked_mul(3_600_000)?
            .checked_add(minutes * 60_000 + seconds * 1000 + fraction)
    }
    let bad = "离线字幕损坏";
    if vtt.len() > app_core::subtitles::MAX_TRACK_BYTES {
        return Err("离线字幕超过资源限制".into());
    }
    let mut cues = Vec::new();
    for block in vtt
        .strip_prefix("WEBVTT\n\n")
        .ok_or(bad)?
        .split("\n\n")
        .filter(|s| !s.is_empty())
    {
        let (timing, text) = block.split_once('\n').ok_or(bad)?;
        let (start, end) = timing.split_once(" --> ").ok_or(bad)?;
        let start_ms = milliseconds(start).ok_or(bad)?;
        let end_ms = milliseconds(end).ok_or(bad)?;
        if start_ms >= end_ms || cues.len() >= MAX_CUES {
            return Err(bad.into());
        }
        let text = text
            .replace("&lt;", "<")
            .replace("&gt;", ">")
            .replace("&amp;", "&");
        cues.push((start_ms, end_ms, text));
    }
    Ok(cues)
}

#[cfg(test)]
mod tests {
    use super::*;
    use media_core::subtitles::{Cue, TextFormat, render};

    fn doc(lines: &[(u64, u64, &str)]) -> Transcript {
        Transcript::new(lines.iter().map(|&(a, b, s)| (a, b, s.to_owned()))).unwrap()
    }

    #[test]
    fn saved_vtt_is_read_without_resolving_any_network_address() {
        let text = "开场 & <标题>\n&分行";
        let cue = Cue::new(1.5, 4.020, text.into()).ok().unwrap();
        let vtt = render(vec![cue], TextFormat::WebVtt);
        let transcript = Transcript::from_cache(&vtt).unwrap();
        let line = &transcript.lines()[0];
        assert_eq!(line.text, text);
        assert_eq!((line.start_ms, line.end_ms), (1500, 4020));
        assert!(Transcript::from_cache(&vtt.replace("04.020", "00.020")).is_err());
    }

    #[test]
    fn overlaps_and_adjacent_boundaries_have_one_deterministic_active_row() {
        let t = doc(&[(400, 500, "short"), (0, 900, "long"), (500, 850, "middle")]);
        for (at, expected) in [
            (0, Some(0)),
            (400, Some(1)),
            (500, Some(2)),
            (850, Some(0)),
            (900, None),
        ] {
            assert_eq!(t.active(at, 0), expected);
        }
        let cues = t.window(None, 250, 1200, 0);
        assert_eq!(
            cues.iter()
                .map(|c| (c.start_ms, c.end_ms, c.text.as_str()))
                .collect::<Vec<_>>(),
            [
                (250, 400, "long"),
                (400, 500, "short"),
                (500, 850, "middle"),
                (850, 900, "long")
            ]
        );
        assert_eq!(t.nearest(900, 0), 2);
    }

    #[test]
    fn bilingual_windows_split_on_either_boundary_and_do_not_duplicate_equal_text() {
        let a = doc(&[(1500, 3500, "甲"), (4000, 6000, "结束")]);
        let b = doc(&[(1000, 2500, "A"), (2500, 3000, "B"), (4000, 6000, "结束")]);
        let cues = a.window(Some(&b), 500, 5200, 250);
        assert_eq!(
            cues.iter()
                .map(|c| (c.start_ms, c.end_ms, c.text.as_str()))
                .collect::<Vec<_>>(),
            [
                (1250, 1750, "A"),
                (1750, 2750, "甲\nA"),
                (2750, 3250, "甲\nB"),
                (3250, 3750, "甲"),
                (4250, 5200, "结束")
            ]
        );
        assert_eq!(a.start(1, 250), Some(4250));
        assert_eq!(a.active(4249, 250), None);
        assert_eq!(a.active(4250, 250), Some(1));
    }

    #[test]
    fn negative_shift_trims_past_lines_and_search_keeps_original_indices() {
        let t = doc(&[
            (100, 200, "Go"),
            (300, 800, "Rust 语言"),
            (900, 950, "RUST"),
        ]);
        assert_eq!(t.active(0, -500), Some(1));
        let window = t.window(None, 0, 500, -500);
        assert_eq!(window.len(), 2);
        assert_eq!((window[0].start_ms, window[0].end_ms), (0, 300));
        assert_eq!(t.start(1, -500), Some(0));
        assert_eq!(t.search(" rust "), [1, 2]);
        assert_eq!(t.search("语言"), [1]);
        assert_eq!(t.search(""), [0, 1, 2]);
    }

    #[test]
    fn bounded_cues_reject_invalid_intervals_and_limit_native_windows() {
        assert!(Transcript::new([(2, 1, String::new())]).is_err());
        assert!(Transcript::new([(0, u64::MAX, "a".into())]).is_err());
        let item = Transcript::new((0..500).map(|n| (n, n + 1, "长".repeat(1100)))).unwrap();
        assert_eq!(item.lines()[0].text.chars().count(), MAX_TEXT);
        assert_eq!(item.window(None, 0, 500, 0).len(), MAX_WINDOW);
        assert!(Transcript::new((0..=MAX_CUES as u64).map(|n| (n, n + 1, "a".into()))).is_err());
    }
}
