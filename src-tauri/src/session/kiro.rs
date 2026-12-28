use std::collections::HashMap;
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

use base64::Engine as _;
use rusqlite::{Connection, OpenFlags};
use serde_json::Value;

use crate::paths::{join_relative, push_unique_path};
use crate::session::models::{
    push_pending_thinking, take_pending_thinking, SessionMessage, SessionSummary,
};

const PLATFORM_ID: &str = "kiro";
const SQLITE_BUSY_TIMEOUT: Duration = Duration::from_millis(500);

#[derive(Debug, Clone)]
struct KiroSources {
    sessions_roots: Vec<PathBuf>,
    sqlite_paths: Vec<PathBuf>,
    ide_roots: Vec<PathBuf>,
}

struct KiroDbHandle {
    conn: Connection,
    // Fields drop in order. Close SQLite before removing its files on Windows.
    _snapshot: Option<tempfile::TempDir>,
}

impl std::ops::Deref for KiroDbHandle {
    type Target = Connection;
    fn deref(&self) -> &Self::Target {
        &self.conn
    }
}

pub fn count_kiro_sessions() -> Result<usize, String> {
    Ok(collect_kiro_sessions()?.len())
}

pub fn list_kiro_sessions_all() -> Result<Vec<SessionSummary>, String> {
    collect_kiro_sessions()
}

pub fn get_kiro_messages(
    session_id: &str,
    offset: usize,
    limit: usize,
) -> Result<Vec<SessionMessage>, String> {
    super::jsonl::page(offset, limit, |emit| visit_messages(session_id, emit))
}

pub fn delete_kiro_session(session_id: &str) -> Result<(), String> {
    let sources = kiro_sources()?;
    delete_kiro_session_in_sources(&sources, session_id)
}

/// Streaming scan that keeps only the latest user/assistant message, for the
/// resume preview. Works across legacy CLI, v3 directories, SQLite, and IDE.
pub fn last_kiro_messages(
    session_id: &str,
) -> Result<(Option<SessionMessage>, Option<SessionMessage>), String> {
    let sources = kiro_sources()?;
    let mut last_user = None;
    let mut last_assistant = None;
    visit_messages_in_sources(&sources, session_id, &mut |message| {
        if message.role == "user" {
            last_user = Some(message);
        } else {
            last_assistant = Some(message);
        }
        Ok(false)
    })?;
    Ok((last_user, last_assistant))
}

fn collect_kiro_sessions() -> Result<Vec<SessionSummary>, String> {
    let sources = kiro_sources()?;
    collect_kiro_sessions_in_sources(&sources)
}

fn collect_kiro_sessions_in_sources(sources: &KiroSources) -> Result<Vec<SessionSummary>, String> {
    let mut by_id: HashMap<String, SessionSummary> = HashMap::new();

    for sessions_root in &sources.sessions_roots {
        for summary in collect_kiro_sessions_in_roots(sessions_root)? {
            upsert_session(&mut by_id, summary);
        }
    }

    for ide_root in &sources.ide_roots {
        for summary in collect_ide_sessions(ide_root) {
            upsert_session(&mut by_id, summary);
        }
    }

    for db_path in &sources.sqlite_paths {
        for summary in collect_sqlite_sessions(db_path) {
            upsert_session(&mut by_id, summary);
        }
    }

    let mut sessions: Vec<SessionSummary> = by_id.into_values().collect();
    sessions.sort_by(|left, right| right.updated_at.cmp(&left.updated_at));
    Ok(sessions)
}

fn upsert_session(by_id: &mut HashMap<String, SessionSummary>, summary: SessionSummary) {
    match by_id.get(&summary.id) {
        Some(existing) if existing.updated_at > summary.updated_at => {}
        _ => {
            by_id.insert(summary.id.clone(), summary);
        }
    }
}

fn collect_kiro_sessions_in_roots(sessions_root: &Path) -> Result<Vec<SessionSummary>, String> {
    if !sessions_root.exists() {
        return Ok(Vec::new());
    }

    let mut by_id: HashMap<String, SessionSummary> = HashMap::new();

    let cli_root = sessions_root.join("cli");
    for summary in collect_legacy_cli_sessions(&cli_root)? {
        by_id.insert(summary.id.clone(), summary);
    }

    for summary in collect_v3_sessions(sessions_root, "terminal") {
        upsert_session(&mut by_id, summary);
    }

    let mut sessions: Vec<SessionSummary> = by_id.into_values().collect();
    sessions.sort_by(|left, right| right.updated_at.cmp(&left.updated_at));
    Ok(sessions)
}

fn collect_legacy_cli_sessions(root: &Path) -> Result<Vec<SessionSummary>, String> {
    if !root.exists() {
        return Ok(Vec::new());
    }

    let mut sessions = Vec::new();
    let mut seen_stems = std::collections::HashSet::new();
    let entries: Vec<PathBuf> = fs::read_dir(root)
        .map_err(|err| err.to_string())?
        .flatten()
        .map(|entry| entry.path())
        .collect();

    for path in &entries {
        if !path.is_file() || !has_ext_ignore_case(path, "json") {
            continue;
        }

        let fallback_id = path
            .file_stem()
            .and_then(|name| name.to_str())
            .unwrap_or_default()
            .to_string();
        if fallback_id.is_empty() {
            continue;
        }

        let fallback_updated_at = file_modified_ms(path);
        let Some(value) = read_json_file(path) else {
            continue;
        };

        if let Some(summary) = parse_kiro_summary(&value, &fallback_id, fallback_updated_at) {
            seen_stems.insert(fallback_id.to_ascii_lowercase());
            seen_stems.insert(summary.id.to_ascii_lowercase());
            sessions.push(summary);
        }
    }

    // Fallback: include standalone `.jsonl` transcripts in `sessions/cli/` even if
    // the companion `.json` metadata file is missing or unreadable.
    for path in &entries {
        if !path.is_file() || !has_ext_ignore_case(path, "jsonl") {
            continue;
        }
        let stem = path
            .file_stem()
            .and_then(|name| name.to_str())
            .unwrap_or_default()
            .trim()
            .to_string();
        if stem.is_empty() || seen_stems.contains(&stem.to_ascii_lowercase()) {
            continue;
        }
        let updated_at = file_modified_ms(path);
        let title = first_user_title_in_jsonl(path).unwrap_or_else(|| stem.clone());
        sessions.push(SessionSummary {
            id: stem,
            title,
            project_path: String::new(),
            model: None,
            started_at: updated_at,
            updated_at,
            message_count: None,
            tokens_used: None,
            platform_id: PLATFORM_ID.to_string(),
            source: Some("terminal".to_string()),
        });
    }

    Ok(sessions)
}

fn collect_v3_sessions(sessions_root: &Path, source: &str) -> Vec<SessionSummary> {
    let Ok(entries) = fs::read_dir(sessions_root) else {
        return Vec::new();
    };
    let mut sessions = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        if path.file_name().and_then(|n| n.to_str()) == Some("cli") {
            continue;
        }
        // 1-level layout: <root>/<session_id>/messages.jsonl
        if let Some(summary) = parse_v3_session_dir(&path, source) {
            sessions.push(summary);
            continue;
        }
        // 2-level layout: <root>/<workspace_hash>/<session_id>/messages.jsonl
        let Ok(children) = fs::read_dir(&path) else {
            continue;
        };
        for child in children.flatten() {
            let session_dir = child.path();
            if !session_dir.is_dir() {
                continue;
            }
            if let Some(summary) = parse_v3_session_dir(&session_dir, source) {
                sessions.push(summary);
            }
        }
    }
    sessions
}

fn parse_v3_session_dir(session_dir: &Path, source: &str) -> Option<SessionSummary> {
    let messages_path = session_dir.join("messages.jsonl");
    if !messages_path.is_file() {
        return None;
    }
    let dir_name = session_dir
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default()
        .trim()
        .to_string();
    if dir_name.is_empty() {
        return None;
    }

    let meta_value = ["session.json", "metadata.json"]
        .iter()
        .find_map(|name| read_json_file(&session_dir.join(name)))
        .unwrap_or(Value::Null);

    let fallback_updated_at = file_modified_ms(&messages_path);

    let id = ["session_id", "sessionId", "conversation_id", "conversationId", "id"]
        .iter()
        .find_map(|key| meta_value.get(*key).and_then(Value::as_str))
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
        .unwrap_or(dir_name);

    let meta_title = meta_value
        .get("title")
        .and_then(Value::as_str)
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty());

    let title = meta_title
        .or_else(|| first_user_title_in_jsonl(&messages_path))
        .unwrap_or_else(|| id.clone());

    let project_path = extract_project_path(&meta_value)
        .or_else(|| {
            session_dir
                .parent()
                .and_then(|p| p.file_name())
                .and_then(|n| n.to_str())
                .and_then(try_decode_workspace_hash)
        })
        .unwrap_or_default();

    let model = extract_model(&meta_value);
    let started_at = parse_value_timestamp_ms(
        meta_value
            .get("created_at")
            .or_else(|| meta_value.get("createdAt")),
    )
    .unwrap_or(fallback_updated_at);

    let updated_at = parse_value_timestamp_ms(
        meta_value
            .get("updated_at")
            .or_else(|| meta_value.get("updatedAt"))
            .or_else(|| meta_value.get("lastModifiedAt"))
            .or_else(|| meta_value.get("last_modified_at")),
    )
    .unwrap_or(fallback_updated_at);

    Some(SessionSummary {
        id,
        title,
        project_path,
        model,
        started_at,
        updated_at,
        message_count: None,
        tokens_used: None,
        platform_id: PLATFORM_ID.to_string(),
        source: Some(source.to_string()),
    })
}

fn collect_ide_sessions(ide_root: &Path) -> Vec<SessionSummary> {
    if !ide_root.exists() {
        return Vec::new();
    }

    let mut sessions = Vec::new();
    let ws_root = ide_root.join("workspace-sessions");
    if ws_root.is_dir() {
        collect_ide_workspace_buckets(&ws_root, &mut sessions);
    }
    collect_ide_workspace_buckets(ide_root, &mut sessions);
    sessions
}

