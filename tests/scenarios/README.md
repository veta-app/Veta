# Scenarios

Tests written as what a user does and what Veta must show (#291). Three
kinds, from simple to complex:

| Folder | What | Run by |
|---|---|---|
| `cli/` | `veta-cli` commands and their output (#292) | `cargo test` (every OS) |
| `gui/` | what a user does in the app and what the table shows (#293) | `cargo test` (every OS) |
| `ux/` | the real window under Xvfb, screenshots looked at by hand (#294) | `scripts/qa/ux.sh` (Linux) |

`files/` holds the fixed test files every scenario starts from (see
`files/README.md`). Each scenario gets a fresh copy, so it may change them.

## Writing a `cli` or `gui` scenario

A text file: `#` lines are comments, `$ ` a command that must succeed and
`$! ` one that must fail, followed by the output it must give.

```
# Sort people by age.
$ head people.parquet -n 2
   id │ name   │ …
```

- Numbers match to 12 significant digits (maths libraries differ in the
  last digits between systems).
- `[…]` in an expected line matches any text: use it for what changes with
  library versions (`Created by: parquet-rs version […]`, the encoded
  `ARROW:schema`), never for data.
- `# known: #123` marks a scenario that fails because of issue #123: it is
  reported, not failed, until the issue is fixed. Its outputs are the
  expected ones, written by hand, so blessing leaves it alone; when the
  issue is fixed the run says so: drop the line.
- To fill in outputs, write the commands and run
  `VETA_BLESS=1 cargo test -p veta-cli --test scenarios` (or
  `-p veta-gui gui_scenarios`); then check every output by eye. Only one
  scenario: `VETA_SCENARIO=001`. Blessing keeps outputs that still match
  and fails where a `$` command failed or a `$!` one succeeded.

GUI commands are listed in `crates/veta-gui/src/app/tests/scenarios.rs`.

## UX scenarios

Bash scripts with `start FILE…`, `shot NAME`, `click X Y`, `key KEYS`,
`type TEXT`, `stop`; coordinates are for a 1280×800 screen. Each run's
findings go in `ux/REVIEW.md` and, when something is wrong, in an issue.
