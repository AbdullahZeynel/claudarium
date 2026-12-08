# Progress

State at 2026-12-09 02:50. Everything listed as working was run, not just compiled.

**Working:** daemon with one PTY and many windows; hook/statusLine adapter (parser tested on recorded real payloads); agent network; git graph; workspace,
inspector, timeline, tasks and diff panels; 7 layouts; residents; kitty graphics. 11 Rust tests, 11 supervisor tests.
The real Claude Code starts inside the Claude panel and shows its native trust prompt (docs/shots/real-claude.png).

**Not verified yet:** a real prompt with subagents through the embedded session (never answer the trust prompt for the user; use a folder that is
already trusted), detach, mouse drag, paste, replay, saved layout, half-block fallback, second monitor.

**Not built:** Project Brain and Extensions panels (they say so on screen), attachments, opening files in the editor, session tabs, themes, prompt library.

## Next, in order
1. Network redraw costs 34% of one core with 7 agents (release). Cache the halo/cards, cap the ambient rate, skip unchanged canvases.
2. Verify the list above with `scripts/shot.sh` (settings go first as arguments: `scripts/shot.sh DEMO=1 PROFILE=release out.png 9 DIR`), look at the pictures, fix.
3. "model not reported" is cut off on the card; the resident covers the "Agents" title when it sits; Ferris looks flat, give him more height.
4. M7 Project Brain (src/brain.rs, `ignore` crate is already a dependency). Then Extensions, attachments, editor.
5. README details, capability matrix, asset notes, docs/REPORT.md.
