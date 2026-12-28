use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use chrono::Utc;
use uuid::Uuid;

use super::model::{AuthProfile, ListSwitchResponse, ProfileMeta};
use crate::paths::join_relative;

/// Minimum interval between automatic usage network queries (Accounts + tray).
const USAGE_CACHE_TTL_SECS: u64 = 600; // 10 minutes

pub(crate) struct UsageCacheEntry<T> {
    pub fetched_at: u64,
    pub data: T,
}

static CODEX_USAGE_CACHE: Mutex<Option<UsageCacheEntry<CodexTraySnapshot>>> = Mutex::new(None);

pub(crate) fn usage_unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

pub(crate) fn usage_cache_is_fresh(fetched_at: u64, now: u64) -> bool {
    now.saturating_sub(fetched_at) < USAGE_CACHE_TTL_SECS
}

fn refresh_usage_window_timers(window: &mut UsageWindow, now: u64) {
    window.reset_after_seconds = window.reset_at.saturating_sub(now);
}

fn refresh_usage_windows(windows: &mut [UsageWindow], now: u64) {
    for window in windows {
        refresh_usage_window_timers(window, now);
    }
}

/// Shared Codex snapshot consumed by the Accounts view and the tray popup.
#[derive(Clone, serde::Serialize, Debug)]
pub struct CodexTraySnapshot {
    pub usage: CodexUsageResponse,
    pub last_query_at: u64,
}

fn apply_codex_snapshot_timers(snapshot: &mut CodexTraySnapshot, now: u64) {
    refresh_usage_windows(&mut snapshot.usage.usage_windows, now);
    if let Some(window) = snapshot.usage.primary_window.as_mut() {
        refresh_usage_window_timers(window, now);
    }
    if let Some(window) = snapshot.usage.secondary_window.as_mut() {
        refresh_usage_window_timers(window, now);
    }
}

/// Resolve the storage directory for a given agent type.
fn profiles_dir(agent_type: &str) -> Result<PathBuf, String> {
    let slug = agent_slug(agent_type)?;
    let home = dirs::home_dir().ok_or("Cannot determine home directory")?;
    let dir = join_relative(home, &format!(".agent-hub/switch/{slug}"));
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir)
}

/// Resolve the live config file path for a given agent type.
fn agent_config_path(agent_type: &str) -> Result<PathBuf, String> {
    let path = match agent_type {
        "claude-code" => crate::paths::primary_claude_config_dir().join("settings.json"),
        _ => return Err(format!("unknown_agent_type:{agent_type}")),
    };
    Ok(path)
}

/// Validate & normalise the agent type, returns the directory slug.
fn agent_slug(agent_type: &str) -> Result<&'static str, String> {
    match agent_type {
        "claude-code" => Ok("claude-code"),
        _ => Err(format!("unknown_agent_type:{agent_type}")),
    }
}

fn now_iso() -> String {
    Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string()
}

fn extract_claude_auth_token(val: &serde_json::Value) -> Option<String> {
    val.get("env")
        .and_then(|env| env.get("ANTHROPIC_AUTH_TOKEN"))
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
}

fn extract_key(agent_type: &str, content: &str) -> Option<String> {
    let val: serde_json::Value = serde_json::from_str(content).ok()?;
    match agent_type {
        "codex" => val
            .get("access_token")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string()),
        "claude-code" => extract_claude_auth_token(&val),
        _ => None,
    }
}

fn mask_key(key: &str) -> String {
    if key.len() <= 12 {
        return key.to_string();
    }
    format!("{}...{}", &key[..8], &key[key.len() - 4..])
}

/// Decode the payload (second segment) of a JWT without signature validation.
/// Used only to read display fields (email, name) from the Codex `id_token` —
/// never for trust decisions — so skipping verification is intentional.
fn decode_jwt_payload(token: &str) -> Option<serde_json::Value> {
    let mut parts = token.split('.');
    parts.next()?; // header
    let payload = parts.next()?;
    // JWT uses base64url *without* padding; add back padding for the decoder.
    let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(payload)
        .or_else(|_| {
            let padded = match payload.len() % 4 {
                2 => format!("{payload}=="),
                3 => format!("{payload}="),
                _ => payload.to_string(),
            };
            base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(&padded)
        })
        .ok()?;
    serde_json::from_slice(&bytes).ok()
}

/// The stable identity of a credential — what makes two snapshots "the same
/// account" even after the secret rotates. This is intentionally *not* the
/// secret itself, because Codex `access_token`s refresh frequently and would
/// otherwise make a just-saved account look like a stranger on every reload.
///
/// - codex → the ChatGPT `account_id` (tokens.account_id / account_id),
///   which is invariant across token refreshes.
/// - claude-code → the `ANTHROPIC_AUTH_TOKEN` itself; two Claude configs are
///   considered the same account exactly when this token matches.
fn extract_account_identity(agent_type: &str, content: &str) -> Option<String> {
    let val: serde_json::Value = serde_json::from_str(content).ok()?;
    match agent_type {
        "codex" => val
            .get("tokens")
            .and_then(|t| t.get("account_id"))
            .or_else(|| val.get("account_id"))
            .and_then(|v| v.as_str())
            .map(|s| s.to_string()),
        "claude-code" => extract_claude_auth_token(&val),
        _ => None,
    }
}

