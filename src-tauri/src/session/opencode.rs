//! OpenCode session adapter.
//!
//! OpenCode (anomalyco / SST, v2.x) stores its sessions in a local SQLite database at
//! `~/.local/share/opencode/opencode.db` using `session_v2` and `session_message` tables.

use crate::session::models::{SessionMessage, SessionSearchResult, SessionSummary};
use rusqlite::{Connection, OpenFlags, Row};
use serde_json::Value;
use std::path::{Path, PathBuf};

const PLATFORM_ID: &str = "opencode";

fn opencode_db_path() -> Result<PathBuf, String> {
    dirs::home_dir()
        .map(|home| home.join(".local").join("share").join("opencode").join("opencode.db"))
        .ok_or_else(|| "home directory is unavailable".to_string())
}

fn open_opencode_db_readonly(path: &Path) -> Result<Connection, String> {
    Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|err| format!("failed to open OpenCode database {}: {}", path.display(), err))
}

fn open_opencode_db_readwrite(path: &Path) -> Result<Connection, String> {
    Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|err| format!("failed to open OpenCode database {}: {}", path.display(), err))
}

fn has_table(conn: &Connection, table_name: &str) -> bool {
    conn.query_row(
        "SELECT 1 FROM sqlite_master WHERE type='table' AND name = ?1",
        [table_name],
        |_| Ok(()),
    )
    .is_ok()
}

pub fn count_opencode_sessions() -> Result<usize, String> {
    let db_path = opencode_db_path()?;
    count_opencode_sessions_in_db(&db_path)
}

fn count_opencode_sessions_in_db(db_path: &Path) -> Result<usize, String> {
    if !db_path.exists() {
        return Ok(0);
    }

    let conn = open_opencode_db_readonly(db_path)?;
    if !has_table(&conn, "session_v2") {
        return Ok(0);
    }
    let count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM session_v2 WHERE time_archived IS NULL AND parent_id IS NULL",
            [],
            |row| row.get(0),
        )
        .unwrap_or(0);
    usize::try_from(count).map_err(|err| err.to_string())
}

fn truncate_chars(value: &str, max_chars: usize) -> String {
    let mut result = String::new();
    for (index, ch) in value.chars().enumerate() {
        if index >= max_chars {
            break;
        }
        result.push(ch);
    }
    if value.chars().count() > max_chars {
        format!("{}...", result)
    } else {
        result
    }
}

fn map_session_summary_row(row: &Row) -> rusqlite::Result<SessionSummary> {
    let id: String = row.get(0)?;
    let title: Option<String> = row.get(1)?;
    let project_path: Option<String> = row.get(2)?;
    let model_raw: Option<String> = row.get(3)?;
    let created_at: Option<i64> = row.get(4)?;
    let updated_at: Option<i64> = row.get(5)?;
    let tokens_val: Option<i64> = row.get(6)?;
    let message_count: Option<i64> = row.get(7)?;
    let first_user_data: Option<String> = row.get(8).ok().flatten();

    let title = title
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty())
        .or_else(|| {
            first_user_data
                .as_deref()
                .and_then(|raw| serde_json::from_str::<Value>(raw).ok())
                .and_then(|val| extract_user_message_text(&val))
                .map(|text| truncate_chars(&text, 80))
        })
        .unwrap_or_else(|| id.clone());
    let project_path = project_path.unwrap_or_default();
    let created_at = created_at.unwrap_or(0);
    let updated_at = updated_at.unwrap_or(created_at);

    let model = model_raw.as_deref().map(opencode_display_model);
    let tokens_used = tokens_val
        .filter(|&v| v > 0)
        .and_then(|v| u64::try_from(v).ok());
    let message_count = message_count
        .filter(|&v| v > 0)
        .and_then(|v| u32::try_from(v).ok());

    Ok(SessionSummary {
        id,
        title,
        project_path,
        model,
        started_at: created_at,
        updated_at,
        message_count,
        tokens_used,
        platform_id: PLATFORM_ID.to_string(),
        source: None,
    })
}

pub fn list_opencode_sessions_all() -> Result<Vec<SessionSummary>, String> {
    let db_path = opencode_db_path()?;
    list_opencode_sessions_in_db(&db_path)
}

