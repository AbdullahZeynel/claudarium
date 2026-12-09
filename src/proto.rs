//! Messages between the daemon and its windows: one JSON object per line on a Unix socket.
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// A normalized, trimmed event. Only official sources produce these (hooks, statusLine, agent meta files).
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Ev {
    pub seq: u64,
    /// Unix milliseconds.
    pub ts: u64,
    /// Hook event name, or `AgentMeta` / `Status`.
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent_type: Option<String>,
    /// Agent a finished Agent tool call reports, used to link a call to its agent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub child: Option<String>,
    /// Set for shell commands that run tests, builds or linters.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub check: Option<String>,
    /// Numbers from statusLine, only the fields Claude Code supplied.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<Value>,
}

#[derive(Debug, Serialize, Deserialize)]
pub enum ToServer {
    Watch,
    Input(String),
    Resize(u16, u16),
    Hook(Value),
    Status(Value),
    Stop,
    /// Send this prompt after Claude finishes its current turn.
    Queue(String),
    Unqueue(usize),
    /// Restart Claude with `--continue`, picking up changed extension settings.
    Restart,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum ToClient {
    Info { cwd: String, cols: u16, rows: u16, demo: bool, #[serde(default)] pid: Option<u32> },
    Size(u16, u16),
    Pty(String),
    Ev(Ev),
    /// End of the backlog: later events are live and may animate.
    Live,
    Exit(Option<u32>),
}

const SECRET_MARKS: [&str; 9] = ["token", "secret", "password", "passwd", "api_key", "apikey", "authorization", "bearer", "sk-ant"];

/// Short single-line text for display. Lines that look like they carry credentials are dropped.
pub fn brief(s: &str, max: usize) -> String {
    let low = s.to_lowercase();
    if SECRET_MARKS.iter().any(|m| low.contains(m)) {
        return "(hidden: may contain a secret)".into();
    }
    let one = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if one.chars().count() <= max { one } else { one.chars().take(max - 1).chain(['…']).collect() }
}

/// The test, build or lint command inside a shell line, if there is one. A leading `?` means its exit code is hidden.
pub fn check_of(cmd: &str) -> Option<String> {
    const KNOWN: [&str; 26] = ["cargo test", "cargo build", "cargo check", "cargo clippy", "npm test", "npm run test", "npm run build", "npm run lint", "npm run check", "pnpm test", "pnpm build", "yarn test", "pytest",
        "python -m unittest", "python3 -m unittest", "go test", "go build", "go vet", "flutter test", "flutter analyze", "dart test", "make test", "npx tsc", "npx playwright test", "npx vitest", "ruff check"];
    let part = cmd.split(['\n', ';', '&', '|']).map(str::trim).find(|c| KNOWN.iter().any(|k| c.strip_prefix(*k).is_some_and(|r| r.is_empty() || r.starts_with(' '))))?;
    let name = KNOWN.iter().find(|k| part.starts_with(**k))?;
    let rest = &cmd[cmd.find(part)? + part.len()..];
    // The exit code is the check's own only if nothing but `&& ...` or a redirect follows it.
    Some(format!("{}{name}", if rest.contains(['|', ';', '\n']) { "?" } else { "" }))
}

/// Turn a hook payload into an event. Returns None for payloads without an event name.
pub fn from_hook(v: &Value) -> Option<Ev> {
    let s = |k: &str| v[k].as_str().map(str::to_owned);
    let inp = &v["tool_input"];
    let pick = |keys: &[&str]| keys.iter().find_map(|k| inp[*k].as_str()).map(|t| brief(t, 200));
    let kind = s("hook_event_name")?;
    let text = match kind.as_str() {
        "UserPromptSubmit" => v["prompt"].as_str().map(|t| brief(t, 200)),
        "Stop" | "SubagentStop" => v["last_assistant_message"].as_str().map(|t| brief(t, 400)),
        "Notification" => v["message"].as_str().map(|t| brief(t, 200)),
        "SessionStart" => s("source"),
        "SessionEnd" => s("reason"),
        "PostToolUseFailure" | "StopFailure" => v["error"].as_str().map(|t| brief(t, 200)),
        "TaskCreated" | "TaskCompleted" => v["task_subject"].as_str().map(|t| brief(t, 200)),
        _ => pick(&["description", "command", "pattern", "query", "url", "subject", "skill"]),
    };
    Some(Ev {
        agent: s("agent_id"),
        agent_type: s("agent_type"),
        tool: s("tool_name"),
        tool_id: s("tool_use_id").or_else(|| s("task_id")),
        path: ["file_path", "notebook_path", "path"].iter().find_map(|k| inp[*k].as_str()).map(str::to_owned),
        model: s("model"),
        check: (v["tool_name"] == "Bash").then(|| inp["command"].as_str().and_then(check_of)).flatten(),
        child: v["tool_response"]["agentId"].as_str().map(str::to_owned),
        text,
        kind,
        ..Ev::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn real_payloads_parse() {
        let evs: Vec<Ev> = include_str!("../tests/fixtures/hooks.jsonl")
            .lines().map(|l| from_hook(&serde_json::from_str(l).unwrap()).unwrap()).collect();
        assert_eq!(evs[0].kind, "SessionStart");
        let start = evs.iter().find(|e| e.kind == "SubagentStart").unwrap();
        let done = evs.iter().find(|e| e.kind == "PostToolUse").unwrap();
        assert_eq!(start.agent, done.child);
        assert_eq!(done.text.as_deref(), Some("Say hi"));
        assert!(evs.iter().any(|e| e.kind == "PermissionRequest" && e.path.as_deref() == Some("/nonexistent.txt")));
    }

    #[test]
    fn checks() {
        assert_eq!(check_of("cd x && cargo test --all 2>&1 | tail").as_deref(), Some("?cargo test"));
        assert_eq!(check_of("cd x && cargo test --all 2>&1").as_deref(), Some("cargo test"));
        assert_eq!(check_of("echo cargo test"), None);
        assert_eq!(check_of("cargo tester"), None);
    }

    #[test]
    fn secrets_are_hidden() {
        assert!(brief("curl -H 'Authorization: Bearer x'", 80).starts_with("(hidden"));
        assert_eq!(brief("a\n b", 10), "a b");
        assert_eq!(brief("çığöşü", 4), "çığ…");
    }
}
