use std::num::NonZeroU64;

use serde::Deserialize;
use serde_json::Value;
use url::Url;

use crate::bilibili::network::ResponseRead;
use super::{Api, RequestError, SITE, cache::Kind, https_url, links::Bvid};

#[derive(Debug, PartialEq)]
pub struct Chapter {
    pub start: f64,
    pub end: f64,
    pub title: String,
}

pub struct Storyboard {
    sheets: Vec<Option<Url>>,
    times: Vec<u16>,
    grid: SpriteGrid,
}

#[derive(Clone, Copy)]
pub struct SpriteGrid {
    pub columns: u32,
    pub rows: u32,
    pub width: u32,
    pub height: u32,
}

pub struct SpriteFrame<'a> {
    pub sheet: &'a Url,
    pub column: u32,
    pub row: u32,
}

impl Storyboard {
    pub fn grid(&self) -> SpriteGrid {
        self.grid
    }

    pub fn frame_at(&self, seconds: f64) -> Option<SpriteFrame<'_>> {
        let frame = self
            .times
            .partition_point(|time| f64::from(*time) <= seconds)
            .saturating_sub(1) as u32;
        let sheet_size = self.grid.columns * self.grid.rows;
        let tile = frame % sheet_size;
        Some(SpriteFrame {
            sheet: self.sheets.get((frame / sheet_size) as usize)?.as_ref()?,
            column: tile % self.grid.columns,
            row: tile / self.grid.columns,
        })
    }
}

impl Api {
    pub fn video_heat(&self, bvid: &Bvid, cid: NonZeroU64, aid: NonZeroU64) -> Option<Vec<f32>> {
        let data: Value = self
            .transport
            .get("https://bvc.bilivideo.com/pbp/data")
            .query_pairs([
                ("aid", aid.to_string()),
                ("bvid", bvid.to_string()),
                ("cid", cid.to_string()),
                ("r", "loader".into()),
            ])
            .header("Origin", "https://www.bilibili.com")
            .header("Referer", format!("{SITE}video/{bvid}/"))
            .call()
            .ok()?
            .read_json_limited(256 * 1024)
            .ok()?;
        normalized_heat(&data)
    }

    pub fn video_chapters(
        &self,
        bvid: &Bvid,
        cid: NonZeroU64,
    ) -> Result<Vec<Chapter>, RequestError> {
        let data: Value = self.get(
            "/x/player/v2",
            &format!("{SITE}video/{bvid}/"),
            &[("bvid", bvid.as_str()), ("cid", &cid.to_string())],
        )?;
        Ok(chapters(&data))
    }

    pub fn video_storyboard(&self, bvid: &Bvid, cid: NonZeroU64) -> Option<Storyboard> {
        let shot: VideoShot = self
            .get(
                "/x/player/videoshot",
                &format!("{SITE}video/{bvid}/"),
                &[("bvid", bvid.as_str()), ("cid", &cid.to_string())],
            )
            .ok()?;
        let source = timeline_asset_url(&shot.pvdata)?;
        let index = self.fetch_asset(source, 128 * 1024, Kind::Network).ok()?;
        shot.into_storyboard(&index)
    }

    pub fn sprite_image(&self, sheet: &Url) -> Result<Vec<u8>, RequestError> {
        self.fetch_asset(sheet.clone(), 8 * 1024 * 1024, Kind::Image)
    }
}

fn normalized_heat(data: &Value) -> Option<Vec<f32>> {
    let data = data.pointer("/modules/0/params/data").unwrap_or(data);
    data["step_sec"].as_f64().filter(|step| *step > 0.)?;
    let values = data["events"]["default"].as_array()?;
    if !(2..=4096).contains(&values.len()) {
        return None;
    }
    let values: Vec<_> = values
        .iter()
        .map(|value| value.as_f64().unwrap_or_default().max(0.))
        .collect();
    let peak = values.iter().copied().fold(0., f64::max);
    (peak > 0.).then(|| {
        values
            .into_iter()
            .map(|value| (value / peak) as f32)
            .collect()
    })
}

fn chapters(data: &Value) -> Vec<Chapter> {
    let mut chapters: Vec<_> = data["view_points"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|point| {
            let start = point["from"].as_f64()?;
            let end = point["to"].as_f64()?;
            let title = point["content"].as_str()?.trim();
            (point["type"].as_u64() == Some(2) && start >= 0. && end > start && !title.is_empty())
                .then(|| Chapter {
                    start,
                    end,
                    title: title.to_owned(),
                })
        })
        .take(128)
        .collect();
    chapters.sort_by(|left, right| left.start.total_cmp(&right.start));
    chapters
}

#[derive(Deserialize)]
struct VideoShot {
    img_x_len: u32,
    img_y_len: u32,
    img_x_size: u32,
    img_y_size: u32,
    image: Vec<String>,
    pvdata: String,
}