/// A human-readable label for the account — used as the auto-generated `note`
/// when the current account is auto-saved into the pool. Falls back to `None`
/// when no name can be derived, leaving the caller to use a default label.
///
/// - codex → the email inside the `id_token` JWT payload
///   (ChatGPT accounts are best identified by email).
/// - claude-code → no derivable label (key-only auth).
fn extract_account_name(agent_type: &str, content: &str) -> Option<String> {
    let val: serde_json::Value = serde_json::from_str(content).ok()?;
    match agent_type {
        "codex" => val
            .get("tokens")
            .and_then(|t| t.get("id_token"))
            .and_then(|v| v.as_str())
            .and_then(decode_jwt_payload)
            .and_then(|p| {
                p.get("email")
                    .and_then(|v| v.as_str())
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
            }),
        "claude-code" => None,
        _ => None,
    }
}

fn check_duplicate_key(
    agent_type: &str,
    key: &str,
    exclude_id: Option<&str>,
) -> Result<(), String> {
    let dir = profiles_dir(agent_type)?;
    let entries = match std::fs::read_dir(&dir) {
        Ok(e) => e,
        Err(_) => return Ok(()),
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        if let Some(exclude) = exclude_id {
            if path.file_name().map(|n| n == exclude).unwrap_or(false) {
                continue;
            }
        }
        let config_path = path.join("config.json");
        if !config_path.exists() {
            continue;
        }
        let content = match std::fs::read_to_string(&config_path) {
            Ok(c) => c,
            Err(_) => continue,
        };
        if let Some(existing_key) = extract_key(agent_type, &content) {
            if existing_key == key {
                return Err("duplicate_key".to_string());
            }
        }
    }
    Ok(())
}

// ── Commands ──────────────────────────────────────────────────────────────────

#[tauri::command]
pub fn list_switch_profiles(agent_type: String) -> Result<ListSwitchResponse, String> {
    let dir = profiles_dir(&agent_type)?;

    // Read the live auth file once: derive the stable identity, the masked key
    // for the toolbar, and a human-readable name (email) for auto-save.
    let config_path = agent_config_path(&agent_type).ok();
    let live_content = config_path
        .as_ref()
        .and_then(|p| std::fs::read_to_string(p).ok());

    // Detect the live auth shape. Token mode: settings.json carries
    // env.ANTHROPIC_AUTH_TOKEN (custom account). Otherwise, when official
    // OAuth credentials exist, the identity is the oauthAccount UUID (falling
    // back to the account email) from ~/.claude.json.
    let live_token_identity = live_content
        .as_ref()
        .and_then(|c| extract_account_identity(&agent_type, c));
    let oauth_mode = agent_type == "claude-code" && live_token_identity.is_none();
    let oauth_identity = if oauth_mode {
        claude_oauth_identity()
    } else {
        None
    };
    let (active_identity, current_key) = if oauth_mode {
        (oauth_identity, None)
    } else {
        (
            live_token_identity,
            live_content
                .as_ref()
                .and_then(|c| extract_key(&agent_type, c))
                .map(|k| mask_key(&k)),
        )
    };

    // First pass: read every saved profile and derive its stable identity.
    struct RawProfile {
        meta: ProfileMeta,
        identity: Option<String>,
        key: Option<String>,
    }
    let mut raw: Vec<RawProfile> = Vec::new();
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let meta_path = path.join("meta.json");
            let cfg_path = path.join("config.json");
            let Ok(meta_str) = std::fs::read_to_string(&meta_path) else {
                continue;
            };
            let Ok(meta) = serde_json::from_str::<ProfileMeta>(&meta_str) else {
                continue;
            };
            if !cfg_path.exists() {
                continue;
            }
            let content = match std::fs::read_to_string(&cfg_path) {
                Ok(c) => c,
                Err(_) => continue,
            };
            // OAuth profiles carry their identity in meta.json (captured at
            // save time); token profiles derive it from the stored config.
            let identity = if meta.kind == "oauth" {
                meta.identity.clone()
            } else {
                extract_account_identity(&agent_type, &content)
            };
            let key = if meta.kind == "oauth" {
                None
            } else {
                extract_key(&agent_type, &content).map(|k| mask_key(&k))
            };
            raw.push(RawProfile {
                identity,
                key,
                meta,
            });
        }
    }

    // Auto-save: if a live account exists but no saved profile shares its
    // stable identity, persist it so the current account always appears in the
    // list (and gets selected). This never duplicates a refresh-stale snapshot
    // because the comparison is by identity, not by secret/hash.
    if let Some(identity) = &active_identity {
        let already_saved = raw.iter().any(|r| r.identity.as_deref() == Some(identity));
        if !already_saved {
            let note = if oauth_mode {
                read_claude_oauth_account()
                    .and_then(|a| a.email)
                    .unwrap_or_default()
            } else {
                live_content
                    .as_ref()
                    .and_then(|c| extract_account_name(&agent_type, c))
                    .unwrap_or_default()
            };
            if let Ok(id) = save_current_auth_profile_inner(&agent_type, note.clone(), true) {
                raw.push(RawProfile {
                    identity: active_identity.clone(),
                    key: current_key.clone(),
                    meta: ProfileMeta {
                        id,
                        note,
                        saved_at: now_iso(),
                        kind: if oauth_mode {
                            "oauth".to_string()
                        } else {
                            "token".to_string()
                        },
                        identity: if oauth_mode {
                            active_identity.clone()
                        } else {
                            None
                        },
                    },
                });
            }
        }
    }

    // Mark the active profile (if any) by identity match.
    let mut profiles: Vec<AuthProfile> = raw
        .into_iter()
        .map(|r| AuthProfile {
            is_active: match (&active_identity, &r.identity) {
                (Some(a), Some(b)) => a == b,
                _ => false,
            },
            id: r.meta.id,
            note: r.meta.note,
            saved_at: r.meta.saved_at,
            key: r.key,
            kind: r.meta.kind,
        })
        .collect();

    profiles.sort_by(|a, b| b.saved_at.cmp(&a.saved_at));

    // Claude Code: the current account always leads the list. When a saved
    // profile has the same ANTHROPIC_AUTH_TOKEN it is already marked active;
    // otherwise the auto-save above just inserted it. Either way it renders
    // as the first card so the top of the page reflects the live account.
    if agent_type == "claude-code" {
        if let Some(pos) = profiles.iter().position(|p| p.is_active) {
            let active = profiles.remove(pos);
            profiles.insert(0, active);
        }
    }

    Ok(ListSwitchResponse {
        profiles,
        current_key,
    })
}