fn list_opencode_sessions_in_db(db_path: &Path) -> Result<Vec<SessionSummary>, String> {
    if !db_path.exists() {
        return Ok(Vec::new());
    }

    let conn = open_opencode_db_readonly(db_path)?;
    if !has_table(&conn, "session_v2") {
        return Ok(Vec::new());
    }

    let has_messages = has_table(&conn, "session_message");
    let query = if has_messages {
        "SELECT s.id, s.title, s.directory, s.model, s.time_created, s.time_updated, \
         s.tokens_input + s.tokens_output + s.tokens_reasoning, \
         COALESCE(m.cnt, 0), \
         (SELECT sm.data FROM session_message sm \
          WHERE sm.session_id = s.id AND sm.type = 'user' \
          ORDER BY sm.seq ASC, sm.time_created ASC, sm.id ASC LIMIT 1) \
         FROM session_v2 s \
         LEFT JOIN ( \
             SELECT session_id, COUNT(*) as cnt FROM session_message \
             WHERE type IN ('user', 'assistant') GROUP BY session_id \
         ) m ON m.session_id = s.id \
         WHERE s.time_archived IS NULL AND s.parent_id IS NULL \
         ORDER BY s.time_updated DESC"
    } else {
        "SELECT s.id, s.title, s.directory, s.model, s.time_created, s.time_updated, \
         s.tokens_input + s.tokens_output + s.tokens_reasoning, \
         0, NULL \
         FROM session_v2 s \
         WHERE s.time_archived IS NULL AND s.parent_id IS NULL \
         ORDER BY s.time_updated DESC"
    };

    let mut stmt = conn.prepare(query).map_err(|err| err.to_string())?;
    let rows = stmt
        .query_map([], map_session_summary_row)
        .map_err(|err| err.to_string())?;

    let mut sessions = Vec::new();
    for row in rows {
        sessions.push(row.map_err(|err| err.to_string())?);
    }
    Ok(sessions)
}

fn opencode_display_model(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.starts_with('{') {
        if let Ok(val) = serde_json::from_str::<Value>(trimmed) {
            if let Some(id) = val.get("id").and_then(|v| v.as_str()) {
                return id.to_string();
            }
            if let Some(model_id) = val.get("modelID").and_then(|v| v.as_str()) {
                return model_id.to_string();
            }
        }
    }
    raw.rsplit('/').next().unwrap_or(raw).to_string()
}

fn extract_user_message_text(data: &Value) -> Option<String> {
    if let Some(text) = data
        .get("text")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return Some(text.to_string());
    }
    let files = data.get("files").and_then(|v| v.as_array())?;
    let labels: Vec<String> = files
        .iter()
        .map(|file| {
            file.get("filename")
                .or_else(|| file.get("name"))
                .and_then(|v| v.as_str())
                .map(|name| format!("[文件: {}]", name))
                .unwrap_or_else(|| "[文件]".to_string())
        })
        .collect();
    if labels.is_empty() {
        None
    } else {
        Some(labels.join(" "))
    }
}

pub fn get_opencode_messages(
    session_id: &str,
    offset: usize,
    limit: usize,
) -> Result<Vec<SessionMessage>, String> {
    let db_path = opencode_db_path()?;
    get_opencode_messages_in_db(&db_path, session_id, offset, limit)
}

fn get_opencode_messages_in_db(
    db_path: &Path,
    session_id: &str,
    offset: usize,
    limit: usize,
) -> Result<Vec<SessionMessage>, String> {
    if !db_path.exists() {
        return Ok(Vec::new());
    }

    let conn = open_opencode_db_readonly(db_path)?;
    if !has_table(&conn, "session_message") {
        return Ok(Vec::new());
    }
    get_opencode_v2_messages(&conn, session_id, offset, limit)
}

