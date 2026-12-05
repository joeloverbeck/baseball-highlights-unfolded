//! Delivery check execution, evidence recording, and 4-category post-execution
//! accounting (#215 / #216).
use super::classify::DeliveryImpact;
use super::evidence::{
    EVIDENCE_SCHEMA_VERSION, EvidenceRecord, EvidenceRejection, EvidenceScope, JobStatus,
    RecordedCheck, ReusedObligation, tier_to_str,
};
use super::obligations::{CheckKind, DeliveryCheck, ObligationTier, OptionalRoute};
use super::plan::{DeliveryFingerprint, DeliveryPlan, PlannedCheckStatus};
use crate::select::{
    LibtestBlockState, LibtestLine, TestOutcome, is_suite_header, parse_cargo_test_output,
    parse_libtest_output,
};
use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::io::{self, Read, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::thread;
use std::time::Instant;

/// Raw process output from running one delivery check.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CheckRunOutput {
    pub exit_code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

/// Executes one delivery check and returns its raw process output.
pub trait DeliveryRunner {
    fn run_check(&self, check: &DeliveryCheck) -> Result<CheckRunOutput>;
}

/// Real process runner for delivery checks.
pub struct RealDeliveryRunner {
    pub repo_root: PathBuf,
    pub assets_override: Option<PathBuf>,
    pub verbose: bool,
}

impl DeliveryRunner for RealDeliveryRunner {
    fn run_check(&self, check: &DeliveryCheck) -> Result<CheckRunOutput> {
        println!("\n== {} ({})", check.id, check.label);
        let mut command = match &check.kind {
            CheckKind::Script { path, args } => {
                let mut cmd = Command::new(self.repo_root.join(path));
                cmd.args(args);
                cmd
            }
            CheckKind::Cargo { args, .. } => {
                let mut cmd = Command::new("cargo");
                cmd.args(args);
                cmd
            }
            CheckKind::XvfbExactTest { package, test_name } => {
                let mut cmd = Command::new("xvfb-run");
                cmd.args([
                    "-a",
                    "cargo",
                    "test",
                    "--locked",
                    "-p",
                    package,
                    "--lib",
                    "--",
                    "--include-ignored",
                    "--exact",
                    test_name,
                ]);
                cmd
            }
            CheckKind::NativeRoute {
                script,
                args,
                accepts_assets_flag,
                ..
            } => {
                let mut cmd = Command::new(self.repo_root.join(script));
                cmd.args(args);
                if *accepts_assets_flag && let Some(assets) = &self.assets_override {
                    cmd.arg("--assets").arg(assets);
                }
                cmd
            }
        };
        // Close stdin so xvfb-run's `stty size` and child processes never stop on
        // SIGTTIN in a backgrounded PTY (matching scripts/harness.sh).
        let mut child = command
            .current_dir(&self.repo_root)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .with_context(|| format!("starting delivery check {}", check.id))?;
        let stdout = child.stdout.take().expect("piped stdout");
        let stderr = child.stderr.take().expect("piped stderr");
        let (stdout_mode, stderr_mode) = if !self.verbose
            && matches!(
                check.kind,
                CheckKind::Cargo {
                    expect_libtest: true,
                    ..
                } | CheckKind::XvfbExactTest { .. }
            ) {
            (
                StreamMode::CompactLibtestStdout,
                StreamMode::CompactCargoStderr,
            )
        } else {
            (StreamMode::PassThrough, StreamMode::PassThrough)
        };
        thread::scope(|scope| -> Result<_> {
            let stdout = scope.spawn(|| stream_output(stdout, io::stdout().lock(), stdout_mode));
            let stderr = scope.spawn(|| stream_output(stderr, io::stderr().lock(), stderr_mode));
            let status = child.wait()?;
            let read =
                |reader: thread::ScopedJoinHandle<'_, io::Result<String>>| -> Result<String> {
                    reader
                        .join()
                        .map_err(|_| anyhow::anyhow!("delivery output reader panicked"))?
                        .map_err(Into::into)
                };
            Ok(CheckRunOutput {
                exit_code: status.code(),
                stdout: read(stdout)?,
                stderr: read(stderr)?,
            })
        })
        .with_context(|| format!("running delivery check {}", check.id))
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum StreamMode {
    PassThrough,
    CompactLibtestStdout,
    CompactCargoStderr,
}

/// Forward each chunk promptly and keep the original bytes for terminal accounting.
/// In compact libtest modes, routine passing Cargo/libtest boilerplate is omitted from the
/// live terminal stream while failures, compiler output, and raw captured bytes are preserved.
fn stream_output(
    mut pipe: impl Read,
    terminal: impl Write,
    mode: StreamMode,
) -> io::Result<String> {
    let mut terminal = Some(terminal);
    let mut output = Vec::new();
    let mut filter = match mode {
        StreamMode::PassThrough => None,
        StreamMode::CompactLibtestStdout | StreamMode::CompactCargoStderr => {
            Some(CompactStreamFilter::new(mode))
        }
    };
    let mut buffer = [0; 8192];
    loop {
        let count = match pipe.read(&mut buffer) {
            Ok(0) => break,
            Ok(count) => count,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        };
        let chunk = &buffer[..count];
        output.extend_from_slice(chunk);
        if let Some(filter) = &mut filter {
            filter.push(chunk, &mut terminal);
        } else {
            forward_bytes(chunk, &mut terminal);
        }
    }
    if let Some(filter) = &mut filter {
        filter.finish(&mut terminal);
    }
    Ok(String::from_utf8_lossy(&output).into_owned())
}

fn forward_bytes(bytes: &[u8], terminal: &mut Option<impl Write>) {
    if bytes.is_empty() {
        return;
    }
    if let Some(writer) = terminal
        && writer
            .write_all(bytes)
            .and_then(|()| writer.flush())
            .is_err()
    {
        // Keep draining and collecting if the parent closes the live output.
        *terminal = None;
    }
}

struct CompactStreamFilter {
    mode: StreamMode,
    pending: Vec<u8>,
    state: LibtestBlockState,
}

impl CompactStreamFilter {
    fn new(mode: StreamMode) -> Self {
        Self {
            mode,
            pending: Vec::new(),
            state: LibtestBlockState::default(),
        }
    }

    fn push(&mut self, chunk: &[u8], terminal: &mut Option<impl Write>) {
        let mut rest = chunk;
        while let Some(newline) = rest.iter().position(|&b| b == b'\n') {
            let (head, tail) = rest.split_at(newline + 1);
            self.pending.extend_from_slice(head);
            let line = std::mem::take(&mut self.pending);
            self.emit_line(&line, terminal);
            rest = tail;
        }
        self.pending.extend_from_slice(rest);
    }

    fn finish(&mut self, terminal: &mut Option<impl Write>) {
        if !self.pending.is_empty() {
            let line = std::mem::take(&mut self.pending);
            self.emit_line(&line, terminal);
        }
    }

    fn emit_line(&mut self, raw: &[u8], terminal: &mut Option<impl Write>) {
        let text = String::from_utf8_lossy(raw);
        let line = text.trim_end_matches(['\r', '\n']);
        if self.should_forward(line) {
            forward_bytes(raw, terminal);
        }
    }

    fn should_forward(&mut self, line: &str) -> bool {
        match self.mode {
            StreamMode::PassThrough => true,
            StreamMode::CompactCargoStderr => !is_suite_header(line),
            StreamMode::CompactLibtestStdout => {
                let prev = self.state;
                match self.state.advance(line) {
                    LibtestLine::SuiteHeader(_)
                    | LibtestLine::RunningHeader
                    | LibtestLine::Result(_, TestOutcome::Ok) => false,
                    LibtestLine::Result(_, TestOutcome::Failed | TestOutcome::Ignored) => true,
                    LibtestLine::Other => {
                        if prev == LibtestBlockState::InResults
                            && line.starts_with("test result: ok.")
                        {
                            false
                        } else if line.trim().is_empty() && prev != LibtestBlockState::InFailures {
                            false
                        } else {
                            true
                        }
                    }
                }
            }
        }
    }
}

/// Post-execution outcome for one delivery check.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AccountedCheckOutcome {
    Passed { detail: String },
    Failed { detail: String },
    ReusedEarlierEvidence { evidence: Box<ReusedObligation> },
    SkippedUnrelated { reason: String },
    OutstandingMissingPrerequisites { missing: Vec<String> },
}

/// One delivery check paired with its post-execution accounted outcome.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AccountedDeliveryCheck {
    pub id: String,
    pub tier: ObligationTier,
    pub command_summary: String,
    pub outcome: AccountedCheckOutcome,
    pub preserves: Vec<String>,
    pub passed_tests: Vec<String>,
    pub duration_ms: Option<u64>,
}

