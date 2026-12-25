use std::path::PathBuf;

// Re-export so existing `crate::platform::registry::join_relative` call
// sites keep working.
pub use crate::paths::join_relative;

#[derive(Debug, Clone)]
pub struct PlatformDef {
    pub id: String,
    pub display_name: String,
    pub description: String,
    pub presence_path: PathBuf,
    pub skill_dir: PathBuf,
}

pub fn builtin_platforms() -> Vec<PlatformDef> {
    let home = crate::paths::home_dir();
    let claude_dir = crate::paths::primary_claude_config_dir();
    let kiro_dir = crate::paths::kiro_home_dirs()
        .into_iter()
        .find(|p| p.exists())
        .unwrap_or_else(|| home.join(".kiro"));
    vec![
        PlatformDef {
            id: "codex".into(),
            display_name: "Codex".into(),
            description: "OpenAI Codex agent skills".into(),
            presence_path: home.join(".codex"),
            // Codex officially reads user-level skills from ~/.agents/skills.
            skill_dir: join_relative(home.clone(), ".agents/skills"),
        },
        PlatformDef {
            id: "claude-code".into(),
            display_name: "Claude Code".into(),
            description: "Anthropic Claude Code CLI agent skills".into(),
            presence_path: claude_dir.clone(),
            skill_dir: claude_dir.join("skills"),
        },
        PlatformDef {
            id: "cursor".into(),
            display_name: "Grok Build IDE".into(),
            description: "Grok Build IDE (formerly Cursor) skills".into(),
            presence_path: home.join(".cursor"),
            skill_dir: join_relative(home.clone(), ".cursor/skills"),
        },
        PlatformDef {
            id: "antigravity".into(),
            display_name: "Antigravity".into(),
            description: "Google Antigravity (agy CLI / 2.0) agent skills".into(),
            presence_path: join_relative(home.clone(), ".gemini/config"),
            skill_dir: join_relative(home.clone(), ".gemini/config/skills"),
        },
        PlatformDef {
            id: "grok-build".into(),
            display_name: "Grok Build TUI".into(),
            description: "xAI Grok Build TUI agent skills".into(),
            presence_path: home.join(".grok"),
            skill_dir: join_relative(home.clone(), ".grok/skills"),
        },
        PlatformDef {
            id: "kimi-code".into(),
            display_name: "Kimi Code".into(),
            description: "Moonshot Kimi Code agent skills".into(),
            presence_path: home.join(".kimi-code"),
            skill_dir: join_relative(home.clone(), ".kimi-code/skills"),
        },
        PlatformDef {
            id: "qwen".into(),
            display_name: "Qwen Code".into(),
            description: "Alibaba Qwen Code agent skills".into(),
            presence_path: home.join(".qwen"),
            skill_dir: join_relative(home.clone(), ".qwen/skills"),
        },
        PlatformDef {
            id: "zcode".into(),
            display_name: "ZCode".into(),
            description: "Z.ai ZCode agent skills".into(),
            presence_path: home.join(".zcode"),
            skill_dir: join_relative(home.clone(), ".zcode/skills"),
        },
        PlatformDef {
            id: "workbuddy".into(),
            display_name: "WorkBuddy".into(),
            description: "Tencent WorkBuddy agent skills".into(),
            presence_path: home.join(".workbuddy"),
            skill_dir: join_relative(home.clone(), ".workbuddy/skills"),
        },
        PlatformDef {
            id: "kiro".into(),
            display_name: "Kiro".into(),
            description: "Amazon Kiro IDE agent skills".into(),
            presence_path: kiro_dir.clone(),
            skill_dir: kiro_dir.join("skills"),
        },
        PlatformDef {
            id: "dsh".into(),
            display_name: "DeepSeek Harness".into(),
            description: "DeepSeek Harness (dsh CLI) agent skills".into(),
            presence_path: crate::session::dsh::dsh_home().unwrap_or_else(|| home.join(".dsh")),
            // DSH reads user-level skills from ~/.dsh/skills (and, via the
            // Shared platform, ~/.agents/skills). Project level is
            // <workspace>/.dsh/skills, which the default mirror already maps.
            skill_dir: crate::session::dsh::dsh_home()
                .unwrap_or_else(|| home.join(".dsh"))
                .join("skills"),
        },
        PlatformDef {
            id: "pi".into(),
            display_name: "Pi".into(),
            description: "Pi coding agent skills".into(),
            presence_path: home.join(".pi"),
            skill_dir: join_relative(home.clone(), ".pi/agent/skills"),
        },
        PlatformDef {
            id: "omp".into(),
            display_name: "Oh My Pi".into(),
            description: "Oh My Pi (omp) coding agent skills".into(),
            presence_path: home.join(".omp"),
            // omp keeps user-level skills inside its agent directory
            // (~/.omp/agent/skills); the project level lives at
            // <workspace>/.omp/skills (see workspace_skill_dir below).
            skill_dir: join_relative(home.clone(), ".omp/agent/skills"),
        },
        PlatformDef {
            id: "opencode".into(),
            display_name: "OpenCode".into(),
            description: "OpenCode AI coding agent skills".into(),
            presence_path: home.join(".config").join("opencode"),
            skill_dir: join_relative(home.clone(), ".config/opencode/skills"),
        },
    ]
}

