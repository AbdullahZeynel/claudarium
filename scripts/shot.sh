#!/usr/bin/env bash
# Screenshot the app in an invisible nested Hyprland (headless output). Nothing appears on the live desktop.
#   scripts/shot.sh OUT.png SECONDS [claudarium args...]      real kitty window, 1920x1080
#   DEMO=1 scripts/shot.sh OUT.png SECONDS DIR                demo events, labelled as such
#   KEYS="ctrl+space 2" types keys two seconds before the picture
#   SHOT_HOME=DIR gives the app another home, so screenshots show sample extensions instead of yours
#   REC=12 scripts/shot.sh OUT.mp4 SECONDS ...                records 12 s of video after SECONDS
set -euo pipefail
while [[ "${1:-}" =~ ^(DEMO|MANY|CPU|KEYS|RAW|CONF|FONT|PROFILE|REC|SHOT_HOME)= ]]; do export "$1"; shift; done   # settings may also come first as arguments
case " $* " in *" --dangerously"*|*" --permission-mode"*|*" --allow-dangerously"*) echo "refused: no permission flags here"; exit 1 ;; esac
ROOT="$(cd "$(dirname "$0")/.." && pwd)"; OUT="$(realpath -m "$1")"; SECS="$2"; shift 2
B="$ROOT/target/${PROFILE:-debug}/claudarium"; T="$(mktemp -d)"; DIR="${*: -1}"
export CLAUDARIUM_RUN_DIR="$T/run"   # own sockets: never joins or stops a real session of the same folder
cat > "$T/h.lua" <<L
hl.config({ ecosystem = { no_update_news = true, no_donation_nag = true }, misc = { disable_hyprland_logo = true, disable_splash_rendering = true }, general = { gaps_in = 0, gaps_out = 0, border_size = 0 }, animations = { enabled = false } })
hl.monitor({ output = "SHOT-1", mode = "1920x1080@60", position = "0x0", scale = 1 })
hl.on("hyprland.start", function() hl.exec_cmd("hyprctl output create headless SHOT-1; sleep 0.4; for o in \$(hyprctl monitors -j | jq -r '.[].name' | grep -v '^SHOT-1\$'); do hyprctl output remove \$o; done") end)
L
before="$(hyprctl instances -j | jq -r '.[].instance' | sort)"
setsid -f dbus-run-session -- start-hyprland -- -c "$T/h.lua" > "$T/h.log" 2>&1 < /dev/null
SIG=""; for _ in $(seq 40); do sleep 0.25; SIG="$(comm -13 <(echo "$before") <(hyprctl instances -j | jq -r '.[].instance' | sort) | head -1)"; [ -n "$SIG" ] && break; done
[ -n "$SIG" ] || { tail "$T/h.log"; exit 1; }
I="$(hyprctl instances -j | jq -c --arg s "$SIG" '.[] | select(.instance==$s)')"; PG="$(ps -o pgid= -p "$(jq .pid <<<"$I")" | tr -d ' ')"
trap 'kill $K $S 2>/dev/null; kill -TERM -- "-$PG" 2>/dev/null; [ -n "${DEMO:-}" ] && "$B" stop "$DIR" 2>/dev/null; rm -rf "$T"' EXIT
export WAYLAND_DISPLAY="$(jq -r .wl_socket <<<"$I")"; K=""; S=""
sleep 1.5
if [ -n "${DEMO:-}" ]; then "$B" serve-program "$DIR" -- env PROFILE="${PROFILE:-debug}" MANY="${MANY:-}" "$ROOT/tests/demo.sh" & S=$!; sleep 0.5; fi
kitty --config "${CONF:-NONE}" -o font_family="JetBrainsMono Nerd Font" -o font_size="${FONT:-11}" -o allow_remote_control=socket-only --listen-on "unix:$T/k" env ${SHOT_HOME:+HOME="$SHOT_HOME"} "$B" "$@" > "$T/k.log" 2>&1 & K=$!
sleep "$SECS"
for k in ${KEYS:-}; do kitten @ --to "unix:$T/k" send-key "$k"; sleep 0.3; done
[ -n "${RAW:-}" ] && { kitten @ --to "unix:$T/k" send-text "$RAW"; sleep 1; }   # escape sequences, e.g. mouse reports
[ -n "${KEYS:-}" ] && sleep 2
[ -n "${CPU:-}" ] && { p=$(pgrep -P $K -f claudarium | head -1); a=$(awk '{print $14+$15}' /proc/$p/stat); ka=$(awk '{print $14+$15}' /proc/$K/stat); sleep 5; echo "cpu: app $(( ($(awk '{print $14+$15}' /proc/$p/stat)-a)/5 ))% kitty $(( ($(awk '{print $14+$15}' /proc/$K/stat)-ka)/5 ))% rss $(awk '/VmRSS/{print $2/1024}' /proc/$p/status) MB"; }
if [ -n "${REC:-}" ]; then   # REC=SECONDS records a video instead of a picture
  wf-recorder -y -o SHOT-1 -r 30 -f "$OUT" > "$T/rec.log" 2>&1 & R=$!; sleep "$REC"; kill -INT $R; wait $R 2>/dev/null || true
else grim -o SHOT-1 "$OUT"; fi
cat "$T/k.log"; echo "saved $OUT"