/// Terminal verdict for a delivery verification run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeliveryVerdict {
    Passed,
    Incomplete,
    Failed,
}

impl DeliveryVerdict {
    fn as_str(self) -> &'static str {
        match self {
            DeliveryVerdict::Passed => "passed",
            DeliveryVerdict::Incomplete => "incomplete",
            DeliveryVerdict::Failed => "failed",
        }
    }

    pub fn job_status(self) -> JobStatus {
        match self {
            DeliveryVerdict::Passed => JobStatus::Finished,
            DeliveryVerdict::Incomplete => JobStatus::Incomplete,
            DeliveryVerdict::Failed => JobStatus::Failed,
        }
    }

    pub fn exit_code(self) -> i32 {
        match self {
            DeliveryVerdict::Passed => 0,
            DeliveryVerdict::Incomplete => 3,
            DeliveryVerdict::Failed => 1,
        }
    }
}

/// Complete post-execution accounting report, structured for `#216` evidence reuse.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeliveryAccounting {
    pub run_id: String,
    pub verdict: DeliveryVerdict,
    pub fresh_full: bool,
    pub impact: DeliveryImpact,
    pub fingerprint: Option<DeliveryFingerprint>,
    pub checks: Vec<AccountedDeliveryCheck>,
    pub evidence_rejections: Vec<EvidenceRejection>,
    pub evidence_override_notes: Vec<String>,
    pub focused_evidence_notes: Vec<String>,
    pub optional_catalog: Vec<OptionalRoute>,
}

