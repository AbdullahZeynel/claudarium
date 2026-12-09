# Claudarium

A living terminal around the real Claude Code: agents, git history and your project as moving pictures, with small residents who react to what really happens.
Unofficial; not an Anthropic product.

![Real session](docs/shots/real-claude.png)

## Start

    scripts/install.sh                        # builds, installs ~/.local/bin/claudarium (undo: --uninstall)
    claudarium ~/some/project                 # opens it, or joins its running session
    claudarium ~/some/project -- --continue   # anything after -- goes to claude
    claudarium --layout ambient ~/some/project
    claudarium --panel network ~/some/project # one panel of the same session, e.g. on the second monitor
    claudarium status
    claudarium stop ~/some/project

Needs Rust to build, `claude` and `git` on PATH. Best in kitty. Other terminals get a plainer braille version without residents.

## Use

Typing goes to Claude. **Ctrl+Space** opens the menu with every command. Esc in another panel returns to Claude.

- Mouse: drag panel borders, click tabs, agents, commits, graph nodes and residents. Shift+drag selects text (kitty).
- Files: Ctrl+Space `f` mentions a file in the prompt; nothing is sent until you press Enter. Ctrl+V images and dropped files use Claude Code's own handling.
- Brain: arrows select, `/` find, `t` switch link type, `+ -` zoom, drag to pan, `@` mention, Enter opens.
- Prompt library: one prompt per line in `~/.local/state/claudarium/prompts.txt`.
- Less motion: Ctrl+Space `r`, or `CLAUDARIUM_REDUCED_MOTION=1`.

## What the pictures mean

Clay packet going down a wire: an agent was started. Green packet going up: its result came back. Breathing light: working. Gold and waving: Claude needs you.
A subagent steps out of the house as a guest, cheers when it is done and walks home. In the Brain, an agent stands at the file its last tool call named.
Walking, naps and swaying wires are decoration. Made-up data appears only in test sessions and is labelled DEMO DATA.

## Privacy

Everything stays on this computer. Event logs (short, with lines that look like secrets dropped) are in `~/.local/state/claudarium`, readable only by you, the last 20 per project.
`~/.claude` is never written. Claude Code's permission prompts work as usual; the app never answers them.

More: [report](docs/REPORT.md), [capabilities](docs/CAPABILITIES.md), [decisions](docs/DECISIONS.md).
