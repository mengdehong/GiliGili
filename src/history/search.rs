use std::num::NonZeroU64;

use rusqlite::{Error, Result, types::Type};
use serde::{Deserialize, Serialize};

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

#[derive(Clone, Copy, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
#[repr(usize)]
pub enum SearchHint {
    Suggestions = 0,
    Hot = 1,
    Discovery = 2,
    Default = 3,
}

impl SearchHint {
    pub const ALL: [Self; 4] = [Self::Suggestions, Self::Hot, Self::Discovery, Self::Default];
}

impl HistoryStore {
    pub fn search_history(&self, limit: u32) -> Result<Vec<String>> {
        self.connection
            .prepare("SELECT term FROM search_history ORDER BY id DESC LIMIT ?1")?
            .query_map([limit], |row| row.get(0))?
            .collect()
    }

    pub fn record_search(&self, term: &str) -> Result<()> {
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

    pub fn remove_search(&self, term: &str) -> Result<()> {
        self.connection
            .execute("DELETE FROM search_history WHERE term = ?1", [term.trim()])?;
        Ok(())
    }

    pub fn clear_search_history(&self) -> Result<()> {
        self.connection.execute("DELETE FROM search_history", [])?;
        Ok(())
    }

    pub fn search_recording_enabled(&self) -> Result<bool> {
        self.connection.query_row(
            "SELECT recording_enabled FROM search_settings WHERE id = 1",
            [],
            |row| row.get(0),
        )
    }

    pub fn set_search_recording_enabled(&self, enabled: bool) -> Result<()> {
        self.connection.execute(
            "UPDATE search_settings SET recording_enabled = ?1 WHERE id = 1",
            [enabled],
        )?;
        Ok(())
    }

    pub fn search_hint_visible(&self, hint: SearchHint) -> Result<bool> {
        self.connection.query_row(
            "SELECT NOT EXISTS (SELECT 1 FROM search_hidden_hints WHERE hint = ?1)",
            [hint as u32],
            |row| row.get(0),
        )
    }

    pub fn set_search_hint_visible(&self, hint: SearchHint, visible: bool) -> Result<()> {
        let statement = if visible {
            "DELETE FROM search_hidden_hints WHERE hint = ?1"
        } else {
            "INSERT INTO search_hidden_hints (hint) VALUES (?1) ON CONFLICT DO NOTHING"
        };
        self.connection.execute(statement, [hint as u32])?;
        Ok(())
    }

    pub fn search_blocked_users(&self) -> Result<Vec<NonZeroU64>> {
        self.connection
            .prepare("SELECT uid FROM search_blocked_users ORDER BY length(uid), uid")?
            .query_map([], |row| {
                row.get::<_, String>(0)?.parse().map_err(|error| {
                    Error::FromSqlConversionFailure(0, Type::Text, Box::new(error))
                })
            })?
            .collect()
    }

    pub fn set_search_user_blocked(&self, uid: NonZeroU64, blocked: bool) -> Result<()> {
        let statement = if blocked {
            "INSERT INTO search_blocked_users (uid) VALUES (?1) ON CONFLICT DO NOTHING"
        } else {
            "DELETE FROM search_blocked_users WHERE uid = ?1"
        };
        self.connection.execute(statement, [uid.to_string()])?;
        Ok(())
    }
}
