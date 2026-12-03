//! Delivery check execution and post-execution accounting (#215).
use super::classify::DeliveryImpact;
use super::obligations::{CheckKind, DeliveryCheck, ObligationTier, OptionalRoute};
use super::plan::{DeliveryFingerprint, DeliveryPlan, PlannedCheckStatus};
use crate::select::{TestOutcome, parse_libtest_output};
use anyhow::{Context, Result};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::process::Command;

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
        let output = command
            .current_dir(&self.repo_root)
            .output()
            .with_context(|| format!("running delivery check {}", check.id))?;
        let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
        let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
        if !stdout.is_empty() {
            print!("{stdout}");
        }
        if !output.status.success() && !stderr.is_empty() {
            eprint!("{stderr}");
        }
        Ok(CheckRunOutput {
            exit_code: output.status.code(),
            stdout,
            stderr,
        })
    }
}

/// Post-execution outcome for one delivery check.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AccountedCheckOutcome {
    Passed { detail: String },
    Failed { detail: String },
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
}

/// Complete post-execution accounting report, structured for `#216` evidence reuse.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeliveryAccounting {
    pub verdict: DeliveryVerdict,
    pub fresh_full: bool,
    pub impact: DeliveryImpact,
    pub fingerprint: Option<DeliveryFingerprint>,
    pub checks: Vec<AccountedDeliveryCheck>,
    pub optional_catalog: Vec<OptionalRoute>,
}

impl DeliveryAccounting {
    pub fn passed(&self) -> bool {
        self.verdict == DeliveryVerdict::Passed
    }

