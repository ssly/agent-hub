use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

use rusqlite::{Connection, OpenFlags, Row};
use serde_json::Value;

use crate::paths::join_relative;
use crate::session::models::{
    push_pending_thinking, take_pending_thinking, SessionMessage, SessionSummary,
};

const PLATFORM_ID: &str = "codex";

const INTERACTIVE_THREAD_FILTER: &str =
    "archived = 0 AND attached_thread_parent_id IS NULL AND source IN ('cli', 'vscode', 'codex_cli', '{\"custom\":\"atlas\"}', '{\"custom\":\"chatgpt\"}')";

pub fn count_codex_sessions() -> Result<usize, String> {
    let db_path = codex_db_path()?;
    if !db_path.exists() {
        return Ok(0);
    }

    let conn = open_codex_db_readonly(&db_path)?;
    let sql = format!("SELECT COUNT(*) FROM threads WHERE {}", INTERACTIVE_THREAD_FILTER);
    let count: i64 = conn
        .query_row(&sql, [], |row| row.get(0))
        .map_err(|err| err.to_string())?;
    usize::try_from(count).map_err(|err| err.to_string())
}

pub fn list_codex_sessions_all() -> Result<Vec<SessionSummary>, String> {
    let db_path = codex_db_path()?;
    list_codex_sessions_in_db(&db_path)
}

fn list_codex_sessions_in_db(db_path: &Path) -> Result<Vec<SessionSummary>, String> {
    if !db_path.exists() {
        return Ok(Vec::new());
    }

    let conn = open_codex_db_readonly(db_path)?;
    let sql = format!(
        "SELECT id, name, title, preview, cwd, model, tokens_used, created_at, updated_at, \
         created_at_ms, updated_at_ms, first_user_message, source \
         FROM threads WHERE {} \
         ORDER BY COALESCE(NULLIF(updated_at_ms, 0), updated_at * 1000) DESC, id",
        INTERACTIVE_THREAD_FILTER
    );
    let mut stmt = conn.prepare(&sql).map_err(|err| err.to_string())?;

    let rows = stmt
        .query_map([], parse_codex_summary_row)
        .map_err(|err| err.to_string())?;

    let mut sessions = Vec::new();
    for row in rows {
        sessions.push(row.map_err(|err| err.to_string())?);
    }
    Ok(sessions)
}

pub fn get_codex_messages(
    session_id: &str,
    offset: usize,
    limit: usize,
) -> Result<Vec<SessionMessage>, String> {
    let history_db = codex_history_db_path()?;
    get_codex_messages_in_db(&history_db, session_id, offset, limit)
}

fn get_codex_messages_in_db(
    history_db: &Path,
    session_id: &str,
    offset: usize,
    limit: usize,
) -> Result<Vec<SessionMessage>, String> {
    if !history_db.exists() {
        return Ok(Vec::new());
    }

    let conn = open_codex_db_readonly(history_db)?;
    let mut stmt = conn
        .prepare(
            "SELECT item_type, created_at_ms, item_json \
             FROM thread_items \
             WHERE thread_id = ?1 AND item_type IN ('userMessage', 'agentMessage', 'reasoning') \
             ORDER BY rollout_ordinal ASC",
        )
        .map_err(|err| err.to_string())?;

    let rows = stmt
        .query_map([session_id], |row| {
            let item_type: String = row.get(0)?;
            let created_at_ms: i64 = row.get(1)?;
            let item_json: String = row.get(2)?;
            Ok((item_type, created_at_ms, item_json))
        })
        .map_err(|err| err.to_string())?;

    let mut messages = Vec::new();
    let mut matched = 0usize;
    let page_limit = limit.max(1);
    let mut pending_thinking = String::new();

    for row in rows {
        let Ok((item_type, created_at_ms, item_json)) = row else {
            continue;
        };
        let Ok(item) = serde_json::from_str::<Value>(&item_json) else {
            continue;
        };
        let Some(message) =
            parse_codex_thread_item(&item_type, created_at_ms, &item, &mut pending_thinking)
        else {
            continue;
        };
        if matched >= offset {
            messages.push(message);
            if messages.len() >= page_limit {
                break;
            }
        }
        matched += 1;
    }

    Ok(messages)
}

