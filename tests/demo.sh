#!/usr/bin/env bash
# DEMO DATA for visual tests: sends made-up hook payloads to a `serve-program` session, which the app labels DEMO DATA.
B="$(cd "$(dirname "$0")/.." && pwd)/target/${PROFILE:-debug}/claudarium"
h() { printf '%s' "$1" | "$B" hook; sleep "${2:-0.3}"; }
tool() { h "{\"hook_event_name\":\"$1\",\"agent_id\":$2,\"tool_name\":\"$3\",\"tool_use_id\":\"$4\",\"tool_input\":{$5}}" 0.1; }
meta() { D="${TMPDIR:-/tmp}/claudarium-demo/s/subagents"; mkdir -p "$D"; echo "{\"model\":\"$2\",\"description\":\"$3\",\"toolUseId\":\"$4\",\"agentType\":\"general-purpose\"}" > "$D/agent-$1.meta.json"
  h "{\"hook_event_name\":\"SubagentStart\",\"agent_id\":\"$1\",\"agent_type\":\"general-purpose\",\"transcript_path\":\"${TMPDIR:-/tmp}/claudarium-demo/s.jsonl\"}" 0.6; }
printf '\033[38;2;217;119;87m ▐▛███▜▌\n▝▜█████▛▘\n  ▘▘ ▝▝\033[0m\n\n DEMO DATA: no Claude process is running here.\n\n> '
sleep "${DELAY:-2}"
printf '{"model":{"id":"claude-opus-5-5","display_name":"Opus 5.5"},"effort":{"level":"high"},"context_window":{"used_percentage":12}}' | "$B" statusline >/dev/null
h '{"hook_event_name":"UserPromptSubmit","prompt":"Build the API and the UI"}'
tool PreToolUse null Agent t1 '"description":"Backend API"'; meta a1 claude-sonnet-5-5 "Backend API" t1
tool PreToolUse null Agent t2 '"description":"Research"'; meta a2 claude-haiku-5-5 "Research" t2
tool PreToolUse '"a1"' Edit e1 "\"file_path\":\"$PWD/src/app.rs\""; tool PreToolUse '"a2"' Read e2 "\"file_path\":\"$PWD/docs/ARCHITECTURE.md\""
[ -n "$MANY" ] && for i in 3 4 5 6; do tool PreToolUse '"a1"' Agent t$i "\"description\":\"Part $i\""; meta a$i claude-fable-5-2 "Part $i" t$i; done
h '{"hook_event_name":"SubagentStop","agent_id":"a2","last_assistant_message":"Found three sources."}'
[ -n "$MANY" ] && for i in $(seq 40); do tool PreToolUse '"a1"' Edit "x$i" "\"file_path\":\"$PWD/src/app.rs\""; tool PostToolUse '"a1"' Edit "x$i" "\"file_path\":\"$PWD/src/app.rs\""; tool PostToolUse '"a3"' Read "y$i" "\"file_path\":\"$PWD/src/git.rs\""; sleep 3; done
sleep "${HOLD:-3600}"
