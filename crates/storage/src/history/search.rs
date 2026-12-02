use app_core::history::{HistoryResult, SearchRecords};
use std::num::NonZeroU64;

use app_core::history::SearchHint;
use rusqlite::{Error, types::Type};

use super::HistoryStore;

pub(super) const SCHEMA: &str = "
    CREATE TABLE IF NOT EXISTS search_settings (
        id INTEGER PRIMARY KEY CHECK (id = 1),
        recording_enabled INTEGER NOT NULL CHECK (recording_enabled IN (0, 1))
    ) STRICT;

    INSERT INTO search_settings (id, recording_enabled)
    VALUES (1, 1)
    ON CONFLICT (id) DO NOTHING;

    CREATE TABLE IF NOT EXISTS search_history (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        term TEXT NOT NULL UNIQUE
    ) STRICT;

    CREATE TABLE IF NOT EXISTS search_hidden_hints (
        hint INTEGER PRIMARY KEY CHECK (hint BETWEEN 0 AND 3)
    ) STRICT;

    CREATE TABLE IF NOT EXISTS search_blocked_users (
        uid TEXT PRIMARY KEY
    ) STRICT;
";

impl SearchRecords for HistoryStore {
    fn search_history(&self, limit: u32) -> HistoryResult<Vec<String>> {
        Ok(self
            .connection
            .prepare("SELECT term FROM search_history ORDER BY id DESC LIMIT ?1")?
            .query_map([limit], |row| row.get(0))?
            .collect::<rusqlite::Result<_>>()?)
    }

    fn record_search(&self, term: &str) -> HistoryResult<()> {
        let term = term.trim();
        if term.is_empty() {
            return Ok(());
        }

        self.connection.execute(
            "INSERT INTO search_history (term)
             SELECT ?1 FROM search_settings WHERE id = 1 AND recording_enabled = 1
             ON CONFLICT (term) DO UPDATE SET id = excluded.id",
            [term],
        )?;
        Ok(())
    }

    fn remove_search(&self, term: &str) -> HistoryResult<()> {
        self.connection
            .execute("DELETE FROM search_history WHERE term = ?1", [term.trim()])?;
        Ok(())
    }

    fn clear_search_history(&self) -> HistoryResult<()> {
        self.connection.execute("DELETE FROM search_history", [])?;
        Ok(())
    }

    fn search_recording_enabled(&self) -> HistoryResult<bool> {
        Ok(self.connection.query_row(
            "SELECT recording_enabled FROM search_settings WHERE id = 1",
            [],
            |row| row.get(0),
        )?)
    }

    fn set_search_recording_enabled(&self, enabled: bool) -> HistoryResult<()> {
        self.connection.execute(
            "UPDATE search_settings SET recording_enabled = ?1 WHERE id = 1",
            [enabled],
        )?;
        Ok(())
    }

    fn search_hint_visible(&self, hint: SearchHint) -> HistoryResult<bool> {
        Ok(self.connection.query_row(
            "SELECT NOT EXISTS (SELECT 1 FROM search_hidden_hints WHERE hint = ?1)",
            [hint_id(hint)],
            |row| row.get(0),
        )?)
    }

    fn set_search_hint_visible(&self, hint: SearchHint, visible: bool) -> HistoryResult<()> {
        let statement = if visible {
            "DELETE FROM search_hidden_hints WHERE hint = ?1"
        } else {
            "INSERT INTO search_hidden_hints (hint) VALUES (?1) ON CONFLICT DO NOTHING"
        };
        self.connection.execute(statement, [hint_id(hint)])?;
        Ok(())
    }

    fn search_blocked_users(&self) -> HistoryResult<Vec<NonZeroU64>> {
        Ok(self
            .connection
            .prepare("SELECT uid FROM search_blocked_users ORDER BY length(uid), uid")?
            .query_map([], |row| {
                row.get::<_, String>(0)?.parse().map_err(|error| {
                    Error::FromSqlConversionFailure(0, Type::Text, Box::new(error))
                })
            })?
            .collect::<rusqlite::Result<_>>()?)
    }

    fn set_search_user_blocked(&self, uid: NonZeroU64, blocked: bool) -> HistoryResult<()> {
        let statement = if blocked {
            "INSERT INTO search_blocked_users (uid) VALUES (?1) ON CONFLICT DO NOTHING"
        } else {
            "DELETE FROM search_blocked_users WHERE uid = ?1"
        };
        self.connection.execute(statement, [uid.to_string()])?;
        Ok(())
    }
}

fn hint_id(hint: SearchHint) -> u32 {
    match hint {
        SearchHint::Suggestions => 0,
        SearchHint::Hot => 1,
        SearchHint::Discovery => 2,
        SearchHint::Default => 3,
    }
}
