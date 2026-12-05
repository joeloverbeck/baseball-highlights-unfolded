//! Libtest output parsing and exact pass accounting (#214).
use super::analyse::{SelectedTest, Target};
use anyhow::{Context, Result, bail};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::Path;
use std::process::Command;

/// Terminal outcome reported by libtest for an executed test.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TestOutcome {
    Ok,
    Failed,
    Ignored,
}

impl fmt::Display for TestOutcome {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            TestOutcome::Ok => "ok",
            TestOutcome::Failed => "FAILED",
            TestOutcome::Ignored => "ignored",
        })
    }
}

/// Accounted outcome for an announced expected test.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AccountedOutcome {
    Ok,
    Failed,
    Ignored,
    Missing,
}

impl fmt::Display for AccountedOutcome {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            AccountedOutcome::Ok => "ok",
            AccountedOutcome::Failed => "FAILED",
            AccountedOutcome::Ignored => "ignored",
            AccountedOutcome::Missing => "MISSING (did not finish)",
        })
    }
}

/// Raw process output from running a single Cargo test target.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TargetRunOutput {
    pub exit_code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

/// Executes a single target's selected tests using exact names.
pub trait TestRunner {
    fn run_target(&self, target: &Target, exact_names: &[String]) -> Result<TargetRunOutput>;
}

/// Real `cargo test` runner that executes selected tests with `--exact` and captures
/// libtest stdout/stderr for exact pass accounting.
pub struct CargoRunner<'a> {
    pub root: &'a Path,
    pub tools_package: &'a str,
}

impl TestRunner for CargoRunner<'_> {
    fn run_target(&self, target: &Target, exact_names: &[String]) -> Result<TargetRunOutput> {
        let unit = if exact_names.len() == 1 {
            "test"
        } else {
            "tests"
        };
        println!("\n== {target} ({} {unit})", exact_names.len());
        let args = target.cargo_args(self.tools_package);
        let output = Command::new("cargo")
            .current_dir(self.root)
            .args(&args)
            .arg("--")
            .arg("--exact")
            .args(exact_names)
            .output()
            .with_context(|| format!("running cargo test for {target}"))?;
        let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
        let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
        if !stdout.is_empty() {
            print!("{stdout}");
        }
        if !output.status.success() && !stderr.is_empty() {
            eprint!("{stderr}");
        }
        Ok(TargetRunOutput {
            exit_code: output.status.code(),
            stdout,
            stderr,
        })
    }
}

/// One announced test paired with its accounted outcome.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AccountedTest {
    pub target: Target,
    pub name: String,
    pub outcome: AccountedOutcome,
}

/// Complete exact pass accounting across all executed targets.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AccountingReport {
    pub tests: Vec<AccountedTest>,
    pub unexpected: Vec<(Target, String, TestOutcome)>,
    pub target_errors: Vec<String>,
}

impl AccountingReport {
    /// True only when at least one expected test was announced, every target exited 0
    /// after running tests, every announced test finished as `ok`, and no unexpected
    /// test ran instead.
    pub fn passed(&self) -> bool {
        !self.tests.is_empty()
            && self.target_errors.is_empty()
            && self.unexpected.is_empty()
            && self.tests.iter().all(|t| t.outcome == AccountedOutcome::Ok)
    }
}

