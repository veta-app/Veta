#!/usr/bin/env bash
# Runs one veta-cli command that writes a file (set-cell on a copy of
# people.parquet), from the debug build `cargo test` made, and shows how it
# ends. On macOS it runs again under lldb and on Windows under cdb (if
# installed) to print where it crashed (#352). Called by scripts/qa/test.sh.
set -uo pipefail
cd "$(dirname "$0")/../.."
root=$(pwd)
exe=""
[[ "$(uname -s)" == MINGW* || "$(uname -s)" == MSYS* ]] && exe=".exe"
bin="$root/target/debug/veta-cli$exe"
work=$(mktemp -d)
cp tests/scenarios/files/people.parquet "$work/p.parquet"
args=(set-cell p.parquet --row 1 --column name --value x)
cd "$work"
# The log goes here, with every detail.
export VETA_CONFIG_DIR="$work" VETA_LOG=debug

echo "== veta-cli ${args[*]}"
RUST_BACKTRACE=full "$bin" "${args[@]}"
echo "exit status: $?"

for step in "info p.parquet" "convert p.parquet q.csv" "convert p.parquet q.parquet"; do
  echo "== veta-cli $step"
  # shellcheck disable=SC2086
  "$bin" $step >/dev/null
  echo "exit status: $?"
done

case "$(uname -s)" in
  Darwin)
    echo "== under lldb"
    lldb --batch -o run -k "thread backtrace all" -k "register read" -k quit -- "$bin" "${args[@]}"
    ;;
  MINGW*|MSYS*)
    cdb=""
    for d in "/c/Program Files (x86)/Windows Kits/10/Debuggers/x64" "/c/Program Files/Windows Kits/10/Debuggers/x64"; do
      [[ -x "$d/cdb.exe" ]] && cdb="$d/cdb.exe"
    done
    if [[ -n "$cdb" ]]; then
      echo "== under cdb"
      # Go until the crash, then the exception, the stack with source lines
      # and the loaded modules.
      "$cdb" -lines -c "g; .ecxr; kpn 60; lm; q" "$(cygpath -w "$bin")" "${args[@]}"
    else
      echo "cdb not found: no stack trace"
    fi
    ;;
esac
echo "== veta.log"
cat "$work/logs/veta.log" 2>/dev/null || echo "(no log)"
rm -rf "$work"