fn collect_ide_workspace_buckets(root: &Path, out: &mut Vec<SessionSummary>) {
    let Ok(buckets) = fs::read_dir(root) else {
        return;
    };
    for bucket in buckets.flatten() {
        let bucket_path = bucket.path();
        if !bucket_path.is_dir() {
            continue;
        }
        let bucket_name = bucket_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("");
        if bucket_name == "workspace-sessions" {
            continue;
        }
        let decoded_ws = try_decode_workspace_hash(bucket_name);
        let Ok(children) = fs::read_dir(&bucket_path) else {
            continue;
        };
        for child in children.flatten() {
            let path = child.path();
            if path.is_dir() {
                if let Some(mut summary) = parse_v3_session_dir(&path, "ide") {
                    if summary.project_path.is_empty() {
                        summary.project_path = decoded_ws.clone().unwrap_or_default();
                    }
                    out.push(summary);
                }
                continue;
            }
            if !path.is_file() {
                continue;
            }
            if has_ext_ignore_case(&path, "json") {
                if let Some(summary) = parse_ide_json_session(&path, decoded_ws.as_deref()) {
                    out.push(summary);
                }
            } else if has_ext_ignore_case(&path, "jsonl") {
                if let Some(summary) = parse_ide_jsonl_session(&path, decoded_ws.as_deref()) {
                    out.push(summary);
                }
            }
        }
    }
}

fn parse_ide_json_session(path: &Path, fallback_ws: Option<&str>) -> Option<SessionSummary> {
    let stem = path.file_stem().and_then(|s| s.to_str())?.trim();
    if stem.is_empty()
        || matches!(
            stem.to_ascii_lowercase().as_str(),
            "sessions" | "index" | "metadata" | "settings"
        )
    {
        return None;
    }
    let value = read_json_file(path)?;
    if !value.is_object() {
        return None;
    }
    let messages = parse_kiro_history_messages(&value);
    if messages.is_empty() && value.get("history").is_none() && value.get("messages").is_none() {
        return None;
    }
    let fallback_updated_at = file_modified_ms(path);
    Some(build_structured_summary(
        &value,
        stem,
        fallback_ws.unwrap_or_default(),
        None,
        None,
        fallback_updated_at,
        &messages,
        "ide",
    ))
}

fn parse_ide_jsonl_session(path: &Path, fallback_ws: Option<&str>) -> Option<SessionSummary> {
    let id = path.file_stem().and_then(|s| s.to_str())?.trim().to_string();
    if id.is_empty() {
        return None;
    }
    let title = first_user_title_in_jsonl(path)?;
    let updated_at = file_modified_ms(path);
    Some(SessionSummary {
        id,
        title,
        project_path: fallback_ws.unwrap_or_default().to_string(),
        model: None,
        started_at: updated_at,
        updated_at,
        message_count: None,
        tokens_used: None,
        platform_id: PLATFORM_ID.to_string(),
        source: Some("ide".to_string()),
    })
}

fn collect_sqlite_sessions(db_path: &Path) -> Vec<SessionSummary> {
    if !db_path.is_file() {
        return Vec::new();
    }
    let fallback_updated_at = file_modified_ms(db_path);
    let Some(conn) = open_kiro_db_readonly(db_path) else {
        return Vec::new();
    };

    let mut sessions = Vec::new();

    if has_table(&conn, "conversations_v2") {
        let mut stmt = conn.prepare(
            "SELECT key, conversation_id, value, created_at, updated_at FROM conversations_v2",
        );
        if let Ok(ref mut stmt) = stmt {
            let rows = stmt.query_map([], |row| {
                let key: String = row.get(0)?;
                let conv_id: Option<String> = row.get(1).ok();
                let raw_value: String = row.get(2)?;
                let created_at = row.get::<_, rusqlite::types::Value>(3).ok();
                let updated_at = row.get::<_, rusqlite::types::Value>(4).ok();
                Ok((key, conv_id, raw_value, created_at, updated_at))
            });
            if let Ok(rows) = rows {
                for row in rows.flatten() {
                    let (key, conv_id, raw_value, created_at, updated_at) = row;
                    let Ok(value) = serde_json::from_str::<Value>(super::jsonl::strip_bom(&raw_value))
                    else {
                        continue;
                    };
                    let fallback_id = conv_id
                        .filter(|s| !s.trim().is_empty())
                        .unwrap_or_else(|| key.clone());
                    let messages = parse_kiro_history_messages(&value);
                    let created_ms = created_at.and_then(sqlite_value_to_ms);
                    let updated_ms = updated_at.and_then(sqlite_value_to_ms);
                    sessions.push(build_structured_summary(
                        &value,
                        &fallback_id,
                        &key,
                        created_ms,
                        updated_ms,
                        fallback_updated_at,
                        &messages,
                        "terminal",
                    ));
                }
            }
        }
    }

    if has_table(&conn, "conversations") {
        let mut stmt = conn.prepare("SELECT key, value FROM conversations");
        if let Ok(ref mut stmt) = stmt {
            let rows = stmt.query_map([], |row| {
                let key: String = row.get(0)?;
                let raw_value: String = row.get(1)?;
                Ok((key, raw_value))
            });
            if let Ok(rows) = rows {
                for row in rows.flatten() {
                    let (key, raw_value) = row;
                    let Ok(value) = serde_json::from_str::<Value>(super::jsonl::strip_bom(&raw_value))
                    else {
                        continue;
                    };
                    let messages = parse_kiro_history_messages(&value);
                    sessions.push(build_structured_summary(
                        &value,
                        &key,
                        &key,
                        None,
                        None,
                        fallback_updated_at,
                        &messages,
                        "terminal",
                    ));
                }
            }
        }
    }

    sessions
}

#[allow(clippy::too_many_arguments)]
fn build_structured_summary(
    value: &Value,
    fallback_id: &str,
    fallback_project_path: &str,
    row_created_at: Option<i64>,
    row_updated_at: Option<i64>,
    fallback_updated_at: i64,
    messages: &[SessionMessage],
    source: &str,
) -> SessionSummary {
    let id = [
        "conversation_id",
        "conversationId",
        "session_id",
        "sessionId",
        "id",
    ]
    .iter()
    .find_map(|key| value.get(*key).and_then(Value::as_str))
    .map(|v| v.trim().to_string())
    .filter(|v| !v.is_empty())
    .unwrap_or_else(|| fallback_id.to_string());

    let title = value
        .get("title")
        .and_then(Value::as_str)
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
        .or_else(|| {
            messages
                .iter()
                .find(|m| m.role == "user" && !m.content.trim().is_empty())
                .map(|m| truncate_chars(m.content.trim(), 80))
        })
        .unwrap_or_else(|| id.clone());

    let project_path = extract_project_path(value)
        .unwrap_or_else(|| fallback_project_path.trim().to_string());

    let model = extract_model(value);

    let first_msg_ts = messages.iter().map(|m| m.timestamp).find(|&t| t > 0);
    let last_msg_ts = messages.iter().rev().map(|m| m.timestamp).find(|&t| t > 0);

    let started_at = row_created_at
        .or_else(|| {
            parse_value_timestamp_ms(
                value
                    .get("created_at")
                    .or_else(|| value.get("createdAt")),
            )
        })
        .or(first_msg_ts)
        .unwrap_or(fallback_updated_at);

    let updated_at = row_updated_at
        .or_else(|| {
            parse_value_timestamp_ms(
                value
                    .get("updated_at")
                    .or_else(|| value.get("updatedAt")),
            )
        })
        .or(last_msg_ts)
        .unwrap_or(started_at.max(fallback_updated_at));

    SessionSummary {
        id,
        title,
        project_path,
        model,
        started_at,
        updated_at,
        message_count: (!messages.is_empty()).then(|| messages.len().min(u32::MAX as usize) as u32),
        tokens_used: None,
        platform_id: PLATFORM_ID.to_string(),
        source: Some(source.to_string()),
    }
}

fn open_kiro_db_readonly(path: &Path) -> Option<KiroDbHandle> {
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let readable = |conn: &Connection| {
        let _ = conn.busy_timeout(SQLITE_BUSY_TIMEOUT);
        conn.query_row("SELECT count(*) FROM sqlite_master", [], |_| Ok(())).is_ok()
    };
    if let Ok(conn) = Connection::open_with_flags(path, flags) {
        if readable(&conn) {
            return Some(KiroDbHandle { conn, _snapshot: None });
        }
    }

    // immutable=1 ignores the WAL, so a table can be visible while its newest
    // committed sessions are missing. Only use immutable for a stable base
    // with neither a WAL nor a rollback journal.
    let sidecar = |suffix: &str| {
        let mut name = path.as_os_str().to_os_string();
        name.push(suffix);
        PathBuf::from(name)
    };
    let wal = sidecar("-wal");
    let journal = sidecar("-journal");
    let stamp = |file: &Path| -> std::io::Result<_> {
        match fs::metadata(file) {
            Ok(meta) => Ok(Some((meta.len(), meta.modified()?))),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(err) => Err(err),
        }
    };
    let state = || Some((stamp(path).ok()??, stamp(&wal).ok()?, stamp(&journal).ok()?));
    for _ in 0..2 {
        let before = state()?;
        if before.1.is_none() && before.2.is_none() {
            if let Ok(conn) = Connection::open_with_flags(
                sqlite_immutable_uri(path), flags | OpenFlags::SQLITE_OPEN_URI,
            ) {
                if readable(&conn) && state()? == before {
                    return Some(KiroDbHandle { conn, _snapshot: None });
                }
            }
        }

        // Copy only committed-state inputs to a private directory. Let SQLite
        // rebuild its shared memory there instead of copying a live lock file.
        let snapshot = tempfile::Builder::new().prefix("agent-hub-kiro-").tempdir().ok()?;
        let copy = snapshot.path().join("data.sqlite3");
        fs::copy(path, &copy).ok()?;
        if before.1.is_some() {
            fs::copy(&wal, snapshot.path().join("data.sqlite3-wal")).ok()?;
        }
        if before.2.is_some() {
            fs::copy(&journal, snapshot.path().join("data.sqlite3-journal")).ok()?;
        }
        if state()? != before {
            continue;
        }
        // Recovery may need write access to the disposable snapshot only.
        let conn = Connection::open_with_flags(
            &copy, OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        ).ok()?;
        conn.pragma_update(None, "query_only", true).ok()?;
        if readable(&conn) {
            return Some(KiroDbHandle { conn, _snapshot: Some(snapshot) });
        }
    }
    None
}

fn sqlite_immutable_uri(path: &Path) -> String {
    let raw = path.to_string_lossy().replace('\\', "/");
    let mut encoded = String::with_capacity(raw.len() + 32);
    encoded.push_str("file:");
    if !raw.starts_with('/') {
        // Windows absolute path C:/... requires file:///C:/...
        encoded.push_str("///");
    }
    for ch in raw.chars() {
        match ch {
            '%' => encoded.push_str("%25"),
            '?' => encoded.push_str("%3F"),
            '#' => encoded.push_str("%23"),
            ' ' => encoded.push_str("%20"),
            _ => encoded.push(ch),
        }
    }
    encoded.push_str("?mode=ro&immutable=1");
    encoded
}

