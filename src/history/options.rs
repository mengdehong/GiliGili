use rusqlite::{Error, OptionalExtension, Result, types::Type};
use serde::{Deserialize, Serialize};

use super::{HistoryStore, SubtitleOptions};
use media_core::playlist::EndBehavior;

pub const DEFAULT_RATES: &[u16] = &[50, 75, 100, 125, 150, 175, 200, 250, 300];

pub(super) const SCHEMA: &str = "
    CREATE TABLE IF NOT EXISTS player_options (
        id INTEGER PRIMARY KEY CHECK (id = 1),
        value TEXT NOT NULL
    ) STRICT;
";

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PictureFit {
    #[default]
    Auto,
    Stretch,
    Crop,
    Width,
    Height,
    Original,
    ScaleDown,
    FourThree,
    SixteenNine,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ProgressStyle {
    #[default]
    Standard,
    Thin,
    Hidden,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum HoldRate {
    Fixed(u16),
    Double,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct VideoOptions {
    pub rate: u16,
    pub fit: PictureFit,
    pub rotation: u16,
}

impl Default for VideoOptions {
    fn default() -> Self {
        Self {
            rate: 100,
            fit: PictureFit::Auto,
            rotation: 0,
        }
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct PlayerOptions {
    pub video: VideoOptions,
    pub subtitles: SubtitleOptions,
    pub rates: Vec<u16>,
    pub hold_rate: HoldRate,
    pub end_behavior: Option<EndBehavior>,
    pub reverse_from_first: bool,
    pub autoplay: bool,
    pub enter_fullscreen: bool,
    pub exit_fullscreen: bool,
    pub show_interactions: bool,
    pub show_screenshot: bool,
    pub progress_style: ProgressStyle,
    pub long_controls: bool,
    pub pause_hidden: bool,
}

impl Default for PlayerOptions {
    fn default() -> Self {
        Self {
            video: VideoOptions::default(),
            subtitles: SubtitleOptions::default(),
            rates: DEFAULT_RATES.to_vec(),
            hold_rate: HoldRate::Fixed(200),
            end_behavior: None,
            reverse_from_first: true,
            autoplay: false,
            enter_fullscreen: false,
            exit_fullscreen: true,
            show_interactions: true,
            show_screenshot: true,
            progress_style: ProgressStyle::Standard,
            long_controls: false,
            pause_hidden: false,
        }
    }
}

impl PlayerOptions {
    pub fn normalize(&mut self) {
        self.subtitles.normalize();
        self.rates.retain(|rate| (25..=400).contains(rate));
        self.rates.push(100);
        self.rates.sort_unstable();
        self.rates.dedup();
        if !self.rates.contains(&self.video.rate) {
            self.video.rate = 100;
        }
        if let HoldRate::Fixed(rate) = self.hold_rate
            && !self.rates.contains(&rate)
        {
            self.hold_rate = HoldRate::Fixed(self.video.rate);
        }
        self.video.rotation = self.video.rotation / 90 % 4 * 90;
    }
}

impl HistoryStore {
    pub fn player_options(&self) -> Result<PlayerOptions> {
        let value: Option<String> = self
            .connection
            .query_row("SELECT value FROM player_options WHERE id = 1", [], |row| {
                row.get(0)
            })
            .optional()?;
        let mut options: PlayerOptions = value
            .map(|value| {
                serde_json::from_str(&value)
                    .map_err(|error| Error::FromSqlConversionFailure(0, Type::Text, error.into()))
            })
            .transpose()?
            .unwrap_or_default();
        options.normalize();
        Ok(options)
    }

    pub fn set_player_options(&self, options: &PlayerOptions) -> Result<()> {
        let value = serde_json::to_string(options)
            .map_err(|error| Error::ToSqlConversionFailure(error.into()))?;
        self.connection.execute(
            "INSERT INTO player_options (id, value) VALUES (1, ?1)
             ON CONFLICT (id) DO UPDATE SET value = excluded.value",
            [value],
        )?;
        Ok(())
    }
}