impl DeliveryAccounting {
    pub fn passed(&self) -> bool {
        self.verdict == DeliveryVerdict::Passed
    }

    /// Converts this accounting report into a structured [`EvidenceRecord`] ready to write
    /// to disk for subsequent `--reuse-evidence` runs (#216).
    pub fn to_evidence_record(&self) -> Result<EvidenceRecord> {
        let Some(fingerprint) = self.fingerprint.clone() else {
            bail!("cannot build evidence record without a delivery fingerprint");
        };
        let mut checks = Vec::new();
        let mut covered_checks = Vec::new();
        let mut covered_tests_set = BTreeSet::new();
        for c in &self.checks {
            let (status, detail) = match &c.outcome {
                AccountedCheckOutcome::Passed { detail } => {
                    covered_checks.push(c.id.clone());
                    for t in &c.passed_tests {
                        covered_tests_set.insert(t.clone());
                    }
                    ("passed".to_string(), detail.clone())
                }
                AccountedCheckOutcome::ReusedEarlierEvidence { evidence } => {
                    covered_checks.push(c.id.clone());
                    for t in &c.passed_tests {
                        covered_tests_set.insert(t.clone());
                    }
                    ("reused".to_string(), evidence.detail.clone())
                }
                AccountedCheckOutcome::Failed { detail } => ("failed".to_string(), detail.clone()),
                AccountedCheckOutcome::SkippedUnrelated { reason } => {
                    ("skipped_unrelated".to_string(), reason.clone())
                }
                AccountedCheckOutcome::OutstandingMissingPrerequisites { missing } => (
                    "outstanding_missing_prerequisites".to_string(),
                    missing.join("; "),
                ),
            };
            checks.push(RecordedCheck {
                id: c.id.clone(),
                tier: c.tier,
                command_summary: c.command_summary.clone(),
                status,
                detail,
                passed_tests: c.passed_tests.clone(),
                duration_ms: c.duration_ms,
            });
        }
        Ok(EvidenceRecord {
            schema_version: EVIDENCE_SCHEMA_VERSION,
            run_id: self.run_id.clone(),
            source_path: None,
            scope: EvidenceScope::Full,
            fingerprint,
            job_status: self.verdict.job_status(),
            exit_code: Some(self.verdict.exit_code()),
            detached: false,
            shard: None,
            verdict: Some(self.verdict.as_str().to_string()),
            checks,
            covered_checks,
            covered_tests: covered_tests_set.into_iter().collect(),
            notes: self.evidence_override_notes.clone(),
        })
    }

