use std::fs;
use std::io::{BufRead, BufReader, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use chrono::DateTime;
use serde_json::Value;

use crate::session::models::{
    push_pending_thinking, split_injected_context, take_pending_thinking, SessionMessage,
    SessionSummary,
};

const PLATFORM_ID: &str = "claude-code";
const METADATA_HEAD_LINES: usize = 100;
const METADATA_TAIL_SCAN_BYTES: u64 = 256 * 1024;

#[derive(Clone)]
struct ClaudeSessionCandidate {
    path: PathBuf,
    project_path: String,
    updated_at: i64,
}

pub fn list_claude_sessions_all() -> Result<Vec<SessionSummary>, String> {
    let candidates = collect_claude_session_candidates()?;
    let mut sessions = Vec::new();
    for candidate in candidates {
        if let Ok(session) = extract_session_summary(
            &candidate.path,
            &candidate.project_path,
            Some(candidate.updated_at),
        ) {
            sessions.push(session);
        }
    }
    Ok(sessions)
}

pub fn count_claude_sessions() -> Result<usize, String> {
    let mut count = 0usize;
    for_each_claude_session_file(|_, _| {
        count += 1;
    })?;
    Ok(count)
}

pub fn get_claude_messages(
    session_id: &str,
    offset: usize,
    limit: usize,
) -> Result<Vec<SessionMessage>, String> {
    let path = find_session_file(session_id)
        .ok_or_else(|| format!("Claude session not found: {}", session_id))?;
    read_claude_messages_from_file(&path, offset, limit)
}

pub fn delete_claude_session(session_id: &str) -> Result<(), String> {
    let ignored_project_prefixes = claude_ignored_project_prefixes().unwrap_or_default();
    let mut last_err = None;
    for projects_dir in claude_projects_dirs()? {
        match delete_claude_session_in_projects_dir(
            &projects_dir,
            session_id,
            &ignored_project_prefixes,
        ) {
            Ok(()) => return Ok(()),
            Err(err) => last_err = Some(err),
        }
    }
    Err(last_err.unwrap_or_else(|| format!("Claude session not found: {}", session_id)))
}

fn extract_xml_tag_inner(text: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let start = text.find(&open)? + open.len();
    let end = text[start..].find(&close)? + start;
    Some(text[start..end].trim().to_string())
}

fn strip_xml_tag_block(text: &str, tag: &str) -> String {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let mut current = text.to_string();
    while let Some(start) = current.find(&open) {
        if let Some(rel_end) = current[start + open.len()..].find(&close) {
            let end = start + open.len() + rel_end + close.len();
            current.replace_range(start..end, "");
        } else {
            break;
        }
    }
    current
}

fn clean_claude_user_text(raw: &str) -> String {
    let (body, _) = split_injected_context(raw);
    let mut text = strip_xml_tag_block(&body, "local-command-caveat");
    if let Some(cmd_name) = extract_xml_tag_inner(&text, "command-name") {
        let args = extract_xml_tag_inner(&text, "command-args").unwrap_or_default();
        let command_line = if args.is_empty() {
            cmd_name
        } else {
            format!("{cmd_name} {args}")
        };
        text = strip_xml_tag_block(&text, "command-message");
        text = strip_xml_tag_block(&text, "command-name");
        text = strip_xml_tag_block(&text, "command-args");
        let rest = text.trim();
        return if rest.is_empty() {
            command_line
        } else if command_line.is_empty() {
            rest.to_string()
        } else {
            format!("{command_line}\n{rest}")
        };
    }
    if let Some(stdout) = extract_xml_tag_inner(&text, "local-command-stdout") {
        if !stdout.is_empty() {
            return stdout;
        }
        text = strip_xml_tag_block(&text, "local-command-stdout");
    }
    text.trim().to_string()
}

fn update_title_from_record(
    data: &Value,
    custom_title: &mut Option<String>,
    ai_title: &mut Option<String>,
    summary_title: &mut Option<String>,
) {
    let record_type = data.get("type").and_then(|value| value.as_str());
    if record_type == Some("custom-title") {
        if let Some(value) = data
            .get("customTitle")
            .and_then(|value| value.as_str())
            .map(str::trim)
            .filter(|value| !value.is_empty())
        {
            *custom_title = Some(value.to_string());
        }
    } else if record_type == Some("ai-title") {
        if let Some(value) = data
            .get("aiTitle")
            .and_then(|value| value.as_str())
            .map(str::trim)
            .filter(|value| !value.is_empty())
        {
            *ai_title = Some(value.to_string());
        }
    } else if record_type == Some("summary") {
        if let Some(value) = data
            .get("summary")
            .and_then(|value| value.as_str())
            .map(str::trim)
            .filter(|value| !value.is_empty())
        {
            *summary_title = Some(value.to_string());
        }
    }
}

fn extract_session_summary(
    path: &Path,
    project_path: &str,
    known_updated_at: Option<i64>,
) -> Result<SessionSummary, String> {
    let session_id = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .ok_or_else(|| format!("Invalid Claude session filename: {}", path.display()))?
        .to_string();
    let file = fs::File::open(path).map_err(|err| err.to_string())?;
    let file_len = file.metadata().ok().map(|meta| meta.len()).unwrap_or(0);
    let mut reader = BufReader::new(file);

    let mut custom_title: Option<String> = None;
    let mut ai_title: Option<String> = None;
    let mut summary_title: Option<String> = None;
    let mut first_user_message: Option<String> = None;
    let mut model: Option<String> = None;
    let mut started_at: Option<i64> = None;
    let mut project_path_from_record: Option<String> = None;

    let mut head_count = 0usize;
    let mut buf = Vec::new();
    while head_count < METADATA_HEAD_LINES {
        buf.clear();
        let read = reader.read_until(b'\n', &mut buf).unwrap_or(0);
        if read == 0 {
            break;
        }
        head_count += 1;
        let raw_line = String::from_utf8_lossy(&buf);
        let line = super::jsonl::strip_bom(raw_line.trim_end_matches(['\r', '\n']));
        let Ok(data) = serde_json::from_str::<Value>(line) else {
            continue;
        };

        if started_at.is_none() {
            started_at = data
                .get("timestamp")
                .and_then(|v| v.as_str())
                .and_then(parse_rfc3339_to_ms);
        }
        if project_path_from_record.is_none() {
            project_path_from_record = data
                .get("cwd")
                .and_then(|value| value.as_str())
                .map(|value| value.trim().to_string())
                .filter(|value| !value.is_empty());
        }

        update_title_from_record(&data, &mut custom_title, &mut ai_title, &mut summary_title);

        let record_type = data.get("type").and_then(|value| value.as_str());
        if record_type == Some("user")
            && first_user_message.is_none()
            && data.get("isMeta").and_then(|value| value.as_bool()) != Some(true)
        {
            first_user_message = data
                .get("message")
                .and_then(|message| message.get("content"))
                .and_then(extract_text_content)
                .and_then(|text| {
                    let cleaned = clean_claude_user_text(&text);
                    if cleaned.is_empty() {
                        None
                    } else {
                        Some(cleaned)
                    }
                });
        }

        if record_type == Some("assistant") && model.is_none() {
            model = data
                .get("message")
                .and_then(|message| message.get("model"))
                .and_then(|value| value.as_str())
                .map(|value| value.to_string());
        }
    }

    // Claude Code appends `ai-title` and `custom-title` to the end of the JSONL file.
    // When a file has more than METADATA_HEAD_LINES lines, scan the tail so the latest
    // title is never missed on long sessions.
    if head_count == METADATA_HEAD_LINES {
        if file_len > METADATA_TAIL_SCAN_BYTES {
            let start = file_len - METADATA_TAIL_SCAN_BYTES;
            if reader.seek(SeekFrom::Start(start)).is_ok() {
                buf.clear();
                // Discard the partial line landed in the middle so subsequent reads align on '\n'.
                let _ = reader.read_until(b'\n', &mut buf);
            }
        }
        loop {
            buf.clear();
            let read = reader.read_until(b'\n', &mut buf).unwrap_or(0);
            if read == 0 {
                break;
            }
            let raw_line = String::from_utf8_lossy(&buf);
            let line = super::jsonl::strip_bom(raw_line.trim_end_matches(['\r', '\n']));
            let Ok(data) = serde_json::from_str::<Value>(line) else {
                continue;
            };
            update_title_from_record(&data, &mut custom_title, &mut ai_title, &mut summary_title);
        }
    }

    let updated_at = known_updated_at.unwrap_or_else(|| {
        fs::metadata(path)
            .ok()
            .and_then(|meta| meta.modified().ok())
            .and_then(system_time_to_ms)
            .unwrap_or(0)
    });
    let started_at = started_at.unwrap_or(updated_at);
    let title = custom_title
        .or(ai_title)
        .or(summary_title)
        .or_else(|| {
            first_user_message
                .clone()
                .map(|value| truncate_chars(value, 80))
        })
        .unwrap_or_else(|| session_id.clone());
    let final_project_path = project_path_from_record.unwrap_or_else(|| project_path.to_string());

    Ok(SessionSummary {
        id: session_id,
        title,
        project_path: final_project_path,
        model,
        started_at,
        updated_at,
        message_count: None,
        tokens_used: None,
        platform_id: PLATFORM_ID.to_string(),
        source: None,
    })
}

pub(crate) fn read_claude_messages_from_file(
    path: &Path,
    offset: usize,
    limit: usize,
) -> Result<Vec<SessionMessage>, String> {
    super::jsonl::page(offset, limit, |emit| visit_claude(path, emit))
}

fn visit_claude(
    path: &Path,
    mut emit: impl FnMut(SessionMessage) -> Result<bool, String>,
) -> Result<(), String> {
    let file = fs::File::open(path).map_err(|err| err.to_string())?;
    let mut reader = BufReader::new(file);
    let mut buf = Vec::new();
    let mut pending_thinking = String::new();
    let mut pending_ts = 0i64;

    loop {
        buf.clear();
        let read = reader
            .read_until(b'\n', &mut buf)
            .map_err(|err| err.to_string())?;
        if read == 0 {
            break;
        }
        let raw_line = String::from_utf8_lossy(&buf);
        let line = super::jsonl::strip_bom(raw_line.trim_end_matches(['\r', '\n']));
        let data: Value = match serde_json::from_str(line) {
            Ok(value) => value,
            Err(_) => continue,
        };
        let Some(message) = parse_claude_message_line(&data) else {
            continue;
        };

        let mut error = None;
        let stop =
            fold_claude_message(
                message,
                &mut pending_thinking,
                &mut pending_ts,
                |msg| match emit(msg) {
                    Ok(stop) => stop,
                    Err(e) => {
                        error = Some(e);
                        true
                    }
                },
            );
        if let Some(e) = error {
            return Err(e);
        }
        if stop {
            return Ok(());
        }
    }
    if let Some(flushed) = flush_pending_thinking(&mut pending_thinking, pending_ts) {
        emit(flushed)?;
    }
    Ok(())
}

fn parse_claude_message_line(data: &Value) -> Option<SessionMessage> {
    let record_type = data.get("type").and_then(|value| value.as_str())?;
    if record_type != "user" && record_type != "assistant" {
        return None;
    }
    // Meta records are system injections (caveats, command stdout), not words
    // the user actually typed or saw from the assistant.
    if data.get("isMeta").and_then(|value| value.as_bool()) == Some(true) {
        return None;
    }
    let (mut content, thinking) = data
        .get("message")
        .and_then(|message| message.get("content"))
        .and_then(extract_text_and_thinking)?;
    if record_type == "user" {
        let (_, system) = split_injected_context(&content);
        let cleaned = clean_claude_user_text(&content);
        if cleaned.is_empty() && system.is_none() && thinking.is_none() {
            return None;
        }
        content = match system {
            Some(sys) if !cleaned.is_empty() => format!("{cleaned}\n<system-reminder>\n{sys}\n</system-reminder>"),
            Some(sys) => format!("<system-reminder>\n{sys}\n</system-reminder>"),
            None => cleaned,
        };
    }
    let timestamp = data
        .get("timestamp")
        .and_then(|value| value.as_str())
        .and_then(parse_rfc3339_to_ms)
        .unwrap_or(0);
    Some(SessionMessage::new(record_type, content, timestamp).with_thinking(thinking))
}

/// Claude Code writes each step as its own assistant record: a thinking-only
/// line, then tool_use (dropped), then another thinking-only line, then text.
/// Isolated thinking bubbles look like empty assistant turns. Buffer thinking
/// and attach it to the next visible reply; consecutive thinking-only records
/// collapse into one section. Leftover thinking (user interrupted / EOF) is
/// flushed as a single thinking-only message.
///
/// `emit` is called once per coalesced message and should return true to stop
/// scanning (used by pagination).
fn fold_claude_message(
    message: SessionMessage,
    pending_thinking: &mut String,
    pending_ts: &mut i64,
    mut emit: impl FnMut(SessionMessage) -> bool,
) -> bool {
    if message.role == "assistant" && message.content.trim().is_empty() {
        if let Some(thinking) = message.thinking.as_deref() {
            if pending_thinking.is_empty() {
                *pending_ts = message.timestamp;
            }
            push_pending_thinking(pending_thinking, thinking);
        }
        return false;
    }
    if message.role == "assistant" {
        return emit(attach_pending_thinking(message, pending_thinking));
    }
    if let Some(flushed) = flush_pending_thinking(pending_thinking, *pending_ts) {
        if emit(flushed) {
            return true;
        }
    }
    emit(message)
}

fn attach_pending_thinking(mut message: SessionMessage, pending: &mut String) -> SessionMessage {
    let Some(pending_text) = take_pending_thinking(pending) else {
        return message;
    };
    message.thinking = Some(match message.thinking.take() {
        Some(existing) => format!("{pending_text}\n{existing}"),
        None => pending_text,
    });
    message
}

fn flush_pending_thinking(pending: &mut String, timestamp: i64) -> Option<SessionMessage> {
    take_pending_thinking(pending).map(|thinking| {
        SessionMessage::new("assistant", "", timestamp).with_thinking(Some(thinking))
    })
}

/// Streaming scan that keeps only the latest user/assistant message, for the
/// resume preview. Never collects the full transcript into memory.
pub fn last_claude_messages(
    session_id: &str,
) -> Result<(Option<SessionMessage>, Option<SessionMessage>), String> {
    let path = find_session_file(session_id)
        .ok_or_else(|| format!("Claude session not found: {}", session_id))?;
    let file = fs::File::open(path).map_err(|err| err.to_string())?;
    let mut reader = BufReader::new(file);
    let mut buf = Vec::new();
    let mut last_user = None;
    let mut last_assistant = None;
    let mut pending_thinking = String::new();
    let mut pending_ts = 0i64;

    loop {
        buf.clear();
        let read = reader.read_until(b'\n', &mut buf).unwrap_or(0);
        if read == 0 {
            break;
        }
        let raw_line = String::from_utf8_lossy(&buf);
        let line = super::jsonl::strip_bom(raw_line.trim_end_matches(['\r', '\n']));
        let data: Value = match serde_json::from_str(line) {
            Ok(value) => value,
            Err(_) => continue,
        };
        let Some(message) = parse_claude_message_line(&data) else {
            continue;
        };
        fold_claude_message(message, &mut pending_thinking, &mut pending_ts, |emitted| {
            if emitted.role == "user" {
                last_user = Some(emitted);
            } else {
                last_assistant = Some(emitted);
            }
            false
        });
    }

    if let Some(flushed) = flush_pending_thinking(&mut pending_thinking, pending_ts) {
        last_assistant = Some(flushed);
    }

    Ok((last_user, last_assistant))
}

pub(crate) fn monitor_stats(path: &Path) -> Result<super::SessionMessageStats, String> {
    let mut stats = super::SessionMessageStats::default();
    let mut in_assistant = false;
    visit_claude(path, |message| {
        super::fold_role_counts([message.role.as_str()], &mut stats, &mut in_assistant);
        Ok(false)
    })?;
    stats.total = stats.user + stats.assistant;
    Ok(stats)
}

fn is_projects_dir(path: &Path) -> bool {
    path.file_name()
        .and_then(|s| s.to_str())
        .is_some_and(|s| s.eq_ignore_ascii_case("projects"))
}

fn matches_transcript(path: &Path, id: &str) -> bool {
    path.extension()
        .and_then(|s| s.to_str())
        .is_some_and(|s| s.eq_ignore_ascii_case("jsonl"))
        && path
            .file_stem()
            .and_then(|s| s.to_str())
            .is_some_and(|stem| stem == id || (cfg!(windows) && stem.eq_ignore_ascii_case(id)))
}

/// Hook capture can precede the first write. Validate the shape now and check
/// existence only when the user opens a card. Do not accept paths from the UI.
pub(crate) fn hook_transcript_path(raw: &str, id: &str) -> Option<String> {
    let path = crate::paths::expand_env_path(raw)?;
    if !path.is_absolute()
        || path
            .components()
            .any(|c| c == std::path::Component::ParentDir)
        || !is_projects_dir(path.parent()?.parent()?)
        || !matches_transcript(&path, id)
    {
        return None;
    }
    Some(path.to_string_lossy().into_owned())
}

/// Only monitor reads use these hints. Never use an observed directory for
/// deletion, exports, or browsing unrelated sessions.
pub(crate) fn monitor_file(id: &str, hints: &[(String, String)]) -> Result<PathBuf, String> {
    let roots = claude_projects_dirs().unwrap_or_default();
    let ignored = claude_ignored_project_prefixes().unwrap_or_default();
    resolve_monitor_file(id, hints, roots, &ignored)
        .ok_or_else(|| format!("Claude session not found: {id}"))
}

fn resolve_monitor_file(
    id: &str,
    hints: &[(String, String)],
    mut roots: Vec<PathBuf>,
    ignored: &[String],
) -> Option<PathBuf> {
    for (owner, raw) in hints {
        let Some(path) = hook_transcript_path(raw, owner).map(PathBuf::from) else {
            continue;
        };
        if owner == id && path.is_file() && !path.is_symlink() {
            return Some(path);
        }
        // A newer event can reveal the CLI's config root for a pre-upgrade card.
        if let Some(root) = path.ancestors().nth(2) {
            crate::paths::push_unique_path(&mut roots, root.to_owned());
        }
    }
    roots.iter().find_map(|root| {
        find_session_file_in_projects_dir(root, ignored, id).filter(|path| !path.is_symlink())
    })
}

pub(crate) fn locate_in_folder(folder: &Path, id: &str) -> Option<PathBuf> {
    let ignored = claude_ignored_project_prefixes().unwrap_or_default();
    let path = if folder.parent().is_some_and(is_projects_dir) {
        find_in_project(folder, id)
    } else {
        let root = if is_projects_dir(folder) {
            folder.to_owned()
        } else {
            folder.join("projects")
        };
        find_session_file_in_projects_dir(&root, &ignored, id)
    }?;
    (!path.is_symlink()).then_some(path)
}

fn find_session_file(session_id: &str) -> Option<PathBuf> {
    let ignored_project_prefixes = claude_ignored_project_prefixes().unwrap_or_default();
    for projects_dir in claude_projects_dirs().ok()? {
        if let Some(path) =
            find_session_file_in_projects_dir(&projects_dir, &ignored_project_prefixes, session_id)
        {
            return Some(path);
        }
    }
    None
}

fn find_session_file_in_projects_dir(
    projects_dir: &Path,
    ignored_project_prefixes: &[String],
    session_id: &str,
) -> Option<PathBuf> {
    fs::read_dir(projects_dir)
        .ok()?
        .flatten()
        .filter(|entry| {
            !is_ignored_project_dir(
                &entry.file_name().to_string_lossy(),
                ignored_project_prefixes,
            )
        })
        .find_map(|entry| find_in_project(&entry.path(), session_id))
}

fn find_in_project(project: &Path, session_id: &str) -> Option<PathBuf> {
    // Compare directory entries rather than joining a caller-supplied id.
    // Stop on the first match without stat'ing every other transcript.
    fs::read_dir(project)
        .ok()?
        .flatten()
        .map(|entry| entry.path())
        .find(|path| matches_transcript(path, session_id) && path.is_file())
}

pub(super) fn config_detected() -> bool {
    crate::paths::claude_config_dirs().iter().any(|dir| dir.is_dir())
        || crate::paths::home_dir_candidates()
            .iter()
            .any(|home| home.join(".claude.json").is_file())
}

pub(super) fn claude_projects_dirs() -> Result<Vec<PathBuf>, String> {
    let mut dirs = Vec::new();
    for cfg in crate::paths::claude_config_dirs() {
        crate::paths::push_unique_path(&mut dirs, cfg.join("projects"));
    }
    if dirs.is_empty() {
        return Err("Unable to resolve HOME directory".to_string());
    }
    Ok(dirs)
}

fn collect_claude_session_candidates() -> Result<Vec<ClaudeSessionCandidate>, String> {
    let mut candidates = Vec::new();
    for_each_claude_session_file(|path, project_path| {
        let updated_at = fs::metadata(path)
            .ok()
            .and_then(|meta| meta.modified().ok())
            .and_then(system_time_to_ms)
            .unwrap_or(0);
        candidates.push(ClaudeSessionCandidate {
            path: path.to_path_buf(),
            project_path,
            updated_at,
        });
    })?;
    candidates.sort_by(|left, right| {
        right
            .updated_at
            .cmp(&left.updated_at)
            .then(left.path.cmp(&right.path))
    });
    Ok(candidates)
}

fn for_each_claude_session_file<F>(mut visitor: F) -> Result<(), String>
where
    F: FnMut(&Path, String),
{
    let ignored_project_prefixes = claude_ignored_project_prefixes().unwrap_or_default();
    let mut seen_ids = std::collections::HashSet::new();
    for projects_dir in claude_projects_dirs()? {
        let _ = for_each_claude_session_file_in_dir(
            &projects_dir,
            &ignored_project_prefixes,
            |path, project_path| {
                let stem = path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or_default()
                    .to_string();
                if stem.is_empty() || seen_ids.insert(stem) {
                    visitor(path, project_path);
                }
            },
        );
    }
    Ok(())
}

fn for_each_claude_session_file_in_dir<F>(
    projects_dir: &Path,
    ignored_project_prefixes: &[String],
    mut visitor: F,
) -> Result<(), String>
where
    F: FnMut(&Path, String),
{
    if !projects_dir.exists() {
        return Ok(());
    }

    let project_entries = fs::read_dir(projects_dir).map_err(|err| err.to_string())?;
    for project_entry in project_entries {
        let project_entry = match project_entry {
            Ok(value) => value,
            Err(_) => continue,
        };
        let project_dir_path = project_entry.path();
        // Follow symlinks / NTFS junctions on Windows instead of relying on d_type.
        if !project_dir_path.is_dir() {
            continue;
        }

        let project_path = project_entry.file_name().to_string_lossy().to_string();
        if is_ignored_project_dir(&project_path, ignored_project_prefixes) {
            continue;
        }
        let session_entries = match fs::read_dir(&project_dir_path) {
            Ok(entries) => entries,
            Err(_) => continue,
        };

        for session_entry in session_entries {
            let session_entry = match session_entry {
                Ok(value) => value,
                Err(_) => continue,
            };
            let path = session_entry.path();
            if !path.is_file() {
                continue;
            }
            if !path
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("jsonl"))
            {
                continue;
            }
            visitor(&path, project_path.clone());
        }
    }
    Ok(())
}