pub fn delete_codex_session(session_id: &str) -> Result<(), String> {
    let db_path = codex_db_path()?;
    delete_codex_session_in_db(&db_path, session_id)
}

/// Streaming scan that keeps only the latest user/assistant message, for the
/// resume preview. Never collects the full transcript into memory.
pub fn last_codex_messages(
    session_id: &str,
) -> Result<(Option<SessionMessage>, Option<SessionMessage>), String> {
    let history_db = codex_history_db_path()?;
    last_codex_messages_in_db(&history_db, session_id)
}

fn last_codex_messages_in_db(
    history_db: &Path,
    session_id: &str,
) -> Result<(Option<SessionMessage>, Option<SessionMessage>), String> {
    if !history_db.exists() {
        return Ok((None, None));
    }

    let conn = open_codex_db_readonly(history_db)?;
    let mut stmt = conn
        .prepare(
            "SELECT item_type, created_at_ms, item_json \
             FROM thread_items \
             WHERE thread_id = ?1 AND item_type IN ('userMessage', 'agentMessage', 'reasoning') \
             ORDER BY rollout_ordinal ASC",
        )
        .map_err(|err| err.to_string())?;

    let rows = stmt
        .query_map([session_id], |row| {
            let item_type: String = row.get(0)?;
            let created_at_ms: i64 = row.get(1)?;
            let item_json: String = row.get(2)?;
            Ok((item_type, created_at_ms, item_json))
        })
        .map_err(|err| err.to_string())?;

    let mut last_user = None;
    let mut last_assistant = None;
    let mut pending_thinking = String::new();

    for row in rows {
        let Ok((item_type, created_at_ms, item_json)) = row else {
            continue;
        };
        let Ok(item) = serde_json::from_str::<Value>(&item_json) else {
            continue;
        };
        let Some(message) =
            parse_codex_thread_item(&item_type, created_at_ms, &item, &mut pending_thinking)
        else {
            continue;
        };
        if message.role == "user" {
            last_user = Some(message);
        } else {
            last_assistant = Some(message);
        }
    }

    Ok((last_user, last_assistant))
}

pub fn delete_codex_sessions(session_ids: &[String]) -> Result<usize, String> {
    let db_path = codex_db_path()?;
    delete_codex_sessions_in_db(&db_path, session_ids)
}

fn delete_codex_sessions_in_db(path: &Path, session_ids: &[String]) -> Result<usize, String> {
    if !path.exists() {
        return Err(format!(
            "Codex session database not found: {}",
            path.display()
        ));
    }
    if session_ids.is_empty() {
        return Ok(0);
    }

    let conn = open_codex_db_readwrite(path)?;
    // One write-lock acquisition marks all requested threads archived in a single
    // statement, instead of reopening a readwrite connection per thread (each of
    // which would re-fight the CLI's write lock under contention). rows-affected ==
    // count of rows flipped archived 0 -> 1.
    use rusqlite::params_from_iter;
    let placeholders = vec!["?"; session_ids.len()];
    let sql = format!(
        "UPDATE threads SET archived = 1, archived_at = strftime('%s','now') WHERE archived = 0 AND id IN ({})",
        placeholders.join(", ")
    );
    let changed = conn
        .execute(
            &sql,
            params_from_iter(session_ids.iter().map(|s| s.as_str())),
        )
        .map_err(|err| err.to_string())?;
    Ok(changed)
}

