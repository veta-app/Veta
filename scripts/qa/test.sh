#!/usr/bin/env bash
# Runs every test for the QA workflow (.github/workflows/qa.yml), on any OS:
#   - qa-report.txt: the full output of `cargo test`;
#   - a summary for the run's page ($GITHUB_STEP_SUMMARY, or the screen):
#     results per test program and, for each failing test, what it printed;
#   - if veta-cli crashed, scripts/qa/crash.sh's findings in both (#352);
#   - on macOS, scripts/qa/macos.sh checks the .dmg and runs its app; on
#     Windows, scripts/qa/windows.ps1 runs the unpacked one (pkg/);
#   - then the large-file scenarios (tests/scenarios/*-large: a 2 GB file),
#     in a release build without LTO, which builds faster. On CI the debug
#     build is deleted first to free its ~5 GB of disk. VETA_QA_LARGE=0
#     skips them.
# Exits with a failure if any test failed, so the step fails.
set -uo pipefail
cd "$(dirname "$0")/../.."
export RUST_BACKTRACE=1
# Plain text: colour codes would break the lines the summary reads.
export CARGO_TERM_COLOR=never
# The scenario runners add a line per scenario here.
scenarios="$(pwd)/qa-scenarios.txt"
rm -f "$scenarios"
export VETA_SCENARIO_REPORT="$scenarios"
cargo test --workspace --locked --no-fail-fast 2>&1 | tee qa-report.txt
status=${PIPESTATUS[0]}
crashed=false
if [[ $status -ne 0 ]] && grep -qE 'crashed with|killed by signal' qa-report.txt; then
  crashed=true
  scripts/qa/crash.sh 2>&1 | tee crash.txt
fi

# The packaged app, where a script runs it: its name for the report.
app=""
run_app() {
  app=$1
  shift
  echo "== $app" | tee -a qa-report.txt
  "$@" 2>&1 | tee qa-app.txt | tee -a qa-report.txt
  [[ ${PIPESTATUS[0]} -ne 0 ]] && status=1
}
case "$(uname -s)" in
  Darwin)
    ls dist/Veta-*.dmg >/dev/null 2>&1 && run_app "macOS app" scripts/qa/macos.sh
    ;;
  MINGW* | MSYS*)
    exe=$(ls pkg/*/veta.exe 2>/dev/null | head -1)
    shell=$(command -v pwsh || command -v powershell)
    [[ -n "$exe" ]] && run_app "Windows app" "$shell" -NoProfile -ExecutionPolicy Bypass \
      -File scripts/qa/windows.ps1 "$exe"
    ;;
esac

if [[ "${VETA_QA_LARGE:-1}" != 0 ]]; then
  [[ -n "${CI:-}" ]] && rm -rf target/debug
  echo "== large-file scenarios" | tee -a qa-report.txt
  df -h . | tee -a qa-report.txt
  export CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16
  # Each command printed as it starts, and a veta-cli command stopped after
  # 30 minutes: a hang then shows where, and fails without using up the job.
  export VETA_SCENARIO_PROGRESS=1 VETA_SCENARIO_TIMEOUT=1800
  cargo test --release --locked -p veta-cli --test scenarios -- --ignored --nocapture 2>&1 | tee -a qa-report.txt
  [[ ${PIPESTATUS[0]} -ne 0 ]] && status=1
  cargo test --release --locked -p veta-gui --lib gui_large_scenarios -- --ignored --nocapture 2>&1 | tee -a qa-report.txt
  [[ ${PIPESTATUS[0]} -ne 0 ]] && status=1
fi

summary=${GITHUB_STEP_SUMMARY:-/dev/stdout}
{
  echo "## Tests on $(uname -s) ($(uname -m))"
  echo
  # One line per test program: "Running unittests src/lib.rs (…/veta_cli-…)"
  # (cargo runs a package's unit tests before its tests/ files, so those
  # belong to the last package seen) or "Doc-tests veta_core", then its
  # "test result:" line. Those after "== large-file scenarios" are marked.
  echo '| Package | Tests | Result | Passed | Failed |'
  echo '|---|---|---|---|---|'
  awk '/^== large-file scenarios/{large=" (large files, release build)"}
       /^ *Running /{
         line=$0; sub(/^ *Running /, "", line)
         what=line; sub(/ \(.*/, "", what)
         if (sub(/^unittests /, "unit tests in ", what)) {
           crate=line; sub(/\)$/, "", crate); gsub(/\\/, "/", crate)
           sub(/.*\//, "", crate); sub(/-[0-9a-f]+(\.exe)?$/, "", crate); gsub(/_/, "-", crate)
         }
       }
       /^ *Doc-tests /{crate=$2; gsub(/_/, "-", crate); what="examples in doc comments"}
       /^test result:/{
         ok=($3 == "ok.") ? "ok" : "**FAILED**"
         print "| " crate " | " what large " | " ok " | " $4 " | " $6 " |"
       }' qa-report.txt
  if [[ -s "$scenarios" ]]; then
    echo
    echo "### Scenarios"
    echo
    echo "From tests/scenarios/ (cli: run with the packaged veta-cli; *-large: a 2 GB file, 256 MB of memory)."
    echo
    echo '| Kind | Scenario | Result | Time |'
    echo '|---|---|---|---|'
    sort "$scenarios"
  fi
  if [[ -n "$app" ]]; then
    echo
    echo "### $app"
    echo
    echo "The packaged app, run on this machine; its screenshots are in the artifact, in dist/."
    echo
    tr -d '\r' < qa-app.txt | grep -E '^(ok|FAILED|note): ' | sed 's/^/- /'
  fi
  echo
  if [[ $status -eq 0 ]]; then
    echo "All tests passed."
  else
    echo "### Failures"
    echo
    # Each "---- name stdout ----" block, at most 40 lines.
    awk '/^---- .* ----$/{if (n) print "```"; n=1; lines=0; print ""; print "**" $2 "**"; print "```"; next}
         n && /^(failures:|test result:)/{print "```"; n=0; next}
         n && lines++ < 40 {print}
         END{if (n) print "```"}' qa-report.txt
  fi
  if $crashed; then
    echo; echo "### veta-cli crash"; echo; echo '```'; head -c 60000 crash.txt; echo '```'
  fi
} >> "$summary"
$crashed && cat crash.txt >> qa-report.txt
exit "$status"