fn get_opencode_v2_messages(
    conn: &Connection,
    session_id: &str,
    offset: usize,
    limit: usize,
) -> Result<Vec<SessionMessage>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT id, type, time_created, data FROM session_message \
             WHERE session_id = ?1 AND type IN ('user', 'assistant') \
             ORDER BY seq ASC, time_created ASC, id ASC",
        )
        .map_err(|err| err.to_string())?;

    let rows = stmt
        .query_map([session_id], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, Option<String>>(1)?.unwrap_or_default(),
                row.get::<_, Option<i64>>(2)?.unwrap_or(0),
                row.get::<_, Option<String>>(3)?.unwrap_or_default(),
            ))
        })
        .map_err(|err| err.to_string())?;

    let mut messages = Vec::new();
    let mut matched = 0usize;
    let page_limit = limit.max(1);

    for row in rows {
        let (_msg_id, msg_type, time_created, data_raw) = row.map_err(|err| err.to_string())?;
        let data: Value = match serde_json::from_str(&data_raw) {
            Ok(v) => v,
            Err(_) => continue,
        };

        if msg_type == "user" {
            let Some(text) = extract_user_message_text(&data) else {
                continue;
            };
            if matched >= offset {
                messages.push(SessionMessage::new("user", text, time_created));
                if messages.len() >= page_limit {
                    break;
                }
            }
            matched += 1;
        } else if msg_type == "assistant" {
            let mut texts = Vec::new();
            let mut reasonings = Vec::new();

            if let Some(content_array) = data.get("content").and_then(|v| v.as_array()) {
                for block in content_array {
                    let block_type = block.get("type").and_then(|v| v.as_str());
                    let block_text = block.get("text").and_then(|v| v.as_str()).unwrap_or("").trim();
                    if block_text.is_empty() {
                        continue;
                    }
                    if block_type == Some("reasoning") {
                        reasonings.push(block_text.to_string());
                    } else if block_type == Some("text") {
                        texts.push(block_text.to_string());
                    }
                }
            }

            let content = texts.join("\n\n");
            let thinking = if reasonings.is_empty() {
                None
            } else {
                Some(reasonings.join("\n\n"))
            };

            if content.is_empty() && thinking.is_none() {
                continue;
            }

            if matched >= offset {
                let mut msg = SessionMessage::new("assistant", content, time_created);
                msg.thinking = thinking;
                messages.push(msg);
                if messages.len() >= page_limit {
                    break;
                }
            }
            matched += 1;
        }
    }

    Ok(messages)
}

pub fn last_opencode_messages(
    session_id: &str,
) -> Result<(Option<SessionMessage>, Option<SessionMessage>), String> {
    let messages = get_opencode_messages(session_id, 0, usize::MAX)?;
    let last_user = messages.iter().rev().find(|m| m.role == "user").cloned();
    let last_assistant = messages.iter().rev().find(|m| m.role == "assistant").cloned();
    Ok((last_user, last_assistant))
}

pub fn delete_opencode_session(session_id: &str) -> Result<(), String> {
    let db_path = opencode_db_path()?;
    delete_opencode_session_in_db(&db_path, session_id)
}

fn delete_opencode_session_in_db(db_path: &Path, session_id: &str) -> Result<(), String> {
    if !db_path.exists() {
        return Err(format!("OpenCode database not found at {}", db_path.display()));
    }

    let conn = open_opencode_db_readwrite(db_path)?;
    let mut deleted = 0;

    if has_table(&conn, "session_message") {
        let _ = conn.execute("DELETE FROM session_message WHERE session_id = ?1", [session_id]);
    }
    if has_table(&conn, "session_v2") {
        if let Ok(affected) = conn.execute("DELETE FROM session_v2 WHERE id = ?1", [session_id]) {
            deleted += affected;
        }
    }

    if deleted == 0 {
        return Err(format!("session '{}' not found", session_id));
    }
    Ok(())
}

