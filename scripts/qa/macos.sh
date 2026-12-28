#!/usr/bin/env bash
# Checks the macOS package on a Mac: mounts dist/Veta-*.dmg for this machine,
# checks the bundle (signature, Info.plist, oldest macOS, libraries), copies
# the app out as a user would, and runs it. Called by scripts/qa/test.sh in
# the QA workflow; by hand, after scripts/release.sh:
#
#   scripts/qa/macos.sh [DMG]
#
# Prints a line per check ("ok: …", "FAILED: …", "note: …") and exits with a
# failure if one failed. Screenshots go to dist/qa-macos-*.png, where the
# workflow picks them up; it can't judge them, look at them by hand.
set -uo pipefail
cd "$(dirname "$0")/../.."
root=$(pwd)
arch=$(uname -m)
dmg=${1:-$(ls "dist/Veta-"*"-${arch/arm64/aarch64}.dmg" 2>/dev/null | head -1)}
failed=0
ok() { echo "ok: $*"; }
note() { echo "note: $*"; }
fail() { echo "FAILED: $*"; failed=1; }
# check <what> <command…>: ok if the command succeeds, else its output.
check() {
  local what=$1 out
  shift
  if out=$("$@" 2>&1); then ok "$what"; else fail "$what"; echo "$out"; fi
}
if [[ ! -f "$dmg" ]]; then
  fail "no .dmg for $arch in dist/"
  exit 1
fi

work=$(mktemp -d)
volume="$work/volume"
app="$work/Applications/Veta.app"
macos="$app/Contents/MacOS"
export VETA_CONFIG_DIR="$work/config"
log="$VETA_CONFIG_DIR/logs/veta.log"
pid=""
cleanup() {
  [[ -n "$pid" ]] && kill "$pid" 2>/dev/null
  hdiutil detach -quiet "$volume" 2>/dev/null
  rm -rf "$work"
}
trap cleanup EXIT

# The package.
check "the .dmg is intact" hdiutil verify -quiet "$dmg"
mkdir -p "$volume" "$work/Applications"
if ! hdiutil attach -quiet -nobrowse -readonly -mountpoint "$volume" "$dmg"; then
  fail "the .dmg doesn't open"
  exit 1
fi
check "it has a link to Applications" test -d "$volume/Applications/Utilities"
check "Veta.app can be copied out" cp -R "$volume/Veta.app" "$app"
hdiutil detach -quiet "$volume"

# The bundle.
plist="$app/Contents/Info.plist"
value() { plutil -extract "$1" raw "$plist"; }
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
minimum=$(value LSMinimumSystemVersion)
check "its signature is whole" codesign --verify --deep --strict "$app"
check "its version is ${version%%-*}" test "$(value CFBundleShortVersionString)" = "${version%%-*}"
check "its icon is there" test -s "$app/Contents/Resources/$(value CFBundleIconFile).icns"
for name in veta veta-cli; do
  bin="$macos/$name"
  check "$name is for $arch" lipo "$bin" -verify_arch "$arch"
  built=$(vtool -show-build "$bin" | awk '$1 == "minos" || $1 == "version" {print $2; exit}')
  check "$name runs on macOS $minimum and later (built for $built)" test "$built" = "$minimum"
  # Nothing from Homebrew or the build machine.
  others=$(otool -L "$bin" | tail -n +2 | awk '{print $1}' | grep -vE '^(/usr/lib/|/System/)')
  check "$name needs only what macOS has $others" test -z "$others"
done
check "veta-cli runs from the app" "$macos/veta-cli" --version

# The app. `open` starts it as Finder does; --env gives it a config of its
# own, --args files without going through Finder.
running() { pid=$(pgrep -f "$macos/veta" | head -1); [[ -n "$pid" ]]; }
# within <seconds> <command…>: whether it succeeds in that time.
within() {
  local until=$((SECONDS + $1))
  shift
  until "$@"; do
    [[ $SECONDS -ge $until ]] && return 1
    sleep 1
  done
}
opened() { [[ $(grep -c 'opened a .parquet' "$log" 2>/dev/null) -ge $1 ]]; }
shot() {
  screencapture -x "$root/dist/qa-macos-$1.png" 2>/dev/null || note "no screenshot $1"
}
# How many windows of a size to work in it shows (asking needs no permission).
cat > "$work/windows.swift" <<'SWIFT'
import CoreGraphics
import Foundation
let pid = Int(CommandLine.arguments[1])!
let all = CGWindowListCopyWindowInfo(.optionOnScreenOnly, kCGNullWindowID) as! [[String: Any]]
let sizes = all.filter { ($0["kCGWindowOwnerPID"] as? Int) == pid }.compactMap { window -> String? in
    guard let bounds = window["kCGWindowBounds"] as? [String: Any],
        let width = bounds["Width"] as? Double, let height = bounds["Height"] as? Double,
        width > 300, height > 200
    else { return nil }
    return "\(Int(width))x\(Int(height))"
}
print(sizes.joined(separator: " "))
exit(sizes.isEmpty ? 1 : 0)
SWIFT
check "the window finder builds" swiftc -o "$work/windows" "$work/windows.swift"
window() { "$work/windows" "$pid" >/dev/null; }