/// Resolve the project-scoped skill directory for a built-in platform.
///
/// Agent Hub intentionally mirrors each platform's existing global layout
/// under the selected workspace. Claude Code, for example, maps
/// `~/.claude/skills` to `<workspace>/.claude/skills`.
pub fn workspace_skill_dir(platform_id: &str, workspace: &std::path::Path) -> Option<PathBuf> {
    if platform_id == "claude-code" {
        return Some(join_relative(workspace.to_path_buf(), ".claude/skills"));
    }
    if platform_id == "kiro" {
        return Some(join_relative(workspace.to_path_buf(), ".kiro/skills"));
    }
    // Antigravity's project-level skills live in `.agents/skills`, not in a
    // mirror of its global ~/.gemini/config/skills layout.
    if platform_id == "antigravity" {
        return Some(join_relative(workspace.to_path_buf(), ".agents/skills"));
    }
    if platform_id == "pi" {
        return Some(join_relative(workspace.to_path_buf(), ".pi/skills"));
    }
    // omp mirrors its agent dir globally (~/.omp/agent/skills) but drops the
    // `agent` segment at project level (<workspace>/.omp/skills).
    if platform_id == "omp" {
        return Some(join_relative(workspace.to_path_buf(), ".omp/skills"));
    }
    // OpenCode keeps project-level skills in `.opencode/skills`.
    if platform_id == "opencode" {
        return Some(join_relative(workspace.to_path_buf(), ".opencode/skills"));
    }
    let home = dirs::home_dir()?;
    let def = builtin_platforms()
        .into_iter()
        .find(|platform| platform.id == platform_id)?;
    let relative = def.skill_dir.strip_prefix(home).ok()?;
    Some(workspace.join(relative))
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
pub struct SupportedAgentInfo {
    pub id: String,
    pub display_name: String,
    pub user_dir_display: String,
    pub user_dir_resolved: String,
    pub exists: bool,
    pub enabled: bool,
}

/// Default relative path and candidate presence paths on disk for a built-in
/// platform. Shared by Settings detection, Plugins sidebar discovery, MCP
/// discovery, and Session Monitor availability so every surface agrees.
pub fn platform_presence_candidates(
    platform_id: &str,
    fallback_presence: &std::path::Path,
) -> (&'static str, Vec<PathBuf>) {
    let homes = crate::paths::home_dir_candidates();

    let push_rel_for_all_homes = |rel: &str, out: &mut Vec<PathBuf>| {
        for h in &homes {
            crate::paths::push_unique_path(out, join_relative(h.clone(), rel));
        }
    };

    match platform_id {
        "codex" => {
            let mut c = Vec::new();
            push_rel_for_all_homes(".codex", &mut c);
            push_rel_for_all_homes(".agents", &mut c);
            (".codex", c)
        }
        "claude-code" => {
            let mut c = crate::paths::claude_config_dirs();
            for cfg in c.clone() {
                crate::paths::push_unique_path(&mut c, cfg.join(".claude.json"));
            }
            push_rel_for_all_homes(".claude.json", &mut c);
            (".claude", c)
        }
        "cursor" => {
            let mut c = Vec::new();
            push_rel_for_all_homes(".cursor", &mut c);
            (".cursor", c)
        }
        "antigravity" => {
            let mut c = Vec::new();
            push_rel_for_all_homes(".gemini/config", &mut c);
            push_rel_for_all_homes(".gemini", &mut c);
            (".gemini", c)
        }
        "grok-build" => {
            let mut c = Vec::new();
            push_rel_for_all_homes(".grok", &mut c);
            (".grok", c)
        }
        "kimi-code" => {
            let mut c = Vec::new();
            push_rel_for_all_homes(".kimi-code", &mut c);
            (".kimi-code", c)
        }
        "qwen" => {
            let mut c = Vec::new();
            push_rel_for_all_homes(".qwen", &mut c);
            (".qwen", c)
        }
        "zcode" => {
            let mut c = Vec::new();
            push_rel_for_all_homes(".zcode", &mut c);
            (".zcode", c)
        }
        "workbuddy" => {
            let mut c = Vec::new();
            push_rel_for_all_homes(".workbuddy", &mut c);
            push_rel_for_all_homes(".codebuddy", &mut c);
            (".workbuddy", c)
        }
        "kiro" => {
            let mut c = crate::paths::kiro_home_dirs();
            if let Ok(db) = std::env::var("KIRO_CLI_DB_FILE") {
                if let Some(p) = crate::paths::expand_env_path(&db) {
                    crate::paths::push_unique_path(&mut c, p);
                }
            }
            if let Ok(dir) = std::env::var("KIRO_CLI_DATA_PATH") {
                if let Some(p) = crate::paths::expand_env_path(&dir) {
                    crate::paths::push_unique_path(&mut c, p);
                }
            }
            #[cfg(target_os = "windows")]
            {
                if let Some(local) = std::env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty()) {
                    let local = PathBuf::from(local);
                    crate::paths::push_unique_path(&mut c, local.join("kiro-cli"));
                    crate::paths::push_unique_path(&mut c, local.join("kiro"));
                }
                if let Some(local) = dirs::data_local_dir() {
                    crate::paths::push_unique_path(&mut c, local.join("kiro-cli"));
                }
                if let Some(roaming) = std::env::var_os("APPDATA").filter(|v| !v.is_empty()) {
                    let roaming = PathBuf::from(roaming);
                    crate::paths::push_unique_path(&mut c, roaming.join("kiro-cli"));
                    crate::paths::push_unique_path(
                        &mut c,
                        join_relative(roaming, r"Kiro\User\globalStorage\kiro.kiroagent"),
                    );
                }
                if let Some(roaming) = dirs::data_dir() {
                    crate::paths::push_unique_path(
                        &mut c,
                        join_relative(roaming, r"Kiro\User\globalStorage\kiro.kiroagent"),
                    );
                }
                push_rel_for_all_homes(".local/share/kiro-cli", &mut c);
                push_rel_for_all_homes(".kiro-cli", &mut c);
            }
            #[cfg(target_os = "macos")]
            {
                push_rel_for_all_homes("Library/Application Support/kiro-cli", &mut c);
                push_rel_for_all_homes(
                    "Library/Application Support/Kiro/User/globalStorage/kiro.kiroagent",
                    &mut c,
                );
            }
            #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
            {
                push_rel_for_all_homes(".local/share/kiro-cli", &mut c);
                push_rel_for_all_homes(".config/Kiro/User/globalStorage/kiro.kiroagent", &mut c);
            }
            (".kiro", c)
        }
        "dsh" => {
            let mut c = Vec::new();
            if let Some(dh) = crate::session::dsh::dsh_home() {
                crate::paths::push_unique_path(&mut c, dh);
            }
            push_rel_for_all_homes(".dsh", &mut c);
            (".dsh", c)
        }
        "pi" => {
            let mut c = Vec::new();
            push_rel_for_all_homes(".pi", &mut c);
            (".pi", c)
        }
        "omp" => {
            let mut c = Vec::new();
            push_rel_for_all_homes(".omp", &mut c);
            (".omp", c)
        }
        "opencode" => {
            let mut c = Vec::new();
            push_rel_for_all_homes(".config/opencode", &mut c);
            push_rel_for_all_homes(".local/share/opencode", &mut c);
            (".config/opencode", c)
        }
        _ => ("", vec![fallback_presence.to_path_buf()]),
    }
}

