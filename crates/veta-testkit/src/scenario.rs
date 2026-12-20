//! Scenario files (#291): plain-text transcripts of commands and the output
//! each must give, shared by the CLI and GUI scenario runners.
//!
//! ```text
//! # What the scenario checks (comment lines start with #).
//! # known: #301          a known failure: reported, not failed
//! $ head people.parquet -n 2
//! <the output it must print>
//! $! set-cell people.parquet --row 99 --column name --value x
//! <the error it must print>
//! ```
//!
//! `$ ` runs a command that must succeed; `$! ` one that must fail. The
//! lines after a command, up to the next `$` or `#` line, are its expected
//! output (trailing blank lines ignored). Numbers are compared to 12
//! significant digits, as maths libraries differ in the last digits from one
//! OS to another; `[…]` in an expected line matches any text (a library
//! version). `VETA_BLESS=1` writes the actual outputs into the files instead
//! of comparing, keeping the steps whose old output still matches, and
//! leaving `# known` scenarios alone (check them by eye before committing).

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

/// One command of a scenario and the output it must give.
#[derive(Debug, Clone)]
pub struct Step {
    /// 1-based line of the command in the file.
    pub line: usize,
    /// The command line after `$ ` or `$! `.
    pub command: String,
    /// The command must fail (`$! `).
    pub fails: bool,
    /// The expected output lines.
    pub expected: Vec<String>,
}

/// A scenario file.
#[derive(Debug, Clone)]
pub struct Scenario {
    pub path: PathBuf,
    pub name: String,
    /// Issues named on `# known: #N` lines: failures there are expected.
    pub known: Vec<String>,
    pub steps: Vec<Step>,
}

/// What a step gave when run.
#[derive(Debug, Clone)]
pub struct Outcome {
    pub failed: bool,
    pub output: String,
}

impl Scenario {
    /// Reads and parses a scenario file.
    pub fn load(path: &Path) -> Self {
        let text = std::fs::read_to_string(path)
            .unwrap_or_else(|e| panic!("{}: {e}", path.display()))
            .replace("\r\n", "\n");
        let name = path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let mut known = Vec::new();
        let mut steps: Vec<Step> = Vec::new();
        let mut in_output = false;
        for (i, line) in text.lines().enumerate() {
            if let Some(rest) = line.strip_prefix('#') {
                in_output = false;
                if let Some(issue) = rest.trim().strip_prefix("known:") {
                    known.push(issue.trim().to_string());
                }
            } else if let Some(command) = line.strip_prefix("$! ") {
                steps.push(Step::new(i + 1, command, true));
                in_output = true;
            } else if let Some(command) = line.strip_prefix("$ ") {
                steps.push(Step::new(i + 1, command, false));
                in_output = true;
            } else if in_output {
                if let Some(step) = steps.last_mut() {
                    step.expected.push(line.to_string());
                }
            } else if !line.trim().is_empty() {
                panic!(
                    "{}:{}: expected a command ($ or $!) or a comment (#)",
                    path.display(),
                    i + 1
                );
            }
        }
        for step in &mut steps {
            while step.expected.last().is_some_and(|l| l.trim().is_empty()) {
                step.expected.pop();
            }
        }
        Self {
            path: path.to_path_buf(),
            name,
            known,
            steps,
        }
    }
}

impl Step {
    fn new(line: usize, command: &str, fails: bool) -> Self {
        Self {
            line,
            command: command.trim().to_string(),
            fails,
            expected: Vec::new(),
        }
    }

    /// Compares what the step gave with what it must give; `None` when they
    /// match, else a description of the difference.
    pub fn check(&self, outcome: &Outcome) -> Option<String> {
        let mut report = String::new();
        if outcome.failed != self.fails {
            let _ = writeln!(
                report,
                "  should {}, but {}",
                if self.fails { "fail" } else { "succeed" },
                if outcome.failed {
                    "failed"
                } else {
                    "succeeded"
                }
            );
        }
        let actual = output_lines(&outcome.output);
        let lines = actual.len().max(self.expected.len());
        for i in 0..lines {
            let (want, got) = (self.expected.get(i), actual.get(i));
            let same = match (want, got) {
                (Some(w), Some(g)) => same_line(w, g),
                _ => false,
            };
            if !same {
                let _ = writeln!(
                    report,
                    "  first difference at output line {}:\n    expected: {}\n    actual:   {}",
                    i + 1,
                    want.map_or("(nothing)", String::as_str),
                    got.map_or("(nothing)", String::as_str)
                );
                break;
            }
        }
        if report.is_empty() {
            None
        } else {
            let _ = writeln!(report, "  actual output:");
            for line in &actual {
                let _ = writeln!(report, "    | {line}");
            }
            Some(report)
        }
    }
}