fn delete_claude_session_in_projects_dir(
    projects_dir: &Path,
    session_id: &str,
    ignored_project_prefixes: &[String],
) -> Result<(), String> {
    let session_path =
        find_session_file_in_projects_dir(projects_dir, ignored_project_prefixes, session_id)
            .ok_or_else(|| format!("Claude session not found: {}", session_id))?;
    fs::remove_file(&session_path)
        .map_err(|err| format!("Failed to delete Claude session {}: {}", session_id, err))?;
    // Claude Code keeps per-session artifacts (e.g. subagent transcripts) in a
    // sibling directory named after the session id; remove it too so nothing
    // orphaned is left behind.
    let session_dir = session_path.with_extension("");
    if session_dir.is_dir() {
        fs::remove_dir_all(&session_dir).map_err(|err| {
            format!(
                "Failed to delete Claude session directory {}: {}",
                session_dir.display(),
                err
            )
        })?;
    }
    Ok(())
}

fn claude_ignored_project_prefixes() -> Result<Vec<String>, String> {
    let homes = crate::paths::home_dir_candidates();
    if homes.is_empty() {
        return Err("Unable to resolve HOME directory".to_string());
    }
    Ok(homes
        .into_iter()
        .map(|home| encode_claude_project_dir_name(home.join(".claude-mem").to_string_lossy().as_ref()))
        .collect())
}

