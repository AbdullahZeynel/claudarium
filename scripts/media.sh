#!/usr/bin/env bash
# Rebuild the pictures in docs/media from demo sessions (labelled DEMO DATA), in an invisible nested Hyprland.
# The app sees a sample home with made-up extensions and a temporary state folder, so nothing of yours is shown.
set -euo pipefail
cd "$(dirname "$0")/.."; R="$PWD"; M="$R/docs/media"; mkdir -p "$M"
W="$(mktemp -d)"; trap 'rm -rf "$W"' EXIT
H="$W/home"; mkdir -p "$H/.claude/skills"
for s in "release-notes:Write release notes from merged pull requests" "db-migrations:Plan and check database migrations" "ui-review:Review screens against the design system"; do
  mkdir -p "$H/.claude/skills/${s%%:*}"; printf -- '---\nname: %s\ndescription: %s\n---\n' "${s%%:*}" "${s#*:}" > "$H/.claude/skills/${s%%:*}/SKILL.md"; done
echo '{"mcpServers":{"github":{"type":"http"},"postgres":{"type":"stdio"},"browser":{"type":"stdio"}}}' > "$H/.claude.json"
echo '{"enabledPlugins":{"rust-analyzer-lsp@claude-plugins-official":true}}' > "$H/.claude/settings.json"
export XDG_STATE_HOME="$W/state" SHOT_HOME="$H"
P="$XDG_STATE_HOME/claudarium/$(basename "$R")"
shot() { scripts/shot.sh DEMO=1 MANY=1 PROFILE=release "$@" 2>&1 | tail -1 || true; }   # its cleanup may fail; the files are checked at the end
cargo build --release --quiet
shot "$W/development.png" 16 .
mkdir -p "$XDG_STATE_HOME/claudarium"
echo '{"row":[[0.3,{"col":[[0.55,{"panel":"network"}],[0.45,{"panel":"processes"}]]}],[0.4,{"panel":"claude"}],[0.3,{"col":[[0.5,{"panel":"tray"}],[0.5,{"tabs":[["extensions","tasks"],0]}]]}]]}' > "$XDG_STATE_HOME/claudarium/layout.json"
d=$(ls -d "$XDG_STATE_HOME"/claudarium/*-*/ | head -1); printf '%s\n%s\n' "$R/docs/media/development.png" "$R/Cargo.toml" > "$d/tray.txt"
cp "$W/development.png" "$M/development.png"
for t in clay paper night contrast; do CLAUDARIUM_THEME=$t shot "$W/theme-$t.png" 14 .; done
cp "$W/theme-paper.png" "$M/panels.png"
rm "$XDG_STATE_HOME/claudarium/layout.json"
ffmpeg -v error -y -i "$W/theme-clay.png" -i "$W/theme-paper.png" -i "$W/theme-night.png" -i "$W/theme-contrast.png" -filter_complex "[0][1][2][3]xstack=inputs=4:layout=0_0|w0_0|0_h0|w0_h0,scale=1920:-1" "$M/themes.png"
shot "$M/brain.png" 22 --layout brain .
shot "$M/git.png" 10 --layout git .
REC=17 shot "$W/agents.mp4" 1 --layout agents .
ffmpeg -v error -y -ss 1.2 -t 15 -i "$W/agents.mp4" -vf "fps=12,scale=1200:-1:flags=lanczos,split[a][b];[a]palettegen=max_colors=96:stats_mode=diff[p];[b][p]paletteuse=dither=bayer:bayer_scale=4:diff_mode=rectangle" "$M/agents.gif"
for f in development panels themes brain git; do [ -s "$M/$f.png" ] || { echo "missing $f.png"; exit 1; }; done; [ -s "$M/agents.gif" ]; ls -la "$M"