fn has_table(conn: &Connection, table_name: &str) -> bool {
    conn.query_row(
        "SELECT 1 FROM sqlite_master WHERE type='table' AND name = ?1",
        [table_name],
        |_| Ok(()),
    )
    .is_ok()
}

fn sqlite_value_to_ms(val: rusqlite::types::Value) -> Option<i64> {
    match val {
        rusqlite::types::Value::Integer(n) => {
            let ms = normalize_epoch_millis(n);
            (ms > 0).then_some(ms)
        }
        rusqlite::types::Value::Real(n) if n.is_finite() => {
            let ms = normalize_epoch_millis(n as i64);
            (ms > 0).then_some(ms)
        }
        rusqlite::types::Value::Text(s) => s
            .trim()
            .parse::<i64>()
            .ok()
            .map(normalize_epoch_millis)
            .filter(|&ms| ms > 0)
            .or_else(|| parse_rfc3339_to_ms(s.trim())),
        _ => None,
    }
}

fn extract_project_path(value: &Value) -> Option<String> {
    ["cwd", "workspace", "workspacePath", "directory"]
        .iter()
        .find_map(|key| value.get(*key).and_then(Value::as_str))
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .or_else(|| {
            ["workspacePaths", "rootPaths"]
                .iter()
                .find_map(|key| {
                    value
                        .get(*key)
                        .and_then(Value::as_array)
                        .and_then(|arr| arr.iter().find_map(Value::as_str))
                })
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToOwned::to_owned)
        })
}

fn extract_model(value: &Value) -> Option<String> {
    value
        .get("session_state")
        .and_then(|v| v.get("rts_model_state"))
        .and_then(|v| v.get("model_info"))
        .and_then(|v| v.get("model_id"))
        .or_else(|| value.get("model"))
        .or_else(|| value.get("modelId"))
        .or_else(|| value.get("model_id"))
        .and_then(Value::as_str)
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

fn try_decode_workspace_hash(name: &str) -> Option<String> {
    let trimmed = name.trim();
    if trimmed.len() < 4 || !trimmed.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'-' | b'_' | b'=')) {
        return None;
    }
    let decoded = base64::engine::general_purpose::STANDARD_NO_PAD
        .decode(trimmed.trim_end_matches('='))
        .or_else(|_| base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(trimmed.trim_end_matches('=')))
        .ok()?;
    let path = String::from_utf8(decoded).ok()?;
    let path = path.trim();
    let is_unix_abs = path.starts_with('/') && path.len() > 1;
    let b = path.as_bytes();
    let is_win_abs = b.len() >= 3
        && b[0].is_ascii_alphabetic()
        && b[1] == b':'
        && (b[2] == b'\\' || b[2] == b'/');
    (is_unix_abs || is_win_abs).then(|| path.to_string())
}

fn first_user_title_in_jsonl(path: &Path) -> Option<String> {
    let file = fs::File::open(path).ok()?;
    let mut reader = BufReader::new(file);
    let mut buf = Vec::new();
    for _ in 0..50 {
        buf.clear();
        let read = reader.read_until(b'\n', &mut buf).ok()?;
        if read == 0 {
            break;
        }
        let raw = String::from_utf8_lossy(&buf);
        let line = super::jsonl::strip_bom(raw.trim_end_matches(['\r', '\n']));
        let Ok(value) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        let Some(msg) = parse_kiro_message_line(&value) else {
            continue;
        };
        if msg.role == "user" {
            let trimmed = msg.content.trim();
            if !trimmed.is_empty() {
                return Some(truncate_chars(trimmed, 80));
            }
        }
    }
    None
}

fn truncate_chars(text: &str, max_chars: usize) -> String {
    let mut truncated: String = text.chars().take(max_chars).collect();
    if text.chars().count() > max_chars {
        truncated.push_str("...");
    }
    truncated
}

fn parse_value_timestamp_ms(value: Option<&Value>) -> Option<i64> {
    let val = value?;
    if let Some(num) = val.as_i64() {
        let ms = normalize_epoch_millis(num);
        return (ms > 0).then_some(ms);
    }
    val.as_str().and_then(|s| {
        s.trim()
            .parse::<i64>()
            .ok()
            .map(normalize_epoch_millis)
            .filter(|&ms| ms > 0)
            .or_else(|| parse_rfc3339_to_ms(s.trim()))
    })
}

fn parse_kiro_summary(
    value: &Value,
    fallback_id: &str,
    fallback_updated_at: i64,
) -> Option<SessionSummary> {
    let id = value
        .get("session_id")
        .or_else(|| value.get("sessionId"))
        .and_then(|v| v.as_str())
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| fallback_id.to_string());

    if id.is_empty() {
        return None;
    }

    let title = value
        .get("title")
        .and_then(|v| v.as_str())
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| id.clone());

    let project_path = extract_project_path(value).unwrap_or_default();
    let model = extract_model(value);

    let started_at = parse_value_timestamp_ms(
        value
            .get("created_at")
            .or_else(|| value.get("createdAt")),
    )
    .unwrap_or(fallback_updated_at);

    let updated_at = parse_value_timestamp_ms(
        value
            .get("updated_at")
            .or_else(|| value.get("updatedAt")),
    )
    .unwrap_or(fallback_updated_at);

    Some(SessionSummary {
        id,
        title,
        project_path,
        model,
        started_at,
        updated_at,
        message_count: None,
        tokens_used: None,
        platform_id: PLATFORM_ID.to_string(),
        source: Some("terminal".to_string()),
    })
}

fn find_kiro_session_jsonl_in(sessions_root: &Path, session_id: &str) -> Result<PathBuf, String> {
    if !sessions_root.exists() {
        return Err("Kiro session directory not found: ~/.kiro/sessions".to_string());
    }

    if let Some(v3_dir) = find_v3_session_dir(sessions_root, session_id) {
        let messages = v3_dir.join("messages.jsonl");
        if messages.is_file() {
            return Ok(messages);
        }
    }

    let cli_root = sessions_root.join("cli");
    if cli_root.exists() {
        let direct = cli_root.join(format!("{}.jsonl", session_id));
        if direct.is_file() {
            return Ok(direct);
        }

        if let Ok(entries) = fs::read_dir(&cli_root) {
            for entry in entries.flatten() {
                let path = entry.path();
                if !path.is_file() || !has_ext_ignore_case(&path, "jsonl") {
                    continue;
                }
                if path.file_stem().and_then(|value| value.to_str()) == Some(session_id) {
                    return Ok(path);
                }
            }
        }
    }

    Err(format!(
        "Kiro session jsonl not found for id: {}",
        session_id
    ))
}

fn find_v3_session_dir(sessions_root: &Path, session_id: &str) -> Option<PathBuf> {
    let entries = fs::read_dir(sessions_root).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() || path.file_name().and_then(|n| n.to_str()) == Some("cli") {
            continue;
        }
        // Check 1-level layout first: <root>/<session_id>/messages.jsonl
        if path.join("messages.jsonl").is_file() {
            if matches_v3_session_dir(&path, session_id) {
                return Some(path);
            }
            continue;
        }
        // Check 2-level layout: <root>/<bucket>/<session_id>/messages.jsonl
        let Ok(children) = fs::read_dir(&path) else {
            continue;
        };
        for child in children.flatten() {
            let dir = child.path();
            if !dir.is_dir() || !dir.join("messages.jsonl").is_file() {
                continue;
            }
            if matches_v3_session_dir(&dir, session_id) {
                return Some(dir);
            }
        }
    }
    None
}

fn matches_v3_session_dir(dir: &Path, session_id: &str) -> bool {
    if dir.file_name().and_then(|n| n.to_str()) == Some(session_id) {
        return true;
    }
    parse_v3_session_dir(dir, "terminal")
        .is_some_and(|summary| summary.id == session_id)
}

enum IdeSessionArtifact {
    Dir(PathBuf),
    Jsonl(PathBuf),
    Json(PathBuf),
}

fn find_ide_session(ide_root: &Path, session_id: &str) -> Option<IdeSessionArtifact> {
    let roots = [ide_root.join("workspace-sessions"), ide_root.to_path_buf()];
    for root in roots {
        let Ok(buckets) = fs::read_dir(&root) else {
            continue;
        };
        for bucket in buckets.flatten() {
            let bucket_path = bucket.path();
            if !bucket_path.is_dir()
                || bucket_path.file_name().and_then(|n| n.to_str()) == Some("workspace-sessions")
            {
                continue;
            }
            let Ok(children) = fs::read_dir(&bucket_path) else {
                continue;
            };
            for child in children.flatten() {
                let path = child.path();
                if path.is_dir() && path.join("messages.jsonl").is_file() {
                    if matches_v3_session_dir(&path, session_id) {
                        return Some(IdeSessionArtifact::Dir(path));
                    }
                } else if path.is_file() && has_ext_ignore_case(&path, "jsonl") {
                    if path.file_stem().and_then(|s| s.to_str()) == Some(session_id) {
                        return Some(IdeSessionArtifact::Jsonl(path));
                    }
                } else if path.is_file() && has_ext_ignore_case(&path, "json") {
                    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
                    if stem == session_id {
                        return Some(IdeSessionArtifact::Json(path));
                    }
                    if let Some(val) = read_json_file(&path) {
                        let id_match = [
                            "conversation_id",
                            "conversationId",
                            "session_id",
                            "sessionId",
                            "id",
                        ]
                        .iter()
                        .any(|k| val.get(*k).and_then(Value::as_str) == Some(session_id));
                        if id_match {
                            return Some(IdeSessionArtifact::Json(path));
                        }
                    }
                }
            }
        }
    }
    None
}

fn delete_kiro_session_in_sources(sources: &KiroSources, session_id: &str) -> Result<(), String> {
    let mut deleted = false;

    for sessions_root in &sources.sessions_roots {
        if sessions_root.exists()
            && delete_kiro_session_in_roots(sessions_root, session_id).is_ok()
        {
            deleted = true;
        }
    }

    for ide_root in &sources.ide_roots {
        if let Some(artifact) = find_ide_session(ide_root, session_id) {
            match artifact {
                IdeSessionArtifact::Dir(dir) => {
                    fs::remove_dir_all(&dir).map_err(|err| {
                        format!(
                            "Failed to delete Kiro IDE session directory {}: {}",
                            dir.display(),
                            err
                        )
                    })?;
                    deleted = true;
                }
                IdeSessionArtifact::Jsonl(path) | IdeSessionArtifact::Json(path) => {
                    fs::remove_file(&path).map_err(|err| {
                        format!(
                            "Failed to delete Kiro IDE session file {}: {}",
                            path.display(),
                            err
                        )
                    })?;
                    deleted = true;
                }
            }
        }
    }

    for db_path in &sources.sqlite_paths {
        if db_path.is_file() && delete_kiro_session_in_sqlite(db_path, session_id)? {
            deleted = true;
        }
    }

    if deleted {
        Ok(())
    } else {
        Err(format!("Kiro session not found: {}", session_id))
    }
}