/// Persist the live auth file as a new profile entry. The inner implementation
/// used both by the user-facing `save_current_auth_profile` command and by the
/// auto-save logic in `list_switch_profiles` (which passes `allow_duplicate` to
/// bypass the duplicate-key guard — the current account may legitimately equal
/// an existing profile after a token refresh and we never want auto-save to
/// surface a "duplicate" error to the user).
fn save_current_auth_profile_inner(
    agent_type: &str,
    note: String,
    allow_duplicate: bool,
) -> Result<String, String> {
    let src = agent_config_path(agent_type)?;
    // Claude Code OAuth mode: settings.json has no env token but official
    // /login credentials exist — save the credential JSON instead of the
    // settings file.
    if agent_type == "claude-code" {
        let has_token = std::fs::read_to_string(&src)
            .ok()
            .and_then(|c| serde_json::from_str::<serde_json::Value>(&c).ok())
            .and_then(|v| extract_claude_auth_token(&v))
            .is_some();
        if !has_token {
            return save_claude_oauth_profile(agent_type, note, allow_duplicate);
        }
    }
    if !src.exists() {
        return Err("no_active_auth".to_string());
    }
    let content_bytes = std::fs::read(&src).map_err(|e| e.to_string())?;
    let content_str = String::from_utf8_lossy(&content_bytes).to_string();
    if !allow_duplicate {
        if let Some(key) = extract_key(agent_type, &content_str) {
            check_duplicate_key(agent_type, &key, None)?;
        }
    }

    let id = Uuid::new_v4().to_string();
    let dir = profiles_dir(agent_type)?.join(&id);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;

    std::fs::write(dir.join("config.json"), &content_bytes).map_err(|e| e.to_string())?;

    let meta = ProfileMeta {
        id: id.clone(),
        note,
        saved_at: now_iso(),
        kind: "token".to_string(),
        identity: None,
    };
    let meta_str = serde_json::to_string_pretty(&meta).map_err(|e| e.to_string())?;
    std::fs::write(dir.join("meta.json"), meta_str).map_err(|e| e.to_string())?;

    Ok(id)
}

/// Persist the current official Claude Code OAuth login as a profile. The raw
/// credential JSON (keychain item or `.credentials.json`) is stored verbatim as
/// the profile's `config.json`; the stable identity (oauthAccount UUID, else
/// email) goes into `meta.json` so the active profile can be matched later
/// even after the access token rotates.
fn save_claude_oauth_profile(
    agent_type: &str,
    note: String,
    allow_duplicate: bool,
) -> Result<String, String> {
    let credentials = read_claude_oauth_credentials_raw().ok_or_else(|| {
        "未找到 Claude Code 登录凭证。请先在 Claude Code 中运行 /login。".to_string()
    })?;
    let identity = claude_oauth_identity();
    let note = if note.trim().is_empty() {
        read_claude_oauth_account()
            .and_then(|a| a.email)
            .unwrap_or(note)
    } else {
        note
    };

    if !allow_duplicate {
        if let Some(identity) = &identity {
            let dir = profiles_dir(agent_type)?;
            if let Ok(entries) = std::fs::read_dir(&dir) {
                for entry in entries.flatten() {
                    let meta_path = entry.path().join("meta.json");
                    let Ok(meta_str) = std::fs::read_to_string(&meta_path) else {
                        continue;
                    };
                    let Ok(meta) = serde_json::from_str::<ProfileMeta>(&meta_str) else {
                        continue;
                    };
                    if meta.kind == "oauth" && meta.identity.as_deref() == Some(identity) {
                        return Err("duplicate_key".to_string());
                    }
                }
            }
        }
    }

    let id = Uuid::new_v4().to_string();
    let dir = profiles_dir(agent_type)?.join(&id);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;

    std::fs::write(dir.join("config.json"), credentials.as_bytes()).map_err(|e| e.to_string())?;

    let meta = ProfileMeta {
        id: id.clone(),
        note,
        saved_at: now_iso(),
        kind: "oauth".to_string(),
        identity,
    };
    let meta_str = serde_json::to_string_pretty(&meta).map_err(|e| e.to_string())?;
    std::fs::write(dir.join("meta.json"), meta_str).map_err(|e| e.to_string())?;

    Ok(id)
}

#[tauri::command]
pub fn save_current_auth_profile(agent_type: String, note: String) -> Result<String, String> {
    save_current_auth_profile_inner(&agent_type, note, false)
}

