use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::paths::join_relative;

const RETENTION_SECS: u64 = 7 * 24 * 3600;

fn trash_dir() -> PathBuf {
    join_relative(
        dirs::home_dir().unwrap_or_else(|| PathBuf::from(".")),
        ".agent-hub/trash",
    )
}

fn skills_dir() -> PathBuf {
    trash_dir().join("skills")
}

fn index_path() -> PathBuf {
    trash_dir().join("index.json")
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn remove_path_any(path: &std::path::Path) -> Result<(), String> {
    let meta = fs::symlink_metadata(path).map_err(|e| e.to_string())?;
    if crate::paths::is_directory_link(path) {
        crate::paths::remove_dir_link(path).map_err(|e| e.to_string())
    } else if meta.is_dir() {
        fs::remove_dir_all(path).map_err(|e| e.to_string())
    } else {
        fs::remove_file(path).map_err(|e| e.to_string())
    }
}

fn make_id() -> String {
    use std::time::SystemTime;
    let t = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    format!("{:x}", t)
}

// --- Data types ---

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum TrashItemType {
    Skill,
    Mcp,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrashItem {
    pub id: String,
    pub item_type: TrashItemType,
    pub name: String,
    pub platform_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub original_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub original_config: Option<serde_json::Value>,
    pub deleted_at: u64,
}

// --- Index management ---

pub(crate) fn mutation_guard() -> Result<std::sync::MutexGuard<'static, ()>, String> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LOCK.lock().map_err(|e| e.to_string())
}

fn read_index() -> Result<Vec<TrashItem>, String> {
    let path = index_path();
    let content = match fs::read_to_string(&path) {
        Ok(c) => c,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e.to_string()),
    };
    let items: Vec<TrashItem> = serde_json::from_str(&content).map_err(|e| e.to_string())?;
    // Clean expired items
    let cutoff = now_secs().saturating_sub(RETENTION_SECS);
    let (valid, expired): (Vec<_>, Vec<_>) =
        items.into_iter().partition(|item| item.deleted_at > cutoff);
    for item in &expired {
        if matches!(item.item_type, TrashItemType::Skill) {
            let skill_path = skills_dir().join(&item.id);
            if skill_path.symlink_metadata().is_ok() {
                let _ = remove_path_any(&skill_path);
            }
        }
    }
    if !expired.is_empty() {
        save_index(&valid)?;
    }
    Ok(valid)
}

fn save_index(items: &[TrashItem]) -> Result<(), String> {
    let path = index_path();
    let before = match fs::read_to_string(&path) {
        Ok(s) => Some(s),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(e.to_string()),
    };
    let content = serde_json::to_string_pretty(items).map_err(|e| e.to_string())?;
    crate::paths::write_checked(&path, before.as_deref(), &content)
}

fn add_item(item: TrashItem) -> Result<(), String> {
    let mut items = read_index()?;
    items.push(item);
    save_index(&items)
}

pub(crate) fn remove_item(id: &str) -> Result<TrashItem, String> {
    let mut items = read_index()?;
    let pos = items
        .iter()
        .position(|i| i.id == id)
        .ok_or_else(|| format!("Item {} not found in trash", id))?;
    let item = items.remove(pos);
    save_index(&items)?;
    Ok(item)
}

// --- Move to trash ---

pub fn move_skill_to_trash(
    platform_id: &str,
    name: &str,
    folder: &str,
    original_path: &std::path::Path,
) -> Result<(), String> {
    let id = make_id();
    let dest = skills_dir().join(&id);
    fs::create_dir_all(dest.parent().ok_or("Cannot create skills trash dir")?)
        .map_err(|e| e.to_string())?;

    let _guard = mutation_guard()?;
    // Rename the link itself, including relative or dangling links.
    fs::rename(original_path, &dest).map_err(|e| format!("rename to trash: {e}"))?;
    let item = TrashItem {
        id,
        item_type: TrashItemType::Skill,
        name: name.to_string(),
        platform_id: platform_id.to_string(),
        folder: if folder.is_empty() {
            None
        } else {
            Some(folder.to_string())
        },
        original_path: Some(original_path.display().to_string()),
        original_config: None,
        deleted_at: now_secs(),
    };
    if let Err(error) = add_item(item) {
        fs::rename(&dest, original_path)
            .map_err(|e| format!("{error}. Restore {} manually ({e})", dest.display()))?;
        return Err(error);
    }
    Ok(())
}

