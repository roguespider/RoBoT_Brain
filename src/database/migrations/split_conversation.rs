// src/database/migrations/split_conversation.rs
// Migration 24 — Split conversation table into conversations + messages tables
// per Architecture Appendix B Conversation Schema.
//
// Old schema: single `conversation` table with user_message/assistant_message columns.
// New schema: `conversations` table (session metadata) + `messages` table (per-message records).

use anyhow::Result;
use rusqlite::Connection;

/// Create the conversations and messages tables, and migrate data from the old
/// conversation table if it exists.
pub fn run(conn: &Connection) -> Result<()> {
    // Create the conversations table (session metadata).
    conn.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS conversations (
            id        TEXT PRIMARY KEY NOT NULL,
            session_id TEXT NOT NULL,
            started   INTEGER NOT NULL,
            ended     INTEGER,
            summary   TEXT NOT NULL DEFAULT '',
            created_at INTEGER NOT NULL,
            updated_at INTEGER NOT NULL
        );

        CREATE INDEX IF NOT EXISTS idx_conversations_session ON conversations(session_id);
        CREATE INDEX IF NOT EXISTS idx_conversations_started ON conversations(started);
        ",
    )?;

    // Create the messages table (per-message records).
    conn.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS messages (
            id         TEXT PRIMARY KEY NOT NULL,
            conversation_id TEXT NOT NULL,
            role       TEXT NOT NULL CHECK(role IN ('user', 'assistant', 'system')),
            content    TEXT NOT NULL DEFAULT '',
            timestamp  INTEGER NOT NULL,
            token_count INTEGER NOT NULL DEFAULT 0,
            model_used TEXT NOT NULL DEFAULT '',
            created_at INTEGER NOT NULL,
            updated_at INTEGER NOT NULL
        );

        CREATE INDEX IF NOT EXISTS idx_messages_conversation ON messages(conversation_id);
        CREATE INDEX IF NOT EXISTS idx_messages_timestamp ON messages(timestamp);
        ",
    )?;

    // Migrate data from old conversation table if it exists.
    migrate_data(conn)?;

    Ok(())
}

/// Migrate rows from the legacy `conversation` table into the new schema.
fn migrate_data(conn: &Connection) -> Result<()> {
    // Check if old table exists.
    let old_exists: i64 = conn.query_row(
        "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name='conversation'",
        [],
        |row| row.get(0),
    )?;

    if old_exists == 0 {
        return Ok(());
    }

    // Extract old rows.
    let mut stmt = conn.prepare(
        "SELECT id, session_id, user_message, assistant_message, timestamp FROM conversation",
    )?;

    let rows = stmt.query_map([], |row| {
        let id: String = row.get(0)?;
        let session_id: String = row.get(1)?;
        let user_message: String = row.get(2)?;
        // Column 3 may be NULL in the old table.
        let assistant_message: Option<String> = row.get(3).ok();
        let timestamp: String = row.get(4)?;
        Ok((id, session_id, user_message, assistant_message, timestamp))
    })?;

    for row in rows.flatten() {
        let (id, session_id, user_message, assistant_message, timestamp) = row;

        // Insert the conversation record.
        conn.execute(
            "INSERT OR IGNORE INTO conversations (id, session_id, started, ended, summary, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?3, ?4, ?3, ?3)",
            rusqlite::params![&id, &session_id, &timestamp, &user_message],
        )?;

        // Insert the user message.
        if !user_message.is_empty() {
            let user_msg_id = uuid::Uuid::new_v4().to_string();
            conn.execute(
                "INSERT INTO messages (id, conversation_id, role, content, timestamp, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?5, ?5)",
                rusqlite::params![&user_msg_id, &id, "user", &user_message, &timestamp],
            )?;
        }

        // Insert the assistant message.
        if let Some(assistant_message) = assistant_message
            && !assistant_message.is_empty()
        {
            let assistant_msg_id = uuid::Uuid::new_v4().to_string();
            conn.execute(
                "INSERT INTO messages (id, conversation_id, role, content, timestamp, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?5, ?5)",
                rusqlite::params![&assistant_msg_id, &id, "assistant", &assistant_message, &timestamp],
            )?;
        }
    }

    Ok(())
}