#[tauri::command]
pub fn add_auth_profile(
    agent_type: String,
    content: String,
    note: String,
) -> Result<String, String> {
    serde_json::from_str::<serde_json::Value>(&content).map_err(|_| "invalid_json".to_string())?;
    if let Some(key) = extract_key(&agent_type, &content) {
        check_duplicate_key(&agent_type, &key, None)?;
    }

    let id = Uuid::new_v4().to_string();
    let dir = profiles_dir(&agent_type)?.join(&id);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;

    std::fs::write(dir.join("config.json"), content.as_bytes()).map_err(|e| e.to_string())?;

    let meta = ProfileMeta {
        id: id.clone(),
        note,
        saved_at: now_iso(),
        kind: "token".to_string(),
        identity: None,
    };
    let meta_str = serde_json::to_string_pretty(&meta).map_err(|e| e.to_string())?;
    std::fs::write(dir.join("meta.json"), meta_str).map_err(|e| e.to_string())?;

    Ok(id)
}

#[tauri::command]
pub fn switch_auth_profile(agent_type: String, id: String) -> Result<(), String> {
    let dir = profiles_dir(&agent_type)?.join(&id);
    let src = dir.join("config.json");
    if !src.exists() {
        return Err("profile_not_found".to_string());
    }
    let content = std::fs::read(&src).map_err(|e| e.to_string())?;

    let dest = agent_config_path(&agent_type)?;
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }

    if agent_type == "claude-code" {
        let kind = std::fs::read_to_string(dir.join("meta.json"))
            .ok()
            .and_then(|s| serde_json::from_str::<ProfileMeta>(&s).ok())
            .map(|m| m.kind)
            .unwrap_or_else(|| "token".to_string());

        if kind == "oauth" {
            // Write the saved credential JSON back to where Claude Code reads
            // it (macOS keychain, or `.credentials.json` as the cross-platform
            // fallback), then strip env.ANTHROPIC_AUTH_TOKEN from settings.json
            // so the official OAuth login takes effect.
            let credentials = std::fs::read_to_string(&src).map_err(|e| e.to_string())?;
            write_claude_oauth_credentials(&credentials)?;
            if dest.exists() {
                let current_str = std::fs::read_to_string(&dest).map_err(|e| e.to_string())?;
                let stripped = remove_claude_env_token(&current_str)?;
                let tmp = dest.with_extension("json.tmp");
                std::fs::write(&tmp, stripped.as_bytes()).map_err(|e| e.to_string())?;
                crate::paths::replace_file(&tmp, &dest).map_err(|e| e.to_string())?;
            }
            return Ok(());
        }

        let profile_str = std::fs::read_to_string(&src).map_err(|e| e.to_string())?;
        let mut profile_val: serde_json::Value =
            serde_json::from_str(&profile_str).map_err(|e| e.to_string())?;
        let env_val = profile_val
            .as_object_mut()
            .and_then(|m| m.remove("env"))
            .unwrap_or(serde_json::Value::Object(serde_json::Map::new()));

        let current_str = if dest.exists() {
            std::fs::read_to_string(&dest).map_err(|e| e.to_string())?
        } else {
            "{}".to_string()
        };
        let mut current_val: serde_json::Value =
            serde_json::from_str(&current_str).map_err(|e| e.to_string())?;

        if let Some(obj) = current_val.as_object_mut() {
            obj.insert("env".to_string(), env_val);
        }

        let merged_str = serde_json::to_string_pretty(&current_val).map_err(|e| e.to_string())?;
        let tmp = dest.with_extension("json.tmp");
        std::fs::write(&tmp, merged_str.as_bytes()).map_err(|e| e.to_string())?;
        crate::paths::replace_file(&tmp, &dest).map_err(|e| e.to_string())?;
    } else {
        let tmp = dest.with_extension("json.tmp");
        std::fs::write(&tmp, &content).map_err(|e| e.to_string())?;
        crate::paths::replace_file(&tmp, &dest).map_err(|e| e.to_string())?;
    }

    Ok(())
}

