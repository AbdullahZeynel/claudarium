# Claudarium

A living terminal around the real Claude Code. Unofficial; not an Anthropic product.

    scripts/install.sh          # builds and installs ~/.local/bin/claudarium
    claudarium ~/some/project   # opens it, or joins its running session
    claudarium --panel network ~/some/project   # one panel of the same session, for another monitor
    claudarium status | stop DIR

Typing goes to Claude. **Ctrl+Space** opens the menu (layouts, resize, add, detach, residents, reduced motion, replay).
Drag panel borders with the mouse; click a resident to say hello. Best in kitty; other terminals get a half-block version.

State: [docs/PROGRESS.md](docs/PROGRESS.md). Design: [docs/DECISIONS.md](docs/DECISIONS.md). Overnight supervisor: `scripts/shift.py status|stop|start`.
