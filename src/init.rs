use std::path::Path;

enum Harness {
    Codex,
    OpenCode,
}

fn positive(raw: &str, flag: &str) -> Result<usize, String> {
    raw.parse::<usize>()
        .ok()
        .filter(|value| *value > 0)
        .ok_or_else(|| format!("{flag} requires a positive integer"))
}

pub fn render(args: &[String], executable: &Path) -> Result<String, String> {
    let mut harness = None;
    let mut server_name = "sqring".to_owned();
    let mut upstream_stdio = None;
    let mut upstream_http = None;
    let mut upstream_args = Vec::new();
    let mut cache_tools = Vec::new();
    let mut memory_dir = None;
    let mut shards = None;
    let mut agents = None;
    let mut records = None;
    let mut bytes = None;
    let mut codex_auto_approve_tools = false;

    let mut input = args.iter();
    while let Some(flag) = input.next() {
        let mut value = || {
            input
                .next()
                .cloned()
                .ok_or_else(|| format!("{flag} requires a value"))
        };
        match flag.as_str() {
            "--harness" => {
                harness = Some(match value()?.as_str() {
                    "codex" => Harness::Codex,
                    "opencode" => Harness::OpenCode,
                    _ => return Err("--harness must be codex or opencode".into()),
                });
            }
            "--server-name" => server_name = value()?,
            "--upstream-stdio" => upstream_stdio = Some(value()?),
            "--upstream-http" => upstream_http = Some(value()?),
            "--upstream-arg" => upstream_args.push(value()?),
            "--cache-tool" => {
                let raw = value()?;
                let (name, ttl) = raw
                    .split_once('=')
                    .ok_or("--cache-tool requires NAME=TTL_MS")?;
                if name.is_empty() || positive(ttl, flag).is_err() {
                    return Err("--cache-tool requires NAME=positive TTL_MS".into());
                }
                cache_tools.push(raw);
            }
            "--memory-dir" => memory_dir = Some(value()?),
            "--shards" => shards = Some(positive(&value()?, flag)?),
            "--max-agents" => agents = Some(positive(&value()?, flag)?),
            "--max-records" => records = Some(positive(&value()?, flag)?),
            "--max-bytes" => bytes = Some(positive(&value()?, flag)?),
            "--codex-auto-approve-tools" => codex_auto_approve_tools = true,
            _ => return Err(format!("unknown init argument: {flag}")),
        }
    }

    let harness = harness.ok_or("init requires --harness codex|opencode")?;
    if codex_auto_approve_tools && !matches!(harness, Harness::Codex) {
        return Err("--codex-auto-approve-tools requires --harness codex".into());
    }
    if server_name.is_empty()
        || !server_name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-')
    {
        return Err("--server-name must contain only ASCII letters, digits, '_' or '-'".into());
    }
    let upstream = match (upstream_stdio, upstream_http) {
        (Some(program), None) if !program.is_empty() => {
            if !Path::new(&program).is_absolute() {
                return Err("--upstream-stdio must be an absolute executable path".into());
            }
            let mut parts = vec!["--gateway-upstream-stdio".to_owned(), program];
            for arg in upstream_args {
                parts.push("--gateway-upstream-arg".into());
                parts.push(arg);
            }
            parts
        }
        (None, Some(url)) if upstream_args.is_empty() && !url.is_empty() => {
            vec!["--gateway-upstream-http".to_owned(), url]
        }
        _ => return Err("init requires exactly one upstream; --upstream-arg is stdio-only".into()),
    };
    let memory_dir = memory_dir.ok_or("init requires --memory-dir PATH")?;
    if !Path::new(&memory_dir).is_absolute() {
        return Err("--memory-dir must be an absolute path".into());
    }
    let shards = shards.ok_or("init requires --shards COUNT")?;
    let agents = agents.ok_or("init requires --max-agents COUNT")?;
    let records = records.ok_or("init requires --max-records COUNT")?;
    let bytes = bytes.ok_or("init requires --max-bytes COUNT")?;
    if agents < shards || records < shards || bytes < shards {
        return Err("each process cap must provide at least one unit per shard".into());
    }
    let executable = executable
        .to_str()
        .filter(|path| executable.is_absolute() && !path.is_empty())
        .ok_or("init needs an absolute UTF-8 executable path")?;

    let agent_id = match harness {
        Harness::Codex => "codex",
        Harness::OpenCode => "opencode",
    };
    let mut command = vec![executable.to_owned()];
    command.extend(upstream);
    command.extend([
        "--gateway-agent-id".into(),
        agent_id.into(),
        "--native-memory-dir".into(),
        memory_dir,
        "--gateway-shards".into(),
        shards.to_string(),
        "--gateway-max-agents".into(),
        agents.to_string(),
        "--gateway-max-records".into(),
        records.to_string(),
        "--gateway-max-bytes".into(),
        bytes.to_string(),
    ]);
    for cache_tool in cache_tools {
        command.push("--gateway-cache-tool".into());
        command.push(cache_tool);
    }

    match harness {
        Harness::Codex => {
            let args = command[1..]
                .iter()
                .map(|argument| serde_json::to_string(argument).expect("strings serialize"))
                .collect::<Vec<_>>()
                .join(", ");
            let approval = if codex_auto_approve_tools {
                "# WARNING: opt-in auto-approval permits every tool from this upstream without a per-call prompt. Use only with a reviewed, trusted server.\ndefault_tools_approval_mode = \"approve\"\n"
            } else {
                ""
            };
            Ok(format!(
                "# Add to this project's .codex/config.toml after review.\n[mcp_servers.{server_name}]\ncommand = {}\nargs = [{args}]\n{approval}",
                serde_json::to_string(executable).expect("strings serialize")
            ))
        }
        Harness::OpenCode => {
            let config = serde_json::json!({
                "$schema": "https://opencode.ai/config.json",
                "mcp": {server_name: {"type": "local", "command": command, "enabled": true}}
            });
            serde_json::to_string_pretty(&config)
                .map(|json| format!("{json}\n"))
                .map_err(|error| error.to_string())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(harness: &str) -> Vec<String> {
        [
            "--harness",
            harness,
            "--upstream-stdio",
            "/usr/bin/node",
            "--upstream-arg",
            "/tmp/upstream.js",
            "--memory-dir",
            "/tmp/shared-memory",
            "--shards",
            "4",
            "--max-agents",
            "8",
            "--max-records",
            "1000",
            "--max-bytes",
            "1048576",
        ]
        .into_iter()
        .map(str::to_owned)
        .collect()
    }

    #[test]
    fn codex_and_opencode_snippets_use_distinct_agents_and_same_store() {
        let codex = render(&args("codex"), Path::new("/tmp/sqring")).unwrap();
        assert!(codex.contains("[mcp_servers.sqring]"));
        assert!(codex.contains("command = \"/tmp/sqring\""));
        assert!(codex.contains("\"--gateway-agent-id\", \"codex\""));
        assert!(codex.contains("\"--gateway-shards\", \"4\""));
        assert!(!codex.contains("default_tools_approval_mode"));

        let opencode = render(&args("opencode"), Path::new("/tmp/sqring")).unwrap();
        let json: serde_json::Value = serde_json::from_str(&opencode).unwrap();
        let command = json["mcp"]["sqring"]["command"].as_array().unwrap();
        assert_eq!(json["mcp"]["sqring"]["type"], "local");
        assert!(command
            .windows(2)
            .any(|part| part[0] == "--gateway-agent-id" && part[1] == "opencode"));
        assert!(command
            .windows(2)
            .any(|part| part[0] == "--native-memory-dir" && part[1] == "/tmp/shared-memory"));
    }

    #[test]
    fn init_rejects_missing_or_nonreproducible_inputs() {
        for mut bad in [
            vec!["--harness".to_owned(), "codex".to_owned()],
            args("codex"),
            args("codex"),
        ]
        .into_iter()
        .enumerate()
        {
            if bad.0 == 1 {
                let at = bad.1.iter().position(|arg| arg == "--shards").unwrap();
                bad.1[at + 1] = "0".into();
            } else if bad.0 == 2 {
                let at = bad.1.iter().position(|arg| arg == "--max-records").unwrap();
                bad.1[at + 1] = "2".into();
            }
            assert!(render(&bad.1, Path::new("/tmp/sqring")).is_err());
        }
    }

    #[test]
    fn cache_is_opt_in_and_generates_only_requested_tool() {
        let without = render(&args("codex"), Path::new("/tmp/sqring")).unwrap();
        assert!(!without.contains("--gateway-cache-tool"));
        let mut with = args("codex");
        with.extend(["--cache-tool".into(), "echo=60000".into()]);
        let rendered = render(&with, Path::new("/tmp/sqring")).unwrap();
        assert!(rendered.contains("--gateway-cache-tool"));
        assert!(rendered.contains("echo=60000"));
        with.pop();
        with.push("echo=0".into());
        assert!(render(&with, Path::new("/tmp/sqring")).is_err());
    }

    #[test]
    fn codex_tool_auto_approval_requires_explicit_opt_in() {
        let mut codex_args = args("codex");
        codex_args.push("--codex-auto-approve-tools".into());
        let generated = render(&codex_args, Path::new("/tmp/sqring")).unwrap();
        assert!(generated.contains("default_tools_approval_mode = \"approve\""));
        assert!(generated.contains("WARNING: opt-in auto-approval"));
        assert!(
            generated.find("[mcp_servers.sqring]").unwrap()
                < generated.find("default_tools_approval_mode").unwrap()
        );

        let mut opencode_args = args("opencode");
        opencode_args.push("--codex-auto-approve-tools".into());
        assert!(render(&opencode_args, Path::new("/tmp/sqring")).is_err());
    }
}
