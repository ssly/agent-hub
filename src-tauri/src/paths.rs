//! Cross-platform filesystem path helpers.
//!
//! All platform-specific path handling lives here so the rest of the codebase
//! stays platform-agnostic:
//!
//! - [`join_relative`] — join multi-segment relative paths without mixing
//!   `/` and `\` in displayed paths on Windows.
//! - [`home_dir`] — home directory with a platform-appropriate fallback.
//! - [`replace_file`] — atomic replace that also works on Windows, where
//!   `fs::rename` refuses to overwrite an existing target.

use std::path::{Path, PathBuf};

/// Normalize a project/cwd path for session UI, path filters, and resume `cd`.
///
/// Agents persist paths in platform-specific shapes. On Windows that often
/// includes extended-length prefixes (`\\?\`), `file://` URIs, or POSIX-style
/// drive roots (`/D:/Coding`). This returns a stable display form or `None`
/// when the value is empty/whitespace only.
///
/// Unix absolute paths without a drive letter are left largely intact so macOS
/// session paths keep working.
pub fn normalize_project_path_display(value: &str) -> Option<String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return None;
    }
    let without_uri = strip_file_uri(trimmed);
    let decoded = percent_decode_path(&without_uri);
    let normalized = normalize_windows_path_shape(&decoded);
    let cleaned = normalized.trim();
    if cleaned.is_empty() {
        None
    } else {
        Some(cleaned.to_string())
    }
}

/// Compare two project paths for equality after normalization.
///
/// Handles differences in trailing slashes, URI schemes (`file://`), percent-encoding,
/// Windows backslashes / drive roots, and case-insensitivity on Windows.
pub fn paths_match(a: &str, b: &str) -> bool {
    let norm_a = normalize_project_path_display(a).unwrap_or_else(|| a.trim().to_string());
    let norm_b = normalize_project_path_display(b).unwrap_or_else(|| b.trim().to_string());
    if norm_a.is_empty() || norm_b.is_empty() {
        return norm_a == norm_b;
    }
    let clean_a = norm_a.trim_end_matches(['/', '\\']);
    let clean_b = norm_b.trim_end_matches(['/', '\\']);
    #[cfg(target_os = "windows")]
    {
        clean_a.eq_ignore_ascii_case(clean_b)
    }
    #[cfg(not(target_os = "windows"))]
    {
        clean_a == clean_b
    }
}

fn strip_file_uri(input: &str) -> String {
    let Some(after_scheme) = input
        .strip_prefix("file://")
        .or_else(|| input.strip_prefix("FILE://"))
    else {
        return input.to_string();
    };
    // file:///C:/x → /C:/x ; file://localhost/C:/x → /C:/x after localhost strip
    let after_host = after_scheme
        .strip_prefix("localhost")
        .or_else(|| after_scheme.strip_prefix("LOCALHOST"))
        .unwrap_or(after_scheme);
    after_host.to_string()
}

