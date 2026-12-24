mod transcript;
pub use transcript::{Transcript, TranscriptFormat};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextFormat {
    WebVtt,
    Srt,
}

#[derive(Debug)]
pub enum CueTimingError {
    Start,
    End,
    Order,
}

pub struct Cue {
    from: f64,
    start_ms: u64,
    end_ms: u64,
    text: String,
}

impl Cue {
    pub fn new(from: f64, to: f64, text: String) -> Result<Self, CueTimingError> {
        let start_ms = milliseconds(from).ok_or(CueTimingError::Start)?;
        let end_ms = milliseconds(to).ok_or(CueTimingError::End)?;
        if to <= from {
            return Err(CueTimingError::Order);
        }
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        let text = text
            .lines()
            .filter(|line| !line.trim().is_empty())
            .collect::<Vec<_>>()
            .join("\n");
        Ok(Self {
            from: if from == 0.0 { 0.0 } else { from },
            start_ms,
            end_ms: end_ms.max(start_ms + 1),
            text,
        })
    }

    /// Reuse the exact validated text and millisecond rounding in native players.
    pub fn into_parts(self) -> (u64, u64, String) {
        (self.start_ms, self.end_ms, self.text)
    }
}

pub fn ordered(mut cues: Vec<Cue>) -> Vec<Cue> {
    cues.retain(|cue| !cue.text.is_empty());
    cues.sort_by(|left, right| left.from.total_cmp(&right.from));
    cues
}

pub fn render(cues: Vec<Cue>, format: TextFormat) -> String {
    let cues = ordered(cues);
    let (mut output, separator) = match format {
        TextFormat::WebVtt => (String::from("WEBVTT\n\n"), '.'),
        TextFormat::Srt => (String::new(), ','),
    };
    for (index, cue) in cues.into_iter().enumerate() {
        if format == TextFormat::Srt {
            output.push_str(&(index + 1).to_string());
            output.push('\n');
        }
        let start = timestamp(cue.start_ms, separator);
        let end = timestamp(cue.end_ms, separator);
        let text = if format == TextFormat::WebVtt {
            cue.text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
        } else {
            cue.text
        };
        output.push_str(&start);
        output.push_str(" --> ");
        output.push_str(&end);
        output.push('\n');
        output.push_str(&text);
        output.push_str("\n\n");
    }
    output
}

fn milliseconds(seconds: f64) -> Option<u64> {
    let millis = (seconds * 1_000.0).round();
    (seconds >= 0.0 && millis < u64::MAX as f64).then_some(millis as u64)
}

fn timestamp(millis: u64, separator: char) -> String {
    let hours = millis / 3_600_000;
    let minutes = millis / 60_000 % 60;
    let seconds = millis / 1_000 % 60;
    let fraction = millis % 1_000;
    format!("{hours:02}:{minutes:02}:{seconds:02}{separator}{fraction:03}")
}