pub(crate) fn move_mcp_to_trash(
    platform_id: &str,
    name: &str,
    config: serde_json::Value,
) -> Result<String, String> {
    let id = make_id();
    let item = TrashItem {
        id: id.clone(),
        item_type: TrashItemType::Mcp,
        name: name.to_string(),
        platform_id: platform_id.to_string(),
        folder: None,
        original_path: None,
        original_config: Some(config),
        deleted_at: now_secs(),
    };
    add_item(item)?;
    Ok(id)
}

// --- Restore ---

/// Restore a trash item to its original location. When the original path is
/// occupied again (user re-created a same-named skill after deleting), the
/// caller must choose: `overwrite = false` fails with the stable
/// `restore_conflict` marker so the UI can ask; `true` removes whatever sits
/// at the original path and puts the trashed version back.
#[cfg(test)]
fn restore_item(id: &str, overwrite: bool) -> Result<TrashItem, String> {
    restore_as(id, overwrite, None)
}

pub fn restore_as(id: &str, overwrite: bool, new_name: Option<&str>) -> Result<TrashItem, String> {
    let _guard = mutation_guard()?;
    let item = read_index()?
        .into_iter()
        .find(|item| item.id == id)
        .ok_or("Missing trash item")?;
    match item.item_type {
        TrashItemType::Skill => {
            if new_name.is_some() {
                return Err("Renaming a skill would require changing its manifest".into());
            }
            let from = skills_dir().join(&item.id);
            from.symlink_metadata().map_err(|e| e.to_string())?;
            let orig = PathBuf::from(item.original_path.as_ref().ok_or("Missing skill path")?);
            if orig.symlink_metadata().is_ok() && !overwrite {
                return Err("restore_conflict".into());
            }
            let parent = orig.parent().ok_or("Invalid skill path")?;
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            // Backward compatibility for the old symlink metadata layout.
            let marker = from.join(".symlink_target");
            if !crate::paths::is_directory_link(&from)
                && !from.join("SKILL.md").exists()
                && marker.is_file()
            {
                let link = fs::read_to_string(marker).map_err(|e| e.to_string())?;
                let stage = tempfile::tempdir_in(parent).map_err(|e| e.to_string())?;
                let ready = stage.path().join("link");
                crate::paths::create_dir_link(std::path::Path::new(&link), &ready)
                    .map_err(|e| e.to_string())?;
                crate::paths::install_prepared(&ready, &orig, overwrite)
                    .map_err(|e| e.to_string())?;
                let _ = fs::remove_dir_all(&from);
            } else {
                crate::paths::install_prepared(&from, &orig, overwrite)
                    .map_err(|e| e.to_string())?;
            }
        }
        TrashItemType::Mcp => {
            let config = item.original_config.clone().ok_or("Missing MCP config")?;
            let name = new_name.map(str::trim).unwrap_or(&item.name);
            crate::mcp::restore_mcp_server(
                &item.platform_id,
                name,
                config,
                overwrite && new_name.is_none(),
            )?;
        }
    }
    remove_item(id)?;
    Ok(item)
}

// --- Permanent delete ---

pub fn permanently_delete_item(id: &str) -> Result<(), String> {
    let _guard = mutation_guard()?;
    let mut items = read_index()?;
    let pos = items
        .iter()
        .position(|i| i.id == id)
        .ok_or_else(|| format!("Item {} not found in trash", id))?;
    let item = items[pos].clone();

    if matches!(item.item_type, TrashItemType::Skill) {
        let trash_skill_path = skills_dir().join(&item.id);
        if trash_skill_path.symlink_metadata().is_ok() {
            remove_path_any(&trash_skill_path)
                .map_err(|e| format!("remove trash path {}: {}", trash_skill_path.display(), e))?;
        }
    }

    items.remove(pos);
    save_index(&items)?;
    Ok(())
}

// --- Empty trash ---

pub fn empty_trash() -> Result<(), String> {
    let _guard = mutation_guard()?;
    let trash = trash_dir();
    if trash.exists() {
        remove_path_any(&trash)?;
    }
    Ok(())
}

// --- List ---