fn delete_kiro_session_in_sqlite(db_path: &Path, session_id: &str) -> Result<bool, String> {
    let conn = Connection::open_with_flags(
        db_path,
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|err| format!("Failed to open Kiro database {}: {}", db_path.display(), err))?;
    let _ = conn.busy_timeout(SQLITE_BUSY_TIMEOUT);
    let mut affected = 0usize;

    if has_table(&conn, "conversations_v2") {
        let mut keys_to_delete: Vec<(String, Option<String>)> = Vec::new();
        if let Ok(mut stmt) = conn.prepare("SELECT key, conversation_id, value FROM conversations_v2") {
            if let Ok(rows) = stmt.query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, Option<String>>(1).ok().flatten(),
                    row.get::<_, String>(2)?,
                ))
            }) {
                for (key, conv_id, raw_value) in rows.flatten() {
                    let matched = conv_id.as_deref() == Some(session_id)
                        || key == session_id
                        || serde_json::from_str::<Value>(super::jsonl::strip_bom(&raw_value))
                            .ok()
                            .is_some_and(|v| value_matches_session_id(&v, session_id));
                    if matched {
                        keys_to_delete.push((key, conv_id));
                    }
                }
            }
        }
        for (key, conv_id) in keys_to_delete {
            let n = if let Some(cid) = conv_id {
                conn.execute(
                    "DELETE FROM conversations_v2 WHERE key = ?1 AND conversation_id = ?2",
                    rusqlite::params![key, cid],
                )
            } else {
                conn.execute("DELETE FROM conversations_v2 WHERE key = ?1", [key])
            }
            .map_err(|err| format!("Failed to delete Kiro session from sqlite: {}", err))?;
            affected += n;
        }
    }

    if has_table(&conn, "conversations") {
        let mut keys_to_delete = Vec::new();
        if let Ok(mut stmt) = conn.prepare("SELECT key, value FROM conversations") {
            if let Ok(rows) = stmt.query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            }) {
                for (key, raw_value) in rows.flatten() {
                    let matched = key == session_id
                        || serde_json::from_str::<Value>(super::jsonl::strip_bom(&raw_value))
                            .ok()
                            .is_some_and(|v| value_matches_session_id(&v, session_id));
                    if matched {
                        keys_to_delete.push(key);
                    }
                }
            }
        }
        for key in keys_to_delete {
            let n = conn
                .execute("DELETE FROM conversations WHERE key = ?1", [key])
                .map_err(|err| format!("Failed to delete Kiro session from sqlite: {}", err))?;
            affected += n;
        }
    }

    Ok(affected > 0)
}

fn delete_kiro_session_in_roots(sessions_root: &Path, session_id: &str) -> Result<(), String> {
    if !sessions_root.exists() {
        return Err("Kiro session directory not found: ~/.kiro/sessions".to_string());
    }

    let mut deleted = false;
    if let Some(v3_dir) = find_v3_session_dir(sessions_root, session_id) {
        fs::remove_dir_all(&v3_dir).map_err(|err| {
            format!(
                "Failed to delete Kiro session directory {}: {}",
                v3_dir.display(),
                err
            )
        })?;
        deleted = true;
    }

    let cli_root = sessions_root.join("cli");
    if cli_root.exists() && delete_kiro_session_in_dir(&cli_root, session_id).is_ok() {
        deleted = true;
    }

    if deleted {
        Ok(())
    } else {
        Err(format!("Kiro session not found: {}", session_id))
    }
}

fn delete_kiro_session_in_dir(root: &Path, session_id: &str) -> Result<(), String> {
    if !root.exists() {
        return Err("Kiro session directory not found: ~/.kiro/sessions/cli".to_string());
    }

    let stem = find_kiro_session_stem(root, session_id)?
        .ok_or_else(|| format!("Kiro session not found: {}", session_id))?;

    for ext in ["json", "jsonl", "lock", "history"] {
        let path = root.join(format!("{}.{}", stem, ext));
        if !path.exists() {
            continue;
        }
        fs::remove_file(&path).map_err(|err| {
            format!(
                "Failed to delete Kiro session artifact {}: {}",
                path.display(),
                err
            )
        })?;
    }
    let session_dir = root.join(&stem);
    if session_dir.is_dir() {
        fs::remove_dir_all(&session_dir).map_err(|err| {
            format!(
                "Failed to delete Kiro session directory {}: {}",
                session_dir.display(),
                err
            )
        })?;
    }
    Ok(())
}

fn find_kiro_session_stem(root: &Path, session_id: &str) -> Result<Option<String>, String> {
    if root.join(format!("{}.json", session_id)).exists()
        || root.join(format!("{}.jsonl", session_id)).exists()
    {
        return Ok(Some(session_id.to_string()));
    }

    let entries = fs::read_dir(root).map_err(|err| err.to_string())?;
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() || !has_ext_ignore_case(&path, "json") {
            continue;
        }
        let fallback_id = match path.file_stem().and_then(|name| name.to_str()) {
            Some(value) if !value.is_empty() => value.to_string(),
            _ => continue,
        };
        let Some(value) = read_json_file(&path) else {
            continue;
        };
        let Some(summary) = parse_kiro_summary(&value, &fallback_id, 0) else {
            continue;
        };
        if summary.id == session_id {
            return Ok(Some(fallback_id));
        }
    }
    Ok(None)
}

#[cfg(test)]
fn read_kiro_messages_from_jsonl(
    path: &Path,
    offset: usize,
    limit: usize,
) -> Result<Vec<SessionMessage>, String> {
    super::jsonl::page(offset, limit, |emit| visit_file(path, emit))
}

pub(super) fn visit_messages(
    session_id: &str,
    emit: &mut super::jsonl::Visitor<'_>,
) -> Result<(), String> {
    let sources = kiro_sources()?;
    visit_messages_in_sources(&sources, session_id, emit)
}

fn visit_messages_in_sources(
    sources: &KiroSources,
    session_id: &str,
    emit: &mut super::jsonl::Visitor<'_>,
) -> Result<(), String> {
    for sessions_root in &sources.sessions_roots {
        if let Ok(path) = find_kiro_session_jsonl_in(sessions_root, session_id) {
            return visit_file(&path, emit);
        }
    }

    for ide_root in &sources.ide_roots {
        if let Some(artifact) = find_ide_session(ide_root, session_id) {
            return match artifact {
                IdeSessionArtifact::Dir(dir) => visit_file(&dir.join("messages.jsonl"), emit),
                IdeSessionArtifact::Jsonl(path) => visit_file(&path, emit),
                IdeSessionArtifact::Json(path) => {
                    let value = read_json_file(&path)
                        .ok_or_else(|| format!("Failed to parse Kiro IDE session: {}", path.display()))?;
                    emit_history_messages(&value, emit)
                }
            };
        }
    }

    for db_path in &sources.sqlite_paths {
        if let Some(value) = find_sqlite_session_value(db_path, session_id) {
            return emit_history_messages(&value, emit);
        }
    }

    Err(format!("Kiro session not found: {}", session_id))
}

fn find_sqlite_session_value(db_path: &Path, session_id: &str) -> Option<Value> {
    if !db_path.is_file() {
        return None;
    }
    let conn = open_kiro_db_readonly(db_path)?;

    if has_table(&conn, "conversations_v2") {
        if let Ok(mut stmt) =
            conn.prepare("SELECT key, conversation_id, value FROM conversations_v2")
        {
            if let Ok(rows) = stmt.query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, Option<String>>(1).ok().flatten(),
                    row.get::<_, String>(2)?,
                ))
            }) {
                for (key, conv_id, raw_value) in rows.flatten() {
                    let Ok(value) = serde_json::from_str::<Value>(super::jsonl::strip_bom(&raw_value))
                    else {
                        continue;
                    };
                    if conv_id.as_deref() == Some(session_id)
                        || key == session_id
                        || value_matches_session_id(&value, session_id)
                    {
                        return Some(value);
                    }
                }
            }
        }
    }

    if has_table(&conn, "conversations") {
        if let Ok(mut stmt) = conn.prepare("SELECT key, value FROM conversations") {
            if let Ok(rows) = stmt.query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            }) {
                for (key, raw_value) in rows.flatten() {
                    let Ok(value) = serde_json::from_str::<Value>(super::jsonl::strip_bom(&raw_value))
                    else {
                        continue;
                    };
                    if key == session_id || value_matches_session_id(&value, session_id) {
                        return Some(value);
                    }
                }
            }
        }
    }

    None
}

fn value_matches_session_id(value: &Value, session_id: &str) -> bool {
    [
        "conversation_id",
        "conversationId",
        "session_id",
        "sessionId",
        "id",
    ]
    .iter()
    .any(|k| value.get(*k).and_then(Value::as_str) == Some(session_id))
}

fn emit_history_messages(
    value: &Value,
    emit: &mut super::jsonl::Visitor<'_>,
) -> Result<(), String> {
    for msg in parse_kiro_history_messages(value) {
        if emit(msg)? {
            break;
        }
    }
    Ok(())
}

fn parse_kiro_history_messages(value: &Value) -> Vec<SessionMessage> {
    let entries = value
        .get("history")
        .or_else(|| value.get("messages"))
        .or_else(|| value.get("chat"))
        .and_then(Value::as_array);
    let Some(entries) = entries else {
        return Vec::new();
    };

    let mut out = Vec::new();
    for entry in entries {
        match entry {
            Value::Array(pair) => {
                for item in pair {
                    push_turn_or_message(item, None, &mut out);
                }
            }
            Value::Object(_) => {
                let ts_hint = parse_value_timestamp_ms(
                    entry
                        .get("timestamp")
                        .or_else(|| entry.get("created_at"))
                        .or_else(|| {
                            entry
                                .get("user_turn_metadata")
                                .and_then(|m| m.get("timestamp"))
                        })
                        .or_else(|| {
                            entry
                                .get("request_metadata")
                                .and_then(|m| m.get("request_start_timestamp_ms"))
                        }),
                )
                .unwrap_or(0);
                if entry.get("user").is_some() || entry.get("assistant").is_some() {
                    if let Some(user_val) = entry.get("user") {
                        let u_ts = parse_value_timestamp_ms(
                            user_val
                                .get("timestamp")
                                .or_else(|| user_val.get("created_at")),
                        )
                        .unwrap_or(ts_hint);
                        if let Some((text, thinking)) = extract_kiro_any_content(user_val) {
                            out.push(
                                SessionMessage::new("user", text, u_ts).with_thinking(thinking),
                            );
                        }
                    }
                    if let Some(asst_val) = entry.get("assistant") {
                        let a_ts = parse_value_timestamp_ms(
                            asst_val
                                .get("timestamp")
                                .or_else(|| asst_val.get("created_at"))
                                .or_else(|| {
                                    entry
                                        .get("request_metadata")
                                        .and_then(|m| m.get("stream_end_timestamp_ms"))
                                }),
                        )
                        .unwrap_or(ts_hint);
                        if let Some((text, thinking)) = extract_kiro_any_content(asst_val) {
                            out.push(
                                SessionMessage::new("assistant", text, a_ts)
                                    .with_thinking(thinking),
                            );
                        }
                    }
                } else {
                    push_turn_or_message(entry, Some(ts_hint), &mut out);
                }
            }
            _ => {}
        }
    }
    out
}

