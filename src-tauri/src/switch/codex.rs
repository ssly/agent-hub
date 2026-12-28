//! Official Codex CLI protocol. Authentication stays in the CLI.
use super::commands::{usage_unix_now, CodexUsageResponse, UsageWindow};
use serde_json::{json, Value};
use std::{
    io::{BufRead, BufReader, Read, Write},
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::mpsc::{sync_channel, Receiver, RecvTimeoutError},
    time::{Duration, Instant},
};

// Finder does not inherit a terminal's Node version manager PATH. Only look
// inside the current user's versioned Node installs, never run a login shell.
#[cfg(target_os = "macos")]
fn node_bins(home: &std::path::Path) -> Vec<PathBuf> {
    let mut bins = vec![home.join(".volta/bin"), home.join(".npm-global/bin")];
    for (root, prefix) in [
        (home.join(".nvm/versions/node"), "v"),
        (home.join("Roaming"), "node-v"),
    ] {
        let Ok(entries) = std::fs::read_dir(root) else {
            continue;
        };
        let mut versions = Vec::new();
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(tail) = name.to_str().and_then(|s| s.strip_prefix(prefix)) else {
                continue;
            };
            let version = if prefix == "node-v" {
                let Some((v, arch)) = tail.split_once("-darwin-") else {
                    continue;
                };
                if !matches!(arch, "arm64" | "x64") {
                    continue;
                }
                v
            } else {
                tail
            };
            let Some(nums) = version
                .split('.')
                .map(|n| n.parse::<u32>().ok())
                .collect::<Option<Vec<_>>>()
            else {
                continue;
            };
            let bin = entry.path().join("bin");
            if nums.len() == 3 && bin.join("node").is_file() {
                versions.push((nums, bin));
            }
        }
        versions.sort_unstable();
        bins.extend(versions.into_iter().rev().map(|(_, dir)| dir));
    }
    bins
}

pub(super) fn executable() -> Option<PathBuf> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    let mut dirs: Vec<_> = std::env::split_paths(&path)
        .filter(|p| p.is_absolute())
        .collect();
    #[cfg(unix)]
    {
        dirs.extend([
            PathBuf::from("/opt/homebrew/bin"),
            PathBuf::from("/usr/local/bin"),
            crate::paths::home_dir().join(".local/bin"),
        ]);
    }
    #[cfg(windows)]
    if let Some(appdata) = std::env::var_os("APPDATA") {
        dirs.push(PathBuf::from(appdata).join("npm"));
    }
    #[cfg(target_os = "macos")]
    dirs.extend(node_bins(&crate::paths::home_dir()));
    let names: &[&str] = if cfg!(windows) {
        &["codex.exe", "codex.cmd"]
    } else {
        &["codex"]
    };
    for dir in dirs {
        for name in names {
            let file = dir.join(name);
            if !file.is_file() {
                continue;
            }
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                if !file
                    .metadata()
                    .is_ok_and(|m| m.permissions().mode() & 0o111 != 0)
                {
                    continue;
                }
            }
            return Some(file);
        }
    }
    None
}

fn window(value: &Value) -> Option<UsageWindow> {
    let seconds = value["windowDurationMins"].as_u64()?.checked_mul(60)?;
    if seconds == 0 {
        return None;
    }
    let used = value["usedPercent"].as_f64()?.round().clamp(0.0, 100.0) as u8;
    let reset_at = value["resetsAt"].as_u64().unwrap_or(0);
    Some(UsageWindow {
        used_percent: used,
        remaining_percent: 100 - used,
        reset_at,
        reset_after_seconds: reset_at.saturating_sub(usage_unix_now()),
        window_seconds: seconds,
    })
}