pub fn list_trash() -> Result<Vec<TrashItem>, String> {
    let _guard = mutation_guard()?;
    read_index()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::sync::Mutex;

    // Tests modify HOME env var which is not thread-safe; serialize them
    static TEST_LOCK: Mutex<()> = Mutex::new(());

    struct TestHomeGuard {
        _dir: tempfile::TempDir,
        orig_home: Option<std::ffi::OsString>,
    }

    impl TestHomeGuard {
        fn path(&self) -> &std::path::Path {
            self._dir.path()
        }
    }

    impl Drop for TestHomeGuard {
        fn drop(&mut self) {
            if let Some(ref orig) = self.orig_home {
                std::env::set_var("HOME", orig);
            } else {
                std::env::remove_var("HOME");
            }
        }
    }

    fn setup_test_trash() -> TestHomeGuard {
        let dir = tempfile::tempdir().unwrap();
        let orig_home = std::env::var_os("HOME");
        std::env::set_var("HOME", dir.path());
        TestHomeGuard {
            _dir: dir,
            orig_home,
        }
    }

    #[test]
    fn test_empty_trash() {
        let _guard = TEST_LOCK.lock().unwrap();
        let _dir = setup_test_trash();
        // Add a skill item
        let item = TrashItem {
            id: "test-id-1".to_string(),
            item_type: TrashItemType::Skill,
            name: "test-skill".to_string(),
            platform_id: "test-platform".to_string(),
            folder: None,
            original_path: Some("/tmp/test".to_string()),
            original_config: None,
            deleted_at: now_secs(),
        };
        add_item(item).unwrap();

        // Verify item exists
        assert_eq!(list_trash().unwrap().len(), 1);

        // Empty trash
        empty_trash().unwrap();

        // Verify trash is empty
        assert_eq!(list_trash().unwrap().len(), 0);
        assert!(!trash_dir().exists());
    }

    #[test]
    fn test_permanently_delete_item() {
        let _guard = TEST_LOCK.lock().unwrap();
        let _dir = setup_test_trash();
        // Add a skill item
        let item = TrashItem {
            id: "test-id-2".to_string(),
            item_type: TrashItemType::Skill,
            name: "test-skill".to_string(),
            platform_id: "test-platform".to_string(),
            folder: None,
            original_path: Some("/tmp/test".to_string()),
            original_config: None,
            deleted_at: now_secs(),
        };
        add_item(item).unwrap();

        // Create a fake skill directory
        let skill_dir = skills_dir().join("test-id-2");
        fs::create_dir_all(&skill_dir).unwrap();
        let mut file = fs::File::create(skill_dir.join("SKILL.md")).unwrap();
        file.write_all(b"test content").unwrap();

        // Verify item and directory exist
        assert_eq!(list_trash().unwrap().len(), 1);
        assert!(skill_dir.exists());

        // Permanently delete
        permanently_delete_item("test-id-2").unwrap();

        // Verify item and directory are gone
        assert_eq!(list_trash().unwrap().len(), 0);
        assert!(!skill_dir.exists());
    }

    #[test]
    fn test_permanently_delete_mcp_item() {
        let _guard = TEST_LOCK.lock().unwrap();
        let _dir = setup_test_trash();
        // Add an MCP item
        let item = TrashItem {
            id: "test-id-3".to_string(),
            item_type: TrashItemType::Mcp,
            name: "test-mcp".to_string(),
            platform_id: "test-platform".to_string(),
            folder: None,
            original_path: None,
            original_config: Some(serde_json::json!({"key": "value"})),
            deleted_at: now_secs(),
        };
        add_item(item).unwrap();

        // Verify item exists
        assert_eq!(list_trash().unwrap().len(), 1);

        // Permanently delete
        permanently_delete_item("test-id-3").unwrap();

        // Verify item is gone
        assert_eq!(list_trash().unwrap().len(), 0);
    }

    #[test]
    fn test_permanently_delete_skill_item_when_trash_path_is_file() {
        let _guard = TEST_LOCK.lock().unwrap();
        let _dir = setup_test_trash();

        let item = TrashItem {
            id: "test-id-4".to_string(),
            item_type: TrashItemType::Skill,
            name: "broken-skill".to_string(),
            platform_id: "test-platform".to_string(),
            folder: None,
            original_path: Some("/tmp/test".to_string()),
            original_config: None,
            deleted_at: now_secs(),
        };
        add_item(item).unwrap();

        // A skill trash path can also be a file (not just a directory).
        fs::create_dir_all(skills_dir()).unwrap();
        let skill_path = skills_dir().join("test-id-4");
        fs::write(&skill_path, "not a directory").unwrap();

        permanently_delete_item("test-id-4").unwrap();
        assert_eq!(list_trash().unwrap().len(), 0);
        assert!(!skill_path.exists());
    }

    #[test]
    fn test_restore_conflict_then_overwrite() {
        let _guard = TEST_LOCK.lock().unwrap();
        let dir = setup_test_trash();

        // Delete a skill into the trash, then re-create a same-named one at
        // the original location (the user rebuilt it after deleting).
        let orig = dir.path().join("skills").join("myskill");
        fs::create_dir_all(&orig).unwrap();
        fs::write(orig.join("SKILL.md"), b"trash version").unwrap();
        move_skill_to_trash("p", "myskill", "", &orig).unwrap();
        assert!(!orig.exists());
        fs::create_dir_all(&orig).unwrap();
        fs::write(orig.join("SKILL.md"), b"new version").unwrap();

        let id = list_trash().unwrap()[0].id.clone();

        // No overwrite: stable conflict marker, item stays in trash, the
        // re-created skill is untouched.
        let err = restore_item(&id, false).unwrap_err();
        assert_eq!(err, "restore_conflict");
        assert_eq!(list_trash().unwrap().len(), 1);
        assert_eq!(
            fs::read_to_string(orig.join("SKILL.md")).unwrap(),
            "new version"
        );

        // Overwrite: the trashed version replaces the re-created one.
        restore_item(&id, true).unwrap();
        assert_eq!(
            fs::read_to_string(orig.join("SKILL.md")).unwrap(),
            "trash version"
        );
        assert_eq!(list_trash().unwrap().len(), 0);
    }

    #[cfg(unix)]
    #[test]
    fn trash_relative_link_and_broken_index_preserve_source() {
        let _guard = TEST_LOCK.lock().unwrap();
        let home = setup_test_trash();
        let src = home.path().join("src");
        let link = home.path().join("link");
        fs::create_dir(&src).unwrap();
        fs::write(src.join("SKILL.md"), "original").unwrap();
        std::os::unix::fs::symlink("src", &link).unwrap();
        move_skill_to_trash("a", "link", "", &link).unwrap();
        let first = list_trash().unwrap().pop().unwrap();
        restore_item(&first.id, false).unwrap();
        assert_eq!(fs::read_link(&link).unwrap(), PathBuf::from("src"));
        move_skill_to_trash("a", "link", "", &link).unwrap();
        let second = list_trash().unwrap().pop().unwrap();
        permanently_delete_item(&second.id).unwrap();
        assert!(skills_dir().join(second.id).symlink_metadata().is_err());
        fs::write(index_path(), "corrupt").unwrap();
        assert!(move_skill_to_trash("a", "src", "", &src).is_err());
        assert_eq!(
            fs::read_to_string(src.join("SKILL.md")).unwrap(),
            "original"
        );
    }

    #[cfg(unix)]
    #[test]
    fn mcp_conflict_and_failures_keep_originals() {
        let _guard = TEST_LOCK.lock().unwrap();
        let _home = setup_test_trash();
        let old = serde_json::json!({"command":"old"});
        let new = serde_json::json!({"command":"new"});
        crate::mcp::save_mcp_server("cursor", "demo", old.clone()).unwrap();
        crate::mcp::delete_mcp_server("cursor", "demo", None).unwrap();
        let id = list_trash().unwrap()[0].id.clone();
        crate::mcp::save_mcp_server("cursor", "demo", new.clone()).unwrap();
        assert_eq!(restore_item(&id, false).unwrap_err(), "restore_conflict");
        assert_eq!(
            crate::mcp::read_mcp_server("cursor", "demo")
                .unwrap()
                .config,
            new
        );
        restore_item(&id, true).unwrap();
        assert_eq!(
            crate::mcp::read_mcp_server("cursor", "demo")
                .unwrap()
                .config,
            old
        );
        let second = move_mcp_to_trash("cursor", "demo", new.clone()).unwrap();
        assert!(restore_as(&second, true, Some("demo")).is_err());
        restore_as(&second, false, Some("alternate")).unwrap();
        assert_eq!(
            crate::mcp::read_mcp_server("cursor", "demo")
                .unwrap()
                .config,
            old
        );
        assert_eq!(
            crate::mcp::read_mcp_server("cursor", "alternate")
                .unwrap()
                .config,
            new
        );
        let bad = move_mcp_to_trash("missing", "demo", old).unwrap();
        assert!(restore_item(&bad, false).is_err());
        assert_eq!(list_trash().unwrap()[0].id, bad);
        fs::write(index_path(), "corrupt").unwrap();
        assert!(crate::mcp::delete_mcp_server("cursor", "demo", None).is_err());
        assert!(crate::mcp::read_mcp_server("cursor", "demo").is_ok());
        assert_eq!(fs::read_to_string(index_path()).unwrap(), "corrupt");
    }
}
