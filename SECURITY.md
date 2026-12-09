# Security

Claudarium is unofficial and not affiliated with Anthropic. It wraps the real Claude Code and never answers its permission prompts for you.

## What it reads and writes
- Reads: the project folder (git state, file tree), Claude Code's hook events and output, and `~/.claude` (read only, never written).
- Writes: its own state under `~/.local/state/claudarium` (logs, layouts, preferences, the tray, clipboard images you paste into it, extensions you switched off) and a Unix socket in `$XDG_RUNTIME_DIR`.
- In the project, only when you ask: a new skill under `.claude/skills/`.
- Claude is started with an extra settings file (`--settings`) that adds hooks, a status line if you have none, and the extensions you switched off. Your own settings files are not changed.
- The Processes panel can send TERM to a process Claude started, after you press `x` twice. It never touches other processes.

## Logs
Session logs live in `~/.local/state/claudarium` (directories 0700, files 0600). Only the last 20 per project are kept, and lines that look like secrets are dropped before writing.

## Socket
The daemon socket in `$XDG_RUNTIME_DIR` has mode 0600, so only your user can talk to it.

## Reporting a problem
Please do not open a public issue for a vulnerability. Open a private security advisory on GitHub (Security tab, "Report a vulnerability") for this repository.