fn parse_codex_thread_item(
    item_type: &str,
    created_at_ms: i64,
    item: &Value,
    pending_thinking: &mut String,
) -> Option<SessionMessage> {
    match item_type {
        "userMessage" => {
            pending_thinking.clear();
            let content = item
                .get("content")
                .and_then(extract_item_text_content)
                .or_else(|| {
                    item.get("text")
                        .and_then(Value::as_str)
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty())
                })?;
            Some(SessionMessage::new("user", content, created_at_ms))
        }
        "reasoning" => {
            if let Some(summary_text) = extract_reasoning_text(item) {
                push_pending_thinking(pending_thinking, &summary_text);
            }
            None
        }
        "agentMessage" => {
            let content = item
                .get("text")
                .and_then(Value::as_str)
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .or_else(|| item.get("content").and_then(extract_item_text_content))?;
            let thinking = take_pending_thinking(pending_thinking);
            Some(
                SessionMessage::new("assistant", content, created_at_ms).with_thinking(thinking),
            )
        }
        _ => None,
    }
}

fn extract_reasoning_text(item: &Value) -> Option<String> {
    let mut parts = Vec::new();
    for key in ["summary", "content"] {
        let Some(Value::Array(arr)) = item.get(key) else {
            continue;
        };
        for entry in arr {
            let text = entry
                .as_str()
                .or_else(|| entry.get("text").and_then(Value::as_str));
            if let Some(t) = text {
                let trimmed = t.trim();
                if !trimmed.is_empty() {
                    parts.push(trimmed.to_string());
                }
            }
        }
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join("\n"))
    }
}

/// Text of a turn item's content parts (`UserMessage` items use
/// `{"type": "text", "text": …}`, unlike assistant `output_text`).
fn extract_item_text_content(content: &Value) -> Option<String> {
    let Value::Array(items) = content else {
        return None;
    };
    let mut parts = Vec::new();
    for item in items {
        if let Some(text) = item.get("text").and_then(|value| value.as_str()) {
            let trimmed = text.trim();
            if !trimmed.is_empty() {
                parts.push(trimmed.to_string());
            }
        } else {
            let kind = item.get("type").and_then(Value::as_str).unwrap_or_default();
            if kind.to_ascii_lowercase().contains("image")
                || item.get("image").is_some()
                || item.get("image_url").is_some()
                || item.get("imageUrl").is_some()
            {
                parts.push("[图片]".to_string());
            }
        }
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join("\n"))
    }
}

fn first_nonempty(candidates: impl IntoIterator<Item = Option<String>>) -> Option<String> {
    candidates
        .into_iter()
        .flatten()
        .map(|s| s.trim().to_string())
        .find(|s| !s.is_empty())
}

fn parse_codex_summary_row(row: &Row<'_>) -> Result<SessionSummary, rusqlite::Error> {
    let id: String = row.get(0)?;
    let name: Option<String> = row.get(1)?;
    let title: Option<String> = row.get(2)?;
    let preview: Option<String> = row.get(3)?;
    let project_path: Option<String> = row.get(4)?;
    let model: Option<String> = row.get(5)?;
    let tokens_used: Option<u64> = row.get(6)?;
    let created_at: Option<i64> = row.get(7)?;
    let updated_at: Option<i64> = row.get(8)?;
    let created_at_ms: Option<i64> = row.get(9)?;
    let updated_at_ms: Option<i64> = row.get(10)?;
    let first_user_message: Option<String> = row.get(11)?;
    let raw_source: Option<String> = row.get(12)?;

    let title = first_nonempty([name, title])
        .or_else(|| {
            first_nonempty([preview, first_user_message]).map(|text| truncate_chars(text, 80))
        })
        .unwrap_or_else(|| id.clone());
    let project_path = project_path.unwrap_or_default();
    let started_at = created_at_ms
        .filter(|&ms| ms > 0)
        .unwrap_or_else(|| created_at.unwrap_or(0).saturating_mul(1000));
    let updated_at = updated_at_ms
        .filter(|&ms| ms > 0)
        .unwrap_or_else(|| {
            updated_at
                .map(|s| s.saturating_mul(1000))
                .unwrap_or(started_at)
        });
    let raw_source = raw_source.unwrap_or_default();

    Ok(SessionSummary {
        id,
        title,
        project_path,
        model,
        started_at,
        updated_at,
        message_count: None,
        tokens_used,
        platform_id: PLATFORM_ID.to_string(),
        source: codex_client_source(&raw_source),
    })
}