    /// Serializes the accounting report into a versioned JSON record for `#216` evidence reuse.
    pub fn to_json(&self) -> Value {
        let checks: Vec<Value> = self
            .checks
            .iter()
            .map(|c| {
                let (status, detail, missing) = match &c.outcome {
                    AccountedCheckOutcome::Passed { detail } => ("passed", detail.clone(), None),
                    AccountedCheckOutcome::Failed { detail } => ("failed", detail.clone(), None),
                    AccountedCheckOutcome::SkippedUnrelated { reason } => {
                        ("skipped_unrelated", reason.clone(), None)
                    }
                    AccountedCheckOutcome::OutstandingMissingPrerequisites { missing } => (
                        "outstanding_missing_prerequisites",
                        missing.join("; "),
                        Some(missing.clone()),
                    ),
                };
                let tier = match c.tier {
                    ObligationTier::HostedCpu => "hosted_cpu",
                    ObligationTier::HostedXvfb => "hosted_xvfb",
                    ObligationTier::EquippedNative => "equipped_native",
                };
                json!({
                    "id": c.id,
                    "tier": tier,
                    "command": c.command_summary,
                    "status": status,
                    "detail": detail,
                    "missing_prerequisites": missing,
                    "preserves": c.preserves,
                })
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
        json!({
            "schema_version": 1,
            "verdict": self.verdict.as_str(),
            "fresh_full": self.fresh_full,
            "impact": impact,
            "fingerprint": self.fingerprint.as_ref().map(DeliveryFingerprint::to_json),
            "checks": checks,
            "optional_catalog": optional,
        })
    }
}

fn evaluate_run_output(check: &DeliveryCheck, output: &CheckRunOutput) -> AccountedCheckOutcome {
    let status_text = output.exit_code.map_or_else(
        || "terminated by signal".into(),
        |c| format!("exit code {c}"),
    );

    match &check.kind {
        CheckKind::XvfbExactTest { test_name, .. } => {
            let observed = parse_libtest_output(&output.stdout);
            match (output.exit_code, observed.get(test_name)) {
                (Some(0), Some(TestOutcome::Ok)) => AccountedCheckOutcome::Passed {
                    detail: format!("exact test `{test_name}` passed (ok)"),
                },
                (_, Some(TestOutcome::Failed)) => AccountedCheckOutcome::Failed {
                    detail: format!("exact test `{test_name}` reported FAILED ({status_text})"),
                },
                (_, Some(TestOutcome::Ignored)) => AccountedCheckOutcome::Failed {
                    detail: format!(
                        "exact test `{test_name}` was ignored instead of running ({status_text})"
                    ),
                },
                (_, None) => AccountedCheckOutcome::Failed {
                    detail: format!(
                        "exact test `{test_name}` did not report terminal `ok` ({status_text})"
                    ),
                },
                (code, Some(TestOutcome::Ok)) => AccountedCheckOutcome::Failed {
                    detail: format!(
                        "exact test `{test_name}` printed ok but process exited with {code:?}"
                    ),
                },
            }
        }
        CheckKind::Cargo {
            expect_libtest: true,
            ..
        } => {
            let observed = parse_libtest_output(&output.stdout);
            let passed = observed.values().filter(|&&o| o == TestOutcome::Ok).count();
            let failed = observed
                .values()
                .filter(|&&o| o == TestOutcome::Failed)
                .count();
            if output.exit_code != Some(0) {
                AccountedCheckOutcome::Failed {
                    detail: format!(
                        "process failed ({status_text}; {passed} passed, {failed} failed)"
                    ),
                }
            } else if passed == 0 || failed > 0 {
                AccountedCheckOutcome::Failed {
                    detail: format!(
                        "process exited 0 without positive passing tests ({passed} passed, \
                         {failed} failed)"
                    ),
                }
            } else {
                AccountedCheckOutcome::Passed {
                    detail: format!("{passed} test(s) passed (ok)"),
                }
            }
        }
        CheckKind::Script { .. }
        | CheckKind::Cargo {
            expect_libtest: false,
            ..
        }
        | CheckKind::NativeRoute { .. } => {
            if output.exit_code == Some(0) {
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
            }
        }
    }
}

/// Executes all runnable checks in `plan` via `runner` and accounts for every check's
/// exact outcome, explained skip, or missing-prerequisite outstanding status.
pub fn execute_delivery(
    plan: &DeliveryPlan,
    runner: &dyn DeliveryRunner,
) -> Result<DeliveryAccounting> {
    let mut checks = Vec::new();
    let mut executed_passed = 0usize;
    let mut failed_count = 0usize;
    let mut outstanding_count = 0usize;

    for planned in plan.hosted.iter().chain(&plan.native) {
        let outcome = match &planned.status {
            PlannedCheckStatus::WillRun => {
                let output = runner.run_check(&planned.check)?;
                let evaluated = evaluate_run_output(&planned.check, &output);
                match &evaluated {
                    AccountedCheckOutcome::Passed { .. } => executed_passed += 1,
                    AccountedCheckOutcome::Failed { .. } => failed_count += 1,
                    _ => {}
                }
                evaluated
            }
            PlannedCheckStatus::SkippedUnrelated { reason } => {
                AccountedCheckOutcome::SkippedUnrelated {
                    reason: reason.clone(),
                }
            }
            PlannedCheckStatus::BlockedMissingPrerequisites { missing } => {
                outstanding_count += 1;
                AccountedCheckOutcome::OutstandingMissingPrerequisites {
                    missing: missing.clone(),
                }
            }
        };

        checks.push(AccountedDeliveryCheck {
            id: planned.check.id.clone(),
            tier: planned.check.tier,
            command_summary: planned.check.command_summary.clone(),
            outcome,
            preserves: planned.check.preserves.clone(),
        });
    }

    let verdict = if failed_count > 0 || (executed_passed == 0 && outstanding_count == 0) {
        DeliveryVerdict::Failed
    } else if outstanding_count > 0 {
        DeliveryVerdict::Incomplete
    } else {
        DeliveryVerdict::Passed
    };

    Ok(DeliveryAccounting {
        verdict,
        fresh_full: plan.fresh_full,
        impact: plan.classification.impact,
        fingerprint: plan.fingerprint.clone(),
        checks,
        optional_catalog: plan.optional_catalog.clone(),
    })
}

/// Renders the post-execution accounting report.
pub fn render_delivery_accounting(accounting: &DeliveryAccounting) -> String {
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

    out.push_str(&format!("Checks executed now ({}):\n", executed.len()));
    if executed.is_empty() {
        out.push_str("  (none)\n");
    } else {
        for c in &executed {
            match &c.outcome {
                AccountedCheckOutcome::Passed { detail } => {
                    out.push_str(&format!("  {:<22} ok      ({detail})\n", c.id));
                }
                AccountedCheckOutcome::Failed { detail } => {
                    out.push_str(&format!("  {:<22} FAILED  ({detail})\n", c.id));
                }
                _ => {}
            }
        }
    }

    if !skipped.is_empty() {
        out.push_str(&format!("Explained unrelated skips ({}):\n", skipped.len()));
        for c in &skipped {
            if let AccountedCheckOutcome::SkippedUnrelated { reason } = &c.outcome {
                out.push_str(&format!("  {:<22} skipped ({reason})\n", c.id));
            }
        }
    }

    if !outstanding.is_empty() {
        let mut all_missing = BTreeSet::new();
        out.push_str(&format!(
            "Outstanding / incomplete checks ({} — NOT passed):\n",
            outstanding.len()
        ));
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
        out.push_str("Missing prerequisites blocking completion:\n");
        for m in all_missing {
            out.push_str(&format!("  - {m}\n"));
        }
    }

    if !failed.is_empty() {
        out.push_str(&format!("Failed checks ({}):\n", failed.len()));
        for c in &failed {
            if let AccountedCheckOutcome::Failed { detail } = &c.outcome {
                out.push_str(&format!("  {:<22} {detail}\n", c.id));
            }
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

    let passed_count = executed.len().saturating_sub(failed.len());
    let verdict_label = match accounting.verdict {
        DeliveryVerdict::Passed => "PASSED",
        DeliveryVerdict::Incomplete => "INCOMPLETE (missing hardware/environment prerequisites)",
        DeliveryVerdict::Failed => "FAILED",
    };
    out.push_str(&format!(
        "Delivery verdict ({verdict_label}): {passed_count} passed, {} failed, {} skipped \
         (unrelated), {} outstanding.\n",
        failed.len(),
        skipped.len(),
        outstanding.len()
    ));

    out
}