fn push_turn_or_message(item: &Value, ts_hint: Option<i64>, out: &mut Vec<SessionMessage>) {
    if let Some(mut msg) = parse_kiro_message_line(item) {
        if msg.timestamp == 0 {
            if let Some(ts) = ts_hint {
                msg.timestamp = ts;
            }
        }
        out.push(msg);
        return;
    }
    if let Some(inner_msg) = item.get("message") {
        if let Some(mut msg) = parse_kiro_message_line(inner_msg) {
            if msg.timestamp == 0 {
                if let Some(ts) = ts_hint {
                    msg.timestamp = ts;
                }
            }
            out.push(msg);
            return;
        }
    }
    if let Some(prompt) = item.get("Prompt").or_else(|| item.get("CancelledToolUses")) {
        if let Some((text, thinking)) = extract_kiro_any_content(prompt) {
            out.push(
                SessionMessage::new("user", text, ts_hint.unwrap_or(0)).with_thinking(thinking),
            );
        }
    } else if let Some(resp) = item.get("Response").or_else(|| item.get("ToolUse")) {
        if let Some((text, thinking)) = extract_kiro_any_content(resp) {
            out.push(
                SessionMessage::new("assistant", text, ts_hint.unwrap_or(0))
                    .with_thinking(thinking),
            );
        }
    }
}

fn extract_kiro_any_content(val: &Value) -> Option<(String, Option<String>)> {
    if let Some(s) = val.as_str() {
        let trimmed = s.trim();
        return (!trimmed.is_empty()).then(|| (trimmed.to_string(), None));
    }
    for key in ["Prompt", "Response", "ToolUse", "CancelledToolUses"] {
        if let Some(inner) = val.get(key) {
            if let Some(res) = extract_kiro_any_content(inner) {
                return Some(res);
            }
        }
    }
    if let Some(prompt_text) = val.get("prompt").and_then(Value::as_str) {
        let trimmed = prompt_text.trim();
        if !trimmed.is_empty() {
            return Some((trimmed.to_string(), None));
        }
    }
    if let Some(content) = val.get("content") {
        if let Some(res) = extract_kiro_any_content(content) {
            return Some(res);
        }
        if let Some(res) = extract_v3_text_and_thinking(content) {
            return Some(res);
        }
    }
    if let Some(value_str) = val.get("value").and_then(Value::as_str) {
        let trimmed = value_str.trim();
        if !trimmed.is_empty() {
            return Some((trimmed.to_string(), None));
        }
    }
    if let Some(text) = val.get("text").and_then(Value::as_str) {
        let trimmed = text.trim();
        if !trimmed.is_empty() {
            return Some((trimmed.to_string(), None));
        }
    }
    if val.is_array() {
        return extract_v3_text_and_thinking(val);
    }
    None
}

/// Stream a Kiro JSONL transcript while coalescing thinking-only assistant
/// records (such as Kiro v3 `operationType: "Reasoning"`) onto the next
/// visible assistant reply, matching the Claude Code adapter's behavior.
fn visit_file(path: &Path, emit: &mut super::jsonl::Visitor<'_>) -> Result<(), String> {
    let file = fs::File::open(path).map_err(|e| e.to_string())?;
    let mut reader = BufReader::new(file);
    let mut buf = Vec::new();
    let mut pending_thinking = String::new();
    let mut pending_ts = 0i64;

    loop {
        buf.clear();
        let read = reader.read_until(b'\n', &mut buf).map_err(|e| e.to_string())?;
        if read == 0 {
            break;
        }
        let raw_line = String::from_utf8_lossy(&buf);
        let line = super::jsonl::strip_bom(raw_line.trim_end_matches(['\r', '\n']));
        let Ok(value) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        let Some(message) = parse_kiro_message_line(&value) else {
            continue;
        };

        if message.role == "assistant" && message.content.trim().is_empty() {
            if let Some(thinking) = message.thinking.as_deref() {
                if pending_thinking.is_empty() {
                    pending_ts = message.timestamp;
                }
                push_pending_thinking(&mut pending_thinking, thinking);
            }
            continue;
        }
        if message.role == "assistant" {
            let mut merged = message;
            if let Some(pending_text) = take_pending_thinking(&mut pending_thinking) {
                merged.thinking = Some(match merged.thinking.take() {
                    Some(existing) => format!("{pending_text}\n{existing}"),
                    None => pending_text,
                });
            }
            if emit(merged)? {
                return Ok(());
            }
            continue;
        }
        if let Some(thinking) = take_pending_thinking(&mut pending_thinking) {
            if emit(SessionMessage::new("assistant", "", pending_ts).with_thinking(Some(thinking)))?
            {
                return Ok(());
            }
        }
        if emit(message)? {
            return Ok(());
        }
    }

    if let Some(thinking) = take_pending_thinking(&mut pending_thinking) {
        let _ = emit(
            SessionMessage::new("assistant", "", pending_ts).with_thinking(Some(thinking)),
        )?;
    }
    Ok(())
}

fn parse_kiro_payload_event(value: &Value, payload: &Value) -> Option<SessionMessage> {
    let kind = payload
        .get("type")
        .or_else(|| payload.get("role"))
        .and_then(Value::as_str)?;
    let timestamp = parse_value_timestamp_ms(
        value
            .get("timestamp")
            .or_else(|| payload.get("timestamp"))
            .or_else(|| value.get("created_at"))
            .or_else(|| value.get("createdAt"))
            .or_else(|| payload.get("created_at"))
            .or_else(|| payload.get("createdAt")),
    )
    .unwrap_or(0);

    match kind {
        "user" | "human" | "Prompt" => {
            // Skip synthetic context injections written by the Kiro v3 engine.
            if payload.get("syntheticUserMessageReason").is_some() {
                return None;
            }
            let content_val = payload
                .get("content")
                .or_else(|| payload.get("message").and_then(|m| m.get("content")))
                .or_else(|| payload.get("text"))?;
            let (content, thinking) = extract_v3_text_and_thinking(content_val)
                .or_else(|| extract_kiro_any_content(content_val))?;
            Some(SessionMessage::new("user", content, timestamp).with_thinking(thinking))
        }
        "assistant" | "model" | "Response" | "AssistantMessage" => {
            let op_type = payload
                .get("operationType")
                .or_else(|| payload.get("operation_type"))
                .and_then(Value::as_str);
            if matches!(op_type, Some("Summary")) {
                return None;
            }
            let content_val = payload
                .get("content")
                .or_else(|| payload.get("message").and_then(|m| m.get("content")))
                .or_else(|| payload.get("text"))?;
            let (text, nested_thinking) = extract_v3_text_and_thinking(content_val)
                .or_else(|| extract_kiro_any_content(content_val))?;

            if matches!(op_type, Some("Reasoning")) {
                let thought = if !text.is_empty() {
                    text
                } else {
                    nested_thinking.unwrap_or_default()
                };
                let trimmed = thought.trim();
                // Kiro v3 writes `"..."` as a placeholder when reasoning was not retained.
                if trimmed.is_empty() || trimmed == "..." {
                    return None;
                }
                return Some(
                    SessionMessage::new("assistant", "", timestamp)
                        .with_thinking(Some(trimmed.to_string())),
                );
            }

            Some(SessionMessage::new("assistant", text, timestamp).with_thinking(nested_thinking))
        }
        _ => None,
    }
}

fn parse_kiro_message_line(value: &Value) -> Option<SessionMessage> {
    // Kiro CLI v3 & IDE 1.x event-sourced messages.jsonl:
    // { id, timestamp, payload: { type: "user" | "assistant", content, operationType: "Say" | "Reasoning", ... } }
    if let Some(payload) = value.get("payload").filter(|v| v.is_object()) {
        return parse_kiro_payload_event(value, payload);
    }

    // Legacy v2 CLI format: {kind: "Prompt" | "AssistantMessage" | "Response", data: {content, meta: {timestamp}}}
    if let Some(kind) = value.get("kind").and_then(|v| v.as_str()) {
        let role = match kind {
            "Prompt" => "user",
            "AssistantMessage" | "Response" => "assistant",
            _ => return None,
        };
        let content_val = value.get("data")?.get("content")?;
        let (content, thinking) = extract_kiro_text_content(content_val)
            .map(|t| (t, None))
            .or_else(|| extract_v3_text_and_thinking(content_val))?;
        let timestamp = parse_value_timestamp_ms(
            value
                .get("data")
                .and_then(|v| v.get("meta"))
                .and_then(|v| v.get("timestamp"))
                .or_else(|| value.get("timestamp")),
        )
        .unwrap_or(0);
        return Some(SessionMessage::new(role, content, timestamp).with_thinking(thinking));
    }

    // Flat v3 messages.jsonl / IDE JSON: {role | type: "user" | "assistant", content | message.content, timestamp}
    let role_raw = value
        .get("role")
        .or_else(|| value.get("type"))
        .and_then(|v| v.as_str())?;
    let role = match role_raw {
        "user" | "human" | "Prompt" => "user",
        "assistant" | "model" | "Response" | "AssistantMessage" => "assistant",
        _ => return None,
    };

    let content_val = value
        .get("message")
        .and_then(|m| m.get("content"))
        .or_else(|| value.get("content"))
        .or_else(|| value.get("data").and_then(|d| d.get("content")))?;

    let (content, thinking) = extract_v3_text_and_thinking(content_val)?;
    let timestamp = parse_value_timestamp_ms(
        value
            .get("timestamp")
            .or_else(|| value.get("created_at"))
            .or_else(|| value.get("createdAt")),
    )
    .unwrap_or(0);

    Some(SessionMessage::new(role, content, timestamp).with_thinking(thinking))
}

