use std::time::Duration;

use regex::Regex;

use super::Cue;

#[derive(Clone, Copy)]
pub enum TranscriptFormat {
    WebVtt,
    Srt,
    SubStation,
}

pub struct Transcript {
    cues: Vec<Cue>,
    changes: Vec<(u64, Option<usize>)>,
}

impl Cue {
    pub fn start(&self) -> Duration {
        Duration::from_millis(self.start_ms)
    }

    pub fn text(&self) -> &str {
        &self.text
    }
}

impl Transcript {
    pub fn parse(source: &str, format: TranscriptFormat) -> Result<Self, &'static str> {
        let source = source
            .trim_start_matches('\u{feff}')
            .replace("\r\n", "\n")
            .replace('\r', "\n");
        let mut cues = Vec::new();
        let invalid = "无法解析字幕时间或正文";
        match format {
            TranscriptFormat::WebVtt | TranscriptFormat::Srt => {
                let tags = Regex::new(r"(?i)</?(?:[a-z][^<>\n]*|[0-9:.]+)>").map_err(|_| invalid)?;
                let mut lines = source.lines().peekable();
                if matches!(format, TranscriptFormat::WebVtt)
                    && !lines.next().is_some_and(|line| line.starts_with("WEBVTT"))
                {
                    return Err("缺少 WEBVTT 文件头");
                }
                while let Some(line) = lines.next() {
                    if line.trim().is_empty() {
                        continue;
                    }
                    if matches!(line.split_whitespace().next(), Some("NOTE" | "STYLE" | "REGION")) {
                        lines.by_ref().take_while(|line| !line.trim().is_empty()).for_each(drop);
                        continue;
                    }
                    let timing = if line.contains("-->") {
                        line
                    } else if lines.peek().is_some_and(|line| line.contains("-->")) {
                        lines.next().ok_or(invalid)?
                    } else {
                        return Err(invalid);
                    };
                    let (start, end) = timing.split_once("-->").ok_or(invalid)?;
                    let end = end.split_whitespace().next().ok_or(invalid)?;
                    let text = lines
                        .by_ref()
                        .take_while(|line| !line.trim().is_empty())
                        .collect::<Vec<_>>()
                        .join("\n");
                    let text = tags
                        .replace_all(&text, "")
                        .replace("&lt;", "<")
                        .replace("&gt;", ">")
                        .replace("&nbsp;", " ")
                        .replace("&amp;", "&");
                    cues.push(parse_cue(start, end, text).ok_or(invalid)?);
                }
            }
            TranscriptFormat::SubStation => {
                let tags = Regex::new(r"\{[^}]*\}").map_err(|_| invalid)?;
                for line in source
                    .lines()
                    .filter_map(|line| line.trim_start().strip_prefix("Dialogue:"))
                {
                    let mut fields = line.splitn(10, ',');
                    let start = fields.nth(1).ok_or(invalid)?;
                    let end = fields.next().ok_or(invalid)?;
                    let text = fields.nth(6).ok_or(invalid)?;
                    let text = tags
                        .replace_all(text, "")
                        .replace("\\N", "\n")
                        .replace("\\n", "\n")
                        .replace("\\h", " ");
                    cues.push(parse_cue(start, end, text).ok_or(invalid)?);
                }
                if cues.is_empty() && !source.contains("[Events]") {
                    return Err(invalid);
                }
            }
        }
        cues.retain(|cue| !cue.text.trim().is_empty());
        Ok(Self::from_cues(cues))
    }

    fn from_cues(mut cues: Vec<Cue>) -> Self {
        cues.sort_by_key(|cue| cue.start_ms);
        let mut changes = Vec::new();
        let mut stack = Vec::<usize>::new();
        for (index, cue) in cues.iter().enumerate() {
            while let Some(&previous) = stack.last() {
                let end = cues[previous].end_ms;
                if end <= cue.start_ms {
                    stack.pop();
                    changes.push((end, stack.last().copied()));
                } else if end <= cue.end_ms {
                    stack.pop();
                } else {
                    break;
                }
            }
            stack.push(index);
            changes.push((cue.start_ms, Some(index)));
        }
        while let Some(index) = stack.pop() {
            changes.push((cues[index].end_ms, stack.last().copied()));
        }
        Self { cues, changes }
    }

    pub fn cues(&self) -> &[Cue] {
        &self.cues
    }

    pub fn current(&self, position: Duration) -> Option<usize> {
        let next = self
            .changes
            .partition_point(|(time, _)| u128::from(*time) <= position.as_millis());
        self.changes[next.checked_sub(1)?].1
    }

    pub fn full_text(&self) -> String {
        self.cues.iter().map(Cue::text).collect::<Vec<_>>().join("\n")
    }
}

fn parse_cue(start: &str, end: &str, text: String) -> Option<Cue> {
    let start_ms = parse_time(start)?;
    let end_ms = parse_time(end)?;
    (end_ms > start_ms).then(|| Cue {
        from: start_ms as f64 / 1000.,
        start_ms,
        end_ms,
        text,
    })
}

fn parse_time(value: &str) -> Option<u64> {
    let (whole, fraction) = value.trim().split_once(['.', ','])?;
    if !(1..=3).contains(&fraction.len()) || !fraction.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let mut parts = whole.rsplit(':');
    let seconds = parts.next()?.parse::<u64>().ok()?;
    let minutes = parts.next()?.parse::<u64>().ok()?;
    let hours = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    if parts.next().is_some() || minutes >= 60 || seconds >= 60 {
        return None;
    }
    hours.checked_mul(3_600_000)?.checked_add(
        minutes * 60_000
            + seconds * 1000
            + fraction.parse::<u64>().ok()? * 10_u64.pow(3 - fraction.len() as u32),
    )
}