/// Map the threads.source column to a client label. ChatGPT's desktop app
/// (and its IDE-embedded sibling) records "vscode" or custom chatgpt; the
/// terminal CLI records "cli"/"codex_cli". Anything else is None.
fn codex_client_source(raw: &str) -> Option<String> {
    match raw {
        "vscode" | "{\"custom\":\"chatgpt\"}" => Some("chatgpt".to_string()),
        "cli" | "codex_cli" => Some("terminal".to_string()),
        _ => None,
    }
}

fn codex_db_path() -> Result<PathBuf, String> {
    let home = dirs::home_dir().ok_or_else(|| "Unable to resolve HOME directory".to_string())?;
    Ok(join_relative(home, ".codex/state_5.sqlite"))
}

fn codex_history_db_path() -> Result<PathBuf, String> {
    let home = dirs::home_dir().ok_or_else(|| "Unable to resolve HOME directory".to_string())?;
    Ok(join_relative(home, ".codex/thread_history_1.sqlite"))
}

fn open_codex_db_readonly(path: &Path) -> Result<Connection, String> {
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    open_codex_db_with_flags(path, flags)
}

fn open_codex_db_readwrite(path: &Path) -> Result<Connection, String> {
    let flags = OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    open_codex_db_with_flags(path, flags)
}

fn open_codex_db_with_flags(path: &Path, flags: OpenFlags) -> Result<Connection, String> {
    for attempt in 0..3 {
        match Connection::open_with_flags(path, flags) {
            Ok(connection) => {
                let _ = connection.busy_timeout(Duration::from_millis(1500));
                return Ok(connection);
            }
            Err(error) => {
                if attempt < 2 {
                    thread::sleep(Duration::from_millis(100));
                    continue;
                }
                return Err(error.to_string());
            }
        }
    }
    Err(format!("Unable to open Codex database: {}", path.display()))
}

fn delete_codex_session_in_db(path: &Path, session_id: &str) -> Result<(), String> {
    if !path.exists() {
        return Err(format!(
            "Codex session database not found: {}",
            path.display()
        ));
    }

    let conn = open_codex_db_readwrite(path)?;
    let changed = conn
        .execute(
            "UPDATE threads SET archived = 1, archived_at = strftime('%s','now') WHERE id = ?1 AND archived = 0",
            [session_id],
        )
        .map_err(|err| err.to_string())?;
    if changed > 0 {
        return Ok(());
    }

    let exists: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM threads WHERE id = ?1",
            [session_id],
            |row| row.get(0),
        )
        .map_err(|err| err.to_string())?;
    if exists > 0 {
        return Err(format!("Codex session already archived: {}", session_id));
    }
    Err(format!("Codex session not found: {}", session_id))
}

fn truncate_chars(value: String, max_chars: usize) -> String {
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

pub(super) fn search_codex_messages(search: &mut super::search::Search) -> Result<(), String> {
    search_codex_messages_in_db(&codex_db_path()?, &codex_history_db_path()?, search)
}

fn search_codex_messages_in_db(
    db_path: &Path,
    history_db: &Path,
    search: &mut super::search::Search,
) -> Result<(), String> {
    if !db_path.exists() {
        return Ok(());
    }
    let threads = list_codex_sessions_in_db(db_path)?;
    let conn = if !search.titles_only() && history_db.exists() {
        Some(open_codex_db_readonly(history_db)?)
    } else {
        None
    };
    if let Some(conn) = &conn {
        // Avoid a whole-table scan per candidate on older, unindexed stores.
        let indexed: bool = conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM pragma_index_list('thread_items') l
               JOIN pragma_index_info(l.name) i ON i.seqno=0 AND i.name='thread_id'
               WHERE l.partial=0)",
                [],
                |row| row.get(0),
            )
            .map_err(|e| e.to_string())?;
        if !indexed && threads.len() > 1 && search.selected_id().is_none() {
            return search_unindexed(conn, threads, search);
        }
    }
    for summary in threads {
        if search.stop()? {
            break;
        }
        search.scan(&summary, |emit| {
            let conn = conn.as_ref().ok_or("Missing history database")?;
            let mut stmt = conn
                .prepare_cached(
                    "SELECT item_type, created_at_ms, item_json FROM thread_items
                 WHERE thread_id = ?1 AND item_type IN ('userMessage','agentMessage','reasoning')
                 ORDER BY rollout_ordinal ASC",
                )
                .map_err(|e| e.to_string())?;
            let mut rows = stmt.query([&summary.id]).map_err(|e| e.to_string())?;
            let mut pending = String::new();
            while let Some(row) = rows.next().map_err(|e| e.to_string())? {
                let (Ok(kind), Ok(ts), Ok(json)) = (
                    row.get::<_, String>(0),
                    row.get::<_, i64>(1),
                    row.get::<_, String>(2),
                ) else {
                    continue;
                };
                let Ok(item) = serde_json::from_str::<Value>(&json) else {
                    continue;
                };
                if let Some(msg) = parse_codex_thread_item(&kind, ts, &item, &mut pending) {
                    emit(msg)?;
                }
            }
            Ok(())
        })?;
    }
    Ok(())
}

