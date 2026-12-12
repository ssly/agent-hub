use std::fs;
use std::path::Path;

use crate::platform::Platform;
use crate::skill::Skill;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SyncMode {
    Symlink,
    Copy,
}

impl Default for SyncMode {
    fn default() -> Self {
        SyncMode::Copy
    }
}

#[derive(Debug, Clone, serde::Serialize)]
pub enum SyncError {
    TargetExists(String),
    IoError(String),
}

impl std::fmt::Display for SyncError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SyncError::TargetExists(path) => write!(f, "Target already exists: {}", path),
            SyncError::IoError(e) => write!(f, "IO error: {}", e),
        }
    }
}

impl From<std::io::Error> for SyncError {
    fn from(error: std::io::Error) -> Self {
        Self::IoError(error.to_string())
    }
}

fn invalid(reason: &str) -> SyncError {
    SyncError::IoError(reason.to_owned())
}

pub fn sync_skill(source: &Skill, platform: &Platform, mode: SyncMode) -> Result<(), SyncError> {
    install(source, platform, mode, false)
}

pub fn sync_overwrite(
    source: &Skill,
    platform: &Platform,
    mode: SyncMode,
) -> Result<(), SyncError> {
    install(source, platform, mode, true)
}

// Compare only when a physical copy is already present. The common list
// and search paths do not read attachment contents or compute hashes.
fn identical_copy(origin: &Path, target: &Path, flat: bool) -> std::io::Result<bool> {
    use std::io::{BufRead, BufReader};
    fn same_file(a: &Path, b: &Path) -> std::io::Result<bool> {
        if a.metadata()?.len() != b.metadata()?.len() {
            return Ok(false);
        }
        let mut a = BufReader::new(fs::File::open(a)?);
        let mut b = BufReader::new(fs::File::open(b)?);
        loop {
            let left = a.fill_buf()?;
            let right = b.fill_buf()?;
            let n = left.len().min(right.len());
            if n == 0 {
                return Ok(left.is_empty() && right.is_empty());
            }
            if left[..n] != right[..n] {
                return Ok(false);
            }
            a.consume(n);
            b.consume(n);
        }
    }
    if !target.is_dir() || crate::paths::is_directory_link(target) {
        return Ok(false);
    }
    if flat {
        let file = target.join("SKILL.md");
        return Ok(fs::read_dir(target)?.count() == 1
            && !file.is_symlink()
            && file.is_file()
            && same_file(origin, &file)?);
    }
    let entries = |root: &Path| walkdir::WalkDir::new(root).sort_by_file_name().into_iter();
    let mut other = entries(target);
    for item in entries(origin) {
        let a = item?;
        let Some(b) = other.next() else {
            return Ok(false);
        };
        let b = b?;
        if a.depth() == 0 {
            continue;
        }
        if a.file_name() != b.file_name()
            || a.depth() != b.depth()
            || a.file_type() != b.file_type()
            || a.file_type().is_symlink()
            || (!a.file_type().is_dir()
                && (!a.file_type().is_file() || !same_file(a.path(), b.path())?))
        {
            return Ok(false);
        }
    }
    Ok(other.next().is_none())
}

