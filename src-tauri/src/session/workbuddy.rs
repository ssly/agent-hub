use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

use rusqlite::{Connection, OpenFlags};
use serde_json::Value;

use crate::paths::join_relative;
use crate::session::models::{
    push_pending_thinking, take_pending_thinking, SessionMessage, SessionSummary,
};

const PLATFORM_ID: &str = "workbuddy";

const WORKBUDDY_ALIVE_FILTER: &str =
    "deleted_at IS NULL AND (transport IS NULL OR transport = 'local')";

fn workbuddy_db_path() -> Result<PathBuf, String> {
    let home = dirs::home_dir().ok_or_else(|| "Unable to resolve HOME directory".to_string())?;
    Ok(join_relative(home, ".workbuddy/workbuddy.db"))
}

fn open_workbuddy_db(path: &Path, write: bool) -> Result<Connection, String> {
    let flags = if write {
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX
    } else {
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX
    };
    let conn = Connection::open_with_flags(path, flags)
        .map_err(|err| format!("Failed to open WorkBuddy database: {}", err))?;
    let _ = conn.busy_timeout(Duration::from_millis(1500));
    Ok(conn)
}

pub fn count_workbuddy_sessions() -> Result<usize, String> {
    let db_path = workbuddy_db_path()?;
    if db_path.exists() {
        return count_workbuddy_sessions_in_db(&db_path);
    }
    let sessions = collect_workbuddy_sessions()?;
    Ok(sessions.len())
}

fn count_workbuddy_sessions_in_db(db_path: &Path) -> Result<usize, String> {
    if !db_path.exists() {
        return Ok(0);
    }
    let conn = open_workbuddy_db(db_path, false)?;
    let sql = format!("SELECT COUNT(*) FROM sessions WHERE {}", WORKBUDDY_ALIVE_FILTER);
    let count: i64 = conn.query_row(&sql, [], |row| row.get(0)).unwrap_or(0);
    usize::try_from(count).map_err(|err| err.to_string())
}

pub fn list_workbuddy_sessions_all() -> Result<Vec<SessionSummary>, String> {
    let db_path = workbuddy_db_path()?;
    if db_path.exists() {
        return list_workbuddy_sessions_in_db(&db_path);
    }
    collect_workbuddy_sessions()
}

fn list_workbuddy_sessions_in_db(db_path: &Path) -> Result<Vec<SessionSummary>, String> {
    if !db_path.exists() {
        return Ok(Vec::new());
    }
    let conn = open_workbuddy_db(db_path, false)?;
    let sql = format!(
        "SELECT id, cwd, title, custom_title, created_at, updated_at, model \
         FROM sessions WHERE {} ORDER BY updated_at DESC",
        WORKBUDDY_ALIVE_FILTER
    );
    let mut stmt = conn.prepare(&sql).map_err(|err| err.to_string())?;
    let rows = stmt
        .query_map([], |row| {
            let id: String = row.get(0)?;
            let cwd: Option<String> = row.get(1)?;
            let title: Option<String> = row.get(2)?;
            let custom_title: Option<String> = row.get(3)?;
            let created_at: Option<i64> = row.get(4)?;
            let updated_at: Option<i64> = row.get(5)?;
            let model: Option<String> = row.get(6)?;

            let display_title = [custom_title, title]
                .into_iter()
                .flatten()
                .map(|s| s.trim().to_string())
                .find(|s| !s.is_empty())
                .unwrap_or_else(|| id.clone());
            let started_at = created_at.unwrap_or(0);
            let updated_at = updated_at.unwrap_or(started_at);

            Ok(SessionSummary {
                id,
                title: display_title,
                project_path: cwd.unwrap_or_default(),
                model,
                started_at,
                updated_at,
                message_count: None,
                tokens_used: None,
                platform_id: PLATFORM_ID.to_string(),
                source: None,
            })
        })
        .map_err(|err| err.to_string())?;

    let mut sessions = Vec::new();
    for row in rows {
        if let Ok(summary) = row {
            sessions.push(summary);
        }
    }
    Ok(sessions)
}

pub fn get_workbuddy_messages(
    session_id: &str,
    offset: usize,
    limit: usize,
) -> Result<Vec<SessionMessage>, String> {
    let path = find_workbuddy_session_file(session_id)?;
    read_workbuddy_messages_from_jsonl(&path, offset, limit)
}