fn search_unindexed(
    conn: &Connection,
    mut threads: Vec<SessionSummary>,
    search: &mut super::search::Search,
) -> Result<(), String> {
    threads.sort_by(|a, b| a.id.cmp(&b.id));
    let mut stmt = conn
        .prepare(
            "SELECT thread_id, item_type, created_at_ms, item_json FROM thread_items
         WHERE item_type IN ('userMessage','agentMessage','reasoning')
         ORDER BY thread_id, rollout_ordinal",
        )
        .map_err(|e| e.to_string())?;
    let mut rows = stmt
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, i64>(2)?,
                row.get::<_, String>(3)?,
            ))
        })
        .map_err(|e| e.to_string())?;
    let mut advance = || rows.next().transpose().map_err(|e| e.to_string());
    let mut current = advance()?;
    for summary in threads {
        if search.stop()? {
            break;
        }
        // Step past archived, filtered and already paged threads without parsing JSON.
        while current.as_ref().is_some_and(|row| row.0 < summary.id) {
            search.check()?;
            current = advance()?;
        }
        search.scan(&summary, |emit| {
            let mut pending = String::new();
            while let Some((id, kind, ts, json)) = &current {
                if id != &summary.id {
                    break;
                }
                if let Ok(value) = serde_json::from_str::<Value>(json) {
                    if let Some(message) = parse_codex_thread_item(kind, *ts, &value, &mut pending)
                    {
                        emit(message)?;
                    }
                }
                current = advance()?;
            }
            Ok(())
        })?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    fn create_test_codex_db() -> (tempfile::TempDir, PathBuf) {
        let dir = tempdir().expect("temp dir should create");
        let db_path = dir.path().join("state_5.sqlite");
        let conn = Connection::open(&db_path).expect("sqlite db should create");
        conn.execute_batch(
            "CREATE TABLE threads (
                id TEXT PRIMARY KEY,
                name TEXT,
                title TEXT NOT NULL DEFAULT '',
                preview TEXT,
                cwd TEXT NOT NULL DEFAULT '',
                model TEXT,
                tokens_used INTEGER NOT NULL DEFAULT 0,
                created_at INTEGER NOT NULL DEFAULT 0,
                updated_at INTEGER NOT NULL DEFAULT 0,
                created_at_ms INTEGER,
                updated_at_ms INTEGER,
                first_user_message TEXT NOT NULL DEFAULT '',
                rollout_path TEXT NOT NULL DEFAULT '',
                archived INTEGER NOT NULL DEFAULT 0,
                archived_at INTEGER,
                source TEXT NOT NULL DEFAULT 'cli',
                attached_thread_parent_id TEXT
            );",
        )
        .expect("threads table should create");
        (dir, db_path)
    }

    fn create_test_history_db(dir: &Path) -> PathBuf {
        let history_path = dir.join("thread_history_1.sqlite");
        let conn = Connection::open(&history_path).expect("history sqlite db should create");
        conn.execute_batch(
            "CREATE TABLE thread_items (
                thread_id TEXT NOT NULL,
                item_id TEXT NOT NULL,
                turn_id TEXT NOT NULL DEFAULT '',
                rollout_ordinal INTEGER NOT NULL,
                created_at_ms INTEGER NOT NULL,
                item_json TEXT NOT NULL,
                item_type TEXT NOT NULL,
                updated_at_ordinal INTEGER NOT NULL DEFAULT 0
            );",
        )
        .expect("thread_items table should create");
        history_path
    }

    #[test]
    fn codex_client_source_maps_known_values() {
        assert_eq!(codex_client_source("vscode").as_deref(), Some("chatgpt"));
        assert_eq!(
            codex_client_source("{\"custom\":\"chatgpt\"}").as_deref(),
            Some("chatgpt")
        );
        assert_eq!(codex_client_source("cli").as_deref(), Some("terminal"));
        assert_eq!(
            codex_client_source("codex_cli").as_deref(),
            Some("terminal")
        );
        assert_eq!(codex_client_source("exec"), None);
        assert_eq!(codex_client_source("{\"subagent\":{}}"), None);
    }

    #[test]
    fn delete_codex_session_sets_archived_flag() {
        let (_dir, db_path) = create_test_codex_db();
        let conn = Connection::open(&db_path).expect("db should open");
        conn.execute(
            "INSERT INTO threads (id, title, cwd, model, tokens_used, created_at, updated_at, first_user_message, rollout_path, archived)
             VALUES (?1, 't', '/tmp', NULL, 0, 1, 1, '', '', 0)",
            ["thread-1"],
        )
        .expect("thread should insert");
        drop(conn);

        delete_codex_session_in_db(&db_path, "thread-1").expect("delete should succeed");

        let conn = Connection::open(&db_path).expect("db should reopen");
        let archived: i64 = conn
            .query_row(
                "SELECT archived FROM threads WHERE id = ?1",
                ["thread-1"],
                |row| row.get(0),
            )
            .expect("archived should load");
        assert_eq!(archived, 1);
        // Match the official archive behavior: archived_at is stamped too.
        let archived_at: Option<i64> = conn
            .query_row(
                "SELECT archived_at FROM threads WHERE id = ?1",
                ["thread-1"],
                |row| row.get(0),
            )
            .expect("archived_at should load");
        assert!(archived_at.unwrap_or(0) > 0);
    }

    #[test]
    fn delete_codex_session_reports_missing_session() {
        let (_dir, db_path) = create_test_codex_db();
        let err = delete_codex_session_in_db(&db_path, "missing")
            .expect_err("missing session should fail");
        assert!(err.contains("not found"));
    }

    #[test]
    fn delete_codex_session_reports_missing_database() {
        let mut missing = std::env::temp_dir();
        let unique = format!(
            "agent-hub-codex-missing-{}.sqlite",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("clock should be after epoch")
                .as_nanos()
        );
        missing.push(unique);
        let err = delete_codex_session_in_db(&missing, "thread-1")
            .expect_err("missing database should fail");
        assert!(err.contains("database not found"));
    }

    #[test]
    fn delete_codex_sessions_archives_all_in_one_statement() {
        let (_dir, db_path) = create_test_codex_db();
        let conn = Connection::open(&db_path).expect("db should open");
        for id in ["t1", "t2", "t3"] {
            conn.execute(
                "INSERT INTO threads (id, title, cwd, model, tokens_used, created_at, updated_at, first_user_message, rollout_path, archived)
                 VALUES (?1, 't', '/tmp', NULL, 0, 1, 1, '', '', 0)",
                [id],
            )
            .expect("insert");
        }
        drop(conn);

        let n = delete_codex_sessions_in_db(
            &db_path,
            &["t1".to_string(), "t2".to_string(), "t3".to_string()],
        )
        .expect("batch delete should succeed");
        assert_eq!(n, 3);

        let conn = Connection::open(&db_path).expect("db should reopen");
        let archived: i64 = conn
            .query_row(
                "SELECT SUM(archived) FROM threads WHERE id IN ('t1','t2','t3')",
                [],
                |row| row.get(0),
            )
            .expect("sum");
        assert_eq!(archived, 3);
    }

    #[test]
    fn delete_codex_sessions_reports_missing_database() {
        let mut missing = std::env::temp_dir();
        missing.push(format!(
            "agent-hub-codex-batch-missing-{}.sqlite",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let err = delete_codex_sessions_in_db(&missing, &["x".to_string()])
            .expect_err("missing db should fail");
        assert!(err.contains("database not found"));
    }

    #[test]
    fn delete_codex_sessions_empty_is_ok_zero() {
        let (_dir, db_path) = create_test_codex_db();
        let n = delete_codex_sessions_in_db(&db_path, &[]).expect("empty batch ok");
        assert_eq!(n, 0);
    }

    #[test]
    fn list_filters_subagents_and_uses_latest_title_and_ms_timestamps() {
        let (_dir, db_path) = create_test_codex_db();
        let conn = Connection::open(&db_path).expect("db should open");
        conn.execute(
            "INSERT INTO threads (id, name, title, preview, cwd, created_at, updated_at, created_at_ms, updated_at_ms, first_user_message, source, attached_thread_parent_id)
             VALUES ('t-cli', 'Named Session', 'raw title', 'preview text', '/repo', 1, 2, 1790000001000, 1790000002000, 'first msg', 'cli', NULL)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO threads (id, name, title, preview, cwd, created_at, updated_at, created_at_ms, updated_at_ms, first_user_message, source, attached_thread_parent_id)
             VALUES ('t-preview', NULL, '', 'preview wins', '/repo', 1, 3, 0, 0, 'first msg', 'vscode', NULL)",
            [],
        )
        .unwrap();
        // Subagent + attached child + exec should be filtered out.
        conn.execute(
            "INSERT INTO threads (id, title, cwd, source) VALUES ('t-sub', 'sub', '/repo', '{\"subagent\":{\"other\":\"guardian\"}}')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO threads (id, title, cwd, source, attached_thread_parent_id) VALUES ('t-child', 'child', '/repo', 'cli', 't-cli')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO threads (id, title, cwd, source) VALUES ('t-exec', 'exec', '/repo', 'exec')",
            [],
        )
        .unwrap();
        drop(conn);

        let list = list_codex_sessions_in_db(&db_path).expect("list ok");
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].id, "t-cli");
        assert_eq!(list[0].title, "Named Session");
        assert_eq!(list[0].started_at, 1790000001000);
        assert_eq!(list[0].updated_at, 1790000002000);
        assert_eq!(list[0].source.as_deref(), Some("terminal"));

        assert_eq!(list[1].id, "t-preview");
        assert_eq!(list[1].title, "preview wins");
        assert_eq!(list[1].started_at, 1000);
        assert_eq!(list[1].updated_at, 3000);
        assert_eq!(list[1].source.as_deref(), Some("chatgpt"));
    }

    #[test]
    fn thread_history_db_parses_user_reasoning_agent_and_search() {
        let (dir, db_path) = create_test_codex_db();
        let history_db = create_test_history_db(dir.path());

        let state_conn = Connection::open(&db_path).unwrap();
        state_conn
            .execute(
                "INSERT INTO threads (id, title, cwd, source) VALUES ('t1', 'Bug Hunt', '/repo', 'cli')",
                [],
            )
            .unwrap();

        let hist_conn = Connection::open(&history_db).unwrap();
        hist_conn
            .execute(
                "INSERT INTO thread_items (thread_id, item_id, rollout_ordinal, created_at_ms, item_json, item_type)
                 VALUES ('t1', 'i1', 1, 1000, '{\"type\":\"userMessage\",\"content\":[{\"type\":\"text\",\"text\":\" 查一下 bug \"}]}', 'userMessage')",
                [],
            )
            .unwrap();
        hist_conn
            .execute(
                "INSERT INTO thread_items (thread_id, item_id, rollout_ordinal, created_at_ms, item_json, item_type)
                 VALUES ('t1', 'i2', 2, 1100, '{\"type\":\"reasoning\",\"summary\":[\"Checking logs\"],\"content\":[]}', 'reasoning')",
                [],
            )
            .unwrap();
        hist_conn
            .execute(
                "INSERT INTO thread_items (thread_id, item_id, rollout_ordinal, created_at_ms, item_json, item_type)
                 VALUES ('t1', 'i3', 3, 1200, '{\"type\":\"agentMessage\",\"text\":\"Found the root cause\"}', 'agentMessage')",
                [],
            )
            .unwrap();

        let msgs = get_codex_messages_in_db(&history_db, "t1", 0, 10).unwrap();
        assert_eq!(msgs.len(), 2);
        assert_eq!(msgs[0].role, "user");
        assert_eq!(msgs[0].content, "查一下 bug");
        assert_eq!(msgs[1].role, "assistant");
        assert_eq!(msgs[1].content, "Found the root cause");
        assert_eq!(msgs[1].thinking.as_deref(), Some("Checking logs"));

        let (last_u, last_a) = last_codex_messages_in_db(&history_db, "t1").unwrap();
        assert_eq!(last_u.unwrap().content, "查一下 bug");
        assert_eq!(last_a.unwrap().content, "Found the root cause");

        let mut search = super::super::search::Search::new("root cause", Default::default(), 0);
        search_codex_messages_in_db(&db_path, &history_db, &mut search).unwrap();
        let hits = search.finish().unwrap().groups;
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].session_title, "Bug Hunt");
    }

    #[test]
    fn search_large_history_with_and_without_index() {
        use super::super::search::{Options, Search};
        let (dir, db_path) = create_test_codex_db();
        let history_db = create_test_history_db(dir.path());
        Connection::open(&db_path).unwrap().execute_batch(
            "INSERT INTO threads (id,title,cwd) VALUES ('a','Test','/other'),('b','Test','/repo'),('c','Test','/repo');"
        ).unwrap();
        let conn = Connection::open(&history_db).unwrap();
        conn.execute_batch(r#"
            WITH RECURSIVE seq(i) AS (VALUES(0) UNION ALL SELECT i+1 FROM seq WHERE i<5100)
            INSERT INTO thread_items (thread_id,item_id,rollout_ordinal,created_at_ms,item_json,item_type)
            SELECT 'b',i,i,1000,CASE WHEN i=5100 THEN '{"text":"common 末尾"}' ELSE '{"text":"common"}' END,'agentMessage' FROM seq;
            INSERT INTO thread_items (thread_id,item_id,rollout_ordinal,created_at_ms,item_json,item_type) VALUES
            ('a','0',0,1000,'{"text":"common 末尾"}','agentMessage'),
            ('c','0',0,1000,'{"text":"common 末尾"}','agentMessage');
        "#).unwrap();
        for indexed in [false, true] {
            if indexed {
                conn.execute_batch("CREATE INDEX by_id ON thread_items(thread_id,rollout_ordinal)")
                    .unwrap();
            }
            for query in ["末尾", "COMMON"] {
                let mut search = Search::new(
                    query,
                    Options {
                        path_filter: "/repo".into(),
                        ..Default::default()
                    },
                    0,
                );
                search_codex_messages_in_db(&db_path, &history_db, &mut search).unwrap();
                let page = search.finish().unwrap();
                assert_eq!(page.groups.len(), 2);
                let group = page.groups.iter().find(|g| g.session_id == "b").unwrap();
                assert_eq!(group.count, if query == "末尾" { 1 } else { 5101 });
                let payload = serde_json::to_vec(&page).unwrap();
                assert!(payload.len() < 1500);
                if query == "末尾" {
                    assert_eq!(
                        serde_json::to_value(group).unwrap()["hits"][0]["ordinal"],
                        5100
                    );
                    let window = get_codex_messages_in_db(&history_db, "b", 5050, 101).unwrap();
                    assert_eq!(window[50].content, "common 末尾");
                }
            }
        }
    }
}