/// Whether a built-in (or custom) platform looks installed on this machine.
pub fn platform_exists(platform_id: &str, fallback_presence: &std::path::Path) -> bool {
    let (_, candidates) = platform_presence_candidates(platform_id, fallback_presence);
    candidates.iter().any(|c| c.exists()) || fallback_presence.exists()
}

pub fn get_supported_agents(config: &crate::config::Config) -> Vec<SupportedAgentInfo> {
    let home = crate::paths::home_dir();
    let mut agents = Vec::new();

    let builtin = builtin_platforms();
    for p in builtin {
        let (default_rel, candidates) = platform_presence_candidates(&p.id, &p.presence_path);

        let existing_candidate = candidates.iter().find(|c| c.exists());
        let exists = existing_candidate.is_some();
        let resolved_path = existing_candidate
            .cloned()
            .or_else(|| candidates.into_iter().next())
            .unwrap_or_else(|| p.presence_path.clone());
        let user_dir_resolved = resolved_path.display().to_string();
        let user_dir_display = if exists {
            crate::paths::format_resolved_dir_display(default_rel, Some(&resolved_path))
        } else {
            crate::paths::format_user_dir_display(default_rel)
        };

        let enabled = if let Some(ref list) = config.general.enabled_platforms {
            list.contains(&p.id)
        } else {
            exists
        };

        agents.push(SupportedAgentInfo {
            id: p.id,
            display_name: p.display_name,
            user_dir_display,
            user_dir_resolved,
            exists,
            enabled,
        });
    }

    for custom in &config.platforms {
        let presence_path = join_relative(home.clone(), &custom.skill_dir);
        let exists = presence_path.exists();
        let enabled = if let Some(ref list) = config.general.enabled_platforms {
            list.contains(&custom.id)
        } else {
            exists
        };
        agents.push(SupportedAgentInfo {
            id: custom.id.clone(),
            display_name: custom.display_name.clone(),
            user_dir_display: custom.skill_dir.clone(),
            user_dir_resolved: presence_path.display().to_string(),
            exists,
            enabled,
        });
    }

    agents
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_global_skill_layout_into_workspace() {
        let root = PathBuf::from("/tmp/example-project");
        assert_eq!(
            workspace_skill_dir("claude-code", &root),
            Some(root.join(".claude").join("skills"))
        );
        assert_eq!(
            workspace_skill_dir("codex", &root),
            Some(root.join(".agents").join("skills"))
        );
        assert_eq!(
            workspace_skill_dir("grok-build", &root),
            Some(root.join(".grok").join("skills"))
        );
        assert_eq!(
            workspace_skill_dir("kimi-code", &root),
            Some(root.join(".kimi-code").join("skills"))
        );
        assert_eq!(
            workspace_skill_dir("qwen", &root),
            Some(root.join(".qwen").join("skills"))
        );
        assert_eq!(
            workspace_skill_dir("zcode", &root),
            Some(root.join(".zcode").join("skills"))
        );
        assert_eq!(
            workspace_skill_dir("workbuddy", &root),
            Some(root.join(".workbuddy").join("skills"))
        );
    }

    #[test]
    fn antigravity_workspace_skills_use_agents_dir_not_gemini_mirror() {
        let root = PathBuf::from("/tmp/example-project");
        assert_eq!(
            workspace_skill_dir("antigravity", &root),
            Some(root.join(".agents").join("skills"))
        );
    }

    #[test]
    fn codex_user_skills_live_in_dot_agents() {
        let codex = builtin_platforms()
            .into_iter()
            .find(|platform| platform.id == "codex")
            .expect("codex platform should exist");
        let home = dirs::home_dir().expect("no home directory");
        assert_eq!(codex.skill_dir, home.join(".agents").join("skills"));
    }

    #[test]
    fn builtin_order_puts_curated_platforms_first() {
        let platforms = builtin_platforms();
        let ids: Vec<&str> = platforms
            .iter()
            .map(|platform| platform.id.as_str())
            .collect();
        assert_eq!(
            ids,
            [
                "codex",
                "claude-code",
                "cursor",
                "antigravity",
                "grok-build",
                "kimi-code",
                "qwen",
                "zcode",
                "workbuddy",
                "kiro",
                "dsh",
                "pi",
                "omp",
                "opencode",
            ]
        );
    }

    #[test]
    fn opencode_workspace_skills_live_in_dot_opencode() {
        let root = PathBuf::from("/tmp/example-project");
        assert_eq!(
            workspace_skill_dir("opencode", &root),
            Some(root.join(".opencode").join("skills"))
        );
    }

    #[test]
    fn omp_workspace_skills_drop_the_agent_segment() {
        let root = PathBuf::from("/tmp/example-project");
        assert_eq!(workspace_skill_dir("pi", &root), Some(root.join(".pi/skills")));
        assert_eq!(
            workspace_skill_dir("omp", &root),
            Some(root.join(".omp").join("skills"))
        );
    }

    #[test]
    fn get_supported_agents_lists_all_builtins_with_paths() {
        let config = crate::config::Config::default();
        let agents = get_supported_agents(&config);
        // "shared" is omitted as it is the shared skill directory, not a configurable agent.
        assert_eq!(agents.len(), 14);
        assert_eq!(agents[0].id, "codex");
        assert_eq!(agents[1].id, "claude-code");
        #[cfg(target_os = "windows")]
        {
            assert!(
                agents[0].user_dir_display.contains(".codex")
                    || agents[0].user_dir_display.contains(".agents")
            );
            assert!(!agents[0].user_dir_display.starts_with("~/"));
            assert!(!agents[1].user_dir_display.starts_with("~/"));
        }
        #[cfg(not(target_os = "windows"))]
        {
            assert!(
                agents[0].user_dir_display == "~/.codex"
                    || agents[0].user_dir_display == "~/.agents"
            );
            assert!(
                agents[1].user_dir_display == "~/.claude"
                    || agents[1].user_dir_display == "~/.claude.json"
            );
        }

        // When enabled_platforms is None, enabled matches exists (e.g. codex enabled if ~/.codex exists)
        for agent in &agents {
            assert_eq!(agent.enabled, agent.exists);
            assert!(!agent.user_dir_resolved.is_empty());
        }

        // When enabled_platforms is Some, enabled matches the list
        let mut custom_config = crate::config::Config::default();
        custom_config.general.enabled_platforms = Some(vec!["codex".into(), "claude-code".into()]);
        let custom_agents = get_supported_agents(&custom_config);
        for agent in &custom_agents {
            if agent.id == "codex" || agent.id == "claude-code" {
                assert!(agent.enabled);
            } else {
                assert!(!agent.enabled);
            }
        }
    }
}