fn extract_v3_text_and_thinking(content: &Value) -> Option<(String, Option<String>)> {
    if let Some(s) = content.as_str() {
        let trimmed = s.trim();
        if trimmed.is_empty() {
            return None;
        }
        return Some((trimmed.to_string(), None));
    }
    let Value::Array(items) = content else {
        return None;
    };
    let mut parts = Vec::new();
    let mut thoughts = Vec::new();
    for item in items {
        let kind = item
            .get("type")
            .or_else(|| item.get("kind"))
            .and_then(|v| v.as_str());
        if kind == Some("thinking") || kind == Some("reasoning") {
            if let Some(t) = item
                .get("thinking")
                .or_else(|| item.get("text"))
                .or_else(|| item.get("data"))
                .or_else(|| item.get("value"))
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                thoughts.push(t.to_string());
            }
            continue;
        }
        if matches!(
            kind,
            Some("tool_use" | "tool_result" | "toolUse" | "toolResult")
        ) {
            continue;
        }
        if let Some(t) = item
            .get("text")
            .or_else(|| item.get("data"))
            .or_else(|| item.get("value"))
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            parts.push(t.to_string());
        }
    }
    if parts.is_empty() && thoughts.is_empty() {
        return None;
    }
    let thinking = (!thoughts.is_empty()).then(|| thoughts.join("\n"));
    Some((parts.join("\n"), thinking))
}

fn extract_kiro_text_content(content: &Value) -> Option<String> {
    let Value::Array(items) = content else {
        return None;
    };

    let mut parts = Vec::new();
    for item in items {
        if item.get("kind").and_then(|v| v.as_str()) != Some("text") {
            continue;
        }
        let Some(text) = item.get("data").and_then(|v| v.as_str()) else {
            continue;
        };
        let trimmed = text.trim();
        if !trimmed.is_empty() {
            parts.push(trimmed.to_string());
        }
    }

    if parts.is_empty() {
        None
    } else {
        Some(parts.join("\n"))
    }
}

fn normalize_epoch_millis(value: i64) -> i64 {
    if value <= 0 {
        return 0;
    }
    if value < 100_000_000_000 {
        value.saturating_mul(1000)
    } else {
        value
    }
}

fn parse_rfc3339_to_ms(value: &str) -> Option<i64> {
    chrono::DateTime::parse_from_rfc3339(value)
        .ok()
        .map(|dt| dt.timestamp_millis())
}

fn system_time_to_ms(time: std::time::SystemTime) -> Option<i64> {
    time.duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|duration| i64::try_from(duration.as_millis()).ok())
}

fn file_modified_ms(path: &Path) -> i64 {
    fs::metadata(path)
        .ok()
        .and_then(|meta| meta.modified().ok())
        .and_then(system_time_to_ms)
        .unwrap_or(0)
}

fn has_ext_ignore_case(path: &Path, expected: &str) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case(expected))
}

fn read_json_file(path: &Path) -> Option<Value> {
    let bytes = fs::read(path).ok()?;
    let raw = String::from_utf8_lossy(&bytes);
    serde_json::from_str::<Value>(super::jsonl::strip_bom(&raw)).ok()
}