    /// Serializes the accounting report into a versioned JSON record for `#216` evidence reuse.
    pub fn to_json(&self) -> Value {
        let mut covered_checks = Vec::new();
        let mut reused_evidence = Vec::new();
        let checks: Vec<Value> = self
            .checks
            .iter()
            .map(|c| {
                let (status, detail, missing, reused) = match &c.outcome {
                    AccountedCheckOutcome::Passed { detail } => {
                        covered_checks.push(c.id.clone());
                        ("passed", detail.clone(), None, None)
                    }
                    AccountedCheckOutcome::Failed { detail } => {
                        ("failed", detail.clone(), None, None)
                    }
                    AccountedCheckOutcome::ReusedEarlierEvidence { evidence } => {
                        covered_checks.push(c.id.clone());
                        reused_evidence.push(json!({
                            "check_id": c.id,
                            "evidence": evidence.to_json(),
                        }));
                        (
                            "reused",
                            evidence.detail.clone(),
                            None,
                            Some(evidence.to_json()),
                        )
                    }
                    AccountedCheckOutcome::SkippedUnrelated { reason } => {
                        ("skipped_unrelated", reason.clone(), None, None)
                    }
                    AccountedCheckOutcome::OutstandingMissingPrerequisites { missing } => (
                        "outstanding_missing_prerequisites",
                        missing.join("; "),
                        Some(missing.clone()),
                        None,
                    ),
                };
                let mut entry = json!({
                    "id": c.id,
                    "tier": tier_to_str(c.tier),
                    "command": c.command_summary,
                    "status": status,
                    "detail": detail,
                    "missing_prerequisites": missing,
                    "reused_evidence": reused,
                    "preserves": c.preserves,
                    "passed_tests": c.passed_tests,
                });
                if let Some(duration_ms) = c.duration_ms {
                    entry["duration_ms"] = json!(duration_ms);
                }
                entry
            })
            .collect();
        let impact = match self.impact {
            DeliveryImpact::Unrelated => "unrelated",
            DeliveryImpact::NativeImpacting => "native_impacting",
            DeliveryImpact::Uncertain => "uncertain",
        };
        let optional: Vec<&str> = self
            .optional_catalog
            .iter()
            .map(|r| r.name.as_str())
            .collect();
        let rejected: Vec<Value> = self
            .evidence_rejections
            .iter()
            .map(EvidenceRejection::to_json)
            .collect();
        json!({
            "schema_version": EVIDENCE_SCHEMA_VERSION,
            "run_id": self.run_id,
            "scope": "full",
            "verdict": self.verdict.as_str(),
            "job_status": self.verdict.job_status().as_str(),
            "exit_code": self.verdict.exit_code(),
            "detached": false,
            "shard": Value::Null,
            "fresh_full": self.fresh_full,
            "impact": impact,
            "fingerprint": self.fingerprint.as_ref().map(DeliveryFingerprint::to_json),
            "checks": checks,
            "covered_checks": covered_checks,
            "reused_evidence": reused_evidence,
            "rejected_evidence": rejected,
            "override_notes": self.evidence_override_notes,
            "optional_catalog": optional,
        })
    }
}