fn encode_claude_project_dir_name(path: &str) -> String {
    path.chars()
        .map(|ch| if ch.is_ascii_alphanumeric() { ch } else { '-' })
        .collect()
}

fn is_ignored_project_dir(project_dir: &str, ignored_prefixes: &[String]) -> bool {
    ignored_prefixes.iter().any(|prefix| {
        #[cfg(target_os = "windows")]
        {
            let dir_l = project_dir.to_ascii_lowercase();
            let pre_l = prefix.to_ascii_lowercase();
            dir_l == pre_l
                || dir_l
                    .strip_prefix(&pre_l)
                    .is_some_and(|rest| rest.starts_with('-'))
        }
        #[cfg(not(target_os = "windows"))]
        {
            project_dir == prefix
                || project_dir
                    .strip_prefix(prefix)
                    .is_some_and(|rest| rest.starts_with('-'))
        }
    })
}

fn parse_rfc3339_to_ms(value: &str) -> Option<i64> {
    DateTime::parse_from_rfc3339(value)
        .ok()
        .map(|datetime| datetime.timestamp_millis())
}

fn system_time_to_ms(value: std::time::SystemTime) -> Option<i64> {
    value
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|duration| i64::try_from(duration.as_millis()).ok())
}

fn extract_text_content(content: &Value) -> Option<String> {
    extract_text_and_thinking(content).and_then(|(text, thinking)| {
        if !text.is_empty() {
            Some(text)
        } else {
            thinking
        }
    })
}

