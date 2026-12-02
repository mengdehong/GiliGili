use app_core::history::{HistoryResult, PlayerPreferences};
use media_core::playback::PlayerOptions;
use rusqlite::{Error, OptionalExtension, types::Type};

use super::HistoryStore;

pub(super) const SCHEMA: &str = "
    CREATE TABLE IF NOT EXISTS player_options (
        id INTEGER PRIMARY KEY CHECK (id = 1),
        value TEXT NOT NULL
    ) STRICT;
";

impl PlayerPreferences for HistoryStore {
    fn player_options(&self) -> HistoryResult<PlayerOptions> {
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

    fn set_player_options(&self, options: &PlayerOptions) -> HistoryResult<()> {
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