fn evaluate_run_output(
    check: &DeliveryCheck,
    output: &CheckRunOutput,
) -> (AccountedCheckOutcome, Vec<String>) {
    let status_text = output.exit_code.map_or_else(
        || "terminated by signal".into(),
        |c| format!("exit code {c}"),
    );

    match &check.kind {
        CheckKind::XvfbExactTest { test_name, .. } => {
            let observed = parse_libtest_output(&output.stdout);
            let suffix = format!("::{test_name}");
            let matched = observed.get(test_name).copied().or_else(|| {
                observed
                    .iter()
                    .find(|(k, _)| k.ends_with(&suffix))
                    .map(|(_, &v)| v)
            });
            match (output.exit_code, matched) {
                (Some(0), Some(TestOutcome::Ok)) => (
                    AccountedCheckOutcome::Passed {
                        detail: format!("exact test `{test_name}` passed (ok)"),
                    },
                    vec![test_name.clone()],
                ),
                (_, Some(TestOutcome::Failed)) => (
                    AccountedCheckOutcome::Failed {
                        detail: format!("exact test `{test_name}` reported FAILED ({status_text})"),
                    },
                    Vec::new(),
                ),
                (_, Some(TestOutcome::Ignored)) => (
                    AccountedCheckOutcome::Failed {
                        detail: format!(
                            "exact test `{test_name}` was ignored instead of running ({status_text})"
                        ),
                    },
                    Vec::new(),
                ),
                (_, None) => (
                    AccountedCheckOutcome::Failed {
                        detail: format!(
                            "exact test `{test_name}` did not report terminal `ok` ({status_text})"
                        ),
                    },
                    Vec::new(),
                ),
                (code, Some(TestOutcome::Ok)) => (
                    AccountedCheckOutcome::Failed {
                        detail: format!(
                            "exact test `{test_name}` printed ok but process exited with {code:?}"
                        ),
                    },
                    Vec::new(),
                ),
            }
        }
        CheckKind::Cargo {
            expect_libtest: true,
            ..
        } => {
            let observed = parse_cargo_test_output(&output.stdout, &output.stderr);
            let passed_tests: Vec<String> = observed
                .iter()
                .filter_map(|(name, &o)| (o == TestOutcome::Ok).then_some(name.clone()))
                .collect();
            let passed = passed_tests.len();
            let failed = observed
                .values()
                .filter(|&&o| o == TestOutcome::Failed)
                .count();
            if output.exit_code != Some(0) {
                (
                    AccountedCheckOutcome::Failed {
                        detail: format!(
                            "process failed ({status_text}; {passed} passed, {failed} failed)"
                        ),
                    },
                    Vec::new(),
                )
            } else if passed == 0 || failed > 0 {
                (
                    AccountedCheckOutcome::Failed {
                        detail: format!(
                            "process exited 0 without positive passing tests ({passed} passed, \
                             {failed} failed)"
                        ),
                    },
                    Vec::new(),
                )
            } else {
                (
                    AccountedCheckOutcome::Passed {
                        detail: format!("{passed} test(s) passed (ok)"),
                    },
                    passed_tests,
                )
            }
        }
        CheckKind::Script { .. }
        | CheckKind::Cargo {
            expect_libtest: false,
            ..
        }
        | CheckKind::NativeRoute { .. } => {
            let outcome = if output.exit_code == Some(0) {
                AccountedCheckOutcome::Passed {
                    detail: "ok (exit code 0)".into(),
                }
            } else {
                let tail = output
                    .stderr
                    .lines()
                    .rev()
                    .chain(output.stdout.lines().rev())
                    .find(|l| !l.trim().is_empty())
                    .map(|l| format!(": {}", l.trim()))
                    .unwrap_or_default();
                AccountedCheckOutcome::Failed {
                    detail: format!("failed with {status_text}{tail}"),
                }
            };
            (outcome, Vec::new())
        }
    }
}

fn extract_observed_adapter(stdout: &str) -> Option<String> {
    for line in stdout.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("Vulkan adapter (")
            && let Some((_, adapter)) = rest.split_once(") ")
        {
            let name = adapter.trim();
            if !name.is_empty() {
                return Some(name.to_string());
            }
        }
    }
    None
}

