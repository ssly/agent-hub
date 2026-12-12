use std::collections::HashMap;
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::paths::join_relative;
use crate::session::models::{take_pending_thinking, SessionMessage, SessionSummary};

// Pi and Oh My Pi share the same append-only session tree format.
#[derive(Clone, Copy)]
pub struct Sessions(&'static str);
pub const PI: Sessions = Sessions("pi");
pub const OMP: Sessions = Sessions("omp");

impl Sessions {
    fn sessions_dir(self) -> Result<PathBuf, String> {
        if self.0 == "pi" {
            return dirs::home_dir()
                .map(|home| home.join(".pi/agent/sessions"))
                .ok_or_else(|| "Unable to resolve HOME directory".to_string());
        }
        Ok(omp_agent_dir()?.join("sessions"))
    }
    fn files(self) -> Result<Vec<PathBuf>, String> {
        list_omp_session_files_in(&self.sessions_dir()?)
    }

    pub fn count(self) -> Result<usize, String> {
        Ok(self.files()?.len())
    }

    pub fn list(self) -> Result<Vec<SessionSummary>, String> {
        let mut sessions = Vec::new();
        for path in self.files()? {
            if let Some(summary) = read_session_summary(&path, self.0) {
                sessions.push(summary);
            }
        }
        sessions.sort_by(|left, right| right.updated_at.cmp(&left.updated_at));
        Ok(sessions)
    }

    #[cfg(test)]
    fn get_omp_messages_in(
        sessions_root: PathBuf,
        session_id: &str,
        offset: usize,
        limit: usize,
    ) -> Result<Vec<SessionMessage>, String> {
        let path = find_session_file_in(sessions_root, session_id)?;
        let transcript = parse_session_file(&path)?;
        Ok(page_messages(&transcript.messages, offset, limit))
    }

    pub fn messages(
        self,
        session_id: &str,
        offset: usize,
        limit: usize,
    ) -> Result<Vec<SessionMessage>, String> {
        let path = find_session_file_in(self.sessions_dir()?, session_id)?;
        let transcript = parse_session_file(&path)?;
        Ok(page_messages(&transcript.messages, offset, limit))
    }

    #[cfg(test)]
    fn delete_omp_session_in(sessions_root: PathBuf, session_id: &str) -> Result<(), String> {
        let path = find_session_file_in(sessions_root, session_id)?;
        fs::remove_file(&path)
            .map_err(|err| format!("Failed to delete session {}: {}", session_id, err))
    }

    pub fn delete(self, session_id: &str) -> Result<(), String> {
        let path = find_session_file_in(self.sessions_dir()?, session_id)?;
        fs::remove_file(&path)
            .map_err(|err| format!("Failed to delete session {}: {}", session_id, err))
    }

    /// Streaming-free resume preview: reuse the parsed active branch and keep the
    /// last user/assistant messages.
    pub fn last(
        self,
        session_id: &str,
    ) -> Result<(Option<SessionMessage>, Option<SessionMessage>), String> {
        let path = find_session_file_in(self.sessions_dir()?, session_id)?;
        let transcript = parse_session_file(&path)?;
        let last_user = transcript
            .messages
            .iter()
            .rev()
            .find(|msg| msg.role == "user")
            .cloned();
        let last_assistant = transcript
            .messages
            .iter()
            .rev()
            .find(|msg| msg.role == "assistant")
            .cloned();
        Ok((last_user, last_assistant))
    }

    pub(super) fn search(self, search: &mut super::search::Search) -> Result<(), String> {
        let mut files = if let Some(id) = search.selected_id() {
            vec![find_session_file_in(self.sessions_dir()?, id)?]
        } else {
            self.files()?
        };
        files.sort_by_cached_key(|path| {
            (
                std::cmp::Reverse(path.metadata().and_then(|m| m.modified()).ok()),
                path.clone(),
            )
        });
        for path in files {
            if search.stop()? {
                break;
            }
            if search.skip_file() {
                continue;
            }
            let Some((summary, messages)) = read_with_messages(&path, self.0) else {
                search.skipped_file(true);
                continue;
            };
            search.visit(&summary, || Ok(messages))?;
        }
        Ok(())
    }
}

fn list_omp_session_files_in(root: &Path) -> Result<Vec<PathBuf>, String> {
    let mut files = Vec::new();
    if !root.exists() {
        return Ok(files);
    }
    let project_entries = match fs::read_dir(root) {
        Ok(entries) => entries,
        Err(err) => return Err(err.to_string()),
    };
    for project_entry in project_entries.flatten() {
        if !project_entry
            .file_type()
            .map(|file_type| file_type.is_dir())
            .unwrap_or(false)
        {
            continue;
        }
        let session_entries = match fs::read_dir(project_entry.path()) {
            Ok(entries) => entries,
            Err(_) => continue,
        };
        for session_entry in session_entries.flatten() {
            let path = session_entry.path();
            if path.extension().and_then(|ext| ext.to_str()) == Some("jsonl") {
                files.push(path);
            }
        }
    }
    files.sort();
    Ok(files)
}

fn find_session_file_in(sessions_root: PathBuf, session_id: &str) -> Result<PathBuf, String> {
    for path in list_omp_session_files_in(&sessions_root)? {
        // Fast path: files are named `<timestamp>_<sessionId>.jsonl`.
        if path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .map(|stem| stem.rsplit('_').next() == Some(session_id))
            .unwrap_or(false)
        {
            return Ok(path);
        }
    }
    // Fallback: header `id` may differ from the file name.
    for path in list_omp_session_files_in(&sessions_root)? {
        if let Some(header) = read_session_header(&path) {
            if header.get("id").and_then(|v| v.as_str()) == Some(session_id) {
                return Ok(path);
            }
        }
    }
    Err(format!("Session not found for id: {}", session_id))
}

fn read_session_summary(path: &Path, platform: &str) -> Option<SessionSummary> {
    read_with_messages(path, platform).map(|(summary, _)| summary)
}

fn read_with_messages(
    path: &Path,
    platform: &str,
) -> Option<(SessionSummary, Vec<SessionMessage>)> {
    let fallback_updated_at = fs::metadata(path)
        .ok()
        .and_then(|meta| meta.modified().ok())
        .and_then(system_time_to_ms)
        .unwrap_or(0);
    let header = read_session_header(path)?;
    let transcript = parse_session_file(path).ok()?;
    let id = header
        .get("id")
        .and_then(|v| v.as_str())
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
        .or_else(|| {
            path.file_stem()
                .and_then(|stem| stem.to_str())
                .map(|stem| stem.rsplit('_').next().unwrap_or(stem).to_string())
        })?;
    if id.is_empty() {
        return None;
    }
    let title = transcript
        .title
        .clone()
        .filter(|title| !title.trim().is_empty())
        .or_else(|| {
            transcript
                .messages
                .iter()
                .find(|msg| msg.role == "user")
                .map(|msg| msg.content.trim().chars().take(80).collect())
        })
        .unwrap_or_else(|| id.clone());
    let project_path = header
        .get("cwd")
        .and_then(|v| v.as_str())
        .map(|v| v.to_string())
        .unwrap_or_default();
    Some((
        SessionSummary {
            id,
            title,
            project_path,
            model: transcript.model,
            started_at: transcript.started_at,
            updated_at: fallback_updated_at,
            message_count: Some(transcript.messages.len() as u32),
            tokens_used: transcript.tokens_used,
            platform_id: platform.to_string(),
            source: Some("terminal".to_string()),
        },
        transcript.messages,
    ))
}

/// The first line of a current file is a fixed 256-byte `type: "title"` slot
/// (padded, so trailing whitespace is tolerated), followed by the
/// `type: "session"` header. Older files may start with the header directly.
fn read_session_header(path: &Path) -> Option<Value> {
    let mut file = fs::File::open(path).ok()?;
    let mut prefix = [0u8; 1024];
    let read = std::io::Read::read(&mut file, &mut prefix).ok()?;
    let text = String::from_utf8_lossy(&prefix[..read]);
    for line in text.lines() {
        let Ok(value) = serde_json::from_str::<Value>(line.trim()) else {
            continue;
        };
        match value.get("type").and_then(|v| v.as_str()) {
            Some("title") => continue,
            Some("session") => return Some(value),
            _ => continue,
        }
    }
    None
}

struct SessionTranscript {
    title: Option<String>,
    started_at: i64,
    model: Option<String>,
    tokens_used: Option<u64>,
    messages: Vec<SessionMessage>,
}

/// Parse one session file into its **active branch** transcript. Entries form
/// an append-only tree; the leaf is derived (last entry in file), and the
/// active branch walks `parentId` up to root, then reverses.
fn parse_session_file(path: &Path) -> Result<SessionTranscript, String> {
    let file = fs::File::open(path).map_err(|err| err.to_string())?;
    let mut reader = BufReader::new(file);

    let mut title: Option<String> = None;
    let mut started_at: i64 = 0;
    let mut model: Option<String> = None;
    let mut tokens_used_total: u64 = 0;
    let mut saw_usage = false;

    // entry id -> parent id, and entry id -> file order index for every tree entry.
    let mut parents: HashMap<String, Option<String>> = HashMap::new();
    let mut entry_index_by_id: HashMap<String, usize> = HashMap::new();
    let mut last_entry_id: Option<String> = None;
    let mut entry_count: usize = 0;
    let mut messages_by_index: HashMap<usize, SessionMessage> = HashMap::new();
    let mut pending_thinking = String::new();

    let mut line = String::new();
    loop {
        line.clear();
        match reader.read_line(&mut line) {
            Ok(0) => break,
            Ok(_) => {}
            Err(_) => continue,
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(value) = serde_json::from_str::<Value>(trimmed) else {
            continue;
        };

        let entry_id = value
            .get("id")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string());
        let parent_id = value
            .get("parentId")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());
        let entry_index = if let Some(ref id) = entry_id {
            let idx = entry_count;
            entry_count += 1;
            parents.insert(id.clone(), parent_id);
            entry_index_by_id.insert(id.clone(), idx);
            last_entry_id = Some(id.clone());
            Some(idx)
        } else {
            None
        };

        match value.get("type").and_then(|v| v.as_str()) {
            Some("title") => {
                // The fixed-width slot is the live title source.
                if let Some(slot_title) = value
                    .get("title")
                    .and_then(|v| v.as_str())
                    .map(|v| v.trim().to_string())
                    .filter(|v| !v.is_empty())
                {
                    title = Some(slot_title);
                }
            }
            Some("session") => {
                started_at = value
                    .get("timestamp")
                    .and_then(|v| v.as_str())
                    .and_then(parse_rfc3339_to_ms)
                    .unwrap_or(0);
                if title.is_none() {
                    title = value
                        .get("title")
                        .and_then(|v| v.as_str())
                        .map(|v| v.trim().to_string())
                        .filter(|v| !v.is_empty());
                }
            }
            Some("session_info") => {
                title = value
                    .get("name")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|name| !name.is_empty())
                    .map(str::to_owned);
            }
            Some("title_change") => {
                // Append-only rename audit; the latest rename wins unless the
                // title slot already carries a user title.
                if let Some(rename) = value
                    .get("title")
                    .and_then(|v| v.as_str())
                    .map(|v| v.trim().to_string())
                    .filter(|v| !v.is_empty())
                {
                    title = Some(rename);
                }
            }
            Some("model_change") => {
                if model.is_none() {
                    model = value
                        .get("modelId")
                        .or_else(|| value.get("model"))
                        .and_then(|v| v.as_str())
                        .map(|v| v.trim().to_string())
                        .filter(|v| !v.is_empty());
                }
            }
            Some("message") => {
                let Some(index) = entry_index else {
                    continue;
                };
                let message_value = value.get("message");
                let Some(message_value) = message_value else {
                    continue;
                };
                let role = message_value
                    .get("role")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default();
                let timestamp = message_value
                    .get("timestamp")
                    .and_then(|v| v.as_i64())
                    .unwrap_or(started_at);
                match role {
                    "user" => {
                        let content = extract_text_content(&message_value["content"]);
                        if content.trim().is_empty() {
                            continue;
                        }
                        pending_thinking.clear();
                        messages_by_index
                            .insert(index, SessionMessage::new("user", content, timestamp));
                    }
                    "assistant" => {
                        if model.is_none() {
                            model = message_value
                                .get("model")
                                .and_then(|v| v.as_str())
                                .map(|v| v.trim().to_string())
                                .filter(|v| !v.is_empty());
                        }
                        let (content, thinking) = extract_assistant_content(message_value);
                        if let Some(usage_total) = message_value
                            .get("usage")
                            .and_then(|usage| usage.get("totalTokens"))
                            .and_then(|v| v.as_u64())
                        {
                            tokens_used_total += usage_total;
                            saw_usage = true;
                        }
                        if content.trim().is_empty() && thinking.is_none() {
                            continue;
                        }
                        let mut message = SessionMessage::new("assistant", content, timestamp);
                        message.thinking =
                            thinking.or_else(|| take_pending_thinking(&mut pending_thinking));
                        messages_by_index.insert(index, message);
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }

    // Derive the leaf: the last entry in the file. Walk parents to root.
    let mut branch_indices: Vec<usize> = Vec::new();
    if let Some(leaf) = last_entry_id.as_ref() {
        let mut current: Option<&String> = Some(leaf);
        let mut visited: std::collections::HashSet<String> = std::collections::HashSet::new();
        while let Some(id) = current {
            if !visited.insert(id.clone()) {
                break; // corrupt cycle guard
            }
            if let Some(&index) = entry_index_by_id.get(id) {
                branch_indices.push(index);
            }
            current = parents.get(id).and_then(|parent| parent.as_ref());
        }
        branch_indices.reverse();
    }

    let mut messages = Vec::with_capacity(branch_indices.len());
    for index in branch_indices {
        if let Some(message) = messages_by_index.remove(&index) {
            messages.push(message);
        }
    }

    Ok(SessionTranscript {
        title,
        started_at,
        model,
        tokens_used: if saw_usage {
            Some(tokens_used_total)
        } else {
            None
        },
        messages,
    })
}

fn page_messages(messages: &[SessionMessage], offset: usize, limit: usize) -> Vec<SessionMessage> {
    let page_limit = limit.max(1);
    messages
        .iter()
        .skip(offset)
        .take(page_limit)
        .cloned()
        .collect()
}

/// User content: a plain string or an array of `text`/`image` blocks. Only
/// text parts are shown; images (base64) are skipped.
fn extract_text_content(content: &Value) -> String {
    match content {
        Value::String(text) => text.trim().to_string(),
        Value::Array(items) => {
            let mut parts = Vec::new();
            for item in items {
                if item.get("type").and_then(|v| v.as_str()) != Some("text") {
                    continue;
                }
                if let Some(text) = item.get("text").and_then(|v| v.as_str()) {
                    let trimmed = text.trim();
                    if !trimmed.is_empty() {
                        parts.push(trimmed.to_string());
                    }
                }
            }
            parts.join("\n")
        }
        _ => String::new(),
    }
}

/// Assistant content: text blocks become the body, thinking blocks are
/// returned separately, toolCall blocks are skipped (tool traffic, not prose).
fn extract_assistant_content(message: &Value) -> (String, Option<String>) {
    let mut parts = Vec::new();
    let mut thinking_parts = Vec::new();
    if let Some(Value::Array(items)) = message.get("content") {
        for item in items {
            match item.get("type").and_then(|v| v.as_str()) {
                Some("text") => {
                    if let Some(text) = item.get("text").and_then(|v| v.as_str()) {
                        let trimmed = text.trim();
                        if !trimmed.is_empty() {
                            parts.push(trimmed.to_string());
                        }
                    }
                }
                Some("thinking") => {
                    if let Some(text) = item.get("thinking").and_then(|v| v.as_str()) {
                        let trimmed = text.trim();
                        if !trimmed.is_empty() {
                            thinking_parts.push(trimmed.to_string());
                        }
                    }
                }
                _ => {}
            }
        }
    }
    let thinking = if thinking_parts.is_empty() {
        None
    } else {
        Some(thinking_parts.join("\n"))
    };
    (parts.join("\n"), thinking)
}

fn parse_rfc3339_to_ms(value: &str) -> Option<i64> {
    chrono::DateTime::parse_from_rfc3339(value)
        .ok()
        .map(|dt| dt.timestamp_millis())
}

fn system_time_to_ms(time: std::time::SystemTime) -> Option<i64> {
    time.duration_since(std::time::UNIX_EPOCH)
        .ok()
        .and_then(|duration| i64::try_from(duration.as_millis()).ok())
}

/// `~/.omp/agent` (sessions live one level below). `PI_CODING_AGENT_DIR`
/// overrides the agent directory, mirroring omp itself.
fn omp_agent_dir() -> Result<PathBuf, String> {
    if let Ok(dir) = std::env::var("PI_CODING_AGENT_DIR") {
        if !dir.trim().is_empty() {
            return Ok(PathBuf::from(dir));
        }
    }
    let home = dirs::home_dir().ok_or_else(|| "Unable to resolve HOME directory".to_string())?;
    Ok(join_relative(home, ".omp/agent"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::io::Write;

    #[test]
    fn pi_header_without_title_slot_and_rename() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("ts_123.jsonl");
        let data = r#"{"type":"session","version":3,"id":"123","cwd":"/project"}
{"type":"message","id":"u","parentId":null,"message":{"role":"user","content":"Hello Pi"}}
"#;
        fs::write(&path, data).unwrap();
        let summary = read_session_summary(&path, "pi").unwrap();
        assert_eq!(summary.title, "Hello Pi");
        assert_eq!(summary.platform_id, "pi");
        fs::write(
            &path,
            format!(
                "{data}{}",
                json!({"type":"session_info","id":"n","parentId":"u","name":"Renamed"})
            ),
        )
        .unwrap();
        let summary = read_session_summary(&path, "pi").unwrap();
        assert_eq!(summary.title, "Renamed");
        assert_eq!(summary.message_count, Some(1));
    }

    /// Write a realistic session file: 256-byte title slot + header + a
    /// branched tree of message entries. Returns the file path.
    fn write_session(
        root: &Path,
        project_dir: &str,
        file_name: &str,
        entries: &[Value],
    ) -> PathBuf {
        let dir = root.join(project_dir);
        fs::create_dir_all(&dir).expect("project dir should create");
        let path = dir.join(file_name);
        let mut file = fs::File::create(&path).expect("session file should create");

        let title_slot = json!({"type": "title", "title": "Oh My Pi 调研", "titleSource": "auto"});
        let mut slot_line = title_slot.to_string();
        // Pad the slot to 256 bytes like omp does, spaces survive JSON parse.
        while slot_line.len() < 255 {
            slot_line.push(' ');
        }
        writeln!(file, "{}", slot_line).expect("title slot");

        writeln!(
            file,
            "{}",
            json!({
                "type": "session",
                "version": 3,
                "id": file_name.trim_end_matches(".jsonl").rsplit('_').next().unwrap(),
                "timestamp": "2026-08-28T08:00:00.000Z",
                "cwd": "/tmp/omp-work",
                "title": "Oh My Pi 调研",
                "titleSource": "auto"
            })
        )
        .expect("header");

        for entry in entries {
            writeln!(file, "{}", entry).expect("entry");
        }
        path
    }

    fn message_entry(id: &str, parent: Option<&str>, message: Value) -> Value {
        json!({
            "type": "message",
            "id": id,
            "parentId": parent,
            "timestamp": "2026-08-28T08:01:00.000Z",
            "message": message
        })
    }

    #[test]
    fn parse_active_branch_skips_abandoned_side_branch() {
        let temp = tempfile::tempdir().expect("temp dir");
        let entries = vec![
            message_entry(
                "aaaaaaaa",
                None,
                json!({"role": "user", "content": "第一条提问", "timestamp": 1}),
            ),
            message_entry(
                "bbbbbbbb",
                Some("aaaaaaaa"),
                json!({
                    "role": "assistant",
                    "content": [
                        {"type": "thinking", "thinking": "先想想"},
                        {"type": "text", "text": "第一条回答"}
                    ],
                    "model": "glm-5",
                    "usage": {"totalTokens": 100},
                    "timestamp": 2
                }),
            ),
            // Abandoned side branch (user retried): must not appear.
            message_entry(
                "cccccccc",
                Some("aaaaaaaa"),
                json!({"role": "user", "content": "换个问法", "timestamp": 3}),
            ),
            message_entry(
                "dddddddd",
                Some("bbbbbbbb"),
                json!({"role": "user", "content": "继续深入", "timestamp": 4}),
            ),
            message_entry(
                "eeeeeeee",
                Some("dddddddd"),
                json!({
                    "role": "assistant",
                    "content": [{"type": "text", "text": "深入的回答"}],
                    "model": "glm-5",
                    "usage": {"totalTokens": 40},
                    "timestamp": 5
                }),
            ),
        ];
        let path = write_session(
            temp.path(),
            "-tmp-omp-work",
            "20260828_omp-1.jsonl",
            &entries,
        );

        let transcript = parse_session_file(&path).expect("transcript should parse");
        let texts: Vec<&str> = transcript
            .messages
            .iter()
            .map(|m| m.content.as_str())
            .collect();
        assert_eq!(
            texts,
            vec!["第一条提问", "第一条回答", "继续深入", "深入的回答"]
        );
        assert_eq!(transcript.model.as_deref(), Some("glm-5"));
        assert_eq!(transcript.tokens_used, Some(140));
        // 2026-08-28T08:00:00.000Z
        assert_eq!(transcript.started_at, 1787904000000);
        // thinking attaches to its assistant message
        assert_eq!(transcript.messages[1].thinking.as_deref(), Some("先想想"));
    }

    #[test]
    fn summary_prefers_title_slot_and_counts_active_branch() {
        let temp = tempfile::tempdir().expect("temp dir");
        let entries = vec![
            message_entry(
                "aaaaaaaa",
                None,
                json!({"role": "user", "content": "你好", "timestamp": 1}),
            ),
            message_entry(
                "bbbbbbbb",
                Some("aaaaaaaa"),
                json!({
                    "role": "assistant",
                    "content": [{"type": "text", "text": "嗨"}],
                    "usage": {"totalTokens": 10},
                    "timestamp": 2
                }),
            ),
            message_entry(
                "cccccccc",
                Some("aaaaaaaa"),
                json!({"role": "user", "content": "弃线", "timestamp": 3}),
            ),
        ];
        let path = write_session(
            temp.path(),
            "-tmp-omp-work",
            "20260828_omp-2.jsonl",
            &entries,
        );
        fs::write(&path, fs::read_to_string(&path).unwrap()).unwrap();

        let summary = read_session_summary(&path, "omp").expect("summary");
        assert_eq!(summary.id, "omp-2");
        assert_eq!(summary.title, "Oh My Pi 调研");
        assert_eq!(summary.project_path, "/tmp/omp-work");
        assert_eq!(summary.message_count, Some(2));
        assert_eq!(summary.platform_id, "omp");
        assert_eq!(summary.source.as_deref(), Some("terminal"));
    }

    #[test]
    fn get_messages_respects_offset_limit() {
        let temp = tempfile::tempdir().expect("temp dir");
        let entries = vec![
            message_entry(
                "aaaaaaaa",
                None,
                json!({"role": "user", "content": "u1", "timestamp": 1}),
            ),
            message_entry(
                "bbbbbbbb",
                Some("aaaaaaaa"),
                json!({"role": "assistant", "content": [{"type": "text", "text": "a1"}], "timestamp": 2}),
            ),
            message_entry(
                "cccccccc",
                Some("bbbbbbbb"),
                json!({"role": "user", "content": "u2", "timestamp": 3}),
            ),
        ];
        write_session(
            temp.path(),
            "-tmp-omp-work",
            "20260828_omp-3.jsonl",
            &entries,
        );

        let page =
            Sessions::get_omp_messages_in(temp.path().to_path_buf(), "omp-3", 1, 2).expect("page");
        assert_eq!(page.len(), 2);
        assert_eq!(page[0].content, "a1");
        assert_eq!(page[1].content, "u2");
    }

    #[test]
    fn user_content_string_and_array_both_parse() {
        assert_eq!(extract_text_content(&json!("plain")), "plain");
        assert_eq!(
            extract_text_content(&json!([
                {"type": "text", "text": "hello "},
                {"type": "image", "data": "xx", "mimeType": "image/png"},
                {"type": "text", "text": "world"}
            ])),
            "hello\nworld"
        );
    }

    #[test]
    fn assistant_tool_calls_are_skipped_but_text_kept() {
        let (content, thinking) = extract_assistant_content(&json!({
            "content": [
                {"type": "thinking", "thinking": "why"},
                {"type": "toolCall", "id": "c1", "name": "bash", "arguments": {}},
                {"type": "text", "text": "done"}
            ]
        }));
        assert_eq!(content, "done");
        assert_eq!(thinking.as_deref(), Some("why"));
    }

    #[test]
    fn delete_removes_only_target_file() {
        let temp = tempfile::tempdir().expect("temp dir");
        let entries = vec![];
        let kept = write_session(temp.path(), "-tmp-a", "20260828_omp-keep.jsonl", &entries);
        let gone = write_session(temp.path(), "-tmp-b", "20260828_omp-gone.jsonl", &entries);

        Sessions::delete_omp_session_in(temp.path().to_path_buf(), "omp-gone")
            .expect("delete should succeed");
        assert!(!gone.exists());
        assert!(kept.exists());
    }

    #[test]
    fn find_session_file_falls_back_to_header_id() {
        let temp = tempfile::tempdir().expect("temp dir");
        // File name disagrees with the header id (renamed/migrated bucket).
        let path = write_session(temp.path(), "-tmp-x", "20260828_weird-name.jsonl", &[]);
        let content = fs::read_to_string(&path)
            .unwrap()
            .replace("\"id\":\"weird-name\"", "\"id\":\"real-uuid-123\"");
        fs::write(&path, content).unwrap();

        let found = find_session_file_in(temp.path().to_path_buf(), "real-uuid-123")
            .expect("should find by header id");
        assert_eq!(found, path);
    }

    #[test]
    fn non_message_tree_entries_preserve_parent_chain() {
        let temp = tempfile::tempdir().expect("temp dir");
        let entries = vec![
            message_entry(
                "msg1",
                None,
                json!({"role": "user", "content": "first", "timestamp": 1}),
            ),
            json!({
                "type": "model_change",
                "id": "mc1",
                "parentId": "msg1",
                "modelId": "claude-sonnet-4"
            }),
            message_entry(
                "msg2",
                Some("mc1"),
                json!({"role": "assistant", "content": [{"type": "text", "text": "second"}], "timestamp": 2}),
            ),
        ];
        let path = write_session(
            temp.path(),
            "-tmp-tree",
            "20260828_omp-tree.jsonl",
            &entries,
        );
        let transcript = parse_session_file(&path).expect("parse ok");
        assert_eq!(transcript.model.as_deref(), Some("claude-sonnet-4"));
        assert_eq!(transcript.messages.len(), 2);
        assert_eq!(transcript.messages[0].content, "first");
        assert_eq!(transcript.messages[1].content, "second");
    }
}