pub fn delete_workbuddy_session(session_id: &str) -> Result<(), String> {
    let mut deleted = false;

    if let Ok(db_path) = workbuddy_db_path() {
        if db_path.exists() {
            deleted |= delete_workbuddy_session_in_db(&db_path, session_id).unwrap_or(false);
        }
    }

    if let Ok(path) = find_workbuddy_session_file(session_id) {
        if path.is_file() {
            fs::remove_file(&path).map_err(|err| err.to_string())?;
            if let Some(parent) = path.parent() {
                if parent.file_name().and_then(|n| n.to_str()) == Some(session_id) {
                    let _ = fs::remove_dir_all(parent);
                }
            }
            deleted = true;
        } else if path.is_dir() {
            fs::remove_dir_all(&path).map_err(|err| err.to_string())?;
            deleted = true;
        }
    }

    if deleted {
        Ok(())
    } else {
        Err(format!("Session not found: {}", session_id))
    }
}

fn delete_workbuddy_session_in_db(db_path: &Path, session_id: &str) -> Result<bool, String> {
    let conn = open_workbuddy_db(db_path, true)?;
    let changed = conn
        .execute(
            "UPDATE sessions SET deleted_at = (strftime('%s','now') * 1000) WHERE id = ?1 AND deleted_at IS NULL",
            [session_id],
        )
        .map_err(|err| err.to_string())?;
    Ok(changed > 0)
}

/// Streaming scan that keeps only the latest user/assistant message, for the
/// resume preview. Never collects the full transcript into memory.
pub fn last_workbuddy_messages(
    session_id: &str,
) -> Result<(Option<SessionMessage>, Option<SessionMessage>), String> {
    let path = find_workbuddy_session_file(session_id)?;
    let file = fs::File::open(path).map_err(|err| err.to_string())?;
    let reader = BufReader::new(file);
    let mut last_user = None;
    let mut last_assistant = None;

    let mut pending_thinking = String::new();

    for line in reader.lines() {
        let line = match line {
            Ok(value) => value,
            Err(_) => continue,
        };
        let value: Value = match serde_json::from_str(&line) {
            Ok(value) => value,
            Err(_) => continue,
        };

        if let Some(msg) = parse_workbuddy_message_line(&value, &mut pending_thinking) {
            if msg.role == "user" {
                last_user = Some(msg);
            } else {
                last_assistant = Some(msg);
            }
        }
    }

    Ok((last_user, last_assistant))
}

pub fn search_workbuddy_messages(
    query_lower: &str,
) -> Result<Vec<crate::session::SessionSearchResult>, String> {
    let sessions = list_workbuddy_sessions_all()?;
    let mut results = Vec::new();
    for session in sessions {
        let Ok(path) = find_workbuddy_session_file(&session.id) else {
            continue;
        };
        if let Ok(messages) = read_workbuddy_messages_from_jsonl(&path, 0, 999999) {
            for msg in messages {
                if msg.matches_query(query_lower) {
                    results.push(crate::session::SessionSearchResult {
                        session_id: session.id.clone(),
                        session_title: session.title.clone(),
                        project_path: session.project_path.clone(),
                        platform_id: PLATFORM_ID.to_string(),
                        message: msg,
                    });
                }
            }
        }
    }
    Ok(results)
}

fn workbuddy_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Some(home) = dirs::home_dir() {
        roots.push(join_relative(home.clone(), ".workbuddy/sessions"));
        roots.push(join_relative(home.clone(), ".workbuddy/projects"));
        roots.push(join_relative(home.clone(), ".codebuddy/sessions"));
        roots.push(join_relative(home.clone(), ".codebuddy/projects"));
    }
    roots
}

fn find_workbuddy_session_file(session_id: &str) -> Result<PathBuf, String> {
    for root in workbuddy_roots() {
        if !root.exists() {
            continue;
        }

        // Direct file: <root>/<sessionId>.jsonl
        let direct = root.join(format!("{}.jsonl", session_id));
        if direct.is_file() {
            return Ok(direct);
        }

        // Subdirectory: <root>/<sessionId>/transcript.jsonl or <root>/<sessionId>/session.jsonl
        let sub_transcript = root.join(session_id).join("transcript.jsonl");
        if sub_transcript.is_file() {
            return Ok(sub_transcript);
        }
        let sub_session = root.join(session_id).join("session.jsonl");
        if sub_session.is_file() {
            return Ok(sub_session);
        }

        // Scanned project directories: <root>/<project>/<sessionId>.jsonl
        if let Ok(entries) = fs::read_dir(&root) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    let in_project = path.join(format!("{}.jsonl", session_id));
                    if in_project.is_file() {
                        return Ok(in_project);
                    }
                    let in_project_sub = path.join(session_id).join("session.jsonl");
                    if in_project_sub.is_file() {
                        return Ok(in_project_sub);
                    }
                }
            }
        }
    }

    Err(format!("WorkBuddy session not found: {}", session_id))
}

