# Architecture

```mermaid
flowchart LR
    subgraph daemon["claudarium serve (one per project)"]
        pty["PTY + vt100 screen"]
        hub["event hub, log, prompt queue"]
    end
    claude["claude (real Claude Code)"] <-->|terminal bytes| pty
    claude -->|hooks, statusLine JSON| fwd["claudarium hook / statusline"]
    fwd -->|Unix socket 0600| hub
    meta["subagents/agent-*.meta.json"] -.->|model, title, parent| hub
    hub <-->|JSON lines| w1["window: panels, residents"]
    hub <-->|JSON lines| w2["detached panel on monitor 2"]
    git["git (read-only)"] --> w1
    tree["project files"] -->|imports, links, tests| w1
    proc["/proc"] -->|Claude's child processes| w1
```

| File | What it does |
|---|---|
| `src/server.rs` | The daemon: starts Claude in a PTY with a per-launch settings file, keeps the event log, sends queued prompts, restarts Claude with `--continue` |
| `src/proto.rs` | Socket messages and the hook-to-event normaliser (short texts, secret-looking lines dropped) |
| `src/model.rs` | Session state as a pure reducer over events. Replay runs the same reducer over a prefix of the log |
| `src/app.rs` | A window: layout, panels, menu, pickers, mouse, kitty graphics, residents |
| `src/layout.rs` | Split tree with tabs, presets and saved layouts |
| `src/canvas.rs` | Pixel drawing (tiny-skia) shown with the kitty graphics protocol, or as braille cells elsewhere; colour themes |
| `src/mascot.rs` | Residents, Ferris and the house: pixel art drawn in code, walking, naps and guests |
| `src/git.rs`, `src/brain.rs`, `src/procs.rs`, `src/ext.rs` | Watchers for git, the project graph, processes and extensions |
| `src/term.rs` | Draws the embedded terminal and turns keys and mouse back into bytes |

## Decisions

1. **Rust with ratatui, crossterm, portable-pty, vt100 and tiny-skia.** One binary, low idle CPU.
2. **Hybrid rendering.** Text stays in terminal cells. Wires, glow, particles and residents are drawn on RGBA canvases and shown with the kitty graphics protocol under the text. Other terminals get the same canvas as braille cells.
3. **One daemon, many windows.** `claudarium serve` owns the PTY and the event store; every window is a client on a 0600 Unix socket. A detached panel on a second monitor never starts a second Claude.
4. **Only official signals.** Hooks and the status line are added per launch with `claude --settings <file>`. `~/.claude` is never written. Subagent names and models come from the meta file Claude Code writes beside the transcript. Nothing is scraped from terminal text. `WorktreeCreate` is not hooked, because such a hook replaces the native behaviour.
5. **Native permissions untouched.** The app adds no permission flags. Hooks print nothing, so they never approve or deny.
6. **Switching extensions off.** The app keeps a per-project off-list and turns it into documented settings keys in the per-launch file: `skillOverrides`, `enabledPlugins`, `disabledMcpjsonServers`, `deniedMcpServers`. It takes effect when Claude restarts; Ctrl+Space C restarts it with `--continue`, so the conversation goes on.
7. **The prompt queue lives in the daemon.** Several windows may be open, and only one may send. A queued prompt goes in 1.5 s after the main session's `Stop` hook and never before Claude's first finished turn, so it cannot answer a trust or permission question.
8. **Original pixel art.** The residents follow the silhouette of the block mascot Claude Code prints in the terminal, plus a Ferris-style crab. They are unofficial and not model logos.
9. **Overnight worker.** The first version was built in one unattended night by Claude Code. A supervisor (`scripts/shift.py`) was ready to take over after a usage limit; see [docs/build](build/OVERNIGHT.md).
10. hypridle suspends the laptop it was built on after 15 idle minutes, so the supervisor holds a systemd idle inhibitor while it runs.
