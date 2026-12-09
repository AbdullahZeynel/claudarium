# Decisions

1. **Rust + ratatui + crossterm + portable-pty + vt100 + tiny-skia.** Toolchain is installed; one static-ish binary, low idle CPU.
2. **Hybrid rendering.** Text stays in terminal cells. Graph lines, glow, particles and mascots are drawn on RGBA canvases
   (tiny-skia) and shown with the kitty graphics protocol under/over the text. Other terminals get the same canvas as braille cells.
3. **One daemon, many clients.** `claudarium serve` owns the PTY and event store; every window is a client on a 0600 Unix socket.
   A detached panel on monitor 2 never starts a second Claude.
4. **Official signals only.** Hooks and statusLine are injected per launch with `claude --settings <file>`; `~/.claude` is never written.
   Subagent model names come from the transcript's `message.model`. Nothing is scraped from terminal text.
   `WorktreeCreate` is not hooked, because such a hook replaces the native behaviour.
5. **Native permissions untouched.** The app adds no permission flags. Hooks print nothing, so they never approve or deny.
6. **Mascots are original pixel art** in the lineage of Claude Code's block-character mascot, plus a Ferris-style crab. Labelled unofficial.
7. **Overnight worker.** The desktop app owns the first session. The supervisor takes over only after its transcript is silent for
   20 min and the limit has reset (in the end a background timer woke the desktop session itself). It starts a new session from the checkpoint (two processes must not write one transcript, and
   reloading the whole desktop conversation would waste quota), then resumes that same session after later interruptions.
   Same account and model, no bypass flag: acceptEdits plus a short allowlist; everything else is denied.
8. hypridle suspends this laptop after 15 idle minutes, so the supervisor holds a systemd *idle* inhibitor until it exits (09:30 at the latest).