/// An output as lines, without trailing blank ones.
pub fn output_lines(output: &str) -> Vec<String> {
    let mut lines: Vec<String> = output
        .replace("\r\n", "\n")
        .lines()
        .map(|l| l.trim_end().to_string())
        .collect();
    while lines.last().is_some_and(|l| l.is_empty()) {
        lines.pop();
    }
    lines
}

/// Two lines are the same if their text matches, numbers to 12 significant
/// digits. `[…]` in the expected line matches any text (a library version,
/// an encoded schema).
fn same_line(want: &str, got: &str) -> bool {
    let (want, got) = (want.trim_end(), got.trim_end());
    if want == got {
        return true;
    }
    if want.contains(ANY) {
        return matches_any(want, got);
    }
    let (a, b) = (tokens(want), tokens(got));
    a.len() == b.len()
        && a.iter().zip(&b).all(|(x, y)| match (x, y) {
            (Token::Number(x), Token::Number(y)) => close(*x, *y),
            (Token::Text(x), Token::Text(y)) => x == y,
            _ => false,
        })
}

/// Matches any text in an expected line.
const ANY: &str = "[…]";

/// `got` is `want` with each `[…]` replaced by some text.
fn matches_any(want: &str, got: &str) -> bool {
    let parts: Vec<&str> = want.split(ANY).collect();
    let (first, last) = (parts[0], parts[parts.len() - 1]);
    if !got.starts_with(first) || got.len() < first.len() + last.len() || !got.ends_with(last) {
        return false;
    }
    let mut rest = &got[first.len()..got.len() - last.len()];
    for part in &parts[1..parts.len() - 1] {
        match rest.find(part) {
            Some(i) => rest = &rest[i + part.len()..],
            None => return false,
        }
    }
    true
}

fn close(a: f64, b: f64) -> bool {
    a == b || (a - b).abs() <= 1e-12 * a.abs().max(b.abs())
}

#[derive(Debug)]
enum Token<'a> {
    Number(f64),
    Text(&'a str),
}

/// Splits a line into numbers and the text between them.
fn tokens(line: &str) -> Vec<Token<'_>> {
    let mut out = Vec::new();
    let bytes = line.as_bytes();
    let (mut i, mut text_start) = (0, 0);
    while i < bytes.len() {
        let starts_number = bytes[i].is_ascii_digit()
            && (i == 0 || !(bytes[i - 1].is_ascii_alphanumeric() || bytes[i - 1] == b'_'));
        if starts_number {
            let mut j = i;
            while j < bytes.len() && (bytes[j].is_ascii_digit() || bytes[j] == b'.') {
                j += 1;
            }
            if j < bytes.len() && (bytes[j] == b'e' || bytes[j] == b'E') {
                let mut k = j + 1;
                if k < bytes.len() && (bytes[k] == b'-' || bytes[k] == b'+') {
                    k += 1;
                }
                if k < bytes.len() && bytes[k].is_ascii_digit() {
                    j = k;
                    while j < bytes.len() && bytes[j].is_ascii_digit() {
                        j += 1;
                    }
                }
            }
            if let Ok(n) = line[i..j].parse::<f64>() {
                if text_start < i {
                    out.push(Token::Text(&line[text_start..i]));
                }
                out.push(Token::Number(n));
                text_start = j;
            }
            i = j.max(i + 1);
        } else {
            i += 1;
        }
    }
    if text_start < line.len() {
        out.push(Token::Text(&line[text_start..]));
    }
    out
}