fn install(
    source: &Skill,
    platform: &Platform,
    mode: SyncMode,
    overwrite: bool,
) -> Result<(), SyncError> {
    use std::path::Component;
    let name = &source.name;
    if name.trim().is_empty()
        || name.contains(['/', '\\', ':'])
        || !matches!(
            Path::new(name).components().next(),
            Some(Component::Normal(_))
        )
    {
        return Err(invalid("Invalid skill name"));
    }
    let origin = source.path.canonicalize()?;
    let flat = origin.is_file();
    if flat && mode == SyncMode::Symlink {
        return Err(invalid("Single-file skills require copy mode"));
    }
    if !flat && !origin.join("SKILL.md").is_file() {
        return Err(invalid("Source SKILL.md is missing"));
    }
    fs::create_dir_all(&platform.skill_dir)?;
    let root = platform.skill_dir.canonicalize()?;
    let mut parent = root.clone();
    for component in Path::new(&source.folder).components() {
        let Component::Normal(part) = component else {
            return Err(invalid("Invalid skill folder"));
        };
        if parent.starts_with(&origin) || parent.join("SKILL.md").exists() {
            return Err(invalid("Cannot install inside another skill"));
        }
        parent.push(part);
        if !parent.try_exists()? {
            fs::create_dir(&parent)?;
        }
        parent = parent.canonicalize()?;
        if !parent.starts_with(&root) {
            return Err(invalid("Skill folder outside target root"));
        }
    }
    if parent.join("SKILL.md").exists() {
        return Err(invalid("Cannot install inside another skill"));
    }
    let target = parent.join(name);
    // A manifest may declare a name unrelated to the directory name. Never
    // silently create a duplicate or choose among several physical entries.
    for item in platform
        .skills
        .iter()
        .filter(|s| s.name == *name && s.folder == source.folder)
    {
        if item.path.canonicalize().is_ok_and(|p| p == origin) {
            return Ok(());
        }
        if item.path.file_name() != target.file_name() && item.path.symlink_metadata().is_ok() {
            return Err(invalid(
                "A skill with this name uses a different path on the target",
            ));
        }
    }
    if parent.starts_with(&origin) || origin.starts_with(&target) && origin != target {
        return Err(invalid("Overlapping skill paths"));
    }
    let exists = match target.symlink_metadata() {
        Ok(_) => true,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => false,
        Err(e) => return Err(e.into()),
    };
    if exists {
        if let Ok(resolved) = target.canonicalize() {
            if resolved == origin {
                return Ok(());
            }
            if origin.starts_with(&resolved) || resolved.starts_with(&origin) {
                return Err(invalid("Overlapping skill paths"));
            }
        }
        if mode == SyncMode::Copy && identical_copy(&origin, &target, flat).unwrap_or(false) {
            return Ok(());
        }
        if !overwrite {
            return Err(SyncError::TargetExists(target.display().to_string()));
        }
        if !crate::paths::is_directory_link(&target) && !target.join("SKILL.md").is_file() {
            return Err(invalid(
                "Refusing to replace an unrelated file or directory",
            ));
        }
    }
    // Stage alongside the destination, so the final rename never crosses volumes.
    let staging = tempfile::tempdir_in(&parent)?;
    let ready = staging.path().join("new");
    match mode {
        SyncMode::Symlink => {
            crate::paths::create_dir_link(&crate::paths::clean_canonical_path(&origin), &ready)?
        }
        SyncMode::Copy if flat => {
            fs::create_dir(&ready)?;
            fs::copy(&origin, ready.join("SKILL.md"))?;
        }
        SyncMode::Copy => {
            for entry in walkdir::WalkDir::new(&origin).follow_links(true) {
                let entry = entry.map_err(|e| invalid(&e.to_string()))?;
                let path = entry.path();
                if entry.path_is_symlink() && !path.canonicalize()?.starts_with(&origin) {
                    return Err(invalid("External link inside skill"));
                }
                let to = ready.join(
                    path.strip_prefix(&origin)
                        .map_err(|_| invalid("Invalid source path"))?,
                );
                if entry.file_type().is_dir() {
                    fs::create_dir(&to)?;
                } else if entry.file_type().is_file() {
                    fs::copy(path, to)?;
                } else {
                    return Err(invalid("Unsupported file inside skill"));
                }
            }
        }
    }
    fs::read_to_string(ready.join("SKILL.md"))?;
    crate::paths::install_prepared(&ready, &target, exists)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::path::PathBuf;

    fn mock_platform(id: &str, dir: PathBuf) -> Platform {
        Platform {
            id: id.to_string(),
            display_name: id.to_string(),
            description: String::new(),
            skill_dir: dir,
            installed: true,
            skills_loaded: true,
            skills: Vec::new(),
        }
    }

    fn mock_skill(name: &str, path: PathBuf) -> Skill {
        Skill {
            name: name.to_string(),
            folder: String::new(),
            version: None,
            description: String::new(),
            platform_id: "test".to_string(),
            path: path.clone(),
            skill_file: path.join("SKILL.md"),
            content: String::new(),
            body: String::new(),
            metadata: HashMap::new(),
            is_symlink: false,
            symlink_target: None,
            files: Vec::new(),
            modified_at: None,
            total_size: 0,
        }
    }

    #[test]
    fn test_sync_copy_mode() {
        let tmp = tempfile::tempdir().unwrap();
        let src_platform_dir = tmp.path().join("platform_a");
        let tgt_platform_dir = tmp.path().join("platform_b");
        let skill_src = src_platform_dir.join("test-skill");
        fs::create_dir_all(&skill_src).unwrap();
        fs::write(skill_src.join("SKILL.md"), b"# Test Skill").unwrap();

        let source_skill = mock_skill("test-skill", skill_src);
        let target_platform = mock_platform("b", tgt_platform_dir.clone());

        sync_skill(&source_skill, &target_platform, SyncMode::Copy).unwrap();

        let tgt_skill = tgt_platform_dir.join("test-skill");
        assert!(tgt_skill.exists());
        assert!(!tgt_skill.is_symlink());
        assert_eq!(
            fs::read_to_string(tgt_skill.join("SKILL.md")).unwrap(),
            "# Test Skill"
        );
    }

    #[test]
    fn test_sync_symlink_mode() {
        let tmp = tempfile::tempdir().unwrap();
        let src_platform_dir = tmp.path().join("platform_a");
        let tgt_platform_dir = tmp.path().join("platform_b");
        let skill_src = src_platform_dir.join("test-skill");
        fs::create_dir_all(&skill_src).unwrap();
        fs::write(skill_src.join("SKILL.md"), b"# Test Skill").unwrap();

        let source_skill = mock_skill("test-skill", skill_src);
        let target_platform = mock_platform("b", tgt_platform_dir.clone());

        sync_skill(&source_skill, &target_platform, SyncMode::Symlink).unwrap();

        let tgt_skill = tgt_platform_dir.join("test-skill");
        assert!(tgt_skill.exists());
        assert!(tgt_skill.is_symlink());
        assert_eq!(
            fs::read_to_string(tgt_skill.join("SKILL.md")).unwrap(),
            "# Test Skill"
        );
    }

    #[test]
    fn test_sync_symlink_traces_to_canonical_origin() {
        let tmp = tempfile::tempdir().unwrap();
        let origin_dir = tmp.path().join("shared_origin").join("test-skill");
        fs::create_dir_all(&origin_dir).unwrap();
        fs::write(origin_dir.join("SKILL.md"), b"# Original Content").unwrap();

        // Platform A has a symlink pointing to shared_origin
        let platform_a_dir = tmp.path().join("platform_a");
        fs::create_dir_all(&platform_a_dir).unwrap();
        let platform_a_link = platform_a_dir.join("test-skill");
        crate::paths::create_dir_link(&origin_dir, &platform_a_link).unwrap();

        // Now sync from Platform A to Platform B with Symlink mode
        let mut source_skill = mock_skill("test-skill", platform_a_link.clone());
        source_skill.is_symlink = true;
        source_skill.symlink_target = Some(origin_dir.clone());

        let platform_b_dir = tmp.path().join("platform_b");
        let platform_b = mock_platform("b", platform_b_dir.clone());

        sync_skill(&source_skill, &platform_b, SyncMode::Symlink).unwrap();

        let platform_b_link = platform_b_dir.join("test-skill");
        assert!(platform_b_link.exists());
        assert!(platform_b_link.is_symlink());

        // Platform B's link must point directly to origin_dir (canonical source),
        // so even if Platform A's intermediate link is removed, Platform B still works!
        crate::paths::remove_dir_link(&platform_a_link).unwrap();
        assert!(!platform_a_link.exists());

        assert!(platform_b_link.exists());
        assert_eq!(
            fs::read_to_string(platform_b_link.join("SKILL.md")).unwrap(),
            "# Original Content"
        );
    }

    #[test]
    fn test_sync_copy_traces_to_canonical_origin() {
        let tmp = tempfile::tempdir().unwrap();
        let origin_dir = tmp.path().join("shared_origin").join("test-skill");
        fs::create_dir_all(&origin_dir).unwrap();
        fs::write(origin_dir.join("SKILL.md"), b"# Original Content").unwrap();

        // Platform A has a symlink pointing to shared_origin
        let platform_a_dir = tmp.path().join("platform_a");
        fs::create_dir_all(&platform_a_dir).unwrap();
        let platform_a_link = platform_a_dir.join("test-skill");
        crate::paths::create_dir_link(&origin_dir, &platform_a_link).unwrap();

        // Now sync from Platform A to Platform B with Copy mode
        let mut source_skill = mock_skill("test-skill", platform_a_link.clone());
        source_skill.is_symlink = true;
        source_skill.symlink_target = Some(origin_dir.clone());

        let platform_b_dir = tmp.path().join("platform_b");
        let platform_b = mock_platform("b", platform_b_dir.clone());

        sync_skill(&source_skill, &platform_b, SyncMode::Copy).unwrap();

        let platform_b_copy = platform_b_dir.join("test-skill");
        assert!(platform_b_copy.exists());
        // Must be an independent physical directory, not a symlink!
        assert!(!platform_b_copy.is_symlink());

        // Platform A's intermediate link is removed
        crate::paths::remove_dir_link(&platform_a_link).unwrap();
        assert!(!platform_a_link.exists());

        // Platform B's copy must be fully intact
        assert!(platform_b_copy.exists());
        assert_eq!(
            fs::read_to_string(platform_b_copy.join("SKILL.md")).unwrap(),
            "# Original Content"
        );

        // Modifying Platform B must NOT modify origin_dir (isolated copy)
        fs::write(platform_b_copy.join("SKILL.md"), b"# Modified Copy").unwrap();
        assert_eq!(
            fs::read_to_string(origin_dir.join("SKILL.md")).unwrap(),
            "# Original Content"
        );
    }

    #[test]
    fn reverse_overwrite_preserves_origin() {
        let tmp = tempfile::tempdir().unwrap();
        let dest = mock_platform("a", tmp.path().join("a"));
        let origin = dest.skill_dir.join("demo");
        fs::create_dir_all(&origin).unwrap();
        fs::write(origin.join("SKILL.md"), "keep").unwrap();
        let link = tmp.path().join("link");
        crate::paths::create_dir_link(&origin, &link).unwrap();
        for mode in [SyncMode::Copy, SyncMode::Symlink] {
            sync_overwrite(&mock_skill("demo", link.clone()), &dest, mode).unwrap();
            assert_eq!(fs::read_to_string(link.join("SKILL.md")).unwrap(), "keep");
        }
    }

    #[test]
    fn flat_becomes_discoverable_bundle() {
        let tmp = tempfile::tempdir().unwrap();
        let dest = mock_platform("a", tmp.path().join("a"));
        fs::write(tmp.path().join("daily.md"), "report").unwrap();
        let skill = crate::skill::scan_skills_ext(tmp.path(), "dsh", true)
            .pop()
            .unwrap();
        assert!(sync_skill(&skill, &dest, SyncMode::Symlink).is_err());
        sync_skill(&skill, &dest, SyncMode::Copy).unwrap();
        let scanned = crate::skill::scan_skills_ext(&dest.skill_dir, "a", false);
        assert_eq!(scanned[0].content, "report");
    }

    #[test]
    fn same_copy_is_skipped_but_extra_files_require_confirmation() {
        let tmp = tempfile::tempdir().unwrap();
        let dest = mock_platform("dest", tmp.path().join("dest"));
        let src = tmp.path().join("src");
        fs::create_dir(&src).unwrap();
        fs::write(src.join("SKILL.md"), "demo").unwrap();
        let skill = mock_skill("demo", src);
        sync_skill(&skill, &dest, SyncMode::Copy).unwrap();
        sync_skill(&skill, &dest, SyncMode::Copy).unwrap();
        fs::write(dest.skill_dir.join("demo/local"), "extra").unwrap();
        assert!(matches!(
            sync_skill(&skill, &dest, SyncMode::Copy),
            Err(SyncError::TargetExists(_))
        ));
    }

    #[test]
    fn invalid_or_failed_copy_never_replaces_target() {
        let tmp = tempfile::tempdir().unwrap();
        let dest = mock_platform("a", tmp.path().join("a"));
        let old = dest.skill_dir.join("demo");
        let src = tmp.path().join("src");
        fs::create_dir_all(&old).unwrap();
        fs::create_dir(&src).unwrap();
        fs::write(old.join("SKILL.md"), "keep").unwrap();
        fs::write(src.join("SKILL.md"), "new").unwrap();
        for name in ["../x", "..", ".", "", "a/b", r"a\b"] {
            assert!(sync_overwrite(&mock_skill(name, src.clone()), &dest, SyncMode::Copy).is_err());
        }
        crate::paths::create_dir_link(&src, &src.join("loop")).unwrap();
        assert!(sync_overwrite(&mock_skill("demo", src.clone()), &dest, SyncMode::Copy).is_err());
        assert_eq!(fs::read_to_string(old.join("SKILL.md")).unwrap(), "keep");
        crate::paths::remove_dir_link(&src.join("loop")).unwrap();
        sync_overwrite(&mock_skill("demo", src), &dest, SyncMode::Copy).unwrap();
        assert_eq!(fs::read_to_string(old.join("SKILL.md")).unwrap(), "new");
    }
}
