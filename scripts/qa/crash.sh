#!/usr/bin/env bash
# Looks into veta-cli crashes (#352). Called by scripts/qa/test.sh when a
# test saw veta-cli crash. Uses the debug build `cargo test` made.
#   1. Runs one write (set-cell on the test file the crashing tests use) 10
#      times with the log off and 10 times with it on, and counts crashes.
#   2. Builds veta-cli with the system allocator instead of mimalloc and
#      counts again: if those don't crash, mimalloc is the cause.
#   3. Runs the mimalloc build under lldb (macOS) or cdb (Windows) until it
#      crashes, up to 10 tries, and prints every thread's stack.
#   4. Prints the log.
set -uo pipefail
cd "$(dirname "$0")/../.."
root=$(pwd)
exe=""
[[ "$(uname -s)" == MINGW* || "$(uname -s)" == MSYS* ]] && exe=".exe"
work=$(mktemp -d)
export VETA_CONFIG_DIR="$work/config"
# mimalloc prints its own errors and warnings with this.
export MIMALLOC_SHOW_ERRORS=1
cargo run -q --locked -p veta-testkit --example fixtures -- "$work/fx" >/dev/null
cp "$root/target/debug/veta-cli$exe" "$work/veta-cli-mimalloc$exe"
args=(set-cell m.parquet --row 2 --column name --value zed)
cd "$work"

# Runs veta-cli ($1) 10 times with VETA_LOG=$2; prints how each ended.
tries() {
  local bin=$1 crashes=0 statuses=""
  for _ in $(seq 10); do
    cp fx/mixed_settings.parquet m.parquet
    VETA_LOG=$2 "$bin" "${args[@]}" >out.txt 2>err.txt
    local s=$?
    statuses+="$s "
    if [[ $s -ne 0 ]]; then
      crashes=$((crashes + 1))
      [[ -s err.txt ]] && { echo "stderr:"; head -20 err.txt; }
    fi
  done
  echo "$crashes of 10 failed; exit statuses: $statuses"
}

echo "== veta-cli ${args[*]} (mimalloc, log off)"
tries "./veta-cli-mimalloc$exe" off
echo "== veta-cli ${args[*]} (mimalloc, log on)"
tries "./veta-cli-mimalloc$exe" debug

echo "== building veta-cli with the system allocator"
(cd "$root" && cargo build -q --locked -p veta-cli --features system-alloc) || echo "build failed"
cp "$root/target/debug/veta-cli$exe" "$work/veta-cli-system$exe"
echo "== veta-cli ${args[*]} (system allocator, log off)"
tries "./veta-cli-system$exe" off

bin="$work/veta-cli-mimalloc$exe"
export VETA_LOG=off
case "$(uname -s)" in
  Darwin)
    for i in $(seq 10); do
      cp fx/mixed_settings.parquet m.parquet
      lldb --batch -o run -k "thread backtrace all" -k "register read" -k quit \
        -- "$bin" "${args[@]}" >lldb.txt 2>&1
      if grep -q "stop reason" lldb.txt; then
        echo "== under lldb (crashed on try $i)"
        cat lldb.txt
        break
      fi
      [[ $i -eq 10 ]] && { echo "== under lldb: no crash in 10 tries"; cat lldb.txt; }
    done
    ;;
  MINGW*|MSYS*)
    cdb=""
    for d in "/c/Program Files (x86)/Windows Kits/10/Debuggers/x64" "/c/Program Files/Windows Kits/10/Debuggers/x64"; do
      [[ -x "$d/cdb.exe" ]] && cdb="$d/cdb.exe"
    done
    if [[ -z "$cdb" ]]; then
      echo "cdb not found: no stack trace"
    else
      for i in $(seq 10); do
        cp fx/mixed_settings.parquet m.parquet
        # Go until the crash, then the exception, every thread's stack with
        # source lines, and the loaded modules.
        "$cdb" -lines -c "g; .ecxr; kpn 60; ~* kpn 30; lm; q" "$(cygpath -w "$bin")" "${args[@]}" >cdb.txt 2>&1
        if grep -qi "access violation" cdb.txt; then
          echo "== under cdb (crashed on try $i)"
          sed -n '/Access violation/I,$p' cdb.txt
          break
        fi
        [[ $i -eq 10 ]] && { echo "== under cdb: no crash in 10 tries"; tail -40 cdb.txt; }
      done
    fi
    ;;
esac
echo "== veta.log"
tail -60 "$VETA_CONFIG_DIR/logs/veta.log" 2>/dev/null || echo "(no log)"
cd "$root"
rm -rf "$work"