#[tauri::command]
pub fn update_auth_profile_note(
    agent_type: String,
    id: String,
    note: String,
) -> Result<(), String> {
    let dir = profiles_dir(&agent_type)?.join(&id);
    let meta_path = dir.join("meta.json");
    if !meta_path.exists() {
        return Err("profile_not_found".to_string());
    }
    let meta_str = std::fs::read_to_string(&meta_path).map_err(|e| e.to_string())?;
    let mut meta: ProfileMeta = serde_json::from_str(&meta_str).map_err(|e| e.to_string())?;
    meta.note = note;
    let new_str = serde_json::to_string_pretty(&meta).map_err(|e| e.to_string())?;
    std::fs::write(&meta_path, new_str).map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
pub fn delete_auth_profile(agent_type: String, id: String) -> Result<(), String> {
    let dir = profiles_dir(&agent_type)?.join(&id);
    if !dir.exists() {
        return Err("profile_not_found".to_string());
    }
    std::fs::remove_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
pub fn get_auth_profile_content(agent_type: String, id: String) -> Result<String, String> {
    let path = profiles_dir(&agent_type)?.join(&id).join("config.json");
    if !path.exists() {
        return Err("profile_not_found".to_string());
    }
    std::fs::read_to_string(&path).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn update_auth_profile_content(
    agent_type: String,
    id: String,
    content: String,
) -> Result<(), String> {
    serde_json::from_str::<serde_json::Value>(&content).map_err(|_| "invalid_json".to_string())?;

    let dir = profiles_dir(&agent_type)?.join(&id);
    if !dir.exists() {
        return Err("profile_not_found".to_string());
    }
    let path = dir.join("config.json");
    let tmp = dir.join("config.json.tmp");
    std::fs::write(&tmp, content.as_bytes()).map_err(|e| e.to_string())?;
    crate::paths::replace_file(&tmp, &path).map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
pub fn clear_active_auth(agent_type: String) -> Result<String, String> {
    if agent_type == "claude-code" && claude_oauth_active() {
        return Err("官方登录账号请先在 Claude Code 中 /logout".to_string());
    }
    let src = agent_config_path(&agent_type)?;
    if !src.exists() {
        return Err("no_active_auth".to_string());
    }

    let note = format!("auto-backup before clear {}", now_iso());
    let backup_id = save_current_auth_profile(agent_type.clone(), note)?;

    std::fs::remove_file(&src).map_err(|e| e.to_string())?;

    Ok(backup_id)
}

/// Delete the live auth file (e.g. ~/.codex/auth.json) **without** backing it
/// up to the account pool first. Used by the "Clear Account" button so the user
/// can sign out of {agent} while keeping every saved profile in the pool intact.
///
/// Unlike `clear_active_auth`, this never touches `~/.agent-hub/switch/<agent>/`.
#[tauri::command]
pub fn delete_active_auth(agent_type: String) -> Result<(), String> {
    // Official OAuth logins live in the macOS keychain / .credentials.json —
    // never delete those from here; the user must /logout in Claude Code.
    if agent_type == "claude-code" && claude_oauth_active() {
        return Err("官方登录账号请先在 Claude Code 中 /logout".to_string());
    }
    // Validate the agent type up front so we surface a clear error rather than
    // silently deleting an unrelated file.
    let path = agent_config_path(&agent_type)?;
    if !path.exists() {
        return Err("no_active_auth".to_string());
    }
    std::fs::remove_file(&path).map_err(|e| e.to_string())?;
    Ok(())
}

#[derive(serde::Serialize, Debug, Clone)]
pub struct UsageWindow {
    pub used_percent: u8,
    pub remaining_percent: u8,
    pub reset_after_seconds: u64,
    pub reset_at: u64,
    /// Duration of the rate-limit window in seconds.
    /// Common values are 18000 (5h), 604800 (7d), and 2592000 (30d).
    /// Accounts may return any subset in either primary or secondary.
    /// Lets the front-end label the window dynamically instead of hard-coding 5h/7d.
    pub window_seconds: u64,
}

#[derive(serde::Serialize, Debug, Clone)]
pub struct CodexUsageResponse {
    pub account_name: Option<String>,
    pub plan_type: String,
    /// Every usable quota window returned by the API, sorted shortest first.
    /// Keep the named fields below for the existing Accounts view while tray
    /// consumers can render 5h/7d/30d without assuming there are only two.
    pub usage_windows: Vec<UsageWindow>,
    pub primary_window: Option<UsageWindow>,
    pub secondary_window: Option<UsageWindow>,
}

#[tauri::command]
pub async fn get_codex_usage() -> Result<CodexUsageResponse, String> {
    tauri::async_runtime::spawn_blocking(super::codex::read)
        .await
        .map_err(|_| "Codex CLI 查询任务中断".to_owned())?
}

#[derive(serde::Serialize, Debug, Clone)]
pub struct UsageProviderAvailability {
    pub codex: bool,
}
#[tauri::command]
pub fn get_usage_provider_availability() -> UsageProviderAvailability {
    UsageProviderAvailability {
        codex: super::codex::executable().is_some(),
    }
}

// Claude Code credentials are used only for explicit profile switching.
#[cfg(target_os = "macos")]
const CLAUDE_KEYCHAIN_SERVICE: &str = "Claude Code-credentials";

/// Identity fields of the official login, from `~/.claude.json` `oauthAccount`.
struct ClaudeOauthAccount {
    account_uuid: Option<String>,
    email: Option<String>,
}

/// Read `~/.claude.json` and pull the top-level `oauthAccount` identity block.
/// Returns `None` when the file or the block is absent (never logged in via
/// the official flow).
fn read_claude_oauth_account() -> Option<ClaudeOauthAccount> {
    let mut candidates = Vec::new();
    for cfg in crate::paths::claude_config_dirs() {
        crate::paths::push_unique_path(&mut candidates, cfg.join(".claude.json"));
    }
    for home in crate::paths::home_dir_candidates() {
        crate::paths::push_unique_path(&mut candidates, home.join(".claude.json"));
    }
    let content = candidates
        .into_iter()
        .find_map(|p| std::fs::read_to_string(p).ok())?;
    let val: serde_json::Value = serde_json::from_str(&content).ok()?;
    let account = val.get("oauthAccount")?;
    let non_empty = |key: &str| {
        account
            .get(key)
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    };
    Some(ClaudeOauthAccount {
        account_uuid: non_empty("accountUuid"),
        email: non_empty("emailAddress"),
    })
}

/// The Claude Code config directory: `CLAUDE_CONFIG_DIR` or `<home>/.claude`.
fn claude_config_dir() -> Option<PathBuf> {
    Some(crate::paths::primary_claude_config_dir())
}

/// Parse the credential JSON shared by the keychain item and
/// `.credentials.json`: `{ "claudeAiOauth": { accessToken, expiresAt, … } }`.
/// Pure so it can be unit-tested; returns (access_token, expires_at_ms,
/// subscription_type).
fn parse_claude_credentials(content: &str) -> Result<(String, u64, Option<String>), String> {
    let val: serde_json::Value =
        serde_json::from_str(content).map_err(|e| format!("解析 Claude 凭证失败: {e}"))?;
    let oauth = val
        .get("claudeAiOauth")
        .ok_or_else(|| "Claude 凭证缺少 claudeAiOauth 字段".to_string())?;
    let access_token = oauth
        .get("accessToken")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "Claude 凭证缺少 accessToken".to_string())?
        .to_string();
    let expires_at_ms = oauth
        .get("expiresAt")
        .and_then(|v| v.as_u64().or_else(|| v.as_f64().map(|f| f as u64)))
        .unwrap_or(0);
    let subscription_type = oauth
        .get("subscriptionType")
        .and_then(|v| v.as_str())
        .map(str::to_string);
    Ok((access_token, expires_at_ms, subscription_type))
}

/// Read the credential JSON from the macOS login keychain via the `security`
/// CLI. May trigger a system authorization prompt; any failure (non-zero exit,
/// timeout, empty output) falls back to the file-based credential.
#[cfg(target_os = "macos")]
fn read_keychain_credentials() -> Option<String> {
    use std::io::Read as _;
    use std::process::{Command, Stdio};

    let mut child = Command::new("security")
        .args(["find-generic-password", "-s", CLAUDE_KEYCHAIN_SERVICE, "-w"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                if !status.success() {
                    return None;
                }
                let mut out = String::new();
                child.stdout.take()?.read_to_string(&mut out).ok()?;
                let trimmed = out.trim();
                if trimmed.is_empty() {
                    return None;
                }
                return Some(trimmed.to_string());
            }
            Ok(None) => {
                if std::time::Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return None;
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            Err(_) => return None,
        }
    }
}

#[cfg(not(target_os = "macos"))]
fn read_keychain_credentials() -> Option<String> {
    None
}

/// Read the raw credential JSON from keychain or `.credentials.json`, without
/// the `CLAUDE_CODE_OAUTH_TOKEN` env override (which has no full JSON to save).
/// Used by the account-switch save path.
fn read_claude_oauth_credentials_raw() -> Option<String> {
    if let Some(raw) = read_keychain_credentials() {
        return Some(raw);
    }
    let path = claude_config_dir()?.join(".credentials.json");
    std::fs::read_to_string(path).ok()
}

fn resolve_claude_oauth() -> Result<(), String> {
    if std::env::var("CLAUDE_CODE_OAUTH_TOKEN").is_ok_and(|s| !s.trim().is_empty()) {
        return Ok(());
    }
    let raw = read_claude_oauth_credentials_raw().ok_or("未找到 Claude Code 登录凭证")?;
    parse_claude_credentials(&raw).map(|_| ())
}

/// Stable identity of the current official OAuth login: the
/// `oauthAccount.accountUuid`, falling back to the email. Returns `None` when
/// no usable OAuth credential exists (so token mode / signed-out stays
/// distinguishable).
fn claude_oauth_identity() -> Option<String> {
    resolve_claude_oauth().ok()?;
    read_claude_oauth_account().and_then(|a| a.account_uuid.or(a.email))
}

/// Whether the live Claude Code auth is an official OAuth login: settings.json
/// carries no env token, but OAuth credentials exist. Used to guard the
/// destructive clear/delete paths.
fn claude_oauth_active() -> bool {
    let has_token = agent_config_path("claude-code")
        .ok()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|c| serde_json::from_str::<serde_json::Value>(&c).ok())
        .and_then(|v| extract_claude_auth_token(&v))
        .is_some();
    !has_token && resolve_claude_oauth().is_ok()
}

/// Remove `env.ANTHROPIC_AUTH_TOKEN` from a settings.json document, preserving
/// every other field. A now-empty `env` object is dropped entirely.
fn remove_claude_env_token(content: &str) -> Result<String, String> {
    let mut val: serde_json::Value =
        serde_json::from_str(content).map_err(|e| format!("解析 settings.json 失败: {e}"))?;
    if let Some(obj) = val.as_object_mut() {
        let drop_env = match obj.get_mut("env").and_then(|e| e.as_object_mut()) {
            Some(env) => {
                env.remove("ANTHROPIC_AUTH_TOKEN");
                env.is_empty()
            }
            None => false,
        };
        if drop_env {
            obj.remove("env");
        }
    }
    serde_json::to_string_pretty(&val).map_err(|e| e.to_string())
}

/// Write a credential JSON back to the macOS keychain (`security
/// add-generic-password -U` upserts the Claude Code item). Returns false on
/// any failure so the caller falls back to the file-based credential.
#[cfg(target_os = "macos")]
fn write_keychain_credentials(json: &str) -> bool {
    use std::process::{Command, Stdio};

    let user = std::env::var("USER")
        .ok()
        .filter(|u| !u.trim().is_empty())
        .unwrap_or_else(|| "claude".to_string());
    Command::new("security")
        .args([
            "add-generic-password",
            "-U",
            "-s",
            CLAUDE_KEYCHAIN_SERVICE,
            "-a",
            &user,
            "-w",
            json,
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
}

#[cfg(not(target_os = "macos"))]
fn write_keychain_credentials(_json: &str) -> bool {
    false
}

/// Persist an OAuth credential JSON so Claude Code picks it up: macOS keychain
/// first, atomically-written `.credentials.json` (mode 0600) otherwise. This
/// is the only place Agent Hub ever *writes* Claude OAuth credentials.
fn write_claude_oauth_credentials(json: &str) -> Result<(), String> {
    // Light validation: never write back something Claude Code cannot parse.
    parse_claude_credentials(json)?;

    if write_keychain_credentials(json) {
        return Ok(());
    }

    let dir = claude_config_dir().ok_or_else(|| "无法确定用户主目录".to_string())?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let path = dir.join(".credentials.json");
    let tmp = dir.join(".credentials.json.tmp");
    std::fs::write(&tmp, json.as_bytes()).map_err(|e| format!("写入 Claude 凭证失败: {e}"))?;
    crate::paths::replace_file(&tmp, &path).map_err(|e| format!("写入 Claude 凭证失败: {e}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

async fn fetch_codex_tray_snapshot() -> Result<CodexTraySnapshot, String> {
    let usage = get_codex_usage().await?;
    let now = usage_unix_now();
    Ok(CodexTraySnapshot {
        usage,
        last_query_at: now,
    })
}

/// Shared Codex usage snapshot for the Accounts view and tray popup.
///
/// When `force` is false/omitted, returns the in-memory cache if it is younger
/// than 10 minutes. Manual refresh buttons should pass `force: true`.
#[tauri::command]
pub async fn get_codex_tray_usage(force: Option<bool>) -> Result<CodexTraySnapshot, String> {
    let force = force.unwrap_or(false);
    let now = usage_unix_now();
    if !force {
        if let Ok(guard) = CODEX_USAGE_CACHE.lock() {
            if let Some(entry) = guard.as_ref() {
                if usage_cache_is_fresh(entry.fetched_at, now) {
                    let mut snapshot = entry.data.clone();
                    apply_codex_snapshot_timers(&mut snapshot, now);
                    return Ok(snapshot);
                }
            }
        }
    }

    let snapshot = fetch_codex_tray_snapshot().await?;
    if let Ok(mut guard) = CODEX_USAGE_CACHE.lock() {
        *guard = Some(UsageCacheEntry {
            fetched_at: snapshot.last_query_at,
            data: snapshot.clone(),
        });
    }
    Ok(snapshot)
}

#[cfg(test)]
mod tests {
    use super::*;

    // A minimal JWT: header.payload.signature, where the payload is
    // base64url-no-pad of {"email":"user@example.com","name":"Test User"}.
    fn jwt(email: &str) -> String {
        let payload = format!(r#"{{"email":"{email}","name":"Test User"}}"#);
        let b64 = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(payload);
        format!("header.{b64}.signature")
    }

    #[test]
    fn decode_jwt_payload_reads_email() {
        let tok = jwt("someone@gmail.com");
        let p = decode_jwt_payload(&tok).expect("payload decodes");
        assert_eq!(p["email"].as_str(), Some("someone@gmail.com"));
        assert_eq!(p["name"].as_str(), Some("Test User"));
    }

    #[test]
    fn decode_jwt_payload_rejects_garbage() {
        assert!(decode_jwt_payload("not-a-jwt").is_none());
        assert!(decode_jwt_payload("only.onepart").is_none());
        assert!(decode_jwt_payload("").is_none());
    }

    const CODEX_AUTH: &str = r#"{
        "tokens": {
            "id_token": "PLACEHOLDER",
            "access_token": "sk-1234567890abcdef",
            "refresh_token": "rt",
            "account_id": "acct-abc-123"
        },
        "account_id": "acct-abc-123"
    }"#;

    #[test]
    fn codex_identity_uses_account_id() {
        let id = extract_account_identity("codex", CODEX_AUTH);
        assert_eq!(id.as_deref(), Some("acct-abc-123"));
    }

    #[test]
    fn codex_profile_pool_is_disabled() {
        assert_eq!(agent_slug("codex").unwrap_err(), "unknown_agent_type:codex");
    }

    #[test]
    fn codex_identity_prefers_tokens_account_id() {
        let content = r#"{"tokens":{"account_id":"from-tokens"},"account_id":"from-top"}"#;
        let id = extract_account_identity("codex", content);
        assert_eq!(id.as_deref(), Some("from-tokens"));
    }

    #[test]
    fn codex_identity_falls_back_to_top_level_account_id() {
        let content = r#"{"account_id":"from-top"}"#;
        let id = extract_account_identity("codex", content);
        assert_eq!(id.as_deref(), Some("from-top"));
    }

    #[test]
    fn codex_name_reads_email_from_id_token() {
        let content = CODEX_AUTH.replace("PLACEHOLDER", &jwt("worker@corp.com"));
        let name = extract_account_name("codex", &content);
        assert_eq!(name.as_deref(), Some("worker@corp.com"));
    }

    #[test]
    fn codex_name_none_without_id_token() {
        let content = r#"{"tokens":{"account_id":"x"},"account_id":"x"}"#;
        assert!(extract_account_name("codex", content).is_none());
    }

    #[test]
    fn claude_identity_is_the_auth_token() {
        let content = r#"{"env":{"ANTHROPIC_AUTH_TOKEN":"sk-ant-xyz123"}}"#;
        let id = extract_account_identity("claude-code", content);
        assert_eq!(id.as_deref(), Some("sk-ant-xyz123"));
        assert_eq!(
            extract_key("claude-code", content).as_deref(),
            Some("sk-ant-xyz123")
        );
    }

    #[test]
    fn claude_identity_ignores_api_key_only_configs() {
        let content = r#"{"env":{"ANTHROPIC_API_KEY":"sk-ant-xyz123"}}"#;
        assert!(extract_account_identity("claude-code", content).is_none());
        assert!(extract_key("claude-code", content).is_none());
    }

    #[test]
    fn claude_name_is_never_derived() {
        let content = r#"{"env":{"ANTHROPIC_AUTH_TOKEN":"sk-ant-xyz123"}}"#;
        assert!(extract_account_name("claude-code", content).is_none());
    }

    #[test]
    fn extract_identity_invalid_json_returns_none() {
        assert!(extract_account_identity("codex", "not json").is_none());
        assert!(extract_account_identity("claude-code", "not json").is_none());
    }

    // --- Claude Code OAuth credentials + usage mapping ---

    const CLAUDE_CREDENTIALS: &str = r#"{
        "claudeAiOauth": {
            "accessToken": "sk-ant-oat01-test-token",
            "refreshToken": "sk-ant-ort01-test-refresh",
            "expiresAt": 1893456000000,
            "scopes": ["user:inference", "user:profile"],
            "subscriptionType": "max"
        }
    }"#;

    #[test]
    fn claude_credentials_parse_nested_oauth_block() {
        let (token, expires_at_ms, subscription) =
            parse_claude_credentials(CLAUDE_CREDENTIALS).expect("should parse");
        assert_eq!(token, "sk-ant-oat01-test-token");
        assert_eq!(expires_at_ms, 1_893_456_000_000);
        assert_eq!(subscription.as_deref(), Some("max"));
    }

    #[test]
    fn claude_credentials_missing_fields_error() {
        // Missing the claudeAiOauth wrapper entirely.
        assert!(parse_claude_credentials(r#"{"other": true}"#).is_err());
        // Wrapper present but no accessToken.
        assert!(parse_claude_credentials(r#"{"claudeAiOauth": {"expiresAt": 1}}"#).is_err());
        // Empty accessToken is rejected too.
        assert!(parse_claude_credentials(r#"{"claudeAiOauth": {"accessToken": "  "}}"#).is_err());
        // Not JSON at all.
        assert!(parse_claude_credentials("not json").is_err());
    }

    // --- Claude Code switch: profile kind + env token removal ---

    #[test]
    fn profile_meta_defaults_kind_to_token() {
        // Profiles saved before OAuth support have no kind field.
        let meta: ProfileMeta =
            serde_json::from_str(r#"{"id":"abc","note":"work","saved_at":"2026-01-01T00:00:00Z"}"#)
                .expect("old meta.json should still parse");
        assert_eq!(meta.kind, "token");
        assert_eq!(meta.identity, None);

        let oauth_meta: ProfileMeta = serde_json::from_str(
            r#"{"id":"abc","note":"me@example.com","saved_at":"2026-01-01T00:00:00Z","kind":"oauth","identity":"uuid-1"}"#,
        )
        .expect("oauth meta should parse");
        assert_eq!(oauth_meta.kind, "oauth");
        assert_eq!(oauth_meta.identity.as_deref(), Some("uuid-1"));
    }

    #[test]
    fn oauth_profile_content_has_no_token_identity() {
        // A stored OAuth credential JSON must not be mistaken for a token
        // profile: identity comes from meta.json instead.
        assert!(extract_account_identity("claude-code", CLAUDE_CREDENTIALS).is_none());
        assert!(extract_key("claude-code", CLAUDE_CREDENTIALS).is_none());
    }

    #[test]
    fn remove_claude_env_token_preserves_other_fields() {
        let settings = r#"{
            "model": "opus",
            "env": {
                "ANTHROPIC_AUTH_TOKEN": "sk-ant-xyz123",
                "ANTHROPIC_BASE_URL": "https://proxy.example.com"
            },
            "hooks": {"stop": []}
        }"#;
        let stripped = remove_claude_env_token(settings).expect("should strip");
        let val: serde_json::Value = serde_json::from_str(&stripped).unwrap();
        assert!(val
            .get("env")
            .and_then(|e| e.get("ANTHROPIC_AUTH_TOKEN"))
            .is_none());
        assert_eq!(
            val.get("env")
                .and_then(|e| e.get("ANTHROPIC_BASE_URL"))
                .and_then(|v| v.as_str()),
            Some("https://proxy.example.com")
        );
        assert_eq!(val.get("model").and_then(|v| v.as_str()), Some("opus"));
        assert!(val.get("hooks").is_some());
    }

    #[test]
    fn remove_claude_env_token_drops_empty_env() {
        let settings = r#"{"env": {"ANTHROPIC_AUTH_TOKEN": "sk-ant-xyz123"}}"#;
        let stripped = remove_claude_env_token(settings).expect("should strip");
        let val: serde_json::Value = serde_json::from_str(&stripped).unwrap();
        assert!(val.get("env").is_none());
    }

    #[test]
    fn remove_claude_env_token_noop_without_token() {
        let settings = r#"{"model": "opus"}"#;
        let stripped = remove_claude_env_token(settings).expect("should strip");
        let val: serde_json::Value = serde_json::from_str(&stripped).unwrap();
        assert_eq!(val.get("model").and_then(|v| v.as_str()), Some("opus"));
        assert!(remove_claude_env_token("not json").is_err());
    }
}