fn parse(limits: &Value) -> Result<CodexUsageResponse, String> {
    let by_id = &limits["rateLimitsByLimitId"];
    let fallback = by_id.as_object().into_iter().flat_map(|m| m.values());
    // Different limit IDs can describe unrelated pools. Never combine their windows.
    for snapshot in [&limits["rateLimits"], &by_id["codex"]]
        .into_iter()
        .chain(fallback)
    {
        let mut windows: Vec<_> = ["primary", "secondary"]
            .iter()
            .filter_map(|key| window(&snapshot[*key]))
            .collect();
        if windows.is_empty() {
            continue;
        }
        windows.sort_by_key(|w| w.window_seconds);
        windows.dedup_by_key(|w| w.window_seconds);
        return Ok(CodexUsageResponse {
            account_name: None,
            plan_type: snapshot["planType"]
                .as_str()
                .unwrap_or("unknown")
                .to_owned(),
            primary_window: windows.first().cloned(),
            secondary_window: windows.get(1).cloned(),
            usage_windows: windows,
        });
    }
    Err("Codex CLI 未返回可用的额度窗口".into())
}

struct ChildGuard(Child);
impl Drop for ChildGuard {
    fn drop(&mut self) {
        self.0.stdin.take();
        // Give npm shims and the server time to finish after EOF, then reap on all error paths.
        for _ in 0..15 {
            if matches!(self.0.try_wait(), Ok(Some(_))) {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        #[cfg(unix)]
        // SAFETY: the unreaped child is the leader of a new, private process group.
        unsafe {
            libc::kill(-(self.0.id() as i32), libc::SIGKILL);
        }
        #[cfg(windows)]
        if let Some(root) = std::env::var_os("SystemRoot") {
            let mut kill = Command::new(PathBuf::from(root).join("System32/taskkill.exe"));
            crate::win_console::suppress_console(&mut kill);
            let _ = kill
                .args(["/PID", &self.0.id().to_string(), "/T", "/F"])
                .output();
        }
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn response(rx: &Receiver<Value>, id: u64, deadline: Instant) -> Result<Value, String> {
    loop {
        let left = deadline
            .checked_duration_since(Instant::now())
            .ok_or("Codex CLI 响应超时")?;
        let value = rx.recv_timeout(left).map_err(|e| match e {
            RecvTimeoutError::Timeout => "Codex CLI 响应超时",
            RecvTimeoutError::Disconnected => "Codex CLI 已退出，请检查登录状态和版本",
        })?;
        if value["id"] != id || value.get("method").is_some() {
            continue;
        }
        if !value["error"].is_null() {
            return Err(format!(
                "Codex CLI 请求失败 ({})，请检查登录状态和版本",
                value["error"]["code"].as_i64().unwrap_or(-1)
            ));
        }
        return value
            .get("result")
            .cloned()
            .ok_or_else(|| "Codex CLI 响应无效".into());
    }
}

fn query(mut cmd: Command, timeout: Duration) -> Result<CodexUsageResponse, String> {
    crate::win_console::suppress_console(&mut cmd);
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    let mut child = ChildGuard(
        cmd.arg("app-server")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| "无法启动 codex app-server，请检查 Codex CLI")?,
    );
    let out = child.0.stdout.take().ok_or("Codex CLI 输出不可用")?;
    let input = child.0.stdin.as_mut().ok_or("Codex CLI 输入不可用")?;
    let (tx, rx) = sync_channel(8);
    std::thread::spawn(move || {
        // Bound memory even if an incompatible CLI prints a very long line.
        for line in BufReader::new(out.take(4 * 1024 * 1024))
            .lines()
            .map_while(Result::ok)
        {
            if let Ok(msg) = serde_json::from_str::<Value>(&line) {
                if msg.get("id").is_some() && tx.send(msg).is_err() {
                    break;
                }
            }
        }
    });
    let deadline = Instant::now() + timeout;
    let mut send = |req: Value| {
        writeln!(input, "{req}")
            .and_then(|_| input.flush())
            .map_err(|_| "Codex CLI 通信中断")
    };
    send(
        json!({"method":"initialize","id":1,"params":{"clientInfo":{"name":"agent_hub","title":"Agent Hub","version":env!("CARGO_PKG_VERSION")}}}),
    )?;
    response(&rx, 1, deadline)?;
    send(json!({"method":"initialized","params":{}}))?;
    send(json!({"method":"account/rateLimits/read","id":2,"params":null}))?;
    parse(&response(&rx, 2, deadline)?)
}

fn cli_command(path: PathBuf) -> Command {
    #[allow(unused_mut)]
    let mut cmd = Command::new(&path);
    // npm's codex launcher uses /usr/bin/env node. Scope PATH to this child.
    #[cfg(target_os = "macos")]
    if let Some(bin) = path.parent().filter(|d| d.join("node").is_file()) {
        let base = std::env::var_os("PATH").unwrap_or_else(|| "/usr/bin:/bin".into());
        let dirs = std::iter::once(bin.to_owned()).chain(std::env::split_paths(&base));
        if let Ok(path) = std::env::join_paths(dirs) {
            cmd.env("PATH", path);
        }
    }
    cmd
}

pub(super) fn read() -> Result<CodexUsageResponse, String> {
    let path = executable().ok_or("未找到 Codex CLI，请安装并登录")?;
    query(cli_command(path), Duration::from_secs(15))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[cfg(target_os = "macos")]
    fn finder_node_discovery_and_child_path() {
        let home = tempfile::tempdir().unwrap();
        for name in [
            "node-v9.0.0-darwin-x64",
            "node-v24.14.0-darwin-arm64",
            "node-v99.0.0-linux-x64",
            "unrelated",
        ] {
            let bin = home.path().join("Roaming").join(name).join("bin");
            std::fs::create_dir_all(&bin).unwrap();
            std::fs::write(bin.join("node"), "").unwrap();
        }
        let dirs = node_bins(home.path());
        assert_eq!(dirs.len(), 4);
        assert!(dirs[2].ends_with("node-v24.14.0-darwin-arm64/bin"));
        let cmd = cli_command(dirs[2].join("codex"));
        let (_, path) = cmd.get_envs().find(|(k, _)| *k == "PATH").unwrap();
        assert_eq!(
            std::env::split_paths(path.unwrap()).next().unwrap(),
            dirs[2]
        );
    }

    #[test]
    fn official_limits_fallback_clamping_and_order() {
        let limits = json!({"rateLimits":{},"rateLimitsByLimitId":{"codex":{
            "planType":"pro","primary":{"windowDurationMins":10080,"usedPercent":120},
            "secondary":{"windowDurationMins":300,"usedPercent":-2,"resetsAt":1}}}});
        let usage = parse(&limits).unwrap();
        assert_eq!(usage.plan_type, "pro");
        assert_eq!(usage.usage_windows[0].window_seconds, 18000);
        assert_eq!(usage.usage_windows[0].remaining_percent, 100);
        assert_eq!(usage.usage_windows[1].remaining_percent, 0);
        assert!(parse(&json!({"rateLimits":null})).is_err());
    }
    #[cfg(unix)]
    #[test]
    fn stdio_handshake_noise_failure_exit_and_timeout() {
        let run = |script: &str, timeout| {
            let mut cmd = Command::new("sh");
            cmd.args(["-c", script]);
            query(cmd, Duration::from_millis(timeout))
        };
        let init = r#"read -r a; case "$a" in *initialize*) ;; *) exit 2;; esac
echo noise; echo '{"method":"notice"}'; echo '{"id":5,"result":{}}'
echo '{"id":1,"result":{}}'
read -r b; read -r c
case "$b$c" in *initialized*account/rateLimits/read*) ;; *) exit 3;; esac
"#;
        let ok = r#"echo '{"id":2,"result":{"rateLimits":{"primary":{"windowDurationMins":300,"usedPercent":43}}}}'"#;
        assert_eq!(
            run(&format!("{init}{ok}"), 2000).unwrap().usage_windows[0].remaining_percent,
            57
        );
        let error = |id| {
            format!(
                "echo '{}'",
                json!({"id":id,"error":{"code":-32000,"message":"private"}})
            )
        };
        for script in [error(1), format!("{init}{}", error(2))] {
            let msg = run(&script, 2000).unwrap_err();
            assert!(msg.contains("-32000") && !msg.contains("private"));
        }
        for script in ["exit 1", init] {
            assert!(run(script, 2000).is_err());
        }
        let start = Instant::now();
        assert!(run("sleep 20", 100).unwrap_err().contains("超时"));
        assert!(start.elapsed() < Duration::from_secs(4));
        assert!(query(
            Command::new("/missing/mock-codex"),
            Duration::from_millis(100)
        )
        .is_err());
    }
}