/// Executes all runnable checks in `plan` via `runner` and accounts for every check's
/// exact outcome, reused earlier evidence, explained skip, or missing-prerequisite
/// outstanding status.
pub fn execute_delivery(
    plan: &DeliveryPlan,
    runner: &dyn DeliveryRunner,
) -> Result<DeliveryAccounting> {
    let mut checks = Vec::new();
    let mut executed_passed = 0usize;
    let mut reused_count = 0usize;
    let mut failed_count = 0usize;
    let mut outstanding_count = 0usize;
    let mut fingerprint = plan.fingerprint.clone();

    for planned in plan.hosted.iter().chain(&plan.native) {
        let (outcome, passed_tests, duration_ms) = match &planned.status {
            PlannedCheckStatus::WillRun => {
                let started = Instant::now();
                let output = runner.run_check(&planned.check)?;
                let duration_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
                if matches!(planned.check.kind, CheckKind::NativeRoute { .. })
                    && let Some(fp) = fingerprint.as_mut()
                    && fp.renderer_env.observed_adapter.is_none()
                    && let Some(adapter) = extract_observed_adapter(&output.stdout)
                {
                    fp.renderer_env.observed_adapter = Some(adapter);
                }
                let (evaluated, passed_tests) = evaluate_run_output(&planned.check, &output);
                match &evaluated {
                    AccountedCheckOutcome::Passed { .. } => executed_passed += 1,
                    AccountedCheckOutcome::Failed { .. } => failed_count += 1,
                    _ => {}
                }
                (evaluated, passed_tests, Some(duration_ms))
            }
            PlannedCheckStatus::ReusedEarlierEvidence { evidence } => {
                reused_count += 1;
                let tests = evidence.passed_tests.clone();
                (
                    AccountedCheckOutcome::ReusedEarlierEvidence {
                        evidence: evidence.clone(),
                    },
                    tests,
                    None,
                )
            }
            PlannedCheckStatus::SkippedUnrelated { reason } => (
                AccountedCheckOutcome::SkippedUnrelated {
                    reason: reason.clone(),
                },
                Vec::new(),
                None,
            ),
            PlannedCheckStatus::BlockedMissingPrerequisites { missing } => {
                outstanding_count += 1;
                (
                    AccountedCheckOutcome::OutstandingMissingPrerequisites {
                        missing: missing.clone(),
                    },
                    Vec::new(),
                    None,
                )
            }
        };

        checks.push(AccountedDeliveryCheck {
            id: planned.check.id.clone(),
            tier: planned.check.tier,
            command_summary: planned.check.command_summary.clone(),
            outcome,
            preserves: planned.check.preserves.clone(),
            passed_tests,
            duration_ms,
        });
    }

    let satisfied_count = executed_passed + reused_count;
    let verdict = if failed_count > 0 || (satisfied_count == 0 && outstanding_count == 0) {
        DeliveryVerdict::Failed
    } else if outstanding_count > 0 {
        DeliveryVerdict::Incomplete
    } else {
        DeliveryVerdict::Passed
    };

    let commit_hint = fingerprint
        .as_ref()
        .map(|fp| fp.commit.as_str())
        .unwrap_or("unknown");
    let run_id = EvidenceRecord::generate_run_id("delivery", commit_hint);

    Ok(DeliveryAccounting {
        run_id,
        verdict,
        fresh_full: plan.fresh_full,
        impact: plan.classification.impact,
        fingerprint,
        checks,
        evidence_rejections: plan.evidence.rejections.clone(),
        evidence_override_notes: plan.evidence.override_notes.clone(),
        focused_evidence_notes: plan.evidence.focused_notes.clone(),
        optional_catalog: plan.optional_catalog.clone(),
    })
}

/// Renders the compact post-execution accounting report across all 4 required categories:
/// 1. Checks executed now (per-check counts; pass `verbose = true` for full test-name lists)
/// 2. Earlier evidence used
/// 3. Explained unrelated skips
/// 4. Incomplete, outstanding, or failed work (including rejected prior-evidence reasons).
pub fn render_delivery_accounting(accounting: &DeliveryAccounting) -> String {
    render_delivery_accounting_verbose(accounting, false)
}