fn kiro_sources() -> Result<KiroSources, String> {
    let homes = crate::paths::home_dir_candidates();
    if homes.is_empty() {
        return Err("Unable to resolve HOME directory".to_string());
    }

    let mut sessions_roots = Vec::new();
    for kiro_home in crate::paths::kiro_home_dirs() {
        push_unique_path(&mut sessions_roots, kiro_home.join("sessions"));
    }

    let mut sqlite_paths = Vec::new();
    let mut ide_roots = Vec::new();

    if let Ok(db_file) = std::env::var("KIRO_CLI_DB_FILE") {
        if let Some(p) = crate::paths::expand_env_path(&db_file) {
            push_unique_path(&mut sqlite_paths, p);
        }
    }
    if let Ok(data_dir) = std::env::var("KIRO_CLI_DATA_PATH") {
        if let Some(p) = crate::paths::expand_env_path(&data_dir) {
            push_unique_path(&mut sqlite_paths, p.join("data.sqlite3"));
        }
    }

    #[cfg(target_os = "windows")]
    {
        if let Some(local) = std::env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty()) {
            let local = PathBuf::from(local);
            push_unique_path(
                &mut sqlite_paths,
                join_relative(local.clone(), r"kiro-cli\data.sqlite3"),
            );
            push_unique_path(
                &mut sqlite_paths,
                join_relative(local, r"kiro\data.sqlite3"),
            );
        }
        if let Some(local) = dirs::data_local_dir() {
            push_unique_path(
                &mut sqlite_paths,
                join_relative(local.clone(), r"kiro-cli\data.sqlite3"),
            );
            push_unique_path(
                &mut sqlite_paths,
                join_relative(local, r"kiro\data.sqlite3"),
            );
        }
        if let Some(roaming) = std::env::var_os("APPDATA").filter(|v| !v.is_empty()) {
            let roaming = PathBuf::from(roaming);
            push_unique_path(
                &mut sqlite_paths,
                join_relative(roaming.clone(), r"kiro-cli\data.sqlite3"),
            );
            push_unique_path(
                &mut sqlite_paths,
                join_relative(roaming.clone(), r"kiro\data.sqlite3"),
            );
            push_unique_path(
                &mut ide_roots,
                join_relative(roaming, r"Kiro\User\globalStorage\kiro.kiroagent"),
            );
        }
        if let Some(roaming) = dirs::data_dir() {
            push_unique_path(
                &mut sqlite_paths,
                join_relative(roaming.clone(), r"kiro-cli\data.sqlite3"),
            );
            push_unique_path(
                &mut ide_roots,
                join_relative(roaming, r"Kiro\User\globalStorage\kiro.kiroagent"),
            );
        }
        for home in &homes {
            push_unique_path(
                &mut sqlite_paths,
                join_relative(home.clone(), r"AppData\Local\kiro-cli\data.sqlite3"),
            );
            push_unique_path(
                &mut sqlite_paths,
                join_relative(home.clone(), r"AppData\Roaming\kiro-cli\data.sqlite3"),
            );
            push_unique_path(
                &mut sqlite_paths,
                join_relative(home.clone(), r".local\share\kiro-cli\data.sqlite3"),
            );
            push_unique_path(
                &mut ide_roots,
                join_relative(
                    home.clone(),
                    r"AppData\Roaming\Kiro\User\globalStorage\kiro.kiroagent",
                ),
            );
        }
    }

    #[cfg(target_os = "macos")]
    {
        for home in &homes {
            push_unique_path(
                &mut sqlite_paths,
                join_relative(
                    home.clone(),
                    "Library/Application Support/kiro-cli/data.sqlite3",
                ),
            );
            push_unique_path(
                &mut sqlite_paths,
                join_relative(home.clone(), "Library/Application Support/kiro/data.sqlite3"),
            );
            push_unique_path(
                &mut ide_roots,
                join_relative(
                    home.clone(),
                    "Library/Application Support/Kiro/User/globalStorage/kiro.kiroagent",
                ),
            );
        }
    }

    #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
    {
        if let Some(xdg_data) = std::env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()) {
            let xdg_data = PathBuf::from(xdg_data);
            push_unique_path(
                &mut sqlite_paths,
                join_relative(xdg_data.clone(), "kiro-cli/data.sqlite3"),
            );
            push_unique_path(
                &mut sqlite_paths,
                join_relative(xdg_data, "kiro/data.sqlite3"),
            );
        }
        if let Some(xdg_cfg) = std::env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()) {
            push_unique_path(
                &mut ide_roots,
                join_relative(
                    PathBuf::from(xdg_cfg),
                    "Kiro/User/globalStorage/kiro.kiroagent",
                ),
            );
        }
        for home in &homes {
            push_unique_path(
                &mut sqlite_paths,
                join_relative(home.clone(), ".local/share/kiro-cli/data.sqlite3"),
            );
            push_unique_path(
                &mut sqlite_paths,
                join_relative(home.clone(), ".local/share/kiro/data.sqlite3"),
            );
            push_unique_path(
                &mut ide_roots,
                join_relative(
                    home.clone(),
                    ".config/Kiro/User/globalStorage/kiro.kiroagent",
                ),
            );
        }
    }

    for kiro_home in crate::paths::kiro_home_dirs() {
        push_unique_path(&mut sqlite_paths, kiro_home.join("data.sqlite3"));
    }
    for home in &homes {
        push_unique_path(&mut sqlite_paths, join_relative(home.clone(), ".kiro-cli/data.sqlite3"));
    }

    Ok(KiroSources {
        sessions_roots,
        sqlite_paths,
        ide_roots,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::io::Write;

    #[test]
    fn parse_kiro_summary_maps_required_fields() {
        let value = json!({
            "session_id": "abc-123",
            "cwd": "/tmp/work",
            "created_at": "2026-05-02T00:08:27.428216Z",
            "updated_at": "2026-05-02T00:08:45.134022Z",
            "title": "test-title",
            "session_state": {
                "rts_model_state": {
                    "model_info": {
                        "model_id": "auto"
                    }
                }
            }
        });

        let summary = parse_kiro_summary(&value, "fallback", 0).expect("summary should parse");
        assert_eq!(summary.id, "abc-123");
        assert_eq!(summary.title, "test-title");
        assert_eq!(summary.project_path, "/tmp/work");
        assert_eq!(summary.model.as_deref(), Some("auto"));
        assert_eq!(summary.platform_id, "kiro");
        assert!(summary.started_at > 0);
        assert!(summary.updated_at > 0);
    }

    #[test]
    fn parse_kiro_summary_fallbacks_when_fields_missing() {
        let value = json!({
            "session_id": "",
            "title": ""
        });

        let summary = parse_kiro_summary(&value, "fallback-id", 123).expect("summary should parse");
        assert_eq!(summary.id, "fallback-id");
        assert_eq!(summary.title, "fallback-id");
        assert_eq!(summary.started_at, 123);
        assert_eq!(summary.updated_at, 123);
    }

    #[test]
    fn parse_kiro_message_line_maps_prompt_and_assistant() {
        let prompt = json!({
            "kind": "Prompt",
            "data": {
                "meta": {"timestamp": 1777680512},
                "content": [{"kind": "text", "data": "hello"}]
            }
        });
        let assistant = json!({
            "kind": "AssistantMessage",
            "data": {
                "meta": {"timestamp": "2026-05-02T00:08:45Z"},
                "content": [{"kind": "text", "data": "world"}]
            }
        });

        let user_msg = parse_kiro_message_line(&prompt).expect("prompt should parse");
        assert_eq!(user_msg.role, "user");
        assert_eq!(user_msg.content, "hello");
        assert_eq!(user_msg.timestamp, 1_777_680_512_000);

        let assistant_msg = parse_kiro_message_line(&assistant).expect("assistant should parse");
        assert_eq!(assistant_msg.role, "assistant");
        assert_eq!(assistant_msg.content, "world");
        assert!(assistant_msg.timestamp > 0);
    }

    #[test]
    fn read_kiro_messages_respects_offset_limit() {
        let mut path = std::env::temp_dir();
        let unique = format!(
            "agent-hub-kiro-{}.jsonl",
            std::time::SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("clock should be after epoch")
                .as_nanos()
        );
        path.push(unique);

        let mut file = fs::File::create(&path).expect("temp file should create");
        writeln!(
            file,
            "{}",
            json!({"kind":"Prompt","data":{"content":[{"kind":"text","data":"u1"}]}})
        )
        .expect("line should write");
        writeln!(
            file,
            "{}",
            json!({"kind":"AssistantMessage","data":{"content":[{"kind":"text","data":"a1"}]}})
        )
        .expect("line should write");
        writeln!(
            file,
            "{}",
            json!({"kind":"Prompt","data":{"content":[{"kind":"text","data":"u2"}]}})
        )
        .expect("line should write");
        file.flush().expect("flush should succeed");

        let page = read_kiro_messages_from_jsonl(&path, 1, 2).expect("page should load");
        assert_eq!(page.len(), 2);
        assert_eq!(page[0].content, "a1");
        assert_eq!(page[1].content, "u2");

        let _ = fs::remove_file(&path);
    }

    #[test]
    fn delete_kiro_session_removes_metadata_and_transcript() {
        let dir = tempfile::tempdir().expect("temp dir should create");
        let metadata_path = dir.path().join("meta-id.json");
        let transcript_path = dir.path().join("meta-id.jsonl");
        fs::write(
            &metadata_path,
            json!({
                "session_id": "session-1",
                "title": "test"
            })
            .to_string(),
        )
        .expect("metadata should write");
        fs::write(&transcript_path, "{}\n").expect("transcript should write");

        delete_kiro_session_in_dir(dir.path(), "session-1").expect("delete should succeed");

        assert!(!metadata_path.exists());
        assert!(!transcript_path.exists());
    }

    #[test]
    fn delete_kiro_session_removes_side_artifacts() {
        let dir = tempfile::tempdir().expect("temp dir should create");
        fs::write(
            dir.path().join("session-1.json"),
            json!({"session_id": "session-1", "title": "t"}).to_string(),
        )
        .expect("metadata should write");
        fs::write(dir.path().join("session-1.jsonl"), "{}\n").expect("transcript should write");
        fs::write(dir.path().join("session-1.lock"), "1234").expect("lock should write");
        fs::write(dir.path().join("session-1.history"), "[]").expect("history should write");
        let session_dir = dir.path().join("session-1");
        fs::create_dir_all(&session_dir).expect("session dir should create");
        fs::write(session_dir.join("checkpoint.json"), "{}").expect("artifact should write");

        delete_kiro_session_in_dir(dir.path(), "session-1").expect("delete should succeed");

        for ext in ["json", "jsonl", "lock", "history"] {
            assert!(!dir.path().join(format!("session-1.{}", ext)).exists());
        }
        assert!(!session_dir.exists());
    }

    #[test]
    fn v3_workspace_hashed_sessions_list_read_and_delete() {
        let root = tempfile::tempdir().expect("temp dir");
        let sess_dir = root.path().join("ws_hash_123").join("sess_v3-uuid-1");
        fs::create_dir_all(&sess_dir).expect("sess dir");
        let mut meta = Vec::new();
        meta.extend_from_slice(b"\xef\xbb\xbf");
        meta.extend_from_slice(
            json!({
                "sessionId": "v3-uuid-1",
                "workspacePaths": [r"C:\Users\demo\project"],
                "model": "claude-sonnet-4.5",
                "createdAt": "2026-12-01T10:00:00Z",
                "updatedAt": "2026-12-01T10:05:00Z"
            })
            .to_string()
            .as_bytes(),
        );
        fs::write(sess_dir.join("session.json"), meta).unwrap();
        let mut msg_raw = Vec::new();
        msg_raw.extend_from_slice(b"\xef\xbb\xbf");
        msg_raw.extend_from_slice(
            format!("{}\r\n", json!({"type": "turn_start", "executionId": "ex1"})).as_bytes(),
        );
        msg_raw.extend_from_slice(b"corrupt-\xff-\xfe\r\n");
        msg_raw.extend_from_slice(
            format!(
                "{}\r\n",
                json!({"role": "user", "content": "解释下这个项目", "timestamp": "2026-12-01T10:00:01Z"})
            )
            .as_bytes(),
        );
        msg_raw.extend_from_slice(
            format!(
                "{}\r\n",
                json!({"role": "assistant", "content": [{"type": "thinking", "thinking": "先看看目录"}, {"type": "text", "text": "这是一个桌面应用"}], "timestamp": "2026-12-01T10:00:10Z"})
            )
            .as_bytes(),
        );
        fs::write(sess_dir.join("messages.jsonl"), msg_raw).unwrap();

        let sessions = collect_kiro_sessions_in_roots(root.path()).expect("list v3");
        assert_eq!(sessions.len(), 1);
        assert_eq!(sessions[0].id, "v3-uuid-1");
        assert_eq!(sessions[0].title, "解释下这个项目");
        assert_eq!(sessions[0].project_path, r"C:\Users\demo\project");
        assert_eq!(sessions[0].model.as_deref(), Some("claude-sonnet-4.5"));

        let jsonl = find_kiro_session_jsonl_in(root.path(), "v3-uuid-1").expect("find jsonl");
        let msgs = read_kiro_messages_from_jsonl(&jsonl, 0, 10).expect("read v3 msgs");
        assert_eq!(msgs.len(), 2);
        assert_eq!(msgs[0].role, "user");
        assert_eq!(msgs[0].content, "解释下这个项目");
        assert_eq!(msgs[1].role, "assistant");
        assert_eq!(msgs[1].content, "这是一个桌面应用");
        assert_eq!(msgs[1].thinking.as_deref(), Some("先看看目录"));

        delete_kiro_session_in_roots(root.path(), "v3-uuid-1").expect("delete v3");
        assert!(!sess_dir.exists());
    }

    #[test]
    fn v3_one_level_sessions_list_read_and_delete() {
        let root = tempfile::tempdir().expect("temp dir");
        let sess_dir = root.path().join("flat-v3-id");
        fs::create_dir_all(&sess_dir).unwrap();
        fs::write(
            sess_dir.join("messages.jsonl"),
            format!(
                "{}\n{}\n",
                json!({"role": "user", "content": "one level question", "timestamp": "2026-12-10T01:00:00Z"}),
                json!({"role": "assistant", "content": "one level answer", "timestamp": "2026-12-10T01:00:02Z"}),
            ),
        )
        .unwrap();

        let sessions = collect_kiro_sessions_in_roots(root.path()).unwrap();
        assert_eq!(sessions.len(), 1);
        assert_eq!(sessions[0].id, "flat-v3-id");
        assert_eq!(sessions[0].title, "one level question");

        let jsonl = find_kiro_session_jsonl_in(root.path(), "flat-v3-id").unwrap();
        let msgs = read_kiro_messages_from_jsonl(&jsonl, 0, 10).unwrap();
        assert_eq!(msgs.len(), 2);

        delete_kiro_session_in_roots(root.path(), "flat-v3-id").unwrap();
        assert!(!sess_dir.exists());
    }

    #[test]
    fn sqlite_v2_and_legacy_sessions_list_page_and_delete() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("data.sqlite3");
        let conn = Connection::open(&db_path).unwrap();
        conn.execute_batch(
            "CREATE TABLE conversations_v2 (
                key TEXT NOT NULL,
                conversation_id TEXT NOT NULL,
                value TEXT NOT NULL,
                created_at INTEGER,
                updated_at INTEGER,
                PRIMARY KEY (key, conversation_id)
            );
            CREATE TABLE conversations (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL
            );",
        )
        .unwrap();
        let v2_val = json!({
            "conversation_id": "conv-v2-1",
            "model": "claude-sonnet-4.5",
            "history": [
                {
                    "user": {"content": {"Prompt": {"prompt": "Windows sqlite question"}}},
                    "assistant": {"Response": {"content": "Windows sqlite answer"}},
                    "request_metadata": {"request_start_timestamp_ms": 1765000000000i64, "stream_end_timestamp_ms": 1765000005000i64}
                },
                {
                    "user": {"content": "follow up"},
                    "assistant": {"content": [{"type": "text", "text": "second answer"}]}
                }
            ]
        });
        conn.execute(
            "INSERT INTO conversations_v2 (key, conversation_id, value, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5)",
            rusqlite::params![r"C:\src\app", "conv-v2-1", v2_val.to_string(), 1765000000000i64, 1765000009000i64],
        )
        .unwrap();
        let legacy_val = json!({
            "conversation_id": "conv-legacy-1",
            "history": [
                [
                    {"Prompt": {"prompt": "legacy prompt"}},
                    {"Response": {"content": "legacy reply"}}
                ]
            ]
        });
        conn.execute(
            "INSERT INTO conversations (key, value) VALUES (?1, ?2)",
            rusqlite::params![r"D:\old\repo", legacy_val.to_string()],
        )
        .unwrap();
        drop(conn);

        let sources = KiroSources {
            sessions_roots: vec![dir.path().join("missing-sessions")],
            sqlite_paths: vec![db_path.clone()],
            ide_roots: vec![],
        };

        let sessions = collect_kiro_sessions_in_sources(&sources).unwrap();
        assert_eq!(sessions.len(), 2);
        let v2 = sessions.iter().find(|s| s.id == "conv-v2-1").unwrap();
        assert_eq!(v2.project_path, r"C:\src\app");
        assert_eq!(v2.title, "Windows sqlite question");
        assert_eq!(v2.message_count, Some(4));
        assert_eq!(v2.source.as_deref(), Some("terminal"));

        let page = super::super::jsonl::page(1, 2, |emit| {
            visit_messages_in_sources(&sources, "conv-v2-1", emit)
        })
        .unwrap();
        assert_eq!(page.len(), 2);
        assert_eq!(page[0].role, "assistant");
        assert_eq!(page[0].content, "Windows sqlite answer");
        assert_eq!(page[1].role, "user");
        assert_eq!(page[1].content, "follow up");

        let legacy_page = super::super::jsonl::page(0, 10, |emit| {
            visit_messages_in_sources(&sources, "conv-legacy-1", emit)
        })
        .unwrap();
        assert_eq!(legacy_page.len(), 2);
        assert_eq!(legacy_page[0].content, "legacy prompt");
        assert_eq!(legacy_page[1].content, "legacy reply");

        delete_kiro_session_in_sources(&sources, "conv-v2-1").unwrap();
        delete_kiro_session_in_sources(&sources, "conv-legacy-1").unwrap();
        assert!(collect_kiro_sessions_in_sources(&sources).unwrap().is_empty());
    }

    #[test]
    fn ide_workspace_sessions_json_and_jsonl_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let ws_hash = base64::engine::general_purpose::STANDARD_NO_PAD.encode(r"c:\src");
        let bucket = dir
            .path()
            .join("workspace-sessions")
            .join(&ws_hash);
        fs::create_dir_all(&bucket).unwrap();
        fs::write(
            bucket.join("settings.json"),
            json!({"theme": "dark"}).to_string(),
        )
        .unwrap();
        fs::write(
            bucket.join("ide-chat-1.json"),
            json!({
                "sessionId": "ide-chat-1",
                "title": "IDE Chat Title",
                "messages": [
                    {"role": "user", "content": [{"type": "text", "value": "hi kiro ide"}]},
                    {"role": "assistant", "content": [{"type": "text", "value": "hello from ide"}]}
                ]
            })
            .to_string(),
        )
        .unwrap();

        let sources = KiroSources {
            sessions_roots: vec![dir.path().join("missing-sessions")],
            sqlite_paths: vec![],
            ide_roots: vec![dir.path().to_path_buf()],
        };

        let sessions = collect_kiro_sessions_in_sources(&sources).unwrap();
        assert_eq!(sessions.len(), 1);
        assert_eq!(sessions[0].id, "ide-chat-1");
        assert_eq!(sessions[0].title, "IDE Chat Title");
        assert_eq!(sessions[0].project_path, r"c:\src");
        assert_eq!(sessions[0].source.as_deref(), Some("ide"));

        let msgs = super::super::jsonl::page(0, 10, |emit| {
            visit_messages_in_sources(&sources, "ide-chat-1", emit)
        })
        .unwrap();
        assert_eq!(msgs.len(), 2);
        assert_eq!(msgs[0].content, "hi kiro ide");
        assert_eq!(msgs[1].content, "hello from ide");

        delete_kiro_session_in_sources(&sources, "ide-chat-1").unwrap();
        assert!(collect_kiro_sessions_in_sources(&sources).unwrap().is_empty());
    }

    #[test]
    fn v3_payload_envelope_messages_coalesce_reasoning_and_filter_bookkeeping() {
        let root = tempfile::tempdir().expect("temp dir");
        let sess_dir = root.path().join("ab12cd34").join("sess_v3-payload-1");
        fs::create_dir_all(&sess_dir).unwrap();
        fs::write(
            sess_dir.join("session.json"),
            json!({
                "schemaVersion": "1.0.0",
                "id": "sess_v3-payload-1",
                "workspacePaths": [r"D:\work\demo"],
                "modelId": "claude-sonnet-4.5",
                "createdAt": "2026-12-20T09:00:00Z",
                "lastModifiedAt": "2026-12-20T09:05:00Z"
            })
            .to_string(),
        )
        .unwrap();
        let lines = [
            json!({"id": "e1", "timestamp": "2026-12-20T09:00:01Z", "payload": {"type": "user", "content": "排查 Windows 路径问题"}}),
            json!({"id": "e2", "timestamp": "2026-12-20T09:00:02Z", "payload": {"type": "turn_start", "executionId": "ex-1"}}),
            json!({"id": "e3", "timestamp": "2026-12-20T09:00:03Z", "payload": {"type": "user", "content": "injected note", "syntheticUserMessageReason": "steering"}}),
            json!({"id": "e4", "timestamp": "2026-12-20T09:00:04Z", "payload": {"type": "assistant", "operationType": "Reasoning", "content": "..."}}),
            json!({"id": "e5", "timestamp": "2026-12-20T09:00:05Z", "payload": {"type": "assistant", "operationType": "Reasoning", "content": "先检查 kiro.rs 解析逻辑"}}),
            json!({"id": "e6", "timestamp": "2026-12-20T09:00:06Z", "payload": {"type": "tool_call", "toolCallId": "tc1", "name": "fs_read"}}),
            json!({"id": "e7", "timestamp": "2026-12-20T09:00:07Z", "payload": {"type": "assistant", "operationType": "Summary", "content": "compaction summary"}}),
            json!({"id": "e8", "timestamp": "2026-12-20T09:00:08Z", "payload": {"type": "assistant", "operationType": "Say", "content": "已定位到 payload 未解包的问题。"}}),
            json!({"id": "e9", "timestamp": "2026-12-20T09:00:09Z", "payload": {"type": "turn_end", "executionId": "ex-1"}}),
        ];
        let body = lines
            .iter()
            .map(Value::to_string)
            .collect::<Vec<_>>()
            .join("\r\n");
        fs::write(sess_dir.join("messages.jsonl"), format!("{body}\r\n")).unwrap();

        let sessions = collect_kiro_sessions_in_roots(root.path()).unwrap();
        assert_eq!(sessions.len(), 1);
        assert_eq!(sessions[0].id, "sess_v3-payload-1");
        assert_eq!(sessions[0].title, "排查 Windows 路径问题");
        assert_eq!(sessions[0].project_path, r"D:\work\demo");
        assert_eq!(sessions[0].model.as_deref(), Some("claude-sonnet-4.5"));
        assert!(sessions[0].updated_at > sessions[0].started_at);

        let jsonl = find_kiro_session_jsonl_in(root.path(), "sess_v3-payload-1").unwrap();
        let msgs = read_kiro_messages_from_jsonl(&jsonl, 0, 10).unwrap();
        assert_eq!(msgs.len(), 2);
        assert_eq!(msgs[0].role, "user");
        assert_eq!(msgs[0].content, "排查 Windows 路径问题");
        assert_eq!(msgs[1].role, "assistant");
        assert_eq!(msgs[1].content, "已定位到 payload 未解包的问题。");
        assert_eq!(msgs[1].thinking.as_deref(), Some("先检查 kiro.rs 解析逻辑"));
    }

    #[test]
    fn sqlite_tool_use_and_cancelled_tool_uses_extract_text() {
        let val = json!({
            "conversation_id": "conv-tool-1",
            "history": [
                {
                    "user": {"content": {"Prompt": {"prompt": "run tests"}}},
                    "assistant": {"ToolUse": {"message_id": "m1", "content": "Running cargo test now.", "tool_uses": [{"id": "t1", "name": "execute_bash"}]}}
                },
                {
                    "user": {"content": {"CancelledToolUses": {"prompt": "stop, run only kiro tests", "tool_use_results": []}}},
                    "assistant": {"Response": {"content": "Running only kiro tests."}}
                }
            ]
        });
        let msgs = parse_kiro_history_messages(&val);
        assert_eq!(msgs.len(), 4);
        assert_eq!(msgs[0].role, "user");
        assert_eq!(msgs[0].content, "run tests");
        assert_eq!(msgs[1].role, "assistant");
        assert_eq!(msgs[1].content, "Running cargo test now.");
        assert_eq!(msgs[2].role, "user");
        assert_eq!(msgs[2].content, "stop, run only kiro tests");
        assert_eq!(msgs[3].role, "assistant");
        assert_eq!(msgs[3].content, "Running only kiro tests.");
    }

    #[test]
    fn legacy_cli_standalone_jsonl_without_json_header_is_listed() {
        let root = tempfile::tempdir().unwrap();
        let cli_dir = root.path().join("cli");
        fs::create_dir_all(&cli_dir).unwrap();
        fs::write(
            cli_dir.join("solo-session.jsonl"),
            format!(
                "{}\n{}\n",
                json!({"kind": "Prompt", "data": {"content": [{"kind": "text", "data": "standalone prompt"}]}}),
                json!({"kind": "AssistantMessage", "data": {"content": [{"kind": "text", "data": "standalone reply"}]}}),
            ),
        )
        .unwrap();

        let sessions = collect_kiro_sessions_in_roots(root.path()).unwrap();
        assert_eq!(sessions.len(), 1);
        assert_eq!(sessions[0].id, "solo-session");
        assert_eq!(sessions[0].title, "standalone prompt");
    }

    #[test]
    fn sqlite_immutable_uri_handles_windows_paths() {
        let uri = sqlite_immutable_uri(Path::new(r"C:\Users\my name\AppData\Local\kiro-cli\data.sqlite3"));
        assert_eq!(
            uri,
            "file:///C:/Users/my%20name/AppData/Local/kiro-cli/data.sqlite3?mode=ro&immutable=1"
        );
    }

    #[test]
    fn delete_kiro_session_returns_not_found() {
        let dir = tempfile::tempdir().expect("temp dir should create");
        let err = delete_kiro_session_in_dir(dir.path(), "missing")
            .expect_err("missing session should fail");
        assert!(err.contains("not found"));
    }
}