/// Parses exact test names and terminal outcomes (`ok` / `FAILED` / `ignored`) from
/// standard libtest stdout.
///
/// Only lines inside libtest's `running N test(s)` result block (before `failures:` or
/// `test result:`) are read, so captured stdout from a failing test cannot spoof an `ok`
/// line. Tracks Cargo suite headers (`Running unittests ...` / `Running tests/...` /
/// `Doc-tests ...`) and block boundaries so identically named tests across different test
/// binaries in one `cargo test` invocation never overwrite each other.
pub fn parse_libtest_output(stdout: &str) -> BTreeMap<String, TestOutcome> {
    parse_cargo_test_output(stdout, "")
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum LibtestBlockState {
    #[default]
    BetweenSuites,
    InResults,
    InFailures,
}

pub(crate) enum LibtestLine {
    SuiteHeader(String),
    RunningHeader,
    Result(String, TestOutcome),
    Summary { ok: bool },
    Other,
}

impl LibtestBlockState {
    pub(crate) fn advance(&mut self, line: &str) -> LibtestLine {
        match self {
            Self::BetweenSuites => {
                if let Some(suite) = parse_suite_header(line) {
                    LibtestLine::SuiteHeader(suite)
                } else if is_running_header(line) {
                    *self = Self::InResults;
                    LibtestLine::RunningHeader
                } else {
                    LibtestLine::Other
                }
            }
            Self::InResults => {
                if line == "failures:" {
                    *self = Self::InFailures;
                    LibtestLine::Other
                } else if line.starts_with("test result:") {
                    *self = Self::BetweenSuites;
                    LibtestLine::Summary {
                        ok: line.starts_with("test result: ok."),
                    }
                } else if let Some((name, outcome)) = parse_result_line(line) {
                    LibtestLine::Result(name, outcome)
                } else {
                    LibtestLine::Other
                }
            }
            Self::InFailures => {
                if line.starts_with("test result:") {
                    *self = Self::BetweenSuites;
                    LibtestLine::Summary {
                        ok: line.starts_with("test result: ok."),
                    }
                } else {
                    LibtestLine::Other
                }
            }
        }
    }
}

/// Parses exact test names and terminal outcomes from a `cargo test` invocation's
/// `stdout` and `stderr`, pairing Cargo's `Running ...` / `Doc-tests ...` suite headers
/// with each libtest `running N test(s)` block when multiple test binaries execute.
pub fn parse_cargo_test_output(stdout: &str, stderr: &str) -> BTreeMap<String, TestOutcome> {
    struct Block {
        suite: Option<String>,
        entries: Vec<(String, TestOutcome)>,
    }

    let mut blocks: Vec<Block> = Vec::new();
    let mut state = LibtestBlockState::default();
    let mut pending_suite: Option<String> = None;

    for raw_line in stdout.lines() {
        let line = raw_line.trim_end_matches('\r');
        match state.advance(line) {
            LibtestLine::SuiteHeader(suite) => pending_suite = Some(suite),
            LibtestLine::RunningHeader => blocks.push(Block {
                suite: pending_suite.take(),
                entries: Vec::new(),
            }),
            LibtestLine::Result(name, outcome) => {
                if let Some(block) = blocks.last_mut() {
                    block.entries.push((name, outcome));
                }
            }
            LibtestLine::Summary { .. } | LibtestLine::Other => {}
        }
    }

    if blocks.iter().all(|b| b.suite.is_none()) && !stderr.is_empty() {
        let stderr_suites: Vec<String> = stderr
            .lines()
            .filter_map(|l| parse_suite_header(l.trim_end_matches('\r')))
            .collect();
        if stderr_suites.len() == blocks.len() {
            for (block, suite) in blocks.iter_mut().zip(stderr_suites) {
                block.suite = Some(suite);
            }
        }
    }

    let multi_block = blocks.len() > 1;
    let mut outcomes = BTreeMap::new();
    for (block_idx, block) in blocks.into_iter().enumerate() {
        for (name, outcome) in block.entries {
            let base_key = match &block.suite {
                Some(suite) if multi_block || stderr.is_empty() => format!("{suite}::{name}"),
                _ => name.clone(),
            };
            let key = if !outcomes.contains_key(&base_key) {
                base_key
            } else {
                let prefix = block
                    .suite
                    .as_deref()
                    .map(|s| format!("{s}#{}", block_idx + 1))
                    .unwrap_or_else(|| format!("suite#{}", block_idx + 1));
                format!("{prefix}::{name}")
            };
            outcomes.insert(key, outcome);
        }
    }
    outcomes
}

pub(crate) fn is_suite_header(line: &str) -> bool {
    parse_suite_header(line).is_some()
}

fn parse_suite_header(line: &str) -> Option<String> {
    let trimmed = line.trim();
    if let Some(rest) = trimmed.strip_prefix("Running ") {
        let label = rest
            .split_once(" (")
            .map(|(head, _)| head)
            .unwrap_or(rest)
            .trim();
        if !label.is_empty() {
            return Some(label.to_string());
        }
    }
    if let Some(rest) = trimmed.strip_prefix("Doc-tests ") {
        let label = rest.trim();
        if !label.is_empty() {
            return Some(format!("doc-tests {label}"));
        }
    }
    None
}

fn is_running_header(line: &str) -> bool {
    let Some(rest) = line.strip_prefix("running ") else {
        return false;
    };
    let count = rest
        .strip_suffix(" tests")
        .or_else(|| rest.strip_suffix(" test"));
    count.is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

fn parse_result_line(line: &str) -> Option<(String, TestOutcome)> {
    let rest = line.strip_prefix("test ")?;
    let (raw_name, raw_outcome) = rest.rsplit_once(" ... ")?;
    let name = raw_name
        .strip_suffix(" - should panic")
        .unwrap_or(raw_name)
        .trim();
    if name.is_empty() || name.chars().any(char::is_whitespace) {
        return None;
    }
    let outcome_text = raw_outcome.trim();
    let outcome = if outcome_text == "ok" {
        TestOutcome::Ok
    } else if outcome_text == "FAILED" {
        TestOutcome::Failed
    } else if outcome_text == "ignored" || outcome_text.starts_with("ignored,") {
        TestOutcome::Ignored
    } else {
        return None;
    };
    Some((name.to_string(), outcome))
}

/// Runs all announced tests target by target through `runner` and accounts for every
/// exact expected test outcome.
pub fn execute_plan(
    selected: &[SelectedTest],
    runner: &dyn TestRunner,
) -> Result<AccountingReport> {
    if selected.is_empty() {
        bail!("Selection matched zero runnable tests; refusing to run nothing.");
    }

    let mut by_target: BTreeMap<Target, Vec<String>> = BTreeMap::new();
    for item in selected {
        by_target
            .entry(item.target.clone())
            .or_default()
            .push(item.name.clone());
    }

    let mut report = AccountingReport::default();
    for (target, mut expected_names) in by_target {
        expected_names.sort();
        expected_names.dedup();
        let output = runner.run_target(&target, &expected_names)?;
        let observed = parse_libtest_output(&output.stdout);

        if observed.is_empty() {
            let status = output
                .exit_code
                .map_or_else(|| "signal".into(), |c| format!("exit code {c}"));
            report.target_errors.push(format!(
                "{target}: test process finished ({status}) after executing 0 tests (expected {})",
                expected_names.len()
            ));
        } else if output.exit_code != Some(0) {
            let status = output
                .exit_code
                .map_or_else(|| "signal".into(), |c| format!("exit code {c}"));
            report
                .target_errors
                .push(format!("{target}: test process failed with {status}"));
        }

        let expected_set: BTreeSet<&str> = expected_names.iter().map(String::as_str).collect();
        for name in &expected_names {
            let outcome = match observed.get(name) {
                Some(TestOutcome::Ok) => AccountedOutcome::Ok,
                Some(TestOutcome::Failed) => AccountedOutcome::Failed,
                Some(TestOutcome::Ignored) => AccountedOutcome::Ignored,
                None => AccountedOutcome::Missing,
            };
            report.tests.push(AccountedTest {
                target: target.clone(),
                name: name.clone(),
                outcome,
            });
        }
        for (obs_name, obs_outcome) in observed {
            if !expected_set.contains(obs_name.as_str()) {
                report
                    .unexpected
                    .push((target.clone(), obs_name, obs_outcome));
            }
        }
    }

    Ok(report)
}

/// Renders the post-execution exact pass accounting summary and scope reminder.
pub fn render_accounting(report: &AccountingReport) -> String {
    let mut out = String::new();
    out.push_str("\nExact test accounting:\n");
    let (mut passed, mut failed, mut ignored, mut missing) = (0usize, 0usize, 0usize, 0usize);
    for t in &report.tests {
        match t.outcome {
            AccountedOutcome::Ok => passed += 1,
            AccountedOutcome::Failed => failed += 1,
            AccountedOutcome::Ignored => ignored += 1,
            AccountedOutcome::Missing => missing += 1,
        }
        out.push_str(&format!(
            "  {:<28} {} ... {}\n",
            t.target.to_string(),
            t.name,
            t.outcome
        ));
    }
    if !report.unexpected.is_empty() {
        out.push_str("Unexpected executed tests (not in announced plan):\n");
        for (target, name, outcome) in &report.unexpected {
            out.push_str(&format!(
                "  {:<28} {} ... {}\n",
                target.to_string(),
                name,
                outcome
            ));
        }
    }
    if !report.target_errors.is_empty() {
        out.push_str("Runner errors:\n");
        for err in &report.target_errors {
            out.push_str(&format!("  {err}\n"));
        }
    }
    let expected = report.tests.len();
    let verdict = if report.passed() { "PASSED" } else { "FAILED" };
    out.push_str(&format!(
        "Accounting summary ({verdict}): {passed} passed, {failed} failed, {ignored} ignored, \
         {missing} missing (expected {expected}).\n"
    ));
    let unit = if expected == 1 { "test" } else { "tests" };
    out.push_str(&format!(
        "Scope reminder: focused run covered ONLY the {expected} named {unit} above; it does not \
         discharge full hosted CI (`scripts/check`) or equipped-machine native delivery \
         obligations.\n"
    ));
    out
}