fn extract_text_and_thinking(content: &Value) -> Option<(String, Option<String>)> {
    match content {
        Value::String(value) => {
            let trimmed = value.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some((trimmed.to_string(), None))
            }
        }
        Value::Array(items) => {
            let mut parts = Vec::new();
            let mut thoughts = Vec::new();
            for item in items {
                // Claude Code transcripts reuse the "user" role for tool
                // results and the "assistant" role for thinking / tool calls.
                // Visible reply is type=text; reasoning is type=thinking.
                let kind = item.get("type").and_then(|value| value.as_str());
                if kind == Some("thinking") {
                    if let Some(text) = item
                        .get("thinking")
                        .or_else(|| item.get("text"))
                        .and_then(|value| value.as_str())
                    {
                        let trimmed = text.trim();
                        if !trimmed.is_empty() {
                            thoughts.push(trimmed.to_string());
                        }
                    }
                    continue;
                }
                if let Some(kind) = kind {
                    if kind != "text" {
                        continue;
                    }
                }
                if let Some(text) = item.get("text").and_then(|value| value.as_str()) {
                    let trimmed = text.trim();
                    if !trimmed.is_empty() {
                        parts.push(trimmed.to_string());
                    }
                }
            }
            if parts.is_empty() && thoughts.is_empty() {
                None
            } else {
                let thinking = if thoughts.is_empty() {
                    None
                } else {
                    Some(thoughts.join("\n"))
                };
                Some((parts.join("\n"), thinking))
            }
        }
        _ => None,
    }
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

