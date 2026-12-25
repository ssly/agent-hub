use super::{Platform, PlatformDef};
use crate::config::Config;
use crate::platform::registry::{builtin_platforms, join_relative};
use crate::skill::scan_skills_ext;

pub fn discover_platforms(config: &Config) -> Vec<Platform> {
    let mut defs = builtin_platforms();

    for custom in &config.platforms {
        let expanded = shellexpand_home(&custom.skill_dir);
        let presence_path = expanded
            .parent()
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| expanded.clone());
        defs.push(PlatformDef {
            id: custom.id.clone(),
            display_name: custom.display_name.clone(),
            description: String::new(),
            presence_path,
            skill_dir: expanded,
        });
    }

    defs.into_iter()
        .filter(|d| {
            if let Some(ref enabled) = config.general.enabled_platforms {
                enabled.contains(&d.id)
            } else {
                crate::platform::registry::platform_exists(&d.id, &d.presence_path)
            }
        })
        .map(|d| Platform {
            id: d.id,
            display_name: d.display_name,
            description: d.description,
            skill_dir: d.skill_dir,
            installed: true,
            skills_loaded: false,
            skills: Vec::new(),
        })
        .collect()
}

pub fn load_platform_skills(platform: &mut Platform) {
    if platform.skills_loaded {
        return;
    }
    platform.skills = if platform.skill_dir.exists() {
        // DeepSeek Harness also loads flat Markdown skills directly under the
        // skills root (besides SKILL.md directory bundles).
        let allow_flat_md = matches!(platform.id.as_str(), "dsh" | "pi");
        scan_skills_ext(&platform.skill_dir, &platform.id, allow_flat_md)
    } else {
        Vec::new()
    };
    platform.skills_loaded = true;
}

pub fn ensure_all_skills_loaded(platforms: &mut [Platform]) {
    for p in platforms.iter_mut() {
        load_platform_skills(p);
    }
}

pub fn invalidate_platform_skills(platform: &mut Platform) {
    platform.skills_loaded = false;
    platform.skills.clear();
}

fn shellexpand_home(path: &str) -> std::path::PathBuf {
    if let Some(stripped) = path.strip_prefix("~/") {
        // `stripped` may itself contain '/' or '\' (e.g. ".claude/skills");
        // join each segment separately to avoid mixed-separator paths on Windows.
        dirs::home_dir()
            .map(|h| join_relative(h, stripped))
            .unwrap_or_else(|| std::path::PathBuf::from(path))
    } else {
        // A literal path (possibly already containing native separators).
        std::path::PathBuf::from(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discover_platforms_respects_enabled_platforms() {
        let mut config = Config::default();
        config.general.enabled_platforms = Some(vec!["codex".into()]);
        let platforms = discover_platforms(&config);
        assert_eq!(platforms.len(), 1);
        assert_eq!(platforms[0].id, "codex");
    }

    #[test]
    fn pi_and_oh_my_pi_can_be_enabled_independently() {
        let mut config = Config::default();
        for ids in [vec!["omp"], vec!["pi"], vec!["pi", "omp"]] {
            config.general.enabled_platforms = Some(ids.iter().map(|s| s.to_string()).collect());
            let platforms = discover_platforms(&config);
            let visible: Vec<_> = platforms.iter().map(|p| p.id.as_str()).collect();
            assert_eq!(visible, ids);
        }
    }
}