files="$root/tests/scenarios/files"
open -n --env "VETA_CONFIG_DIR=$VETA_CONFIG_DIR" -a "$app" --args "$files/people.parquet"
if within 60 running; then ok "the app starts"; else fail "the app doesn't start"; fi
if [[ -n "$pid" ]]; then
  if within 60 window; then ok "it shows a window"; else fail "it shows no window"; fi
  if within 30 opened 1; then ok "it opens a file given when started"; else fail "it doesn't open a file given when started"; fi
  sleep 3
  shot 1-started
  # A second start hands its files to the first (single instance).
  VETA_CONFIG_DIR="$VETA_CONFIG_DIR" "$macos/veta" "$files/sales.parquet"
  if within 30 opened 2; then ok "a second start opens its file in the same window"; else fail "a second start doesn't open its file"; fi
  # As double-clicking does: an Apple Event, not an argument.
  open -a "$app" "$files/nested.parquet"
  if within 30 opened 3; then ok "it opens a file from Finder"; else fail "it doesn't open a file from Finder"; fi
  sleep 3
  shot 2-files
  if kill -0 "$pid" 2>/dev/null; then ok "it is still running"; else fail "it stopped"; fi
  # A double-click that also starts the app: the file comes while it starts.
  kill "$pid" 2>/dev/null
  within 20 eval '! kill -0 "$pid" 2>/dev/null'
  pid=""
  open -n --env "VETA_CONFIG_DIR=$VETA_CONFIG_DIR" -a "$app" "$files/types.parquet"
  if within 60 running && within 60 opened 4; then ok "a file from Finder starts it and opens"; else fail "a file from Finder doesn't open when it starts the app"; fi
  sleep 3
  shot 3-started-by-a-file
  # Quit must ask about unsaved changes (#372): here as from the Dock or on
  # logging out. Then, with nothing left to lose, ⌘Q must close it at once.
  osascript -e 'tell application "System Events"' -e "set frontmost of (first process whose unix id is $pid) to true" \
    -e 'delay 1' -e 'keystroke "1"' -e 'delay 1' -e 'key code 36' -e 'end tell' || note "no keys can be pressed"
  if within 10 grep -q 'cell edit entered' "$log"; then
    osascript -e "tell application \"$app\" to quit" >/dev/null 2>&1 &
    sleep 8
    shot 4-quit-with-changes
    if kill -0 "$pid" 2>/dev/null && grep -q 'quit with unsaved changes' "$log"; then ok "Quit asks about unsaved changes"; else fail "Quit doesn't ask about unsaved changes"; fi
    osascript -e 'tell application "System Events"' -e 'key code 53' -e 'delay 1' -e 'keystroke "z" using command down' \
      -e 'delay 2' -e 'keystroke "q" using command down' -e 'end tell' || note "no keys can be pressed"
    if within 15 eval '! kill -0 "$pid" 2>/dev/null'; then ok "Quit closes it when all is saved"; else shot 5-quit-undone; fail "Quit doesn't close it when all is saved"; fi
  else
    note "no cell could be changed, so Quit wasn't tried"
  fi
fi
if grep ' ERROR ' "$log"; then fail "errors in its log"; fi
echo "== its log"
cat "$log" 2>/dev/null || note "no log"
crashes=$(ls -t "$HOME/Library/Logs/DiagnosticReports"/veta-*.ips 2>/dev/null | head -1)
if [[ -n "$crashes" ]]; then
  fail "macOS kept a crash report"
  head -c 20000 "$crashes"
fi
# What macOS says of it when downloaded: it isn't notarized, so "rejected".
echo "== Gatekeeper"
spctl --assess --type execute --verbose=2 "$app" 2>&1 || true
exit "$failed"