fn collect_workbuddy_sessions() -> Result<Vec<SessionSummary>, String> {
    let mut sessions = Vec::new();

    for root in workbuddy_roots() {
        if !root.exists() {
            continue;
        }
        scan_sessions_dir(&root, &mut sessions);
    }

    sessions.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
    sessions.dedup_by(|a, b| a.id == b.id);
    Ok(sessions)
}

fn scan_sessions_dir(dir: &Path, sessions: &mut Vec<SessionSummary>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };

    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_file() && path.extension().and_then(|ext| ext.to_str()) == Some("jsonl") {
            if let Some(summary) = parse_session_file(&path) {
                sessions.push(summary);
            }
        } else if path.is_dir() {
            let session_jsonl = path.join("session.jsonl");
            let transcript_jsonl = path.join("transcript.jsonl");
            if session_jsonl.is_file() {
                if let Some(summary) = parse_session_file(&session_jsonl) {
                    sessions.push(summary);
                }
            } else if transcript_jsonl.is_file() {
                if let Some(summary) = parse_session_file(&transcript_jsonl) {
                    sessions.push(summary);
                }
            } else {
                // Nested one level (e.g. project subdirectories)
                if let Ok(sub_entries) = fs::read_dir(&path) {
                    for sub_entry in sub_entries.flatten() {
                        let sub_path = sub_entry.path();
                        if sub_path.is_file()
                            && sub_path.extension().and_then(|ext| ext.to_str()) == Some("jsonl")
                        {
                            if let Some(summary) = parse_session_file(&sub_path) {
                                sessions.push(summary);
                            }
                        }
                    }
                }
            }
        }
    }
}

fn parse_session_file(path: &Path) -> Option<SessionSummary> {
    let file = fs::File::open(path).ok()?;
    let metadata = file.metadata().ok()?;
    let file_mtime = metadata
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);

    let default_id = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("unknown")
        .to_string();

    let reader = BufReader::new(file);
    let mut id = default_id;
    let mut title = None;
    let mut project_path = String::new();
    let mut model = None;
    let mut started_at = file_mtime;
    let mut updated_at = file_mtime;
    let mut message_count = 0u32;
    let mut tokens_used = 0u64;

    for line in reader.lines() {
        let line = match line {
            Ok(l) => l,
            Err(_) => continue,
        };
        let val: Value = match serde_json::from_str(&line) {
            Ok(v) => v,
            Err(_) => continue,
        };

        // Header line if present
        if val.get("type").and_then(|v| v.as_str()) == Some("session") {
            if let Some(sid) = val.get("id").and_then(|v| v.as_str()) {
                id = sid.to_string();
            }
            if let Some(cwd) = val.get("cwd").and_then(|v| v.as_str()) {
                project_path = cwd.to_string();
            }
            if let Some(m) = val.get("model").and_then(|v| v.as_str()) {
                model = Some(m.to_string());
            }
            if let Some(ts) = val.get("createdAt").and_then(|v| v.as_i64()) {
                started_at = ts;
            }
            continue;
        }

        // Check for session ID in line
        if let Some(sid) = val.get("sessionId").and_then(|v| v.as_str()) {
            if id == "transcript" || id == "session" {
                id = sid.to_string();
            }
        }
        if project_path.is_empty() {
            if let Some(cwd) = val.get("cwd").and_then(|v| v.as_str()) {
                project_path = cwd.to_string();
            }
        }
        if model.is_none() {
            if let Some(m) = val.get("model").and_then(|v| v.as_str()) {
                model = Some(m.to_string());
            }
        }

        // Count messages & tokens
        let role = val
            .get("role")
            .or_else(|| val.get("type"))
            .and_then(|v| v.as_str());

        if let Some(role_str) = role {
            if role_str == "user" || role_str == "assistant" {
                message_count += 1;
                if role_str == "user" && title.is_none() {
                    if let Some(content) = extract_content(&val) {
                        let (body, _) = crate::session::models::split_injected_context(&content);
                        let single_line = body.lines().next().unwrap_or("").trim();
                        if !single_line.is_empty() {
                            title = Some(single_line.to_string());
                        }
                    }
                }
            }
        }

        if let Some(usage) = val.get("usage").or_else(|| val.get("usageMetadata")) {
            if let Some(total) = usage
                .get("total_tokens")
                .or_else(|| usage.get("totalTokens"))
                .and_then(|v| v.as_u64())
            {
                tokens_used += total;
            }
        }

        if let Some(ts) = val
            .get("timestamp")
            .or_else(|| val.get("time"))
            .and_then(|v| v.as_i64())
        {
            if ts > updated_at {
                updated_at = ts;
            }
            if started_at == 0 || ts < started_at {
                started_at = ts;
            }
        }
    }

    Some(SessionSummary {
        id,
        title: title.unwrap_or_else(|| "WorkBuddy Session".to_string()),
        project_path,
        model,
        started_at,
        updated_at,
        message_count: if message_count > 0 {
            Some(message_count)
        } else {
            None
        },
        tokens_used: if tokens_used > 0 {
            Some(tokens_used)
        } else {
            None
        },
        platform_id: PLATFORM_ID.to_string(),
        source: Some("terminal".to_string()),
    })
}

