//! Runs the CLI scenarios in `tests/scenarios/cli` (#292): each line
//! `$ <args>` runs the real `veta-cli` with those arguments, in a folder
//! holding a fresh copy of the fixed test files, and compares its output
//! (stdout, or stderr when it fails) with the lines after it. `$ cat FILE`
//! prints a file, `$ ls` lists the files the scenario wrote (those not
//! among the test files), `$ rm FILE…` deletes
//! files, `$ log ARGS…` runs veta-cli with its log on and prints what it
//! logged (times and process numbers left out, seconds as `N`), and
//! `$ make-big FILE ROWS`
//! writes the big sales table (`veta_testkit::fixtures::big_sales`). See
//! `veta_testkit::scenario` for the format.
//!
//! The scenarios in `tests/scenarios/cli-large` work on a 2 GB file: they
//! only run when asked (`cargo test --release -p veta-cli --test scenarios
//! -- --ignored`), as the QA workflow does (scripts/qa/test.sh).
//!
//! `VETA_CLI_BIN` runs another `veta-cli` instead of the one just built: the
//! QA workflow points it at the packaged one (`.github/workflows/qa.yml`).

#![allow(clippy::unwrap_used)] // Tests.

use std::io::Read;
use std::process::{Command, Stdio};

use veta_testkit::scenario::{self, Outcome, Step, split_words};

#[test]
fn cli_scenarios() {
    scenario::run_all(&scenario::root().join("cli"), |_| (), run);
}

#[test]
#[ignore = "writes a 2 GB file; the QA workflow runs it"]
fn cli_large_scenarios() {
    scenario::run_all(&scenario::root().join("cli-large"), |_| (), run);
}

fn run(_: &mut (), dir: &std::path::Path, step: &Step) -> Outcome {
    let words = split_words(&step.command);
    match words.first().map(String::as_str) {
        Some("rm") => {
            let output = words[1..]
                .iter()
                .filter_map(|f| std::fs::remove_file(dir.join(f)).err())
                .map(|e| format!("{e}\n"))
                .collect::<String>();
            return Outcome {
                failed: !output.is_empty(),
                output,
            };
        }
        Some("log") => {
            let log = dir.join("logs").join("veta.log");
            let _ = std::fs::remove_file(&log);
            let mut outcome = veta(dir, &words[1..], "info");
            let text = std::fs::read_to_string(&log).unwrap_or_default();
            outcome.output = text.lines().map(log_line).collect();
            return outcome;
        }
        Some("ls") => {
            let fixed = scenario::root().join("files");
            let mut names: Vec<String> = std::fs::read_dir(dir)
                .unwrap()
                .flatten()
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .filter(|name| !fixed.join(name).exists())
                .collect();
            names.sort();
            return Outcome {
                failed: false,
                output: names.iter().map(|n| format!("{n}\n")).collect(),
            };
        }
        Some("make-big") => {
            let rows = words[2].parse().unwrap();
            veta_testkit::fixtures::big_sales(&dir.join(&words[1]), rows);
            return Outcome {
                failed: false,
                output: String::new(),
            };
        }
        _ => {}
    }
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
    veta(dir, &words, "off")
}

/// Runs veta-cli with `args` in `dir`, logging at `log` (`off`: no log).
fn veta(dir: &std::path::Path, args: &[String], log: &str) -> Outcome {
    let bin =
        std::env::var_os("VETA_CLI_BIN").unwrap_or_else(|| env!("CARGO_BIN_EXE_veta-cli").into());
    let mut child = Command::new(bin)
        .args(args)
        .current_dir(dir)
        .env("VETA_CONFIG_DIR", dir)
        .env("VETA_LOG", log)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // Read while it runs: a full pipe would stop it.
    let mut stdout = child.stdout.take().unwrap();
    let mut stderr = child.stderr.take().unwrap();
    let out = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = stdout.read_to_end(&mut bytes);
        bytes
    });
    let err = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = stderr.read_to_end(&mut bytes);
        bytes
    });
    let (status, timed_out) = wait(&mut child);
    let (out, err) = (out.join().unwrap(), err.join().unwrap());
    let failed = timed_out || !status.success();
    let stream = if failed { &err } else { &out };
    // On Windows usage lines name the program as started: `veta-cli.exe`.
    let mut text = String::from_utf8_lossy(stream).replace("veta-cli.exe", "veta-cli");
    if timed_out {
        text.push_str("\n(veta-cli stopped: took longer than VETA_SCENARIO_TIMEOUT)\n");
    } else if let Some(crash) = veta_testkit::crash(&status) {
        text.push_str(&format!("\n(veta-cli {crash})\n"));
    }
    Outcome {
        failed,
        output: text,
    }
}

/// Waits for `child`, killing it after `VETA_SCENARIO_TIMEOUT` seconds if
/// set (the QA workflow sets it for the large-file scenarios, so a hang
/// fails one command instead of the whole job); `true` if it was killed.
fn wait(child: &mut std::process::Child) -> (std::process::ExitStatus, bool) {
    let limit = std::env::var("VETA_SCENARIO_TIMEOUT")
        .ok()
        .and_then(|s| s.parse::<u64>().ok())
        .map(std::time::Duration::from_secs);
    let Some(limit) = limit else {
        return (child.wait().unwrap(), false);
    };
    let started = std::time::Instant::now();
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            return (status, false);
        }
        if started.elapsed() > limit {
            let _ = child.kill();
            return (child.wait().unwrap(), true);
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}

/// A log line without its time and process number
/// (`2026-12-18 17:15:00.052Z INFO  veta-cli 19098 veta_cli: SetCell started`
/// becomes `INFO  veta_cli: SetCell started`), seconds as `N` and the start
/// line's version and machine left out.
fn log_line(line: &str) -> String {
    let words: Vec<&str> = line.split(' ').filter(|w| !w.is_empty()).collect();
    let (level, rest) = match words.as_slice() {
        [_, _, level, _, _, rest @ ..] => (*level, rest),
        _ => return format!("{line}\n"),
    };
    let mut out: Vec<String> = Vec::new();
    for (i, word) in rest.iter().enumerate() {
        if *word == "started" && rest.get(i + 1) == Some(&"on") {
            out.truncate(2);
            out.push("started on […]".into());
            break;
        }
        let seconds = matches!(rest.get(i + 1), Some(&"s" | &"s:")) && word.parse::<f64>().is_ok();
        out.push(if seconds { "N".into() } else { (*word).into() });
    }
    format!("{level:<5} {}\n", out.join(" "))
}
