# Morning session, 2026-12-09

Second session, about 07:20 to 08:30, Claude Code (Opus 5.5) with two Sonnet subagents: one for the publication files (licence, CI, contributing, changelog, security), one for research on a sibling project.

## Built

- Colour themes: clay, paper, night, contrast (Ctrl+Space t, or `CLAUDARIUM_THEME`).
- Prompt queue in the daemon: sent 1.5 s after the main session's `Stop` hook, never before Claude's first finished turn, once.
- Processes panel from `/proc` below Claude's pid, with CPU, memory and a history line; `x` twice sends TERM.
- Tray for files and clipboard images, with a PNG preview in kitty.
- Running projects as tabs in the header; Ctrl+Space P switches the window to another project.
- Skills, plugins and MCP servers switched off per project, applied by restarting Claude with `--continue` (Ctrl+Space C).
- Two-column menu for short terminals, `--version`, `scripts/media.sh` for the README pictures.

## Verified

- `skillOverrides` and `deniedMcpServers` in a `--settings` file hide a skill and an MCP server in Claude Code 2.1.340 (one short Haiku call in an already trusted test folder).
- `tests/real_claude.py`: a real Claude is restarted from the window, gets the override in its settings, starts a new session, and the Processes panel lists its processes. No tokens are spent.
- New end-to-end tests: queue sends once and only after a finished turn; named layouts; editor and detach open kitty with the right arguments (a stand-in kitty records them); kitty desktop notification when the window is unfocused; mouse-wheel scrollback in inline mode.
- 23 Rust tests, 5 window tests, 11 supervisor tests, clippy clean with `-D warnings`.

## A mistake

At 07:46 the user opened `claudarium ~/Git/claudarium` in their own kitty. A screenshot run started a minute later for the same folder. Sessions are found by folder, so the screenshot window joined the user's session instead of a demo one, and the script's clean-up then sent `stop`, which ended the user's Claude. The conversation itself can be continued with `-- --continue`.
Fix: `CLAUDARIUM_RUN_DIR` gives test and screenshot sessions their own socket folder; `scripts/shot.sh` and `tests/real_claude.py` always set it, and the window tests use their own runtime folder.

## Still not verified

Two physical monitors, many hours of use, a real permission question on screen, `enabledPlugins` and `disabledMcpjsonServers` (no plugin or project MCP file was at hand), the queue during a real long turn.