fn percent_decode_path(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(h), Some(l)) = (from_hex(bytes[i + 1]), from_hex(bytes[i + 2])) {
                out.push((h << 4) | l);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn from_hex(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn normalize_windows_path_shape(input: &str) -> String {
    let mut s = input.to_string();

    // Extended-length / device prefixes from Win32 APIs (Codex cwd etc.).
    // \\?\C:\Users\…  //?/C:/Users/…  \?\C:\Users\… (sometimes shown that way)
    const EXTENDED: &[&str] = &[r"\\?\", r"//?/", r"\?\", r"/?/"];
    for prefix in EXTENDED {
        if let Some(rest) = s.strip_prefix(prefix) {
            // Extended UNC must be handled before dropping the device prefix.
            s = match rest.strip_prefix(r"UNC\").or_else(|| rest.strip_prefix("UNC/")) {
                Some(share) => format!(r"\\{share}"),
                None => rest.to_string(),
            };
            break;
        }
    }

    // POSIX drive root: /D:/Coding or /D:\Coding → D:/… or D:\…
    if looks_like_posix_drive_root(&s) {
        s = s[1..].to_string();
    }

    // MSYS/Git-Bash: /c/Users/… → C:\Users\…
    if looks_like_msys_drive_path(&s) {
        let drive = (s.as_bytes()[1] as char).to_ascii_uppercase();
        let rest = s[3..].replace('/', "\\");
        return format!("{drive}:\\{rest}");
    }

    if is_windows_path_like(&s) {
        s = s.replace('/', "\\");
        // Uppercase drive letter: c:\… → C:\…
        if s.len() >= 2 && s.as_bytes()[1] == b':' {
            let mut chars: Vec<char> = s.chars().collect();
            chars[0] = chars[0].to_ascii_uppercase();
            s = chars.into_iter().collect();
        }
        s = collapse_win_backslashes(&s);
    }

    s
}

fn looks_like_posix_drive_root(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() >= 3 && b[0] == b'/' && b[1].is_ascii_alphabetic() && b[2] == b':'
}

fn looks_like_msys_drive_path(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() >= 3 && b[0] == b'/' && b[1].is_ascii_alphabetic() && b[2] == b'/'
}

fn is_windows_path_like(s: &str) -> bool {
    let b = s.as_bytes();
    // C:\ or C:/
    if b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':' {
        return true;
    }
    // UNC \\server\share
    if s.starts_with(r"\\") || s.starts_with("//") {
        return true;
    }
    false
}

/// Collapse duplicate `\` except keep a leading UNC `\\`.
fn collapse_win_backslashes(s: &str) -> String {
    let unc = s.starts_with(r"\\");
    let body = if unc { &s[2..] } else { s };
    let mut out = String::with_capacity(s.len());
    if unc {
        out.push_str(r"\\");
    }
    let mut prev_sep = false;
    for ch in body.chars() {
        if ch == '\\' {
            if !prev_sep {
                out.push('\\');
            }
            prev_sep = true;
        } else {
            out.push(ch);
            prev_sep = false;
        }
    }
    out
}

/// Join `base` with a relative path that may use either `/` or `\` as
/// separator. We split on *both* and join each non-empty segment separately,
/// so on Windows we don't end up with mixed-separator paths like
/// `C:\Users\xxx\.claude/skills` (which `base.join(".claude/skills")` would
/// produce, because the whole string is treated as a single component).
pub fn join_relative(base: PathBuf, rel: &str) -> PathBuf {
    let mut out = base;
    for seg in rel.split(['/', '\\']) {
        if !seg.is_empty() {
            out = out.join(seg);
        }
    }
    out
}

/// Home directory with a platform-appropriate last-resort fallback:
/// `/` on macOS/Linux, the root of the current drive on Windows.
pub fn home_dir() -> PathBuf {
    dirs::home_dir().unwrap_or_else(|| PathBuf::from(std::path::MAIN_SEPARATOR_STR))
}

/// Push `candidate` into `list` if an equivalent path is not already present.
/// Compares case-insensitively and ignores trailing separators on Windows.
pub fn push_unique_path(list: &mut Vec<PathBuf>, candidate: PathBuf) {
    #[cfg(target_os = "windows")]
    {
        let key = candidate
            .to_string_lossy()
            .replace('/', "\\")
            .trim_end_matches('\\')
            .to_ascii_lowercase();
        let exists = list.iter().any(|existing| {
            existing
                .to_string_lossy()
                .replace('/', "\\")
                .trim_end_matches('\\')
                .eq_ignore_ascii_case(&key)
        });
        if !exists {
            list.push(candidate);
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        if !list.contains(&candidate) {
            list.push(candidate);
        }
    }
}

/// Expand an environment-variable path string: trims whitespace/quotes, expands
/// a leading `~`, and converts MSYS `/c/...` shapes when present.
pub fn expand_env_path(raw: &str) -> Option<PathBuf> {
    let trimmed = raw
        .trim()
        .trim_matches('"')
        .trim_matches('\'')
        .trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed == "~" {
        return dirs::home_dir();
    }
    if let Some(rest) = trimmed
        .strip_prefix("~/")
        .or_else(|| trimmed.strip_prefix("~\\"))
    {
        return dirs::home_dir().map(|h| join_relative(h, rest));
    }
    #[cfg(target_os = "windows")]
    {
        let normalized = normalize_windows_path_shape(trimmed);
        return Some(PathBuf::from(normalized));
    }
    #[cfg(not(target_os = "windows"))]
    {
        Some(PathBuf::from(trimmed))
    }
}

/// Candidate user home directories in priority order.
///
/// On Windows, `dirs::home_dir()` queries Win32 `FOLDERID_Profile` and ignores
/// `USERPROFILE` / `HOME` overrides (common under Git Bash, Scoop, or custom
/// profiles). Checking `USERPROFILE` and `HOME` after `dirs::home_dir()` keeps
/// standard profiles first while still finding agents that follow env vars.
pub fn home_dir_candidates() -> Vec<PathBuf> {
    let mut homes = Vec::new();
    if let Some(home) = dirs::home_dir() {
        push_unique_path(&mut homes, home);
    }
    #[cfg(target_os = "windows")]
    {
        for var in ["USERPROFILE", "HOME"] {
            if let Ok(raw) = std::env::var(var) {
                if let Some(path) = expand_env_path(&raw) {
                    if path.is_absolute() {
                        push_unique_path(&mut homes, path);
                    }
                }
            }
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        if homes.is_empty() {
            if let Ok(raw) = std::env::var("HOME") {
                if let Some(path) = expand_env_path(&raw) {
                    push_unique_path(&mut homes, path);
                }
            }
        }
    }
    homes
}

/// Candidate Claude Code config directories (`CLAUDE_CONFIG_DIR` entries first,
/// then `<home>/.claude` for every candidate home directory).
pub fn claude_config_dirs() -> Vec<PathBuf> {
    let mut dirs_out = Vec::new();
    if let Ok(raw) = std::env::var("CLAUDE_CONFIG_DIR") {
        let entries: Vec<&str> = if cfg!(target_os = "windows") {
            raw.split(';').collect()
        } else {
            vec![raw.as_str()]
        };
        for entry in entries {
            if let Some(path) = expand_env_path(entry) {
                push_unique_path(&mut dirs_out, path);
            }
        }
    }
    for home in home_dir_candidates() {
        push_unique_path(&mut dirs_out, home.join(".claude"));
    }
    dirs_out
}

/// Primary Claude Code config directory for skills/hooks/MCP presence.
/// Prefers the first existing candidate (respecting `CLAUDE_CONFIG_DIR` and
/// Windows `USERPROFILE`/`HOME`), falling back to the first configured entry.
pub fn primary_claude_config_dir() -> PathBuf {
    let candidates = claude_config_dirs();
    candidates
        .iter()
        .find(|p| p.exists())
        .cloned()
        .or_else(|| candidates.into_iter().next())
        .unwrap_or_else(|| home_dir().join(".claude"))
}

/// Candidate Kiro home directories (`KIRO_HOME` overrides first, then
/// `<home>/.kiro` for every candidate home directory).
pub fn kiro_home_dirs() -> Vec<PathBuf> {
    let mut dirs_out = Vec::new();
    if let Ok(raw) = std::env::var("KIRO_HOME") {
        if let Some(path) = expand_env_path(&raw) {
            let is_dot_kiro = path
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.eq_ignore_ascii_case(".kiro"));
            if is_dot_kiro {
                push_unique_path(&mut dirs_out, path);
            } else {
                // Kiro CLI docs/binary treat KIRO_HOME as parent of `.kiro` in some
                // paths and directly as the Kiro root in others; probe both.
                push_unique_path(&mut dirs_out, path.join(".kiro"));
                push_unique_path(&mut dirs_out, path);
            }
        }
    }
    for home in home_dir_candidates() {
        push_unique_path(&mut dirs_out, home.join(".kiro"));
    }
    dirs_out
}

/// Format a home-relative path for UI display using platform-native conventions:
/// `%USERPROFILE%\.claude` on Windows, `~/.claude` on macOS/Linux.
pub fn format_user_dir_display(rel_from_home: &str) -> String {
    let trimmed = rel_from_home.trim_matches(['/', '\\']);
    #[cfg(target_os = "windows")]
    {
        if trimmed.is_empty() {
            "%USERPROFILE%".to_string()
        } else {
            format!("%USERPROFILE%\\{}", trimmed.replace('/', "\\"))
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        if trimmed.is_empty() {
            "~".to_string()
        } else {
            format!("~/{}", trimmed.replace('\\', "/"))
        }
    }
}

#[cfg(any(target_os = "windows", test))]
fn windows_display_prefix(path: &str, base: &str, variable: &str) -> Option<String> {
    let base = base.trim_end_matches(['\\', '/']);
    // Different Unicode user names can put this index inside a UTF-8 character.
    let (prefix, rest) = path.split_at_checked(base.len())?;
    if !base.is_empty()
        && prefix.eq_ignore_ascii_case(base)
        && (rest.is_empty() || rest.starts_with(['\\', '/']))
    {
        return Some(format!("{variable}{}", rest.replace('/', "\\")));
    }
    None
}

/// Format a resolved agent directory for compact UI display, abbreviating
/// standard home / AppData prefixes on Windows while keeping custom paths clear.
pub fn format_resolved_dir_display(default_rel_from_home: &str, resolved: Option<&Path>) -> String {
    let Some(resolved) = resolved else {
        return format_user_dir_display(default_rel_from_home);
    };
    #[cfg(target_os = "windows")]
    {
        let resolved_str = resolved.display().to_string();
        for (env_name, env_val) in [
            ("%LOCALAPPDATA%", std::env::var("LOCALAPPDATA").ok()),
            ("%APPDATA%", std::env::var("APPDATA").ok()),
            (
                "%USERPROFILE%",
                dirs::home_dir().map(|p| p.display().to_string()),
            ),
        ] {
            if let Some(base) = env_val {
                if let Some(display) = windows_display_prefix(&resolved_str, &base, env_name) {
                    return display;
                }
            }
        }
        resolved_str
    }
    #[cfg(not(target_os = "windows"))]
    {
        if let Some(home) = dirs::home_dir() {
            if let Ok(rel) = resolved.strip_prefix(&home) {
                let rel_str = rel.to_string_lossy().replace('\\', "/");
                return if rel_str.is_empty() {
                    "~".to_string()
                } else {
                    format!("~/{rel_str}")
                };
            }
        }
        let s = resolved.display().to_string();
        if s.is_empty() {
            format_user_dir_display(default_rel_from_home)
        } else {
            s
        }
    }
}

/// Replace the regular file `target` with `from`, atomically where the
/// platform allows it.
///
/// On macOS/Linux this is a plain `rename`, which overwrites `target`. On
/// Windows `rename` fails when `target` exists, so the existing file is first
/// moved aside as a backup and restored if the replacement fails.
pub fn replace_file(from: &Path, target: &Path) -> std::io::Result<()> {
    #[cfg(not(target_os = "windows"))]
    {
        std::fs::rename(from, target)
    }
    #[cfg(target_os = "windows")]
    {
        if !target.exists() {
            return std::fs::rename(from, target);
        }
        let mut backup_name = target
            .file_name()
            .map(|name| name.to_os_string())
            .unwrap_or_default();
        backup_name.push(format!(".bak-{}", uuid::Uuid::new_v4()));
        let backup = target.with_file_name(backup_name);
        std::fs::rename(target, &backup)?;
        match std::fs::rename(from, target) {
            Ok(()) => {
                let _ = std::fs::remove_file(&backup);
                Ok(())
            }
            Err(error) => {
                let _ = std::fs::rename(&backup, target);
                Err(error)
            }
        }
    }
}

/// Clean an absolute canonical path by stripping Windows extended-length prefixes
/// (`\\?\` or `\\?\UNC\`), producing a standard path usable by external CLI tools.
pub fn clean_canonical_path(path: &Path) -> PathBuf {
    #[cfg(windows)]
    {
        let s = path.to_string_lossy();
        if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
            PathBuf::from(format!(r"\\{}", rest))
        } else if let Some(rest) = s.strip_prefix(r"\\?\") {
            PathBuf::from(rest)
        } else {
            path.to_path_buf()
        }
    }
    #[cfg(not(windows))]
    {
        path.to_path_buf()
    }
}

/// Create a directory link pointing from `link` to `target`.
///
/// On Unix (macOS/Linux), creates a standard POSIX symlink.
/// On Windows, creates an NTFS Directory Junction, which requires **no Administrator privileges**
/// and **no Developer Mode**. If junction creation fails, falls back to `cmd /c mklink /J`
/// and then `symlink_dir`.
pub fn create_dir_link(target: &Path, link: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(target, link)
    }
    #[cfg(windows)]
    {
        // Try native junction first (no UAC / elevation needed).
        if let Ok(()) = junction::create(target, link) {
            return Ok(());
        }

        // Fallback 1: cmd /c mklink /J (built into Windows cmd since 2000)
        let status = std::process::Command::new("cmd")
            .args(&["/c", "mklink", "/J", &link.to_string_lossy(), &target.to_string_lossy()])
            .status();
        if let Ok(s) = status {
            if s.success() {
                return Ok(());
            }
        }

        // Fallback 2: symlink_dir (succeeds if Developer Mode is enabled)
        std::os::windows::fs::symlink_dir(target, link)
    }
}

/// Safely remove a directory link (symlink or junction) without deleting target directory contents.
pub fn remove_dir_link(path: &Path) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        // On Windows, directory junctions and directory symlinks MUST be removed via remove_dir.
        // fs::remove_file on a directory reparse point returns PermissionDenied or InvalidParameter.
        if path.is_dir() {
            std::fs::remove_dir(path)
        } else {
            std::fs::remove_file(path)
        }
    }
    #[cfg(unix)]
    {
        std::fs::remove_file(path)
    }
}

pub fn is_directory_link(path: &Path) -> bool {
    #[cfg(windows)]
    if junction::exists(path).unwrap_or(false) {
        return true;
    }
    path.is_symlink()
}

/// The old item stays outside temporary storage until the replacement succeeds.
/// Even if rollback itself fails, the error identifies the retained backup.
pub fn install_prepared(from: &Path, target: &Path, overwrite: bool) -> std::io::Result<()> {
    let backup = target.with_file_name(format!(".agent-hub-old-{}", uuid::Uuid::new_v4()));
    let occupied = match target.symlink_metadata() {
        Ok(_) => true,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => false,
        Err(e) => return Err(e),
    };
    if occupied {
        if !overwrite {
            return Err(std::io::ErrorKind::AlreadyExists.into());
        }
        std::fs::rename(target, &backup)?;
    }
    if let Err(err) = std::fs::rename(from, target) {
        if occupied {
            std::fs::rename(&backup, target).map_err(|rollback| {
                std::io::Error::other(format!(
                    "{err}. Restore {} manually ({rollback})",
                    backup.display()
                ))
            })?;
        }
        return Err(err);
    }
    if occupied {
        let cleanup = if is_directory_link(&backup) {
            remove_dir_link(&backup)
        } else if backup.is_dir() {
            std::fs::remove_dir_all(&backup)
        } else {
            std::fs::remove_file(&backup)
        };
        if let Err(err) = cleanup {
            log::warn!("Retained backup {}: {err}", backup.display());
        }
    }
    Ok(())
}

/// Preserve file permissions, symlink destinations and unrelated external edits.
pub fn write_checked(path: &Path, before: Option<&str>, content: &str) -> Result<(), String> {
    use std::io::Write;
    let target = if path.is_symlink() {
        path.canonicalize().map_err(|e| e.to_string())?
    } else {
        path.to_owned()
    };
    let parent = target.parent().ok_or("Missing parent")?;
    std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let mut file = tempfile::NamedTempFile::new_in(parent).map_err(|e| e.to_string())?;
    file.write_all(content.as_bytes())
        .map_err(|e| e.to_string())?;
    if before.is_some() {
        let mode = target.metadata().map_err(|e| e.to_string())?.permissions();
        file.as_file()
            .set_permissions(mode)
            .map_err(|e| e.to_string())?;
    }
    file.as_file().sync_all().map_err(|e| e.to_string())?;
    if before.is_none() {
        file.persist_noclobber(target).map_err(|e| e.to_string())?;
    } else {
        let current = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
        if Some(current.as_str()) != before {
            return Err("config_changed".into());
        }
        file.persist(target).map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_strips_extended_prefix() {
        assert_eq!(
            normalize_project_path_display(r"\\?\C:\Users\liuyang\.codex\worktrees\x"),
            Some(r"C:\Users\liuyang\.codex\worktrees\x".to_string())
        );
        assert_eq!(
            normalize_project_path_display(r"\?\C:\Users\liuyang"),
            Some(r"C:\Users\liuyang".to_string())
        );
    }

    #[test]
    fn normalize_posix_drive_and_file_uri() {
        assert_eq!(
            normalize_project_path_display("/D:/Coding/portal-master-web"),
            Some(r"D:\Coding\portal-master-web".to_string())
        );
        assert_eq!(
            normalize_project_path_display("file:///D:/Task"),
            Some(r"D:\Task".to_string())
        );
        assert_eq!(
            normalize_project_path_display("file:///C:/Users/liuyang/Documents"),
            Some(r"C:\Users\liuyang\Documents".to_string())
        );
        assert_eq!(
            normalize_project_path_display(r"c:\Users\liuyang\Downloads"),
            Some(r"C:\Users\liuyang\Downloads".to_string())
        );
    }

    #[test]
    fn normalize_msys_and_unix_unchanged() {
        assert_eq!(
            normalize_project_path_display("/c/Users/demo/proj"),
            Some(r"C:\Users\demo\proj".to_string())
        );
        assert_eq!(
            normalize_project_path_display("/Users/demo/projects/app"),
            Some("/Users/demo/projects/app".to_string())
        );
        assert_eq!(normalize_project_path_display("   "), None);
    }

    #[test]
    fn failed_install_rolls_back_and_stale_file_is_not_replaced() {
        let tmp = tempfile::tempdir().unwrap();
        let existing = tmp.path().join("existing");
        std::fs::write(&existing, "unchanged").unwrap();
        assert!(install_prepared(&tmp.path().join("missing"), &existing, true).is_err());
        assert!(write_checked(&existing, Some("old"), "wrong").is_err());
        assert!(write_checked(&existing, None, "wrong").is_err());
        assert_eq!(std::fs::read_to_string(existing).unwrap(), "unchanged");
    }

    #[test]
    fn paths_match_handles_slashes_and_schemes() {
        assert!(paths_match("/Users/demo/app", "/Users/demo/app"));
        assert!(paths_match("/Users/demo/app/", "/Users/demo/app"));
        assert!(paths_match("file:///Users/demo/app", "/Users/demo/app/"));
        assert!(paths_match(
            "file:///Users/demo/my%20app",
            "/Users/demo/my app"
        ));
        assert!(!paths_match("/Users/demo/app1", "/Users/demo/app2"));
    }

    #[test]
    fn join_relative_splits_both_separators() {
        let base = PathBuf::from("/base");
        assert_eq!(
            join_relative(base.clone(), ".claude/skills"),
            PathBuf::from("/base").join(".claude").join("skills")
        );
        assert_eq!(
            join_relative(base.clone(), r"AppData\Roaming\npm"),
            PathBuf::from("/base")
                .join("AppData")
                .join("Roaming")
                .join("npm")
        );
        // Mixed separators and empty segments collapse cleanly.
        assert_eq!(
            join_relative(base, "a//b\\c"),
            PathBuf::from("/base").join("a").join("b").join("c")
        );
    }

    #[test]
    fn home_dir_is_not_empty() {
        assert!(!home_dir().as_os_str().is_empty());
    }

    #[test]
    fn replace_file_writes_new_target() {
        let dir = tempfile::tempdir().unwrap();
        let from = dir.path().join("new");
        let target = dir.path().join("target");
        std::fs::write(&from, b"new-content").unwrap();
        replace_file(&from, &target).unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), b"new-content");
        assert!(!from.exists());
    }

    #[test]
    fn replace_file_overwrites_existing_target() {
        let dir = tempfile::tempdir().unwrap();
        let from = dir.path().join("new");
        let target = dir.path().join("target");
        std::fs::write(&target, b"old-content").unwrap();
        std::fs::write(&from, b"new-content").unwrap();
        replace_file(&from, &target).unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), b"new-content");
        // No backup files left behind.
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn clean_canonical_path_handles_prefixes() {
        let p = Path::new(r"\\?\C:\Users\demo\project");
        let cleaned = clean_canonical_path(p);
        #[cfg(windows)]
        assert_eq!(cleaned, PathBuf::from(r"C:\Users\demo\project"));
        #[cfg(not(windows))]
        assert_eq!(cleaned, PathBuf::from(r"\\?\C:\Users\demo\project"));
    }

    #[test]
    fn dir_link_lifecycle() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("original_dir");
        let link = dir.path().join("linked_dir");
        std::fs::create_dir(&target).unwrap();
        std::fs::write(target.join("file.txt"), b"hello").unwrap();

        // Create directory link
        create_dir_link(&target, &link).unwrap();
        assert!(link.exists());
        assert_eq!(std::fs::read(link.join("file.txt")).unwrap(), b"hello");

        // Remove link: target contents must remain intact!
        remove_dir_link(&link).unwrap();
        assert!(!link.exists());
        assert!(target.exists());
        assert_eq!(std::fs::read(target.join("file.txt")).unwrap(), b"hello");
    }

    #[test]
    fn expand_env_path_trims_quotes_and_expands_tilde() {
        assert_eq!(expand_env_path("   "), None);
        assert_eq!(expand_env_path("\"\""), None);
        let expected = home_dir().join(".claude");
        assert_eq!(expand_env_path(" \"~/.claude\" "), Some(expected.clone()));
        assert_eq!(expand_env_path(r"~\.claude"), Some(expected));
    }

    #[test]
    fn format_user_dir_display_uses_platform_convention() {
        let formatted = format_user_dir_display(".claude");
        #[cfg(target_os = "windows")]
        assert_eq!(formatted, r"%USERPROFILE%\.claude");
        #[cfg(not(target_os = "windows"))]
        assert_eq!(formatted, "~/.claude");
    }
}

#[cfg(test)]
mod windows_session_paths {
    use super::*;

    #[test]
    fn windows_display_requires_a_complete_path_component() {
        assert_eq!(windows_display_prefix(r"C:\中文\路径", r"C:\ab", "%USERPROFILE%"), None);
        assert_eq!(windows_display_prefix(r"C:\user2\logs", r"C:\user", "%USERPROFILE%"), None);
        for (name, base) in [
            ("%USERPROFILE%", r"C:\Users\测试"),
            ("%APPDATA%", r"C:\Users\测试\AppData\Roaming"),
            ("%LOCALAPPDATA%", r"C:\Users\测试\AppData\Local"),
        ] {
            assert_eq!(windows_display_prefix(&format!("{base}/.claude"), base, name),
                Some(format!(r"{name}\.claude")));
        }
    }

    #[test]
    fn extended_unc_prefix_preserves_both_network_separators() {
        for path in [r"\\?\UNC\server\share\项目", "//?/UNC/server/share/项目"] {
            assert_eq!(
                normalize_project_path_display(path).as_deref(),
                Some(r"\\server\share\项目")
            );
        }
    }
}
