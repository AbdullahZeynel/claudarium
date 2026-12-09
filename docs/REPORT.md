# Overnight report, 2026-12-09

| Time | |
|---|---|
| 02:30 | Start. 5-hour window 85% used |
| 02:50 | Core, agent network, git graph, residents working; stopped at 96% |
| 04:50 | Window reset |
| 04:52 | The desktop session woke itself with a background timer and went on. **This is a real, observed continuation after a usage reset** |
| 05:15 | Brain, extensions, tabs, replay, guests, house, tests, docs done |

The supervisor (`scripts/shift.py`) ran all night as a fallback and was not needed. Its takeover is tested only with a fake clock and fake CLI.

## Verified

- Real Claude Code in the app: typing, Turkish characters, two real subagents with correct names, models and results, live usage numbers, native trust prompt.
- Detach to a second window, mouse drag of borders, clickable tabs, menus, file picker, replay of this and earlier sessions, a commit appearing live.
- 19 Rust tests, 2 end-to-end window tests (shared session, resize, paste, clipboard, clean exit), 11 supervisor tests.
- Release build at 1920x1080, share of one core: about 3% idle to 11% with 7 animated agents. Two and a half minutes with stable memory (16 to 24 MB).

## Not verified

Two physical monitors (one was connected), hours of use, a real permission request on screen, desktop notifications, opening the editor, named layouts, scrollback in Claude's inline mode.

## Not built

- Turning skills, MCP servers or plugins on and off in the app. Extensions lists them and opens files; Enter on a server or plugin puts `/mcp` or `/plugin` in the prompt. New project skills can be created.
- An attachment tray (Claude's own prompt shows attachments), project tabs (each project is a window), colour themes (only own or terminal background), prompt queue, process monitor.

## One mistake

A test script typed a prompt while Claude's trust question was on screen. The default answer is "No, exit", so nothing was trusted. The script now types only at a normal prompt.

## Commands

    scripts/shift.py status | stop | start --until HH:MM
    cargo test && cargo build --release && python3 tests/test_window.py && python3 tests/test_shift.py
    scripts/shot.sh DEMO=1 PROFILE=release out.png 12 --layout agents .    # invisible screenshot