impl VideoShot {
    fn into_storyboard(self, index: &[u8]) -> Option<Storyboard> {
        let grid = SpriteGrid {
            columns: self.img_x_len,
            rows: self.img_y_len,
            width: self.img_x_size,
            height: self.img_y_size,
        };
        let width = grid.columns.checked_mul(grid.width)?;
        let height = grid.rows.checked_mul(grid.height)?;
        if !(1..=20).contains(&grid.columns)
            || !(1..=20).contains(&grid.rows)
            || !(1..=8192).contains(&width)
            || !(1..=8192).contains(&height)
            || u64::from(width) * u64::from(height) > 32_000_000
            || !(1..=128).contains(&self.image.len())
        {
            return None;
        }

        let (entries, []) = index.as_chunks::<2>() else {
            return None;
        };
        let times: Vec<_> = entries
            .iter()
            .skip(1)
            .take(self.image.len() * (grid.columns * grid.rows) as usize)
            .map(|time| u16::from_be_bytes(*time))
            .collect();
        if times.is_empty() || !times.is_sorted() {
            return None;
        }
        let sheets = self
            .image
            .iter()
            .map(|url| timeline_asset_url(url))
            .collect();
        Some(Storyboard {
            sheets,
            times,
            grid,
        })
    }
}

fn timeline_asset_url(url: &str) -> Option<Url> {
    let url = if url.starts_with("//") {
        https_url(&format!("https:{url}"))?
    } else if let Some(path) = url.strip_prefix("http://") {
        https_url(&format!("https://{path}"))?
    } else {
        https_url(url)?
    };
    let host = url.host_str()?;
    (url.port().is_none() && (host == "hdslb.com" || host.ends_with(".hdslb.com"))).then_some(url)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{VideoShot, chapters, normalized_heat};

    #[test]
    fn reads_heat_in_both_player_response_shapes() {
        let data = json!({
            "step_sec": 3,
            "events": { "default": [0, 36, 18, 9] }
        });
        let expected = Some(vec![0., 1., 0.5, 0.25]);
        assert_eq!(normalized_heat(&data), expected);
        assert_eq!(
            normalized_heat(&json!({ "modules": [{ "params": { "data": data } }] })),
            expected
        );
        assert_eq!(
            normalized_heat(&json!({ "step_sec": 0, "events": { "default": [] } })),
            None
        );
    }

    #[test]
    fn keeps_valid_chapters_when_other_entries_are_invalid() {
        let data = json!({
            "view_points": [
                { "type": 2, "from": 30, "to": 49, "content": "稿件要求" },
                { "type": 2, "from": 49, "to": 30, "content": "倒序" },
                { "type": 1, "from": 15, "to": 18, "content": "空降" },
                { "type": 2, "from": 0, "to": 30, "content": " 分段章节介绍 " }
            ]
        });
        let chapters = chapters(&data);
        assert_eq!(chapters.len(), 2);
        assert_eq!(chapters[0].title, "分段章节介绍");
        assert_eq!(chapters[1].start, 30.);
        assert_eq!(chapters[1].end, 49.);
    }

    #[test]
    fn accepts_storyboard_metadata_without_inline_timestamps() {
        let data = json!({
            "img_x_len": 10,
            "img_y_len": 10,
            "img_x_size": 480,
            "img_y_size": 270,
            "image": ["//bimp.hdslb.com/videoshotpvhdboss/427178148_7d212b-0001.jpg"],
            "pvdata": "//boss.hdslb.com/videoshotpvhdboss/427178148_7d212b.bin"
        });
        let shot: VideoShot = serde_json::from_value(data).unwrap();
        let storyboard = shot.into_storyboard(&[0, 0, 0, 0, 0, 5]).unwrap();
        assert_eq!(storyboard.frame_at(5.).unwrap().column, 1);
    }

    #[test]
    fn keeps_sprite_timing_across_rows_and_sheets() {
        let shot: VideoShot = serde_json::from_value(json!({
            "img_x_len": 2,
            "img_y_len": 3,
            "img_x_size": 160,
            "img_y_size": 90,
            "image": ["//bimp.hdslb.com/first.jpg", "http://i0.hdslb.com/second.jpg"],
            "pvdata": "//bimp.hdslb.com/index.bin"
        }))
        .unwrap();
        let index: Vec<_> = [0_u16, 0, 5, 9, 15, 20, 26, 30, 35]
            .into_iter()
            .flat_map(u16::to_be_bytes)
            .collect();
        let storyboard = shot.into_storyboard(&index).unwrap();
        let before = storyboard.frame_at(29.9).unwrap();
        assert_eq!(before.sheet.as_str(), "https://bimp.hdslb.com/first.jpg");
        assert_eq!((before.column, before.row), (1, 2));
        let at = storyboard.frame_at(30.).unwrap();
        assert_eq!(at.sheet.as_str(), "https://i0.hdslb.com/second.jpg");
        assert_eq!((at.column, at.row), (0, 0));
        let end = storyboard.frame_at(67.).unwrap();
        assert_eq!((end.column, end.row), (1, 0));
    }
}