pub fn search_opencode_messages(
    query_lower: &str,
) -> Result<Vec<SessionSearchResult>, String> {
    let sessions = list_opencode_sessions_all()?;
    let db_path = opencode_db_path()?;
    if !db_path.exists() {
        return Ok(Vec::new());
    }

    let mut results = Vec::new();
    for session in sessions {
        let Ok(messages) = get_opencode_messages(&session.id, 0, usize::MAX) else {
            continue;
        };
        for msg in messages {
            if msg.content.to_lowercase().contains(query_lower) {
                results.push(SessionSearchResult {
                    session_id: session.id.clone(),
                    session_title: session.title.clone(),
                    project_path: session.project_path.clone(),
                    platform_id: PLATFORM_ID.to_string(),
                    message: msg,
                });
            }
        }
    }
    Ok(results)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    fn create_test_opencode_db() -> (tempfile::TempDir, PathBuf) {
        let dir = tempdir().unwrap();
        let db_path = dir.path().join("opencode.db");
        let conn = Connection::open(&db_path).unwrap();
        conn.execute_batch(
            "CREATE TABLE session_v2 (
                id TEXT PRIMARY KEY,
                parent_id TEXT,
                title TEXT,
                directory TEXT,
                model TEXT,
                tokens_input INTEGER DEFAULT 0,
                tokens_output INTEGER DEFAULT 0,
                tokens_reasoning INTEGER DEFAULT 0,
                time_created INTEGER,
                time_updated INTEGER,
                time_archived INTEGER
            );
            CREATE TABLE session_message (
                id TEXT PRIMARY KEY,
                session_id TEXT NOT NULL,
                type TEXT NOT NULL,
                seq INTEGER NOT NULL,
                time_created INTEGER,
                data TEXT NOT NULL
            );",
        )
        .unwrap();
        (dir, db_path)
    }

    #[test]
    fn list_filters_subagents_and_resolves_null_title_from_first_user_message() {
        let (_dir, db_path) = create_test_opencode_db();
        let conn = Connection::open(&db_path).unwrap();
        conn.execute(
            "INSERT INTO session_v2 (id, parent_id, title, directory, time_created, time_updated)
             VALUES ('s-main', NULL, NULL, '/repo', 1000, 2000)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO session_v2 (id, parent_id, title, directory, time_created, time_updated)
             VALUES ('s-sub', 's-main', 'Subagent', '/repo', 1500, 2500)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO session_message (id, session_id, type, seq, time_created, data)
             VALUES ('m1', 's-main', 'user', 1, 1000, '{\"text\":\"Explain the v2 schema\"}')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO session_message (id, session_id, type, seq, time_created, data)
             VALUES ('m2', 's-main', 'assistant', 2, 1100, '{\"content\":[{\"type\":\"reasoning\",\"text\":\"Checking\"},{\"type\":\"text\",\"text\":\"Here is how it works\"}]}')",
            [],
        )
        .unwrap();
        drop(conn);

        assert_eq!(count_opencode_sessions_in_db(&db_path).unwrap(), 1);
        let list = list_opencode_sessions_in_db(&db_path).unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].id, "s-main");
        assert_eq!(list[0].title, "Explain the v2 schema");
        assert_eq!(list[0].message_count, Some(2));

        let msgs = get_opencode_messages_in_db(&db_path, "s-main", 0, 10).unwrap();
        assert_eq!(msgs.len(), 2);
        assert_eq!(msgs[0].role, "user");
        assert_eq!(msgs[0].content, "Explain the v2 schema");
        assert_eq!(msgs[1].role, "assistant");
        assert_eq!(msgs[1].content, "Here is how it works");
        assert_eq!(msgs[1].thinking.as_deref(), Some("Checking"));

        delete_opencode_session_in_db(&db_path, "s-main").unwrap();
        assert_eq!(count_opencode_sessions_in_db(&db_path).unwrap(), 0);
    }

    #[test]
    fn extracts_file_only_user_message() {
        let (_dir, db_path) = create_test_opencode_db();
        let conn = Connection::open(&db_path).unwrap();
        conn.execute(
            "INSERT INTO session_v2 (id, parent_id, title) VALUES ('s-file', NULL, '')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO session_message (id, session_id, type, seq, time_created, data)
             VALUES ('m1', 's-file', 'user', 1, 1000, '{\"text\":\"\",\"files\":[{\"filename\":\"spec.pdf\"}]}')",
            [],
        )
        .unwrap();
        drop(conn);

        let msgs = get_opencode_messages_in_db(&db_path, "s-file", 0, 10).unwrap();
        assert_eq!(msgs.len(), 1);
        assert_eq!(msgs[0].content, "[文件: spec.pdf]");
    }
}