#[cfg(test)]
mod locked_read_tests {
    use super::*;

    #[test]
    fn reads_committed_wal_session_while_cli_holds_exclusive_lock() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("session #1 数据.sqlite3");
        let cli = Connection::open(&path).unwrap();
        cli.execute_batch(
            "PRAGMA locking_mode=EXCLUSIVE;
             PRAGMA journal_mode=WAL;
             PRAGMA wal_autocheckpoint=0;
             CREATE TABLE conversations (key TEXT PRIMARY KEY, value TEXT NOT NULL);
             PRAGMA wal_checkpoint(TRUNCATE);",
        ).unwrap();
        let value = serde_json::json!({
            "conversation_id": "locked-qa",
            "history": [[{"Prompt": {"prompt": "saved question"}}, {"Response": {"content": "saved answer"}}]]
        });
        cli.execute(
            "INSERT INTO conversations (key, value) VALUES (?1, ?2)",
            rusqlite::params![r"C:\QA", value.to_string()],
        ).unwrap();
        cli.execute_batch("BEGIN EXCLUSIVE; DELETE FROM conversations;").unwrap();
        let listed = collect_sqlite_sessions(&path);
        assert_eq!(listed.len(), 1, "must include the last committed WAL row");
        assert_eq!(listed[0].id, "locked-qa");
        assert_eq!(listed[0].message_count, Some(2));
        cli.execute_batch("ROLLBACK;").unwrap();
        assert_eq!(cli.query_row("SELECT COUNT(*) FROM conversations", [], |r| r.get::<_, i64>(0)).unwrap(), 1);
    }
}
