#!/usr/bin/env bash
# Runs every test for the QA workflow (.github/workflows/qa.yml), on any OS:
#   - qa-report.txt: the full output of `cargo test`;
#   - a summary for the run's page ($GITHUB_STEP_SUMMARY, or the screen):
#     results per test program and, for each failing test, what it printed;
#   - if veta-cli crashed, scripts/qa/crash.sh's findings in both (#352).
# Exits with cargo's status, so the step fails when a test does.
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
summary=${GITHUB_STEP_SUMMARY:-/dev/stdout}
{
  echo "## Tests on $(uname -s) ($(uname -m))"
  echo
  # One line per test program: "Running unittests src/lib.rs (…/veta_cli-…)"
  # (cargo runs a package's unit tests before its tests/ files, so those
  # belong to the last package seen) or "Doc-tests veta_core", then its
  # "test result:" line.
  echo '| Package | Tests | Result | Passed | Failed |'
  echo '|---|---|---|---|---|'
  awk '/^ *Running /{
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
         print "| " crate " | " what " | " ok " | " $4 " | " $6 " |"
       }' qa-report.txt
  if [[ -s "$scenarios" ]]; then
    echo
    echo "### Scenarios"
    echo
    echo "From tests/scenarios/ (cli: run with the packaged veta-cli)."
    echo
    echo '| Kind | Scenario | Result |'
    echo '|---|---|---|'
    sort "$scenarios"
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
} >> "$summary"
if [[ $status -ne 0 ]] && grep -qE 'crashed with|killed by signal' qa-report.txt; then
  scripts/qa/crash.sh 2>&1 | tee -a qa-report.txt crash.txt
  { echo; echo "### veta-cli crash"; echo; echo '```'; head -c 60000 crash.txt; echo '```'; } >> "$summary"
fi
exit "$status"
