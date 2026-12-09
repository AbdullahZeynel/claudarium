# Keys

Typing goes to Claude. **Ctrl+Space** opens the menu; the next key is a command. Esc in any other panel returns to Claude.

## Menu (Ctrl+Space, then)

| Key | | Key | |
|---|---|---|---|
| Tab | next panel | c | focus Claude |
| 1–7 | layouts: development, agents, git, brain, focus, ambient, overnight | z | maximize / restore |
| x | hide panel | a / A / T | add a panel beside / below / as a tab |
| [ ] | previous / next tab | w | swap with the next panel |
| ← → ↑ ↓ | resize (repeat while the menu stays open) | d | detach the panel to its own kitty window |
| s | save as the start layout | S / L | save / load a named layout |
| t | colour theme: clay, paper, night, contrast | b | own background / terminal background |
| m | residents on / off | r | reduced motion |
| g | pixel graphics on / off | n | desktop notifications on / off |
| R | replay this session | H | replay an earlier session of this project |
| f | mention a file to Claude | i | add a file to the tray |
| e | open a file in your editor | l | prompt library (`~/.local/state/claudarium/prompts.txt`) |
| u | queue a prompt for when Claude is done | C | restart Claude with `--continue` (applies extension changes) |
| P | switch this window to another project | p | open another project in a new window |
| q | close the window; the session keeps running | Q | end the session |

## Panels

| Panel | Keys |
|---|---|
| Agents | arrows or mouse select a card; the Inspector shows what it did |
| Git | arrows select a commit, Enter shows its diff |
| Workspace | arrows select a changed file, Enter diff, e edit, a or + add to the tray |
| Project Brain | arrows move between files, / find, t link type, + − zoom, drag to pan, @ mention, a add to the tray, Enter open |
| Tasks | Claude's tasks, test and build results, queued prompts: d removes one, u adds one |
| Extensions | space switches a skill, plugin or MCP server off or on for this project, Enter opens it, n new project skill |
| Processes | processes Claude started, with CPU and memory; x twice sends TERM to the selected one |
| Tray | Enter puts every file in Claude's prompt as a mention, d remove, c clear, a add, v paste a clipboard image; drop or paste paths into it |
| Replay | ← → step, Home End jump, space plays, Esc ends |

Mouse: drag borders to resize, click tabs, cards, commits, graph nodes, residents and the project names in the header. Shift+drag selects text in kitty.
