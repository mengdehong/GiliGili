use super::{DecodeEvidence, Greybox, Playback};
use std::{
    fs::File,
    io::{BufRead, BufReader},
    path::Path,
};

impl Playback {
    pub(super) fn decoder_confirmed(&self) -> bool {
        self.decoder.as_ref().is_some_and(DecodeEvidence::confirmed)
    }

    pub(super) fn retain_decoder(&mut self, candidate: Option<DecodeEvidence>) {
        if let Some(info) = candidate {
            if let Some(previous) = self.decoder.as_mut() {
                previous.merge(info);
            } else {
                self.decoder = Some(info);
            }
        }
    }
}

impl DecodeEvidence {
    fn confirmed(&self) -> bool {
        self.codec.is_some() && self.hardware_decoder.is_some()
    }

    fn merge(&mut self, info: Self) {
        if self.confirmed() {
            return;
        }
        if info.confirmed() {
            *self = info;
        } else if (self.width, self.height) == (info.width, info.height) {
            self.codec = self.codec.take().or(info.codec);
            self.hardware_decoder = self.hardware_decoder.take().or(info.hardware_decoder);
        }
    }
}

pub(super) fn read_greybox(log: &Path) -> Greybox {
    let mut result = match File::open(log).map(BufReader::new).and_then(parse_startup) {
        Ok(data) => data,
        Err(error) => {
            eprintln!("  startup timing unavailable · {error}");
            Greybox::default()
        }
    };
    result.log = Some(log.into());
    result
}

fn parse_startup(input: impl BufRead) -> std::io::Result<Greybox> {
    let mut attempts = std::collections::BTreeMap::<u64, Greybox>::new();
    for line in input.split(b'\n') {
        let line = line?;
        let Some(record) = std::str::from_utf8(&line)
            .ok()
            .and_then(|s| s.strip_prefix("giligili.startup "))
        else {
            continue;
        };
        let field = |key| record.split_ascii_whitespace().find_map(|part| part.strip_prefix(key));
        let Some(attempt) = field("attempt=").and_then(|s| s.parse().ok()) else {
            continue;
        };
        let Some(elapsed) = field("elapsed_us=").and_then(|s| s.parse::<u64>().ok()) else {
            continue;
        };
        let result = attempts
            .entry(attempt)
            .or_insert_with(|| Greybox { attempt: Some(attempt), ..Greybox::default() });
        let timing = match field("stage=") {
            Some("MpvFileLoaded") => &mut result.mpv_file_loaded_ms,
            Some("FirstFrameProduced") => &mut result.first_frame_produced_ms,
            Some("FirstFramePaintPass") => &mut result.first_frame_paint_pass_ms,
            _ => continue,
        };
        let millis = elapsed as f64 / 1000.0;
        *timing = Some(timing.map_or(millis, |v| v.min(millis)));
    }
    Ok(attempts
        .into_values()
        .max_by_key(|a| {
            (
                a.first_frame_paint_pass_ms.is_some(),
                a.first_frame_produced_ms.is_some(),
                a.mpv_file_loaded_ms.is_some(),
                std::cmp::Reverse(a.attempt),
            )
        })
        .unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::Result;

    #[test]
    fn reads_fragmented_reordered_startup_without_mixing_attempts() -> Result<()> {
        let lines = b"giligili.startup attempt=1 stage=MpvFileLoaded elapsed_us=1\n\xff\n\
            giligili.startup stage=FirstFramePaintPass elapsed_us=360000 attempt=2\n\
            giligili.startup attempt=2 stage=FirstFrameProduced elapsed_us=340000\n\
            giligili.startup attempt=2 stage=FirstFramePaintPass elapsed_us=390000\n\
            giligili.startup attempt=2 stage=MpvFileLoaded elapsed_us=2000\n\
            giligili.startup attempt=3 stage=FirstFrameProduced elapsed_us=";
        let trace = parse_startup(BufReader::with_capacity(3, &lines[..]))?;
        assert_eq!(trace.attempt, Some(2));
        assert_eq!(trace.mpv_file_loaded_ms, Some(2.0));
        assert_eq!(trace.first_frame_produced_ms, Some(340.0));
        assert_eq!(trace.first_frame_paint_pass_ms, Some(360.0));
        Ok(())
    }

    #[test]
    fn decoder_evidence_survives_partial_and_reordered_probes() {
        let observation = |codec, hardware_decoder| DecodeEvidence {
            width: 3840,
            height: 2160,
            codec,
            hardware_decoder,
        };
        let mut decoder = observation(None, Some("videotoolbox".into()));
        decoder.merge(observation(Some("hevc".into()), None));
        decoder.merge(observation(None, None));
        assert!(decoder.confirmed());
        assert_eq!(decoder.codec.as_deref(), Some("hevc"));
        assert_eq!(decoder.hardware_decoder.as_deref(), Some("videotoolbox"));
    }
}
