use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use serde_json::Value;

use crate::paths::join_relative;
use crate::session::models::{SessionMessage, SessionSummary};

const PLATFORM_ID: &str = "kiro";

pub fn count_kiro_sessions() -> Result<usize, String> {
    let sessions = collect_kiro_sessions()?;
    Ok(sessions.len())
}

pub fn list_kiro_sessions_all() -> Result<Vec<SessionSummary>, String> {
    collect_kiro_sessions()
}

pub fn get_kiro_messages(
    session_id: &str,
    offset: usize,
    limit: usize,
) -> Result<Vec<SessionMessage>, String> {
    let sessions_root = kiro_sessions_root()?;
    let path = find_kiro_session_jsonl_in(&sessions_root, session_id)?;
    read_kiro_messages_from_jsonl(&path, offset, limit)
}

pub fn delete_kiro_session(session_id: &str) -> Result<(), String> {
    let sessions_root = kiro_sessions_root()?;
    delete_kiro_session_in_roots(&sessions_root, session_id)
}

/// Streaming scan that keeps only the latest user/assistant message, for the
/// resume preview. Never collects the full transcript into memory.
pub fn last_kiro_messages(
    session_id: &str,
) -> Result<(Option<SessionMessage>, Option<SessionMessage>), String> {
    let sessions_root = kiro_sessions_root()?;
    let path = find_kiro_session_jsonl_in(&sessions_root, session_id)?;
    let file = fs::File::open(path).map_err(|err| err.to_string())?;
    let reader = BufReader::new(file);
    let mut last_user = None;
    let mut last_assistant = None;

    for line in reader.lines() {
        let line = match line {
            Ok(value) => value,
            Err(_) => continue,
        };
        let value: Value = match serde_json::from_str(&line) {
            Ok(value) => value,
            Err(_) => continue,
        };
        let Some(message) = parse_kiro_message_line(&value) else {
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

fn collect_kiro_sessions() -> Result<Vec<SessionSummary>, String> {
    let sessions_root = kiro_sessions_root()?;
    collect_kiro_sessions_in_roots(&sessions_root)
}

fn collect_kiro_sessions_in_roots(sessions_root: &Path) -> Result<Vec<SessionSummary>, String> {
    if !sessions_root.exists() {
        return Ok(Vec::new());
    }

    let mut by_id: std::collections::HashMap<String, SessionSummary> =
        std::collections::HashMap::new();

    let cli_root = sessions_root.join("cli");
    for summary in collect_legacy_cli_sessions(&cli_root)? {
        by_id.insert(summary.id.clone(), summary);
    }

    for summary in collect_v3_sessions(sessions_root) {
        match by_id.get(&summary.id) {
            Some(existing) if existing.updated_at > summary.updated_at => {}
            _ => {
                by_id.insert(summary.id.clone(), summary);
            }
        }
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
    let entries = fs::read_dir(root).map_err(|err| err.to_string())?;
    for entry in entries {
        let entry = match entry {
            Ok(value) => value,
            Err(_) => continue,
        };

        if !entry
            .file_type()
            .map(|file_type| file_type.is_file())
            .unwrap_or(false)
        {
            continue;
        }

        let path = entry.path();
        if path.extension().and_then(|ext| ext.to_str()) != Some("json") {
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

        let fallback_updated_at = fs::metadata(&path)
            .ok()
            .and_then(|meta| meta.modified().ok())
            .and_then(system_time_to_ms)
            .unwrap_or(0);

        let content = match fs::read_to_string(&path) {
            Ok(value) => value,
            Err(_) => continue,
        };
        let value: Value = match serde_json::from_str(&content) {
            Ok(value) => value,
            Err(_) => continue,
        };

        if let Some(summary) = parse_kiro_summary(&value, &fallback_id, fallback_updated_at) {
            sessions.push(summary);
        }
    }

    Ok(sessions)
}

fn collect_v3_sessions(sessions_root: &Path) -> Vec<SessionSummary> {
    let Ok(buckets) = fs::read_dir(sessions_root) else {
        return Vec::new();
    };
    let mut sessions = Vec::new();
    for bucket in buckets.flatten() {
        let bucket_path = bucket.path();
        if !bucket_path.is_dir() {
            continue;
        }
        if bucket_path.file_name().and_then(|n| n.to_str()) == Some("cli") {
            continue;
        }
        let Ok(children) = fs::read_dir(&bucket_path) else {
            continue;
        };
        for child in children.flatten() {
            let session_dir = child.path();
            if !session_dir.is_dir() {
                continue;
            }
            if let Some(summary) = parse_v3_session_dir(&session_dir) {
                sessions.push(summary);
            }
        }
    }
    sessions
}

fn parse_v3_session_dir(session_dir: &Path) -> Option<SessionSummary> {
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
        .find_map(|name| fs::read_to_string(session_dir.join(name)).ok())
        .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
        .unwrap_or(Value::Null);

    let fallback_updated_at = fs::metadata(&messages_path)
        .ok()
        .and_then(|meta| meta.modified().ok())
        .and_then(system_time_to_ms)
        .unwrap_or(0);

    let id = ["session_id", "sessionId", "id"]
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

    let project_path = ["cwd", "workspace", "workspacePath", "directory"]
        .iter()
        .find_map(|key| meta_value.get(*key).and_then(Value::as_str))
        .map(|v| v.trim().to_string())
        .unwrap_or_default();

    let model = meta_value
        .get("session_state")
        .and_then(|v| v.get("rts_model_state"))
        .and_then(|v| v.get("model_info"))
        .and_then(|v| v.get("model_id"))
        .or_else(|| meta_value.get("model"))
        .or_else(|| meta_value.get("modelId"))
        .or_else(|| meta_value.get("model_id"))
        .and_then(Value::as_str)
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty());

    let started_at = parse_value_timestamp_ms(
        meta_value
            .get("created_at")
            .or_else(|| meta_value.get("createdAt")),
    )
    .unwrap_or(fallback_updated_at);

    let updated_at = parse_value_timestamp_ms(
        meta_value
            .get("updated_at")
            .or_else(|| meta_value.get("updatedAt")),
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

fn first_user_title_in_jsonl(path: &Path) -> Option<String> {
    let file = fs::File::open(path).ok()?;
    for line in BufReader::new(file).lines().take(50).flatten() {
        let Ok(value) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        let Some(msg) = parse_kiro_message_line(&value) else {
            continue;
        };
        if msg.role == "user" {
            let trimmed = msg.content.trim();
            if !trimmed.is_empty() {
                let mut truncated: String = trimmed.chars().take(80).collect();
                if trimmed.chars().count() > 80 {
                    truncated.push_str("...");
                }
                return Some(truncated);
            }
        }
    }
    None
}

fn parse_value_timestamp_ms(value: Option<&Value>) -> Option<i64> {
    let val = value?;
    if let Some(num) = val.as_i64() {
        let ms = normalize_epoch_millis(num);
        return (ms > 0).then_some(ms);
    }
    val.as_str().and_then(parse_rfc3339_to_ms)
}

fn parse_kiro_summary(
    value: &Value,
    fallback_id: &str,
    fallback_updated_at: i64,
) -> Option<SessionSummary> {
    let id = value
        .get("session_id")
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

    let project_path = value
        .get("cwd")
        .and_then(|v| v.as_str())
        .map(|v| v.to_string())
        .unwrap_or_default();

    let model = value
        .get("session_state")
        .and_then(|v| v.get("rts_model_state"))
        .and_then(|v| v.get("model_info"))
        .and_then(|v| v.get("model_id"))
        .and_then(|v| v.as_str())
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty());

    let started_at = value
        .get("created_at")
        .and_then(|v| v.as_str())
        .and_then(parse_rfc3339_to_ms)
        .unwrap_or(fallback_updated_at);

    let updated_at = value
        .get("updated_at")
        .and_then(|v| v.as_str())
        .and_then(parse_rfc3339_to_ms)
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
        // Every session this adapter reads comes from ~/.kiro/sessions/cli,
        // which only kiro-cli writes — provably the CLI client.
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
        if direct.exists() {
            return Ok(direct);
        }

        if let Ok(entries) = fs::read_dir(&cli_root) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().and_then(|ext| ext.to_str()) != Some("jsonl") {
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
    let buckets = fs::read_dir(sessions_root).ok()?;
    for bucket in buckets.flatten() {
        let bucket_path = bucket.path();
        if !bucket_path.is_dir()
            || bucket_path.file_name().and_then(|n| n.to_str()) == Some("cli")
        {
            continue;
        }
        let Ok(children) = fs::read_dir(&bucket_path) else {
            continue;
        };
        for child in children.flatten() {
            let dir = child.path();
            if !dir.is_dir() {
                continue;
            }
            let dir_name = dir.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if dir_name == session_id {
                return Some(dir);
            }
            if let Some(summary) = parse_v3_session_dir(&dir) {
                if summary.id == session_id {
                    return Some(dir);
                }
            }
        }
    }
    None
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

    // Remove every artifact of the session: metadata + transcript plus the
    // side files Kiro creates (.lock pid file, .history) and the per-session
    // directory, so nothing orphaned is left behind.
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

/// Resolve the on-disk file stem for a session id. Usually identical to the
/// id; falls back to matching `session_id` inside the metadata JSON for
/// possible future naming differences.
fn find_kiro_session_stem(root: &Path, session_id: &str) -> Result<Option<String>, String> {
    if root.join(format!("{}.json", session_id)).exists()
        || root.join(format!("{}.jsonl", session_id)).exists()
    {
        return Ok(Some(session_id.to_string()));
    }

    let entries = fs::read_dir(root).map_err(|err| err.to_string())?;
    for entry in entries {
        let entry = match entry {
            Ok(value) => value,
            Err(_) => continue,
        };
        if !entry
            .file_type()
            .map(|file_type| file_type.is_file())
            .unwrap_or(false)
        {
            continue;
        }
        let path = entry.path();
        if path.extension().and_then(|ext| ext.to_str()) != Some("json") {
            continue;
        }
        let fallback_id = match path.file_stem().and_then(|name| name.to_str()) {
            Some(value) if !value.is_empty() => value.to_string(),
            _ => continue,
        };
        let content = match fs::read_to_string(&path) {
            Ok(value) => value,
            Err(_) => continue,
        };
        let value: Value = match serde_json::from_str(&content) {
            Ok(value) => value,
            Err(_) => continue,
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

fn read_kiro_messages_from_jsonl(
    path: &Path,
    offset: usize,
    limit: usize,
) -> Result<Vec<SessionMessage>, String> {
    let file = fs::File::open(path).map_err(|err| err.to_string())?;
    let reader = BufReader::new(file);
    let mut messages = Vec::new();
    let mut matched = 0usize;
    let page_limit = limit.max(1);

    for line in reader.lines() {
        let line = match line {
            Ok(value) => value,
            Err(_) => continue,
        };
        let value: Value = match serde_json::from_str(&line) {
            Ok(value) => value,
            Err(_) => continue,
        };
        let Some(message) = parse_kiro_message_line(&value) else {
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

fn parse_kiro_message_line(value: &Value) -> Option<SessionMessage> {
    // Legacy v2 CLI format: {kind: "Prompt" | "AssistantMessage", data: {content, meta: {timestamp}}}
    if let Some(kind) = value.get("kind").and_then(|v| v.as_str()) {
        let role = match kind {
            "Prompt" => "user",
            "AssistantMessage" => "assistant",
            _ => return None,
        };
        let content = extract_kiro_text_content(value.get("data")?.get("content")?)?;
        let raw_ts = value
            .get("data")
            .and_then(|v| v.get("meta"))
            .and_then(|v| v.get("timestamp"))
            .and_then(|v| v.as_i64())
            .unwrap_or(0);
        let timestamp = normalize_epoch_millis(raw_ts);
        return Some(SessionMessage::new(role, content, timestamp));
    }

    // Kiro CLI v3 messages.jsonl: {role | type: "user" | "assistant", content | message.content, timestamp}
    let role_raw = value
        .get("role")
        .or_else(|| value.get("type"))
        .and_then(|v| v.as_str())?;
    let role = match role_raw {
        "user" | "human" => "user",
        "assistant" | "model" => "assistant",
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
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                thoughts.push(t.to_string());
            }
            continue;
        }
        if matches!(kind, Some("tool_use" | "tool_result" | "toolUse" | "toolResult")) {
            continue;
        }
        if let Some(t) = item
            .get("text")
            .or_else(|| item.get("data"))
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

fn kiro_sessions_root() -> Result<PathBuf, String> {
    let home = dirs::home_dir().ok_or_else(|| "Unable to resolve HOME directory".to_string())?;
    Ok(join_relative(home, ".kiro/sessions"))
}

pub fn search_kiro_messages(
    query_lower: &str,
) -> Result<Vec<crate::session::SessionSearchResult>, String> {
    let sessions_root = kiro_sessions_root()?;
    let sessions = collect_kiro_sessions_in_roots(&sessions_root)?;
    let mut results = Vec::new();
    for session in sessions {
        let Ok(path) = find_kiro_session_jsonl_in(&sessions_root, &session.id) else {
            continue;
        };
        if let Ok(messages) = read_kiro_messages_from_jsonl(&path, 0, 999999) {
            for msg in messages {
                if msg.content.to_lowercase().contains(query_lower) {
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
        assert_eq!(assistant_msg.timestamp, 0);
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
        fs::write(
            sess_dir.join("session.json"),
            json!({
                "sessionId": "v3-uuid-1",
                "cwd": "/Users/demo/project",
                "model": "claude-sonnet-4.5",
                "createdAt": "2026-12-01T10:00:00Z",
                "updatedAt": "2026-12-01T10:05:00Z"
            })
            .to_string(),
        )
        .unwrap();
        let mut msg_file = fs::File::create(sess_dir.join("messages.jsonl")).unwrap();
        writeln!(msg_file, "{}", json!({"type": "turn_start", "executionId": "ex1"})).unwrap();
        writeln!(msg_file, "{}", json!({"role": "user", "content": "解释下这个项目", "timestamp": "2026-12-01T10:00:01Z"})).unwrap();
        writeln!(msg_file, "{}", json!({"role": "assistant", "content": [{"type": "thinking", "thinking": "先看看目录"}, {"type": "text", "text": "这是一个桌面应用"}], "timestamp": "2026-12-01T10:00:10Z"})).unwrap();
        writeln!(msg_file, "{}", json!({"type": "usage_summary", "credits": 0.2})).unwrap();

        let sessions = collect_kiro_sessions_in_roots(root.path()).expect("list v3");
        assert_eq!(sessions.len(), 1);
        assert_eq!(sessions[0].id, "v3-uuid-1");
        assert_eq!(sessions[0].title, "解释下这个项目");
        assert_eq!(sessions[0].project_path, "/Users/demo/project");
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
    fn delete_kiro_session_returns_not_found() {
        let dir = tempfile::tempdir().expect("temp dir should create");
        let err = delete_kiro_session_in_dir(dir.path(), "missing")
            .expect_err("missing session should fail");
        assert!(err.contains("not found"));
    }
}
