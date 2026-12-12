use std::fs;

use serde_json::Value;

use super::parser::{
    apply_json_server, apply_toml_server, parse_server_config_input_with_format, remove_json_server,
};
use super::registry::{find_mcp_platform, McpFormat};

use super::parser::{config_to_display, parse_json_servers, parse_toml_servers};
use super::registry::McpPlatformDef;

fn snapshot(def: &McpPlatformDef) -> Result<Option<String>, String> {
    match fs::read_to_string(&def.config_path) {
        Ok(s) => Ok(Some(s)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound && !def.config_path.is_symlink() => {
            Ok(None)
        }
        Err(e) => Err(e.to_string()),
    }
}

fn existing(def: &McpPlatformDef, text: &str, name: &str) -> Result<Option<Value>, String> {
    let servers = match def.format {
        McpFormat::Json => parse_json_servers(text, &def.mcp_key),
        McpFormat::Toml => parse_toml_servers(text, &def.mcp_key),
    }?;
    Ok(servers
        .into_iter()
        .find(|entry| entry.name == name)
        .map(|entry| entry.config))
}

fn check_expected(
    def: &McpPlatformDef,
    name: &str,
    current: Option<&Value>,
    expected: &str,
) -> Result<(), String> {
    if current
        .map(|v| config_to_display(v, def.format, &def.mcp_key, name))
        .as_deref()
        != Some(expected)
    {
        return Err("config_changed".into());
    }
    Ok(())
}

enum Intent<'a> {
    Create,
    Edit(&'a str),
    Restore(bool),
}

fn save(def: &McpPlatformDef, name: &str, config: Value, intent: Intent) -> Result<(), String> {
    if !config.is_object() || name.trim().is_empty() {
        return Err("Invalid MCP server".into());
    }
    let before = snapshot(def)?;
    let raw = before.as_deref().unwrap_or_default();
    let current = existing(def, raw, name)?;
    match intent {
        Intent::Create if current.is_some() => return Err("server_exists".into()),
        Intent::Restore(false) if current.is_some() => return Err("restore_conflict".into()),
        Intent::Edit(expected) => check_expected(def, name, current.as_ref(), expected)?,
        _ => {}
    }
    if current.as_ref() == Some(&config) {
        return Ok(());
    }
    let content = match def.format {
        McpFormat::Json => apply_json_server(raw, &def.mcp_key, name, &config),
        McpFormat::Toml => apply_toml_server(raw, &def.mcp_key, name, &config),
    }?;
    if existing(def, &content, name)?.as_ref() != Some(&config) {
        return Err("MCP verification failed".into());
    }
    crate::paths::write_checked(&def.config_path, before.as_deref(), &content)
}

pub fn save_mcp_server(platform_id: &str, name: &str, config: Value) -> Result<(), String> {
    let _guard = crate::trash::mutation_guard()?;
    let def = find_mcp_platform(platform_id).ok_or("Platform not found")?;
    save(&def, name, config, Intent::Create)
}

// Called while holding the trash transaction lock.
pub fn restore_mcp_server(
    platform_id: &str,
    name: &str,
    config: Value,
    overwrite: bool,
) -> Result<(), String> {
    let def = find_mcp_platform(platform_id).ok_or("Platform not found")?;
    save(&def, name, config, Intent::Restore(overwrite))
}

pub fn import_mcp_server(
    platform_id: &str,
    name: &str,
    text: &str,
    expected: Option<&str>,
) -> Result<(), String> {
    let _guard = crate::trash::mutation_guard()?;
    let def = find_mcp_platform(platform_id).ok_or("Platform not found")?;
    let config = parse_server_config_input_with_format(text, &def.mcp_key, name, def.format)?;
    save(
        &def,
        name,
        config,
        expected.map_or(Intent::Create, Intent::Edit),
    )
}

pub fn delete_mcp_server(
    platform_id: &str,
    name: &str,
    expected: Option<&str>,
) -> Result<(), String> {
    let _guard = crate::trash::mutation_guard()?;
    let def = find_mcp_platform(platform_id).ok_or("Platform not found")?;
    let content = snapshot(&def)?.ok_or("Config file not found")?;
    let current = existing(&def, &content, name)?.ok_or("Server not found")?;
    if let Some(text) = expected {
        check_expected(&def, name, Some(&current), text)?;
    }
    let output = match def.format {
        McpFormat::Json => remove_json_server(&content, &def.mcp_key, name)?,
        McpFormat::Toml => remove_toml_server(&def, name, &content)?,
    };
    if existing(&def, &output, name)?.is_some() {
        return Err("MCP deletion verification failed".into());
    }
    let backup = crate::trash::move_mcp_to_trash(platform_id, name, current)?;
    if let Err(error) = crate::paths::write_checked(&def.config_path, Some(&content), &output) {
        crate::trash::remove_item(&backup)?;
        return Err(error);
    }
    Ok(())
}

fn remove_toml_server(def: &McpPlatformDef, name: &str, content: &str) -> Result<String, String> {
    // Validate TOML is parseable
    let _doc: toml::Value = toml::from_str(&content).map_err(|e| format!("Invalid TOML: {}", e))?;

    let ranges = super::parser::find_toml_server_section_ranges(&content, &def.mcp_key, name);
    if !ranges.is_empty() {
        // Remove all matched section ranges (server + nested subtables),
        // then tidy up stray blank lines.
        let mut result = String::with_capacity(content.len());
        let mut cursor = 0usize;
        for r in &ranges {
            if r.start > cursor {
                result.push_str(&content[cursor..r.start]);
            }
            cursor = r.end;
        }
        if cursor < content.len() {
            result.push_str(&content[cursor..]);
        }
        while result.contains("\n\n\n") {
            result = result.replace("\n\n\n", "\n\n");
        }
        let trimmed = result.trim_end();
        let out = if trimmed.is_empty() {
            String::new()
        } else {
            format!("{}\n", trimmed)
        };
        return Ok(out);
    }

    // Fallback: full re-serialization
    let mut doc: toml::Value =
        toml::from_str(&content).map_err(|e| format!("Invalid TOML: {}", e))?;
    let table = doc
        .as_table_mut()
        .ok_or("Config file is not a TOML table")?;
    if let Some(servers) = table.get_mut(&def.mcp_key).and_then(|v| v.as_table_mut()) {
        servers.remove(name);
    }
    let out = toml::to_string_pretty(&doc).map_err(|e| e.to_string())?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn edit_preserves_nested_tables_and_rejects_stale_changes() {
        let tmp = tempfile::tempdir().unwrap();
        let mut def = find_mcp_platform("codex").unwrap();
        def.config_path = tmp.path().join("config.toml");
        fs::write(
            &def.config_path,
            "# keep\n[mcp_servers.other]\ncommand='existing'\n",
        )
        .unwrap();
        for name in ["demo", "with.dot"] {
            let v = serde_json::json!({"command":"npx","args":["demo"],"enabled":false,"custom":1,"env":{"VAR":"example"}});
            save(&def, name, v.clone(), Intent::Create).unwrap();
            assert!(save(&def, name, v.clone(), Intent::Create).is_err());
            let display = config_to_display(&v, def.format, &def.mcp_key, name);
            let updated = parse_server_config_input_with_format(
                &display.replace("example", "changed"),
                &def.mcp_key,
                name,
                def.format,
            )
            .unwrap();
            save(&def, name, updated, Intent::Edit(&display)).unwrap();
            let mut expected = v.clone();
            expected["env"]["VAR"] = "changed".into();
            let raw = snapshot(&def).unwrap().unwrap();
            assert!(raw.contains("# keep") && raw.contains("command='existing'"));
            assert_eq!(existing(&def, &raw, name).unwrap(), Some(expected));
            assert!(save(&def, name, v, Intent::Edit(&display)).is_err());
        }
        fs::write(&def.config_path, [0xff]).unwrap();
        assert!(save(&def, "test", serde_json::json!({}), Intent::Create).is_err());
        assert_eq!(fs::read(def.config_path).unwrap(), [0xff]);
    }
}
