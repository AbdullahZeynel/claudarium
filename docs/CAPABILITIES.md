# Capabilities and sources

Checked on 2026-12-09 with Claude Code 2.1.340 and kitty 0.51.1 on CachyOS (Hyprland).

| What | Source | Status |
|---|---|---|
| Session, tool, permission, subagent events | [hooks](https://code.claude.com/docs/en/hooks), added per launch with [`--settings`](https://code.claude.com/docs/en/cli-reference) | Seen in real sessions: SessionStart/End, UserPromptSubmit, Pre/PostToolUse, PermissionRequest, SubagentStart/Stop, Stop. The other hooked events are handled but were not seen live |
| Model, effort, context %, 5h and weekly use | [statusLine](https://code.claude.com/docs/en/statusline) JSON | Real. If you have your own statusLine it is kept, and these numbers are missing |
| Subagent model, title, parent | `subagents/agent-*.meta.json` beside the transcript | Real, but an undocumented file: a Claude Code update may change it. Then cards say "no model yet" |
| Test/build results | Bash tool events | Tested with unit tests. "ran" means a pipe hid the exit code |
| Git graph, status, diff | `git`, read-only, no optional locks | Real, checked on repos with merges and worktrees |
| Graph links | imports in Rust, JS/TS, Python, Dart, C includes; Markdown links; test file names | Real. Each link shows its file and line. Aliased and package imports are not resolved |
| Pixel graphics | [kitty graphics protocol](https://sw.kovidgoyal.net/kitty/graphics-protocol/), temp-file transport | Real |
| Switching extensions off | `skillOverrides`, `deniedMcpServers`, `disabledMcpjsonServers`, `enabledPlugins` in the per-launch settings | `skillOverrides` and `deniedMcpServers` seen working with 2.1.340: a skill and an MCP server disappeared from Claude's list. The two others follow the [settings docs](https://code.claude.com/docs/en/settings) and were not tried, because no project MCP file or plugin was at hand |
| Restart keeping the conversation | `claude --continue` | Real: `tests/real_claude.py` restarts a real Claude and sees a new SessionStart |
| Prompt queue | `Stop` hook of the main session | Tested end to end with a stand-in program, not yet with a real long turn |
| Processes | `/proc` below Claude's pid | Real: a real session showed its MCP servers and shells |
| Desktop notifications | kitty's [OSC 99](https://sw.kovidgoyal.net/kitty/desktop-notifications/) | The escape is tested; whether your desktop shows it depends on kitty and your notification daemon |
| Clipboard images | `wl-paste` (Wayland) | Saved as PNG in the app's state folder, then mentioned to Claude like any file |
| Thinking, hidden reasoning, cost | | Not shown |

## Art

All sprites are drawn in code in `src/mascot.rs`. The residents follow the silhouette of the mascot Claude Code prints in the terminal; they are unofficial and not model logos.
Ferris is an own drawing of the [Rust mascot](https://rustacean.net/). No image files are bundled with the program; `docs/media` holds screenshots of demo sessions, made with `scripts/media.sh`.
Dependencies are MIT, Apache-2.0, BSD, Zlib, Unlicense, WTFPL or similar (`cargo metadata`).