pub(super) fn search_claude_messages(search: &mut super::search::Search) -> Result<(), String> {
    for c in collect_claude_session_candidates()? {
        if search.stop()? {
            break;
        }
        if search.skip_file() {
            continue;
        }
        if let Some(id) = search.selected_id() {
            if c.path.file_stem().and_then(|s| s.to_str()) != Some(id) {
                continue;
            }
        }
        let Ok(summary) = extract_session_summary(&c.path, &c.project_path, Some(c.updated_at))
        else {
            search.skipped_file(true);
            continue;
        };
        search.scan(&summary, |emit| {
            visit_claude(&c.path, |msg| emit(msg).map(|_| false))
        })?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn live_claude_resolves_custom_and_legacy_histories_by_exact_id() {
        let tmp = tempdir().unwrap();
        let config = tmp.path().join("Claude 工作区");
        let root = config.join("projects");
        let project = root.join("D--old-project");
        let other = root.join("C--other");
        fs::create_dir_all(&project).unwrap();
        fs::create_dir_all(&other).unwrap();
        let original = project.join("old-1.JSONL");
        let data = concat!(
            "{\"type\":\"user\",\"message\":{\"content\":\"早先的问题\"}}\r\n",
            "{\"type\":\"assistant\",\"message\":{\"content\":\"第一条回复\"}}\r\n",
            "{\"type\":\"assistant\",\"message\":{\"content\":\"接着说\"}}\r\n",
            "{\"type\":\"user\",\"message\":{\"content\":\"第二个问题\"}}\r\n"
        );
        fs::write(&original, data).unwrap();
        let next = other.join("new-2.jsonl");
        let hinted = hook_transcript_path(next.to_str().unwrap(), "new-2").unwrap();
        // No config root in the desktop's environment and no hint on the old row.
        assert!(resolve_monitor_file("old-1", &[], vec![], &[]).is_none());
        let hints = vec![("new-2".to_string(), hinted)];
        let path = resolve_monitor_file("old-1", &hints, vec![], &[]).unwrap();
        assert_eq!(path, original);
        assert_eq!(
            read_claude_messages_from_file(&path, 0, 1).unwrap()[0].content,
            "早先的问题"
        );
        assert_eq!(
            read_claude_messages_from_file(&path, 3, 2).unwrap()[0].content,
            "第二个问题"
        );
        let stats = monitor_stats(&path).unwrap();
        assert_eq!((stats.user, stats.assistant, stats.total), (2, 1, 3));
        for dir in [&config, &root, &project] {
            assert_eq!(locate_in_folder(dir, "old-1").as_ref(), Some(&original));
        }
        assert!(locate_in_folder(&other, "old-1").is_none());
        assert!(locate_in_folder(&project, "../old-1").is_none());
        assert!(resolve_monitor_file("missing", &hints, vec![], &[]).is_none());
        // A transcript explicitly linked to the card wins over a duplicate name.
        let duplicate = other.join("old-1.jsonl");
        fs::write(&duplicate, "{}").unwrap();
        let exact = vec![("old-1".into(), original.to_string_lossy().into_owned())];
        assert_eq!(
            resolve_monitor_file("old-1", &exact, vec![root.clone()], &[]),
            Some(original.clone())
        );
        fs::remove_file(&original).unwrap();
        assert_eq!(
            resolve_monitor_file("old-1", &exact, vec![root], &[]),
            Some(duplicate)
        );
    }

    #[test]
    fn invalid_monitor_hints_cannot_redirect_a_read() {
        let tmp = tempdir().unwrap();
        for relative in [
            "s.jsonl",
            "projects/repo/s.txt",
            "projects/repo/other.jsonl",
            "projects/repo/subagents/s.jsonl",
            "../projects/repo/s.jsonl",
        ] {
            assert!(
                hook_transcript_path(tmp.path().join(relative).to_str().unwrap(), "s").is_none()
            );
        }
        assert!(hook_transcript_path("projects/repo/s.jsonl", "s").is_none());
        #[cfg(windows)]
        assert_eq!(
            hook_transcript_path("/d/测试/.claude/projects/D--tmp/ABC.JSONL", "abc").as_deref(),
            Some(r"D:\测试\.claude\projects\D--tmp\ABC.JSONL")
        );
    }

    #[test]
    fn encode_claude_project_dir_name_replaces_non_alphanumeric() {
        let encoded = encode_claude_project_dir_name("/Users/alice/.claude-mem/observer-sessions");
        assert_eq!(encoded, "-Users-alice--claude-mem-observer-sessions");
    }

    #[test]
    fn ignored_project_dir_matches_prefix_and_subpaths() {
        let prefix = encode_claude_project_dir_name("/Users/alice/.claude-mem");
        let ignored = vec![prefix.clone()];

        assert!(is_ignored_project_dir(&prefix, &ignored));
        assert!(is_ignored_project_dir(
            &format!("{}-observer-sessions", prefix),
            &ignored
        ));
        assert!(!is_ignored_project_dir(
            "-Users-alice-Documents-code-agent-hub",
            &ignored
        ));
    }

    #[test]
    fn parse_message_line_skips_tool_result_user_records() {
        // Tool results arrive as "user" records whose content blocks are
        // tool_result — they must not render as user messages.
        let tool_result = serde_json::json!({
            "type": "user",
            "message": {"content": [{"type": "tool_result", "content": "drawer.vue:119: const modifyUrl = 'x'"}]},
            "timestamp": "2026-07-30T09:00:00Z"
        });
        assert!(parse_claude_message_line(&tool_result).is_none());
    }

    #[test]
    fn parse_message_line_keeps_only_text_blocks() {
        let assistant = serde_json::json!({
            "type": "assistant",
            "message": {"content": [
                {"type": "thinking", "thinking": "let me check the files"},
                {"type": "text", "text": "已更换模板"},
                {"type": "tool_use", "name": "Edit", "input": {}}
            ]},
            "timestamp": "2026-07-30T09:00:00Z"
        });
        let message = parse_claude_message_line(&assistant).expect("text block should remain");
        assert_eq!(message.role, "assistant");
        assert_eq!(message.content, "已更换模板");
        assert_eq!(message.thinking.as_deref(), Some("let me check the files"));
    }

    #[test]
    fn parse_message_line_skips_meta_records() {
        let meta = serde_json::json!({
            "type": "user",
            "isMeta": true,
            "message": {"content": "Caveat: the messages below were generated by the system"},
            "timestamp": "2026-07-30T09:00:00Z"
        });
        assert!(parse_claude_message_line(&meta).is_none());
    }

    #[test]
    fn delete_claude_session_removes_jsonl_file() {
        let dir = tempdir().expect("temp dir should create");
        let project_dir = dir.path().join("project-a");
        fs::create_dir_all(&project_dir).expect("project dir should create");
        let session_path = project_dir.join("session-1.jsonl");
        fs::write(&session_path, "{\"type\":\"user\"}\n").expect("session file should write");

        delete_claude_session_in_projects_dir(dir.path(), "session-1", &[])
            .expect("delete should succeed");

        assert!(!session_path.exists());
    }

    #[test]
    fn delete_claude_session_removes_session_directory() {
        let dir = tempdir().expect("temp dir should create");
        let project_dir = dir.path().join("project-a");
        fs::create_dir_all(&project_dir).expect("project dir should create");
        let session_path = project_dir.join("session-1.jsonl");
        fs::write(&session_path, "{\"type\":\"user\"}\n").expect("session file should write");
        let session_dir = project_dir.join("session-1");
        fs::create_dir_all(session_dir.join("subagents")).expect("subagents dir should create");
        fs::write(session_dir.join("subagents/agent.jsonl"), "{}\n").expect("agent should write");

        delete_claude_session_in_projects_dir(dir.path(), "session-1", &[])
            .expect("delete should succeed");

        assert!(!session_path.exists());
        assert!(!session_dir.exists());
    }

    #[test]
    fn delete_claude_session_returns_not_found() {
        let dir = tempdir().expect("temp dir should create");
        let err = delete_claude_session_in_projects_dir(dir.path(), "missing", &[])
            .expect_err("missing session should fail");
        assert!(err.contains("not found"));
    }

    fn write_session_jsonl(lines: &[serde_json::Value]) -> (tempfile::TempDir, PathBuf) {
        use std::io::Write;
        let dir = tempdir().expect("temp dir should create");
        let path = dir.path().join("session.jsonl");
        let mut file = fs::File::create(&path).expect("session file should create");
        for line in lines {
            writeln!(file, "{line}").expect("session line should write");
        }
        (dir, path)
    }

    fn assistant_thinking(ts: &str, thinking: &str) -> serde_json::Value {
        serde_json::json!({
            "type": "assistant",
            "message": {"content": [{"type": "thinking", "thinking": thinking}]},
            "timestamp": ts
        })
    }

    fn assistant_text(ts: &str, text: &str) -> serde_json::Value {
        serde_json::json!({
            "type": "assistant",
            "message": {"content": [{"type": "text", "text": text}]},
            "timestamp": ts
        })
    }

    fn user_text(ts: &str, text: &str) -> serde_json::Value {
        serde_json::json!({
            "type": "user",
            "message": {"content": text},
            "timestamp": ts
        })
    }

    #[test]
    fn thinking_only_attaches_to_next_visible_reply() {
        let (_dir, path) = write_session_jsonl(&[
            user_text("2026-08-04T13:47:49Z", "删掉这个 skill"),
            assistant_thinking("2026-08-04T13:48:16Z", "先找一下 skill 在哪"),
            assistant_text("2026-08-04T13:48:17Z", "我先找一下这个 skill 在哪里。"),
        ]);
        let page = read_claude_messages_from_file(&path, 0, 10).expect("read");
        assert_eq!(page.len(), 2);
        assert_eq!(page[0].role, "user");
        assert_eq!(page[1].content, "我先找一下这个 skill 在哪里。");
        assert_eq!(page[1].thinking.as_deref(), Some("先找一下 skill 在哪"));
    }

    #[test]
    fn nearby_thinking_records_merge_into_one_bubble() {
        let (_dir, path) = write_session_jsonl(&[
            user_text("2026-08-04T13:47:49Z", "删掉这个 skill"),
            assistant_thinking("2026-08-04T13:48:16Z", "first thought"),
            assistant_text("2026-08-04T13:48:17Z", "我先找一下。"),
            assistant_thinking("2026-08-04T13:48:28Z", "second thought"),
            assistant_thinking("2026-08-04T13:48:41Z", "third thought"),
            assistant_thinking("2026-08-04T13:49:03Z", "fourth thought"),
            assistant_text("2026-08-04T13:49:05Z", "已删除。"),
        ]);
        let page = read_claude_messages_from_file(&path, 0, 10).expect("read");
        assert_eq!(page.len(), 3);
        assert_eq!(page[1].content, "我先找一下。");
        assert_eq!(page[1].thinking.as_deref(), Some("first thought"));
        assert_eq!(page[2].content, "已删除。");
        assert_eq!(
            page[2].thinking.as_deref(),
            Some("second thought\nthird thought\nfourth thought")
        );
    }

    #[test]
    fn leftover_thinking_flushes_as_one_bubble() {
        let (_dir, path) = write_session_jsonl(&[
            user_text("2026-08-04T13:47:49Z", "hi"),
            assistant_thinking("2026-08-04T13:48:16Z", "thought a"),
            assistant_thinking("2026-08-04T13:48:28Z", "thought b"),
        ]);
        let page = read_claude_messages_from_file(&path, 0, 10).expect("read");
        assert_eq!(page.len(), 2);
        assert_eq!(page[1].role, "assistant");
        assert_eq!(page[1].content, "");
        assert_eq!(page[1].thinking.as_deref(), Some("thought a\nthought b"));
    }

    #[test]
    fn leftover_thinking_flushes_before_next_user() {
        let (_dir, path) = write_session_jsonl(&[
            user_text("2026-08-04T13:47:49Z", "first"),
            assistant_thinking("2026-08-04T13:48:16Z", "orphan thought"),
            user_text("2026-08-04T13:49:00Z", "second"),
        ]);
        let page = read_claude_messages_from_file(&path, 0, 10).expect("read");
        assert_eq!(page.len(), 3);
        assert_eq!(page[1].thinking.as_deref(), Some("orphan thought"));
        assert_eq!(page[1].content, "");
        assert_eq!(page[2].role, "user");
        assert_eq!(page[2].content, "second");
    }

    #[test]
    fn coalesced_messages_respect_offset_limit() {
        let (_dir, path) = write_session_jsonl(&[
            user_text("2026-08-04T13:00:00Z", "q1"),
            assistant_thinking("2026-08-04T13:00:01Z", "t1"),
            assistant_text("2026-08-04T13:00:02Z", "a1"),
            user_text("2026-08-04T13:00:03Z", "q2"),
            assistant_thinking("2026-08-04T13:00:04Z", "t2"),
            assistant_text("2026-08-04T13:00:05Z", "a2"),
            user_text("2026-08-04T13:00:06Z", "q3"),
            assistant_thinking("2026-08-04T13:00:07Z", "t3"),
            assistant_text("2026-08-04T13:00:08Z", "a3"),
        ]);
        let page = read_claude_messages_from_file(&path, 2, 2).expect("read");
        assert_eq!(page.len(), 2);
        assert_eq!(page[0].role, "user");
        assert_eq!(page[0].content, "q2");
        assert_eq!(page[1].content, "a2");
        assert_eq!(page[1].thinking.as_deref(), Some("t2"));
    }

    #[test]
    fn extract_summary_prefers_latest_custom_then_ai_title_past_head_limit() {
        let mut lines = Vec::new();
        lines.push(serde_json::json!({
            "type": "user",
            "cwd": "/tmp/claude-proj",
            "message": {"content": "很长的初始问题"},
            "timestamp": "2026-08-05T10:00:00Z"
        }));
        for i in 0..120 {
            lines.push(assistant_text("2026-08-05T10:01:00Z", &format!("step {i}")));
        }
        lines.push(serde_json::json!({"type": "ai-title", "aiTitle": "旧的 AI 标题"}));
        lines.push(serde_json::json!({"type": "ai-title", "aiTitle": "最新 AI 标题"}));
        let (_dir, path) = write_session_jsonl(&lines);

        let summary = extract_session_summary(&path, "/fallback", Some(1234)).expect("summary");
        assert_eq!(summary.title, "最新 AI 标题");
        assert_eq!(summary.project_path, "/tmp/claude-proj");

        use std::io::Write;
        let mut f = fs::OpenOptions::new().append(true).open(&path).unwrap();
        writeln!(f, "{}", serde_json::json!({"type": "custom-title", "customTitle": "手动重命名"})).unwrap();
        let renamed = extract_session_summary(&path, "/fallback", Some(1234)).expect("renamed");
        assert_eq!(renamed.title, "手动重命名");
    }

    #[test]
    fn cleans_slash_command_xml_tags_in_title_and_messages() {
        let (_dir, path) = write_session_jsonl(&[
            user_text(
                "2026-08-05T10:00:00Z",
                "<command-message>retro</command-message>\n<command-name>/retro</command-name>\n<command-args>weekly</command-args>",
            ),
            assistant_text("2026-08-05T10:00:05Z", "ok"),
        ]);
        let summary = extract_session_summary(&path, "/proj", Some(1234)).expect("summary");
        assert_eq!(summary.title, "/retro weekly");
        let page = read_claude_messages_from_file(&path, 0, 10).expect("page");
        assert_eq!(page[0].content, "/retro weekly");
    }

    #[test]
    fn windows_bom_crlf_invalid_utf8_summary_and_symlink_dir() {
        let dir = tempdir().expect("temp dir");
        let real_proj = dir.path().join("C--Users-demo-app");
        fs::create_dir_all(&real_proj).unwrap();
        let file = real_proj.join("win-sess.JSONL");
        let mut raw = Vec::new();
        raw.extend_from_slice(
            b"\xef\xbb\xbf{\"type\":\"user\",\"cwd\":\"C:\\\\Users\\\\demo\\\\app\",\"message\":{\"content\":\"Windows \xe4\xbc\x9a\xe8\xaf\x9d\"},\"timestamp\":\"2026-12-20T08:00:00Z\"}\r\n",
        );
        raw.extend_from_slice(b"corrupt-\xff-\xfe\r\n");
        raw.extend_from_slice(
            b"{\"type\":\"assistant\",\"message\":{\"content\":[{\"type\":\"text\",\"text\":\"ok\"}]},\"timestamp\":\"2026-12-20T08:00:05Z\"}\r\n",
        );
        raw.extend_from_slice(b"{\"type\":\"summary\",\"summary\":\"Windows Summary Title\"}\r\n");
        fs::write(&file, raw).unwrap();

        let scan_root = dir.path().join("projects");
        fs::create_dir_all(&scan_root).unwrap();
        crate::paths::create_dir_link(&real_proj, &scan_root.join("linked-proj")).unwrap();

        let mut found = Vec::new();
        for_each_claude_session_file_in_dir(&scan_root, &[], |p, _| found.push(p.to_path_buf()))
            .unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].file_name().unwrap(), "win-sess.JSONL");

        let summary = extract_session_summary(&file, "fallback", Some(1000)).unwrap();
        assert_eq!(summary.title, "Windows Summary Title");
        assert_eq!(summary.project_path, r"C:\Users\demo\app");
        let msgs = read_claude_messages_from_file(&file, 0, 10).unwrap();
        assert_eq!(msgs.len(), 2);
        assert_eq!(msgs[0].content, "Windows 会话");
        assert_eq!(msgs[1].content, "ok");
    }
}