/// Splits a command line into words: spaces separate them, double quotes
/// keep spaces inside one (`""` inside quotes is a quote).
pub fn split_words(command: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word = String::new();
    let (mut quoted, mut any) = (false, false);
    let mut chars = command.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                chars.next();
                word.push('"');
            }
            '"' => {
                quoted = !quoted;
                any = true;
            }
            c if c.is_whitespace() && !quoted => {
                if any || !word.is_empty() {
                    words.push(std::mem::take(&mut word));
                }
                any = false;
            }
            c => word.push(c),
        }
    }
    if any || !word.is_empty() {
        words.push(word);
    }
    words
}

/// The scenario files (`*.txt`) in a folder, by name.
pub fn files_in(dir: &Path) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|e| e == "txt"))
        .collect();
    files.sort();
    files
}

/// The repository's `tests/scenarios` folder.
pub fn root() -> PathBuf {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/scenarios");
    dir.canonicalize().unwrap_or(dir)
}

/// Copies the fixed test files (`tests/scenarios/files`) into `dir`.
pub fn copy_files(dir: &Path) {
    let files = root().join("files");
    for entry in std::fs::read_dir(&files).unwrap() {
        let path = entry.unwrap().path();
        if path.is_file() {
            std::fs::copy(&path, dir.join(path.file_name().unwrap())).unwrap();
        }
    }
}

/// Runs every scenario in `dir` with `run` (given a fresh copy of the fixed
/// files for each scenario, and each step in turn) and panics with a report
/// if any fails, unless the failure is marked known. With `VETA_BLESS=1`,
/// writes the actual outputs into the files instead. `VETA_SCENARIO=text`
/// runs only scenarios whose name contains `text`. `VETA_SCENARIO_REPORT=file`
/// adds a line per scenario to `file` (scripts/qa/test.sh makes a table).
pub fn run_all<S>(
    dir: &Path,
    mut start: impl FnMut(&Path) -> S,
    mut run: impl FnMut(&mut S, &Path, &Step) -> Outcome,
) {
    let bless = std::env::var_os("VETA_BLESS").is_some();
    let only = std::env::var("VETA_SCENARIO").ok();
    let progress = std::env::var_os("VETA_SCENARIO_PROGRESS").is_some();
    let (mut failures, mut known, mut passed) = (String::new(), String::new(), 0);
    for path in files_in(dir) {
        let scenario = Scenario::load(&path);
        if only.as_ref().is_some_and(|o| !scenario.name.contains(o)) {
            continue;
        }
        let started = std::time::Instant::now();
        let work = crate::TempDir::new();
        copy_files(work.path());
        let mut state = start(work.path());
        let mut report = String::new();
        let mut outcomes = Vec::new();
        for step in &scenario.steps {
            if progress {
                // Shows where a long scenario is, or stopped (run with
                // --nocapture).
                eprintln!(
                    "[{:>5.0} s] {}:{} {} {}",
                    started.elapsed().as_secs_f64(),
                    scenario.name,
                    step.line,
                    if step.fails { "$!" } else { "$" },
                    step.command
                );
            }
            let outcome = run(&mut state, work.path(), step);
            if let Some(diff) = step.check(&outcome) {
                let _ = write!(
                    report,
                    "{}:{}: {} {}\n{diff}",
                    path.display(),
                    step.line,
                    if step.fails { "$!" } else { "$" },
                    step.command
                );
            }
            outcomes.push(outcome);
        }
        if bless && !scenario.known.is_empty() {
            // Their outputs are the expected ones, written by hand: drop the
            // `# known` line first once the issue is fixed.
            eprintln!("not blessed (known): {}", scenario.name);
        } else if bless {
            bless_file(&scenario, &outcomes);
            // Blessing writes outputs, not `$` / `$!`: say where they're
            // wrong.
            for (step, outcome) in scenario.steps.iter().zip(&outcomes) {
                if step.fails != outcome.failed && scenario.known.is_empty() {
                    let _ = writeln!(
                        failures,
                        "{}:{}: {} {}
  {}
",
                        path.display(),
                        step.line,
                        if step.fails { "$!" } else { "$" },
                        step.command,
                        if outcome.failed {
                            "failed: write `$!` if it should"
                        } else {
                            "succeeded: write `$` if it should"
                        }
                    );
                }
            }
        } else {
            let issues = scenario.known.join(", ");
            let result = match (report.is_empty(), scenario.known.is_empty()) {
                (true, true) => "passed".to_string(),
                (true, false) => format!("passes now, but marked known ({issues})"),
                (false, true) => "**FAILED**".to_string(),
                (false, false) => format!("known failure ({issues})"),
            };
            report_line(dir, &scenario.name, &result, started.elapsed());
        }
        if bless {
            continue;
        }
        if report.is_empty() {
            passed += 1;
            if !scenario.known.is_empty() {
                let _ = writeln!(
                    failures,
                    "{}: passes now; remove its `# known: {}` line\n",
                    path.display(),
                    scenario.known.join(", ")
                );
            }
        } else if scenario.known.is_empty() {
            let _ = writeln!(failures, "{report}");
        } else {
            let _ = writeln!(known, "  {} ({})", scenario.name, scenario.known.join(", "));
        }
    }
    eprintln!("scenarios in {}: {passed} passed", dir.display());
    if !known.is_empty() {
        eprintln!("known failures:\n{known}");
    }
    assert!(failures.is_empty(), "scenarios failed:\n\n{failures}");
}

