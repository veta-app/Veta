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
cargo test --workspace --locked --no-fail-fast 2>&1 | tee qa-report.txt
status=${PIPESTATUS[0]}
summary=${GITHUB_STEP_SUMMARY:-/dev/stdout}
{
  echo "## Tests on $(uname -s) ($(uname -m))"
  echo
  # One line per test program: "Running unittests src/lib.rs (…)" then
  # its "test result:" line.
  echo '| Program | Tests | Result | Passed | Failed |'
  echo '|---|---|---|---|---|'
  awk '/^ *Running /{
         line=$0; sub(/^ *Running /, "", line)
         what=line; sub(/ \(.*/, "", what)
         crate=line; sub(/.*[\/\\]/, "", crate); sub(/-[0-9a-f]+(\.exe)?\)$/, "", crate)
       }
       /^ *Doc-tests /{crate=$2; what="doc tests"}
       /^test result:/{
         ok=($3 == "ok.") ? "ok" : "**FAILED**"
         print "| " crate " | " what " | " ok " | " $4 " | " $6 " |"
       }' qa-report.txt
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
