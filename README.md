<div align="center">

# Claudarium

**A living terminal around the real Claude Code.**
Your agents, git history and project become moving pictures, and small residents react to what really happens.

[![CI](https://github.com/AbdullahZeynel/claudarium/actions/workflows/ci.yml/badge.svg)](https://github.com/AbdullahZeynel/claudarium/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-d97757.svg)](LICENSE)
![Rust 1.88+](https://img.shields.io/badge/rust-1.88%2B-b0a08a.svg)
![Linux](https://img.shields.io/badge/platform-linux-8faa7d.svg)

![Subagents branching out of the main session](docs/media/agents.gif)

<sub>Unofficial. Not made by or affiliated with Anthropic. The animation above is a demo session (labelled DEMO DATA); everything in a normal session comes from Claude Code itself.</sub>

</div>

## What it is

Claudarium runs the real `claude` command inside a window that also shows:

- **Agents.** The main session and every subagent as cards with model, title, status and what it is doing. A clay packet runs down a wire when work is handed out, a green one runs back with the result.
- **Git.** A live commit graph with branches, refs and worktrees. New commits arrive with a ripple; Enter shows the diff.
- **Project Brain.** An Obsidian-style map of your files, linked by real imports, Markdown links and test names. The agent at work stands on the file it is touching.
- **Residents.** Small pixel characters in the style of Claude Code's own mascot walk along the panel edges. Each subagent steps out of the house as a guest and walks home when it is done. Ferris cheers for commits. At night everyone naps more.
- **The tools around the chat.** A Tray for files and clipboard images, a prompt queue that sends the next prompt when Claude finishes, the processes Claude started, its tasks and test results, a timeline, replays of past sessions, and switches for your skills, plugins and MCP servers.

Claude Code keeps working exactly as usual: its own prompt, slash commands, permission questions and keyboard shortcuts.

![Development layout](docs/media/development.png)

## Install

You need Linux, [Rust](https://rustup.rs) 1.88 or newer, [Claude Code](https://code.claude.com) (`claude` on your PATH) and git. [kitty](https://sw.kovidgoyal.net/kitty/) is recommended: it shows the pixel graphics and the residents. Other terminals get the same pictures drawn in braille, without residents.

```bash
git clone https://github.com/AbdullahZeynel/claudarium
cd claudarium
scripts/install.sh            # builds and installs ~/.local/bin/claudarium
```

`scripts/install.sh --uninstall` removes it again. Your `claude` command is not changed.

## Use

```bash
claudarium ~/some/project                   # open it, or join its running session
claudarium ~/some/project -- --continue     # anything after -- goes to claude
claudarium --layout brain ~/some/project    # development, agents, git, brain, focus, ambient, overnight
claudarium --panel network ~/some/project   # one panel of the same session, e.g. on a second monitor
claudarium status
claudarium stop ~/some/project
```

Typing goes to Claude. **Ctrl+Space** opens the menu with every command; [docs/KEYS.md](docs/KEYS.md) lists them all. A few to start with:

| Ctrl+Space then | |
|---|---|
| `1`…`7` | switch layout |
| `a` `A` `T` `x` `z` | add a panel beside, below, as a tab; hide; maximize |
| `d` | detach the panel into its own window |
| `t` | colour theme |
| `f` / `i` | mention a file to Claude / put it in the tray |
| `u` | queue a prompt for when Claude is done |
| `R` / `H` | replay this session / an earlier one |
| `P` | switch the window to another running project |
| `C` | restart Claude with `--continue` |

Drag panel borders with the mouse, click tabs, cards, commits, graph nodes and residents.

<table>
<tr>
<td width="50%"><img src="docs/media/brain.png" alt="Project Brain"><br><sub><b>Project Brain.</b> Files linked by imports, doc links and tests; each link shows the file and line it comes from.</sub></td>
<td width="50%"><img src="docs/media/git.png" alt="Git graph and diff"><br><sub><b>Git.</b> Lanes, merges, refs and the diff of the selected commit.</sub></td>
</tr>
<tr>
<td width="50%"><img src="docs/media/panels.png" alt="Processes, Tray and Extensions in the paper theme"><br><sub><b>Processes, Tray and Extensions</b> in the paper theme.</sub></td>
<td width="50%"><img src="docs/media/themes.png" alt="Four themes"><br><sub><b>Themes:</b> clay, paper, night and contrast.</sub></td>
</tr>
</table>

![A real Claude Code session with two subagents](docs/shots/real-claude.png)
<sub>A real session: Claude Code started two Haiku subagents, and their names, models and results came from Claude Code itself.</sub>

## How it works

```mermaid
flowchart LR
    claude["claude"] <-->|PTY| daemon["claudarium serve"]
    claude -->|hooks, status line| hook["claudarium hook"] -->|Unix socket| daemon
    daemon <--> w1["window"]
    daemon <--> w2["detached panel"]
```

One small daemon per project owns the Claude process and an event log. Every window, including a panel detached to a second monitor, is a client of it, so there is only ever one Claude. Claude Code reports what happens through its documented [hooks](https://code.claude.com/docs/en/hooks) and [status line](https://code.claude.com/docs/en/statusline), which Claudarium adds for each launch with `claude --settings`. Nothing is read from the screen and `~/.claude` is never written. Details: [architecture](docs/ARCHITECTURE.md), [what each picture is based on](docs/CAPABILITIES.md).

## Privacy and safety

- Everything stays on your computer. Short event logs (lines that look like secrets dropped) are kept in `~/.local/state/claudarium`, readable only by you, the last 20 per project.
- Claude Code's permission questions are untouched; the app never answers them and adds no permission flags.
- Switching an extension off only changes the settings file Claudarium passes at launch, never your own settings.
- See [SECURITY.md](SECURITY.md).

## Limitations

- Linux only. Developed on CachyOS with Hyprland and kitty; tested by hand there and in CI on Ubuntu without a display.
- Subagent model names come from a file Claude Code writes but does not document. If an update changes it, cards say "no model yet".
- Thinking, cost and the content of Claude's answers are not shown: Claude Code does not report them to hooks.
- Not checked yet: two physical monitors, many hours of continuous use.

## How it was built

The first version was written in one unattended night by Claude Code (Opus 5.5) from a design brief, with a small supervisor ready to resume work after a usage limit. The next morning it added the themes, tray, queue, processes and extension switches. The build notes, mistakes included, are in [the overnight report](docs/build/OVERNIGHT.md) and [the morning notes](docs/build/MORNING.md).

## Contributing

Issues and pull requests are welcome; see [CONTRIBUTING.md](CONTRIBUTING.md). `scripts/media.sh` rebuilds every picture in this README from demo sessions.

## License

[MIT](LICENSE). Claude and Claude Code are trademarks of Anthropic; this project is not endorsed by Anthropic. Ferris is the unofficial Rust mascot by Karen Rustad Tölva, drawn here in our own pixels.
