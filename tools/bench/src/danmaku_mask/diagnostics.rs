use super::{Evidence, MaskVerification, Rendering};
use crate::platform::macos::native::host_clock_ns;
use anyhow::Result;
use std::{
    io::{self, BufRead, BufReader},
    ops::Range,
    process::ChildStderr,
    thread::{self, JoinHandle},
};

struct Frame {
    rendered: u32,
    enabled: bool,
    hit: bool,
}

impl Frame {
    fn parse(line: &[u8]) -> Option<Self> {
        let record = std::str::from_utf8(line).ok()?.strip_prefix("GILIGILI_DANMAKU ")?;
        let field = |key| record.split_ascii_whitespace().find_map(|part| part.strip_prefix(key));
        let active: bool = field("mask_active=")?.parse().ok()?;
        let pixels: u64 = field("mask_pixels=")?.parse().ok()?;
        Some(Self {
            rendered: field("rendered=")?.parse().ok()?,
            enabled: field("mask_enabled=")?.parse().ok()?,
            hit: active && pixels > 0,
        })
    }
}

type Frames = Vec<(u64, Frame)>;

pub struct Reader(JoinHandle<io::Result<Frames>>);

impl Reader {
    pub fn start(pipe: ChildStderr) -> Self {
        Self(thread::spawn(move || read(BufReader::new(pipe), host_clock_ns)))
    }

    pub fn finish(self, evidence: &mut Evidence, steady: Range<u64>) -> Result<()> {
        let frames = self.0.join().map_err(|_| anyhow::anyhow!("danmaku reader failed"))??;
        summarize(frames, evidence, steady);
        Ok(())
    }
}

fn read(input: impl BufRead, mut now: impl FnMut() -> u64) -> io::Result<Frames> {
    let mut frames = Vec::new();
    for line in input.split(b'\n') {
        if let Some(frame) = Frame::parse(&line?) {
            frames.push((now(), frame));
        }
    }
    Ok(frames)
}

fn summarize(frames: Frames, evidence: &mut Evidence, steady: Range<u64>) {
    let mut count = 0;
    let mut total = 0u64;
    let mut peak = 0;
    let mut hits = 0;
    let mut enabled = false;
    let mut verified = false;
    for (time, frame) in frames {
        if !steady.contains(&time) {
            continue;
        }
        count += 1;
        total += u64::from(frame.rendered);
        peak = peak.max(frame.rendered);
        hits += u64::from(frame.hit);
        enabled |= frame.enabled;
        verified |= frame.rendered > 0 && frame.hit;
    }
    if count == 0 {
        return;
    }
    evidence.rendering = Some(Rendering {
        frames: count,
        rendered_mean: total as f64 / count as f64,
        rendered_peak: peak,
        mask_hit_frames: hits,
        mask_hit_ratio: hits as f64 / count as f64,
    });
    let middle = &mut evidence.middle;
    middle.evidence_source = Some("GILIGILI_DANMAKU".into());
    middle.smart_mask_enabled = Some(enabled);
    if peak > 0 {
        middle.danmaku_enabled = Some(true);
    }
    middle.smart_mask_verified = if verified {
        MaskVerification::Verified
    } else if !enabled {
        MaskVerification::Inactive
    } else {
        MaskVerification::Unverified
    };
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::Context;

    #[test]
    fn requires_same_frame_render_and_active_pixels_within_steady_time() -> Result<()> {
        let data = b"\xff\nGILIGILI_DANMAKU rendered=bad\n\
            GILIGILI_DANMAKU rendered=99 mask_enabled=true mask_active=true mask_pixels=9\n\
            GILIGILI_DANMAKU rendered=4 mask_enabled=true mask_active=true mask_pixels=0\n\
            GILIGILI_DANMAKU rendered=0 mask_enabled=true mask_active=true mask_pixels=6\n\
            GILIGILI_DANMAKU rendered=8 mask_enabled=true mask_active=false mask_pixels=9\n\
            GILIGILI_DANMAKU mask_pixels=123 mask_active=true mask_enabled=true rendered=12\n";
        let parse = || {
            let mut time = 0;
            read(BufReader::with_capacity(4, &data[..]), || {
                time += 1;
                time
            })
        };
        let mut evidence = Evidence::default();
        summarize(parse()?, &mut evidence, 2..5);
        assert_eq!(evidence.mask_status(), MaskVerification::Unverified);
        summarize(parse()?, &mut evidence, 2..6);
        assert_eq!(evidence.mask_status(), MaskVerification::Verified);
        let data = evidence.rendering.context("missing diagnostics")?;
        assert_eq!((data.frames, data.rendered_mean, data.rendered_peak), (4, 6.0, 12));
        assert_eq!((data.mask_hit_frames, data.mask_hit_ratio), (2, 0.5));
        Ok(())
    }

    #[test]
    fn missing_protocol_keeps_old_clients_unverified() {
        let mut evidence = Evidence::default();
        summarize(vec![], &mut evidence, 0..10);
        assert_eq!(evidence.mask_status(), MaskVerification::Unverified);
        assert!(evidence.rendering.is_none());
    }
}
