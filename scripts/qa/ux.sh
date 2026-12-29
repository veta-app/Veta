#!/usr/bin/env bash
# Runs the GUI usability scenarios (tests/scenarios/ux/*.sh, #294) in a
# virtual screen (Xvfb, 1280×800) and saves their screenshots in
# target/ux/<scenario>/, with the app's log (veta.log), to be looked at
# by hand. Linux only; needs
# xvfb-run, xdotool and ImageMagick's import.
#
#   scripts/qa/ux.sh                      # every scenario
#   scripts/qa/ux.sh 001                  # those whose name contains 001
#
# Each scenario is a bash script using the helpers below: start FILE…,
# shot NAME, click X Y, double X Y, right X Y, key KEYS…, type TEXT,
# wait_s SECONDS, stop.
set -euo pipefail
root="$(cd "$(dirname "$0")/../.." && pwd)"
# A release build: Xvfb has no GPU, so the app draws in software, which a
# debug build does too slowly (screenshots then show frames a second or more
# behind).
if [[ -z "${VETA_BIN:-}" ]]; then
  cargo build --release -p veta --manifest-path "$root/Cargo.toml"
  export VETA_BIN="$root/target/release/veta"
fi
export UX_ROOT="$root"

helpers='
set -euo pipefail
work="$(mktemp -d)"
cp "$UX_ROOT"/tests/scenarios/files/* "$work"/
mkdir -p "$work/config"
export VETA_CONFIG_DIR="$work/config" VETA_INSTANCE_DIR="$work/config"
export VETA_UPDATE_URL="file:///nonexistent"
cd "$work"
pid=""
start() { "$VETA_BIN" "$@" & pid=$!; sleep "${UX_START:-6}";
  win=$(xdotool search --name Veta | head -1); xdotool windowfocus "$win" 2>/dev/null || true; }
shot() { sleep 0.3; import -window root "$UX_OUT/$1.png"; echo "  $1.png"; }
click() { xdotool mousemove "$1" "$2" click 1; sleep 0.6; }
double() { xdotool mousemove "$1" "$2" click --repeat 2 --delay 80 1; sleep 0.6; }
right() { xdotool mousemove "$1" "$2" click 3; sleep 0.6; }
# F keys go by number (F1 is 67): with the keyboard definitions of newer
# systems (Ubuntu 26.04) xdotool adds Alt to them by name.
key() { local k keys=(); for k in "$@"; do
    [[ "$k" =~ ^(.*\+)?F([1-9]|10)$ ]] && k="${BASH_REMATCH[1]}$((66 + BASH_REMATCH[2]))"
    keys+=("$k"); done
  xdotool key --delay 120 "${keys[@]}"; sleep 0.6; }
type() { xdotool type --delay 60 "$1"; sleep 0.4; }
wait_s() { sleep "$1"; }
stop() { [[ -n "$pid" ]] && kill "$pid" 2>/dev/null; wait "$pid" 2>/dev/null || true; pid="";
  cp "$work/config/logs/veta.log" "$UX_OUT/" 2>/dev/null || true; }
trap stop EXIT
'

filter="${1:-}"
# In a workflow run, a table of the scenarios on the run's page.
summary="${GITHUB_STEP_SUMMARY:-/dev/null}"
{ echo "## Usability scenarios on Linux"; echo
  echo "Screenshots in the usability-screenshots artifact; a person judges them (tests/scenarios/ux/REVIEW.md)."; echo
  echo "| Scenario | Ran | Screenshots |"; echo "|---|---|---|"; } >> "$summary"
for script in "$root"/tests/scenarios/ux/*.sh; do
  name="$(basename "$script" .sh)"
  [[ -n "$filter" && "$name" != *"$filter"* ]] && continue
  export UX_OUT="$root/target/ux/$name"
  rm -rf "$UX_OUT"; mkdir -p "$UX_OUT"
  echo "$name"
  xvfb-run -a -s "-screen 0 1280x800x24" bash -c "$helpers
source \"$script\"" && ran=ok || { ran="**FAILED**"; echo "  $name failed"; }
  echo "| $name | $ran | $(ls "$UX_OUT"/*.png 2>/dev/null | wc -l | tr -d ' ') |" >> "$summary"
done