fn read_workbuddy_messages_from_jsonl(
    path: &Path,
    offset: usize,
    limit: usize,
) -> Result<Vec<SessionMessage>, String> {
    let file = fs::File::open(path).map_err(|err| err.to_string())?;
    let reader = BufReader::new(file);
    let mut messages = Vec::new();
    let mut pending_thinking = String::new();

    for line in reader.lines() {
        let line = match line {
            Ok(l) => l,
            Err(_) => continue,
        };
        let val: Value = match serde_json::from_str(&line) {
            Ok(v) => v,
            Err(_) => continue,
        };

        if let Some(msg) = parse_workbuddy_message_line(&val, &mut pending_thinking) {
            messages.push(msg);
        }
    }

    let total = messages.len();
    if offset >= total {
        return Ok(Vec::new());
    }
    let end = (offset + limit).min(total);
    Ok(messages[offset..end].to_vec())
}

fn parse_workbuddy_message_line(
    val: &Value,
    pending_thinking: &mut String,
) -> Option<SessionMessage> {
    let line_type = val.get("type").and_then(|v| v.as_str()).unwrap_or_default();

    // v5.11 standalone reasoning item: `{"type":"reasoning","rawContent":[{"type":"reasoning_text","text":"..."}]}`
    if line_type == "reasoning" {
        if let Some(text) = extract_parts_text(val.get("rawContent"))
            .or_else(|| extract_parts_text(val.get("content")))
        {
            push_pending_thinking(pending_thinking, &text);
        }
        return None;
    }

    // Skip non-message metadata entries (session-meta, ai-title, function_call, function_call_output, file-history-snapshot)
    if !line_type.is_empty() && line_type != "message" && line_type != "user" && line_type != "assistant" {
        return None;
    }

    let role = val
        .get("role")
        .or_else(|| val.get("type"))
        .and_then(|v| v.as_str())?;

    let timestamp = val
        .get("timestamp")
        .or_else(|| val.get("time"))
        .or_else(|| val.get("createdAt"))
        .and_then(|v| v.as_i64())
        .unwrap_or(0);

    // Inline reasoning if present
    if let Some(reasoning) = val
        .get("reasoning_content")
        .or_else(|| val.get("thinking"))
        .or_else(|| val.get("thought"))
        .and_then(|v| v.as_str())
    {
        push_pending_thinking(pending_thinking, reasoning);
    }

    if role == "user" {
        pending_thinking.clear();
        let content = extract_content(val)?;
        return Some(SessionMessage::new("user", content, timestamp));
    }

    if role == "assistant" {
        let content = extract_content(val).unwrap_or_default();
        let thinking = take_pending_thinking(pending_thinking);
        if content.trim().is_empty() && thinking.is_none() {
            return None;
        }
        let msg = SessionMessage::new("assistant", content, timestamp).with_thinking(thinking);
        return Some(msg);
    }

    None
}

fn extract_parts_text(val: Option<&Value>) -> Option<String> {
    let parts = val?.as_array()?;
    let texts: Vec<&str> = parts
        .iter()
        .filter_map(|p| p.get("text").and_then(|v| v.as_str()))
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    if texts.is_empty() {
        None
    } else {
        Some(texts.join("\n"))
    }
}