/// Adds `| kind | name | result | time |` to `$VETA_SCENARIO_REPORT`, if set.
fn report_line(dir: &Path, name: &str, result: &str, time: std::time::Duration) {
    let Some(file) = std::env::var_os("VETA_SCENARIO_REPORT") else {
        return;
    };
    let kind = dir.file_name().unwrap_or_default().to_string_lossy();
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(file)
    {
        use std::io::Write as _;
        let _ = writeln!(
            f,
            "| {kind} | {name} | {result} | {:.1} s |",
            time.as_secs_f64()
        );
    }
}

/// Rewrites a scenario file with the outputs its steps gave.
fn bless_file(scenario: &Scenario, outcomes: &[Outcome]) {
    let text = std::fs::read_to_string(&scenario.path).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    let mut out = String::new();
    let mut step = 0;
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        out.push_str(line);
        out.push('\n');
        i += 1;
        if line.starts_with("$ ") || line.starts_with("$! ") {
            // Old lines that still match are kept, with their `[…]`.
            let old = &scenario.steps[step].expected;
            let new = output_lines(&outcomes[step].output);
            let keep = old.len() == new.len() && old.iter().zip(&new).all(|(a, b)| same_line(a, b));
            for l in if keep { old } else { &new } {
                out.push_str(l);
                out.push('\n');
            }
            step += 1;
            // Skip the old output, keeping the blank lines before the next
            // command or comment.
            let mut blanks = 0;
            while i < lines.len() && !lines[i].starts_with('$') && !lines[i].starts_with('#') {
                blanks = if lines[i].trim().is_empty() {
                    blanks + 1
                } else {
                    0
                };
                i += 1;
            }
            for _ in 0..blanks.min(1) {
                out.push('\n');
            }
        }
    }
    std::fs::write(&scenario.path, out).unwrap();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_numbers_and_parsing() {
        assert_eq!(
            split_words(r#"set-cell a.parquet --value "Ana María" "" x"#),
            ["set-cell", "a.parquet", "--value", "Ana María", "", "x"]
        );
        assert_eq!(split_words(r#""say ""hi""""#), [r#"say "hi""#]);
        assert!(same_line("mean │ 0.30000000000000004", "mean │ 0.3"));
        assert!(!same_line("mean │ 0.31", "mean │ 0.3"));
        assert!(!same_line("col1 2", "col1 3"));
        assert!(same_line("x1 │ 2", "x1 │ 2.0000000000001"));
        assert!(same_line(
            "by: parquet-rs version […]",
            "by: parquet-rs version 60.0.0"
        ));
        assert!(same_line("a = […]… ([…] B)", "a = /xyz… (856 B)"));
        assert!(!same_line("a = […] B", "a = 856 KiB"));

        let dir = crate::TempDir::new();
        let path = dir.join("s.txt");
        std::fs::write(
            &path,
            "# A test\n# known: #1\n$ a\nout\n\n$! b\n# note\n$ c\n",
        )
        .unwrap();
        let s = Scenario::load(&path);
        assert_eq!(s.known, ["#1"]);
        assert_eq!(s.steps.len(), 3);
        assert_eq!(s.steps[0].expected, ["out"]);
        assert!(s.steps[1].fails && s.steps[1].expected.is_empty());
    }
}
