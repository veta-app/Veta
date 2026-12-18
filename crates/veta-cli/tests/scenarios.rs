//! Runs the CLI scenarios in `tests/scenarios/cli` (#292): each line
//! `$ <args>` runs the real `veta-cli` with those arguments, in a folder
//! holding a fresh copy of the fixed test files, and compares its output
//! (stdout, or stderr when it fails) with the lines after it. `$ cat FILE`
//! prints a file. See `veta_testkit::scenario` for the format.
//!
//! `VETA_CLI_BIN` runs another `veta-cli` instead of the one just built: the
//! QA workflow points it at the packaged one (`.github/workflows/qa.yml`).

#![allow(clippy::unwrap_used)] // Tests.

use std::process::Command;

use veta_testkit::scenario::{self, Outcome, Step, split_words};

#[test]
fn cli_scenarios() {
    scenario::run_all(&scenario::root().join("cli"), |_| (), run);
}

fn run(_: &mut (), dir: &std::path::Path, step: &Step) -> Outcome {
    let words = split_words(&step.command);
    if words.first().map(String::as_str) == Some("cat") {
        let text = words[1..]
            .iter()
            .map(|f| std::fs::read_to_string(dir.join(f)).unwrap_or_else(|e| format!("{f}: {e}")))
            .collect::<String>();
        return Outcome {
            failed: false,
            output: text,
        };
    }
    let bin =
        std::env::var_os("VETA_CLI_BIN").unwrap_or_else(|| env!("CARGO_BIN_EXE_veta-cli").into());
    let output = Command::new(bin)
        .args(&words)
        .current_dir(dir)
        .env("VETA_CONFIG_DIR", dir)
        .env("VETA_LOG", "off")
        .output()
        .unwrap();
    let failed = !output.status.success();
    let stream = if failed {
        &output.stderr
    } else {
        &output.stdout
    };
    // On Windows usage lines name the program as started: `veta-cli.exe`.
    let mut text = String::from_utf8_lossy(stream).replace("veta-cli.exe", "veta-cli");
    if let Some(crash) = veta_testkit::crash(&output.status) {
        text.push_str(&format!("\n(veta-cli {crash})\n"));
    }
    Outcome {
        failed,
        output: text,
    }
}
