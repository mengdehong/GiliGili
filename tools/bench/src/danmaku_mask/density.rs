use super::{Density, Window};
use anyhow::{Context, Result, ensure};

const GOLDEN_SECS: usize = 20;

#[cfg(target_os = "macos")]
pub(super) fn read(path: &std::path::Path, bvid: &str, preset_cid: Option<u64>) -> Result<Density> {
    use std::fs;
    #[derive(serde::Deserialize)]
    struct Media {
        duration_ms: u64,
    }
    let path = path.canonicalize().context("locate danmaku cache")?;
    let cid: u64 = path
        .file_name()
        .and_then(|p| p.to_str())
        .context("cache lacks CID directory")?
        .parse()
        .context("expected a numeric CID cache directory")?;
    ensure!(
        cid > 0
            && preset_cid.is_none_or(|expected| expected == cid)
            && path.parent().and_then(|p| p.file_name()).and_then(|p| p.to_str()) == Some(bvid),
        "danmaku cache does not match the requested BV/CID"
    );
    let media: Media = serde_json::from_slice(&fs::read(path.join("media.json"))?)?;
    let data = path.join("danmaku.pb");
    ensure!(fs::metadata(&data)?.len() <= 64 * 1024 * 1024, "danmaku.pb is too large");
    parse(&fs::read(data)?, cid, media.duration_ms)
}

fn parse(mut bytes: &[u8], cid: u64, duration_ms: u64) -> Result<Density> {
    ensure!((1000..=86_400_000).contains(&duration_ms), "invalid cached media duration");
    let mut per_second = vec![0; duration_ms.div_ceil(1000) as usize];
    let mut total = 0;
    while !bytes.is_empty() {
        let (number, field) = Field::read(&mut bytes)?;
        if let (1, Field::Bytes(mut elem)) = (number, field) {
            let mut progress = 0;
            while !elem.is_empty() {
                if let (2, Field::Varint(value)) = Field::read(&mut elem)? {
                    progress = value as i32;
                }
            }
            if let Ok(second) = usize::try_from(progress).map(|ms| ms / 1000)
                && second < 86_400
            {
                if per_second.len() <= second {
                    per_second.resize(second + 1, 0);
                }
                per_second[second] += 1;
            }
            total += 1;
        }
    }
    ensure!(total > 0, "danmaku.pb contains no danmaku entries");
    let (second, &count) = per_second
        .iter()
        .enumerate()
        .max_by_key(|&(second, count)| (*count, std::cmp::Reverse(second)))
        .context("empty density histogram")?;
    let playable = &per_second[..(duration_ms / 1000) as usize];
    let peak_window = densest(playable, GOLDEN_SECS, 0);
    Ok(Density {
        cid,
        duration_ms,
        total,
        per_second,
        peak_second: second as u64,
        peak_second_count: count,
        peak_window,
    })
}

fn densest(counts: &[u64], span: usize, offset: u64) -> Window {
    let span = span.clamp(1, counts.len());
    let mut count = counts[..span].iter().sum();
    let mut best = Window {
        start_secs: offset,
        end_secs: offset + span as u64,
        count,
    };
    for end in span..counts.len() {
        count = count + counts[end] - counts[end - span];
        if count > best.count {
            best.end_secs = offset + end as u64 + 1;
            best.start_secs = best.end_secs - span as u64;
            best.count = count;
        }
    }
    best
}

impl Density {
    pub(super) fn sample_start(&self, span: u64, clip_end: Option<u64>) -> u64 {
        let usable_end = (self.duration_ms / 1000).min(clip_end.unwrap_or(u64::MAX));
        let golden = self.peak_window;
        let intersection = golden.end_secs.min(usable_end);
        let (start, end) = if span <= intersection.saturating_sub(golden.start_secs) {
            (golden.start_secs, intersection)
        } else {
            (0, usable_end)
        };
        densest(&self.per_second[start as usize..end as usize], span as usize, start).start_secs
    }
}

enum Field<'a> {
    Varint(u64),
    Bytes(&'a [u8]),
    Fixed,
}

impl<'a> Field<'a> {
    fn read(input: &mut &'a [u8]) -> Result<(u64, Self)> {
        let tag = varint(input)?;
        let number = tag >> 3;
        ensure!((1..(1 << 29)).contains(&number), "invalid protobuf field number");
        let field = match tag & 7 {
            0 => Self::Varint(varint(input)?),
            1 => {
                take(input, 8)?;
                Self::Fixed
            }
            2 => {
                let size = usize::try_from(varint(input)?)?;
                Self::Bytes(take(input, size)?)
            }
            5 => {
                take(input, 4)?;
                Self::Fixed
            }
            _ => anyhow::bail!("unsupported danmaku protobuf wire type"),
        };
        Ok((number, field))
    }
}

fn take<'a>(input: &mut &'a [u8], size: usize) -> Result<&'a [u8]> {
    let (value, tail) = input.split_at_checked(size).context("truncated danmaku protobuf")?;
    *input = tail;
    Ok(value)
}

fn varint(input: &mut &[u8]) -> Result<u64> {
    let mut value = 0;
    for shift in (0..64).step_by(7) {
        let byte = take(input, 1)?[0];
        ensure!(shift < 63 || byte <= 1, "protobuf varint overflow");
        value |= u64::from(byte & 0x7f) << shift;
        if byte < 128 {
            return Ok(value);
        }
    }
    anyhow::bail!("protobuf varint overflow")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_raw_entries_and_selects_playable_window() -> Result<()> {
        let data = [
            10, 0, 10, 3, 16, 232, 7, 10, 3, 16, 255, 7, 10, 3, 16, 224, 212, 1, 16, 0,
        ];
        let mut data = data.to_vec();
        data[13] = 4;
        let stats = parse(&data, 7, 24_333)?;
        assert_eq!(stats.total, 4);
        assert_eq!((stats.peak_second, stats.peak_second_count), (1, 2));
        assert_eq!(stats.per_second[27], 1);
        assert_eq!(stats.peak_window, Window { start_secs: 0, end_secs: 20, count: 3 });
        assert_eq!(stats.sample_start(1, None), 1);
        assert_eq!(stats.sample_start(1, Some(1)), 0);
        for bad in [&[10, 3, 16][..], &[26, 129], &[0], &[8, 0]] {
            assert!(parse(bad, 7, 1000).is_err());
        }
        Ok(())
    }
}
