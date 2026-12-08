#!/usr/bin/env bash
# User-local install. `claude` itself is not touched. Undo: scripts/install.sh --uninstall
set -euo pipefail
cd "$(dirname "$0")/.."; T="$HOME/.local/bin/claudarium"
if [ "${1:-}" = --uninstall ]; then rm -f "$T"; echo "removed $T (session logs stay in ~/.local/state/claudarium)"; exit; fi
cargo build --release --locked
install -Dm755 target/release/claudarium "$T"; echo "installed $T"