/// Renders the post-execution accounting report, optionally listing every passing test name
/// inline under each check when `verbose` is true.
pub fn render_delivery_accounting_verbose(
    accounting: &DeliveryAccounting,
    verbose: bool,
) -> String {
    let mut out = String::new();
    out.push_str("\nDelivery verification accounting:\n");

    let executed: Vec<&AccountedDeliveryCheck> = accounting
        .checks
        .iter()
        .filter(|c| {
            matches!(
                c.outcome,
                AccountedCheckOutcome::Passed { .. } | AccountedCheckOutcome::Failed { .. }
            )
        })
        .collect();
    let reused: Vec<&AccountedDeliveryCheck> = accounting
        .checks
        .iter()
        .filter(|c| {
            matches!(
                c.outcome,
                AccountedCheckOutcome::ReusedEarlierEvidence { .. }
            )
        })
        .collect();
    let skipped: Vec<&AccountedDeliveryCheck> = accounting
        .checks
        .iter()
        .filter(|c| matches!(c.outcome, AccountedCheckOutcome::SkippedUnrelated { .. }))
        .collect();
    let outstanding: Vec<&AccountedDeliveryCheck> = accounting
        .checks
        .iter()
        .filter(|c| {
            matches!(
                c.outcome,
                AccountedCheckOutcome::OutstandingMissingPrerequisites { .. }
            )
        })
        .collect();
    let failed: Vec<&AccountedDeliveryCheck> = accounting
        .checks
        .iter()
        .filter(|c| matches!(c.outcome, AccountedCheckOutcome::Failed { .. }))
        .collect();

    // 1. Checks executed now
    out.push_str(&format!("Checks executed now ({}):\n", executed.len()));
    if executed.is_empty() {
        out.push_str("  (none)\n");
    } else {
        for c in &executed {
            let elapsed = c
                .duration_ms
                .map(|ms| format!(" [{:.1}s]", ms as f64 / 1000.0))
                .unwrap_or_default();
            match &c.outcome {
                AccountedCheckOutcome::Passed { detail } => {
                    out.push_str(&format!("  {:<22} ok      ({detail}){elapsed}\n", c.id));
                    if verbose && !c.passed_tests.is_empty() {
                        out.push_str(&format!(
                            "    passed tests ({}): {}\n",
                            c.passed_tests.len(),
                            c.passed_tests.join(", ")
                        ));
                    }
                }
                AccountedCheckOutcome::Failed { detail } => {
                    out.push_str(&format!("  {:<22} FAILED  ({detail}){elapsed}\n", c.id));
                }
                _ => {}
            }
        }
    }

    // 2. Earlier evidence used
    out.push_str(&format!("Earlier evidence used ({}):\n", reused.len()));
    if reused.is_empty() {
        out.push_str("  (none)\n");
    } else {
        for c in &reused {
            if let AccountedCheckOutcome::ReusedEarlierEvidence { evidence } = &c.outcome {
                out.push_str(&format!(
                    "  {:<22} reused  (run: {}; scope: {}; verified: {})\n",
                    c.id,
                    evidence.display_source(),
                    evidence.scope_summary,
                    evidence.verified.summary()
                ));
            }
        }
    }

    // 3. Explained unrelated change / skips
    out.push_str(&format!("Explained unrelated skips ({}):\n", skipped.len()));
    if skipped.is_empty() {
        out.push_str("  (none)\n");
    } else {
        for c in &skipped {
            if let AccountedCheckOutcome::SkippedUnrelated { reason } = &c.outcome {
                out.push_str(&format!("  {:<22} skipped ({reason})\n", c.id));
            }
        }
    }

    // 4. Incomplete, outstanding, or failed work (including rejected prior evidence)
    let incomplete_or_failed = outstanding.len() + failed.len();
    out.push_str(&format!(
        "Incomplete, outstanding, or failed work ({incomplete_or_failed}):\n"
    ));
    if incomplete_or_failed == 0 {
        out.push_str("  (none)\n");
    }
    if !outstanding.is_empty() {
        let mut all_missing = BTreeSet::new();
        for c in &outstanding {
            if let AccountedCheckOutcome::OutstandingMissingPrerequisites { missing } = &c.outcome {
                for m in missing {
                    all_missing.insert(m.as_str());
                }
                out.push_str(&format!(
                    "  {:<22} OUTSTANDING (missing: {})\n",
                    c.id,
                    missing.join("; ")
                ));
                if !c.preserves.is_empty() {
                    out.push_str(&format!(
                        "    preserves (not substituted): {}\n",
                        c.preserves.join(", ")
                    ));
                }
            }
        }
        out.push_str("  Missing prerequisites blocking completion:\n");
        for m in all_missing {
            out.push_str(&format!("    - {m}\n"));
        }
    }
    if !failed.is_empty() {
        for c in &failed {
            if let AccountedCheckOutcome::Failed { detail } = &c.outcome {
                out.push_str(&format!("  {:<22} FAILED  ({detail})\n", c.id));
            }
        }
    }
    if !accounting.evidence_override_notes.is_empty()
        || !accounting.focused_evidence_notes.is_empty()
        || !accounting.evidence_rejections.is_empty()
    {
        out.push_str("  Prior evidence notes & rejections:\n");
        for note in &accounting.evidence_override_notes {
            out.push_str(&format!("    - [override] {note}\n"));
        }
        for note in &accounting.focused_evidence_notes {
            out.push_str(&format!("    - [focused] {note}\n"));
        }
        for rej in &accounting.evidence_rejections {
            out.push_str(&format!(
                "    - [rejected] {} (affected: {}): {}\n",
                rej.source,
                rej.affected_obligations.join(", "),
                rej.reasons.join("; ")
            ));
        }
    }

    out.push_str(&format!(
        "Optional route catalog (separate from delivery obligations; {} routes not run): {}\n",
        accounting.optional_catalog.len(),
        accounting
            .optional_catalog
            .iter()
            .map(|r| r.name.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    ));

    let executed_passed_count = executed.len().saturating_sub(failed.len());
    let verdict_label = match accounting.verdict {
        DeliveryVerdict::Passed => "PASSED",
        DeliveryVerdict::Incomplete => "INCOMPLETE (missing hardware/environment prerequisites)",
        DeliveryVerdict::Failed => "FAILED",
    };
    out.push_str(&format!(
        "Delivery verdict ({verdict_label}): {executed_passed_count} executed passed, {} reused \
         from earlier evidence, {} failed, {} skipped (unrelated), {} outstanding.\n",
        reused.len(),
        failed.len(),
        skipped.len(),
        outstanding.len()
    ));

    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn stream_output_suppresses_passing_libtest_boilerplate_while_preserving_raw_output_and_failures()
     {
        let passing_stdout = "\
     Running unittests src/lib.rs (target/debug/deps/app)

running 2 tests
test alpha ... ok
test delta ... ok

test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s

";
        let mut passing_live = Vec::new();
        let captured_passing = stream_output(
            Cursor::new(passing_stdout.as_bytes()),
            &mut passing_live,
            StreamMode::CompactLibtestStdout,
        )
        .expect("compact passing stream");
        assert_eq!(captured_passing, passing_stdout);
        assert_eq!(String::from_utf8(passing_live).unwrap(), "");

        let raw = "\
     Running unittests src/lib.rs (target/debug/deps/app)

running 4 tests
test alpha ... ok
test beta ... FAILED
test gamma ... ignored
test delta ... ok

failures:

---- beta stdout ----
running 1 test
test spoofed_inside_failure ... ok
assertion failed

failures:
    beta

test result: FAILED. 2 passed; 1 failed; 1 ignored; 0 measured; 0 filtered out
";
        let mut compact_terminal = Vec::new();
        let captured = stream_output(
            Cursor::new(raw.as_bytes()),
            &mut compact_terminal,
            StreamMode::CompactLibtestStdout,
        )
        .expect("compact stream");
        assert_eq!(captured, raw);
        let live = String::from_utf8(compact_terminal).unwrap();
        assert!(!live.contains("Running unittests src/lib.rs"), "{live}");
        assert!(!live.contains("running 4 tests"), "{live}");
        assert!(!live.contains("test alpha ... ok"), "{live}");
        assert!(!live.contains("test delta ... ok"), "{live}");
        assert!(live.contains("test beta ... FAILED"), "{live}");
        assert!(live.contains("test gamma ... ignored"), "{live}");
        assert!(live.contains("running 1 test"), "{live}");
        assert!(
            live.contains("test spoofed_inside_failure ... ok"),
            "{live}"
        );
        assert!(live.contains("test result: FAILED."), "{live}");

        let cargo_stderr = "\
   Compiling baseball-highlights-unfolded v0.1.0 (/repo)
    Finished `test` profile [unoptimized] target(s) in 0.40s
     Running unittests src/lib.rs (target/debug/deps/app)
     Running tests/game_two.rs (target/debug/deps/game_two)
   Doc-tests baseball_tools
warning: unused variable
";
        let mut compact_stderr = Vec::new();
        let captured_stderr = stream_output(
            Cursor::new(cargo_stderr.as_bytes()),
            &mut compact_stderr,
            StreamMode::CompactCargoStderr,
        )
        .expect("compact stderr");
        assert_eq!(captured_stderr, cargo_stderr);
        let live_stderr = String::from_utf8(compact_stderr).unwrap();
        assert!(
            live_stderr.contains("Compiling baseball-highlights-unfolded"),
            "{live_stderr}"
        );
        assert!(
            live_stderr.contains("Finished `test` profile"),
            "{live_stderr}"
        );
        assert!(
            live_stderr.contains("warning: unused variable"),
            "{live_stderr}"
        );
        assert!(!live_stderr.contains("Running unittests"), "{live_stderr}");
        assert!(
            !live_stderr.contains("Running tests/game_two.rs"),
            "{live_stderr}"
        );
        assert!(
            !live_stderr.contains("Doc-tests baseball_tools"),
            "{live_stderr}"
        );

        let mut verbose_terminal = Vec::new();
        let captured_verbose = stream_output(
            Cursor::new(raw.as_bytes()),
            &mut verbose_terminal,
            StreamMode::PassThrough,
        )
        .expect("verbose stream");
        assert_eq!(captured_verbose, raw);
        assert_eq!(String::from_utf8(verbose_terminal).unwrap(), raw);
    }
}
