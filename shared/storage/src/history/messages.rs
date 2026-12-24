use std::{collections::HashSet, num::NonZeroU64};

use app_core::{
    history::{HistoryResult, MessageHistory},
    messages::ConversationId,
};
use rusqlite::params;

use super::{HistoryStore, comments::read_id};

pub(super) const SCHEMA: &str = "
    CREATE TABLE IF NOT EXISTS deleted_messages (
        account TEXT NOT NULL,
        conversation TEXT NOT NULL,
        is_direct INTEGER NOT NULL,
        key TEXT NOT NULL,
        PRIMARY KEY (account, conversation, is_direct, key)
    );
";

impl MessageHistory for HistoryStore {
    fn deleted_messages(
        &self,
        account: NonZeroU64,
        conversation: ConversationId,
    ) -> HistoryResult<HashSet<NonZeroU64>> {
        Ok(self
            .connection
            .prepare(
                "SELECT key FROM deleted_messages
             WHERE account = ?1 AND conversation = ?2 AND is_direct = ?3",
            )?
            .query_map(
                params![
                    account.to_string(),
                    conversation.uid().to_string(),
                    conversation.is_direct()
                ],
                |row| read_id(row, 0),
            )?
            .collect::<rusqlite::Result<_>>()?)
    }

    fn delete_message(
        &self,
        account: NonZeroU64,
        conversation: ConversationId,
        key: NonZeroU64,
    ) -> HistoryResult<()> {
        self.connection.execute(
            "INSERT INTO deleted_messages (account, conversation, is_direct, key)
             VALUES (?1, ?2, ?3, ?4) ON CONFLICT DO NOTHING",
            params![
                account.to_string(),
                conversation.uid().to_string(),
                conversation.is_direct(),
                key.to_string(),
            ],
        )?;
        Ok(())
    }
}