fn extract_content(val: &Value) -> Option<String> {
    if let Some(text) = val.get("content").and_then(|v| v.as_str()) {
        let trimmed = text.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_string());
        }
    }
    if let Some(text) = extract_parts_text(val.get("content")) {
        return Some(text);
    }
    if let Some(text) = val.get("text").and_then(|v| v.as_str()) {
        let trimmed = text.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_string());
        }
    }
    if let Some(msg) = val.get("message") {
        if let Some(text) = msg.get("content").and_then(|v| v.as_str()) {
            let trimmed = text.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        }
        if let Some(text) = extract_parts_text(msg.get("content")) {
            return Some(text);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use tempfile::{tempdir, NamedTempFile};

    #[test]
    fn workbuddy_db_filters_deleted_and_cloud_rows() {
        let dir = tempdir().unwrap();
        let db_path = dir.path().join("workbuddy.db");
        let conn = Connection::open(&db_path).unwrap();
        conn.execute_batch(
            "CREATE TABLE sessions (
                id TEXT PRIMARY KEY,
                cwd TEXT,
                title TEXT,
                custom_title TEXT,
                created_at INTEGER,
                updated_at INTEGER,
                deleted_at INTEGER,
                model TEXT,
                transport TEXT
            );",
        )
        .unwrap();
        conn.execute(
            "INSERT INTO sessions VALUES ('s-local', '/repo', 'Local Task', NULL, 1000, 2000, NULL, 'hy4flash', 'local')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO sessions VALUES ('s-custom', '/repo', 'Raw', 'Custom Name', 1000, 3000, NULL, 'fast-model', NULL)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO sessions VALUES ('s-cloud', '/repo', 'Cloud Deleted', NULL, 1000, 4000, -1, 'fast-model', 'cloud')",
            [],
        )
        .unwrap();
        drop(conn);

        assert_eq!(count_workbuddy_sessions_in_db(&db_path).unwrap(), 2);
        let list = list_workbuddy_sessions_in_db(&db_path).unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].id, "s-custom");
        assert_eq!(list[0].title, "Custom Name");
        assert_eq!(list[1].id, "s-local");

        assert!(delete_workbuddy_session_in_db(&db_path, "s-local").unwrap());
        assert_eq!(count_workbuddy_sessions_in_db(&db_path).unwrap(), 1);
    }

    #[test]
    fn parses_workbuddy_v5_11_jsonl_messages_and_reasoning() {
        let mut file = NamedTempFile::new().unwrap();
        writeln!(
            file,
            r#"{{"type":"session-meta","id":"meta-1","sessionId":"wb-101","timestamp":1700000000000}}"#
        )
        .unwrap();
        writeln!(
            file,
            r#"{{"type":"message","role":"user","content":[{{"type":"input_text","text":"Hello WorkBuddy"}}],"timestamp":1700000001000}}"#
        )
        .unwrap();
        writeln!(
            file,
            r#"{{"type":"reasoning","content":[],"rawContent":[{{"type":"reasoning_text","text":"Thinking steps..."}}],"timestamp":1700000002000}}"#
        )
        .unwrap();
        writeln!(
            file,
            r#"{{"type":"function_call","name":"read_file","arguments":"{{}}"}}"#
        )
        .unwrap();
        writeln!(
            file,
            r#"{{"type":"message","role":"assistant","content":[{{"type":"output_text","text":"Hello! How can I help you today?"}}],"timestamp":1700000005000}}"#
        )
        .unwrap();

        let msgs = read_workbuddy_messages_from_jsonl(file.path(), 0, 10).expect("read messages");
        assert_eq!(msgs.len(), 2);
        assert_eq!(msgs[0].role, "user");
        assert_eq!(msgs[0].content, "Hello WorkBuddy");
        assert_eq!(msgs[1].role, "assistant");
        assert_eq!(msgs[1].content, "Hello! How can I help you today?");
        assert_eq!(msgs[1].thinking.as_deref(), Some("Thinking steps..."));
    }

    #[test]
    fn reminder_user_message_uses_user_query_as_title_and_body() {
        let mut file = NamedTempFile::new().unwrap();
        writeln!(
            file,
            r#"{{"type":"session","id":"wb-102","cwd":"/Users/liuyang/WorkBuddy/automation","createdAt":1700000000000}}"#
        )
        .unwrap();
        let prompt = r#"<system-reminder data-role="user-context"><user_info>OS Version: darwin</user_info></system-reminder>
<user_query>历史上的今天发生过什么有趣的事？</user_query>"#;
        writeln!(
            file,
            r#"{{"role":"user","content":{},"timestamp":1700000001000}}"#,
            serde_json::to_string(prompt).unwrap()
        )
        .unwrap();

        let summary = parse_session_file(file.path()).expect("should parse summary");
        assert_eq!(summary.title, "历史上的今天发生过什么有趣的事？");

        let msgs = read_workbuddy_messages_from_jsonl(file.path(), 0, 10).expect("read messages");
        assert_eq!(msgs.len(), 1);
        assert_eq!(msgs[0].content, "历史上的今天发生过什么有趣的事？");
        assert!(msgs[0]
            .system
            .as_deref()
            .unwrap()
            .contains("data-role=\"user-context\""));
    }
}
