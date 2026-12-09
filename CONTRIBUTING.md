# Contributing

Claudarium is unofficial and not affiliated with Anthropic. Issues and pull requests are welcome.

## Build
    cargo build            # debug binary in target/debug
    cargo build --release  # target/release/claudarium, used by the end-to-end tests

## Test
    cargo clippy --all-targets --locked -- -D warnings
    cargo test --locked
    python3 tests/test_window.py   # end to end in pseudo-terminals; needs no Claude
    python3 tests/test_shift.py    # supervisor tests

`tests/test_window.py` uses `target/release/claudarium` unless `CLAUDARIUM_BIN` is set.
`tests/real_claude.py` is opt-in: it needs a real Claude and a trusted folder, so never run it in CI.

## Screenshots
`scripts/shot.sh OUT.png SECONDS [args...]` takes a headless screenshot in an invisible nested
Hyprland (needs Hyprland, kitty, jq). Read the header of the script for the options
(`DEMO=1`, `KEYS="..."`, `REC=12` for video). Nothing appears on your live desktop.

## Ground rules
- No made-up data outside test sessions, and those must be labelled DEMO DATA.
- Claude Code's permission prompts are never answered by the app.
- `~/.claude` is never written.
- Keep the dense code style. Do not run a formatter and do not reformat whole files; keep diffs small.
- Add tests with features.
- Check that clippy and all tests above pass before you open a pull request.
